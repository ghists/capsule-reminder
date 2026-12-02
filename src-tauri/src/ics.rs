use crate::models::{
    clip_snippet, compute_task_fingerprint, validate_and_prepare_task, Action, HolidayMode,
    MissedPolicy, Schedule, ScheduleType, Task, TaskProvenance, TaskSource, TaskState, TaskStatus,
};
use chrono::{
    DateTime, Datelike, Duration as ChronoDuration, FixedOffset, Local, NaiveDate, NaiveDateTime,
    NaiveTime, TimeZone, Timelike, Utc,
};
use serde::{Deserialize, Serialize};

/// `.ics` 导入结果汇总
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IcsImportResult {
    pub imported: usize,
    pub skipped: usize,
    pub tasks: Vec<Task>,
}

/// RFC 5545 文本值转义（\ , ; 换行）
fn escape_ics_text(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 8);
    for ch in input.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            ',' => out.push_str("\\,"),
            ';' => out.push_str("\\;"),
            '\r' => {}
            '\n' => out.push_str("\\n"),
            other => out.push(other),
        }
    }
    out
}

/// RFC 5545 文本反转义
fn unescape_ics_text(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('n') | Some('N') => out.push('\n'),
                Some(',') => out.push(','),
                Some(';') => out.push(';'),
                Some('\\') => out.push('\\'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(ch);
        }
    }
    out
}

/// 展开 RFC 5545 折行（CRLF/LF 后紧跟单空格或 Tab 的延续行）
fn unfold_ics_lines(raw: &str) -> Vec<String> {
    let normalized = raw
        .trim_start_matches('\u{feff}')
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    let mut lines: Vec<String> = Vec::new();
    for line in normalized.split('\n') {
        if let Some(rest) = line.strip_prefix(' ').or_else(|| line.strip_prefix('\t')) {
            if let Some(last) = lines.last_mut() {
                last.push_str(rest);
                continue;
            }
        }
        lines.push(line.to_string());
    }
    lines
}

fn dow_token_to_ics(tok: &str) -> Option<&'static str> {
    match tok.trim().to_ascii_uppercase().as_str() {
        "0" | "7" | "SUN" => Some("SU"),
        "1" | "MON" => Some("MO"),
        "2" | "TUE" => Some("TU"),
        "3" | "WED" => Some("WE"),
        "4" | "THU" => Some("TH"),
        "5" | "FRI" => Some("FR"),
        "6" | "SAT" => Some("SA"),
        _ => None,
    }
}

fn cron_dow_to_ics_byday(dow_field: &str) -> Option<String> {
    let trimmed = dow_field.trim();
    if trimmed == "1-5" {
        return Some("MO,TU,WE,TH,FR".to_string());
    }
    if trimmed == "6,0" || trimmed == "0,6" || trimmed == "6-7" {
        return Some("SA,SU".to_string());
    }
    if let Some((a, b)) = trimmed.split_once('-') {
        let map_num = |s: &str| match s.trim().to_ascii_uppercase().as_str() {
            "0" | "SUN" => Some(0usize),
            "1" | "MON" => Some(1),
            "2" | "TUE" => Some(2),
            "3" | "WED" => Some(3),
            "4" | "THU" => Some(4),
            "5" | "FRI" => Some(5),
            "6" | "SAT" => Some(6),
            "7" => Some(7),
            _ => None,
        };
        if let (Some(start), Some(end)) = (map_num(a), map_num(b)) {
            if start <= end && end <= 7 {
                const NAMES: [&str; 8] = ["SU", "MO", "TU", "WE", "TH", "FR", "SA", "SU"];
                let list: Vec<&str> = (start..=end).map(|i| NAMES[i]).collect();
                return Some(list.join(","));
            }
        }
        return None;
    }

    let mut out = Vec::new();
    for part in trimmed.split(',') {
        let code = dow_token_to_ics(part)?;
        if !out.contains(&code) {
            out.push(code);
        }
    }
    if out.is_empty() {
        None
    } else {
        Some(out.join(","))
    }
}

