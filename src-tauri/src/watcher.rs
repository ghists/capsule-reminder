use crate::config::{LlmConfig, WatcherConfig};
use crate::models::{
    sha256_hex, Action, ProbeType, ScheduleType, Task, TaskStatus, TriggerMode, WatchCheckResult,
};
use crate::scheduler::DueExecution;
use chrono::{DateTime, Duration as ChronoDuration, FixedOffset, Local};
use regex::Regex;
use std::process::Stdio;
use std::sync::OnceLock;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x08000000;

fn re_strip_blocks() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?is)<script[^>]*>.*?</script>|<style[^>]*>.*?</style>|<svg[^>]*>.*?</svg>|<noscript[^>]*>.*?</noscript>|<!--.*?-->",
        )
        .unwrap()
    })
}

fn re_html_tags() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?s)<[^>]+>").unwrap())
}

/// 剥离 script/style/svg/注释 与 HTML 标签并压缩空白为纯文本快照
pub fn strip_html_to_text(html: &str, max_chars: usize) -> String {
    let no_blocks = re_strip_blocks().replace_all(html, " ");
    let no_tags = re_html_tags().replace_all(&no_blocks, " ");
    let decoded = no_tags
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'");

    let collapsed = decoded.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() <= max_chars {
        collapsed
    } else {
        collapsed.chars().take(max_chars).collect()
    }
}

/// Stage 1 探针 A：轻量 HTTP GET（流式限流 max_fetch_kb，超时 10 秒，0 Token）
pub async fn probe_url_fetch(url: &str, max_fetch_kb: usize) -> Result<String, String> {
    let target_url = url.trim();
    if !(target_url.starts_with("http://") || target_url.starts_with("https://")) {
        return Err(format!("url_fetch 仅支持 HTTP/HTTPS 地址: {target_url}"));
    }

    let client = reqwest::Client::builder()
        .user_agent(concat!("CapsuleReminder/", env!("CARGO_PKG_VERSION")))
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|e| format!("构造抓取客户端失败: {e}"))?;

    let mut resp = client
        .get(target_url)
        .send()
        .await
        .map_err(|e| format!("请求目标网页失败 ({target_url}): {e}"))?;

    if !resp.status().is_success() {
        let code = resp.status().as_u16();
        if matches!(code, 403 | 412 | 429 | 503) {
            return Err(format!(
                "目标站返回 HTTP {code}（反爬或动态渲染），建议在浏览器打开该页由伴侣扩展自动回传内容"
            ));
        }
        return Err(format!("目标网页返回 HTTP 状态 {}", resp.status()));
    }

    let content_type_is_json = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|ct| ct.to_ascii_lowercase().contains("json"));

    let max_bytes = max_fetch_kb.max(32) * 1024;
    let mut buf = Vec::with_capacity(max_bytes.min(64 * 1024));
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("读取网页流失败: {e}"))?
    {
        let remain = max_bytes.saturating_sub(buf.len());
        if remain == 0 {
            break;
        }
        let take = chunk.len().min(remain);
        buf.extend_from_slice(&chunk[..take]);
        if buf.len() >= max_bytes {
            break;
        }
    }

    let raw_text = String::from_utf8_lossy(&buf);
    let trimmed_raw = raw_text.trim();
    if content_type_is_json || trimmed_raw.starts_with('{') || trimmed_raw.starts_with('[') {
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed_raw) {
            if let Ok(compact) = serde_json::to_string(&val) {
                return Ok(compact.chars().take(4000).collect());
            }
        }
    }
    Ok(strip_html_to_text(&raw_text, 3000))
}

/// Stage 1 探针 B：无黑框执行本地脚本命令捕获 stdout（20 秒超时，0 Token）
pub async fn probe_shell(cmd_str: &str) -> Result<String, String> {
    let trimmed = cmd_str.trim();
    if trimmed.is_empty() {
        return Err("shell 探针缺少执行命令".to_string());
    }

    #[cfg(windows)]
    let mut cmd = {
        let mut c = tokio::process::Command::new("cmd.exe");
        c.arg("/D").arg("/C").arg(trimmed);
        c.creation_flags(CREATE_NO_WINDOW);
        c
    };

    #[cfg(not(windows))]
    let mut cmd = {
        let mut c = tokio::process::Command::new("sh");
        c.arg("-c").arg(trimmed);
        c
    };

    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    let out = tokio::time::timeout(Duration::from_secs(20), cmd.output())
        .await
        .map_err(|_| "shell 探针执行超时（20 秒）".to_string())?
        .map_err(|e| format!("启动 shell 探针失败: {e}"))?;

    if !out.status.success() {
        let err_tail = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(format!(
            "shell 探针退出码 {:?}: {}",
            out.status.code(),
            err_tail.chars().take(200).collect::<String>()
        ));
    }

    let text = String::from_utf8_lossy(&out.stdout)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    Ok(text.chars().take(3000).collect())
}

