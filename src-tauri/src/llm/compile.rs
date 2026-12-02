use crate::config::LlmConfig;
use crate::models::{
    validate_and_prepare_task, Action, HolidayMode, MissedPolicy, Schedule, ScheduleType, Task,
    source_display_label, ParsedTaskPreview, TaskProvenance, TaskSource, TaskState, TaskStatus,
};
use chrono::{DateTime, Datelike, FixedOffset, Weekday};
use serde::Deserialize;

fn weekday_zh(wd: Weekday) -> &'static str {
    match wd {
        Weekday::Mon => "星期一",
        Weekday::Tue => "星期二",
        Weekday::Wed => "星期三",
        Weekday::Thu => "星期四",
        Weekday::Fri => "星期五",
        Weekday::Sat => "星期六",
        Weekday::Sun => "星期日",
    }
}

/// 构造高信息密度 System Prompt（压缩冗余文本以大幅降低单次 Input Token 消耗）
pub fn build_system_prompt(now: DateTime<FixedOffset>) -> String {
    let now_iso = now.to_rfc3339();
    let tz = now.offset().to_string();
    let wd = weekday_zh(now.weekday());

    format!(
        "只输出纯JSON。时间:{now_iso}({wd},{tz})\n\
        格式:{{\"title\":\"\",\"schedule\":{{\"type\":\"once|cron\",\"expr\":\"5位Cron(0/7日)|null\",\"run_at\":\"ISO8601含{tz}|null\",\"missed_policy\":\"skip|catch_up_once\"}},\"actions\":[...]}}\n\
        actions:{{\"type\":\"notify\",\"message\":\"\"}}|{{\"type\":\"open\",\"target\":\"URL/路径/软件名勿加应用\"}}|{{\"type\":\"launch\",\"target\":\"\",\"args\":[]}}"
    )
}

/// 剥离推理标签、Markdown 围栏并提取最外层合法 JSON 对象文本
pub fn extract_json_object(raw: &str) -> Result<String, String> {
    let mut text = raw.trim().to_string();

    // 1. 剥离 <think>...</think>
    loop {
        let lower = text.to_ascii_lowercase();
        let Some(start) = lower.find("<think>") else {
            break;
        };
        if let Some(rel_end) = lower[start..].find("</think>") {
            let end = start + rel_end + "</think>".len();
            text = format!("{}{}", &text[..start], &text[end..]);
        } else {
            text = text[..start].to_string();
            break;
        }
    }

    let trimmed = text.trim();
    // 2. 剥离 ```json ... ``` 围栏
    let unfenced = if trimmed.starts_with("```") {
        let after_first = trimmed
            .find('\n')
            .map(|idx| &trimmed[idx + 1..])
            .unwrap_or(trimmed);
        if let Some(end_fence) = after_first.rfind("```") {
            after_first[..end_fence].trim()
        } else {
            after_first.trim()
        }
    } else {
        trimmed
    };

    // 3. 精准扫描配对大括号提取 JSON 对象
    let mut in_string = false;
    let mut escaped = false;
    let mut depth = 0usize;
    let mut obj_start = None;

    for (idx, ch) in unfenced.char_indices() {
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }

        match ch {
            '"' => in_string = true,
            '{' => {
                if depth == 0 {
                    obj_start = Some(idx);
                }
                depth += 1;
            }
            '}' => {
                if depth > 0 {
                    depth -= 1;
                    if depth == 0 {
                        if let Some(s) = obj_start {
                            return Ok(unfenced[s..=idx].to_string());
                        }
                    }
                }
            }
            _ => {}
        }
    }

    Err("模型响应中未找到完整的 JSON 对象".to_string())
}

#[derive(Debug, Deserialize)]
struct DraftTask {
    #[serde(default)]
    id: String,
    title: String,
    #[serde(default = "draft_true")]
    enabled: bool,
    schedule: DraftSchedule,
    actions: Vec<Action>,
    #[serde(default)]
    state: TaskState,
}

