use crate::config::{CategoryPolicy, LlmConfig};
use crate::models::{
    compute_task_fingerprint, infer_task_category, validate_and_prepare_task, Action,
    HolidayMode, MissedPolicy, ProbeType, ReminderCategory, Schedule, ScheduleType, Task,
    TaskSource, TaskState, TaskStatus, TriggerMode, WatchCondition,
};
use crate::passive_rules::{
    build_local_passive_suggestion_with_policy, build_once_event_outcome, build_provenance,
    clean_media_subject_title, clean_passive_title, extract_quota_brand_key_and_title,
    extract_salient_snippet, has_quota_refresh_context, is_meeting_or_travel_context,
    is_online_meeting_context, PassiveIntentOutcome,
    PassiveRoutingPolicy,
};
use chrono::{DateTime, Duration as ChronoDuration, FixedOffset};
use serde::Deserialize;

#[derive(Debug, Deserialize, Default)]
#[serde(default)]
struct RawPassiveIntentJson {
    worth_watching: bool,
    reason: String,
    title: String,
    #[serde(default)]
    schedule_type: String,
    #[serde(default)]
    run_at: Option<DateTime<FixedOffset>>,
    #[serde(default)]
    cron_expr: Option<String>,
    #[serde(default)]
    no_lead_shift: bool,
    probe_type: String,
    target: String,
    rule: String,
    keywords: Vec<String>,
    check_interval_hours: Option<u32>,
    notify_message: String,
    #[serde(default)]
    category: Option<ReminderCategory>,
}

/// V2-M1/M3 + 屏幕感知智能分流（仅测试兼容保留入口，生产统一调用带完整策略入口）
#[cfg(test)]
pub async fn evaluate_passive_intent(
    config: &LlmConfig,
    source: TaskSource,
    raw_text: &str,
    url: Option<&str>,
    page_title: Option<&str>,
    default_interval_hours: u32,
    lead_minutes: u32,
    now: DateTime<FixedOffset>,
) -> Result<PassiveIntentOutcome, String> {
    let sanitized_url = url
        .map(crate::models::sanitize_tracking_url)
        .filter(|s| !s.is_empty());
    let url = sanitized_url.as_deref();

    let policy = PassiveRoutingPolicy {
        default_interval_hours,
        lead_minutes,
        ..Default::default()
    };
    evaluate_passive_intent_with_policy(config, source, raw_text, url, page_title, &policy, now)
        .await
}

/// 带完整策略配置的被动意图智能分流入口（测试直调兼容）
#[cfg(test)]
pub async fn evaluate_passive_intent_with_policy(
    config: &LlmConfig,
    source: TaskSource,
    raw_text: &str,
    url: Option<&str>,
    page_title: Option<&str>,
    policy: &PassiveRoutingPolicy,
    now: DateTime<FixedOffset>,
) -> Result<PassiveIntentOutcome, String> {
    evaluate_passive_intent_with_policy_inner(
        config,
        source,
        raw_text,
        url,
        page_title,
        policy,
        now,
        &[],
        &[],
    )
    .await
}

fn category_prompt_slug(cat: ReminderCategory) -> &'static str {
    match cat {
        ReminderCategory::AiQuota => "ai_quota",
        ReminderCategory::MeetingTodo => "meeting_todo",
        ReminderCategory::FuzzyTodo => "fuzzy_todo",
        ReminderCategory::PromoEvent => "promo_event",
        ReminderCategory::RecurringCheckin => "recurring_checkin",
        ReminderCategory::ProductWatch => "product_watch",
    }
}

