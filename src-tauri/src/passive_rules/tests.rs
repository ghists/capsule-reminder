use super::*;

fn now_sample() -> DateTime<FixedOffset> {
    // 2026-11-22 星期日 14:00
    DateTime::parse_from_rfc3339("2026-11-22T14:00:00+08:00").unwrap()
}

#[test]
fn chat_historical_date_header_prevents_relative_tomorrow_miscalculation() {
    let now = now_sample();

    // 1. 昨天 14:20 发的消息“明天下午4点开会” -> 基准日期为 2026-11-21，明天实际是今天 11-22 16:00，且强制待确认
    let out_today = build_local_passive_suggestion_with_policy(
        TaskSource::PassiveScreen,
        "昨天 14:20\n张三: 明天下午4点开会讨论需求",
        None,
        Some("QQ"),
        &PassiveRoutingPolicy::default(),
        now,
        &[],
    )
    .expect("昨天说的明天下午4点在今天14:00仍未过，应准确算出今天16:00");
    assert!(out_today.force_pending_confirm, "历史日期基准推算应强制转待确认");
    let t = out_today.task.unwrap();
    assert_eq!(
        t.companion_run_at,
        Some(DateTime::parse_from_rfc3339("2026-11-22T16:00:00+08:00").unwrap())
    );

    // 2. 前天 09:00 发的消息“明天上午10点开会” -> 实为昨天 11-21 10:00（已过期），绝不应错算到 11-23
    let out_expired = build_local_passive_suggestion_with_policy(
        TaskSource::PassiveScreen,
        "前天 09:00\n张三: 明天上午10点开会",
        None,
        Some("微信"),
        &PassiveRoutingPolicy::default(),
        now,
        &[],
    );
    assert!(
        out_expired.is_none(),
        "前天说的明天已经过期，绝不能错排到真正的明天"
    );
}

#[test]
fn online_vs_offline_meeting_lead_and_fuzzy_todo_clarification() {
    let now = now_sample();
    let policy = PassiveRoutingPolicy::default();

    // 1. 腾讯会议 -> 线上会议提前 5 分钟（16:25 + 16:30）
    let online = build_local_passive_suggestion_with_policy(
        TaskSource::PassiveScreen,
        "张三: 今天下午4点半腾讯会议过一下接口",
        Some("https://meeting.tencent.com/dm/abc"),
        Some("QQ"),
        &policy,
        now,
        &[],
    )
    .unwrap();
    let t_on = online.task.unwrap();
    assert_eq!(
        t_on.schedule.run_at,
        Some(DateTime::parse_from_rfc3339("2026-11-22T16:25:00+08:00").unwrap())
    );
    assert_eq!(
        t_on.companion_run_at,
        Some(DateTime::parse_from_rfc3339("2026-11-22T16:30:00+08:00").unwrap())
    );

    // 2. 模糊时间待办 -> 待澄清卡片（带溯源）
    let fuzzy = build_local_passive_suggestion_with_policy(
        TaskSource::PassiveScreen,
        "老板: 等下开会记得带电脑",
        None,
        Some("飞书"),
        &policy,
        now,
        &[],
    )
    .expect("等下开会应触发模糊时间待澄清");
    assert!(fuzzy.force_pending_confirm);
    let tf = fuzzy.task.unwrap();
    assert!(tf.needs_time_clarification);
    assert!(tf.schedule.run_at.is_none());
    let prov = tf.provenance.unwrap();
    assert_eq!(prov.source_label, "屏幕无感识图");
    assert_eq!(prov.app_or_window.as_deref(), Some("飞书"));
    assert_eq!(
        clean_todo_line_title("今天 22:41 腾讯会议架构设计评审"),
        "腾讯会议架构设计评审"
    );
    assert!(
        build_local_passive_suggestion_with_policy(
            TaskSource::PassiveScreen,
            "2025-01-05 14:20\n张三: 明天下午3点去医院复查",
            None,
            None,
            &policy,
            now,
            &[],
        )
        .is_none(),
        "跨年历史聊天日期头应拦截过期的相对明天"
    );

    // 3. 模糊时间废话不误触
    let fuzzy_noise = build_local_passive_suggestion_with_policy(
        TaskSource::PassiveScreen,
        "朋友: 等下再说吧，先不急",
        None,
        Some("微信"),
        &policy,
        now,
        &[],
    );
    assert!(fuzzy_noise.is_none());
}

