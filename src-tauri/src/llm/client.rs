use crate::config::LlmConfig;
use serde_json::{json, Value};
use std::time::Duration;

fn is_local_endpoint(base_url: &str) -> bool {
    let lower = base_url.to_ascii_lowercase();
    lower.contains("127.0.0.1") || lower.contains("localhost") || lower.contains("[::1]")
}

fn extract_message_content(payload: &Value) -> Result<String, String> {
    let content = &payload["choices"][0]["message"]["content"];
    if let Some(s) = content.as_str() {
        return Ok(s.to_string());
    }
    if let Some(arr) = content.as_array() {
        let joined: String = arr
            .iter()
            .filter_map(|item| item.get("text").and_then(|v| v.as_str()))
            .collect::<Vec<_>>()
            .join("");
        if !joined.is_empty() {
            return Ok(joined);
        }
    }
    Err("大模型响应缺少 choices[0].message.content 内容".to_string())
}

fn build_http_client(timeout_secs: u64) -> Result<reqwest::Client, String> {
    let mut headers = reqwest::header::HeaderMap::new();
    headers.insert(
        reqwest::header::ACCEPT,
        reqwest::header::HeaderValue::from_static("application/json"),
    );

    reqwest::Client::builder()
        .user_agent("CapsuleReminder/0.1.0")
        .default_headers(headers)
        .timeout(Duration::from_secs(timeout_secs))
        .build()
        .map_err(|e| format!("初始化 HTTP 客户端失败: {e}"))
}

fn format_reqwest_error(prefix: &str, err: &reqwest::Error) -> String {
    use std::error::Error as _;
    let mut parts = vec![err.to_string()];
    let mut cur = err.source();
    while let Some(src) = cur {
        parts.push(src.to_string());
        cur = src.source();
    }
    format!("{prefix}: {}", parts.join(" -> "))
}

async fn post_chat_completion(
    client: &reqwest::Client,
    endpoint: &str,
    api_key: &str,
    body: &Value,
) -> Result<(reqwest::StatusCode, String), String> {
    let mut req = client.post(endpoint).json(body);
    if !api_key.trim().is_empty() {
        req = req.bearer_auth(api_key.trim());
    }
    let resp = req
        .send()
        .await
        .map_err(|e| format_reqwest_error("请求大模型接口失败", &e))?;
    let status = resp.status();
    let text = resp
        .text()
        .await
        .map_err(|e| format_reqwest_error("读取大模型响应失败", &e))?;
    Ok((status, text))
}

/// 共用 OpenAI 兼容对话请求封装（带 response_format / max_tokens 降级重试）
pub(super) async fn request_llm_text(
    config: &LlmConfig,
    system_prompt: &str,
    user_prompt: &str,
    max_tokens: u32,
) -> Result<String, String> {
    let base_url = config.base_url.trim().trim_end_matches('/');
    if base_url.is_empty() {
        return Err("LLM Base URL 未配置，请通过 /settings 设置".to_string());
    }

    if config.api_key.trim().is_empty() && !is_local_endpoint(base_url) {
        return Err("尚未配置 LLM API Key，请输入 /settings 完成配置后再试".to_string());
    }

    let endpoint = if base_url.ends_with("/chat/completions") {
        base_url.to_string()
    } else {
        format!("{base_url}/chat/completions")
    };

    let client = build_http_client(config.timeout_secs.max(3))?;
    let mut body = json!({
        "model": config.model,
        "temperature": 0.1,
        "max_tokens": max_tokens,
        "response_format": { "type": "json_object" },
        "messages": [
            { "role": "system", "content": system_prompt },
            { "role": "user", "content": user_prompt }
        ]
    });

    let (mut status, mut resp_text) =
        post_chat_completion(&client, &endpoint, &config.api_key, &body).await?;

    for _ in 0..2 {
        if status.as_u16() != 400 && status.as_u16() != 422 {
            break;
        }
        let lower_err = resp_text.to_ascii_lowercase();
        let mut removed = false;
        if let Some(obj) = body.as_object_mut() {
            if lower_err.contains("response_format") && obj.remove("response_format").is_some() {
                removed = true;
            }
            if lower_err.contains("max_tokens") && obj.remove("max_tokens").is_some() {
                removed = true;
            }
        }
        if !removed {
            break;
        }
        (status, resp_text) =
            post_chat_completion(&client, &endpoint, &config.api_key, &body).await?;
    }

    if !status.is_success() {
        let brief: String = resp_text.chars().take(240).collect();
        return Err(format!("大模型返回错误 ({status}): {brief}"));
    }

    let json_resp: Value = serde_json::from_str(&resp_text)
        .map_err(|e| format!("解析大模型接口 JSON 失败: {e}"))?;
    extract_message_content(&json_resp)
}

