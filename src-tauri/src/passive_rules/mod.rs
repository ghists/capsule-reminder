#[cfg(test)]
mod benchmark_tests;
mod datetime;
mod provenance;
mod quota;
mod text_filters;
#[cfg(test)]
mod tests;

pub use provenance::build_provenance;
pub(crate) use provenance::{extract_salient_snippet, pick_best_provenance_snippet};
use provenance::extract_watch_matched_snippet;

pub(crate) use quota::{extract_quota_brand_key_and_title, has_quota_refresh_context};
use quota::{apply_quota_subpool_identity, extract_quota_base_brand_and_label, extract_quota_candidates};

pub(crate) use text_filters::{
    clean_media_subject_title, clean_passive_title, is_finance_or_politics_news_context,
    is_low_signal_browse_or_search_url, is_meeting_or_travel_context,
    is_non_watchable_private_or_doc_context, is_online_meeting_context,
};
use text_filters::{
    clean_todo_line_title, has_watch_only_intent, is_entertainment_livestream_url,
    is_generic_chat_or_app_title, is_known_commerce_watch_url, is_llm_code_like_line,
    is_llm_past_tense_line,
};

use datetime::{
    apply_lead_minutes, contains_relative_day_word, detect_chat_date_anchor,
    extract_fuzzy_todo_line, extract_local_cron_suggestion, extract_local_event_datetime,
    local_dt_from_parts,
};

use crate::models::{
    compute_task_fingerprint, validate_and_prepare_task, Action, HolidayMode, MissedPolicy,
    ProbeType, ReminderCategory, Schedule, ScheduleType, Task, TaskProvenance, TaskSource,
    TaskState, TaskStatus, TriggerMode, WatchCondition,
};
use chrono::{DateTime, Duration as ChronoDuration, FixedOffset};
use regex::Regex;
use std::sync::OnceLock;

/// V2 被动意图抽取输出
#[derive(Debug, Clone)]
pub struct PassiveIntentOutcome {
    pub worth_watching: bool,
    pub reason: String,
    pub task: Option<Task>,
    /// 当多模型面板同时有多个子池需要独立排期时（如 Antigravity 的 Gemini 与 Claude/GPT 均已耗尽），存放第 2 条起附加任务
    pub extra_tasks: Vec<Task>,
    /// 命中历史聊天日期重算或模糊时间澄清时，强制进入待确认轻建议，防止静默误设
    pub force_pending_confirm: bool,
}

/// 智能分流高级策略参数（控制额度缓冲时间、线上/线下会议提前量、双提醒与 AgentSearch 成本护栏）
#[derive(Debug, Clone, Copy)]
pub struct PassiveRoutingPolicy {
    pub default_interval_hours: u32,
    pub lead_minutes: u32,
    pub meeting_lead_minutes: u32,
    pub online_meeting_lead_minutes: u32,
    pub quota_refresh_grace_mins: u32,
    pub event_dual_reminder: bool,
    pub agent_search_interval_hours: u32,
    pub agent_search_ttl_days: u32,
}

impl Default for PassiveRoutingPolicy {
    fn default() -> Self {
        Self {
            default_interval_hours: 12,
            lead_minutes: 5,
            meeting_lead_minutes: 15,
            online_meeting_lead_minutes: 5,
            quota_refresh_grace_mins: 1,
            event_dual_reminder: true,
            agent_search_interval_hours: 24,
            agent_search_ttl_days: 30,
        }
    }
}


#[derive(Debug, Default, Clone)]
struct EventContextDetails {
    meeting_code: Option<String>,
    meeting_code_display: Option<String>,
    meeting_password: Option<String>,
    pickup_code: Option<String>,
    room_or_seat: Option<String>,
    neighbor_url: Option<String>,
    subject_override: Option<String>,
    is_tencent_meeting: bool,
}

impl EventContextDetails {
    fn format_notify_suffix(&self) -> String {
        let mut parts = Vec::new();
        if let Some(ref code) = self.meeting_code_display {
            parts.push(format!("会议号 {code}"));
        }
        if let Some(ref pwd) = self.meeting_password {
            parts.push(format!("密码 {pwd}"));
        }
        if let Some(ref pickup) = self.pickup_code {
            parts.push(format!("取件码 {pickup}"));
        }
        if let Some(ref room) = self.room_or_seat {
            parts.push(room.clone());
        }
        if parts.is_empty() {
            String::new()
        } else {
            format!("｜{}", parts.join(" · "))
        }
    }
}

fn is_meeting_end_time_line(line: &str) -> bool {
    static RE_END: OnceLock<Regex> = OnceLock::new();
    let re = RE_END.get_or_init(|| {
        Regex::new(r"(?i)^\s*(?:会议)?(?:结束时间|结束于|End\s*Time|Ends?\s*at)\s*[:：]?\s*").unwrap()
    });
    re.is_match(line)
}