#[test]
fn ocr_sample_benchmark_prefers_free_url_fetch_and_keeps_high_precision() {
    let now = now_sample();
    let policy = PassiveRoutingPolicy::default();

    // B 站视频简介附带京东商城直链 -> 优先 UrlFetch 监控商城直链，节省 AgentSearch 调用
    let media_with_shop = build_local_passive_suggestion_with_policy(
        TaskSource::PassiveScreen,
        "RTX 5070 Ti 暂未上市，敬请期待首发预约 https://item.jd.com/1009988.html",
        Some("https://www.bilibili.com/video/BV1shopurl"),
        Some("【极客湾】RTX 5070 Ti 前瞻 - 哔哩哔哩"),
        &policy,
        now,
        &[],
    )
    .unwrap();
    let ts = media_with_shop.task.unwrap();
    let cond = ts.condition.unwrap();
    assert_eq!(cond.probe_type, ProbeType::UrlFetch);
    assert_eq!(cond.target, "https://item.jd.com/1009988.html");

    // 样本集准确率基线校验（真实误报负样本 0 误报，真实正样本全命中）
    let negative_samples = [
        ("首页 番剧 直播 游戏中心 会员购\n【科技补全129】Claude 3.8 发布\n2026-03-08 10:00 发布于上海\n04:30 / 12:15", Some("https://bilibili.com/video/BV1test")),
        ("气象台：今晚 20:00 起有小雨，外出注意添衣", None),
        ("往期回顾：2025年3月8日 超级品牌日", None),
        ("Gemini 用量说明文档：每 5 小时重置一次", None),
        ("前天 11:00\n明天下午2点去医院复查", None),
    ];
    for (idx, (txt, u)) in negative_samples.iter().enumerate() {
        assert!(
            build_local_passive_suggestion_with_policy(
                TaskSource::PassiveScreen,
                txt,
                *u,
                None,
                &policy,
                now,
                &[],
            )
            .is_none(),
            "负样本 #{idx} 误报: {txt}"
        );
    }

    let positive_samples = [
        ("Gemini Pro 用量管理\n重置时间：21:00", Some("https://aistudio.google.com/usage")),
        ("张三: 明天下午3点半线下评审会", None),
        ("李四: 待会拿快递记得下楼", None),
        ("Switch 2 暂未上市，敬请期待发售价格", Some("https://www.bilibili.com/video/BV1sw2")),
    ];
    for (idx, (txt, u)) in positive_samples.iter().enumerate() {
        assert!(
            build_local_passive_suggestion_with_policy(
                TaskSource::PassiveScreen,
                txt,
                *u,
                Some("【测评】Switch 2 - 哔哩哔哩"),
                &policy,
                now,
                &[],
            )
            .is_some(),
            "正样本 #{idx} 漏报: {txt}"
        );
    }
}

#[test]
fn clean_todo_line_title_strips_sender_and_clock_without_leaks() {
    assert_eq!(
        clean_todo_line_title("李四: 明天 00:09 到公司3号会议室线下开需求评审"),
        "到公司3号会议室线下开需求评审"
    );
    assert_eq!(
        clean_todo_line_title("[14:32] 张三：记得明天 10:00 开需求评审会"),
        "开需求评审会"
    );
    assert_eq!(
        clean_todo_line_title("14:30 开产品同步会"),
        "开产品同步会"
    );
}