fn map_cron_to_rrule(expr: &str) -> Option<String> {
    let parts: Vec<&str> = expr.split_whitespace().collect();
    if parts.len() != 5 {
        return None;
    }
    let (min_f, hour_f, dom_f, mon_f, dow_f) =
        (parts[0], parts[1], parts[2], parts[3], parts[4]);
    let Ok(m) = min_f.parse::<u32>() else {
        return None;
    };
    let Ok(h) = hour_f.parse::<u32>() else {
        return None;
    };
    if m > 59 || h > 23 {
        return None;
    }
    if dom_f == "*" && mon_f == "*" && (dow_f == "*" || dow_f == "?") {
        return Some("FREQ=DAILY".to_string());
    }
    if dom_f == "*" && mon_f == "*" {
        if let Some(byday) = cron_dow_to_ics_byday(dow_f) {
            return Some(format!("FREQ=WEEKLY;BYDAY={byday}"));
        }
    }
    if let Ok(dom) = dom_f.parse::<u32>() {
        if (1..=31).contains(&dom) && mon_f == "*" && (dow_f == "*" || dow_f == "?") {
            return Some(format!("FREQ=MONTHLY;BYMONTHDAY={dom}"));
        }
    }
    None
}

fn format_utc_ics(dt: DateTime<FixedOffset>) -> String {
    dt.with_timezone(&Utc).format("%Y%m%dT%H%M%SZ").to_string()
}

/// 将激活/待确认的定时与循环任务导出为标准 RFC 5545 `.ics` 文本
pub fn export_tasks_to_ics(tasks: &[Task], now: DateTime<FixedOffset>) -> String {
    let mut lines: Vec<String> = vec![
        "BEGIN:VCALENDAR".to_string(),
        "VERSION:2.0".to_string(),
        "PRODID:-//Capsule Reminder//V5//ZH".to_string(),
        "CALSCALE:GREGORIAN".to_string(),
        "X-WR-CALNAME:Capsule Reminder".to_string(),
    ];

    let dtstamp = format_utc_ics(now);

    for task in tasks {
        if !matches!(task.status, TaskStatus::Active | TaskStatus::PendingConfirm) {
            continue;
        }
        if task.schedule.schedule_type == ScheduleType::Watch {
            continue;
        }

        let dtstart = match task.schedule.schedule_type {
            ScheduleType::Once => task.state.snooze_until.or(task.schedule.run_at),
            ScheduleType::Cron | ScheduleType::Interval => task.state.next_run_at,
            ScheduleType::Watch => None,
        };
        let Some(start_dt) = dtstart else {
            continue;
        };

        let end_dt = start_dt + ChronoDuration::minutes(15);
        lines.push("BEGIN:VEVENT".to_string());
        lines.push(format!("UID:capsule-{}@local", task.id));
        lines.push(format!("DTSTAMP:{dtstamp}"));
        lines.push(format!("DTSTART:{}", format_utc_ics(start_dt)));
        lines.push(format!("DTEND:{}", format_utc_ics(end_dt)));
        lines.push(format!("SUMMARY:{}", escape_ics_text(&task.title)));

        if task.schedule.schedule_type == ScheduleType::Cron {
            if let Some(expr) = task.schedule.expr.as_deref() {
                if let Some(rrule) = map_cron_to_rrule(expr) {
                    lines.push(format!("RRULE:{rrule}"));
                }
                lines.push(format!("X-CAPSULE-CRON:{}", escape_ics_text(expr)));
            }
        }

        let notify_msg = task.actions.iter().find_map(|a| match a {
            Action::Notify { message, .. } if !message.trim().is_empty() => Some(message.clone()),
            _ => None,
        });
        let open_url = task
            .actions
            .iter()
            .find_map(|a| match a {
                Action::Open { target }
                    if target.starts_with("http://") || target.starts_with("https://") =>
                {
                    Some(target.clone())
                }
                _ => None,
            })
            .or_else(|| {
                task.provenance
                    .as_ref()
                    .and_then(|p| p.source_url.clone())
            });

        let mut desc_parts = Vec::new();
        if let Some(msg) = notify_msg {
            desc_parts.push(msg);
        }
        if task.schedule.schedule_type == ScheduleType::Cron {
            if let Some(expr) = task.schedule.expr.as_deref() {
                desc_parts.push(format!("Cron: {expr}"));
            }
        }
        if let Some(prov) = &task.provenance {
            if let Some(reason) = prov.rule_reason.as_deref() {
                if !reason.trim().is_empty() {
                    desc_parts.push(format!("依据: {reason}"));
                }
            }
        }
        if !desc_parts.is_empty() {
            lines.push(format!(
                "DESCRIPTION:{}",
                escape_ics_text(&desc_parts.join("\n"))
            ));
        }

        if let Some(url) = open_url {
            lines.push(format!("URL:{url}"));
        }
        lines.push("END:VEVENT".to_string());
    }

    lines.push("END:VCALENDAR".to_string());
    format!("{}\r\n", lines.join("\r\n"))
}