#[allow(clippy::too_many_arguments)]
async fn evaluate_passive_intent_with_policy_inner(
    config: &LlmConfig,
    source: TaskSource,
    raw_text: &str,
    url: Option<&str>,
    page_title: Option<&str>,
    policy: &PassiveRoutingPolicy,
    now: DateTime<FixedOffset>,
    extra_keywords: &[String],
    disabled_categories: &[ReminderCategory],
) -> Result<PassiveIntentOutcome, String> {
    let sanitized_url = url
        .map(crate::models::sanitize_tracking_url)
        .filter(|s| !s.is_empty());
    let url = sanitized_url.as_deref();
    let default_interval_hours = policy.default_interval_hours;
    let lead_minutes = policy.lead_minutes;
    let text_snippet = extract_salient_snippet(raw_text, 2600);
    if text_snippet.is_empty() && page_title.unwrap_or("").trim().is_empty() {
        return Ok(PassiveIntentOutcome {
            worth_watching: false,
            reason: "内容为空".to_string(),
            task: None,
            extra_tasks: Vec::new(),
            force_pending_confirm: false,
        });
    }

    // 零门槛下载即用：未配置 API Key 且非本地模型端点时，直接使用 0 Token 本地智能分流引擎
    if !super::client::has_usable_llm_config(config) {
        return Ok(build_local_passive_suggestion_with_policy(
            source,
            &text_snippet,
            url,
            page_title,
            policy,
            now,
            extra_keywords,
        )
        .unwrap_or(PassiveIntentOutcome {
            worth_watching: false,
            reason: "未识别出明确活动或关注意图".to_string(),
            task: None,
            extra_tasks: Vec::new(),
            force_pending_confirm: false,
        }));
    }

    let disabled_hint = if disabled_categories.is_empty() {
        String::new()
    } else {
        let slugs: Vec<&'static str> = disabled_categories
            .iter()
            .copied()
            .map(category_prompt_slug)
            .collect();
        format!(
            "\n以下场景已被用户关闭，命中则直接设worth_watching=false:[{}]",
            slugs.join(",")
        )
    };

    let tz = now.offset().to_string();
    let sys = format!(
        "你是无感弱意图、AI额度刷新与待办智能分流器，只输出纯JSON。当前时间:{}({tz})\n\
        涵盖：AI额度/用量限额重置时间(如暗色网页OCR后的「重置时间：19:01」「每周限额 重置时间：11月23日11:01」，若同时有当前与每周多个重置时间优先取最近的)、聊天/邮件收到的待办/会议/截止、活动抢购/优惠券、每日/每周签到、以及在电商、视频(如B站数码评测前瞻)或图文资讯里提到的未上市新品/定档发售/降价商品。\n\
        分流规则：AI额度刷新设schedule_type=\"once\",no_lead_shift=true并填run_at(ISO8601含{tz})；\n\
        有明确未来时间(活动/会议/待办/视频中提到的正式开售时间)设schedule_type=\"once\",no_lead_shift=false并填run_at；\n\
        属每日/每周签到或定期工作设schedule_type=\"cron\"并填5位cron_expr；\n\
        无明确时间等待新品发售或降价设schedule_type=\"watch\"并填probe_type/target/rule（若来源为B站视频或资讯文章，有商城直链优先\"url_fetch\"，否则设\"agent_search\"，target填提炼后的产品型号/商品名而非视频链接）。\n\
        严格红线：宁缺毋滥、宁可漏报绝不误报！普通在售商品浏览、日常优惠券/满减/国补/百亿补贴/抽奖、新闻资讯、教程文档、搜索页、代码与AI对话讨论、网页导航栏词(首页/番剧/直播/动态/投稿)、过去发布与评论时间(发布于/2026-03-08/3天前)以及软件版本号(3.8/v2.1)一律设worth_watching=false。{disabled_hint}\n\
        格式:{{\"worth_watching\":bool,\"category\":\"ai_quota|meeting_todo|fuzzy_todo|promo_event|recurring_checkin|product_watch\",\"reason\":\"简短原因\",\"title\":\"标题\",\"schedule_type\":\"once|cron|watch\",\"run_at\":null,\"cron_expr\":null,\"no_lead_shift\":false,\"probe_type\":\"url_fetch|agent_search\",\"target\":\"URL或产品词\",\"rule\":\"触发条件\",\"keywords\":[\"词\"],\"check_interval_hours\":12,\"notify_message\":\"提醒正文\"}}",
        now.to_rfc3339()
    );
    let user_msg = format!(
        "source:{}\nurl:{}\ntitle:{}\ntext:{}",
        source.as_str(),
        url.unwrap_or(""),
        page_title.unwrap_or(""),
        text_snippet
    );

    let local_fallback = || {
        if matches!(source, TaskSource::PassiveScreen | TaskSource::PassiveClipboard) {
            build_local_passive_suggestion_with_policy(
                source,
                &text_snippet,
                url,
                page_title,
                policy,
                now,
                extra_keywords,
            )
        } else {
            None
        }
    };

    let raw = match super::client::request_llm_text(config, &sys, &user_msg, 320).await {
        Ok(r) => r,
        Err(err) => {
            if let Some(fallback) = local_fallback() {
                return Ok(fallback);
            }
            return Err(err);
        }
    };
    let parsed: RawPassiveIntentJson = match super::compile::extract_json_object(&raw)
        .and_then(|json_text| {
            serde_json::from_str::<RawPassiveIntentJson>(&json_text)
                .map_err(|e| format!("解析被动意图 JSON 失败: {e}"))
        }) {
        Ok(p) => p,
        Err(err) => {
            if let Some(fallback) = local_fallback() {
                return Ok(fallback);
            }
            return Err(err);
        }
    };

    if !parsed.worth_watching {
        if matches!(source, TaskSource::PassiveScreen | TaskSource::PassiveClipboard)
            && (has_quota_refresh_context(&text_snippet)
                || url
                    .map(|u| u.to_ascii_lowercase().contains("/usage"))
                    .unwrap_or(false))
        {
            if let Some(fallback) = local_fallback() {
                return Ok(fallback);
            }
        }
        return Ok(PassiveIntentOutcome {
            worth_watching: false,
            reason: if parsed.reason.trim().is_empty() {
                "low_intent".to_string()
            } else {
                parsed.reason.trim().to_string()
            },
            task: None,
            extra_tasks: Vec::new(),
            force_pending_confirm: false,
        });
    }

    let url_trimmed = url.map(str::trim).filter(|s| !s.is_empty());
    let is_media_url = url_trimmed
        .map(crate::sensors::clipboard::is_passive_media_or_news_url)
        .unwrap_or(false);
    let title = if parsed.title.trim().is_empty() {
        if is_media_url {
            clean_media_subject_title(&text_snippet, page_title, "关注产品动态提醒")
        } else {
            clean_passive_title(&text_snippet, page_title, "关注动态提醒")
        }
    } else {
        parsed.title.trim().chars().take(40).collect()
    };
    let sched_kind = parsed.schedule_type.trim().to_ascii_lowercase();

    // 分流 1：LLM 判定为定点时间（额度刷新按 grace 后延并带产品键 / 活动与线上线下会议支持双提醒）-> Once
    if sched_kind == "once" {
        if let Some(event_dt) = parsed
            .run_at
            .filter(|dt| *dt > now && (*dt - now) <= ChronoDuration::days(400))
        {
            let is_quota = parsed.no_lead_shift
                || has_quota_refresh_context(&title)
                || has_quota_refresh_context(&parsed.reason);
            if is_quota {
                let grace = policy.quota_refresh_grace_mins.min(10);
                let remind_dt = event_dt + ChronoDuration::minutes(i64::from(grace));
                let event_str = event_dt.format("%m-%d %H:%M").to_string();
                let remind_str = remind_dt.format("%H:%M").to_string();
                let (brand_key, _) =
                    extract_quota_brand_key_and_title(&text_snippet, page_title, url_trimmed);
                let reason = if grace > 0 {
                    format!("识别到额度于 {event_str} 重置，已设刷新后 {grace} 分钟（{remind_str}）提醒")
                } else if !parsed.reason.trim().is_empty() {
                    parsed.reason.trim().to_string()
                } else {
                    format!("时间 {event_str}，刚好刷新时准点提醒")
                };
                let notify_msg = if parsed.notify_message.trim().is_empty() {
                    format!("「{title}」已刷新恢复可用（{event_str} 重置）")
                } else {
                    parsed.notify_message.trim().to_string()
                };
                let mut actions = vec![Action::Notify {
                    message: notify_msg,
                    sound: true,
                }];
                if let Some(u) = url_trimmed {
                    actions.push(Action::Open {
                        target: u.to_string(),
                    });
                }
                let fp = compute_task_fingerprint(
                    &format!("{title}@{}", event_dt.format("%Y-%m-%dT%H:%M")),
                    url_trimmed,
                );
                let quota_snip = crate::passive_rules::pick_best_provenance_snippet(
                    &text_snippet,
                    &title,
                    &reason,
                );
                let prov = build_provenance(
                    source,
                    page_title,
                    url_trimmed,
                    &quota_snip,
                    &reason,
                    now,
                );
                let mut task = Task {
                    id: String::new(),
                    title: title.clone(),
                    enabled: true,
                    source,
                    status: TaskStatus::PendingConfirm,
                    fingerprint: Some(fp),
                    schedule: Schedule {
                        schedule_type: ScheduleType::Once,
                        expr: None,
                        run_at: Some(remind_dt),
                        timezone: "local".to_string(),
                        missed_policy: MissedPolicy::Skip,
                        check_interval_hours: None,
                        expires_at: None,
                        cooldown_hours: None,
                        holiday_mode: HolidayMode::None,
                        ..Default::default()
                    },
                    condition: None,
                    actions,
                    state: TaskState::default(),
                    suggest_reason: Some(reason.clone()),
                    category: Some(ReminderCategory::AiQuota),
                    companion_run_at: None,
                    group_id: None,
                    quota_brand_key: Some(brand_key),
                    needs_time_clarification: false,
                    priority: None,
                    provenance: Some(prov),
                };
                if validate_and_prepare_task(&mut task, now).is_ok() {
                    return Ok(PassiveIntentOutcome {
                        worth_watching: true,
                        reason,
                        task: Some(task),
                        extra_tasks: Vec::new(),
                        force_pending_confirm: false,
                    });
                }
            } else {
                let is_online = is_online_meeting_context(&title, url_trimmed)
                    || is_online_meeting_context(&parsed.reason, url_trimmed)
                    || is_online_meeting_context(&text_snippet, url_trimmed);
                let is_meeting = is_online
                    || is_meeting_or_travel_context(&title)
                    || is_meeting_or_travel_context(&parsed.reason)
                    || is_meeting_or_travel_context(&text_snippet);
                let eff_lead = if is_online {
                    policy.online_meeting_lead_minutes
                } else if is_meeting {
                    policy.meeting_lead_minutes
                } else {
                    lead_minutes
                };
                let once_snip = crate::passive_rules::pick_best_provenance_snippet(
                    &text_snippet,
                    &title,
                    &parsed.reason,
                );
                let prov = build_provenance(
                    source,
                    page_title,
                    url_trimmed,
                    &once_snip,
                    &parsed.reason,
                    now,
                );
                if let Some(mut outcome) = build_once_event_outcome(
                    source,
                    title.clone(),
                    event_dt,
                    url_trimmed,
                    eff_lead,
                    policy.event_dual_reminder,
                    is_meeting,
                    is_online,
                    is_meeting,
                    Some(&parsed.notify_message),
                    Some(&parsed.reason),
                    prov,
                    false,
                    now,
                ) {
                    if is_media_url && !is_meeting {
                        let has_strong_sale = ["开抢", "抢购", "秒杀", "发售", "开售", "预售", "放票", "二开", "开服", "公测", "前瞻直播", "直播预告"]
                            .iter()
                            .any(|kw| title.contains(kw) || parsed.reason.contains(kw));
                        if !has_strong_sale {
                            outcome.force_pending_confirm = true;
                        }
                    }
                    return Ok(outcome);
                }
            }
        }
        // run_at 缺失或过期时尝试本地规则补救
        if let Some(fallback) = build_local_passive_suggestion_with_policy(
            source,
            &text_snippet,
            url,
            page_title,
            policy,
            now,
            extra_keywords,
        ) {
            return Ok(fallback);
        }
    }

    // 分流 2：LLM 判定为周期性签到/打卡 -> Cron 循环提醒
    if sched_kind == "cron" {
        if let Some(raw_expr) = parsed.cron_expr.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            let notify_msg = if parsed.notify_message.trim().is_empty() {
                format!("别忘了「{title}」")
            } else {
                parsed.notify_message.trim().to_string()
            };
            let reason = if parsed.reason.trim().is_empty() {
                format!("发现周期性事项「{title}」")
            } else {
                parsed.reason.trim().to_string()
            };
            let mut actions = vec![Action::Notify {
                message: notify_msg,
                sound: true,
            }];
            if let Some(u) = url_trimmed {
                actions.push(Action::Open {
                    target: u.to_string(),
                });
            }
            let fp = compute_task_fingerprint(&title, url_trimmed);
            let cron_snip = crate::passive_rules::pick_best_provenance_snippet(
                &text_snippet,
                &title,
                &reason,
            );
            let prov = build_provenance(
                source,
                page_title,
                url_trimmed,
                &cron_snip,
                &reason,
                now,
            );
            let mut task = Task {
                id: String::new(),
                title: title.clone(),
                enabled: true,
                source,
                status: TaskStatus::PendingConfirm,
                fingerprint: Some(fp),
                schedule: Schedule {
                    schedule_type: ScheduleType::Cron,
                    expr: Some(raw_expr.to_string()),
                    run_at: None,
                    timezone: "local".to_string(),
                    missed_policy: MissedPolicy::Skip,
                    check_interval_hours: None,
                    expires_at: None,
                    cooldown_hours: None,
                    holiday_mode: HolidayMode::None,
                    ..Default::default()
                },
                condition: None,
                actions,
                state: TaskState::default(),
                suggest_reason: Some(reason.clone()),
                category: Some(parsed.category.unwrap_or(ReminderCategory::RecurringCheckin)),
                companion_run_at: None,
                group_id: None,
                quota_brand_key: None,
                needs_time_clarification: false,
                priority: None,
                provenance: Some(prov),
            };
            if validate_and_prepare_task(&mut task, now).is_ok() {
                return Ok(PassiveIntentOutcome {
                    worth_watching: true,
                    reason,
                    task: Some(task),
                    extra_tasks: Vec::new(),
                    force_pending_confirm: false,
                });
            }
        }
    }

    // 分流 3：条件监控 Watch（视频/图文带电商直链优先免费 UrlFetch，否则低频 AgentSearch）
    let direct_shop_url = crate::sensors::clipboard::extract_direct_commerce_url(&text_snippet);
    if direct_shop_url.is_none()
        && crate::passive_rules::is_non_watchable_private_or_doc_context(url_trimmed, page_title)
    {
        return Ok(PassiveIntentOutcome {
            worth_watching: false,
            reason: "low_signal_context".to_string(),
            task: None,
            extra_tasks: Vec::new(),
            force_pending_confirm: false,
        });
    }
    let probe_type = if is_media_url && direct_shop_url.is_some() {
        ProbeType::UrlFetch
    } else if is_media_url || parsed.probe_type.trim().eq_ignore_ascii_case("agent_search") {
        ProbeType::AgentSearch
    } else if url_trimmed.is_some()
        || parsed.target.trim().starts_with("http://")
        || parsed.target.trim().starts_with("https://")
    {
        ProbeType::UrlFetch
    } else {
        ProbeType::AgentSearch
    };

    let target = if probe_type == ProbeType::UrlFetch {
        if is_media_url {
            direct_shop_url.unwrap_or_else(|| parsed.target.trim().to_string())
        } else {
            url_trimmed
                .map(str::to_string)
                .filter(|_| !parsed.target.trim().starts_with("http"))
                .unwrap_or_else(|| {
                    let t = parsed.target.trim();
                    if t.is_empty() {
                        url_trimmed.unwrap_or("").to_string()
                    } else {
                        t.to_string()
                    }
                })
        }
    } else {
        let t = parsed.target.trim();
        if t.is_empty() || t.starts_with("http://") || t.starts_with("https://") {
            clean_media_subject_title(&text_snippet, page_title, &title)
        } else {
            t.to_string()
        }
    };

    let rule = if parsed.rule.trim().is_empty() {
        "页面出现可购买、开售或价格满足预期".to_string()
    } else {
        parsed.rule.trim().to_string()
    };

    let notify_msg = if parsed.notify_message.trim().is_empty() {
        format!("「{title}」条件已满足")
    } else {
        parsed.notify_message.trim().to_string()
    };

    let mut actions = vec![Action::Notify {
        message: notify_msg,
        sound: true,
    }];
    if let Some(open_url) = url_trimmed.or_else(|| {
        (target.starts_with("http://") || target.starts_with("https://")).then_some(target.as_str())
    }) {
        actions.push(Action::Open {
            target: open_url.to_string(),
        });
    }

    let reason = if parsed.reason.trim().is_empty() {
        format!("发现你关注「{title}」")
    } else {
        parsed.reason.trim().to_string()
    };

    let (check_h, expires_at) = if probe_type == ProbeType::AgentSearch {
        (
            policy.agent_search_interval_hours.clamp(6, 168),
            Some(now + ChronoDuration::days(i64::from(policy.agent_search_ttl_days.clamp(1, 180)))),
        )
    } else {
        (
            parsed
                .check_interval_hours
                .unwrap_or(default_interval_hours)
                .clamp(1, 168),
            None,
        )
    };

    let fp = compute_task_fingerprint(&title, Some(&target));
    let watch_snip = crate::passive_rules::pick_best_provenance_snippet(
        &text_snippet,
        &title,
        &reason,
    );
    let prov = build_provenance(
        source,
        page_title,
        url_trimmed,
        &watch_snip,
        &reason,
        now,
    );
    let mut task = Task {
        id: String::new(),
        title,
        enabled: true,
        source,
        status: TaskStatus::PendingConfirm,
        fingerprint: Some(fp),
        schedule: Schedule {
            schedule_type: ScheduleType::Watch,
            expr: None,
            run_at: None,
            timezone: "local".to_string(),
            missed_policy: MissedPolicy::Skip,
            check_interval_hours: Some(check_h),
            expires_at,
            cooldown_hours: Some(24),
            holiday_mode: HolidayMode::None,
            ..Default::default()
        },
        condition: Some(WatchCondition {
            probe_type,
            target,
            rule,
            keywords: parsed.keywords,
            trigger_mode: TriggerMode::OneShot,
            ..Default::default()
        }),
        actions,
        state: TaskState::default(),
        suggest_reason: Some(reason.clone()),
        category: Some(parsed.category.unwrap_or(ReminderCategory::ProductWatch)),
        companion_run_at: None,
        group_id: None,
        quota_brand_key: None,
        needs_time_clarification: false,
        priority: None,
        provenance: Some(prov),
    };
    validate_and_prepare_task(&mut task, now)?;

    Ok(PassiveIntentOutcome {
        worth_watching: true,
        reason,
        task: Some(task),
        extra_tasks: Vec::new(),
        force_pending_confirm: false,
    })
}

