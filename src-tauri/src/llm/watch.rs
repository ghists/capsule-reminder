use crate::config::LlmConfig;
use chrono::{DateTime, FixedOffset};
use serde::{Deserialize, Serialize};

/// V2-M2 条件探针 Stage 2 LLM 判定结果
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct WatchLlmVerdict {
    pub matched: bool,
    pub confidence: f64,
    pub summary: String,
    pub extracted_value: Option<String>,
}

/// V2-M2：结合抓取摘要判定页面/输出是否满足用户监控条件
pub async fn evaluate_watch_condition(
    config: &LlmConfig,
    task_title: &str,
    rule: &str,
    keywords: &[String],
    content: &str,
    now: DateTime<FixedOffset>,
) -> Result<WatchLlmVerdict, String> {
    let clipped: String = content.trim().chars().take(3000).collect();
    let sys = format!(
        "你是严格的条件监控判定器，只输出纯JSON。当前时间:{}\n\
        格式:{{\"matched\":false,\"confidence\":0.9,\"summary\":\"一句话客观摘要(<=50字)\",\"extracted_value\":null}}\n\
        仅当采集内容明确满足触发规则时设matched=true，否则设matched=false。confidence范围0.0-1.0。",
        now.to_rfc3339()
    );
    let user_msg = format!(
        "监控主题:{task_title}\n触发规则:{rule}\n参考关键词:{}\n当前采集内容:\n{clipped}",
        keywords.join(", ")
    );

    let raw = super::client::request_llm_text(config, &sys, &user_msg, 220).await?;
    let json_text = super::compile::extract_json_object(&raw)?;
    let mut verdict: WatchLlmVerdict =
        serde_json::from_str(&json_text).map_err(|e| format!("解析条件判定 JSON 失败: {e}"))?;

    if !verdict.confidence.is_finite() {
        verdict.confidence = 0.0;
    } else {
        verdict.confidence = verdict.confidence.clamp(0.0, 1.0);
    }
    verdict.summary = verdict.summary.trim().to_string();
    if verdict.summary.is_empty() {
        verdict.summary = if verdict.matched {
            "条件已达标".to_string()
        } else {
            "暂未达标".to_string()
        };
    }
    Ok(verdict)
}