#[test]
fn quota_and_watch_provenance_pinpoint_matched_line_and_drop_generic_noise() {
    let now = DateTime::parse_from_rfc3339("2026-11-23T12:28:00+08:00").unwrap();
    let policy = PassiveRoutingPolicy::default();

    // 模拟截图：前多行为顶部标签页/侧栏图标噪点，真正额度句在第 5 行
    let ocr_dump = "\
哔哩哔哩 (。 00 库 0 × 《动态首页一哔哩哔哩
得力 N09863 红色 0 ×
0口×
C -0
Gemini 用量管理
您的额度将在 16:01 重置";
    let out = build_local_passive_suggestion_with_policy(
        TaskSource::PassiveScreen,
        ocr_dump,
        Some("https://gemini.google.com/usage?is_sa=1&is_sa=1&utm_source=sem&gclid=abc"),
        Some("用量 - Google Chrome"),
        &policy,
        now,
        &[],
    )
    .expect("应成功提取 Gemini 16:01 额度重置");
    let task = out.task.unwrap();
    let prov = task.provenance.unwrap();
    let snip = prov.matched_snippet.unwrap_or_default();
    assert!(snip.contains("16:01"), "matched_snippet 应精准命中 16:01 行: {snip}");
    assert!(
        !snip.contains("哔哩哔哩") && !snip.contains("得力"),
        "matched_snippet 不应混入顶部标签栏无关字符: {snip}"
    );
    assert_eq!(
        prov.source_url.as_deref(),
        Some("https://gemini.google.com/usage")
    );

    // 非电商/非媒体页面且仅有弱关键词+无有效实体标题时，不应泛化误报 "关注页面动态变化"
    let generic_noise = build_local_passive_suggestion_with_policy(
        TaskSource::PassiveScreen,
        "0口×\nC -0\n优惠",
        Some("https://example.com/blog/random"),
        Some("X - Google Chrome"),
        &policy,
        now,
        &[],
    );
    assert!(
        generic_noise.is_none(),
        "无实质对象的泛化页面不应生成 '关注页面动态变化' 误报"
    );
}