/// 判断当前大模型配置是否完整可用（无密钥且非本地端点时返回 false，自动切入 0 Token 本地引擎）
pub fn has_usable_llm_config(config: &LlmConfig) -> bool {
    let base = config.base_url.trim();
    !base.is_empty() && (!config.api_key.trim().is_empty() || is_local_endpoint(base))
}

/// 探测大模型接口连通性与鉴权状态（用于设置页「测试连接」）
pub async fn test_llm_connection(config: &LlmConfig) -> Result<String, String> {
    let base_url = config.base_url.trim().trim_end_matches('/');
    if base_url.is_empty() {
        return Err("请先填写 LLM Base URL".to_string());
    }

    if config.api_key.trim().is_empty() && !is_local_endpoint(base_url) {
        return Err("请先填写 LLM API Key（本地 Ollama/LM Studio 可留空）".to_string());
    }

    let root_url = base_url
        .strip_suffix("/chat/completions")
        .unwrap_or(base_url)
        .trim_end_matches('/');
    let models_url = format!("{root_url}/models");
    let chat_url = format!("{root_url}/chat/completions");

    let client = build_http_client(config.timeout_secs.clamp(3, 15))?;

    let started = std::time::Instant::now();
    let mut models_req = client.get(&models_url);
    if !config.api_key.trim().is_empty() {
        models_req = models_req.bearer_auth(config.api_key.trim());
    }

    let resp = models_req
        .send()
        .await
        .map_err(|e| format_reqwest_error("连接接口失败", &e))?;
    let status = resp.status();

    if status.is_success() {
        return Ok(format!("连接成功（耗时 {} ms）", started.elapsed().as_millis()));
    }

    if status.as_u16() == 401 || status.as_u16() == 403 {
        return Err(format!("认证失败 ({status})：请检查 API Key 是否正确"));
    }

    // 部分 OpenAI 兼容网关未暴露 GET /models，回退探测最小对话请求
    if status.as_u16() == 404 || status.as_u16() == 405 {
        let probe_body = json!({
            "model": config.model.trim(),
            "max_tokens": 1,
            "messages": [{ "role": "user", "content": "ping" }]
        });
        let (chat_status, chat_text) =
            post_chat_completion(&client, &chat_url, &config.api_key, &probe_body).await?;
        if chat_status.is_success() {
            return Ok(format!(
                "连接成功（耗时 {} ms）",
                started.elapsed().as_millis()
            ));
        }
        if chat_status.as_u16() == 401 || chat_status.as_u16() == 403 {
            return Err(format!("认证失败 ({chat_status})：请检查 API Key 是否正确"));
        }
        let brief: String = chat_text.chars().take(180).collect();
        return Err(format!("接口返回错误 ({chat_status}): {brief}"));
    }

    let err_text = resp.text().await.unwrap_or_default();
    let brief: String = err_text.chars().take(180).collect();
    Err(format!("接口返回错误 ({status}): {brief}"))
}

