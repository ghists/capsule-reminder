use super::quota::has_quota_refresh_context;
use super::text_filters::{has_watch_only_intent, is_llm_code_like_line};
use crate::models::{clip_snippet, source_display_label, TaskProvenance, TaskSource};
use chrono::{DateTime, FixedOffset};
use regex::Regex;
use std::sync::OnceLock;

/// 构建统一的全链路提醒溯源详情
pub fn build_provenance(
    source: TaskSource,
    app_or_window: Option<&str>,
    url: Option<&str>,
    snippet: &str,
    rule_reason: &str,
    now: DateTime<FixedOffset>,
) -> TaskProvenance {
    TaskProvenance {
        captured_at: Some(now),
        source_label: source_display_label(source).to_string(),
        app_or_window: app_or_window
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        source_url: url
            .map(crate::models::sanitize_tracking_url)
            .filter(|s| !s.is_empty()),
        matched_snippet: clip_snippet(snippet, 180),
        rule_reason: Some(rule_reason.trim().to_string()).filter(|s| !s.is_empty()),
    }
}


/// 超长 OCR 文本显著行摘要：保留额度/时间/待办/活动命中行及其上下文邻行和末尾最新行，防止侧栏噪音挤占正文
pub(crate) fn extract_salient_snippet(raw_text: &str, max_chars: usize) -> String {
    let trimmed = raw_text.trim();
    if trimmed.chars().count() <= max_chars {
        return trimmed.to_string();
    }

    static RE_SALIENT_LINE: OnceLock<Regex> = OnceLock::new();
    let re_line = RE_SALIENT_LINE.get_or_init(|| {
        Regex::new(r"(?i)(重置|刷新|恢复|限额|用量|额度|配额|开售|预售|抢购|秒杀|优惠|福利|签到|打卡|开会|会议|评审|提交|截止|核对|交作业|等下|待会|稍后|ddl|reset|refresh|quota|limit|\d{1,2}\s*[:：]\s*\d{2}|\d{1,2}\s*月\s*\d{1,2})").unwrap()
    });

    let lines: Vec<&str> = trimmed
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    if lines.is_empty() {
        return trimmed.chars().take(max_chars).collect();
    }

    let mut keep = vec![false; lines.len()];
    for (idx, line) in lines.iter().enumerate() {
        if has_quota_refresh_context(line) || re_line.is_match(line) {
            if let Some(prev) = idx.checked_sub(1) {
                keep[prev] = true;
            }
            keep[idx] = true;
            if idx + 1 < lines.len() {
                keep[idx + 1] = true;
            }
        }
    }
    let tail_start = lines.len().saturating_sub(8);
    for flag in &mut keep[tail_start..] {
        *flag = true;
    }

    let mut out = String::new();
    for (idx, line) in lines.iter().enumerate() {
        if !keep[idx] {
            continue;
        }
        if !out.is_empty() {
            out.push('\n');
        }
        if out.chars().count() + line.chars().count() >= max_chars {
            let remain = max_chars.saturating_sub(out.chars().count());
            if remain > 0 {
                out.extend(line.chars().take(remain));
            }
            break;
        }
        out.push_str(line);
    }

    if out.trim().is_empty() {
        trimmed.chars().take(max_chars).collect()
    } else {
        out
    }
}



/// 精准提取 Watch 监控触发命中的正文物料/价格句，跳过 UI 导航栏与图标噪点
pub(crate) fn extract_watch_matched_snippet(lines: &[&str], extra_keywords: &[String]) -> String {
    static RE_PRICE: OnceLock<Regex> = OnceLock::new();
    let re_price = RE_PRICE.get_or_init(|| Regex::new(r"(?i)(?:¥|￥|\d+(?:\.\d+)?\s*元)").unwrap());

    for (idx, line) in lines.iter().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty()
            || crate::sensors::clipboard::is_ui_chrome_or_metadata_line(trimmed)
            || crate::sensors::ocr::is_ocr_icon_garbage_line(trimmed)
        {
            continue;
        }
        if has_watch_only_intent(trimmed, None, extra_keywords) || re_price.is_match(trimmed) {
            let combined = if idx > 0
                && !crate::sensors::clipboard::is_ui_chrome_or_metadata_line(lines[idx - 1])
                && !crate::sensors::ocr::is_ocr_icon_garbage_line(lines[idx - 1])
                && lines[idx - 1].chars().count() <= 48
            {
                format!("{} {}", lines[idx - 1].trim(), trimmed)
            } else if idx + 1 < lines.len()
                && !crate::sensors::clipboard::is_ui_chrome_or_metadata_line(lines[idx + 1])
                && !crate::sensors::ocr::is_ocr_icon_garbage_line(lines[idx + 1])
                && lines[idx + 1].chars().count() <= 48
            {
                format!("{trimmed} {}", lines[idx + 1].trim())
            } else {
                trimmed.to_string()
            };
            return clip_snippet(&combined, 160).unwrap_or(combined);
        }
    }

    let fallback: String = lines
        .iter()
        .copied()
        .map(str::trim)
        .filter(|l| {
            !l.is_empty()
                && !crate::sensors::clipboard::is_ui_chrome_or_metadata_line(l)
                && !crate::sensors::ocr::is_ocr_icon_garbage_line(l)
        })
        .take(2)
        .collect::<Vec<_>>()
        .join(" ");
    clip_snippet(&fallback, 160).unwrap_or(fallback)
}

/// 为 LLM 分流路径从全文中挑选与触发标题/依据/关键时间最贴合的 1~2 行原文作为溯源摘录
pub(crate) fn pick_best_provenance_snippet(raw_text: &str, title: &str, reason: &str) -> String {
    static RE_TIME_OR_SIGNAL: OnceLock<Regex> = OnceLock::new();
    let re_sig = RE_TIME_OR_SIGNAL.get_or_init(|| {
        Regex::new(r"(?i)(?:\d{1,2}\s*[:：]\s*\d{2}|\d{1,2}\s*月\s*\d{1,2}|重置|刷新|恢复|限额|额度|开售|预售|抢购|降价|开会|评审)").unwrap()
    });

    let valid_lines: Vec<&str> = raw_text
        .lines()
        .map(str::trim)
        .filter(|l| {
            !l.is_empty()
                && !is_llm_code_like_line(l)
                && !crate::sensors::clipboard::is_ui_chrome_or_metadata_line(l)
                && !crate::sensors::ocr::is_ocr_icon_garbage_line(l)
        })
        .collect();
    if valid_lines.is_empty() {
        return clip_snippet(raw_text, 160).unwrap_or_default();
    }

    let hint = format!("{title} {reason}");
    let hint_chars: Vec<char> = hint.chars().filter(|c| !c.is_whitespace()).collect();
    let mut best_idx = 0usize;
    let mut best_score = 0i32;

    for (idx, line) in valid_lines.iter().enumerate() {
        let mut score = 0i32;
        if has_quota_refresh_context(line) || re_sig.is_match(line) {
            score += 6;
        }
        if has_watch_only_intent(line, None, &[]) {
            score += 5;
        }
        for w in hint_chars.windows(2) {
            let bg: String = w.iter().collect();
            if line.contains(&bg) {
                score += 2;
            }
        }
        if score > best_score {
            best_score = score;
            best_idx = idx;
        }
    }

    let picked = valid_lines[best_idx];
    let out = if best_idx > 0 && valid_lines[best_idx - 1].chars().count() <= 40 && picked.chars().count() < 100 {
        format!("{} {}", valid_lines[best_idx - 1], picked)
    } else {
        picked.to_string()
    };
    clip_snippet(&out, 160).unwrap_or(out)
}