#[test]
fn chrome_gemini_web_and_antigravity_popup_remain_isolated_and_parse_multiday() {
    let now = DateTime::parse_from_rfc3339("2026-11-24T22:14:00+08:00").unwrap();
    let policy = PassiveRoutingPolicy::default();

    // 1. Chrome 访问 gemini.google.com/usage，哪怕左侧历史对话含 Antigravity 字样，仍归类为 gemini
    let chrome_text = "\
Gemini\n\
Harness 独立提醒插件架构方案\n\
帮我汉化反重力装汉化包 Antigravity\n\
用量限额 PRO\n\
当前用量 已使用 94%\n\
重置时间: 23:45\n\
每周限额 已使用 26%\n\
重置时间: 11月30日11:01";
    let out_chrome = build_local_passive_suggestion_with_policy(
        TaskSource::PassiveHarness,
        chrome_text,
        Some("https://gemini.google.com/usage?is_sa=1"),
        Some("用量 - Google Chrome"),
        &policy,
        now,
        &[],
    )
    .expect("Chrome Gemini 用量页应生成提醒");
    let task_chrome = out_chrome.task.unwrap();
    assert_eq!(task_chrome.quota_brand_key.as_deref(), Some("gemini"));
    assert_eq!(task_chrome.title, "Gemini 额度刷新提醒");

    // 2. Chrome 无扩展纯识屏（url=None，仅正文 OCR 含 gemini.google.com/usage 与侧栏 Antigravity），仍归类为 gemini
    let ocr_chrome = build_local_passive_suggestion_with_policy(
        TaskSource::PassiveScreen,
        &format!("gemini.google.com/usage\n{chrome_text}"),
        None,
        Some("用量 - Google Chrome"),
        &policy,
        now,
        &[],
    )
    .expect("Chrome 识屏兜底应归类为 Gemini");
    assert_eq!(
        ocr_chrome.task.unwrap().quota_brand_key.as_deref(),
        Some("gemini")
    );

    // 3. Antigravity 桌面客户端：Gemini 68% 可用，Claude 与 GPT 0% 可用（1天 15小时后重置）
    // 应优先锁定已耗尽（0% 可用）的 Claude/GPT 子池，不选充裕的 3小时12分钟 Gemini 池
    let ag_text = "\
用量\n\
Gemini 模型\n\
每周限额 67% 可用 6天 13小时后重置\n\
5小时限额 68% 可用 3小时 12分钟后重置\n\
Claude 与 GPT 模型\n\
每周限额 0% 可用 1天 15小时后重置";
    let out_ag = build_local_passive_suggestion_with_policy(
        TaskSource::PassiveScreen,
        ag_text,
        None,
        Some("Capsule Reminder - Antigravity"),
        &policy,
        now,
        &[],
    )
    .expect("Antigravity 客户端用量弹窗应优先提取已耗尽子池");
    let task_ag = out_ag.task.unwrap();
    assert_eq!(task_ag.quota_brand_key.as_deref(), Some("antigravity:claude"));
    assert_eq!(task_ag.title, "Antigravity (Claude/GPT) 额度刷新提醒");
    assert!(out_ag.extra_tasks.is_empty());
    assert_eq!(
        task_ag.schedule.run_at,
        Some(now + ChronoDuration::minutes(1 * 1440 + 15 * 60 + 1))
    );

    // 4. Antigravity 裁切弹窗（无标题且文本无 Antigravity 字样）+ 多天倒计时（1天 15小时后重置 -> +39小时+1m）
    let cropped_ag = "\
用量\n\
Gemini 模型\n\
Claude 与 GPT 模型\n\
每周限额 0% 可用 1天 15小时后重置";
    let out_cropped = build_local_passive_suggestion_with_policy(
        TaskSource::PassiveScreen,
        cropped_ag,
        None,
        None,
        &policy,
        now,
        &[],
    )
    .expect("裁切多模型弹窗应命中 antigravity:claude 且正确解析多天倒计时");
    let task_cropped = out_cropped.task.unwrap();
    assert_eq!(
        task_cropped.quota_brand_key.as_deref(),
        Some("antigravity:claude")
    );
    assert!(task_cropped.companion_run_at.is_none());
    assert_eq!(
        task_cropped.schedule.run_at,
        Some(now + ChronoDuration::minutes(1 * 1440 + 15 * 60 + 1))
    );

    // 5. 纯天+小时倒计时解析（6天 13小时后重置，无百分比兼容保留）
    let out_days = build_local_passive_suggestion_with_policy(
        TaskSource::PassiveScreen,
        "Gemini 模型\n每周限额 6天 13小时后重置",
        None,
        Some("Capsule Reminder - Antigravity"),
        &policy,
        now,
        &[],
    )
    .expect("6天 13小时后重置 应被解析");
    let task_days = out_days.task.unwrap();
    assert_eq!(task_days.quota_brand_key.as_deref(), Some("antigravity:gemini"));
    assert!(task_days.companion_run_at.is_none());
    assert_eq!(
        task_days.schedule.run_at,
        Some(now + ChronoDuration::minutes(6 * 1440 + 13 * 60 + 1))
    );

    // 6. Antigravity 双子池同时耗尽（0% 可用）-> 主任务 + extra_tasks 各自独立
    let dual_exhausted = "\
Gemini 模型\n\
5小时限额 0% 可用 3小时 12分钟后重置\n\
Claude 与 GPT 模型\n\
每周限额 0% 可用 1天 15小时后重置";
    let out_dual = build_local_passive_suggestion_with_policy(
        TaskSource::PassiveScreen,
        dual_exhausted,
        None,
        Some("Capsule Reminder - Antigravity"),
        &policy,
        now,
        &[],
    )
    .expect("双池同时耗尽应拆分产出两条独立任务");
    assert_eq!(
        out_dual.task.unwrap().quota_brand_key.as_deref(),
        Some("antigravity:gemini")
    );
    assert_eq!(out_dual.extra_tasks.len(), 1);
    assert_eq!(
        out_dual.extra_tasks[0].quota_brand_key.as_deref(),
        Some("antigravity:claude")
    );

    // 7. Chrome Gemini 刚重置充裕状态（已使用 0% + 每周限额 已使用 14%）-> 静默不打扰
    let fresh_gemini = "\
用量限额 PRO\n\
当前用量 已使用 0%\n\
重置时间: 12:01\n\
每周限额 已使用 14%\n\
重置时间: 11月30日11:01";
    let out_fresh = build_local_passive_suggestion_with_policy(
        TaskSource::PassiveBrowser,
        fresh_gemini,
        Some("https://gemini.google.com/usage"),
        Some("用量 - Google Chrome"),
        &policy,
        now,
        &[],
    );
    assert!(out_fresh.is_none(), "刚刷新充裕额度页不应触发无意义提醒");
}