/// 解析 DTSTART / VALARM 等时间属性，返回 `(DateTime<FixedOffset>, is_all_day)`
fn parse_ics_dtstart(
    params: &str,
    val: &str,
    local_offset: FixedOffset,
) -> Option<(DateTime<FixedOffset>, bool)> {
    let raw = val.trim();
    if raw.is_empty() {
        return None;
    }

    // 1. 全天日期：YYYYMMDD (如 DTSTART;VALUE=DATE:20261201) -> 默认当日 09:00
    let is_date_param = params.to_ascii_uppercase().contains("VALUE=DATE")
        && !params.to_ascii_uppercase().contains("VALUE=DATE-TIME");
    if is_date_param || (raw.len() == 8 && raw.chars().all(|c| c.is_ascii_digit())) {
        let d = NaiveDate::parse_from_str(raw, "%Y%m%d").ok()?;
        let dt_naive = d.and_time(NaiveTime::from_hms_opt(9, 0, 0)?);
        let dt = local_offset.from_local_datetime(&dt_naive).single()?;
        return Some((dt, true));
    }

    // 2. UTC 格式：YYYYMMDDTHHMMSSZ
    if let Some(core) = raw.strip_suffix('Z') {
        let ndt = NaiveDateTime::parse_from_str(core, "%Y%m%dT%H%M%S")
            .or_else(|_| NaiveDateTime::parse_from_str(core, "%Y%m%dT%H%M"))
            .ok()?;
        let utc_dt = DateTime::<Utc>::from_naive_utc_and_offset(ndt, Utc);
        return Some((utc_dt.with_timezone(&local_offset), false));
    }

    // 3. 浮动或 TZID 本地时间：YYYYMMDDTHHMMSS
    let ndt = NaiveDateTime::parse_from_str(raw, "%Y%m%dT%H%M%S")
        .or_else(|_| NaiveDateTime::parse_from_str(raw, "%Y%m%dT%H%M"))
        .ok()?;
    let dt = local_offset
        .from_local_datetime(&ndt)
        .earliest()
        .or_else(|| Local.from_local_datetime(&ndt).earliest().map(|d| d.fixed_offset()))?;
    Some((dt, false))
}

/// 解析 VALARM TRIGGER（仅处理常见的 `-PTxxM` / `-PTxxH` / `-PxxD`）返回提前分钟数
fn parse_valarm_trigger_mins(raw: &str) -> Option<i64> {
    let s = raw.trim().to_ascii_uppercase();
    let rest = s.strip_prefix("-P")?;
    if let Some(time_part) = rest.strip_prefix('T') {
        if let Some(m) = time_part.strip_suffix('M') {
            return m.parse::<i64>().ok().filter(|v| *v > 0 && *v <= 10_080);
        }
        if let Some(h) = time_part.strip_suffix('H') {
            return h
                .parse::<i64>()
                .ok()
                .map(|v| v * 60)
                .filter(|v| *v > 0 && *v <= 10_080);
        }
        return None;
    }
    if let Some(d) = rest.strip_suffix('D') {
        return d
            .parse::<i64>()
            .ok()
            .map(|v| v * 24 * 60)
            .filter(|v| *v > 0 && *v <= 10_080);
    }
    None
}

