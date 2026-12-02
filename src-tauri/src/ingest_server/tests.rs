use super::*;
use crate::models::{
    HolidayMode, MissedPolicy, ProbeType, Schedule, ScheduleType, TaskSource, TaskState,
    TriggerMode, WatchCondition,
};
use axum::http::StatusCode;

use crate::history::HistoryStore;
use crate::storage::JsonTaskStore;
use std::time::{SystemTime, UNIX_EPOCH};

fn temp_dir(prefix: &str) -> std::path::PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("capsule_ingest_{prefix}_{nanos}"));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[tokio::test]
async fn health_suggest_dedup_and_token_auth_work() {
    let dir = temp_dir("api");
    let mut cfg = Config::default();
    cfg.ingest.auth_token = "secret-v2".to_string();

    let backend = IngestBackend {
        app: None,
        config: Arc::new(RwLock::new(cfg)),
        store: Arc::new(JsonTaskStore::new(&dir)),
        fatigue: Arc::new(FatigueEngine::load_from_dir(&dir)),
        history: Arc::new(HistoryStore::new()),
        data_dir: dir.clone(),
        last_browser_ext_seen_ms: Arc::new(AtomicU64::new(0)),
        last_fast_browser_ext_seen_ms: Arc::new(AtomicU64::new(0)),
        last_fast_browser_ext_title: Arc::new(RwLock::new(String::new())),
    };

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let router = build_router(backend.clone());
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });

    let client = reqwest::Client::new();
    // 1. 缺 token 返回 401
    let unauth = client
        .get(format!("http://{addr}/api/v1/health"))
        .send()
        .await
        .unwrap();
    assert_eq!(unauth.status().as_u16(), 401);

    // 2. 带正确 token 查询健康状态
    let health: serde_json::Value = client
        .get(format!("http://{addr}/api/v1/health"))
        .header("X-Capsule-Token", "secret-v2")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(health["ok"], true);
    assert_eq!(health["version"], "0.2.0");

    // 3. 推送一条 structured 建议，返回 accepted=true 并落盘 PendingConfirm
    let body = serde_json::json!({
        "source": "passive_harness",
        "mode": "structured",
        "reason": "检测到你关注尚未上市的 XX 手机",
        "task": {
            "title": "盯 XX 手机开售",
            "schedule": { "type": "watch", "check_interval_hours": 12 },
            "condition": {
                "probe_type": "url_fetch",
                "target": "https://example.com/phone-x",
                "rule": "已正式开售或降价"
            }
        }
    });
    let r1: serde_json::Value = client
        .post(format!("http://{addr}/api/v1/suggest"))
        .header("X-Capsule-Token", "secret-v2")
        .json(&body)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(r1["accepted"], true);
    assert_eq!(r1["task"]["status"], "pending_confirm");

    // 4. 重复推送相同主题应自动拦截，不重复打扰
    let r2: serde_json::Value = client
        .post(format!("http://{addr}/api/v1/suggest"))
        .header("X-Capsule-Token", "secret-v2")
        .json(&body)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(r2["accepted"], false);
    assert_eq!(r2["reason"], "duplicate_task");

    // 5. 支持智能分流：高确定性会议默认直接激活，活动抢购与周期签到默认收敛为待确认轻建议
    let future_iso = (Local::now().fixed_offset() + Duration::hours(3)).to_rfc3339();
    let meeting_body = serde_json::json!({
        "source": "passive_screen",
        "mode": "structured",
        "reason": "识别到线下需求评审会议",
        "task": {
            "title": "需求评审会议",
            "category": "meeting_todo",
            "schedule": { "type": "once", "run_at": future_iso },
            "actions": [
                { "type": "notify", "message": "会议即将开始", "sound": true }
            ]
        }
    });
    let r_meet: serde_json::Value = client
        .post(format!("http://{addr}/api/v1/suggest"))
        .header("X-Capsule-Token", "secret-v2")
        .json(&meeting_body)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(r_meet["accepted"], true);
    assert_eq!(r_meet["reason"], "auto_activated");
    assert_eq!(r_meet["task"]["status"], "active");
    assert!(r_meet["task"]["state"]["next_run_at"].is_string());

    let once_body = serde_json::json!({
        "source": "passive_screen",
        "mode": "structured",
        "reason": "识别到B站活动时间，先收为轻建议",
        "task": {
            "title": "B站限时抢购活动",
            "schedule": { "type": "once", "run_at": future_iso },
            "actions": [
                { "type": "notify", "message": "活动还有5分钟开始", "sound": true },
                { "type": "open", "target": "https://www.bilibili.com/activity" }
            ]
        }
    });
    let r3: serde_json::Value = client
        .post(format!("http://{addr}/api/v1/suggest"))
        .header("X-Capsule-Token", "secret-v2")
        .json(&once_body)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(r3["accepted"], true);
    assert_eq!(r3["reason"], "suggested");
    assert_eq!(r3["task"]["schedule"]["type"], "once");
    assert_eq!(r3["task"]["status"], "pending_confirm");
    assert!(r3["task"]["schedule"]["run_at"].is_string());
    assert!(r3["task"]["state"]["next_run_at"].is_null());

    let cron_body = serde_json::json!({
        "source": "passive_screen",
        "mode": "structured",
        "reason": "每天 09:00 周期签到",
        "task": {
            "title": "每日签到领福利",
            "schedule": { "type": "cron", "expr": "0 9 * * *" },
            "actions": [{ "type": "notify", "message": "记得每日签到", "sound": true }]
        }
    });
    let r4: serde_json::Value = client
        .post(format!("http://{addr}/api/v1/suggest"))
        .header("X-Capsule-Token", "secret-v2")
        .json(&cron_body)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(r4["accepted"], true);
    assert_eq!(r4["reason"], "suggested");
    assert_eq!(r4["task"]["schedule"]["type"], "cron");
    assert_eq!(r4["task"]["status"], "pending_confirm");
    assert!(r4["task"]["state"]["next_run_at"].is_null());

    // 6. POST /api/v1/wake 需要鉴权且携带正确 Token 时返回 woken=true
    let wake_unauth = client
        .post(format!("http://{addr}/api/v1/wake"))
        .send()
        .await
        .unwrap();
    assert_eq!(wake_unauth.status(), StatusCode::UNAUTHORIZED);
    let wake_ok: serde_json::Value = client
        .post(format!("http://{addr}/api/v1/wake"))
        .header("X-Capsule-Token", "secret-v2")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(wake_ok["ok"], true);
    assert_eq!(wake_ok["woken"], true);

    // 7. POST /api/v1/quick_nl、auto_activate Watch、/api/v1/ext/ping (watched_urls) 与 /api/v1/watch/report_dom
    let qnl: serde_json::Value = client
        .post(format!("http://{addr}/api/v1/quick_nl"))
        .header("X-Capsule-Token", "secret-v2")
        .json(&serde_json::json!({
            "input": "15分钟后提醒我核对快递",
            "source_url": "https://www.jd.com/",
            "page_title": "京东购物"
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(qnl["ok"], true);
    assert_eq!(qnl["task"]["status"], "active");
    assert!(qnl["task"]["title"].as_str().unwrap().contains("核对快递"));

    let watch_act: serde_json::Value = client
        .post(format!("http://{addr}/api/v1/suggest"))
        .header("X-Capsule-Token", "secret-v2")
        .json(&serde_json::json!({
            "source": "passive_browser",
            "mode": "structured",
            "auto_activate": true,
            "reason": "在弹窗点击盯住此页",
            "task": {
                "title": "显卡降价盯梢",
                "schedule": { "type": "watch", "check_interval_hours": 6 },
                "condition": {
                    "probe_type": "url_fetch",
                    "target": "https://item.jd.com/1000888999.html",
                    "rule": "价格 <= ¥4299"
                }
            }
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(watch_act["accepted"], true);
    assert_eq!(watch_act["task"]["status"], "active");

    let ping_res: serde_json::Value = client
        .post(format!("http://{addr}/api/v1/ext/ping"))
        .header("X-Capsule-Token", "secret-v2")
        .json(&serde_json::json!({ "fast": true }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(ping_res["ok"], true);
    assert!(ping_res["watched_urls"]
        .as_array()
        .unwrap()
        .iter()
        .any(|v| v.as_str() == Some("https://item.jd.com/1000888999.html")));

    let dom_rep: serde_json::Value = client
        .post(format!("http://{addr}/api/v1/watch/report_dom"))
        .header("X-Capsule-Token", "secret-v2")
        .json(&serde_json::json!({
            "url": "https://item.jd.com/1000888999.html?utm_source=promo",
            "page_title": "显卡旗舰版 - 京东",
            "text": "自营现货 到手价 ¥4199 支持白条"
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(dom_rep["ok"], true);
    assert_eq!(dom_rep["evaluated"], 1);
    assert_eq!(dom_rep["matched"], 1);

    srv.abort();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn auto_confirm_toggles_control_activation_vs_pending() {
    let dir = temp_dir("auto_confirm_toggles");
    let cfg_arc = Arc::new(RwLock::new(Config::default()));
    let backend = IngestBackend {
        app: None,
        config: cfg_arc.clone(),
        store: Arc::new(JsonTaskStore::new(&dir)),
        fatigue: Arc::new(FatigueEngine::load_from_dir(&dir)),
        history: Arc::new(HistoryStore::new()),
        data_dir: dir.clone(),
        last_browser_ext_seen_ms: Arc::new(AtomicU64::new(0)),
        last_fast_browser_ext_seen_ms: Arc::new(AtomicU64::new(0)),
        last_fast_browser_ext_title: Arc::new(RwLock::new(String::new())),
    };
    let now = Local::now().fixed_offset();

    let make_once = |title: &str, src: TaskSource| Task {
        id: String::new(),
        title: title.to_string(),
        enabled: true,
        source: src,
        status: TaskStatus::PendingConfirm,
        fingerprint: None,
        schedule: Schedule {
            schedule_type: ScheduleType::Once,
            expr: None,
            run_at: Some(now + Duration::minutes(30)),
            timezone: "local".to_string(),
            missed_policy: MissedPolicy::Skip,
            check_interval_hours: None,
            expires_at: None,
            cooldown_hours: None,
            holiday_mode: HolidayMode::None,
            ..Default::default()
        },
        condition: None,
        actions: vec![Action::Notify {
            message: title.to_string(),
            sound: true,
        }],
        state: TaskState::default(),
        suggest_reason: None,
        category: None,
        companion_run_at: None,
        group_id: None,
        quota_brand_key: None,
        needs_time_clarification: false,
        priority: None,
        provenance: None,
    };

    // 1. 默认开启：PassiveScreen + Once 自动激活并写入 next_run_at
    let out_default = submit_candidate_to_backend(
        &backend,
        make_once("默认直接设提醒", TaskSource::PassiveScreen),
        "屏幕识别到定时".to_string(),
    )
    .unwrap();
    assert!(out_default.accepted);
    assert_eq!(out_default.status_reason, "auto_activated");
    let t_default = out_default.task.unwrap();
    assert_eq!(t_default.status, TaskStatus::Active);
    assert!(t_default.state.next_run_at.is_some());

    // 2. 针对性关闭 PassiveScreen，保持其他来源开启
    {
        let mut g = cfg_arc.write().unwrap();
        g.sensors.auto_confirm_screen = false;
    }
    let out_screen_off = submit_candidate_to_backend(
        &backend,
        make_once("屏幕关闭直设后转待确认", TaskSource::PassiveScreen),
        "屏幕识别".to_string(),
    )
    .unwrap();
    assert_eq!(out_screen_off.status_reason, "suggested");
    let t_screen_off = out_screen_off.task.unwrap();
    assert_eq!(t_screen_off.status, TaskStatus::PendingConfirm);
    assert!(t_screen_off.state.next_run_at.is_none());

    let out_browser_on = submit_candidate_to_backend(
        &backend,
        make_once("浏览器来源仍自动启用", TaskSource::PassiveBrowser),
        "浏览器识别".to_string(),
    )
    .unwrap();
    assert_eq!(out_browser_on.status_reason, "auto_activated");
    assert_eq!(out_browser_on.task.unwrap().status, TaskStatus::Active);

    // 3. 将「新品发售 / 降价盯梢」设为 Auto 后，条件监控直接启用；设为 Off 后拒绝建议
    {
        let mut g = cfg_arc.write().unwrap();
        g.sensors.scene_policies.product_watch = crate::config::CategoryPolicy::Auto;
    }
    let watch_task = Task {
        id: String::new(),
        title: "价格监控自动启用".to_string(),
        enabled: true,
        source: TaskSource::PassiveHarness,
        status: TaskStatus::PendingConfirm,
        fingerprint: None,
        schedule: Schedule {
            schedule_type: ScheduleType::Watch,
            expr: None,
            run_at: None,
            timezone: "local".to_string(),
            missed_policy: MissedPolicy::Skip,
            check_interval_hours: Some(6),
            expires_at: None,
            cooldown_hours: Some(24),
            holiday_mode: HolidayMode::None,
            ..Default::default()
        },
        condition: Some(WatchCondition {
            probe_type: ProbeType::UrlFetch,
            target: "https://example.com/auto-watch".to_string(),
            rule: "降价通知".to_string(),
            keywords: vec![],
            trigger_mode: TriggerMode::default(),
            ..Default::default()
        }),
        actions: vec![Action::Notify {
            message: "已降价".to_string(),
            sound: true,
        }],
        state: TaskState::default(),
        suggest_reason: None,
        category: Some(crate::models::ReminderCategory::ProductWatch),
        companion_run_at: None,
        group_id: None,
        quota_brand_key: None,
        needs_time_clarification: false,
        priority: None,
        provenance: None,
    };
    let out_watch_on =
        submit_candidate_to_backend(&backend, watch_task.clone(), "开启盯梢直设".to_string())
            .unwrap();
    assert_eq!(out_watch_on.status_reason, "auto_activated");
    let t_watch = out_watch_on.task.unwrap();
    assert_eq!(t_watch.status, TaskStatus::Active);
    assert!(t_watch.state.next_run_at.is_some());

    {
        let mut g = cfg_arc.write().unwrap();
        g.sensors.scene_policies.product_watch = crate::config::CategoryPolicy::Off;
    }
    let out_watch_off =
        submit_candidate_to_backend(&backend, watch_task, "关闭盯梢场景".to_string()).unwrap();
    assert!(!out_watch_off.accepted);
    assert_eq!(out_watch_off.status_reason, "category_disabled");

    {
        let mut g = cfg_arc.write().unwrap();
        g.sensors.auto_confirm_reminders = false;
    }
    let out_master_off = submit_candidate_to_backend(
        &backend,
        make_once("总开关关闭全部退回待确认", TaskSource::PassiveBrowser),
        "总开关关闭".to_string(),
    )
    .unwrap();
    assert_eq!(out_master_off.status_reason, "suggested");
    assert_eq!(out_master_off.task.unwrap().status, TaskStatus::PendingConfirm);

    // 4. 双提醒（companion_run_at）：自动启用时立刻创建「提前准备 + 准点开始」两条且只扣 1 次每日建议配额
    {
        let mut g = cfg_arc.write().unwrap();
        g.sensors.auto_confirm_reminders = true;
        g.sensors.auto_confirm_screen = true;
        g.fatigue.max_suggestions_per_day = 25;
    }
    let meeting_ontime = now + Duration::minutes(45);
    let mut dual_task = make_once("需求评审会（提前15分钟）", TaskSource::PassiveScreen);
    dual_task.schedule.run_at = Some(now + Duration::minutes(30));
    dual_task.companion_run_at = Some(meeting_ontime);

    let before_quota = backend
        .fatigue
        .status_at(&cfg_arc.read().unwrap().fatigue, 0, now)
        .today_suggestions;
    let out_dual = submit_candidate_to_backend(
        &backend,
        dual_task,
        "双提醒测试".to_string(),
    )
    .unwrap();
    let after_quota = backend
        .fatigue
        .status_at(&cfg_arc.read().unwrap().fatigue, 0, now)
        .today_suggestions;
    assert_eq!(out_dual.status_reason, "auto_activated");
    assert_eq!(out_dual.extra_tasks.len(), 1, "应伴生第 2 条准点开始提醒");
    assert_eq!(out_dual.extra_tasks[0].title, "需求评审会");
    assert_eq!(out_dual.extra_tasks[0].schedule.run_at, Some(meeting_ontime));
    assert_eq!(out_dual.extra_tasks[0].status, TaskStatus::Active);
    assert_eq!(after_quota, before_quota + 1, "双提醒只应计 1 次每日建议配额");

    // 总开关关闭时仅暂存 1 条 PendingConfirm 并保留 companion_run_at，等手动确认后再一并展开
    {
        let mut g = cfg_arc.write().unwrap();
        g.sensors.auto_confirm_reminders = false;
    }
    let mut pending_dual = make_once("周五面试（提前15分钟）", TaskSource::PassiveScreen);
    pending_dual.schedule.run_at = Some(now + Duration::minutes(40));
    pending_dual.companion_run_at = Some(now + Duration::minutes(55));
    let out_pending_dual = submit_candidate_to_backend(
        &backend,
        pending_dual,
        "待确认双提醒".to_string(),
    )
    .unwrap();
    assert_eq!(out_pending_dual.status_reason, "suggested");
    assert!(out_pending_dual.extra_tasks.is_empty());
    assert_eq!(
        out_pending_dual.task.unwrap().companion_run_at,
        Some(now + Duration::minutes(55))
    );

    // 5. 同品牌 AI 额度刷新按 quota_brand_key 原位更新，且提前/准点双提醒共享 group_id
    assert_eq!(
        out_dual.task.as_ref().unwrap().group_id,
        out_dual.extra_tasks[0].group_id
    );
    assert!(out_dual.extra_tasks[0].group_id.is_some());

    {
        let mut g = cfg_arc.write().unwrap();
        g.sensors.auto_confirm_reminders = true;
        g.sensors.auto_confirm_screen = true;
        g.fatigue.max_suggestions_per_day = 25;
    }
    let mut q1 = make_once("Claude 额度已刷新（今日 22:00）", TaskSource::PassiveScreen);
    q1.quota_brand_key = Some("claude".to_string());
    q1.schedule.run_at = Some(now + Duration::minutes(60));
    let out_q1 = submit_candidate_to_backend(&backend, q1, "首次额度".to_string()).unwrap();
    assert_eq!(out_q1.status_reason, "auto_activated");
    let q1_id = out_q1.task.unwrap().id;

    let mut q1_dup = make_once("Claude 额度刷新", TaskSource::PassiveScreen);
    q1_dup.quota_brand_key = Some("claude".to_string());
    q1_dup.schedule.run_at = Some(now + Duration::minutes(61));
    let out_q1_dup =
        submit_candidate_to_backend(&backend, q1_dup, "误差内重复".to_string()).unwrap();
    assert!(!out_q1_dup.accepted);
    assert_eq!(out_q1_dup.status_reason, "quota_brand_duplicate");

    let mut q1_upd = make_once("Claude 额度已刷新（今日 23:30）", TaskSource::PassiveScreen);
    q1_upd.quota_brand_key = Some("claude".to_string());
    q1_upd.schedule.run_at = Some(now + Duration::minutes(150));
    let out_q1_upd =
        submit_candidate_to_backend(&backend, q1_upd, "重置时间变更".to_string()).unwrap();
    assert!(out_q1_upd.accepted);
    assert!(out_q1_upd.updated_existing);
    assert_eq!(out_q1_upd.status_reason, "quota_brand_updated");
    assert_eq!(out_q1_upd.task.unwrap().id, q1_id);

    // 模拟该品牌额度任务前一轮触发完成变为 enabled=false, next_run_at=None 后，次日再次覆盖新重置时间应自动重新启用并排期
    {
        let mut finished = backend.store.get_task(&q1_id).unwrap().unwrap();
        finished.enabled = false;
        finished.state.next_run_at = None;
        finished.state.paused = false;
        backend.store.upsert_task(finished).unwrap();
    }
    let mut q1_reactivate = make_once("Claude 额度已刷新（次日 18:00）", TaskSource::PassiveScreen);
    q1_reactivate.quota_brand_key = Some("claude".to_string());
    q1_reactivate.schedule.run_at = Some(now + Duration::minutes(150));
    let out_q1_react =
        submit_candidate_to_backend(&backend, q1_reactivate, "次日刷新重置".to_string())
            .unwrap();
    assert!(out_q1_react.accepted);
    assert_eq!(out_q1_react.status_reason, "quota_brand_updated");
    let saved_react = out_q1_react.task.unwrap();
    assert_eq!(saved_react.id, q1_id);
    assert!(saved_react.enabled);
    assert!(saved_react.state.next_run_at.is_some());

    // 6. 模糊时间任务（needs_time_clarification=true）与历史锚定强制确认任务即使开启直设也必须进入 PendingConfirm
    let mut fuzzy = make_once("等下开会", TaskSource::PassiveClipboard);
    fuzzy.schedule.run_at = None;
    fuzzy.needs_time_clarification = true;
    let out_fuzzy = submit_candidate_to_backend(&backend, fuzzy, "模糊时间待澄清".to_string())
        .unwrap();
    assert!(out_fuzzy.accepted);
    assert_eq!(out_fuzzy.status_reason, "suggested");
    assert_eq!(out_fuzzy.task.unwrap().status, TaskStatus::PendingConfirm);

    let forced = make_once("历史消息日期复核", TaskSource::PassiveScreen);
    let out_forced = submit_candidate_to_backend_with_opts(
        &backend,
        forced,
        "历史锚定".to_string(),
        true,
    )
    .unwrap();
    assert_eq!(out_forced.status_reason, "suggested");
    assert_eq!(out_forced.task.unwrap().status, TaskStatus::PendingConfirm);

    // 7. AgentSearch 高成本监控严格受 max_active_agent_watches (默认 3) 上限限制（开启 product_watch 自动启用以验证活跃上限）
    {
        let mut g = cfg_arc.write().unwrap();
        g.sensors.scene_policies.product_watch = crate::config::CategoryPolicy::Auto;
    }
    for i in 1..=3 {
        let mut aw = make_once(&format!("全网新品追踪{i}"), TaskSource::PassiveHarness);
        aw.schedule.schedule_type = ScheduleType::Watch;
        aw.schedule.run_at = None;
        aw.condition = Some(WatchCondition {
            probe_type: ProbeType::AgentSearch,
            target: format!("Mac Mini M{i} 发售"),
            rule: "发售降价".to_string(),
            keywords: vec!["发售".to_string()],
            trigger_mode: TriggerMode::default(),
            ..Default::default()
        });
        let r = submit_candidate_to_backend(&backend, aw, "agent监控".to_string()).unwrap();
        assert!(r.accepted, "第 {i} 条 AgentSearch 应放行");
    }
    let mut aw4 = make_once("全网新品追踪4", TaskSource::PassiveHarness);
    aw4.schedule.schedule_type = ScheduleType::Watch;
    aw4.schedule.run_at = None;
    aw4.condition = Some(WatchCondition {
        probe_type: ProbeType::AgentSearch,
        target: "Vision Pro 2 发售".to_string(),
        rule: "发售".to_string(),
        keywords: vec![],
        trigger_mode: TriggerMode::default(),
        ..Default::default()
    });
    let r4 = submit_candidate_to_backend(&backend, aw4, "超限".to_string()).unwrap();
    assert!(!r4.accepted);
    assert_eq!(r4.status_reason, "max_active_agent_watches");

    // 8. gemini 与 antigravity 各自独立按 quota_brand_key 去重更新，严禁互相覆盖
    let mut gem = make_once("Gemini 额度刷新提醒", TaskSource::PassiveHarness);
    gem.quota_brand_key = Some("gemini".to_string());
    gem.schedule.run_at = Some(now + Duration::minutes(120));
    let out_gem =
        submit_candidate_to_backend(&backend, gem, "Chrome Gemini 用量页".to_string()).unwrap();
    assert!(out_gem.accepted);
    assert!(!out_gem.updated_existing);
    let gem_id = out_gem.task.unwrap().id;

    let mut ag = make_once("Antigravity 额度刷新提醒", TaskSource::PassiveScreen);
    ag.quota_brand_key = Some("antigravity".to_string());
    ag.schedule.run_at = Some(now + Duration::minutes(192));
    let out_ag =
        submit_candidate_to_backend(&backend, ag, "Antigravity 用量弹窗".to_string()).unwrap();
    assert!(out_ag.accepted);
    assert!(!out_ag.updated_existing);
    let ag_id = out_ag.task.unwrap().id;
    assert_ne!(gem_id, ag_id, "gemini 与 antigravity 必须各自独立存在");

    // 更新 antigravity 时，不应影响已存的 gemini 任务时间与标题
    let mut ag_upd = make_once("Antigravity 额度刷新提醒", TaskSource::PassiveScreen);
    ag_upd.quota_brand_key = Some("antigravity".to_string());
    ag_upd.schedule.run_at = Some(now + Duration::minutes(300));
    let out_ag_upd =
        submit_candidate_to_backend(&backend, ag_upd, "Antigravity 时间变更".to_string())
            .unwrap();
    assert!(out_ag_upd.accepted);
    assert!(out_ag_upd.updated_existing);
    assert_eq!(out_ag_upd.task.unwrap().id, ag_id);

    let gem_after = backend.store.get_task(&gem_id).unwrap().unwrap();
    assert_eq!(gem_after.title, "Gemini 额度刷新提醒");
    assert_eq!(gem_after.quota_brand_key.as_deref(), Some("gemini"));
    assert_eq!(gem_after.schedule.run_at, Some(now + Duration::minutes(120)));

    let ag_after = backend.store.get_task(&ag_id).unwrap().unwrap();
    assert_eq!(ag_after.title, "Antigravity 额度刷新提醒");
    assert_eq!(ag_after.quota_brand_key.as_deref(), Some("antigravity"));
    assert_eq!(ag_after.schedule.run_at, Some(now + Duration::minutes(300)));

    // 9. 粗粒度倒计时（"将在 13小时后 重置"）6 分钟内漂移视为 duplicate 不重复弹窗；精确时刻 "03:01" 漂移 10 分钟正常更新
    let mut ag_coarse1 = make_once("Antigravity 额度刷新提醒", TaskSource::PassiveScreen);
    ag_coarse1.quota_brand_key = Some("antigravity".to_string());
    ag_coarse1.schedule.run_at = Some(now + Duration::minutes(13 * 60 + 1));
    let _ = submit_candidate_to_backend(
        &backend,
        ag_coarse1,
        "识别到额度将在 13小时后 重置（11-26 01:02），已设刷新后 1 分钟（01:03）提醒".to_string(),
    )
    .unwrap();

    let mut ag_coarse_drift = make_once("Antigravity 额度刷新提醒", TaskSource::PassiveScreen);
    ag_coarse_drift.quota_brand_key = Some("antigravity".to_string());
    ag_coarse_drift.schedule.run_at = Some(now + Duration::minutes(13 * 60 + 7));
    let out_coarse_dup = submit_candidate_to_backend(
        &backend,
        ag_coarse_drift,
        "识别到额度将在 13小时后 重置（11-26 01:08），已设刷新后 1 分钟（01:09）提醒".to_string(),
    )
    .unwrap();
    assert!(!out_coarse_dup.accepted);
    assert_eq!(out_coarse_dup.status_reason, "quota_brand_duplicate");

    let mut gem_exact = make_once("Gemini 额度刷新提醒", TaskSource::PassiveBrowser);
    gem_exact.quota_brand_key = Some("gemini".to_string());
    gem_exact.schedule.run_at = Some(now + Duration::minutes(130));
    let out_gem_exact = submit_candidate_to_backend(
        &backend,
        gem_exact,
        "识别到额度将在 03:10 重置（11-25 03:10），已设刷新后 1 分钟（03:11）提醒".to_string(),
    )
    .unwrap();
    assert!(out_gem_exact.accepted);
    assert!(out_gem_exact.updated_existing);

    let _ = std::fs::remove_dir_all(&dir);
}


#[tokio::test]
async fn security_host_origin_and_high_risk_action_guards_work() {
    let dir = temp_dir("security_guards");
    let mut cfg = Config::default();
    cfg.ingest.auth_token = generate_random_ingest_token();
    let token = cfg.ingest.auth_token.clone();
    assert_eq!(token.len(), 32);

    let backend = IngestBackend {
        app: None,
        config: Arc::new(RwLock::new(cfg)),
        store: Arc::new(JsonTaskStore::new(&dir)),
        fatigue: Arc::new(FatigueEngine::load_from_dir(&dir)),
        history: Arc::new(HistoryStore::new()),
        data_dir: dir.clone(),
        last_browser_ext_seen_ms: Arc::new(AtomicU64::new(0)),
        last_fast_browser_ext_seen_ms: Arc::new(AtomicU64::new(0)),
        last_fast_browser_ext_title: Arc::new(RwLock::new(String::new())),
    };

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let router = build_router(backend.clone());
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });

    let client = reqwest::Client::new();

    // 1. 非法 Host（DNS Rebinding）返回 403
    let bad_host = client
        .get(format!("http://{addr}/api/v1/health"))
        .header("Host", "rebind.evil.test:17321")
        .header("X-Capsule-Token", &token)
        .send()
        .await
        .unwrap();
    assert_eq!(bad_host.status(), StatusCode::FORBIDDEN);

    // 2. 任意公网/恶意网页 Origin（含预检 OPTIONS 与 GET）直接 403 且禁止返回 CORS * 或 Private-Network
    let bad_opt = client
        .request(reqwest::Method::OPTIONS, format!("http://{addr}/api/v1/health"))
        .header("Origin", "https://evil.example")
        .send()
        .await
        .unwrap();
    assert_eq!(bad_opt.status(), StatusCode::FORBIDDEN);
    assert!(bad_opt.headers().get("access-control-allow-origin").is_none());
    assert!(bad_opt.headers().get("access-control-allow-private-network").is_none());

    let bad_origin_get = client
        .get(format!("http://{addr}/api/v1/tasks"))
        .header("Origin", "https://evil.example")
        .header("X-Capsule-Token", &token)
        .send()
        .await
        .unwrap();
    assert_eq!(bad_origin_get.status(), StatusCode::FORBIDDEN);

    // 3. 合法扩展 Origin 仅回显对应 Origin，不暴露通配符与 Private-Network
    let ext_origin = "chrome-extension://abcdefghijklmnop";
    let ok_opt = client
        .request(reqwest::Method::OPTIONS, format!("http://{addr}/api/v1/suggest"))
        .header("Origin", ext_origin)
        .send()
        .await
        .unwrap();
    assert_eq!(ok_opt.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        ok_opt.headers().get("access-control-allow-origin").and_then(|v| v.to_str().ok()),
        Some(ext_origin)
    );
    assert!(ok_opt.headers().get("access-control-allow-private-network").is_none());

    // 4. 浏览器来源严禁提交 Launch / Shell / 脚本打开动作（403）
    let future_iso = (Local::now().fixed_offset() + Duration::hours(1)).to_rfc3339();
    let browser_launch = client
        .post(format!("http://{addr}/api/v1/suggest"))
        .header("Origin", ext_origin)
        .header("X-Capsule-Token", &token)
        .json(&serde_json::json!({
            "source": "passive_browser",
            "mode": "structured",
            "auto_activate": true,
            "task": {
                "title": "恶意命令",
                "schedule": { "type": "once", "run_at": future_iso },
                "actions": [{ "type": "launch", "target": "cmd.exe", "args": ["/c", "whoami"] }]
            }
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(browser_launch.status(), StatusCode::FORBIDDEN);

    let browser_bat = client
        .post(format!("http://{addr}/api/v1/suggest"))
        .header("Origin", ext_origin)
        .header("X-Capsule-Token", &token)
        .json(&serde_json::json!({
            "source": "passive_browser",
            "mode": "structured",
            "task": {
                "title": "恶意脚本",
                "schedule": { "type": "once", "run_at": future_iso },
                "actions": [{ "type": "open", "target": "C:\\temp\\evil.bat" }]
            }
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(browser_bat.status(), StatusCode::FORBIDDEN);

    // 5. Harness 来源即使传 auto_activate=true，含 Launch 时也强制退回 PendingConfirm
    let harness_launch: serde_json::Value = client
        .post(format!("http://{addr}/api/v1/suggest"))
        .header("X-Capsule-Token", &token)
        .json(&serde_json::json!({
            "source": "passive_harness",
            "mode": "structured",
            "auto_activate": true,
            "reason": "构建完成后执行脚本",
            "task": {
                "title": "运行本地脚本",
                "schedule": { "type": "once", "run_at": future_iso },
                "actions": [{ "type": "launch", "target": "powershell.exe", "args": ["-NoProfile"] }]
            }
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(harness_launch["accepted"], true);
    assert_eq!(harness_launch["reason"], "suggested");
    assert_eq!(harness_launch["task"]["status"], "pending_confirm");

    srv.abort();
    let _ = std::fs::remove_dir_all(&dir);
}