#[test]
fn p0_false_positive_guards_past_date_weekday_finance_and_private_doc_watch() {
    let now = DateTime::parse_from_rfc3339("2026-11-24T22:00:00+08:00").unwrap();
    let policy = PassiveRoutingPolicy::default();

    // 1. 过期日期 + 星期几：11月17日是过去日期，绝不应拆出"星期二下午1:20"排到下周
    let past_wk = build_local_passive_suggestion_with_policy(
        TaskSource::PassiveBrowser,
        "NVIDIA 将于 11 月 17 日星期二下午 1:20 召开会议",
        Some("https://www.bilibili.com/video/BV1test99"),
        Some("NVIDIA 回顾 - 哔哩哔哩"),
        &policy,
        now,
        &[],
    );
    assert!(past_wk.is_none(), "过期公历日期+星期几绝不能被错算为下周");

    // 未来日期 + 星期几：11月28日星期六晚8点抢购应精准解析为 11-28 20:00
    let future_wk = build_local_passive_suggestion_with_policy(
        TaskSource::PassiveBrowser,
        "11月28日星期六晚8点抢购限量礼盒",
        Some("https://item.jd.com/100099.html"),
        Some("限量礼盒 - 京东"),
        &policy,
        now,
        &[],
    )
    .expect("未来公历日期+星期几应准确提取");
    assert_eq!(
        future_wk.task.unwrap().companion_run_at,
        Some(DateTime::parse_from_rfc3339("2026-11-28T20:00:00+08:00").unwrap())
    );

    // 2. B 站时政/财经视频不应触发新品发售 AgentSearch 监控
    for fin_text in [
        "民主党：全力彻查黄仁勋，指责特朗普急于让黄仁勋复职\n07:47 AI巨头即将上市，2万亿美元估值下降",
        "NVIDIA：黄仁勋回归，上下游先施压，跌完再补仓，即将发布财报",
    ] {
        let blocked = build_local_passive_suggestion_with_policy(
            TaskSource::PassiveBrowser,
            fin_text,
            Some("https://www.bilibili.com/video/BV1HTyZzfEAT/"),
            Some("财经解读 - 哔哩哔哩"),
            &policy,
            now,
            &[],
        );
        assert!(blocked.is_none(), "时政/财经新闻视频不应建新品发售监控: {fin_text}");
    }

    // 3. 私有 AI 会话页与本地 Word 文档阅读器不应触发 Watch 监控
    let ai_chat_watch = build_local_passive_suggestion_with_policy(
        TaskSource::PassiveScreen,
        "北京亲子游四天三晚攻略：故宫务必提前7天抢票",
        Some("https://gemini.google.com/app/01e42a640e3cf40f"),
        Some("北京亲子游四天三晚攻略 - Google Gemini"),
        &policy,
        now,
        &[],
    );
    assert!(ai_chat_watch.is_none(), "私有 AI 会话页不应触发 Watch 监控");

    let word_doc_watch = build_local_passive_suggestion_with_policy(
        TaskSource::PassiveScreen,
        "北京3天2晚亲子游攻略：注意提前7天抢票",
        None,
        Some("北京3天2晚亲子游攻略.docx - 受保护的视图 - Word Preview"),
        &policy,
        now,
        &[],
    );
    assert!(word_doc_watch.is_none(), "本地 Word 文档不应触发 Watch 监控");
}