fn ics_byday_to_cron_dow(byday: &str) -> Option<String> {
    let mut nums = Vec::new();
    for item in byday.split(',') {
        let code = item.trim().to_ascii_uppercase();
        let n = match code.as_str() {
            "SU" => "0",
            "MO" => "1",
            "TU" => "2",
            "WE" => "3",
            "TH" => "4",
            "FR" => "5",
            "SA" => "6",
            _ => return None,
        };
        if !nums.contains(&n) {
            nums.push(n);
        }
    }
    if nums.is_empty() {
        None
    } else if nums == ["1", "2", "3", "4", "5"] {
        Some("1-5".to_string())
    } else {
        Some(nums.join(","))
    }
}

fn parse_rrule_to_cron(rrule: &str, dt: DateTime<FixedOffset>) -> Option<String> {
    let mut freq = "";
    let mut byday: Option<String> = None;
    let mut bymonthday: Option<u32> = None;

    for part in rrule.split(';') {
        if let Some((k, v)) = part.split_once('=') {
            match k.trim().to_ascii_uppercase().as_str() {
                "FREQ" => freq = v.trim(),
                "BYDAY" => byday = Some(v.trim().to_string()),
                "BYMONTHDAY" => bymonthday = v.trim().parse::<u32>().ok(),
                _ => {}
            }
        }
    }

    let min = dt.minute();
    let hour = dt.hour();
    match freq.to_ascii_uppercase().as_str() {
        "DAILY" => Some(format!("{min} {hour} * * *")),
        "WEEKLY" => {
            let dow = match byday.as_deref().and_then(ics_byday_to_cron_dow) {
                Some(d) => d,
                None => dt.weekday().num_days_from_sunday().to_string(),
            };
            Some(format!("{min} {hour} * * {dow}"))
        }
        "MONTHLY" => {
            let dom = bymonthday.unwrap_or(dt.day()).clamp(1, 31);
            Some(format!("{min} {hour} {dom} * *"))
        }
        _ => None,
    }
}

#[derive(Default)]
struct RawVEvent {
    uid: Option<String>,
    summary: Option<String>,
    description: Option<String>,
    location: Option<String>,
    url: Option<String>,
    dtstart_params: String,
    dtstart_val: Option<String>,
    rrule: Option<String>,
    x_capsule_cron: Option<String>,
    alarm_lead_mins: Option<i64>,
}