#[derive(Debug, Deserialize)]
struct DraftSchedule {
    #[serde(rename = "type")]
    schedule_type: ScheduleType,
    #[serde(default)]
    expr: Option<String>,
    #[serde(default)]
    run_at: Option<DateTime<FixedOffset>>,
    #[serde(default = "draft_timezone")]
    timezone: String,
    #[serde(default)]
    missed_policy: MissedPolicy,
    #[serde(default)]
    holiday_mode: HolidayMode,
}

fn draft_true() -> bool {
    true
}

fn draft_timezone() -> String {
    "local".to_string()
}

pub(super) fn build_task_summary(task: &Task) -> String {
    let sched_desc = match task.schedule.schedule_type {
        ScheduleType::Once => "单次任务".to_string(),
        ScheduleType::Cron => format!(
            "循环 ({})",
            task.schedule.expr.as_deref().unwrap_or("")
        ),
        ScheduleType::Interval => format!(
            "每 {} 分钟间隔循环",
            task.schedule.interval_minutes.unwrap_or(60)
        ),
        ScheduleType::Watch => format!(
            "每 {}h 静默条件监听",
            task.schedule.check_interval_hours.unwrap_or(12)
        ),
    };
    let action_desc: Vec<&'static str> = task
        .actions
        .iter()
        .map(|a| match a {
            Action::Notify { .. } => "提醒",
            Action::Open { .. } => "打开",
            Action::Launch { .. } => "拉起命令",
        })
        .collect();
    format!("{sched_desc} · 动作：{}", action_desc.join(" → "))
}

/// 将 LLM 返回内容解析并严格校验为 ParsedTaskPreview（含未来 3 次触发时间）
pub fn parse_llm_task_json(
    raw: &str,
    now: DateTime<FixedOffset>,
) -> Result<ParsedTaskPreview, String> {
    let json_text = extract_json_object(raw)?;
    let draft: DraftTask = serde_json::from_str(&json_text)
        .map_err(|e| format!("解析模型输出 JSON 结构失败: {e}"))?;

    let mut task = Task {
        id: draft.id,
        title: draft.title,
        enabled: draft.enabled,
        source: TaskSource::Manual,
        status: TaskStatus::Active,
        fingerprint: None,
        schedule: Schedule {
            schedule_type: draft.schedule.schedule_type,
            expr: draft.schedule.expr,
            run_at: draft.schedule.run_at,
            timezone: draft.schedule.timezone,
            missed_policy: draft.schedule.missed_policy,
            check_interval_hours: None,
            expires_at: None,
            cooldown_hours: None,
            holiday_mode: draft.schedule.holiday_mode,
            ..Default::default()
        },
        condition: None,
        actions: draft.actions,
        state: draft.state,
        suggest_reason: None,
        category: None,
        priority: None,
        companion_run_at: None,
        group_id: None,
        quota_brand_key: None,
        needs_time_clarification: false,
        provenance: Some(TaskProvenance {
            captured_at: Some(now),
            source_label: source_display_label(TaskSource::Manual).to_string(),
            app_or_window: None,
            source_url: None,
            matched_snippet: None,
            rule_reason: Some("大模型规则编译".to_string()),
        }),
    };

    let next_runs = validate_and_prepare_task(&mut task, now)?;
    let summary = build_task_summary(&task);

    Ok(ParsedTaskPreview {
        task,
        next_runs,
        summary,
        source: "llm".to_string(),
        needs_time_clarification: false,
        extra_tasks: Vec::new(),
    })
}


/// 调用 OpenAI 兼容接口将自然语言编译为任务规则并做 Cron / 时间二次校验
pub async fn compile_natural_language(
    config: &LlmConfig,
    input: &str,
    now: DateTime<FixedOffset>,
) -> Result<ParsedTaskPreview, String> {
    let user_input = input.trim();
    if user_input.is_empty() {
        return Err("请输入提醒或自动化指令".to_string());
    }

    let system_prompt = build_system_prompt(now);
    let content = super::client::request_llm_text(config, &system_prompt, user_input, 320).await?;
    parse_llm_task_json(&content, now)
}

