use crate::models::clip_snippet;
use chrono::{DateTime, FixedOffset};
use regex::Regex;
use std::sync::OnceLock;

pub(crate) fn has_quota_refresh_context(text: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(
            r"(?i)(额度|配额|用量|上限|冷却|限额|当前用量|每周限额|小时限额|日限额|周限额|月限额|免费额度|免费次数|对话额度|对话次数|提问次数|生图次数|生成次数|请求次数|调用次数|积分刷新|点数刷新|体力恢复|能量恢复|次数恢复|次数重置|冷却中|冷却时间|距离下次|下次恢复|下次发放|限流|频率限制|速率限制|已用完|额度不足|次数已用完|配额已满|达到限制|超限|重置时间|刷新时间|恢复时间|quota|usage\s+limit|rate\s+limit|limit\s+resets?|hourly\s+limit|daily\s+limit|token\s+limit|credit\s+reset|credits?\s+reset|refills?\s+(?:in|at)|renews?\s+(?:in|at|on)|cooldown\s+(?:ends?|in)|wait\s+\d+\s*(?:h|hr|m|min)|come\s+back\s+(?:in|at)|reset\s+time|current\s+usage|weekly\s+limit|usage\s+cap|message\s+limit|limit\s+reached|resets?\s+(?:in|at)|refresh(?:es)?\s+(?:in|at)|try\s+again\s+in|available\s+again\s+(?:in|at))",
        )
        .unwrap()
    });
    re.is_match(text)
}