/// 解析 `.ics` 文本为内部 `Task` 列表，并同时返回跳过的过期/无效条目计数
pub fn parse_ics_events_with_stats(
    ics_text: &str,
    now: DateTime<FixedOffset>,
    default_missed_policy: MissedPolicy,
) -> (Vec<Task>, usize) {
    let lines = unfold_ics_lines(ics_text);
    let offset = *now.offset();

    let mut events: Vec<RawVEvent> = Vec::new();
    let mut current: Option<RawVEvent> = None;
    let mut in_valarm = false;

    for line in lines {
        let trimmed = line.trim();
        if trimmed.eq_ignore_ascii_case("BEGIN:VEVENT") {
            current = Some(RawVEvent::default());
            in_valarm = false;
            continue;
        }
        if trimmed.eq_ignore_ascii_case("END:VEVENT") {
            if let Some(ev) = current.take() {
                events.push(ev);
            }
            in_valarm = false;
            continue;
        }
        let Some(ev) = current.as_mut() else {
            continue;
        };
        if trimmed.eq_ignore_ascii_case("BEGIN:VALARM") {
            in_valarm = true;
            continue;
        }
        if trimmed.eq_ignore_ascii_case("END:VALARM") {
            in_valarm = false;
            continue;
        }
        let Some((key_and_params, value)) = line.split_once(':') else {
            continue;
        };
        let (prop_name, params) = match key_and_params.split_once(';') {
            Some((k, p)) => (k.trim().to_ascii_uppercase(), p.trim().to_string()),
            None => (key_and_params.trim().to_ascii_uppercase(), String::new()),
        };

        if in_valarm {
            if prop_name == "TRIGGER" && ev.alarm_lead_mins.is_none() {
                ev.alarm_lead_mins = parse_valarm_trigger_mins(value);
            }
            continue;
        }

        match prop_name.as_str() {
            "UID" => ev.uid = Some(value.trim().to_string()),
            "SUMMARY" => ev.summary = Some(unescape_ics_text(value.trim())),
            "DESCRIPTION" => ev.description = Some(unescape_ics_text(value.trim())),
            "LOCATION" => ev.location = Some(unescape_ics_text(value.trim())),
            "URL" => ev.url = Some(value.trim().to_string()),
            "DTSTART" => {
                ev.dtstart_params = params;
                ev.dtstart_val = Some(value.trim().to_string());
            }
            "RRULE" => ev.rrule = Some(value.trim().to_string()),
            "X-CAPSULE-CRON" => ev.x_capsule_cron = Some(unescape_ics_text(value.trim())),
            _ => {}
        }
    }

    let mut tasks = Vec::new();
    let mut skipped = 0usize;

    for ev in events {
        let Some(summary) = ev
            .summary
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            skipped += 1;
            continue;
        };
        let Some(dt_val) = ev.dtstart_val.as_deref() else {
            skipped += 1;
            continue;
        };
        let Some((mut start_dt, is_all_day)) = parse_ics_dtstart(&ev.dtstart_params, dt_val, offset)
        else {
            skipped += 1;
            continue;
        };

        let cron_expr = ev
            .x_capsule_cron
            .clone()
            .filter(|e| !e.trim().is_empty())
            .or_else(|| {
                ev.rrule
                    .as_deref()
                    .and_then(|r| parse_rrule_to_cron(r, start_dt))
            });

        let (schedule, final_title, lead_note) = if let Some(expr) = cron_expr {
            (
                Schedule {
                    schedule_type: ScheduleType::Cron,
                    expr: Some(expr),
                    run_at: None,
                    timezone: "local".to_string(),
                    missed_policy: default_missed_policy.clone(),
                    check_interval_hours: None,
                    expires_at: None,
                    cooldown_hours: None,
                    holiday_mode: HolidayMode::None,
                    ..Default::default()
                },
                summary.to_string(),
                None,
            )
        } else {
            let mut note = None;
            if let Some(lead) = ev.alarm_lead_mins {
                let candidate = start_dt - ChronoDuration::minutes(lead);
                if candidate > now - ChronoDuration::minutes(5) {
                    start_dt = candidate;
                    note = Some(format!("含 VALARM 提前 {lead} 分钟"));
                }
            }
            if start_dt < now - ChronoDuration::minutes(5) {
                skipped += 1;
                continue;
            }
            if start_dt <= now {
                start_dt = now + ChronoDuration::seconds(5);
            }
            (
                Schedule {
                    schedule_type: ScheduleType::Once,
                    expr: None,
                    run_at: Some(start_dt),
                    timezone: "local".to_string(),
                    missed_policy: default_missed_policy.clone(),
                    check_interval_hours: None,
                    expires_at: None,
                    cooldown_hours: None,
                    holiday_mode: HolidayMode::None,
                    ..Default::default()
                },
                summary.to_string(),
                note,
            )
        };

        let mut msg_parts = vec![format!("日程提醒：{final_title}")];
        if let Some(loc) = ev
            .location
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            msg_parts.push(format!("地点：{loc}"));
        }
        if let Some(desc) = ev
            .description
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if let Some(short_d) = clip_snippet(desc, 120) {
                msg_parts.push(short_d);
            }
        }
        let mut actions = vec![Action::Notify {
            message: msg_parts.join(" · "),
            sound: true,
        }];
        let open_url = ev
            .url
            .as_deref()
            .map(str::trim)
            .filter(|u| u.starts_with("http://") || u.starts_with("https://"))
            .map(str::to_string);
        if let Some(ref url) = open_url {
            actions.push(Action::Open {
                target: url.clone(),
            });
        }

        let uid_key = ev
            .uid
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|u| format!("ics::{u}"))
            .unwrap_or_else(|| format!("ics::{final_title}::{dt_val}"));
        let fp = compute_task_fingerprint(&uid_key, open_url.as_deref());

        let mut reason = "从 .ics 日历文件导入".to_string();
        if is_all_day {
            reason.push_str("（全天事件默认 09:00）");
        }
        if let Some(n) = lead_note {
            reason.push_str(&format!("（{n}）"));
        }

        let mut task = Task {
            id: String::new(),
            title: final_title.chars().take(40).collect(),
            enabled: true,
            source: TaskSource::Manual,
            status: TaskStatus::Active,
            fingerprint: Some(fp),
            schedule,
            condition: None,
            actions,
            state: TaskState {
                created_at: Some(now),
                ..Default::default()
            },
            suggest_reason: Some(reason.clone()),
            category: None,
            companion_run_at: None,
            group_id: None,
            quota_brand_key: None,
            needs_time_clarification: false,
            priority: None,
            provenance: Some(TaskProvenance {
                captured_at: Some(now),
                source_label: "ICS 日历导入".to_string(),
                app_or_window: None,
                source_url: open_url,
                matched_snippet: ev.description.as_deref().and_then(|d| clip_snippet(d, 140)),
                rule_reason: Some(reason),
            }),
        };

        if validate_and_prepare_task(&mut task, now).is_ok() {
            tasks.push(task);
        } else {
            skipped += 1;
        }
    }

    (tasks, skipped)
}