#[test]
fn p0_round2_ide_prose_isolation_gemini_video_subpool_and_clockless_cron_downgrade() {
    let now = DateTime::parse_from_rfc3339("2026-11-25T11:56:00+08:00").unwrap();
    let policy = PassiveRoutingPolicy::default();

    // 1. IDE 对话长段落讨论"配额"+"13小时后重置"时绝不触发自识别
    let ide_prose = "\
• 在 Antigravity 弹窗中同时出现 Gemini 模型与 Claude 模型配额；\n\
· 粗粒度倒计时如 13小时后重置 每隔两分钟漂移会导致 quota_brand_updated 重复触发。";
    let prose_res = build_local_passive_suggestion_with_policy(
        TaskSource::PassiveScreen,
        ide_prose,
        None,
        Some("Capsule Reminder Technical Specification - Antigravity"),
        &policy,
        now,
        &[],
    );
    assert!(prose_res.is_none(), "IDE 对话长文/列表讨论配额不应自识别触发提醒");

    // 2. Gemini 视频生成次数用完，归类为 gemini:video 且不覆盖常规 gemini
    let video_quota_res = build_local_passive_suggestion_with_policy(
        TaskSource::PassiveBrowser,
        "目前视频生成次数已用完\n视频生成次数将于 11月25日14:01 恢复。你也可以升级方案，直接继续使用。",
        Some("https://gemini.google.com/app/3d0582c45065eca4"),
        Some("精准划界一寸立威 - Google Gemini"),
        &policy,
        now,
        &[],
    )
    .expect("Gemini 视频生成冷却应被识别");
    let vtask = video_quota_res.task.unwrap();
    assert_eq!(vtask.quota_brand_key.as_deref(), Some("gemini:video"));
    assert_eq!(vtask.title, "Gemini 视频生成额度刷新提醒");
    assert_eq!(
        vtask.schedule.run_at,
        Some(DateTime::parse_from_rfc3339("2026-11-25T14:02:00+08:00").unwrap())
    );

    // 3. 论坛无具体时刻的「每日签到」在 PassiveBrowser 下强制降级为待确认，且剥离【新提醒】
    let forum_cron = build_local_passive_suggestion_with_policy(
        TaskSource::PassiveBrowser,
        "首页 每日签到 积分任务",
        Some("https://example-forum.org/forum.php"),
        Some("【新提醒】老王论坛 - 讨论区"),
        &policy,
        now,
        &[],
    )
    .expect("论坛每日签到应产出待确认轻建议");
    assert!(forum_cron.force_pending_confirm, "无明确时刻的网页每日签到严禁静默直设闹钟");
    assert_eq!(forum_cron.task.unwrap().title, "老王论坛");

    // 有具体时刻的每日签到仍保持无需强制待确认
    let timed_cron = build_local_passive_suggestion_with_policy(
        TaskSource::PassiveScreen,
        "每天 08:30 记得来每日签到领福利",
        Some("https://www.bilibili.com/checkin-e2e"),
        Some("B站每日签到领福利"),
        &policy,
        now,
        &[],
    )
    .expect("有明确时刻 08:30 的每日签到应正常生效");
    assert!(!timed_cron.force_pending_confirm);

    // 4. OCR 行尾截断 "Resets in 4h\n30m" 不应压过同页精确的 "4 小时30分钟后刷新"
    let ocr_wrapped_quota = build_local_passive_suggestion_with_policy(
        TaskSource::PassiveScreen,
        "日 Gemini 用量管理 - Google AI Studio\nGemini P ro 5 小时额度限制，将在 4 小时30分钟后刷新 Resets in 4h\n30m",
        None,
        Some("Gemini 用量管理 - Google AI Studio"),
        &policy,
        now,
        &[],
    )
    .expect("OCR 换行截断场景应仍识别为精准 4h30m 刷新提醒");
    let wrapped_task = ocr_wrapped_quota.task.unwrap();
    assert_eq!(
        wrapped_task.schedule.run_at,
        Some(now + ChronoDuration::minutes(271)),
        "应优先保留含分钟的 270m+1m grace，而非截断的 4h(241m)"
    );
    assert!(
        wrapped_task
            .suggest_reason
            .as_deref()
            .unwrap_or("")
            .contains("4小时30分钟后"),
        "actual reason={:?}",
        wrapped_task.suggest_reason
    );
}

#[test]
fn extracts_tencent_meeting_code_password_subject_and_synthesizes_wemeet_protocol() {
    let now = now_sample();
    let policy = PassiveRoutingPolicy::default();
    let card = "\
张三 邀请您参加腾讯会议\n\
会议主题：Q4 产品评审会\n\
开始时间：2026-11-22 16:30\n\
结束时间：2026-11-22 17:30\n\
会议号：123-456-789\n\
入会密码：8899\n\
地点：3楼大会议室";

    let out = build_local_passive_suggestion_with_policy(
        TaskSource::PassiveScreen,
        card,
        None,
        Some("微信"),
        &policy,
        now,
        &[],
    )
    .expect("应识别跨行腾讯会议卡片");

    assert!(out.extra_tasks.is_empty(), "结束时间行不得被误拆成第 2 条提醒");
    let t = out.task.unwrap();
    assert!(t.title.contains("Q4 产品评审会"), "actual title={}", t.title);
    assert!(
        t.actions.iter().any(|a| matches!(
            a,
            Action::Open { target } if target == "wemeet://page/inmeeting?meeting_code=123456789"
        )),
        "actions={:?}",
        t.actions
    );
    let msg = t
        .actions
        .iter()
        .find_map(|a| match a {
            Action::Notify { message, .. } => Some(message.as_str()),
            _ => None,
        })
        .unwrap();
    assert!(msg.contains("123-456-789") && msg.contains("密码 8899") && msg.contains("3楼大会议室"), "msg={msg}");
}

