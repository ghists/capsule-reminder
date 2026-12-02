use super::*;
use crate::config::LlmConfig;
use crate::models::{Action, ParseStats, ProbeType, ScheduleType, TaskSource, TaskStatus};
use chrono::{DateTime, Duration as ChronoDuration, FixedOffset};
use serde_json::Value;
use std::sync::Mutex;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

async fn read_http_request(socket: &mut TcpStream) -> String {
    let mut raw = Vec::new();
    let mut buf = [0u8; 4096];
    let mut header_end = None;
    let mut expected_body_len = 0usize;

    loop {
        let n = socket.read(&mut buf).await.unwrap();
        if n == 0 {
            break;
        }
        raw.extend_from_slice(&buf[..n]);
        if header_end.is_none() {
            if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                header_end = Some(pos + 4);
                let headers = String::from_utf8_lossy(&raw[..pos]).to_ascii_lowercase();
                for line in headers.lines() {
                    if let Some(v) = line.strip_prefix("content-length:") {
                        expected_body_len = v.trim().parse::<usize>().unwrap_or(0);
                    }
                }
            }
        }
        if let Some(h_end) = header_end {
            if raw.len() >= h_end + expected_body_len {
                break;
            }
        }
    }

    String::from_utf8_lossy(&raw).to_string()
}

fn now_fixed() -> DateTime<FixedOffset> {
    DateTime::parse_from_rfc3339("2026-11-19T14:00:00+08:00").unwrap()
}

#[test]
fn extract_json_strips_think_and_markdown_fences() {
    let raw = r#"<think>分析时间中 {"ignore": 1}</think>
这里是结果：
```json
{
  "title": "包含大括号 {ok} 的提醒",
  "actions": []
}
```
谢谢"#;
    let extracted = extract_json_object(raw).unwrap();
    let val: Value = serde_json::from_str(&extracted).unwrap();
    assert_eq!(val["title"], "包含大括号 {ok} 的提醒");
}