/// 将 `.ics` 文本解析为候选任务列表（忽略跳过统计的便捷入口）
#[allow(dead_code)]
pub fn parse_ics_events(
    ics_text: &str,
    now: DateTime<FixedOffset>,
    default_missed_policy: MissedPolicy,
) -> Vec<Task> {
    parse_ics_events_with_stats(ics_text, now, default_missed_policy).0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_and_reimport_ics_roundtrips_once_and_cron_events() {
        let now = DateTime::parse_from_rfc3339("2026-11-22T10:00:00+08:00").unwrap();
        let future = DateTime::parse_from_rfc3339("2026-12-01T14:30:00+08:00").unwrap();

        let once_task = Task {
            id: "once-ics-1".to_string(),
            title: "年度架构评审,准备PPT".to_string(),
            enabled: true,
            source: TaskSource::Manual,
            status: TaskStatus::Active,
            fingerprint: None,
            schedule: Schedule {
                schedule_type: ScheduleType::Once,
                expr: None,
                run_at: Some(future),
                timezone: "local".to_string(),
                missed_policy: MissedPolicy::Skip,
                check_interval_hours: None,
                expires_at: None,
                cooldown_hours: None,
                holiday_mode: HolidayMode::None,
                ..Default::default()
            },
            condition: None,
            actions: vec![
                Action::Notify {
                    message: "3号会议室; 带电脑".to_string(),
                    sound: true,
                },
                Action::Open {
                    target: "https://docs.example.com/arch".to_string(),
                },
            ],
            state: TaskState {
                created_at: Some(now),
                next_run_at: Some(future),
                ..Default::default()
            },
            suggest_reason: None,
            category: None,
            companion_run_at: None,
            group_id: None,
            quota_brand_key: None,
            needs_time_clarification: false,
            priority: None,
            provenance: Some(TaskProvenance {
                captured_at: Some(now),
                source_label: "手动创建".to_string(),
                app_or_window: None,
                source_url: None,
                matched_snippet: None,
                rule_reason: Some("年度日程".to_string()),
            }),
        };

        let cron_task = Task {
            id: "cron-ics-1".to_string(),
            title: "每日例行巡检".to_string(),
            enabled: true,
            source: TaskSource::Manual,
            status: TaskStatus::Active,
            fingerprint: None,
            schedule: Schedule {
                schedule_type: ScheduleType::Cron,
                expr: Some("30 9 * * 1-5".to_string()),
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
            actions: vec![Action::Notify {
                message: "开始巡检".to_string(),
                sound: true,
            }],
            state: TaskState {
                created_at: Some(now),
                next_run_at: Some(future),
                ..Default::default()
            },
            suggest_reason: None,
            category: None,
            companion_run_at: None,
            group_id: None,
            quota_brand_key: None,
            needs_time_clarification: false,
            priority: None,
            provenance: None,
        };

        let ics_out = export_tasks_to_ics(&[once_task, cron_task], now);
        assert!(ics_out.contains("BEGIN:VCALENDAR"));
        assert!(ics_out.contains("SUMMARY:年度架构评审\\,准备PPT"));
        assert!(ics_out.contains("RRULE:FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR"));

        let (parsed, skipped) = parse_ics_events_with_stats(&ics_out, now, MissedPolicy::Skip);
        assert_eq!(skipped, 0);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].title, "年度架构评审,准备PPT");
        assert_eq!(parsed[0].schedule.run_at, Some(future));
        assert_eq!(
            parsed[0].provenance.as_ref().unwrap().source_label,
            "ICS 日历导入"
        );
        assert_eq!(parsed[1].schedule.schedule_type, ScheduleType::Cron);
        assert_eq!(parsed[1].schedule.expr.as_deref(), Some("30 9 * * 1-5"));
    }

    #[test]
    fn parse_ics_handles_folded_lines_all_day_valarm_and_skips_expired() {
        let now = DateTime::parse_from_rfc3339("2026-11-22T10:00:00+08:00").unwrap();
        let ics = concat!(
            "BEGIN:VCALENDAR\r\n",
            "VERSION:2.0\r\n",
            "BEGIN:VEVENT\r\n",
            "UID:expired-1\r\n",
            "DTSTART:20261101T080000Z\r\n",
            "SUMMARY:已过期事件\r\n",
            "END:VEVENT\r\n",
            "BEGIN:VEVENT\r\n",
            "UID:future-folded-1\r\n",
            "DTSTART;TZID=Asia/Shanghai:20261205T100000\r\n",
            "SUMMARY:产品方案\r\n",
            " 终审会\r\n",
            "LOCATION:5楼大会议室\r\n",
            "BEGIN:VALARM\r\n",
            "TRIGGER:-PT15M\r\n",
            "ACTION:DISPLAY\r\n",
            "END:VALARM\r\n",
            "END:VEVENT\r\n",
            "BEGIN:VEVENT\r\n",
            "UID:all-day-1\r\n",
            "DTSTART;VALUE=DATE:20261212\r\n",
            "SUMMARY:双十二领券\r\n",
            "END:VEVENT\r\n",
            "END:VCALENDAR\r\n"
        );

        let (parsed, skipped) = parse_ics_events_with_stats(ics, now, MissedPolicy::Skip);
        assert_eq!(skipped, 1);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].title, "产品方案终审会");
        assert_eq!(
            parsed[0].schedule.run_at.unwrap().to_rfc3339(),
            "2026-12-05T09:45:00+08:00"
        );
        assert_eq!(parsed[1].title, "双十二领券");
        assert_eq!(
            parsed[1].schedule.run_at.unwrap().to_rfc3339(),
            "2026-12-12T09:00:00+08:00"
        );
    }
}