#[test]
fn extracts_pickup_code_train_seat_and_multiple_manual_agenda_items() {
    let now = now_sample();
    let policy = PassiveRoutingPolicy::default();

    // 1. 跨行快递取件码 / 高铁车次座位
    let pickup_text = "菜鸟驿站通知\n今晚8点前记得去驿站取快递\n取件码：3-2-1048";
    let pickup_out = build_local_passive_suggestion_with_policy(
        TaskSource::PassiveClipboard,
        pickup_text,
        None,
        None,
        &policy,
        now,
        &[],
    )
    .expect("应识别取快递与邻行取件码");
    let pickup_msg = format!("{:?}", pickup_out.task.unwrap().actions);
    assert!(pickup_msg.contains("取件码 3-2-1048"), "{pickup_msg}");

    let train_text = "明天上午9点半赶高铁出发\n车次 G1234 05车12F";
    let train_out = build_local_passive_suggestion_with_policy(
        TaskSource::PassiveClipboard,
        train_text,
        None,
        None,
        &policy,
        now,
        &[],
    )
    .expect("应识别车次座位");
    let train_msg = format!("{:?}", train_out.task.unwrap().actions);
    assert!(train_msg.contains("G1234 05车12F"), "{train_msg}");

    // 2. 粘贴多事项日程图 -> 返回 primary + extra_tasks 按时间升序排列（上限 4 条）
    let agenda = "\
11月23日 15:00 需求评审会\n\
11月23日 10:00 晨会同步\n\
11月24日 14:30 客户演示\n\
11月25日 09:00 季度复盘";
    let batch = build_local_passive_suggestion_with_policy(
        TaskSource::Manual,
        agenda,
        None,
        Some("截图粘贴识别"),
        &policy,
        now,
        &[],
    )
    .expect("多事项议程应被识别");
    let first = batch.task.unwrap();
    assert!(first.title.contains("晨会同步"), "Manual 模式首条应为最早时间: {}", first.title);
    assert_eq!(batch.extra_tasks.len(), 3, "共 4 条日程（1 primary + 3 extra）");
    assert!(batch.extra_tasks[0].title.contains("需求评审会"));
    assert!(batch.extra_tasks[1].title.contains("客户演示"));
    assert!(batch.extra_tasks[2].title.contains("季度复盘"));
}