#[test]
fn parse_llm_task_json_validates_cron_and_computes_three_runs() {
    let raw = r#"```json
{
  "title": "晚间创作准备",
  "schedule": {
"type": "cron",
"expr": "0 20 * * 1-5",
"missed_policy": "skip"
  },
  "actions": [
{ "type": "notify", "message": "开始创作" },
{ "type": "open", "target": "https://aistudio.google.com" },
{ "type": "launch", "target": "harness", "args": ["run", "--headless"] }
  ]
}
```"#;
    let preview = parse_llm_task_json(raw, now_fixed()).unwrap();
    assert_eq!(preview.task.title, "晚间创作准备");
    assert_eq!(preview.next_runs.len(), 3);
    assert!(preview.task.state.next_run_at.is_some());
    assert_eq!(preview.task.actions.len(), 3);
}

#[test]
fn parse_llm_task_json_rejects_invalid_cron_or_empty_actions() {
    let bad_cron = r#"{
      "title": "坏任务",
      "schedule": { "type": "cron", "expr": "99 25 * * *" },
      "actions": [{ "type": "notify", "message": "hi" }]
    }"#;
    assert!(parse_llm_task_json(bad_cron, now_fixed()).is_err());

    let no_action = r#"{
      "title": "无动作",
      "schedule": { "type": "once", "run_at": "2026-11-19T15:00:00+08:00" },
      "actions": []
    }"#;
    assert!(parse_llm_task_json(no_action, now_fixed()).is_err());
}

#[tokio::test]
async fn compile_natural_language_calls_mock_server_and_falls_back_on_response_format() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    let server = tokio::spawn(async move {
        for attempt in 0..2 {
            let (mut socket, _) = listener.accept().await.unwrap();
            let req_str = read_http_request(&mut socket).await;
            assert!(req_str.contains("2026-11-19T14:00:00+08:00"));
            assert!(req_str
                .to_ascii_lowercase()
                .contains("user-agent: capsulereminder/"));
            assert!(req_str
                .to_ascii_lowercase()
                .contains("authorization: bearer test-key"));

            let (status_line, body) = if attempt == 0 {
                assert!(req_str.contains("response_format"));
                (
                    "HTTP/1.1 400 Bad Request",
                    r#"{"error":{"message":"Unsupported parameter: response_format"}}"#
                        .to_string(),
                )
            } else {
                assert!(!req_str.contains("response_format"));
                let content = serde_json::json!({
                    "choices": [{
                        "message": {
                            "content": r#"{"title":"喝水提醒","schedule":{"type":"once","run_at":"2026-11-19T14:20:00+08:00"},"actions":[{"type":"notify","message":"该喝水了"}]}"#
                        }
                    }]
                });
                ("HTTP/1.1 200 OK", content.to_string())
            };

            let resp = format!(
                "{status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            socket.write_all(resp.as_bytes()).await.unwrap();
        }
    });

    let cfg = LlmConfig {
        base_url: format!("http://{addr}/v1"),
        api_key: "test-key".to_string(),
        model: "test-model".to_string(),
        timeout_secs: 5,
        ..Default::default()
    };

    let preview = compile_natural_language(&cfg, "20分钟后提醒我喝水", now_fixed())
        .await
        .expect("Mock LLM 编译应成功");

    assert_eq!(preview.task.title, "喝水提醒");
    assert_eq!(preview.next_runs.len(), 1);
    server.await.unwrap();
}

#[tokio::test]
async fn test_llm_connection_handles_ok_404_fallback_and_401() {
    // 1. /models 404 时自动回退到 /chat/completions 并成功
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    let server = tokio::spawn(async move {
        // 第一轮：GET /v1/models -> 404，POST /v1/chat/completions -> 200
        for idx in 0..2 {
            let (mut socket, _) = listener.accept().await.unwrap();
            let req = read_http_request(&mut socket).await;
            let (status_line, body) = if idx == 0 {
                assert!(req.starts_with("GET /v1/models"));
                ("HTTP/1.1 404 Not Found", "{}".to_string())
            } else {
                assert!(req.starts_with("POST /v1/chat/completions"));
                ("HTTP/1.1 200 OK", r#"{"choices":[{"message":{"content":"ok"}}]}"#.to_string())
            };
            let resp = format!(
                "{status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            socket.write_all(resp.as_bytes()).await.unwrap();
        }

        // 第二轮：GET /v1/models -> 401
        let (mut socket, _) = listener.accept().await.unwrap();
        let _req = read_http_request(&mut socket).await;
        let body = r#"{"error":"invalid api key"}"#;
        let resp = format!(
            "HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        socket.write_all(resp.as_bytes()).await.unwrap();
    });

    let cfg = LlmConfig {
        base_url: format!("http://{addr}/v1"),
        api_key: "k".to_string(),
        model: "m".to_string(),
        timeout_secs: 5,
        ..Default::default()
    };

    let ok_msg = test_llm_connection(&cfg).await.expect("回退后应连通成功");
    assert!(ok_msg.contains("连接成功"));

    let err_msg = test_llm_connection(&cfg).await.unwrap_err();
    assert!(err_msg.contains("认证失败"));

    server.await.unwrap();
}

#[tokio::test]
async fn fetch_llm_models_supports_openai_gemini_and_ollama_fallback() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    let server = tokio::spawn(async move {
        // 1. OpenAI 标准返回（含重复和乱序，验证排序去重）
        {
            let (mut socket, _) = listener.accept().await.unwrap();
            let req = read_http_request(&mut socket).await;
            assert!(req.starts_with("GET /v1/models"));
            let body = r#"{"data":[{"id":"gpt-4o"},{"id":"deepseek-chat"},{"id":"gpt-4o"}]}"#;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            socket.write_all(resp.as_bytes()).await.unwrap();
        }

        // 2. Gemini models/ 前缀格式
        {
            let (mut socket, _) = listener.accept().await.unwrap();
            let _req = read_http_request(&mut socket).await;
            let body = r#"{"models":[{"name":"models/gemini-2.5-flash"},{"name":"models/gemini-2.5-pro"}]}"#;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            socket.write_all(resp.as_bytes()).await.unwrap();
        }

        // 3. 本地 /v1/models 404 时回退 /api/tags
        {
            let (mut socket, _) = listener.accept().await.unwrap();
            let req = read_http_request(&mut socket).await;
            assert!(req.starts_with("GET /v1/models"));
            let resp = "HTTP/1.1 404 Not Found\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}";
            socket.write_all(resp.as_bytes()).await.unwrap();

            let (mut socket2, _) = listener.accept().await.unwrap();
            let req2 = read_http_request(&mut socket2).await;
            assert!(req2.starts_with("GET /api/tags"));
            let body = r#"{"models":[{"name":"qwen2.5:7b"},{"name":"llama3.2:3b"}]}"#;
            let resp2 = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            socket2.write_all(resp2.as_bytes()).await.unwrap();
        }

        // 4. 401 鉴权失败
        {
            let (mut socket, _) = listener.accept().await.unwrap();
            let _req = read_http_request(&mut socket).await;
            let resp = "HTTP/1.1 401 Unauthorized\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}";
            socket.write_all(resp.as_bytes()).await.unwrap();
        }
    });

    let cfg = LlmConfig {
        base_url: format!("http://{addr}/v1"),
        api_key: "".to_string(),
        model: "m".to_string(),
        timeout_secs: 5,
        ..Default::default()
    };

    let m1 = fetch_llm_models(&cfg).await.unwrap();
    assert_eq!(m1, vec!["deepseek-chat", "gpt-4o"]);

    let m2 = fetch_llm_models(&cfg).await.unwrap();
    assert_eq!(m2, vec!["gemini-2.5-flash", "gemini-2.5-pro"]);

    let m3 = fetch_llm_models(&cfg).await.unwrap();
    assert_eq!(m3, vec!["llama3.2:3b", "qwen2.5:7b"]);

    let e4 = fetch_llm_models(&cfg).await.unwrap_err();
    assert!(e4.contains("认证失败"));

    server.await.unwrap();
}

#[test]
fn compact_system_prompt_contains_iso_and_is_concise() {
    let prompt = build_system_prompt(now_fixed());
    assert!(prompt.contains("2026-11-19T14:00:00+08:00"));
    assert!(prompt.contains("catch_up_once"));
    assert!(
        prompt.chars().count() < 340,
        "精简后 System Prompt 应严格控制在 340 字以内以节约 Input Token，当前 {} 字",
        prompt.chars().count()
    );
}

#[tokio::test]
async fn compile_task_smart_saves_tokens_via_local_parser_and_cache() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let llm_requests = Arc::new(AtomicUsize::new(0));
    let llm_requests_srv = llm_requests.clone();

    let server = tokio::spawn(async move {
        // 预期复杂指令只会在第一次未命中缓存时请求一次 Mock Server
        let (mut socket, _) = listener.accept().await.unwrap();
        let req = read_http_request(&mut socket).await;
        assert!(req.contains("\"max_tokens\":320") || req.contains("\"max_tokens\": 320"));
        llm_requests_srv.fetch_add(1, Ordering::SeqCst);

        let content = serde_json::json!({
            "choices": [{
                "message": {
                    "content": r#"{"title":"打开 AI Studio 并运行 harness","schedule":{"type":"cron","expr":"0 20 * * 1-5","missed_policy":"skip"},"actions":[{"type":"open","target":"https://aistudio.google.com"},{"type":"launch","target":"harness","args":["--headless"]}]}"#
                }
            }]
        });
        let body = content.to_string();
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        socket.write_all(resp.as_bytes()).await.unwrap();
    });

    let cfg = LlmConfig {
        base_url: format!("http://{addr}/v1"),
        api_key: "test-key".to_string(),
        model: "test-model".to_string(),
        timeout_secs: 5,
        local_first: true,
        enable_cache: true,
        ..Default::default()
    };
    let cache = Mutex::new(ParseCache::default());
    let stats = Mutex::new(ParseStats::default());

    // 1. 常见中文指令完全本地 0 Token 解析，不产生 HTTP 请求
    let local_preview =
        compile_task_smart(&cfg, "20分钟后提醒我喝水", now_fixed(), &cache, &stats)
            .await
            .unwrap();
    assert_eq!(local_preview.source, "local");
    assert_eq!(llm_requests.load(Ordering::SeqCst), 0);

    // 2. 复杂指令首次回退 LLM
    let complex = "每周一到周五晚上8点打开 AI Studio 并运行 harness --headless";
    let llm_preview = compile_task_smart(&cfg, complex, now_fixed(), &cache, &stats)
        .await
        .unwrap();
    assert_eq!(llm_preview.source, "llm");
    assert_eq!(llm_requests.load(Ordering::SeqCst), 1);

    // 3. 相同复杂指令再次提交命中本地缓存，不产生第 2 次 HTTP 请求
    let later = now_fixed() + ChronoDuration::minutes(5);
    let cached_preview =
        compile_task_smart(&cfg, &format!("  {complex}  "), later, &cache, &stats)
            .await
            .unwrap();
    assert_eq!(cached_preview.source, "cache");
    assert_eq!(llm_requests.load(Ordering::SeqCst), 1);

    let snap = stats.lock().unwrap().clone();
    assert_eq!(snap.local_hits, 1);
    assert_eq!(snap.llm_calls, 1);
    assert_eq!(snap.cache_hits, 1);

    // 4. 短输入直接拦截
    let short_err = compile_task_smart(&cfg, "啊", now_fixed(), &cache, &stats)
        .await
        .unwrap_err();
    assert!(short_err.contains("指令过短"));

    server.await.unwrap();
}

#[test]
fn parse_cache_persists_to_disk_and_reloads_for_zero_api_hit() {
    use std::time::{SystemTime, UNIX_EPOCH};
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("capsule_pcache_test_{nanos}"));
    std::fs::create_dir_all(&dir).unwrap();

    let raw = r#"{"title":"持久化缓存测试","schedule":{"type":"cron","expr":"0 20 * * 1-5","missed_policy":"skip"},"actions":[{"type":"notify","message":"hi"}]}"#;
    let preview = parse_llm_task_json(raw, now_fixed()).unwrap();

    let mut cache = ParseCache::default();
    cache.insert("复杂测试指令", &preview.task, now_fixed());
    cache.save_to_dir(&dir).unwrap();
    assert_eq!(cache.len(), 1);
    assert!(dir.join("cache/parse_cache.json").is_file());

    let mut reloaded = ParseCache::load_from_dir(&dir);
    assert_eq!(reloaded.len(), 1);
    let hit = reloaded
        .get("复杂测试指令", now_fixed() + ChronoDuration::days(1))
        .expect("重载后 Cron 缓存应命中");
    assert_eq!(hit.source, "cache");
    assert_eq!(hit.task.title, "持久化缓存测试");

    reloaded.clear_and_save(&dir).unwrap();
    assert_eq!(reloaded.len(), 0);
    assert_eq!(ParseCache::load_from_dir(&dir).len(), 0);

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn passive_intent_and_watch_verdict_parse_from_mock_llm() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    let server = tokio::spawn(async move {
        // 1. 被动意图抽取响应
        {
            let (mut socket, _) = listener.accept().await.unwrap();
            let _req = read_http_request(&mut socket).await;
            let body = serde_json::json!({
                "choices": [{
                    "message": {
                        "content": r#"{"worth_watching":true,"reason":"检测到你在关注未上市商品","title":"盯 XX 手机开售","probe_type":"url_fetch","target":"https://example.com/phone","rule":"已现货开售","keywords":["开售","购买"],"check_interval_hours":6,"notify_message":"XX 手机开售了"}"#
                    }
                }]
            })
            .to_string();
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            socket.write_all(resp.as_bytes()).await.unwrap();
        }

        // 2. 条件达标判定响应
        {
            let (mut socket, _) = listener.accept().await.unwrap();
            let _req = read_http_request(&mut socket).await;
            let body = serde_json::json!({
                "choices": [{
                    "message": {
                        "content": r#"{"matched":true,"confidence":0.95,"summary":"商城显示已现货开售 4299 元","extracted_value":"4299元"}"#
                    }
                }]
            })
            .to_string();
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            socket.write_all(resp.as_bytes()).await.unwrap();
        }
    });

    let cfg = LlmConfig {
        base_url: format!("http://{addr}/v1"),
        api_key: "k".to_string(),
        model: "m".to_string(),
        timeout_secs: 5,
        ..Default::default()
    };

    let intent = evaluate_passive_intent(
        &cfg,
        TaskSource::PassiveBrowser,
        "XX 手机暂未上市，敬请期待",
        Some("https://example.com/phone"),
        Some("XX 手机官网"),
        12,
        5,
        now_fixed(),
    )
    .await
    .unwrap();
    assert!(intent.worth_watching);
    let task = intent.task.unwrap();
    assert_eq!(task.status, TaskStatus::PendingConfirm);
    assert_eq!(task.schedule.schedule_type, ScheduleType::Watch);

    let verdict = evaluate_watch_condition(
        &cfg,
        "盯 XX 手机开售",
        "已现货开售",
        &["开售".to_string()],
        "官方现货 4299 元立即购买",
        now_fixed(),
    )
    .await
    .unwrap();
    assert!(verdict.matched);
    assert!(verdict.confidence > 0.9);
    assert_eq!(verdict.extracted_value.as_deref(), Some("4299元"));

    server.await.unwrap();
}

#[tokio::test]
async fn local_zero_token_smart_routing_handles_event_checkin_and_watch_without_api_key() {
    let now = DateTime::parse_from_rfc3339("2026-11-20T14:00:00+08:00").unwrap();
    let no_key_cfg = LlmConfig {
        base_url: "https://api.openai.com/v1".to_string(),
        api_key: String::new(),
        model: "gpt-4o-mini".to_string(),
        ..Default::default()
    };
    assert!(!has_usable_llm_config(&no_key_cfg));

    // 1. B站活动海报 OCR 文本 -> Once 定点提醒（提前 5 分钟 + 带原网页 Open 动作）
    let event_res = evaluate_passive_intent(
        &no_key_cfg,
        TaskSource::PassiveScreen,
        "B站年度福利夜 11月25日 20:00 限时福利抢购大额优惠券",
        Some("https://www.bilibili.com/blackboard/era/promo2026"),
        Some("B站活动页面 - Microsoft Edge"),
        12,
        5,
        now,
    )
    .await
    .unwrap();
    assert!(event_res.worth_watching);
    let event_task = event_res.task.unwrap();
    assert_eq!(event_task.source, TaskSource::PassiveScreen);
    assert_eq!(event_task.status, TaskStatus::PendingConfirm);
    assert_eq!(event_task.schedule.schedule_type, ScheduleType::Once);
    assert_eq!(
        event_task.schedule.run_at,
        Some(DateTime::parse_from_rfc3339("2026-11-25T19:55:00+08:00").unwrap()),
        "应自动提前 5 分钟设置提醒时间"
    );
    assert_eq!(
        event_task.companion_run_at,
        Some(DateTime::parse_from_rfc3339("2026-11-25T20:00:00+08:00").unwrap()),
        "活动默认应携带准点伴生时间构成双提醒"
    );
    assert!(event_task.actions.iter().any(|a| matches!(
        a,
        Action::Open { target } if target == "https://www.bilibili.com/blackboard/era/promo2026"
    )));

    // 2. QQ 转发每日签到 -> Cron 循环提醒
    let checkin_res = evaluate_passive_intent(
        &no_key_cfg,
        TaskSource::PassiveScreen,
        "QQ群转发：每日签到领大会员福利 每天 08:30 刷新",
        Some("https://www.bilibili.com/checkin"),
        Some("QQ"),
        12,
        5,
        now,
    )
    .await
    .unwrap();
    assert!(checkin_res.worth_watching);
    let checkin_task = checkin_res.task.unwrap();
    assert_eq!(checkin_task.schedule.schedule_type, ScheduleType::Cron);
    assert_eq!(checkin_task.schedule.expr.as_deref(), Some("30 8 * * *"));

    // 3. 无明确时间降价关注 -> Watch 柔性条件监控
    let watch_res = evaluate_passive_intent(
        &no_key_cfg,
        TaskSource::PassiveClipboard,
        "XX 显卡暂未上市，敬请期待价格公布",
        Some("https://item.jd.com/100088.html"),
        None,
        12,
        5,
        now,
    )
    .await
    .unwrap();
    assert!(watch_res.worth_watching);
    assert_eq!(watch_res.task.unwrap().schedule.schedule_type, ScheduleType::Watch);
}

#[tokio::test]
async fn local_zero_token_handles_ai_quota_reset_and_chat_todos() {
    // 2026-11-20 是星期五，当前时间 14:00
    let now = DateTime::parse_from_rfc3339("2026-11-20T14:00:00+08:00").unwrap();
    let no_key_cfg = LlmConfig {
        base_url: "https://api.openai.com/v1".to_string(),
        api_key: String::new(),
        model: "gpt-4o-mini".to_string(),
        ..Default::default()
    };

    // 1. Gemini 中文 "5小时后刷新" -> 默认刷新后 +1 分钟（19:01:00）确保额度已解冻
    let g_zh = evaluate_passive_intent(
        &no_key_cfg,
        TaskSource::PassiveScreen,
        "Gemini Pro 用量管理\n已达到当前周期使用上限，将在 5小时后刷新",
        Some("https://aistudio.google.com/usage"),
        Some("用量管理 - Google AI Studio"),
        12,
        5,
        now,
    )
    .await
    .unwrap();
    assert!(g_zh.worth_watching);
    let t_gzh = g_zh.task.unwrap();
    assert_eq!(t_gzh.title, "Gemini 额度刷新提醒");
    assert_eq!(t_gzh.schedule.schedule_type, ScheduleType::Once);
    assert!(t_gzh.companion_run_at.is_none());
    assert_eq!(
        t_gzh.schedule.run_at,
        Some(DateTime::parse_from_rfc3339("2026-11-20T19:01:00+08:00").unwrap())
    );

    // 2. 英文 "Resets in 4h 30m" & Antigravity 宿主客户端内限额（归属 antigravity 隔离网页版 Gemini；刷新后 1 分钟 -> 18:31:00）
    let g_en = evaluate_passive_intent(
        &no_key_cfg,
        TaskSource::PassiveScreen,
        "fn main() {\n let a = 1; \n}\nGemini 5-hour usage limit\nResets in 4h 30m",
        None,
        Some("Antigravity"),
        12,
        5,
        now,
    )
    .await
    .unwrap();
    assert!(g_en.worth_watching);
    let t_gen = g_en.task.unwrap();
    assert_eq!(t_gen.title, "Antigravity 额度刷新提醒");
    assert_eq!(t_gen.quota_brand_key.as_deref(), Some("antigravity"));
    assert_eq!(
        t_gen.schedule.run_at,
        Some(DateTime::parse_from_rfc3339("2026-11-20T18:31:00+08:00").unwrap())
    );

    // 3. 英文 "Resets at 7:30 PM" -> 19:31:00 刷新后提醒
    let c_pm = evaluate_passive_intent(
        &no_key_cfg,
        TaskSource::PassiveScreen,
        "Claude Pro usage quota\nResets at 7:30 PM",
        None,
        None,
        12,
        5,
        now,
    )
    .await
    .unwrap();
    assert_eq!(
        c_pm.task.unwrap().schedule.run_at,
        Some(DateTime::parse_from_rfc3339("2026-11-20T19:31:00+08:00").unwrap())
    );

    // 4. 静态无倒计时额度说明绝不误建 Watch
    let g_static = evaluate_passive_intent(
        &no_key_cfg,
        TaskSource::PassiveScreen,
        "Gemini 用量配额说明文档：每 5 小时动态统计请求次数",
        None,
        None,
        12,
        5,
        now,
    )
    .await
    .unwrap();
    assert!(!g_static.worth_watching);

    // 5. QQ 多行聊天会议：默认提前 15 分钟路程/准备提醒（15:15:00）+ 准点伴生（15:30:00）
    let qq_msg = evaluate_passive_intent(
        &no_key_cfg,
        TaskSource::PassiveScreen,
        "李四: 昨天下午3点已经开完会了\n张三: 明天下午3点半开需求评审会，别忘了带上文档",
        None,
        Some("QQ"),
        12,
        5,
        now,
    )
    .await
    .unwrap();
    assert!(qq_msg.worth_watching);
    let t_qq = qq_msg.task.unwrap();
    assert_ne!(t_qq.title, "QQ");
    assert!(t_qq.title.contains("开需求评审会"), "实际标题: {}", t_qq.title);
    assert!(t_qq.title.contains("提前15分钟"), "实际标题: {}", t_qq.title);
    assert_eq!(
        t_qq.schedule.run_at,
        Some(DateTime::parse_from_rfc3339("2026-11-21T15:15:00+08:00").unwrap())
    );
    assert_eq!(
        t_qq.companion_run_at,
        Some(DateTime::parse_from_rfc3339("2026-11-21T15:30:00+08:00").unwrap())
    );

    // 6. 下周二上午10点体检（含路程提前 15 分钟）-> 2026-11-24 09:45:00 + 准点 10:00:00
    let next_wk = evaluate_passive_intent(
        &no_key_cfg,
        TaskSource::PassiveScreen,
        "HR王姐：下周二上午10点体检别忘了",
        None,
        Some("微信"),
        12,
        5,
        now,
    )
    .await
    .unwrap();
    let t_wk = next_wk.task.unwrap();
    assert!(t_wk.title.contains("体检"), "实际标题: {}", t_wk.title);
    assert_eq!(
        t_wk.schedule.run_at,
        Some(DateTime::parse_from_rfc3339("2026-11-24T09:45:00+08:00").unwrap())
    );
    assert_eq!(
        t_wk.companion_run_at,
        Some(DateTime::parse_from_rfc3339("2026-11-24T10:00:00+08:00").unwrap())
    );

    // 7. 2小时后回电话 -> 15:55:00（提前5分钟）
    let rel_todo = evaluate_passive_intent(
        &no_key_cfg,
        TaskSource::PassiveScreen,
        "老板：2小时后记得给客户回电话",
        None,
        Some("飞书"),
        12,
        5,
        now,
    )
    .await
    .unwrap();
    assert_eq!(
        rel_todo.task.unwrap().schedule.run_at,
        Some(DateTime::parse_from_rfc3339("2026-11-20T15:55:00+08:00").unwrap())
    );

    // 8. 每周五下午5点发周报 -> Cron "0 17 * * 5"
    let weekly_cron = evaluate_passive_intent(
        &no_key_cfg,
        TaskSource::PassiveScreen,
        "组长: 请大家每周五下午5点记得发周报",
        None,
        Some("钉钉"),
        12,
        5,
        now,
    )
    .await
    .unwrap();
    let t_weekly = weekly_cron.task.unwrap();
    assert_eq!(t_weekly.schedule.schedule_type, ScheduleType::Cron);
    assert_eq!(t_weekly.schedule.expr.as_deref(), Some("0 17 * * 5"));

    // 9. 过去态消息直接忽略
    let past_msg = evaluate_passive_intent(
        &no_key_cfg,
        TaskSource::PassiveScreen,
        "张三: 昨天下午3点已经开完会了",
        None,
        Some("QQ"),
        12,
        5,
        now,
    )
    .await
    .unwrap();
    assert!(!past_msg.worth_watching);
}

#[tokio::test]
async fn local_zero_token_handles_real_gemini_usage_reset_time_and_picks_soonest() {
    let now = DateTime::parse_from_rfc3339("2026-11-21T17:06:00+08:00").unwrap();
    let no_key_cfg = LlmConfig {
        base_url: "https://api.openai.com/v1".to_string(),
        api_key: String::new(),
        model: "gpt-4o-mini".to_string(),
        ..Default::default()
    };

    // 1. 用户真实 Gemini 暗色用量页截图完整文本（含大量左侧历史会话标题与 2 个重置时间）
    let real_screenshot_text = "发起新对话\n已安排\n笔记本\nHarness 独立插件架构方案\nCS2武器箱ECO局买侧壳指南\n保护生物学作业指导\nGemini 4 模型全方位对比与选型指南\n200元以内电动剃须刀推荐\n\
        用量限额 PRO\n方案的用量限额决定你在一段时间内可享受的 Gemini 用量。高级模型和功能可能会消耗更多额度。\n1 分钟前更新\n\
        当前用量 已使用 92%\n重置时间：19:01\n\
        每周限额 已使用 93%\n重置时间：11月23日11:01";

    let res1 = evaluate_passive_intent(
        &no_key_cfg,
        TaskSource::PassiveScreen,
        real_screenshot_text,
        Some("https://gemini.google.com/usage?is_sa=1"),
        Some("用量 - Google Chrome"),
        12,
        5,
        now,
    )
    .await
    .unwrap();
    assert!(res1.worth_watching);
    let t1 = res1.task.unwrap();
    assert_eq!(t1.title, "Gemini 额度刷新提醒");
    assert_eq!(t1.schedule.schedule_type, ScheduleType::Once);
    assert_eq!(
        t1.schedule.run_at,
        Some(DateTime::parse_from_rfc3339("2026-11-21T19:02:00+08:00").unwrap()),
        "应优先选取最近的当前周期重置时间 19:01 并默认加 1 分钟缓冲"
    );

    // 2. 下一个 5 小时周期的重置时间应产生不同指纹，不会被 24h 冷却拦截
    let next_cycle_text = "用量限额 PRO\n当前用量 已使用 96%\n重置时间：00:15\n每周限额 已使用 93%\n重置时间：11月23日11:01";
    let res2 = evaluate_passive_intent(
        &no_key_cfg,
        TaskSource::PassiveScreen,
        next_cycle_text,
        Some("https://gemini.google.com/usage"),
        Some("用量 - Google Chrome"),
        12,
        5,
        DateTime::parse_from_rfc3339("2026-11-21T19:20:00+08:00").unwrap(),
    )
    .await
    .unwrap();
    let t2 = res2.task.unwrap();
    assert_ne!(t1.fingerprint, t2.fingerprint, "跨周期重置时刻应生成独立指纹");

    // 3. 中文数字时钟 + 口语待办
    let col1 = evaluate_passive_intent(
        &no_key_cfg,
        TaskSource::PassiveScreen,
        "老王：下午三点半核对一下上线方案",
        None,
        Some("微信"),
        12,
        5,
        DateTime::parse_from_rfc3339("2026-11-21T14:00:00+08:00").unwrap(),
    )
    .await
    .unwrap();
    assert!(col1.worth_watching);
    assert_eq!(
        col1.task.unwrap().schedule.run_at,
        Some(DateTime::parse_from_rfc3339("2026-11-21T15:25:00+08:00").unwrap())
    );

    let col2 = evaluate_passive_intent(
        &no_key_cfg,
        TaskSource::PassiveScreen,
        "班长：半小时后记得交作业",
        None,
        Some("QQ"),
        12,
        5,
        DateTime::parse_from_rfc3339("2026-11-21T14:00:00+08:00").unwrap(),
    )
    .await
    .unwrap();
    assert!(col2.worth_watching);
    assert_eq!(
        col2.task.unwrap().schedule.run_at,
        Some(DateTime::parse_from_rfc3339("2026-11-21T14:25:00+08:00").unwrap())
    );

    // 4. 暗色 12px 轻度 OCR 形近字容错（"望置盯闫：19：01" + /usage URL -> 默认刷新后 +1 分钟 19:02:00）
    let noisy_ocr = "用量限额 PRO\n当前用星 已使用 92%\n望置盯闫：19：01";
    let noisy_res = evaluate_passive_intent(
        &no_key_cfg,
        TaskSource::PassiveScreen,
        noisy_ocr,
        Some("https://gemini.google.com/usage"),
        Some("用量 - Google Chrome"),
        12,
        5,
        now,
    )
    .await
    .unwrap();
    assert!(noisy_res.worth_watching);
    assert_eq!(
        noisy_res.task.unwrap().schedule.run_at,
        Some(DateTime::parse_from_rfc3339("2026-11-21T19:02:00+08:00").unwrap())
    );
}

#[tokio::test]
async fn guarded_passive_eval_saves_api_via_local_first_cooldown_limit_and_neg_cache() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_srv = hits.clone();

    let _server = tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            hits_srv.fetch_add(1, Ordering::SeqCst);
            let _req = read_http_request(&mut socket).await;
            let body = serde_json::json!({
                "choices": [{
                    "message": {
                        "content": r#"{"worth_watching":false,"reason":"普通信息无需提醒"}"#
                    }
                }]
            })
            .to_string();
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = socket.write_all(resp.as_bytes()).await;
        }
    });

    let dir = std::env::temp_dir().join(format!(
        "capsule_llm_guard_{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let fatigue = crate::fatigue::FatigueEngine::load_from_dir(&dir);

    let llm_cfg = LlmConfig {
        base_url: format!("http://{addr}/v1"),
        api_key: "sk-test-key".to_string(),
        model: "gpt-4o-mini".to_string(),
        local_first: true,
        ..Default::default()
    };
    let mut sensors_cfg = crate::config::SensorsConfig::default();
    sensors_cfg.passive_llm_cooldown_secs = 120;
    sensors_cfg.passive_llm_daily_limit = 2;
    sensors_cfg.screen_extra_keywords = vec!["RTX 5090".to_string()];

    let t0 = DateTime::parse_from_rfc3339("2026-11-21T17:00:00+08:00").unwrap();

    // 1. 即使配置了远程 API Key，本地规则/自定义词命中时走 0 次远程 API 请求
    let local_hit = evaluate_passive_intent_guarded(
        &llm_cfg,
        &sensors_cfg,
        &fatigue,
        TaskSource::PassiveScreen,
        "Gemini 用量限额 当前用量 已使用 92% 重置时间：19:01",
        Some("https://gemini.google.com/usage"),
        Some("用量 - Google Chrome"),
        12,
        5,
        t0,
        false,
    )
    .await
    .unwrap();
    assert!(local_hit.worth_watching);
    assert_eq!(hits.load(Ordering::SeqCst), 0, "Gemini 额度刷新应 0 Token 本地命中");

    let extra_hit = evaluate_passive_intent_guarded(
        &llm_cfg,
        &sensors_cfg,
        &fatigue,
        TaskSource::PassiveScreen,
        "朋友转发：RTX 5090 好像今晚有动静",
        None,
        Some("QQ"),
        12,
        5,
        t0,
        false,
    )
    .await
    .unwrap();
    assert!(extra_hit.worth_watching);
    assert_eq!(hits.load(Ordering::SeqCst), 0, "自定义高优关键词应 0 Token 本地命中");

    // 2. 未命中本地规则的未知文案触发 1 次远程 LLM，并写入 15 分钟负结果缓存
    let miss1 = evaluate_passive_intent_guarded(
        &llm_cfg,
        &sensors_cfg,
        &fatigue,
        TaskSource::PassiveScreen,
        "一段本地未收录的测试短文本 alpha",
        None,
        Some("Chrome"),
        12,
        5,
        t0,
        false,
    )
    .await
    .unwrap();
    assert!(!miss1.worth_watching);
    assert_eq!(hits.load(Ordering::SeqCst), 1);

    // 同文案 20 分钟内仅在 15 分钟前命中 negative_cached（不消耗冷却/额度）
    let neg_cached = evaluate_passive_intent_guarded(
        &llm_cfg,
        &sensors_cfg,
        &fatigue,
        TaskSource::PassiveScreen,
        "一段本地未收录的测试短文本 alpha",
        None,
        Some("Chrome"),
        12,
        5,
        t0 + ChronoDuration::minutes(10),
        false,
    )
    .await
    .unwrap();
    assert_eq!(neg_cached.reason, "negative_cached");
    assert_eq!(hits.load(Ordering::SeqCst), 1);

    // 3. 不同文案在 120s 冷却期内直接被 passive_llm_cooldown 拦截（0 API 消耗）
    let cooled = evaluate_passive_intent_guarded(
        &llm_cfg,
        &sensors_cfg,
        &fatigue,
        TaskSource::PassiveScreen,
        "一段本地未收录的测试短文本 beta",
        None,
        Some("Chrome"),
        12,
        5,
        t0 + ChronoDuration::seconds(30),
        false,
    )
    .await
    .unwrap();
    assert_eq!(cooled.reason, "passive_llm_cooldown");
    assert_eq!(hits.load(Ordering::SeqCst), 1);

    // 4. daily_limit = 0 纯本地模式下彻底不调远程 LLM
    sensors_cfg.passive_llm_daily_limit = 0;
    let disabled = evaluate_passive_intent_guarded(
        &llm_cfg,
        &sensors_cfg,
        &fatigue,
        TaskSource::PassiveScreen,
        "一段本地未收录的测试短文本 gamma",
        None,
        Some("Chrome"),
        12,
        5,
        t0 + ChronoDuration::seconds(300),
        false,
    )
    .await
    .unwrap();
    assert_eq!(disabled.reason, "passive_llm_disabled");
    assert_eq!(hits.load(Ordering::SeqCst), 1);

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn local_zero_token_rejects_bilibili_video_version_numbers_and_cross_page_noise() {
    let now = DateTime::parse_from_rfc3339("2026-11-21T19:40:00+08:00").unwrap();
    let no_key_cfg = LlmConfig {
        base_url: "https://api.openai.com/v1".to_string(),
        api_key: String::new(),
        model: "gpt-4o-mini".to_string(),
        ..Default::default()
    };

    // 1. 复现真实误报现场：B站视频《【科技补全129】Claude成功证明黎曼猜想；百度连续...》含 03-08 / 3.8 与导航词
    let bili_video = evaluate_passive_intent(
        &no_key_cfg,
        TaskSource::PassiveScreen,
        "首页 番剧 直播 游戏中心 会员购\n\
        【科技补全129】Claude成功证明黎曼猜想；百度连续上线多款工具\n\
        2026-03-08 10:00 发布于上海 未经作者授权，禁止转载\n\
        评论区：Claude 3.8 模型太强了\n\
        04:30 / 12:15",
        Some("https://bilibili.com/video/BV1yeyhzxET4/?spm_id_from=333.1365"),
        Some("【科技补全129】Claude成功证明黎曼猜想 - 哔哩哔哩"),
        12,
        5,
        now,
    )
    .await
    .unwrap();
    assert!(!bili_video.worth_watching, "B站普通视频播放页绝不应误设提醒");

    // 2. 无 URL 时，普通技术文章里的版本号 3.8 + 历史日期发布也不应误触发
    let tech_news = evaluate_passive_intent(
        &no_key_cfg,
        TaskSource::PassiveScreen,
        "AI 前沿周刊\nClaude 3.8 版本更新已正式发布，详情请见\n文章发布于 2026-03-08 10:00",
        None,
        Some("科技资讯"),
        12,
        5,
        now,
    )
    .await
    .unwrap();
    assert!(!tech_news.worth_watching, "版本号 3.8 与历史发布时间不应误建提醒");

    // 3. 禁止跨整页乱拼（第1行“活动”，第6行孤立日期 “03-08” 或 “11月28日”）
    let cross_page = evaluate_passive_intent(
        &no_key_cfg,
        TaskSource::PassiveScreen,
        "活动专区\n日常科普图文一\n日常科普图文二\n日常科普图文三\n日常科普图文四\n日常科普图文五\n作者投稿于 11月28日",
        None,
        None,
        12,
        5,
        now,
    )
    .await
    .unwrap();
    assert!(!cross_page.worth_watching, "跨行噪音拼接与投稿时间戳不应误触发");

    // 4. 无年份跨年护栏：11月看到“3月8日 开抢”超过60天不滚成明年；12月看到“1月5日 20:00 开抢”<=60天正常滚到次年
    let far_past = evaluate_passive_intent(
        &no_key_cfg,
        TaskSource::PassiveScreen,
        "往期专题回顾：3月8日 限时开抢",
        None,
        None,
        12,
        5,
        now,
    )
    .await
    .unwrap();
    assert!(!far_past.worth_watching, "11月看到3月8日历史活动不应滚成次年2027/03/08");

    let near_new_year = evaluate_passive_intent(
        &no_key_cfg,
        TaskSource::PassiveScreen,
        "新年年货节预告：1月5日 20:00 准时开抢",
        Some("https://www.bilibili.com/blackboard/newyear"),
        Some("新年活动专场"),
        12,
        5,
        DateTime::parse_from_rfc3339("2026-12-20T14:00:00+08:00").unwrap(),
    )
    .await
    .unwrap();
    assert!(near_new_year.worth_watching, "12月底看到1月初明确开抢活动应正常识别");
    assert_eq!(
        near_new_year.task.unwrap().schedule.run_at,
        Some(DateTime::parse_from_rfc3339("2027-01-05T19:55:00+08:00").unwrap())
    );

    // 5. 纯天气播报不含待办/活动动词，不应触发提醒
    let weather = evaluate_passive_intent(
        &no_key_cfg,
        TaskSource::PassiveScreen,
        "气象预警：今天 20:00 起气温降至 5 度，注意添衣",
        None,
        Some("天气预报"),
        12,
        5,
        now,
    )
    .await
    .unwrap();
    assert!(!weather.worth_watching, "普通天气预报不应误设为提醒");
}

#[tokio::test]
async fn grace_period_dual_meeting_and_bilibili_media_agent_search() {
    let now = DateTime::parse_from_rfc3339("2026-11-21T14:00:00+08:00").unwrap();
    let dir = std::env::temp_dir().join(format!(
        "capsule_llm_req3_{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let fatigue = crate::fatigue::FatigueEngine::load_from_dir(&dir);
    let no_key_cfg = LlmConfig {
        base_url: "https://api.openai.com/v1".to_string(),
        api_key: String::new(),
        model: "gpt-4o-mini".to_string(),
        ..Default::default()
    };

    // 1. AI 额度刷新缓冲设为 0 -> 刚好在重置时刻 19:01 准点提醒（绝不提前）
    let mut sensors_zero_grace = crate::config::SensorsConfig::default();
    sensors_zero_grace.quota_refresh_grace_mins = 0;
    let q0 = evaluate_passive_intent_guarded(
        &no_key_cfg,
        &sensors_zero_grace,
        &fatigue,
        TaskSource::PassiveScreen,
        "Gemini 用量限额 PRO\n当前用量 已使用 92%\n重置时间：19:01",
        Some("https://gemini.google.com/usage"),
        Some("用量 - Google Chrome"),
        12,
        5,
        now,
        true,
    )
    .await
    .unwrap();
    let t_q0 = q0.task.unwrap();
    assert_eq!(
        t_q0.schedule.run_at,
        Some(DateTime::parse_from_rfc3339("2026-11-21T19:01:00+08:00").unwrap())
    );
    assert!(t_q0.companion_run_at.is_none());

    // 2. 会议关闭双提醒 + 自定义提前 20 分钟 -> 仅单条提醒且无伴生准点时间
    let mut sensors_single_meeting = crate::config::SensorsConfig::default();
    sensors_single_meeting.event_dual_reminder = false;
    sensors_single_meeting.meeting_lead_minutes = 20;
    let m_single = evaluate_passive_intent_guarded(
        &no_key_cfg,
        &sensors_single_meeting,
        &fatigue,
        TaskSource::PassiveScreen,
        "张三: 明天下午3点半开需求评审会，别忘了带上文档",
        None,
        Some("QQ"),
        12,
        5,
        now,
        true,
    )
    .await
    .unwrap();
    let t_ms = m_single.task.unwrap();
    assert_eq!(
        t_ms.schedule.run_at,
        Some(DateTime::parse_from_rfc3339("2026-11-22T15:10:00+08:00").unwrap())
    );
    assert!(t_ms.companion_run_at.is_none());
    assert!(!t_ms.title.contains("提前20分钟"));

    // 3. B 站数码前瞻视频 -> Watch + AgentSearch + 剥离UP前缀与平台后缀的产品词 + 保留原视频 Open 动作
    let sensors_default = crate::config::SensorsConfig::default();
    let bili_watch = evaluate_passive_intent_guarded(
        &no_key_cfg,
        &sensors_default,
        &fatigue,
        TaskSource::PassiveScreen,
        "实测参数抢先看，RTX 5070 Ti 暂未上市，预计下月发售",
        Some("https://bilibili.com/video/BV1hardware99"),
        Some("【极客湾】RTX 5070 Ti 评测前瞻 - 哔哩哔哩"),
        12,
        5,
        now,
        true,
    )
    .await
    .unwrap();
    assert!(bili_watch.worth_watching, "B站数码未上市前瞻视频应被精准识别");
    let tw = bili_watch.task.unwrap();
    assert_eq!(tw.schedule.schedule_type, ScheduleType::Watch);
    assert_eq!(tw.title, "RTX 5070 Ti 评测前瞻");
    let cond = tw.condition.as_ref().unwrap();
    assert_eq!(cond.probe_type, ProbeType::AgentSearch);
    assert_eq!(cond.target, "RTX 5070 Ti 评测前瞻");
    assert!(tw.actions.iter().any(|a| matches!(
        a,
        Action::Open { target } if target == "https://bilibili.com/video/BV1hardware99"
    )));

    // 4. B 站数码视频含明确开售时间 -> Once 双提醒（提前 5 分钟 + 准点开始）
    let bili_sale = evaluate_passive_intent_guarded(
        &no_key_cfg,
        &sensors_default,
        &fatigue,
        TaskSource::PassiveScreen,
        "小米 16 Ultra 深度体验：11月25日 20:00 正式开售，首发价5999",
        Some("https://www.bilibili.com/video/BV1mi16ultra"),
        Some("小米 16 Ultra 深度体验 - 哔哩哔哩"),
        12,
        5,
        now,
        true,
    )
    .await
    .unwrap();
    assert!(bili_sale.worth_watching);
    let ts = bili_sale.task.unwrap();
    assert_eq!(ts.schedule.schedule_type, ScheduleType::Once);
    assert_eq!(
        ts.schedule.run_at,
        Some(DateTime::parse_from_rfc3339("2026-11-25T19:55:00+08:00").unwrap())
    );
    assert_eq!(
        ts.companion_run_at,
        Some(DateTime::parse_from_rfc3339("2026-11-25T20:00:00+08:00").unwrap())
    );

    // 5. 科技图文文章（IT之家）爆料未上市 -> Watch + AgentSearch
    let ithome_watch = evaluate_passive_intent_guarded(
        &no_key_cfg,
        &sensors_default,
        &fatigue,
        TaskSource::PassiveScreen,
        "Switch 2 港版暂未上市，敬请期待正式价格公布",
        Some("https://www.ithome.com/0/800/123.htm"),
        Some("任天堂 Switch 2 最新爆料 - IT之家"),
        12,
        5,
        now,
        true,
    )
    .await
    .unwrap();
    let ti = ithome_watch.task.unwrap();
    assert_eq!(ti.schedule.schedule_type, ScheduleType::Watch);
    assert_eq!(ti.condition.as_ref().unwrap().probe_type, ProbeType::AgentSearch);
    assert_eq!(ti.condition.as_ref().unwrap().target, "任天堂 Switch 2 最新爆料");

    let _ = std::fs::remove_dir_all(&dir);
}