pub(crate) fn extract_quota_base_brand_and_label(
    text: &str,
    page_title: Option<&str>,
    url: Option<&str>,
) -> (String, String) {
    let url_lower = url.unwrap_or("").to_ascii_lowercase();
    let title_lower = page_title.unwrap_or("").to_ascii_lowercase();
    let text_lower = text.to_ascii_lowercase();
    let resolve_aistudio_or_gemini = || -> (String, String) {
        if title_lower.contains("gemini") || text_lower.contains("gemini") {
            ("gemini".to_string(), "Gemini".to_string())
        } else {
            ("aistudio".to_string(), "AI Studio".to_string())
        }
    };

    // 第一层：权威来源 URL 域名（防止侧边栏历史对话标题出现其他品牌词时串台）
    const URL_BRANDS: &[(&str, &str, &str)] = &[
        ("gemini.google.com", "gemini", "Gemini"),
        ("aistudio.google.com", "aistudio", "AI Studio"),
        ("claude.ai", "claude", "Claude"),
        ("chatgpt.com", "openai", "ChatGPT"),
        ("chat.openai.com", "openai", "OpenAI"),
        ("platform.openai.com", "openai", "OpenAI"),
        ("cursor.com", "cursor", "Cursor"),
        ("github.com/features/copilot", "copilot", "Copilot"),
        ("github.com/settings/copilot", "copilot", "Copilot"),
        ("chat.deepseek.com", "deepseek", "DeepSeek"),
        ("platform.deepseek.com", "deepseek", "DeepSeek"),
        ("kimi.moonshot.cn", "kimi", "Kimi"),
        ("kimi.ai", "kimi", "Kimi"),
        ("tongyi.aliyun.com", "qwen", "通义千问"),
        ("qianwen.aliyun.com", "qwen", "通义千问"),
        ("grok.com", "grok", "Grok"),
        ("x.com/i/grok", "grok", "Grok"),
        ("perplexity.ai", "perplexity", "Perplexity"),
        ("v0.dev", "v0", "v0"),
        ("v0.app", "v0", "v0"),
        ("bolt.new", "bolt", "Bolt"),
        ("augmentcode.com", "augment", "Augment"),
        ("poe.com", "poe", "Poe"),
        ("doubao.com", "doubao", "豆包"),
    ];
    for (needle, key, label) in URL_BRANDS {
        if url_lower.contains(needle) {
            if *key == "aistudio" {
                return resolve_aistudio_or_gemini();
            }
            return (key.to_string(), (*label).to_string());
        }
    }

    // 第二层：窗口 / 页面标题（先判桌面宿主客户端，再判网页或模型品牌）
    const CLIENT_HOSTS: &[(&str, &str, &str)] = &[
        ("antigravity", "antigravity", "Antigravity"),
        ("cursor", "cursor", "Cursor"),
        ("windsurf", "windsurf", "Windsurf"),
        ("trae", "trae", "Trae"),
        ("copilot", "copilot", "Copilot"),
    ];
    const MODEL_BRANDS: &[(&str, &str, &str)] = &[
        ("gemini", "gemini", "Gemini"),
        ("ai studio", "aistudio", "AI Studio"),
        ("aistudio", "aistudio", "AI Studio"),
        ("claude", "claude", "Claude"),
        ("chatgpt", "openai", "ChatGPT"),
        ("openai", "openai", "OpenAI"),
        ("deepseek", "deepseek", "DeepSeek"),
        ("kimi", "kimi", "Kimi"),
        ("通义", "qwen", "通义千问"),
        ("grok", "grok", "Grok"),
        ("perplexity", "perplexity", "Perplexity"),
        ("augment", "augment", "Augment"),
        ("豆包", "doubao", "豆包"),
    ];
    for (needle, key, label) in CLIENT_HOSTS {
        if title_lower.contains(needle) {
            return (key.to_string(), (*label).to_string());
        }
    }
    for (needle, key, label) in MODEL_BRANDS {
        if title_lower.contains(needle) {
            if *key == "aistudio" {
                return resolve_aistudio_or_gemini();
            }
            return (key.to_string(), (*label).to_string());
        }
    }
    if title_lower.contains("v0") {
        return ("v0".to_string(), "v0".to_string());
    }
    if title_lower.contains("bolt") {
        return ("bolt".to_string(), "Bolt".to_string());
    }
    if title_lower.contains("poe") {
        return ("poe".to_string(), "Poe".to_string());
    }

    // 第三层：正文识别（OCR 域名兜底 -> 桌面宿主客户端 -> Antigravity 多模型面板 -> 单模型品牌）
    for (needle, key, label) in URL_BRANDS {
        if text_lower.contains(needle) {
            if *key == "aistudio" {
                return resolve_aistudio_or_gemini();
            }
            return (key.to_string(), (*label).to_string());
        }
    }
    for (needle, key, label) in CLIENT_HOSTS {
        if text_lower.contains(needle) {
            return (key.to_string(), (*label).to_string());
        }
    }
    let has_antigravity_multi_model_panel = text_lower.contains("gemini")
        && text_lower.contains("claude")
        && (text_lower.contains("模型")
            || text_lower.contains("5小时限额")
            || text_lower.contains("每周限额")
            || text_lower.contains("orchestrator")
            || text_lower.contains("gpt-oss"));
    if has_antigravity_multi_model_panel {
        return ("antigravity".to_string(), "Antigravity".to_string());
    }

    for (needle, key, label) in MODEL_BRANDS {
        if text_lower.contains(needle) {
            if *key == "aistudio" {
                return resolve_aistudio_or_gemini();
            }
            return (key.to_string(), (*label).to_string());
        }
    }
    if text_lower.contains("v0.dev") || text_lower.contains("v0.app") {
        return ("v0".to_string(), "v0".to_string());
    }
    if text_lower.contains("bolt.new") {
        return ("bolt".to_string(), "Bolt".to_string());
    }
    if text_lower.contains("poe.com") {
        return ("poe".to_string(), "Poe".to_string());
    }
    (
        "generic_ai_quota".to_string(),
        "AI 用量额度刷新提醒".to_string(),
    )
}

pub(crate) fn extract_quota_brand_key_and_title(
    text: &str,
    page_title: Option<&str>,
    url: Option<&str>,
) -> (String, String) {
    let (key, label) = extract_quota_base_brand_and_label(text, page_title, url);
    if key == "generic_ai_quota" {
        (key, label)
    } else {
        (key, format!("{label} 额度刷新提醒"))
    }
}