fn is_generic_meeting_time_label(title: &str) -> bool {
    let raw = title
        .trim()
        .trim_matches(|c: char| matches!(c, ':' | '：' | '-' | '—' | ' '));
    let only_datetime_chars = !raw.is_empty()
        && raw.chars().all(|c| {
            c.is_ascii_digit()
                || matches!(
                    c,
                    '-' | ':' | '：' | '/' | '.' | ' ' | '年' | '月' | '日' | '号' | '点' | '时' | '分' | '周' | '一' | '二' | '三' | '四' | '五' | '六' | '天' | '上' | '下' | '午' | '早' | '晚'
                )
        });
    if only_datetime_chars {
        return true;
    }
    let t = raw.to_ascii_lowercase();
    t.chars().count() <= 4
        || matches!(
            t.as_str(),
            "会议时间" | "开始时间" | "会议开始时间" | "腾讯会议" | "飞书会议" | "钉钉会议" | "时间" | "日程时间"
        )
        || t.starts_with("开始时间")
        || t.starts_with("会议时间")
}

fn format_meeting_code_display(digits: &str) -> String {
    match digits.len() {
        9 => format!("{}-{}-{}", &digits[0..3], &digits[3..6], &digits[6..9]),
        10 => format!("{}-{}-{}", &digits[0..3], &digits[3..6], &digits[6..10]),
        11 => format!("{}-{}-{}", &digits[0..3], &digits[3..7], &digits[7..11]),
        _ => digits.to_string(),
    }
}

fn extract_neighbor_event_details(
    clean_lines: &[&str],
    center_idx: usize,
    existing_url: Option<&str>,
    now: DateTime<FixedOffset>,
) -> EventContextDetails {
    static RE_MEETING_CODE: OnceLock<Regex> = OnceLock::new();
    static RE_MEETING_PWD: OnceLock<Regex> = OnceLock::new();
    static RE_PICKUP_CODE: OnceLock<Regex> = OnceLock::new();
    static RE_LOCATION: OnceLock<Regex> = OnceLock::new();
    static RE_TRAIN_OR_FLIGHT: OnceLock<Regex> = OnceLock::new();
    static RE_URL: OnceLock<Regex> = OnceLock::new();
    static RE_SUBJECT: OnceLock<Regex> = OnceLock::new();

    let re_code = RE_MEETING_CODE.get_or_init(|| {
        Regex::new(r"(?i)(?:腾讯会议|会议号|会议\s*ID|Meeting\s*ID)\s*[:：#]?\s*(\d{3}[\s\-]?\d{3}[\s\-]?\d{3,5})").unwrap()
    });
    let re_pwd = RE_MEETING_PWD.get_or_init(|| {
        Regex::new(r"(?i)(?:入会密码|会议密码|会议口令|入会口令|passcode)\s*[:：]?\s*([A-Za-z0-9]{4,12})").unwrap()
    });
    let re_pickup = RE_PICKUP_CODE.get_or_init(|| {
        Regex::new(r"(?i)(?:取件码|提货码|取餐码|取货码)\s*[:：为是]?\s*([A-Za-z0-9]+(?:-[A-Za-z0-9]+){0,3})").unwrap()
    });
    let re_loc = RE_LOCATION.get_or_init(|| {
        Regex::new(r"(?:会议室|会议地点|地点|教室|位置)\s*[:：]?\s*([^\s，,。；;]{2,22})").unwrap()
    });
    let re_transport = RE_TRAIN_OR_FLIGHT.get_or_init(|| {
        Regex::new(r"([GDZKTCL]\d{1,4}(?:\s*次)?(?:\s*\d{1,2}车\s*\d{1,2}[A-F]?)?|\b(?:MU|CA|CZ|HU|FM|MF|ZH|3U|SC|9C)\d{3,4}\b)").unwrap()
    });
    let re_url = RE_URL.get_or_init(|| Regex::new(r"https?://\S+").unwrap());
    let re_subject = RE_SUBJECT.get_or_init(|| {
        Regex::new(r"^\s*(?:会议主题|日程主题|会议名称|主题)\s*[:：]\s*(.+)$").unwrap()
    });

    let mut candidate_indices: Vec<usize> = Vec::new();
    if center_idx < clean_lines.len() {
        candidate_indices.push(center_idx);
        let min_up = center_idx.saturating_sub(4);
        for i in (min_up..center_idx).rev() {
            let line = clean_lines[i];
            if detect_chat_date_anchor(&[line, ""], 1, now).is_some() {
                break;
            }
            if !is_meeting_end_time_line(line) && extract_local_event_datetime(line, now).is_some() {
                break;
            }
            candidate_indices.push(i);
        }
        let max_down = (center_idx + 4).min(clean_lines.len().saturating_sub(1));
        for i in (center_idx + 1)..=max_down {
            let line = clean_lines[i];
            if detect_chat_date_anchor(&[line, ""], 1, now).is_some() {
                break;
            }
            if !is_meeting_end_time_line(line) && extract_local_event_datetime(line, now).is_some() {
                break;
            }
            candidate_indices.push(i);
        }
    }

    let mut details = EventContextDetails::default();
    let mut card_has_tencent = false;
    let mut card_has_other_vc = false;

    for &idx in &candidate_indices {
        let line = clean_lines[idx];
        let low = line.to_ascii_lowercase();
        if line.contains("腾讯会议") || low.contains("wemeet") || low.contains("voov") {
            card_has_tencent = true;
        }
        if line.contains("飞书")
            || line.contains("钉钉")
            || low.contains("zoom")
            || low.contains("teams")
            || low.contains("feishu")
            || low.contains("dingtalk")
        {
            card_has_other_vc = true;
        }

        if details.meeting_code.is_none() {
            if let Some(cap) = re_code.captures(line) {
                if let Some(raw_m) = cap.get(1) {
                    let digits: String = raw_m.as_str().chars().filter(|c| c.is_ascii_digit()).collect();
                    if (9..=11).contains(&digits.len()) {
                        details.meeting_code_display = Some(format_meeting_code_display(&digits));
                        details.meeting_code = Some(digits);
                    }
                }
            }
        }
        if details.pickup_code.is_none() {
            if let Some(cap) = re_pickup.captures(line) {
                if let Some(m) = cap.get(1) {
                    let v = m.as_str().trim();
                    if (3..=18).contains(&v.len()) {
                        details.pickup_code = Some(v.to_string());
                    }
                }
            }
        }
        if details.room_or_seat.is_none() {
            if let Some(cap) = re_loc.captures(line) {
                if let Some(m) = cap.get(1) {
                    let v = m.as_str().trim();
                    if !v.starts_with("http") {
                        details.room_or_seat = Some(format!("地点 {v}"));
                    }
                }
            } else if let Some(cap) = re_transport.captures(line) {
                if let Some(m) = cap.get(1) {
                    let v = m.as_str().split_whitespace().collect::<Vec<_>>().join(" ");
                    details.room_or_seat = Some(v);
                }
            }
        }
        if existing_url.is_none() && details.neighbor_url.is_none() {
            if let Some(m) = re_url.find(line) {
                let sanitized = crate::models::sanitize_tracking_url(m.as_str());
                if !sanitized.is_empty() {
                    details.neighbor_url = Some(sanitized);
                }
            }
        }
    }

    let is_meeting_ctx = details.meeting_code.is_some()
        || card_has_tencent
        || card_has_other_vc
        || existing_url
            .or(details.neighbor_url.as_deref())
            .is_some_and(|u| is_online_meeting_context("", Some(u)));

    if is_meeting_ctx {
        for &idx in &candidate_indices {
            if let Some(cap) = re_pwd.captures(clean_lines[idx]) {
                if let Some(m) = cap.get(1) {
                    details.meeting_password = Some(m.as_str().to_string());
                    break;
                }
            }
        }
    }

    if details.meeting_code.is_some() && (card_has_tencent || !card_has_other_vc) {
        details.is_tencent_meeting = true;
    }

    // 仅向上 1..=3 行搜寻主题行
    let min_subj = center_idx.saturating_sub(3);
    for i in (min_subj..center_idx).rev() {
        let line = clean_lines[i];
        if detect_chat_date_anchor(&[line, ""], 1, now).is_some() {
            break;
        }
        if !is_meeting_end_time_line(line) && extract_local_event_datetime(line, now).is_some() {
            break;
        }
        if let Some(cap) = re_subject.captures(line) {
            if let Some(m) = cap.get(1) {
                let subj = m.as_str().trim();
                if subj.chars().count() >= 2 {
                    details.subject_override = Some(subj.chars().take(26).collect());
                    break;
                }
            }
        }
    }

    details
}