fn push_model_id(out: &mut Vec<String>, raw: &str) {
    let trimmed = raw.trim();
    let normalized = trimmed.strip_prefix("models/").unwrap_or(trimmed).trim();
    if !normalized.is_empty() {
        out.push(normalized.to_string());
    }
}

fn collect_models_from_array(arr: &[Value], out: &mut Vec<String>) {
    for item in arr {
        if let Some(s) = item.as_str() {
            push_model_id(out, s);
        } else if let Some(id) = item.get("id").and_then(|v| v.as_str()) {
            push_model_id(out, id);
        } else if let Some(name) = item.get("name").and_then(|v| v.as_str()) {
            push_model_id(out, name);
        }
    }
}

/// 兼容 OpenAI / Gemini / Ollama / 数组等多种服务商 /models 响应格式，去重并排序
pub fn parse_models_response(payload: &Value) -> Vec<String> {
    let mut models = Vec::new();

    if let Some(arr) = payload.get("data").and_then(|v| v.as_array()) {
        collect_models_from_array(arr, &mut models);
    }
    if let Some(arr) = payload.get("models").and_then(|v| v.as_array()) {
        collect_models_from_array(arr, &mut models);
    }
    if let Some(arr) = payload.as_array() {
        collect_models_from_array(arr, &mut models);
    }

    models.sort();
    models.dedup();
    models
}

/// 一键拉取当前服务商可用模型列表（兼容 OpenAI /models 与本地 Ollama /api/tags）
pub async fn fetch_llm_models(config: &LlmConfig) -> Result<Vec<String>, String> {
    let base_url = config.base_url.trim().trim_end_matches('/');
    if base_url.is_empty() {
        return Err("请先填写 LLM Base URL".to_string());
    }

    if config.api_key.trim().is_empty() && !is_local_endpoint(base_url) {
        return Err("请先填写 API Key 再拉取模型列表（本地 Ollama/LM Studio 可留空）".to_string());
    }

    let root_url = base_url
        .strip_suffix("/chat/completions")
        .unwrap_or(base_url)
        .trim_end_matches('/');
    let models_url = format!("{root_url}/models");

    let client = build_http_client(config.timeout_secs.clamp(3, 20))?;

    let mut req = client.get(&models_url);
    if !config.api_key.trim().is_empty() {
        req = req.bearer_auth(config.api_key.trim());
    }

    let resp = req
        .send()
        .await
        .map_err(|e| format_reqwest_error("拉取模型列表失败", &e))?;
    let mut status = resp.status();
    let mut body_text = resp
        .text()
        .await
        .map_err(|e| format_reqwest_error("读取模型列表响应失败", &e))?;

    // 本地 Ollama 旧版或未开 /v1/models 时自动回退到 /api/tags
    if status.as_u16() == 404 && is_local_endpoint(root_url) {
        if let Some(host_root) = root_url.strip_suffix("/v1") {
            let tags_url = format!("{}/api/tags", host_root.trim_end_matches('/'));
            if let Ok(tags_resp) = client.get(&tags_url).send().await {
                if tags_resp.status().is_success() {
                    status = tags_resp.status();
                    body_text = tags_resp.text().await.unwrap_or_default();
                }
            }
        }
    }

    if status.as_u16() == 401 || status.as_u16() == 403 {
        return Err(format!("认证失败 ({status})：请检查 API Key 是否正确"));
    }

    if !status.is_success() {
        let brief: String = body_text.chars().take(180).collect();
        return Err(format!("拉取模型失败 ({status}): {brief}"));
    }

    let json_val: Value = serde_json::from_str(&body_text)
        .map_err(|e| format!("解析模型列表 JSON 失败: {e}"))?;
    let models = parse_models_response(&json_val);
    if models.is_empty() {
        return Err("接口连通成功，但该令牌未返回可用模型（data 为空），请检查服务商后台令牌模型权限/分组，或手动填写模型名称".to_string());
    }
    Ok(models)
}