pub(crate) fn apply_quota_subpool_identity(
    base_key: &str,
    base_label: &str,
    subpool: Option<(&str, &str)>,
) -> (String, String) {
    if base_key == "generic_ai_quota" {
        return (
            "generic_ai_quota".to_string(),
            "AI 用量额度刷新提醒".to_string(),
        );
    }
    if let Some((sub_k, sub_l)) = subpool {
        if matches!(sub_k, "video" | "image" | "research") {
            return (
                format!("{base_key}:{sub_k}"),
                format!("{base_label} {sub_l}额度刷新提醒"),
            );
        }
        let is_multi_model_host =
            matches!(base_key, "antigravity" | "cursor" | "windsurf" | "trae");
        if is_multi_model_host {
            return (
                format!("{base_key}:{sub_k}"),
                format!("{base_label} ({sub_l}) 额度刷新提醒"),
            );
        }
    }
    (base_key.to_string(), format!("{base_label} 额度刷新提醒"))
}

pub(super) fn detect_feature_quota_subpool(text: &str) -> Option<(&'static str, &'static str)> {
    let low = text.to_ascii_lowercase();
    let has_quota_word = low.contains("次数")
        || low.contains("额度")
        || low.contains("限额")
        || low.contains("用完")
        || low.contains("恢复")
        || low.contains("重置")
        || low.contains("limit")
        || low.contains("quota");
    if !has_quota_word {
        return None;
    }
    if low.contains("视频生成次数")
        || low.contains("视频生成额度")
        || low.contains("veo")
    {
        return Some(("video", "视频生成"));
    }
    if low.contains("生图次数")
        || low.contains("图片生成次数")
        || low.contains("图像生成次数")
        || low.contains("生图额度")
        || low.contains("imagen")
    {
        return Some(("image", "生图"));
    }
    if low.contains("deep research") {
        return Some(("research", "Deep Research"));
    }
    None
}

pub(super) fn is_ide_prose_discussion_line(line: &str) -> bool {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return false;
    }
    if trimmed.starts_with('·')
        || trimmed.starts_with('•')
        || trimmed.starts_with("- ")
        || trimmed.starts_with("* ")
        || trimmed.starts_with("> ")
        || trimmed.starts_with('#')
        || trimmed.starts_with("//")
    {
        return true;
    }
    let low = trimmed.to_ascii_lowercase();
    const PROSE_HINTS: &[&str] = &[
        "代码",
        "函数",
        "正则",
        "历史对话",
        "侧边栏",
        "误判",
        "优化方案",
        "单测",
        "assert",
        "quota_brand",
        "extract_quota",
        "passive_rules",
    ];
    if PROSE_HINTS.iter().any(|kw| low.contains(kw)) {
        return true;
    }
    let has_panel_card = low.contains("当前用量")
        || low.contains("5小时限额")
        || low.contains("每周限额")
        || low.contains("已用完")
        || low.contains("% 可用")
        || low.contains("已使用");
    trimmed.chars().count() >= 52 && !has_panel_card
}