fn prune_disabled_outcome(
    sensors_cfg: &crate::config::SensorsConfig,
    source: TaskSource,
    outcome: PassiveIntentOutcome,
) -> PassiveIntentOutcome {
    if !outcome.worth_watching {
        return outcome;
    }
    if let Some(ref task) = outcome.task {
        let cat = infer_task_category(task);
        if sensors_cfg.resolve_category_decision(source, cat) == CategoryPolicy::Off {
            return PassiveIntentOutcome {
                worth_watching: false,
                reason: "category_disabled".to_string(),
                task: None,
                extra_tasks: Vec::new(),
                force_pending_confirm: false,
            };
        }
    }
    outcome
}

/// 统一被动感知费用守门入口：
/// 1) 屏蔽来源与 15 分钟负结果/撤销负缓存直接跳过
/// 2) 开启 `local_first` 或无可用远程 LLM 时优先走 0 Token 本地智能分流（命中即返，已关闭场景 0 Token 剪枝不回退远程 LLM）
/// 3) 确需调用远程 LLM 时受每日调用上限（0 = 纯本地模式）与最小冷却间隔保护
#[allow(clippy::too_many_arguments)]
pub async fn evaluate_passive_intent_guarded(
    config: &LlmConfig,
    sensors_cfg: &crate::config::SensorsConfig,
    fatigue: &crate::fatigue::FatigueEngine,
    source: TaskSource,
    raw_text: &str,
    url: Option<&str>,
    page_title: Option<&str>,
    default_interval_hours: u32,
    lead_minutes: u32,
    now: DateTime<FixedOffset>,
    bypass_budget: bool,
) -> Result<PassiveIntentOutcome, String> {
    let sanitized_url = url
        .map(crate::models::sanitize_tracking_url)
        .filter(|s| !s.is_empty());
    let url = sanitized_url.as_deref();

    if sensors_cfg.is_source_blocked_by_rules(url, page_title, None) {
        return Ok(PassiveIntentOutcome {
            worth_watching: false,
            reason: "source_blocked".to_string(),
            task: None,
            extra_tasks: Vec::new(),
            force_pending_confirm: false,
        });
    }

    let policy = PassiveRoutingPolicy {
        default_interval_hours,
        lead_minutes,
        meeting_lead_minutes: sensors_cfg.meeting_lead_minutes.clamp(0, 120),
        online_meeting_lead_minutes: sensors_cfg.online_meeting_lead_minutes.clamp(0, 60),
        quota_refresh_grace_mins: sensors_cfg.quota_refresh_grace_mins.min(10),
        event_dual_reminder: sensors_cfg.event_dual_reminder,
        agent_search_interval_hours: 24,
        agent_search_ttl_days: 30,
    };

    let text_snippet = extract_salient_snippet(raw_text, 2600);
    if text_snippet.is_empty() && page_title.unwrap_or("").trim().is_empty() {
        return Ok(PassiveIntentOutcome {
            worth_watching: false,
            reason: "内容为空".to_string(),
            task: None,
            extra_tasks: Vec::new(),
            force_pending_confirm: false,
        });
    }

    let neg_key = crate::models::sha256_hex(&format!(
        "{}|{}|{}|{}",
        source.as_str(),
        url.unwrap_or("").trim(),
        page_title.unwrap_or("").trim(),
        text_snippet
    ));
    let short_neg_key = crate::models::sha256_hex(&format!(
        "{}|{}|{}|{}",
        source.as_str(),
        url.unwrap_or("").trim(),
        page_title.unwrap_or("").trim(),
        crate::models::clip_snippet(&text_snippet, 180).unwrap_or_default()
    ));

    if !bypass_budget
        && (fatigue.is_recent_negative(&neg_key, now)
            || fatigue.is_recent_negative(&short_neg_key, now))
    {
        return Ok(PassiveIntentOutcome {
            worth_watching: false,
            reason: "negative_cached".to_string(),
            task: None,
            extra_tasks: Vec::new(),
            force_pending_confirm: false,
        });
    }

    let usable_llm = super::client::has_usable_llm_config(config);
    let is_quota_fast_path = crate::passive_rules::has_quota_refresh_context(&text_snippet)
        || url.is_some_and(|u| {
            let low = u.to_ascii_lowercase();
            low.contains("/usage") || low.contains("/limits") || low.contains("/quota")
        });
    if !is_quota_fast_path
        && (crate::passive_rules::is_low_signal_browse_or_search_url(url)
            || crate::passive_rules::is_non_watchable_private_or_doc_context(url, page_title))
    {
        return Ok(PassiveIntentOutcome {
            worth_watching: false,
            reason: "low_signal_context".to_string(),
            task: None,
            extra_tasks: Vec::new(),
            force_pending_confirm: false,
        });
    }
    if config.local_first || !usable_llm || is_quota_fast_path {
        if let Some(local_out) = build_local_passive_suggestion_with_policy(
            source,
            &text_snippet,
            url,
            page_title,
            &policy,
            now,
            &sensors_cfg.screen_extra_keywords,
        ) {
            return Ok(prune_disabled_outcome(sensors_cfg, source, local_out));
        }
        if !usable_llm {
            if !bypass_budget {
                fatigue.record_negative(&neg_key, now);
            }
            return Ok(PassiveIntentOutcome {
                worth_watching: false,
                reason: "未识别出明确活动或关注意图".to_string(),
                task: None,
                extra_tasks: Vec::new(),
                force_pending_confirm: false,
            });
        }
    }

    if !bypass_budget {
        if let Err(code) = fatigue.try_acquire_passive_llm(
            sensors_cfg.passive_llm_cooldown_secs,
            sensors_cfg.passive_llm_daily_limit,
            now,
        ) {
            return Ok(PassiveIntentOutcome {
                worth_watching: false,
                reason: code.to_string(),
                task: None,
                extra_tasks: Vec::new(),
                force_pending_confirm: false,
            });
        }
    }

    let disabled_cats = sensors_cfg.scene_policies.disabled_categories();
    let outcome = evaluate_passive_intent_with_policy_inner(
        config,
        source,
        &text_snippet,
        url,
        page_title,
        &policy,
        now,
        &sensors_cfg.screen_extra_keywords,
        &disabled_cats,
    )
    .await?;
    let outcome = prune_disabled_outcome(sensors_cfg, source, outcome);

    if !outcome.worth_watching && !bypass_budget && outcome.reason != "category_disabled" {
        fatigue.record_negative(&neg_key, now);
    }

    Ok(outcome)
}