fn split_cmd_template(template: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    for ch in template.chars() {
        match ch {
            '"' => in_quotes = !in_quotes,
            c if c.is_whitespace() && !in_quotes => {
                if !cur.is_empty() {
                    tokens.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        tokens.push(cur);
    }
    tokens
}

/// Stage 1 探针 C：按需拉起外部无头 CLI Agent 执行联网检索，捕获结果后立即回收进程
pub async fn probe_agent_search(
    target: &str,
    rule: &str,
    cmd_template: &str,
) -> Result<String, String> {
    let prompt = format!(
        "联网查询以下关注事项最新客观状态（是否开售/发售日期/当前价格/关键事实），仅输出简明摘要：目标={target}；判断标准={rule}"
    );
    let tokens = split_cmd_template(cmd_template.trim());
    if tokens.is_empty() {
        return Err("尚未配置 agent_search_cmd 全网搜索命令模板（请到设置填写或改用网页直链监控）".to_string());
    }

    let program = &tokens[0];
    let mut cmd = tokio::process::Command::new(program);
    for arg in &tokens[1..] {
        let resolved = arg.replace("{prompt}", &prompt).replace("{target}", target);
        cmd.arg(resolved);
    }
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    let out = tokio::time::timeout(Duration::from_secs(45), cmd.output())
        .await
        .map_err(|_| format!("外部 Agent 探针 ({program}) 执行超时（45 秒）"))?
        .map_err(|e| format!("拉起外部 Agent 探针 ({program}) 失败: {e}"))?;

    if !out.status.success() {
        let err_tail = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(format!(
            "Agent 探针退出码 {:?}: {}",
            out.status.code(),
            err_tail.chars().take(200).collect::<String>()
        ));
    }

    let text = String::from_utf8_lossy(&out.stdout)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    Ok(text.chars().take(3000).collect())
}

async fn collect_probe_snapshot(
    probe_type: ProbeType,
    target: &str,
    rule: &str,
    watcher_cfg: &WatcherConfig,
) -> Result<String, String> {
    match probe_type {
        ProbeType::UrlFetch => probe_url_fetch(target, watcher_cfg.max_fetch_kb).await,
        ProbeType::Shell => probe_shell(target).await,
        ProbeType::AgentSearch => {
            probe_agent_search(target, rule, &watcher_cfg.agent_search_cmd).await
        }
    }
}

/// Stage 2 本地 0 Token 规则判定结果（价格数值比较 / 无 Key 本地兜底）
#[derive(Debug, Clone, PartialEq)]
pub struct WatchLocalVerdict {
    pub matched: bool,
    pub confidence: f64,
    pub summary: String,
    pub extracted_value: Option<String>,
}

fn parse_price_number(raw: &str) -> Option<f64> {
    let clean: String = raw.chars().filter(|c| *c != ',' && !c.is_whitespace()).collect();
    let v: f64 = clean.parse().ok()?;
    if v.is_finite() && v >= 0.01 {
        Some(v)
    } else {
        None
    }
}

fn format_price_display(val: f64) -> String {
    if (val - val.round()).abs() < 0.005 {
        format!("¥{}", val.round() as i64)
    } else {
        format!("¥{val:.2}")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ThresholdCmp {
    LessEq,
    GreaterEq,
}

fn parse_rule_numeric_threshold(rule: &str) -> Option<(ThresholdCmp, f64)> {
    static RE_LT_PREFIX: OnceLock<Regex> = OnceLock::new();
    let re_lt_prefix = RE_LT_PREFIX.get_or_init(|| {
        Regex::new(
            r"(?i)(?:<=|≤|低于|小于等于|小于|不高于|不超过|跌破|降到|降至|降价至|降价到)\s*[¥￥$]?\s*(\d{1,7}(?:,\d{3})*(?:\.\d{1,2})?)",
        )
        .unwrap()
    });
    if let Some(cap) = re_lt_prefix.captures(rule) {
        if let Some(v) = cap.get(1).and_then(|m| parse_price_number(m.as_str())) {
            return Some((ThresholdCmp::LessEq, v));
        }
    }

    static RE_LT_SUFFIX: OnceLock<Regex> = OnceLock::new();
    let re_lt_suffix = RE_LT_SUFFIX.get_or_init(|| {
        Regex::new(
            r"(?i)[¥￥$]?\s*(\d{1,7}(?:,\d{3})*(?:\.\d{1,2})?)\s*(?:元|块|人民币)?\s*(?:以下|以内|及以下)",
        )
        .unwrap()
    });
    if let Some(cap) = re_lt_suffix.captures(rule) {
        if let Some(v) = cap.get(1).and_then(|m| parse_price_number(m.as_str())) {
            return Some((ThresholdCmp::LessEq, v));
        }
    }

    static RE_GT_PREFIX: OnceLock<Regex> = OnceLock::new();
    let re_gt_prefix = RE_GT_PREFIX.get_or_init(|| {
        Regex::new(
            r"(?i)(?:>=|≥|高于|大于等于|大于|不少于|突破|涨到|涨至)\s*[¥￥$]?\s*(\d{1,7}(?:,\d{3})*(?:\.\d{1,2})?)",
        )
        .unwrap()
    });
    if let Some(cap) = re_gt_prefix.captures(rule) {
        if let Some(v) = cap.get(1).and_then(|m| parse_price_number(m.as_str())) {
            return Some((ThresholdCmp::GreaterEq, v));
        }
    }

    static RE_GT_SUFFIX: OnceLock<Regex> = OnceLock::new();
    let re_gt_suffix = RE_GT_SUFFIX.get_or_init(|| {
        Regex::new(
            r"(?i)[¥￥$]?\s*(\d{1,7}(?:,\d{3})*(?:\.\d{1,2})?)\s*(?:元|块|人民币)?\s*(?:以上|及以上)",
        )
        .unwrap()
    });
    if let Some(cap) = re_gt_suffix.captures(rule) {
        if let Some(v) = cap.get(1).and_then(|m| parse_price_number(m.as_str())) {
            return Some((ThresholdCmp::GreaterEq, v));
        }
    }

    None
}

fn extract_snapshot_prices(snapshot: &str) -> Vec<f64> {
    static RE_CURRENCY_PRICE: OnceLock<Regex> = OnceLock::new();
    let re_currency = RE_CURRENCY_PRICE.get_or_init(|| {
        Regex::new(
            r"(?i)(?:[¥￥$]|到手价|当前价|优惠价|秒杀价|活动价|促销价|现价|售价|特价|报价)\s*[:：]?\s*[¥￥$]?\s*(\d{1,7}(?:,\d{3})*(?:\.\d{1,2})?)",
        )
        .unwrap()
    });

    static RE_YUAN_PRICE: OnceLock<Regex> = OnceLock::new();
    let re_yuan = RE_YUAN_PRICE.get_or_init(|| {
        Regex::new(r"(\d{1,7}(?:,\d{3})*(?:\.\d{1,2})?)\s*(?:元|块|RMB)").unwrap()
    });

    let mut prices = Vec::new();
    for cap in re_currency.captures_iter(snapshot) {
        if let Some(v) = cap.get(1).and_then(|m| parse_price_number(m.as_str())) {
            prices.push(v);
        }
    }
    for cap in re_yuan.captures_iter(snapshot) {
        if let Some(v) = cap.get(1).and_then(|m| parse_price_number(m.as_str())) {
            prices.push(v);
        }
    }
    prices
}

#[derive(Debug, Clone, PartialEq)]
pub enum JsonWatchOp {
    Changed,
    Equals(String),
    NotEquals(String),
    Contains(String),
    LessEq(f64),
    GreaterEq(f64),
    Less(f64),
    Greater(f64),
}

#[derive(Debug, Clone, PartialEq)]
pub struct JsonWatchSpec {
    pub path: String,
    pub op: JsonWatchOp,
}

/// 按点号和数字数组下标提取 JSON 字段字符串（如 data.price / items.0.status / tag_name）
pub fn extract_json_dot_path(val: &serde_json::Value, path: &str) -> Option<String> {
    let mut cur = val;
    for raw_seg in path.trim().trim_start_matches("$.").split('.') {
        let seg = raw_seg.trim();
        if seg.is_empty() {
            continue;
        }
        cur = match cur {
            serde_json::Value::Object(map) => map.get(seg)?,
            serde_json::Value::Array(arr) => {
                let idx = seg.parse::<usize>().ok()?;
                arr.get(idx)?
            }
            _ => return None,
        };
    }
    match cur {
        serde_json::Value::String(s) => Some(s.clone()),
        serde_json::Value::Number(n) => Some(n.to_string()),
        serde_json::Value::Bool(b) => Some(b.to_string()),
        serde_json::Value::Null => Some("null".to_string()),
        other => Some(other.to_string()),
    }
}

/// 解析显式带 `$.` 或 `json:` 前缀的轻量化 JSON 监控规则表达式
pub fn parse_json_watch_rule(rule: &str) -> Option<JsonWatchSpec> {
    let trimmed = rule.trim();
    let rest = if let Some(r) = trimmed.strip_prefix("$.") {
        r.trim()
    } else if let Some(r) = trimmed
        .strip_prefix("json:")
        .or_else(|| trimmed.strip_prefix("JSON:"))
    {
        r.trim().trim_start_matches("$.")
    } else {
        return None;
    };
    if rest.is_empty() {
        return None;
    }

    if let Some((path, rhs_raw)) = rest.split_once("<=") {
        let rhs = rhs_raw.trim().trim_start_matches(['¥', '￥', '$']);
        if let Some(num) = parse_price_number(rhs) {
            return Some(JsonWatchSpec {
                path: path.trim().to_string(),
                op: JsonWatchOp::LessEq(num),
            });
        }
    }
    if let Some((path, rhs_raw)) = rest.split_once(">=") {
        let rhs = rhs_raw.trim().trim_start_matches(['¥', '￥', '$']);
        if let Some(num) = parse_price_number(rhs) {
            return Some(JsonWatchSpec {
                path: path.trim().to_string(),
                op: JsonWatchOp::GreaterEq(num),
            });
        }
    }
    if let Some((path, rhs_raw)) = rest.split_once("!=") {
        let rhs = rhs_raw.trim().trim_matches(|c| c == '"' || c == '\'').to_string();
        if !rhs.is_empty() {
            return Some(JsonWatchSpec {
                path: path.trim().to_string(),
                op: JsonWatchOp::NotEquals(rhs),
            });
        }
    }
    if let Some((path, rhs_raw)) = rest.split_once("==") {
        let rhs = rhs_raw.trim().trim_matches(|c| c == '"' || c == '\'').to_string();
        if !rhs.is_empty() {
            return Some(JsonWatchSpec {
                path: path.trim().to_string(),
                op: JsonWatchOp::Equals(rhs),
            });
        }
    }
    if let Some((path, rhs_raw)) = rest.split_once('<') {
        let rhs = rhs_raw.trim().trim_start_matches(['¥', '￥', '$']);
        if let Some(num) = parse_price_number(rhs) {
            return Some(JsonWatchSpec {
                path: path.trim().to_string(),
                op: JsonWatchOp::Less(num),
            });
        }
    }
    if let Some((path, rhs_raw)) = rest.split_once('>') {
        let rhs = rhs_raw.trim().trim_start_matches(['¥', '￥', '$']);
        if let Some(num) = parse_price_number(rhs) {
            return Some(JsonWatchSpec {
                path: path.trim().to_string(),
                op: JsonWatchOp::Greater(num),
            });
        }
    }

    let low = rest.to_ascii_lowercase();
    if let Some(pos) = low.find(" contains ") {
        let path = rest[..pos].trim().to_string();
        let rhs = rest[pos + " contains ".len()..]
            .trim()
            .trim_matches(|c| c == '"' || c == '\'')
            .to_string();
        if !path.is_empty() && !rhs.is_empty() {
            return Some(JsonWatchSpec {
                path,
                op: JsonWatchOp::Contains(rhs),
            });
        }
    }

    let mut path_tok = rest.split_whitespace().next()?.trim().to_string();
    for suffix in ["更新", "变化", "改动"] {
        if let Some(stripped) = path_tok.strip_suffix(suffix) {
            path_tok = stripped.trim().to_string();
        }
    }
    if path_tok.is_empty() {
        return None;
    }
    Some(JsonWatchSpec {
        path: path_tok,
        op: JsonWatchOp::Changed,
    })
}

fn evaluate_json_spec_on_value(
    spec: &JsonWatchSpec,
    field_val: &str,
    has_baseline: bool,
) -> WatchLocalVerdict {
    let trimmed_val = field_val.trim();
    match &spec.op {
        JsonWatchOp::Changed => {
            if has_baseline {
                WatchLocalVerdict {
                    matched: true,
                    confidence: 0.98,
                    summary: format!("JSON 字段 {} 已更新为 {}", spec.path, trimmed_val),
                    extracted_value: Some(trimmed_val.to_string()),
                }
            } else {
                WatchLocalVerdict {
                    matched: false,
                    confidence: 0.98,
                    summary: format!("已建立 JSON 基线 {} = {}", spec.path, trimmed_val),
                    extracted_value: Some(trimmed_val.to_string()),
                }
            }
        }
        JsonWatchOp::Equals(target) => {
            let matched = trimmed_val.eq_ignore_ascii_case(target.trim());
            WatchLocalVerdict {
                matched,
                confidence: 0.98,
                summary: if matched {
                    format!("JSON 条件满足：{} == {}", spec.path, trimmed_val)
                } else {
                    format!("JSON 字段 {} 当前为 {}（未等于 {}）", spec.path, trimmed_val, target)
                },
                extracted_value: Some(trimmed_val.to_string()),
            }
        }
        JsonWatchOp::NotEquals(target) => {
            let matched = !trimmed_val.eq_ignore_ascii_case(target.trim());
            WatchLocalVerdict {
                matched,
                confidence: 0.98,
                summary: if matched {
                    format!("JSON 条件满足：{} = {} (!= {})", spec.path, trimmed_val, target)
                } else {
                    format!("JSON 字段 {} 仍为 {}", spec.path, trimmed_val)
                },
                extracted_value: Some(trimmed_val.to_string()),
            }
        }
        JsonWatchOp::Contains(needle) => {
            let matched = trimmed_val
                .to_ascii_lowercase()
                .contains(&needle.to_ascii_lowercase());
            WatchLocalVerdict {
                matched,
                confidence: 0.98,
                summary: if matched {
                    format!("JSON 字段 {} 包含「{}」", spec.path, needle)
                } else {
                    format!("JSON 字段 {} 暂未包含「{}」", spec.path, needle)
                },
                extracted_value: Some(trimmed_val.to_string()),
            }
        }
        JsonWatchOp::LessEq(th)
        | JsonWatchOp::GreaterEq(th)
        | JsonWatchOp::Less(th)
        | JsonWatchOp::Greater(th) => {
            if let Some(num) = trimmed_val.parse::<f64>().ok().filter(|v| v.is_finite()) {
                let (matched, sym) = match &spec.op {
                    JsonWatchOp::LessEq(_) => (num <= *th + 0.0001, "<="),
                    JsonWatchOp::GreaterEq(_) => (num >= *th - 0.0001, ">="),
                    JsonWatchOp::Less(_) => (num < *th, "<"),
                    JsonWatchOp::Greater(_) => (num > *th, ">"),
                    _ => unreachable!(),
                };
                WatchLocalVerdict {
                    matched,
                    confidence: 0.98,
                    summary: if matched {
                        format!("JSON 数值条件达标：{} = {} {sym} {}", spec.path, num, th)
                    } else {
                        format!("JSON 字段 {} 当前为 {}（未满足 {sym} {}）", spec.path, num, th)
                    },
                    extracted_value: Some(trimmed_val.to_string()),
                }
            } else {
                WatchLocalVerdict {
                    matched: false,
                    confidence: 0.85,
                    summary: format!("JSON 字段 {} = {} 非有效数值", spec.path, trimmed_val),
                    extracted_value: Some(trimmed_val.to_string()),
                }
            }
        }
    }
}

/// 纯本地 0 Token 评估条件规则（优先 JSON 规则 / 数值价格阈值，无 LLM Key 时启用库存/内容变化兜底）
pub fn try_evaluate_watch_rule_locally(
    rule: &str,
    keywords: &[String],
    snapshot: &str,
    allow_keyword_fallback: bool,
    has_baseline: bool,
) -> Option<WatchLocalVerdict> {
    let trimmed_rule = rule.trim();
    let lower_snap = snapshot.to_ascii_lowercase();

    // 0. 优先执行 0 Token JSON 路径规则（仅显式 $. / json: 前缀触发）
    if let Some(spec) = parse_json_watch_rule(trimmed_rule) {
        if let Ok(json_val) = serde_json::from_str::<serde_json::Value>(snapshot.trim()) {
            if let Some(field_val) = extract_json_dot_path(&json_val, &spec.path) {
                return Some(evaluate_json_spec_on_value(&spec, &field_val, has_baseline));
            }
            return Some(WatchLocalVerdict {
                matched: false,
                confidence: 0.90,
                summary: format!("JSON 响应中未找到字段路径 {}", spec.path),
                extracted_value: None,
            });
        }
    }

    // 1. 优先执行 0 Token 数值/价格阈值规则（只要识别到明确报价即可精确比对）
    if let Some((cmp, threshold)) = parse_rule_numeric_threshold(trimmed_rule) {
        let prices = extract_snapshot_prices(snapshot);
        if !prices.is_empty() {
            let (cur, matched, op_sym) = match cmp {
                ThresholdCmp::LessEq => {
                    let min_p = prices.iter().copied().fold(f64::INFINITY, f64::min);
                    (min_p, min_p <= threshold + 0.001, "<=")
                }
                ThresholdCmp::GreaterEq => {
                    let max_p = prices.iter().copied().fold(0.0f64, f64::max);
                    (max_p, max_p >= threshold - 0.001, ">=")
                }
            };
            let cur_s = format_price_display(cur);
            let target_s = format_price_display(threshold);
            let summary = if matched {
                format!("价格条件已达标：当前 {cur_s} {op_sym} 目标 {target_s}")
            } else {
                format!("当前价格 {cur_s}，未满足 {op_sym} {target_s}")
            };
            return Some(WatchLocalVerdict {
                matched,
                confidence: 0.96,
                summary,
                extracted_value: Some(cur_s),
            });
        }
    }

    if !allow_keyword_fallback {
        return None;
    }

    // 2. 通用“页面内容变化/更新”监控
    let is_diff_rule = trimmed_rule.contains("更新")
        || trimmed_rule.contains("变化")
        || trimmed_rule.contains("改动")
        || lower_snap.contains("watch_diff");
    if is_diff_rule
        && !trimmed_rule.contains("开售")
        && !trimmed_rule.contains("补货")
        && !trimmed_rule.contains("有货")
    {
        if has_baseline {
            return Some(WatchLocalVerdict {
                matched: true,
                confidence: 0.90,
                summary: "监测到目标网页内容发生变化".to_string(),
                extracted_value: crate::models::clip_snippet(snapshot, 60),
            });
        }
        return Some(WatchLocalVerdict {
            matched: false,
            confidence: 0.90,
            summary: "已建立初始网页快照，内容变化时将通知".to_string(),
            extracted_value: None,
        });
    }

    // 3. 无 API Key 时的本地库存/发售/关键词兜底判定
    const OUT_OF_STOCK: &[&str] = &[
        "无货",
        "缺货",
        "已售罄",
        "售罄",
        "暂时缺货",
        "暂未上市",
        "敬请期待",
        "即将开售",
        "暂无报价",
        "到货通知",
        "out of stock",
        "sold out",
    ];
    if let Some(neg) = OUT_OF_STOCK.iter().find(|k| lower_snap.contains(*k)) {
        return Some(WatchLocalVerdict {
            matched: false,
            confidence: 0.88,
            summary: format!("本地判定暂未开售/缺货（命中「{neg}」）"),
            extracted_value: None,
        });
    }

    const IN_STOCK: &[&str] = &[
        "现货",
        "有货",
        "立即购买",
        "加入购物车",
        "立即抢购",
        "正式开售",
        "正式发售",
        "现货开卖",
        "in stock",
        "add to cart",
        "buy now",
    ];
    let hit_stock = IN_STOCK.iter().find(|k| lower_snap.contains(*k)).copied();
    let custom_kws: Vec<String> = keywords
        .iter()
        .map(|k| k.trim().to_ascii_lowercase())
        .filter(|k| !k.is_empty())
        .collect();
    let hit_custom = custom_kws
        .iter()
        .find(|kw| lower_snap.contains(kw.as_str()))
        .cloned();

    if let Some(kw) = hit_stock.map(str::to_string).or(hit_custom) {
        return Some(WatchLocalVerdict {
            matched: true,
            confidence: 0.88,
            summary: format!("本地判定条件已满足（命中「{kw}」）"),
            extracted_value: Some(kw),
        });
    }

    Some(WatchLocalVerdict {
        matched: false,
        confidence: 0.80,
        summary: "本地快照已更新，暂未命中触发条件（未配置 LLM API Key）".to_string(),
        extracted_value: None,
    })
}

/// 标准化并比对当前网页 URL 是否命中被监控目标 URL（供浏览器伴侣实时 DOM 协同探针使用）
pub fn watch_url_matches(watch_target: &str, page_url: &str) -> bool {
    let norm = |raw: &str| -> Option<(String, String, String)> {
        let clean = crate::models::sanitize_tracking_url(raw);
        let without_frag = clean.split('#').next().unwrap_or(&clean).trim();
        let rest = without_frag
            .strip_prefix("https://")
            .or_else(|| without_frag.strip_prefix("http://"))?;
        let (host_raw, tail) = match rest.split_once('/') {
            Some((h, t)) => (h, format!("/{}", t.trim_end_matches('/'))),
            None => (rest, "/".to_string()),
        };
        let host = host_raw
            .trim()
            .trim_start_matches("www.")
            .to_ascii_lowercase();
        let (path, query) = match tail.split_once('?') {
            Some((p, q)) => (
                if p.is_empty() { "/" } else { p }.to_ascii_lowercase(),
                q.to_string(),
            ),
            None => (tail.to_ascii_lowercase(), String::new()),
        };
        Some((host, path, query))
    };

    let Some((w_host, w_path, w_query)) = norm(watch_target) else {
        return false;
    };
    let Some((p_host, p_path, p_query)) = norm(page_url) else {
        return false;
    };
    if w_host != p_host || w_path != p_path {
        return false;
    }
    w_query.is_empty() || w_query == p_query
}

/// 对已采集到的页面或命令快照文本执行统一评估流（供定时巡检与浏览器伴侣 DOM 推送共享）
pub async fn evaluate_watch_snapshot_core(
    task: &mut Task,
    snapshot: &str,
    llm_cfg: &LlmConfig,
    watcher_cfg: &WatcherConfig,
    now: DateTime<FixedOffset>,
    force_llm: bool,
) -> Result<(WatchCheckResult, Option<Task>), String> {
    if task.schedule.schedule_type != ScheduleType::Watch {
        return Err("仅 watch 类型任务支持条件探针检查".to_string());
    }

    if let Some(exp) = task.schedule.expires_at {
        if now >= exp {
            task.status = TaskStatus::Expired;
            task.enabled = false;
            task.state.next_run_at = None;
            return Err("该条件监听任务已过有效期并自动归档".to_string());
        }
    }

    let cond = task
        .condition
        .as_ref()
        .ok_or_else(|| "任务缺少 condition 配置".to_string())?
        .clone();

    let clipped_snap: String = snapshot.trim().chars().take(4000).collect();
    if clipped_snap.is_empty() {
        return Err("探针采集返回空内容".to_string());
    }

    // 若规则为 $. / json: 表达式且快照是合法 JSON，则按目标字段计算哈希，彻底免疫无关时间戳/计数抖动
    let new_hash = if let Some(spec) = parse_json_watch_rule(&cond.rule) {
        if let Some(field_val) = serde_json::from_str::<serde_json::Value>(&clipped_snap)
            .ok()
            .and_then(|v| extract_json_dot_path(&v, &spec.path))
        {
            sha256_hex(&format!("json:{}={}", spec.path, field_val))
        } else {
            sha256_hex(&clipped_snap)
        }
    } else {
        sha256_hex(&clipped_snap)
    };
    let interval_h = task
        .schedule
        .check_interval_hours
        .unwrap_or(watcher_cfg.default_check_interval_hours)
        .clamp(1, 168);

    // 核心省 Token：快照 SHA-256 指纹完全未变时直接 0 Token 短路，静默等待下次巡检
    if !force_llm && cond.last_snapshot_hash.as_deref() == Some(new_hash.as_str()) {
        if let Some(c) = task.condition.as_mut() {
            c.last_checked_at = Some(now);
            c.consecutive_failures = 0;
            c.last_error = None;
            if c.last_summary.as_deref().unwrap_or("").is_empty() {
                c.last_summary = Some("内容未变化（0 Token 跳过）".to_string());
            }
        }
        if task.status == TaskStatus::Active && task.enabled {
            task.state.next_run_at = Some(now + ChronoDuration::hours(i64::from(interval_h)));
        }
        let summary = task
            .condition
            .as_ref()
            .and_then(|c| c.last_summary.clone())
            .unwrap_or_else(|| "内容未变化（0 Token 跳过）".to_string());
        return Ok((
            WatchCheckResult {
                task_id: task.id.clone(),
                matched: false,
                skipped_unchanged: true,
                confidence: 0.0,
                summary,
                extracted_value: None,
                checked_at: now,
                error: None,
            },
            None,
        ));
    }

    // Stage 2：优先走 0 Token 本地数值/价格规则（无 API Key 时开启本地库存与变化兜底），否则调用轻量 LLM 判定
    let has_usable_llm = crate::llm::has_usable_llm_config(llm_cfg);
    let has_baseline = cond.last_snapshot_hash.is_some();
    let verdict = if let Some(local_v) = try_evaluate_watch_rule_locally(
        &cond.rule,
        &cond.keywords,
        &clipped_snap,
        !has_usable_llm,
        has_baseline,
    ) {
        crate::llm::WatchLlmVerdict {
            matched: local_v.matched,
            confidence: local_v.confidence,
            summary: local_v.summary,
            extracted_value: local_v.extracted_value,
        }
    } else {
        crate::llm::evaluate_watch_condition(
            llm_cfg,
            &task.title,
            &cond.rule,
            &cond.keywords,
            &clipped_snap,
            now,
        )
        .await?
    };

    if let Some(c) = task.condition.as_mut() {
        c.last_snapshot_hash = Some(new_hash);
        c.last_checked_at = Some(now);
        c.last_summary = Some(verdict.summary.clone());
        c.consecutive_failures = 0;
        c.last_error = None;
    }

    let is_matched = verdict.matched && verdict.confidence >= watcher_cfg.match_confidence_threshold;

    if is_matched {
        let mut exec_task = task.clone();
        let detail_msg = match &verdict.extracted_value {
            Some(val) if !val.trim().is_empty() => format!("{}（{}）", verdict.summary, val.trim()),
            _ => verdict.summary.clone(),
        };
        for act in &mut exec_task.actions {
            if let Action::Notify { message, .. } = act {
                if !detail_msg.is_empty() {
                    *message = detail_msg.clone();
                }
            }
        }

        task.state.last_run_at = Some(now);
        if cond.trigger_mode == TriggerMode::OneShot {
            task.status = TaskStatus::Triggered;
            task.enabled = false;
            task.state.next_run_at = None;
        } else {
            let cooldown_h = task.schedule.cooldown_hours.unwrap_or(24).clamp(1, 720);
            task.state.next_run_at = Some(now + ChronoDuration::hours(i64::from(cooldown_h)));
        }

        Ok((
            WatchCheckResult {
                task_id: task.id.clone(),
                matched: true,
                skipped_unchanged: false,
                confidence: verdict.confidence,
                summary: verdict.summary,
                extracted_value: verdict.extracted_value,
                checked_at: now,
                error: None,
            },
            Some(exec_task),
        ))
    } else {
        if task.status == TaskStatus::Active && task.enabled {
            task.state.next_run_at = Some(now + ChronoDuration::hours(i64::from(interval_h)));
        }
        Ok((
            WatchCheckResult {
                task_id: task.id.clone(),
                matched: false,
                skipped_unchanged: false,
                confidence: verdict.confidence,
                summary: verdict.summary,
                extracted_value: verdict.extracted_value,
                checked_at: now,
                error: None,
            },
            None,
        ))
    }
}

/// 纯函数化 Watch 条件探针核心判定流（支持直接单元测试，不依赖 GUI 上下文）
pub async fn evaluate_watch_task_core(
    task: &mut Task,
    llm_cfg: &LlmConfig,
    watcher_cfg: &WatcherConfig,
    now: DateTime<FixedOffset>,
    force_llm: bool,
) -> Result<(WatchCheckResult, Option<Task>), String> {
    if task.schedule.schedule_type != ScheduleType::Watch {
        return Err("仅 watch 类型任务支持条件探针检查".to_string());
    }

    if let Some(exp) = task.schedule.expires_at {
        if now >= exp {
            task.status = TaskStatus::Expired;
            task.enabled = false;
            task.state.next_run_at = None;
            return Err("该条件监听任务已过有效期并自动归档".to_string());
        }
    }

    let cond = task
        .condition
        .as_ref()
        .ok_or_else(|| "任务缺少 condition 配置".to_string())?
        .clone();

    let snapshot = collect_probe_snapshot(cond.probe_type, &cond.target, &cond.rule, watcher_cfg).await?;
    evaluate_watch_snapshot_core(task, &snapshot, llm_cfg, watcher_cfg, now, force_llm).await
}

/// 调度器与手动调试命令共享入口：采集快照 -> 指纹短路 / LLM 判定 -> 落盘更新 -> 达标触发动作
pub async fn run_watch_probe(
    app: AppHandle,
    task_id: String,
    force_llm: bool,
) -> Result<WatchCheckResult, String> {
    let state = app.state::<crate::AppState>();
    let mut task = state
        .store
        .get_task(&task_id)?
        .ok_or_else(|| format!("未找到条件监控任务: {task_id}"))?;

    let (llm_cfg, watcher_cfg, storage_root) = {
        let guard = state
            .config
            .read()
            .map_err(|_| "读取配置锁失败".to_string())?;
        let root =
            crate::history::resolve_storage_root(&state.data_dir, &guard.system.storage_dir);
        (guard.llm.clone(), guard.watcher.clone(), root)
    };

    let now = Local::now().fixed_offset();
    let res = evaluate_watch_task_core(&mut task, &llm_cfg, &watcher_cfg, now, force_llm).await;
    // 探针可能在调度提交很久后才返回。结果落盘成功后才能通知界面、执行动作。
    let save_result = |task| -> Result<(), String> {
        if let Err(e) = state.store.upsert_task(task) {
            let msg = format!("保存条件检查结果失败，已中止后续操作：{e}");
            crate::scheduler::report_error(&app, &msg);
            return Err(msg);
        }
        if let Err(e) = app.emit("capsule://tasks-updated", ()) {
            eprintln!("[条件监控] 已保存，刷新列表失败：{e}");
        }
        Ok(())
    };

    match res {
        Ok((check_res, maybe_exec)) => {
            save_result(task)?;
            if let Err(e) = app.emit("capsule://watch_update", &check_res) {
                eprintln!("[条件监控] 已保存，刷新检查结果失败：{e}");
            }

            if let Some(exec_task) = maybe_exec {
                let _ = state.history.append(
                    &storage_root,
                    "watch_triggered",
                    &exec_task.title,
                    &check_res.summary,
                    true,
                );
                let _ = app.emit("capsule://history-updated", ());
                crate::executor::execute_due_task(
                    app.clone(),
                    DueExecution {
                        task: exec_task,
                        is_snooze_only: false,
                    },
                )
                .await;
            }
            Ok(check_res)
        }
        Err(err) => {
            let task_title = task.title.clone();
            if task.status == TaskStatus::Active && task.enabled {
                let interval_h = task
                    .schedule
                    .check_interval_hours
                    .unwrap_or(watcher_cfg.default_check_interval_hours)
                    .clamp(1, 168);
                let next_fail = task
                    .condition
                    .as_ref()
                    .map(|c| c.consecutive_failures.saturating_add(1))
                    .unwrap_or(1);
                let short_err = crate::models::clip_snippet(&err, 120).unwrap_or_else(|| err.clone());
                if let Some(c) = task.condition.as_mut() {
                    c.consecutive_failures = next_fail;
                    c.last_checked_at = Some(now);
                    c.last_error = Some(short_err.clone());
                    c.last_summary = Some(format!("探测受阻（连续 {next_fail} 次）：{short_err}"));
                }
                if next_fail >= 3 {
                    let backoff_h = interval_h.saturating_mul(2).clamp(2, 72);
                    task.state.next_run_at = Some(now + ChronoDuration::hours(i64::from(backoff_h)));
                }
            }
            // 即便失败（如过期归档或探针受阻）也落盘最新任务状态
            save_result(task).map_err(|e| format!("{err}，{e}"))?;
            let _ = state
                .history
                .append(&storage_root, "watch_error", &task_title, &err, false);
            Err(err)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{MissedPolicy, Schedule, TaskSource, TaskState, WatchCondition};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Arc;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    async fn read_http_req(socket: &mut tokio::net::TcpStream) -> String {
        let mut buf = [0u8; 4096];
        let n = socket.read(&mut buf).await.unwrap_or(0);
        String::from_utf8_lossy(&buf[..n]).to_string()
    }

    #[test]
    fn strip_html_removes_scripts_styles_tags_and_decodes_entities() {
        let html = r#"
          <html>
            <head>
              <style>.btn{color:red}</style>
              <script>console.log("secret");</script>
            </head>
            <body>
              <!-- 注释 -->
              <h1>XX &amp; YY 旗舰手机</h1>
              <p>当前状态：暂未上市&nbsp;&nbsp;敬请期待 &lt;新品&gt;</p>
              <svg><circle cx="5" cy="5" r="5"/></svg>
            </body>
          </html>
        "#;
        let text = strip_html_to_text(html, 3000);
        assert!(text.contains("XX & YY 旗舰手机"));
        assert!(text.contains("暂未上市 敬请期待 <新品>"));
        assert!(!text.contains("console.log"));
        assert!(!text.contains("color:red"));
    }

    #[tokio::test]
    async fn url_fetch_probe_short_circuits_unchanged_and_triggers_when_matched() {
        let page_ready = Arc::new(AtomicBool::new(false));
        let page_flag = page_ready.clone();
        let page_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let page_addr = page_listener.local_addr().unwrap();

        let page_srv = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = page_listener.accept().await else {
                    break;
                };
                let _ = read_http_req(&mut sock).await;
                let html = if page_flag.load(Ordering::SeqCst) {
                    "<html><body><h1>XX 手机</h1><p>正式现货开售！售价 4299 元</p></body></html>"
                } else {
                    "<html><body><h1>XX 手机</h1><p>敬请期待，暂未上市</p></body></html>"
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{html}",
                    html.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            }
        });

        let llm_hits = Arc::new(AtomicUsize::new(0));
        let llm_hits_srv = llm_hits.clone();
        let llm_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let llm_addr = llm_listener.local_addr().unwrap();

        let llm_srv = tokio::spawn(async move {
            for idx in 0..2 {
                let (mut sock, _) = llm_listener.accept().await.unwrap();
                let req = read_http_req(&mut sock).await;
                llm_hits_srv.fetch_add(1, Ordering::SeqCst);
                let content = if idx == 0 {
                    assert!(req.contains("敬请期待") || req.contains("\\u656c"));
                    r#"{"matched":false,"confidence":0.95,"summary":"页面显示暂未上市","extracted_value":null}"#
                } else {
                    r#"{"matched":true,"confidence":0.96,"summary":"XX 手机已现货开售 4299 元","extracted_value":"4299元"}"#
                };
                let body = serde_json::json!({
                    "choices": [{ "message": { "content": content } }]
                })
                .to_string();
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                sock.write_all(resp.as_bytes()).await.unwrap();
            }
        });

        let now = DateTime::parse_from_rfc3339("2026-11-20T12:00:00+08:00").unwrap();
        let llm_cfg = LlmConfig {
            base_url: format!("http://{llm_addr}/v1"),
            api_key: "test".to_string(),
            model: "test-model".to_string(),
            timeout_secs: 5,
            ..Default::default()
        };
        let watcher_cfg = WatcherConfig::default();

        let mut task = Task {
            id: "watch-test-1".to_string(),
            title: "XX 手机开售".to_string(),
            enabled: true,
            source: TaskSource::PassiveHarness,
            status: TaskStatus::Active,
            fingerprint: None,
            schedule: Schedule {
                schedule_type: ScheduleType::Watch,
                expr: None,
                run_at: None,
                timezone: "local".to_string(),
                missed_policy: MissedPolicy::Skip,
                check_interval_hours: Some(12),
                expires_at: Some(now + ChronoDuration::days(30)),
                cooldown_hours: Some(24),
                holiday_mode: Default::default(),
                ..Default::default()
            },
            condition: Some(WatchCondition {
                probe_type: ProbeType::UrlFetch,
                target: format!("http://{page_addr}/phone"),
                rule: "已现货开售且价格公布".to_string(),
                keywords: vec!["开售".to_string()],
                trigger_mode: TriggerMode::OneShot,
                ..Default::default()
            }),
            actions: vec![Action::Notify {
                message: "默认文案".to_string(),
                sound: true,
            }],
            state: TaskState {
                created_at: Some(now),
                next_run_at: Some(now),
                ..Default::default()
            },
            suggest_reason: None,
            category: None,
            priority: None,
            companion_run_at: None,
            group_id: None,
            quota_brand_key: None,
            needs_time_clarification: false,
            provenance: None,
        };

        // 第 1 次检查：首次抓到“敬请期待”，调用 LLM 一次，未达标不触发
        let (r1, exec1) = evaluate_watch_task_core(&mut task, &llm_cfg, &watcher_cfg, now, false)
            .await
            .unwrap();
        assert!(!r1.matched);
        assert!(!r1.skipped_unchanged);
        assert!(exec1.is_none());
        assert_eq!(llm_hits.load(Ordering::SeqCst), 1);
        assert_eq!(
            task.condition.as_ref().unwrap().last_summary.as_deref(),
            Some("页面显示暂未上市")
        );

        // 第 2 次检查：网页完全没变，SHA-256 指纹一致直接 0 Token 短路，llm_hits 仍为 1
        let (r2, exec2) = evaluate_watch_task_core(
            &mut task,
            &llm_cfg,
            &watcher_cfg,
            now + ChronoDuration::hours(12),
            false,
        )
        .await
        .unwrap();
        assert!(!r2.matched);
        assert!(r2.skipped_unchanged);
        assert!(exec2.is_none());
        assert_eq!(llm_hits.load(Ordering::SeqCst), 1);

        // 第 3 次检查：网页更新为“现货开售 4299 元”，判定 matched=true 且 OneShot 自动归档
        page_ready.store(true, Ordering::SeqCst);
        let (r3, exec3) = evaluate_watch_task_core(
            &mut task,
            &llm_cfg,
            &watcher_cfg,
            now + ChronoDuration::hours(24),
            false,
        )
        .await
        .unwrap();
        assert!(r3.matched);
        assert!(!r3.skipped_unchanged);
        assert_eq!(llm_hits.load(Ordering::SeqCst), 2);
        assert_eq!(task.status, TaskStatus::Triggered);
        assert!(!task.enabled);
        let exec_task = exec3.expect("应返回待执行提醒动作");
        match &exec_task.actions[0] {
            Action::Notify { message, .. } => assert!(message.contains("4299")),
            _ => panic!("期望首动作为 Notify"),
        }

        page_srv.abort();
        llm_srv.await.unwrap();
    }

    #[tokio::test]
    async fn probe_shell_captures_stdout_without_console() {
        let out = probe_shell("echo capsule_probe_ok").await.unwrap();
        assert!(out.contains("capsule_probe_ok"));
    }

    #[test]
    fn local_price_threshold_and_url_matching_work_at_zero_token() {
        // 1. 降价 <= 阈值判定：高于阈值不触发，低于等于阈值 0 Token 命中
        let not_yet = try_evaluate_watch_rule_locally(
            "价格 <= ¥4299 时通知",
            &[],
            "京东自营 商品现价 ¥4599，支持白条免息",
            false,
            false,
        )
        .expect("应走本地数值比较");
        assert!(!not_yet.matched);
        assert_eq!(not_yet.extracted_value.as_deref(), Some("¥4599"));

        let matched = try_evaluate_watch_rule_locally(
            "降到 4299 元以下提醒",
            &[],
            "百亿补贴到手价 ¥4,199.00 现货抢购",
            false,
            true,
        )
        .expect("应走本地数值比较");
        assert!(matched.matched);
        assert_eq!(matched.extracted_value.as_deref(), Some("¥4199"));

        // 2. 无 API Key 时的本地库存与页面变化兜底
        let oos = try_evaluate_watch_rule_locally("有货提醒", &[], "暂时无货，到货通知", true, false)
            .unwrap();
        assert!(!oos.matched);
        let in_stock = try_evaluate_watch_rule_locally("有货提醒", &[], "当前现货，支持立即购买", true, true)
            .unwrap();
        assert!(in_stock.matched);

        let base = try_evaluate_watch_rule_locally("页面内容变化时提醒", &[], "公告v1", true, false).unwrap();
        assert!(!base.matched);
        let diff = try_evaluate_watch_rule_locally("页面内容变化时提醒", &[], "公告v2", true, true).unwrap();
        assert!(diff.matched);

        // 3. URL 归一化比对
        assert!(watch_url_matches(
            "https://item.jd.com/1000998877.html",
            "https://www.item.jd.com/1000998877.html?utm_source=test#top"
        ));
        assert!(!watch_url_matches(
            "https://item.jd.com/1000998877.html",
            "https://item.jd.com/222222.html"
        ));

        // 4. consecutive_failures 与 last_error 恢复清零字段序列化兼容
        let mut cond = WatchCondition {
            probe_type: ProbeType::UrlFetch,
            target: "https://example.com".to_string(),
            rule: "开售".to_string(),
            keywords: vec![],
            trigger_mode: TriggerMode::OneShot,
            last_snapshot_hash: Some("h1".to_string()),
            last_checked_at: None,
            last_summary: Some("ok".to_string()),
            consecutive_failures: 3,
            last_error: Some("HTTP 403".to_string()),
        };
        assert_eq!(cond.consecutive_failures, 3);
        cond.consecutive_failures = 0;
        cond.last_error = None;
        assert_eq!(cond.consecutive_failures, 0);
    }

    #[tokio::test]
    async fn json_watch_rule_extracts_nested_fields_evaluates_zero_token_and_dedups_noise() {
        let json_v1 = r#"{"tag_name":"v0.2.0","data":{"price":349,"items":[{"status":"preorder"}]},"timestamp":1700000001}"#;
        let json_v1_noisy = r#"{"tag_name":"v0.2.0","data":{"price":349,"items":[{"status":"preorder"}]},"timestamp":1700000999}"#;
        let json_v2 = r#"{"tag_name":"v0.3.0","data":{"price":289,"items":[{"status":"in_stock"}]},"timestamp":1700001234}"#;

        let parsed: serde_json::Value = serde_json::from_str(json_v1).unwrap();
        assert_eq!(extract_json_dot_path(&parsed, "tag_name").as_deref(), Some("v0.2.0"));
        assert_eq!(extract_json_dot_path(&parsed, "$.data.items.0.status").as_deref(), Some("preorder"));

        let now = DateTime::parse_from_rfc3339("2026-11-26T10:00:00+08:00").unwrap();
        let llm_cfg = LlmConfig::default();
        let watcher_cfg = WatcherConfig::default();
        let make_watch = |rule: &str| Task {
            id: "jw-1".to_string(),
            title: "JSON 监控".to_string(),
            enabled: true,
            source: TaskSource::Manual,
            status: TaskStatus::Active,
            fingerprint: None,
            schedule: Schedule {
                schedule_type: ScheduleType::Watch,
                expr: None,
                run_at: None,
                timezone: "local".to_string(),
                missed_policy: MissedPolicy::Skip,
                check_interval_hours: Some(6),
                expires_at: Some(now + ChronoDuration::days(10)),
                cooldown_hours: Some(24),
                holiday_mode: Default::default(),
                ..Default::default()
            },
            condition: Some(WatchCondition {
                probe_type: ProbeType::UrlFetch,
                target: "https://api.example.com/v1".to_string(),
                rule: rule.to_string(),
                keywords: vec![],
                trigger_mode: TriggerMode::OneShot,
                ..Default::default()
            }),
            actions: vec![Action::Notify {
                message: "触发".to_string(),
                sound: true,
            }],
            state: TaskState {
                created_at: Some(now),
                next_run_at: Some(now),
                ..Default::default()
            },
            suggest_reason: None,
            category: None,
            priority: None,
            companion_run_at: None,
            group_id: None,
            quota_brand_key: None,
            needs_time_clarification: false,
            provenance: None,
        };

        // 1. json:tag_name 字段级哈希免疫 timestamp 抖动，版本变更时触发
        let mut t_tag = make_watch("json:tag_name");
        let (r1, _) = evaluate_watch_snapshot_core(&mut t_tag, json_v1, &llm_cfg, &watcher_cfg, now, false)
            .await
            .unwrap();
        assert!(!r1.matched);
        let (r2, _) = evaluate_watch_snapshot_core(&mut t_tag, json_v1_noisy, &llm_cfg, &watcher_cfg, now, false)
            .await
            .unwrap();
        assert!(r2.skipped_unchanged, "无关 timestamp 变更应走字段级哈希直接短路");
        let (r3, _) = evaluate_watch_snapshot_core(&mut t_tag, json_v2, &llm_cfg, &watcher_cfg, now, false)
            .await
            .unwrap();
        assert!(r3.matched);
        assert_eq!(r3.extracted_value.as_deref(), Some("v0.3.0"));

        // 2. $.data.price <= 299 数值判定
        let mut t_price = make_watch("$.data.price <= 299");
        let (p1, _) = evaluate_watch_snapshot_core(&mut t_price, json_v1, &llm_cfg, &watcher_cfg, now, false)
            .await
            .unwrap();
        assert!(!p1.matched);
        let (p2, _) = evaluate_watch_snapshot_core(&mut t_price, json_v2, &llm_cfg, &watcher_cfg, now, false)
            .await
            .unwrap();
        assert!(p2.matched);
        assert_eq!(p2.extracted_value.as_deref(), Some("289"));

        // 3. $.tag_name != v0.2.0 与 contains
        let v_neq = try_evaluate_watch_rule_locally("$.tag_name != v0.2.0", &[], json_v2, false, true).unwrap();
        assert!(v_neq.matched);
        let v_inc = try_evaluate_watch_rule_locally("$.data.items.0.status contains stock", &[], json_v2, false, true).unwrap();
        assert!(v_inc.matched);
    }
}