/// 统一构建 Once 定时活动/会议/待办结果（支持提前准备 + 准点开始双提醒伴生排期）
#[allow(clippy::too_many_arguments)]
pub(crate) fn build_once_event_outcome(
    source: TaskSource,
    base_title: String,
    event_dt: DateTime<FixedOffset>,
    clean_url: Option<&str>,
    eff_lead: u32,
    dual_enabled: bool,
    is_meeting: bool,
    is_online_meeting: bool,
    is_chat_todo: bool,
    custom_notify: Option<&str>,
    custom_reason: Option<&str>,
    provenance: TaskProvenance,
    force_pending_confirm: bool,
    now: DateTime<FixedOffset>,
) -> Option<PassiveIntentOutcome> {
    let (remind_dt, shifted) = apply_lead_minutes(event_dt, eff_lead, now);
    let event_str = event_dt.format("%m-%d %H:%M").to_string();
    let companion_run_at = (shifted && dual_enabled).then_some(event_dt);
    let task_title = if companion_run_at.is_some() {
        format!("{base_title}（提前{eff_lead}分钟）")
    } else {
        base_title.clone()
    };

    let kind_label = if is_online_meeting {
        "线上会议时间"
    } else if is_meeting {
        "会议/日程时间"
    } else if is_chat_todo {
        "待办时间"
    } else {
        "活动时间"
    };

    let reason = if let Some(cr) = custom_reason.map(str::trim).filter(|s| !s.is_empty()) {
        if companion_run_at.is_some() {
            format!("{cr}（双提醒：提前 {eff_lead} 分钟 + {event_str} 准点）")
        } else if shifted {
            format!("{cr}（已提前 {eff_lead} 分钟提醒）")
        } else {
            cr.to_string()
        }
    } else if companion_run_at.is_some() {
        format!("识别到{kind_label} {event_str}，已设双提醒（提前 {eff_lead} 分钟 + 准点）")
    } else if shifted {
        format!("识别到{kind_label} {event_str}，已提前 {eff_lead} 分钟提醒")
    } else {
        format!("识别到{kind_label} {event_str}，可到点提醒")
    };

    let notify_msg = if let Some(cn) = custom_notify.map(str::trim).filter(|s| !s.is_empty()) {
        cn.to_string()
    } else if shifted {
        if is_online_meeting {
            format!("「{base_title}」将在 {eff_lead} 分钟后（{event_str}）开始，请准备入会")
        } else if is_meeting {
            format!("「{base_title}」将在 {eff_lead} 分钟后（{event_str}）开始，请提前准备或出发")
        } else {
            format!("「{base_title}」将在 {eff_lead} 分钟后（{event_str}）开始")
        }
    } else {
        format!("「{base_title}」已到预定时间（{event_str}）")
    };

    let mut actions = vec![Action::Notify {
        message: notify_msg,
        sound: true,
    }];
    if let Some(u) = clean_url {
        actions.push(Action::Open {
            target: u.to_string(),
        });
    }

    let fp = compute_task_fingerprint(
        &format!("{base_title}::lead@{}", event_dt.format("%Y-%m-%dT%H:%M")),
        clean_url,
    );
    let mut final_prov = provenance;
    final_prov.rule_reason = Some(reason.clone());
    let mut task = Task {
        id: String::new(),
        title: task_title,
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
        companion_run_at,
        group_id: None,
        quota_brand_key: None,
        needs_time_clarification: false,
        priority: None,
        category: Some(if is_chat_todo || is_meeting {
            ReminderCategory::MeetingTodo
        } else {
            ReminderCategory::PromoEvent
        }),
        provenance: Some(final_prov),
    };
    if validate_and_prepare_task(&mut task, now).is_ok() {
        Some(PassiveIntentOutcome {
            worth_watching: true,
            reason,
            task: Some(task),
            extra_tasks: Vec::new(),
            force_pending_confirm,
        })
    } else {
        None
    }
}