pub(crate) fn extract_quota_remaining_pct(text: &str) -> Option<u8> {
    static RE_AVAIL: OnceLock<Regex> = OnceLock::new();
    static RE_USED_PREFIX: OnceLock<Regex> = OnceLock::new();
    static RE_USED_SUFFIX: OnceLock<Regex> = OnceLock::new();

    let re_avail = RE_AVAIL.get_or_init(|| {
        Regex::new(r"(?i)(?P<pct>\d{1,3})\s*%\s*(?:可用|剩余|available|left|remaining)").unwrap()
    });
    if let Some(cap) = re_avail.captures(text) {
        if let Some(v) = cap.name("pct").and_then(|m| m.as_str().parse::<u16>().ok()) {
            return Some(v.min(100) as u8);
        }
    }

    let re_used_pre = RE_USED_PREFIX.get_or_init(|| {
        Regex::new(r"(?i)(?:已使用|已用|使用率|used)\s*[:：]?\s*(?P<pct>\d{1,3})\s*%").unwrap()
    });
    if let Some(cap) = re_used_pre.captures(text) {
        if let Some(v) = cap.name("pct").and_then(|m| m.as_str().parse::<u16>().ok()) {
            return Some(100u8.saturating_sub(v.min(100) as u8));
        }
    }

    let re_used_suf = RE_USED_SUFFIX
        .get_or_init(|| Regex::new(r"(?i)(?P<pct>\d{1,3})\s*%\s*(?:已使用|已用|used)").unwrap());
    if let Some(cap) = re_used_suf.captures(text) {
        if let Some(v) = cap.name("pct").and_then(|m| m.as_str().parse::<u16>().ok()) {
            return Some(100u8.saturating_sub(v.min(100) as u8));
        }
    }
    None
}

fn detect_quota_subpool_heading(line: &str) -> Option<(&'static str, &'static str)> {
    let trimmed = line.trim();
    if trimmed.is_empty()
        || trimmed.chars().count() > 36
        || trimmed.contains('%')
        || trimmed.contains(':')
        || trimmed.contains('：')
        || trimmed.contains("重置")
        || trimmed.contains("刷新")
        || trimmed.to_ascii_lowercase().contains("reset")
    {
        return None;
    }
    let low = trimmed.to_ascii_lowercase();
    let has_model_word = low.contains("模型") || low.contains("model");
    if low.contains("claude") && (low.contains("gpt") || has_model_word) {
        if low.contains("gpt") {
            return Some(("claude", "Claude/GPT"));
        }
        return Some(("claude", "Claude"));
    }
    if low.contains("gemini") && has_model_word {
        return Some(("gemini", "Gemini"));
    }
    if low.contains("gpt") && has_model_word {
        return Some(("gpt", "GPT"));
    }
    None
}


#[derive(Debug, Clone)]
pub(super) struct QuotaCandidate {
    pub(super) reset_dt: DateTime<FixedOffset>,
    pub(super) desc: String,
    pub(super) snippet: String,
    pub(super) remaining_pct: Option<u8>,
    pub(super) is_weekly: bool,
    pub(super) subpool: Option<(&'static str, &'static str)>,
}

fn is_weekly_quota_line(line: &str) -> bool {
    let low = line.to_ascii_lowercase();
    low.contains("每周限额") || low.contains("周限额") || low.contains("weekly")
}