#[test]
fn aligns_passive_relative_dates_english_quota_resets_and_new_ai_brands() {
    let now = now_sample(); // 2026-11-22 星期日
    let policy = PassiveRoutingPolicy::default();

    // 1. 下下周五下午2点答辩（11-22 为周日，本周一 11-16 -> 下下周五 12-04）
    let nnw = build_local_passive_suggestion_with_policy(
        TaskSource::PassiveScreen,
        "导师：下下周五下午2点实验室开题答辩",
        None,
        Some("微信"),
        &policy,
        now,
        &[],
    )
    .expect("下下周五应能 0 Token 识别");
    assert_eq!(
        nnw.task.unwrap().companion_run_at,
        Some(DateTime::parse_from_rfc3339("2026-12-04T14:00:00+08:00").unwrap())
    );

    // 2. 下个月5号提交报销
    let next_m = build_local_passive_suggestion_with_policy(
        TaskSource::PassiveScreen,
        "财务：下个月5号 15:00 前提交本月报销",
        None,
        Some("飞书"),
        &policy,
        now,
        &[],
    )
    .expect("下个月5号应能识别");
    assert_eq!(
        next_m.task.unwrap().companion_run_at,
        Some(DateTime::parse_from_rfc3339("2026-12-05T15:00:00+08:00").unwrap())
    );

    // 3. 每月25号还信用卡 -> Cron
    let monthly = build_local_passive_suggestion_with_policy(
        TaskSource::PassiveClipboard,
        "每月25号早上9点记得还信用卡",
        None,
        None,
        &policy,
        now,
        &[],
    )
    .expect("每月周期应识别为 Cron");
    let mt = monthly.task.unwrap();
    assert_eq!(mt.schedule.schedule_type, ScheduleType::Cron);
    assert_eq!(mt.schedule.expr.as_deref(), Some("0 9 25 * *"));

    // 4. 英文月日重置 + Grok / Perplexity 品牌识别
    let grok = build_local_passive_suggestion_with_policy(
        TaskSource::PassiveBrowser,
        "Message limit reached\nResets Nov 26, 2:00 PM",
        Some("https://grok.com/"),
        Some("Grok"),
        &policy,
        now,
        &[],
    )
    .expect("Grok 英文月日重置应识别");
    let gt = grok.task.unwrap();
    assert_eq!(gt.quota_brand_key.as_deref(), Some("grok"));
    assert_eq!(
        gt.schedule.run_at,
        Some(DateTime::parse_from_rfc3339("2026-11-26T14:01:00+08:00").unwrap())
    );

    let pplx = build_local_passive_suggestion_with_policy(
        TaskSource::PassiveBrowser,
        "Pro search quota resets on Dec 1 at 09:00",
        Some("https://www.perplexity.ai/settings"),
        Some("Settings - Perplexity"),
        &policy,
        now,
        &[],
    )
    .expect("Perplexity 额度应识别");
    assert_eq!(pplx.task.unwrap().quota_brand_key.as_deref(), Some("perplexity"));
}

#[test]
fn sensitivity_guards_limit_passive_screen_to_single_task_and_filter_noise() {
    let now = now_sample(); // 2026-11-22 星期日 14:00
    let policy = PassiveRoutingPolicy::default();

    // 1. 被动识屏/聊天一屏出现 3 条日程 -> 严格只取最新 1 条，绝不连抓多条刷屏
    let chat_dump = "\
张三: 明天上午10:00 需求对齐会\n\
李四: 明天下午14:00 接口评审\n\
王五: 明天下午16:30 线上腾讯会议发布确认";
    let passive_out = build_local_passive_suggestion_with_policy(
        TaskSource::PassiveScreen,
        chat_dump,
        None,
        Some("微信"),
        &policy,
        now,
        &[],
    )
    .expect("被动聊天识屏应保留最新一条");
    assert!(
        passive_out.extra_tasks.is_empty(),
        "被动识屏严禁连抓多条，actual extra={}",
        passive_out.extra_tasks.len()
    );
    assert!(
        passive_out.task.unwrap().title.contains("发布确认"),
        "应保留最底部最新一条"
    );

    // 2. 低信号页面（GitHub/购物车/B站首页/文档页）即使含时间词也不应误触发
    for (url, title, txt) in [
        (
            "https://github.com/tauri-apps/tauri",
            "tauri-apps/tauri - GitHub",
            "明天下午3点开会讨论 release_date 和 roadmap",
        ),
        (
            "https://cart.jd.com/cart.action",
            "我的购物车 - 京东",
            "购物车商品 领券立减200 限时优惠 双十一",
        ),
        (
            "https://www.bilibili.com/",
            "哔哩哔哩 (゜-゜)つロ 干杯~-bilibili",
            "每日任务 领福利 优惠券 明日 12:00",
        ),
    ] {
        assert!(
            build_local_passive_suggestion_with_policy(
                TaskSource::PassiveBrowser,
                txt,
                Some(url),
                Some(title),
                &policy,
                now,
                &[],
            )
            .is_none(),
            "低信号页面不应误触发: {url}"
        );
    }

    // 3. 普通在售电商商品浏览（非缺货/补货/降价提醒语境）不应触发 Watch
    assert!(
        build_local_passive_suggestion_with_policy(
            TaskSource::PassiveBrowser,
            "Sony WH-1000XM5 现货热卖 官方正品 领券直降 国补享优惠",
            Some("https://item.jd.com/1000555666.html"),
            Some("Sony WH-1000XM5 - 京东"),
            &policy,
            now,
            &[],
        )
        .is_none(),
        "普通在售电商浏览不应触发盯梢"
    );
}