/// 纯本地 0 Token 智能分流引擎（向下兼容无自定义关键词入口）
#[cfg(test)]
pub fn build_local_passive_suggestion(
    source: TaskSource,
    raw_text: &str,
    url: Option<&str>,
    page_title: Option<&str>,
    default_interval_hours: u32,
    lead_minutes: u32,
    now: DateTime<FixedOffset>,
) -> Option<PassiveIntentOutcome> {
    let policy = PassiveRoutingPolicy {
        default_interval_hours,
        lead_minutes,
        ..Default::default()
    };
    build_local_passive_suggestion_with_policy(source, raw_text, url, page_title, &policy, now, &[])
}

/// 纯本地 0 Token 智能分流引擎完整版（支持额度去重、历史聊天校准、线上/线下区分、模糊待办询问与媒体链接优化）
pub fn build_local_passive_suggestion_with_policy(
    source: TaskSource,
    raw_text: &str,
    url: Option<&str>,
    page_title: Option<&str>,
    policy: &PassiveRoutingPolicy,
    now: DateTime<FixedOffset>,
    extra_keywords: &[String],
) -> Option<PassiveIntentOutcome> {
    let lead_minutes = policy.lead_minutes;
    let trimmed = raw_text.trim();
    if trimmed.is_empty() && page_title.unwrap_or("").trim().is_empty() {
        return None;
    }

    let clean_url_owned = url
        .map(crate::models::sanitize_tracking_url)
        .filter(|s| !s.is_empty());
    let clean_url = clean_url_owned.as_deref();
    let clean_lines: Vec<&str> = trimmed
        .lines()
        .map(str::trim)
        .filter(|l| {
            !l.is_empty()
                && !is_llm_code_like_line(l)
                && !crate::sensors::clipboard::is_ui_chrome_or_metadata_line(l)
        })
        .collect();
    let non_past_entries: Vec<(usize, &str)> = clean_lines
        .iter()
        .enumerate()
        .filter(|(_, l)| !is_llm_past_tense_line(l))
        .map(|(i, l)| (i, *l))
        .collect();
    let non_past_lines: Vec<&str> = non_past_entries.iter().map(|(_, l)| *l).collect();
    let clean_body = clean_lines.join("\n");
    let non_past_body = non_past_lines.join("\n");

    let combined = match page_title {
        Some(t) if !t.trim().is_empty() => format!("{}\n{}", t.trim(), clean_body),
        _ => clean_body.clone(),
    };

    // 0. 优先识别：AI 额度/配额刷新（支持多模型子池拆分 + 耗尽度 0% 优先 + 同品牌原位覆写）
    let has_usage_url = clean_url
        .map(|u| {
            let low = u.to_ascii_lowercase();
            low.contains("/usage") || low.contains("/limits") || low.contains("/quota")
        })
        .unwrap_or(false);
    if has_quota_refresh_context(&combined) || has_usage_url {
        let (base_key, base_label) =
            extract_quota_base_brand_and_label(&combined, page_title, clean_url);
        let is_multi_model_host =
            matches!(base_key.as_str(), "antigravity" | "cursor" | "windsurf" | "trae");
        let candidates = extract_quota_candidates(&clean_lines, &combined, is_multi_model_host, now);
        if candidates.is_empty() {
            return None;
        }
        let grace = policy.quota_refresh_grace_mins.min(10);
        let mut built: Vec<(Task, String)> = Vec::new();
        for cand in candidates {
            let remind_dt = cand.reset_dt + ChronoDuration::minutes(i64::from(grace));
            let (brand_key, title) =
                apply_quota_subpool_identity(&base_key, &base_label, cand.subpool);
            let reset_str = cand.reset_dt.format("%m-%d %H:%M").to_string();
            let remind_str = remind_dt.format("%H:%M").to_string();
            let pct_hint = cand
                .remaining_pct
                .map(|r| format!("（剩余 {r}%）"))
                .unwrap_or_default();
            let reason = if grace > 0 {
                format!(
                    "识别到额度{pct_hint}将在 {} 重置（{reset_str}），已设刷新后 {grace} 分钟（{remind_str}）提醒",
                    cand.desc
                )
            } else {
                format!(
                    "识别到额度{pct_hint}将在 {} 重置（{reset_str}），刚好刷新时准点提醒",
                    cand.desc
                )
            };
            let mut actions = vec![Action::Notify {
                message: format!("「{title}」已刷新恢复可用（{reset_str} 重置）"),
                sound: true,
            }];
            if let Some(u) = clean_url {
                actions.push(Action::Open {
                    target: u.to_string(),
                });
            }
            let cycle_fp = compute_task_fingerprint(
                &format!("{title}@{}", cand.reset_dt.format("%Y-%m-%dT%H:%M")),
                None,
            );
            let prov = build_provenance(
                source,
                page_title,
                clean_url,
                &cand.snippet,
                &reason,
                now,
            );
            let mut task = Task {
                id: String::new(),
                title,
                enabled: true,
                source,
                status: TaskStatus::PendingConfirm,
                fingerprint: Some(cycle_fp),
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
                companion_run_at: None,
                group_id: None,
                quota_brand_key: Some(brand_key),
                needs_time_clarification: false,
                priority: None,
                category: Some(ReminderCategory::AiQuota),
                provenance: Some(prov),
            };
            if validate_and_prepare_task(&mut task, now).is_ok() {
                built.push((task, reason));
            }
        }
        return if !built.is_empty() {
            let mut iter = built.into_iter();
            let (primary_task, primary_reason) = iter.next().unwrap();
            let extra_tasks = iter.map(|(t, _)| t).collect();
            Some(PassiveIntentOutcome {
                worth_watching: true,
                reason: primary_reason,
                task: Some(primary_task),
                extra_tasks,
                force_pending_confirm: false,
            })
        } else {
            None
        };
    }

    let is_media_url = clean_url
        .map(crate::sensors::clipboard::is_passive_media_or_news_url)
        .unwrap_or(false);

    if source != TaskSource::Manual && is_low_signal_browse_or_search_url(clean_url) {
        return None;
    }

    let non_past_combined = match page_title {
        Some(t) if !t.trim().is_empty() && !is_llm_past_tense_line(t) => {
            format!("{}\n{}", t.trim(), non_past_body)
        }
        _ => non_past_body.clone(),
    };

    // 1. 周期签到/打卡 -> Cron 循环提醒（媒体资讯页与无具体时刻的被动页面仅降级或拦截，不静默建闹钟）
    let allow_cron_on_page =
        !is_entertainment_livestream_url(clean_url) && !(is_media_url && source != TaskSource::Manual);
    let mut cron_hit = if !allow_cron_on_page {
        None
    } else {
        non_past_lines.iter().rev().find_map(|line| {
            extract_local_cron_suggestion(line)
                .map(|(e, d, has_clk)| (line.to_string(), e, d, has_clk))
        })
    };
    if cron_hit.is_none() && allow_cron_on_page && non_past_lines.len() >= 2 {
        for idx in (0..non_past_lines.len() - 1).rev() {
            if non_past_lines[idx].chars().count() > 45
                || non_past_lines[idx + 1].chars().count() > 45
            {
                continue;
            }
            let pair = format!("{} {}", non_past_lines[idx], non_past_lines[idx + 1]);
            if let Some((e, d, has_clk)) = extract_local_cron_suggestion(&pair) {
                cron_hit = Some((pair, e, d, has_clk));
                break;
            }
        }
    }

    if let Some((matched_line, expr, desc, has_explicit_clock)) = cron_hit {
        let title = if is_generic_chat_or_app_title(page_title.unwrap_or(""))
            || matched_line.contains("周报")
            || matched_line.contains("日报")
            || matched_line.contains("打卡")
            || matched_line.contains("开会")
            || matched_line.contains("例会")
        {
            clean_todo_line_title(&matched_line)
        } else {
            clean_passive_title(&matched_line, page_title, "每日签到打卡提醒")
        };
        let force_pending_cron = !has_explicit_clock
            && matches!(source, TaskSource::PassiveBrowser | TaskSource::PassiveScreen);
        let reason = if force_pending_cron {
            format!("识别到周期签到提示（未注明时刻，默认 {desc}），请确认是否设循环提醒")
        } else if clean_url.is_some() {
            format!("识别到「{desc}」周期事项，可直达原网页")
        } else {
            format!("识别到「{desc}」周期事项，建议设循环提醒")
        };
        let mut actions = vec![Action::Notify {
            message: format!("别忘了{title}（{desc}）"),
            sound: true,
        }];
        if let Some(u) = clean_url {
            actions.push(Action::Open {
                target: u.to_string(),
            });
        }
        let prov = build_provenance(source, page_title, clean_url, &matched_line, &reason, now);
        let mut task = Task {
            id: String::new(),
            title: title.clone(),
            enabled: true,
            source,
            status: TaskStatus::PendingConfirm,
            fingerprint: Some(compute_task_fingerprint(&title, clean_url)),
            schedule: Schedule {
                schedule_type: ScheduleType::Cron,
                expr: Some(expr),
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
            companion_run_at: None,
            group_id: None,
            quota_brand_key: None,
            needs_time_clarification: false,
            priority: None,
            category: Some(ReminderCategory::RecurringCheckin),
            provenance: Some(prov),
        };
        if validate_and_prepare_task(&mut task, now).is_ok() {
            return Some(PassiveIntentOutcome {
                worth_watching: true,
                reason,
                task: Some(task),
                extra_tasks: Vec::new(),
                force_pending_confirm: force_pending_cron,
            });
        }
    }

    // 2. 明确未来日期/时间（带历史聊天日期头锚点校准 + 跨行上下文 + 多事项批量提取）-> Once 双提醒
    let eval_line_with_anchor = |orig_idx: usize, line: &str| -> Option<(String, DateTime<FixedOffset>, Option<String>)> {
        if is_meeting_end_time_line(line) {
            return None;
        }
        if contains_relative_day_word(line) {
            if let Some((anchor_date, anchor_label)) = detect_chat_date_anchor(&clean_lines, orig_idx, now) {
                let anchor_now = local_dt_from_parts(now, anchor_date, 0, 1)?;
                let anchored_dt = extract_local_event_datetime(line, anchor_now)?;
                if anchored_dt > now {
                    return Some((line.to_string(), anchored_dt, Some(anchor_label)));
                }
                return None;
            }
        }
        extract_local_event_datetime(line, now).map(|dt| (line.to_string(), dt, None))
    };

    struct RawOnceHit {
        orig_idx: usize,
        matched_line: String,
        event_dt: DateTime<FixedOffset>,
        anchor_label: Option<String>,
    }

    let mut raw_hits: Vec<RawOnceHit> = Vec::new();
    let mut consumed_orig_indices: Vec<usize> = Vec::new();

    for (orig_idx, line) in &non_past_entries {
        if let Some((matched_line, event_dt, anchor_label)) = eval_line_with_anchor(*orig_idx, line) {
            consumed_orig_indices.push(*orig_idx);
            raw_hits.push(RawOnceHit {
                orig_idx: *orig_idx,
                matched_line,
                event_dt,
                anchor_label,
            });
        }
    }

    if !is_media_url && non_past_entries.len() >= 2 {
        for pos in 0..(non_past_entries.len() - 1) {
            let (orig_idx1, l1) = non_past_entries[pos];
            let (orig_idx2, l2) = non_past_entries[pos + 1];
            if l1.chars().count() > 45 || l2.chars().count() > 45 {
                continue;
            }
            if consumed_orig_indices.contains(&orig_idx1) || consumed_orig_indices.contains(&orig_idx2) {
                continue;
            }
            if is_meeting_end_time_line(l1) || is_meeting_end_time_line(l2) {
                continue;
            }
            if detect_chat_date_anchor(&[l1, ""], 1, now).is_some() {
                continue;
            }
            let pair = format!("{l1} {l2}");
            if let Some((matched_line, event_dt, anchor_label)) = eval_line_with_anchor(orig_idx2, &pair) {
                consumed_orig_indices.push(orig_idx1);
                consumed_orig_indices.push(orig_idx2);
                raw_hits.push(RawOnceHit {
                    orig_idx: orig_idx2,
                    matched_line,
                    event_dt,
                    anchor_label,
                });
            }
        }
    }

    if !raw_hits.is_empty() {
        raw_hits.sort_by_key(|h| h.orig_idx);

        static RE_MEDIA_STRONG_EVENT: OnceLock<Regex> = OnceLock::new();
        let re_media_strong = RE_MEDIA_STRONG_EVENT.get_or_init(|| {
            Regex::new(r"(?i)(开抢|抢购|秒杀|发售|开售|正式开卖|预售|首销|放票|二开|开服|公测|定档|前瞻直播|直播预告|周年|福利夜)").unwrap()
        });

        struct BuiltOnceItem {
            orig_idx: usize,
            event_dt: DateTime<FixedOffset>,
            base_title: String,
            outcome: PassiveIntentOutcome,
        }

        let mut built_items: Vec<BuiltOnceItem> = Vec::new();
        for hit in raw_hits {
            let details = extract_neighbor_event_details(&clean_lines, hit.orig_idx, clean_url, now);
            let card_url_owned = clean_url
                .map(str::to_string)
                .or_else(|| details.neighbor_url.clone())
                .or_else(|| {
                    if details.is_tencent_meeting {
                        details
                            .meeting_code
                            .as_ref()
                            .map(|c| format!("wemeet://page/inmeeting?meeting_code={c}"))
                    } else {
                        None
                    }
                });
            let eff_url = card_url_owned.as_deref();

            let is_online = is_online_meeting_context(&hit.matched_line, eff_url)
                || details.meeting_code.is_some();
            let is_meeting = !is_media_url && (is_online || is_meeting_or_travel_context(&hit.matched_line));
            let is_chat_todo = is_meeting
                || details.pickup_code.is_some()
                || details.room_or_seat.is_some()
                || is_generic_chat_or_app_title(page_title.unwrap_or(""))
                || hit.matched_line.contains("提交")
                || hit.matched_line.contains("发我")
                || hit.matched_line.contains("发给我")
                || hit.matched_line.contains("报销")
                || hit.matched_line.contains("取快递")
                || hit.matched_line.contains("拿快递")
                || hit.matched_line.contains("回电")
                || hit.matched_line.contains("核对")
                || hit.matched_line.contains("看一下")
                || hit.matched_line.contains("交作业")
                || hit.matched_line.contains("交论文")
                || hit.matched_line.contains("交报告")
                || hit.matched_line.contains("报税")
                || hit.matched_line.contains("退税")
                || hit.matched_line.contains("还房贷")
                || hit.matched_line.contains("交房租")
                || hit.matched_line.contains("上线")
                || hit.matched_line.contains("买票")
                || hit.matched_line.contains("续订");

            let mut base_title = if is_chat_todo {
                clean_todo_line_title(&hit.matched_line)
            } else if is_media_url {
                clean_media_subject_title(&hit.matched_line, page_title, "限时活动开始提醒")
            } else {
                clean_passive_title(&hit.matched_line, page_title, "限时活动开始提醒")
            };
            if let Some(ref subj) = details.subject_override {
                if is_generic_meeting_time_label(&base_title) {
                    base_title = subj.clone();
                }
            }

            let eff_lead = if is_online {
                policy.online_meeting_lead_minutes
            } else if is_meeting {
                policy.meeting_lead_minutes
            } else {
                lead_minutes
            };

            let media_weak_downgrade = is_media_url && !re_media_strong.is_match(&hit.matched_line);
            let (custom_reason, force_pending) = if let Some(lbl) = hit.anchor_label {
                (
                    Some(format!(
                        "检测到消息发于历史时间（{lbl}），已按原日期换算为 {}，请确认",
                        hit.event_dt.format("%m-%d %H:%M")
                    )),
                    true,
                )
            } else {
                (None, media_weak_downgrade)
            };

            let prov = build_provenance(source, page_title, eff_url, &hit.matched_line, "", now);
            let suffix = details.format_notify_suffix();
            let (remind_dt, shifted) = apply_lead_minutes(hit.event_dt, eff_lead, now);
            let _ = remind_dt;
            let event_str = hit.event_dt.format("%m-%d %H:%M").to_string();
            let custom_notify = if !suffix.is_empty() {
                let core = if shifted {
                    if is_online {
                        format!("「{base_title}」将在 {eff_lead} 分钟后（{event_str}）开始，请准备入会")
                    } else if is_meeting {
                        format!("「{base_title}」将在 {eff_lead} 分钟后（{event_str}）开始，请提前准备或出发")
                    } else {
                        format!("「{base_title}」将在 {eff_lead} 分钟后（{event_str}）开始")
                    }
                } else {
                    format!("「{base_title}」已到预定时间（{event_str}）")
                };
                Some(format!("{core}{suffix}"))
            } else {
                None
            };

            if let Some(outcome) = build_once_event_outcome(
                source,
                base_title.clone(),
                hit.event_dt,
                eff_url,
                eff_lead,
                policy.event_dual_reminder,
                is_meeting,
                is_online,
                is_chat_todo,
                custom_notify.as_deref(),
                custom_reason.as_deref(),
                prov,
                force_pending,
                now,
            ) {
                let is_dup = built_items.iter().any(|prev| {
                    let mins_diff = (prev.event_dt - hit.event_dt).num_minutes().abs();
                    mins_diff <= 2
                        && (prev.base_title == base_title
                            || prev.base_title.contains(&base_title)
                            || base_title.contains(&prev.base_title))
                });
                if !is_dup {
                    built_items.push(BuiltOnceItem {
                        orig_idx: hit.orig_idx,
                        event_dt: hit.event_dt,
                        base_title,
                        outcome,
                    });
                }
            }
        }

        if !built_items.is_empty() {
            if is_media_url {
                let last = built_items.pop().unwrap();
                return Some(last.outcome);
            }
            if source == TaskSource::Manual {
                built_items.sort_by_key(|it| (it.event_dt, it.orig_idx));
                built_items.truncate(4);
                let mut iter = built_items.into_iter();
                let mut primary = iter.next().unwrap().outcome;
                primary.extra_tasks = iter.filter_map(|it| it.outcome.task).collect();
                return Some(primary);
            } else {
                // 被动识屏/聊天/剪贴板单次最多提取 1 条最底部（最新）提醒，避免单屏连抓多条刷屏
                let last = built_items.pop().unwrap();
                return Some(last.outcome);
            }
        }
    }

    // 2.5. 模糊时间待办（仅限聊天/剪贴板/手动输入，屏蔽普通网页浏览与非聊天文档窗误报）
    if source != TaskSource::PassiveBrowser
        && !is_media_url
        && !is_non_watchable_private_or_doc_context(clean_url, page_title)
    {
        if let Some(fuzzy_line) = extract_fuzzy_todo_line(&non_past_lines) {
            static RE_CHAT_SENDER: OnceLock<Regex> = OnceLock::new();
            let has_sender_prefix = RE_CHAT_SENDER
                .get_or_init(|| Regex::new(r"^\s*[^:：\n]{1,12}[：:]\s*\S").unwrap())
                .is_match(fuzzy_line);
            let allow_fuzzy_todo = source == TaskSource::Manual
                || source == TaskSource::PassiveClipboard
                || is_generic_chat_or_app_title(page_title.unwrap_or(""))
                || has_sender_prefix;
            if allow_fuzzy_todo {
                let base_title = clean_todo_line_title(fuzzy_line);
                let reason = "包含模糊时间（等下/待会/稍后），请选择倒计时或指定几点提醒".to_string();
                let mut actions = vec![Action::Notify {
                    message: format!("提醒：{base_title}"),
                    sound: true,
                }];
                if let Some(u) = clean_url {
                    actions.push(Action::Open {
                        target: u.to_string(),
                    });
                }
                let fp = compute_task_fingerprint(&format!("fuzzy::{base_title}"), clean_url);
                let prov = build_provenance(source, page_title, clean_url, fuzzy_line, &reason, now);
                let mut task = Task {
                    id: String::new(),
                    title: base_title,
                    enabled: true,
                    source,
                    status: TaskStatus::PendingConfirm,
                    fingerprint: Some(fp),
                    schedule: Schedule {
                        schedule_type: ScheduleType::Once,
                        expr: None,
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
                    companion_run_at: None,
                    group_id: None,
                    quota_brand_key: None,
                    needs_time_clarification: true,
                    priority: None,
                    category: Some(ReminderCategory::FuzzyTodo),
                    provenance: Some(prov),
                };
                if validate_and_prepare_task(&mut task, now).is_ok() {
                    return Some(PassiveIntentOutcome {
                        worth_watching: true,
                        reason,
                        task: Some(task),
                        extra_tasks: Vec::new(),
                        force_pending_confirm: true,
                    });
                }
            }
        }
    }

    // 3. 条件监控 Watch：若正文带有官网/商城直链则优先使用免费 UrlFetch，否则使用低频 AgentSearch（默认 24h / 30 天过期）
    if !has_watch_only_intent(&non_past_combined, clean_url, extra_keywords) {
        return None;
    }

    let direct_shop_url = crate::sensors::clipboard::extract_direct_commerce_url(trimmed);
    if direct_shop_url.is_none()
        && (is_non_watchable_private_or_doc_context(clean_url, page_title)
            || is_entertainment_livestream_url(clean_url))
    {
        return None;
    }
    if is_media_url
        && direct_shop_url.is_none()
        && (is_finance_or_politics_news_context(&non_past_combined)
            || page_title.is_some_and(is_finance_or_politics_news_context))
    {
        return None;
    }
    let title = if is_media_url {
        clean_media_subject_title(&non_past_body, page_title, "关注产品发布与降价动态")
    } else {
        clean_passive_title(&non_past_body, page_title, "关注页面动态变化")
    };

    // 拦截既非视频/电商商品页、又提炼不出具体对象而落入空泛兜底标题的弱噪声误报
    let is_commerce_url = clean_url.is_some_and(is_known_commerce_watch_url);
    if !is_media_url && !is_commerce_url && title == "关注页面动态变化" {
        return None;
    }

    let watch_snippet = extract_watch_matched_snippet(&non_past_lines, extra_keywords);

    let (probe_type, target, rule, reason, open_target, check_h, expires_at) =
        if let Some(shop_u) = direct_shop_url.filter(|_| is_media_url || clean_url.is_none()) {
            (
                ProbeType::UrlFetch,
                shop_u.clone(),
                "页面出现开售、有货、优惠抢购或状态更新".to_string(),
                format!("识别到视频/资讯内附带商城直链「{title}」，优先免 API 网页巡检"),
                Some(shop_u),
                policy.default_interval_hours.clamp(1, 168),
                None,
            )
        } else if is_media_url || clean_url.is_none() {
            let subj = title.clone();
            let interval_h = policy.agent_search_interval_hours.clamp(6, 168);
            let ttl_d = policy.agent_search_ttl_days.clamp(1, 180);
            let r = if is_media_url {
                format!("在视频/资讯中发现可跟进产品「{subj}」，每 {interval_h}h 全网盯发售与降价")
            } else {
                format!("发现可跟进动态「{subj}」，每 {interval_h}h 后台静默盯梢变化")
            };
            (
                ProbeType::AgentSearch,
                subj,
                "全网跟踪产品正式发售、开售购买或明显降价动态".to_string(),
                r,
                clean_url.map(str::to_string),
                interval_h,
                Some(now + ChronoDuration::days(i64::from(ttl_d))),
            )
        } else {
            let u = clean_url.unwrap().to_string();
            (
                ProbeType::UrlFetch,
                u.clone(),
                "页面出现开售、有货、优惠抢购或状态更新".to_string(),
                format!("发现可跟进动态「{title}」，可后台静默盯梢变化"),
                Some(u),
                policy.default_interval_hours.clamp(1, 168),
                None,
            )
        };

    let mut actions = vec![Action::Notify {
        message: format!("「{title}」出现新动态，点击查看"),
        sound: true,
    }];
    if let Some(u) = open_target {
        actions.push(Action::Open { target: u });
    }
    let fp = compute_task_fingerprint(&title, Some(&target));
    let prov = build_provenance(source, page_title, clean_url, &watch_snippet, &reason, now);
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
            keywords: vec![
                "开售".to_string(),
                "购买".to_string(),
                "抢购".to_string(),
                "优惠".to_string(),
                "降价".to_string(),
            ],
            trigger_mode: TriggerMode::OneShot,
            ..Default::default()
        }),
        actions,
        state: TaskState::default(),
        suggest_reason: Some(reason.clone()),
        companion_run_at: None,
        group_id: None,
        quota_brand_key: None,
        needs_time_clarification: false,
        category: Some(ReminderCategory::ProductWatch),
        priority: None,
        provenance: Some(prov),
    };
    if validate_and_prepare_task(&mut task, now).is_ok() {
        Some(PassiveIntentOutcome {
            worth_watching: true,
            reason,
            task: Some(task),
            extra_tasks: Vec::new(),
            force_pending_confirm: false,
        })
    } else {
        None
    }
}