/// 扫描各模型子池与额度条目：支持耗尽优先（0% 可用 > 充裕池）、刚重置静默（>=90% 可用）与多子池独立拆分
pub(super) fn extract_quota_candidates(
    lines: &[&str],
    fallback_combined: &str,
    is_multi_model_host: bool,
    now: DateTime<FixedOffset>,
) -> Vec<QuotaCandidate> {
    let mut raw: Vec<QuotaCandidate> = Vec::new();
    let mut current_subpool: Option<(&'static str, &'static str)> = None;
    let mut saw_explicit_pct = false;

    for i in 0..lines.len() {
        let cur = lines[i].trim();
        if cur.is_empty() || crate::sensors::ocr::is_ocr_icon_garbage_line(cur) {
            continue;
        }
        if is_multi_model_host && is_ide_prose_discussion_line(cur) {
            continue;
        }
        if extract_quota_remaining_pct(cur).is_some() {
            saw_explicit_pct = true;
        }
        if is_multi_model_host {
            if let Some(sp) = detect_quota_subpool_heading(cur) {
                current_subpool = Some(sp);
                continue;
            }
        }

        let prev_clean = if i > 0 {
            let prev = lines[i - 1].trim();
            if !prev.is_empty()
                && !crate::sensors::ocr::is_ocr_icon_garbage_line(prev)
                && !crate::sensors::clipboard::is_ui_chrome_or_metadata_line(prev)
                && !(is_multi_model_host && is_ide_prose_discussion_line(prev))
                && detect_quota_subpool_heading(prev).is_none()
                && super::datetime::extract_quota_refresh_datetime(prev, now).is_none()
            {
                Some(prev)
            } else {
                None
            }
        } else {
            None
        };

        let next_clean = if i + 1 < lines.len() {
            let next = lines[i + 1].trim();
            if !next.is_empty()
                && !crate::sensors::ocr::is_ocr_icon_garbage_line(next)
                && !crate::sensors::clipboard::is_ui_chrome_or_metadata_line(next)
                && !(is_multi_model_host && is_ide_prose_discussion_line(next))
                && detect_quota_subpool_heading(next).is_none()
                && super::datetime::extract_quota_refresh_datetime(next, now).is_none()
            {
                Some(next)
            } else {
                None
            }
        } else {
            None
        };

        if let Some((dt, desc)) = super::datetime::extract_quota_refresh_datetime(cur, now) {
            let rem = extract_quota_remaining_pct(cur)
                .or_else(|| prev_clean.and_then(extract_quota_remaining_pct))
                .or_else(|| next_clean.and_then(extract_quota_remaining_pct));
            if rem.is_some() {
                saw_explicit_pct = true;
            }
            let is_weekly = is_weekly_quota_line(cur)
                || prev_clean.is_some_and(is_weekly_quota_line)
                || next_clean.is_some_and(is_weekly_quota_line);
            let mut snippet = if let Some(prev) = prev_clean {
                if has_quota_refresh_context(prev) && prev.chars().count() <= 48 {
                    format!("{prev}\n{cur}")
                } else {
                    cur.to_string()
                }
            } else {
                cur.to_string()
            };
            let cand_subpool = if is_multi_model_host {
                if let Some((_, sub_lbl)) = current_subpool {
                    if !snippet
                        .to_ascii_lowercase()
                        .contains(&sub_lbl.to_ascii_lowercase())
                        && !snippet.to_ascii_lowercase().contains("claude")
                        && !snippet.to_ascii_lowercase().contains("gemini")
                    {
                        snippet = format!("{sub_lbl}\n{snippet}");
                    }
                }
                current_subpool
            } else {
                detect_feature_quota_subpool(cur)
                    .or_else(|| prev_clean.and_then(detect_feature_quota_subpool))
                    .or_else(|| detect_feature_quota_subpool(&snippet))
            };
            raw.push(QuotaCandidate {
                reset_dt: dt,
                desc,
                snippet: clip_snippet(&snippet, 160).unwrap_or(snippet),
                remaining_pct: rem,
                is_weekly,
                subpool: cand_subpool,
            });
            continue;
        }

        if let Some(next) = next_clean {
            let pair = format!("{cur}\n{next}");
            if let Some((dt, desc)) = super::datetime::extract_quota_refresh_datetime(&pair, now) {
                let rem = extract_quota_remaining_pct(cur)
                    .or_else(|| extract_quota_remaining_pct(next));
                if rem.is_some() {
                    saw_explicit_pct = true;
                }
                let is_weekly = is_weekly_quota_line(cur) || is_weekly_quota_line(next);
                let mut snippet = pair;
                let cand_subpool = if is_multi_model_host {
                    if let Some((_, sub_lbl)) = current_subpool {
                        if !snippet
                            .to_ascii_lowercase()
                            .contains(&sub_lbl.to_ascii_lowercase())
                            && !snippet.to_ascii_lowercase().contains("claude")
                            && !snippet.to_ascii_lowercase().contains("gemini")
                        {
                            snippet = format!("{sub_lbl}\n{snippet}");
                        }
                    }
                    current_subpool
                } else {
                    detect_feature_quota_subpool(&snippet)
                };
                raw.push(QuotaCandidate {
                    reset_dt: dt,
                    desc,
                    snippet: clip_snippet(&snippet, 160).unwrap_or(snippet),
                    remaining_pct: rem,
                    is_weekly,
                    subpool: cand_subpool,
                });
            }
        }
    }

    if raw.is_empty() && !saw_explicit_pct {
        let non_prose_fallback: String;
        let fallback_src = if is_multi_model_host {
            non_prose_fallback = lines
                .iter()
                .copied()
                .filter(|l| !is_ide_prose_discussion_line(l))
                .collect::<Vec<_>>()
                .join("\n");
            non_prose_fallback.as_str()
        } else {
            fallback_combined
        };
        if !fallback_src.trim().is_empty() {
            if let Some((dt, desc)) = super::datetime::extract_quota_refresh_datetime(fallback_src, now) {
                let salient_line = lines
                    .iter()
                    .copied()
                    .find(|l| {
                        !(is_multi_model_host && is_ide_prose_discussion_line(l))
                            && has_quota_refresh_context(l)
                    })
                    .or_else(|| lines.last().copied())
                    .unwrap_or(fallback_src);
                let clipped = clip_snippet(salient_line, 160)
                    .unwrap_or_else(|| salient_line.chars().take(160).collect());
                let cand_subpool = if is_multi_model_host {
                    None
                } else {
                    detect_feature_quota_subpool(fallback_src)
                };
                raw.push(QuotaCandidate {
                    reset_dt: dt,
                    desc,
                    snippet: clipped,
                    remaining_pct: None,
                    is_weekly: is_weekly_quota_line(salient_line),
                    subpool: cand_subpool,
                });
            }
        }
    }

    // 过滤健康/刚重置的额度池：
    // - 任意额度剩余 >= 90%（如 已使用 0% / 100% 可用）免打扰
    // - 周额度剩余 >= 50%（如 每周限额 已使用 14% / 67% 可用）免打扰
    let kept: Vec<QuotaCandidate> = raw
        .into_iter()
        .filter(|c| match c.remaining_pct {
            Some(rem) if rem >= 90 => false,
            Some(rem) if c.is_weekly && rem >= 50 => false,
            _ => true,
        })
        .collect();

    if kept.is_empty() {
        return Vec::new();
    }

    let priority_key = |c: &QuotaCandidate| -> (u8, DateTime<FixedOffset>) {
        let tier = if c.remaining_pct.is_some_and(|r| r <= 20) {
            0u8
        } else {
            1u8
        };
        (tier, c.reset_dt)
    };

    let has_distinct_subpools = kept.iter().filter_map(|c| c.subpool.map(|(k, _)| k)).any(|k| {
        kept.iter()
            .filter_map(|c| c.subpool.map(|(k2, _)| k2))
            .any(|k2| k2 != k)
            || kept.iter().any(|c| c.subpool.is_none())
    });

    if is_multi_model_host || has_distinct_subpools {
        let mut by_subpool: Vec<(Option<&'static str>, QuotaCandidate)> = Vec::new();
        for cand in kept {
            let sp_key = cand.subpool.map(|(k, _)| k);
            if let Some((_, existing)) = by_subpool.iter_mut().find(|(k, _)| *k == sp_key) {
                if priority_key(&cand) < priority_key(existing) {
                    *existing = cand;
                }
            } else {
                by_subpool.push((sp_key, cand));
            }
        }
        let mut pool_winners: Vec<QuotaCandidate> =
            by_subpool.into_iter().map(|(_, c)| c).collect();
        if is_multi_model_host {
            let has_urgent = pool_winners
                .iter()
                .any(|c| c.remaining_pct.is_some_and(|r| r <= 20));
            if has_urgent {
                pool_winners.retain(|c| c.remaining_pct.is_some_and(|r| r <= 20));
                pool_winners.sort_by_key(|c| c.reset_dt);
                return pool_winners;
            }
            pool_winners.sort_by_key(priority_key);
            return pool_winners.into_iter().take(1).collect();
        }
        pool_winners.sort_by_key(priority_key);
        return pool_winners;
    }

    let best = kept.into_iter().min_by_key(priority_key);
    best.into_iter().collect()
}

