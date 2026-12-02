use crate::models::{
    clip_snippet, source_display_label, validate_and_prepare_task, Action, HolidayMode,
    MissedPolicy, ParsedTaskPreview, Schedule, ScheduleType, Task, TaskProvenance, TaskSource,
    TaskState, TaskStatus,
};
use chrono::{DateTime, Datelike, Duration, FixedOffset, NaiveDate, NaiveTime, TimeZone};

fn make_schedule(
    schedule_type: ScheduleType,
    expr: Option<String>,
    run_at: Option<DateTime<FixedOffset>>,
    missed_policy: MissedPolicy,
) -> Schedule {
    Schedule {
        schedule_type,
        expr,
        run_at,
        timezone: "local".to_string(),
        missed_policy,
        check_interval_hours: None,
        expires_at: None,
        cooldown_hours: None,
        holiday_mode: HolidayMode::None,
        ..Default::default()
    }
}

/// 本地规则无法安全判定时直接回退大模型，防止错误编译复杂语义或 CLI 命令
fn has_complex_fallback_marker(input: &str) -> bool {
    if input.contains('\n') || input.contains('\r') {
        return true;
    }
    let lower_raw = input.to_ascii_lowercase();
    // 已知中国节假日内置修饰短语已由本地规则支持，检测其余复杂标志前先剥离
    let mut sanitized_lower = lower_raw.clone();
    for known in [
        "法定节假日跳过",
        "遇节假日跳过",
        "跳过法定节假日",
        "跳过节假日",
        "节假日跳过",
    ] {
        sanitized_lower = sanitized_lower.replace(known, "");
    }
    let lower = sanitized_lower.as_str();
    const COMPLEX_KEYWORDS: &[&str] = &[
        "运行脚本",
        "执行命令",
        "执行脚本",
        "跑一下",
        "powershell",
        "cmd.exe",
        "python ",
        "python3 ",
        "node ",
        "npm ",
        "pnpm ",
        "cargo ",
        "git ",
        "harness",
        "--",
        "&&",
        "||",
        "农历",
        "阴历",
        "节假日",
        "跳过",
        "除了",
        "第一个周",
        "第二个周",
        "第三个周",
        "第四个周",
        "最后一个周",
        "第一个星期",
        "第二个星期",
        "第1个周",
        "第2个周",
        "第3个周",
        "第4个周",
        "或者",
        "随机",
    ];
    if COMPLEX_KEYWORDS.iter().any(|kw| lower.contains(kw)) {
        return true;
    }

    // 「然后」串联多个非打开动作或包含「再打开/再运行」的复杂流水线交由大模型处理
    if input.contains("然后") && !input.contains("然后打开") && !input.contains("然后启动") {
        return true;
    }
    if input.contains("每隔") && input.contains('月') {
        return true;
    }
    false
}

/// 将 1 位或 2 位简单中文数字或 ASCII 数字解析为数值
fn parse_cn_number_str(raw: &str) -> Option<u32> {
    if raw.is_empty() {
        return None;
    }
    if raw.chars().all(|c| c.is_ascii_digit()) {
        return raw.parse::<u32>().ok();
    }

    let digit = |c: char| -> Option<u32> {
        match c {
            '零' | '〇' => Some(0),
            '一' => Some(1),
            '二' | '两' => Some(2),
            '三' => Some(3),
            '四' => Some(4),
            '五' => Some(5),
            '六' => Some(6),
            '七' => Some(7),
            '八' => Some(8),
            '九' => Some(9),
            _ => None,
        }
    };

    let chars: Vec<char> = raw.chars().collect();
    match chars.as_slice() {
        [c] => {
            if *c == '十' {
                Some(10)
            } else {
                digit(*c)
            }
        }
        ['十', b] => digit(*b).map(|v| 10 + v),
        [a, '十'] => digit(*a).filter(|&v| v > 0).map(|v| v * 10),
        [a, '十', b] => match (digit(*a), digit(*b)) {
            (Some(tens), Some(ones)) if tens > 0 => Some(tens * 10 + ones),
            _ => None,
        },
        _ => None,
    }
}

fn is_cn_num_char(c: char) -> bool {
    matches!(
        c,
        '零' | '〇' | '一' | '二' | '两' | '三' | '四' | '五' | '六' | '七' | '八' | '九' | '十'
    )
}

/// 从字符串头部消费一个数字（ASCII 数字或中文数字）
fn consume_number_token(s: &str) -> Option<(u32, &str)> {
    let trimmed = s.trim_start();
    let first = trimmed.chars().next()?;
    if first.is_ascii_digit() {
        let mut end = 0usize;
        for (idx, ch) in trimmed.char_indices() {
            if ch.is_ascii_digit() {
                end = idx + ch.len_utf8();
            } else {
                break;
            }
        }
        let val = trimmed[..end].parse::<u32>().ok()?;
        return Some((val, &trimmed[end..]));
    }
    if is_cn_num_char(first) {
        let mut end = 0usize;
        for (idx, ch) in trimmed.char_indices() {
            if is_cn_num_char(ch) {
                end = idx + ch.len_utf8();
            } else {
                break;
            }
        }
        let val = parse_cn_number_str(&trimmed[..end])?;
        return Some((val, &trimmed[end..]));
    }
    None
}

fn consume_any_prefix<'a>(s: &'a str, prefixes: &[&str]) -> Option<&'a str> {
    let trimmed = s.trim_start();
    for p in prefixes {
        if let Some(rest) = trimmed.strip_prefix(p) {
            return Some(rest);
        }
    }
    None
}

/// 安全拼接时间表达式前后的剩余动作片段
fn combine_rest(before: &str, after: &str) -> String {
    let b = before.trim();
    let a = after.trim();
    if b.is_empty() {
        return a.to_string();
    }
    if a.is_empty() {
        return b.to_string();
    }
    let need_space = b
        .chars()
        .last()
        .map(|c| c.is_ascii_alphanumeric())
        .unwrap_or(false)
        && a.chars()
            .next()
            .map(|c| c.is_ascii_alphanumeric())
            .unwrap_or(false);
    if need_space {
        format!("{b} {a}")
    } else {
        format!("{b}{a}")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DayPeriod {
    Dawn,      // 凌晨
    Morning,   // 早上 / 上午
    Noon,      // 中午
    Afternoon, // 下午
    Evening,   // 傍晚 / 晚上
}

fn consume_period(s: &str) -> Option<(DayPeriod, &str)> {
    const MAP: &[(&str, DayPeriod)] = &[
        ("凌晨", DayPeriod::Dawn),
        ("早晨", DayPeriod::Morning),
        ("清晨", DayPeriod::Morning),
        ("早上", DayPeriod::Morning),
        ("上午", DayPeriod::Morning),
        ("中午", DayPeriod::Noon),
        ("下午", DayPeriod::Afternoon),
        ("傍晚", DayPeriod::Evening),
        ("晚上", DayPeriod::Evening),
        ("晚", DayPeriod::Evening),
        ("早", DayPeriod::Morning),
    ];
    let trimmed = s.trim_start();
    for (kw, period) in MAP {
        if let Some(rest) = trimmed.strip_prefix(kw) {
            return Some((*period, rest));
        }
    }
    None
}

fn apply_period_to_hour(hour: u32, period: Option<DayPeriod>) -> Option<u32> {
    if hour > 23 {
        return None;
    }
    let adjusted = match period {
        Some(DayPeriod::Afternoon) | Some(DayPeriod::Evening) => {
            if (1..=11).contains(&hour) {
                hour + 12
            } else {
                hour
            }
        }
        Some(DayPeriod::Noon) => {
            if (1..=3).contains(&hour) {
                hour + 12
            } else {
                hour
            }
        }
        Some(DayPeriod::Dawn) => {
            if hour == 12 {
                0
            } else {
                hour
            }
        }
        _ => hour,
    };
    if adjusted <= 23 {
        Some(adjusted)
    } else {
        None
    }
}

/// 从头部消费「HH:MM」或「H点(M分/半/一刻/三刻/整)」
fn consume_clock_time(s: &str) -> Option<(u32, u32, &str)> {
    let trimmed = s.trim_start();
    let (hour, after_hour) = consume_number_token(trimmed)?;
    if hour > 23 {
        return None;
    }

    // 1. HH:MM 或 HH：MM（只允许 ASCII 数字作为小时/分钟冒号格式，避免误伤中文）
    let after_hour_no_space = after_hour;
    if trimmed.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false) {
        if let Some(after_colon) = after_hour_no_space
            .strip_prefix(':')
            .or_else(|| after_hour_no_space.strip_prefix('：'))
        {
            if after_colon
                .chars()
                .next()
                .map(|c| c.is_ascii_digit())
                .unwrap_or(false)
            {
                let (min, rest) = consume_number_token(after_colon)?;
                if min <= 59 {
                    return Some((hour, min, rest));
                }
            }
        }
    }

    // 2. X点半 / X点一刻 / X点三刻 / X点整 / X点M分 / X点
    if let Some(after_dot) = after_hour.strip_prefix('点').or_else(|| after_hour.strip_prefix('时')) {
        if let Some(rest) = after_dot.strip_prefix("半") {
            return Some((hour, 30, rest));
        }
        if let Some(rest) = after_dot.strip_prefix("三刻") {
            return Some((hour, 45, rest));
        }
        if let Some(rest) = after_dot.strip_prefix("一刻") {
            return Some((hour, 15, rest));
        }
        if let Some(rest) = after_dot.strip_prefix("整") {
            return Some((hour, 0, rest));
        }
        if let Some((min, after_min)) = consume_number_token(after_dot) {
            if min <= 59 {
                let rest = after_min.strip_prefix('分').unwrap_or(after_min);
                return Some((hour, min, rest));
            }
        }
        return Some((hour, 0, after_dot));
    }

    None
}

/// 解析可选时段 + 时刻，返回 24 小时制 (hour, min, 剩余字符串)
fn consume_period_and_clock(s: &str, default_period: Option<DayPeriod>) -> Option<(u32, u32, &str)> {
    let (period, after_period) = match consume_period(s) {
        Some((p, r)) => (Some(p), r),
        None => (default_period, s),
    };
    let (raw_h, min, after_clock) = consume_clock_time(after_period)?;
    let hour = apply_period_to_hour(raw_h, period)?;
    Some((hour, min, after_clock))
}

fn is_valid_char_boundary_prefix(text: &str, pos: usize) -> bool {
    if pos == 0 {
        return true;
    }
    let prev = text[..pos].chars().last();
    let cur = text[pos..].chars().next();
    match (prev, cur) {
        // 不从连续数字中间截断（例如避免把 "19点" 从 "9点" 开始匹配）
        (Some(p), Some(c)) if p.is_ascii_digit() && c.is_ascii_digit() => false,
        (Some(p), Some(c)) if is_cn_num_char(p) && is_cn_num_char(c) => false,
        (Some(p), Some(c)) if p.is_ascii_alphanumeric() && c.is_ascii_alphanumeric() => false,
        _ => true,
    }
}

/// 尝试在位置 pos 解析相对时间表达
fn try_relative_at<'a>(
    slice: &'a str,
    now: DateTime<FixedOffset>,
) -> Option<(DateTime<FixedOffset>, &'a str)> {
    // 1. 固定短语：「半小时后」「半个小时后」「一刻钟后」
    if let Some(rest) = consume_any_prefix(slice, &["半个小时后", "半小时后", "半个小时之后", "半小时之后"]) {
        return Some((now + Duration::minutes(30), rest));
    }
    if let Some(rest) = consume_any_prefix(slice, &["一刻钟后", "一刻钟之后"]) {
        return Some((now + Duration::minutes(15), rest));
    }

    // 2. 数字开头相对时间
    let (n, after_n) = consume_number_token(slice)?;
    if n == 0 || n > 1000 {
        return None;
    }

    // <N>个半小时后 / <N>小时半后
    if let Some(rest) = consume_any_prefix(after_n, &["个半小时后", "个半小时之后", "小时半后", "小时半之后"]) {
        let mins = i64::from(n) * 60 + 30;
        return Some((now + Duration::minutes(mins), rest));
    }

    // <N>(个)小时(<M>分钟后 | 后)
    if let Some(after_hr) = consume_any_prefix(after_n, &["个小时", "小时"]) {
        if let Some((m, after_m)) = consume_number_token(after_hr) {
            if let Some(rest) = consume_any_prefix(after_m, &["分钟后", "分钟之后", "分后", "分之后"]) {
                let total_mins = i64::from(n) * 60 + i64::from(m);
                return Some((now + Duration::minutes(total_mins), rest));
            }
        }
        if let Some(rest) = consume_any_prefix(after_hr, &["后", "之后"]) {
            return Some((now + Duration::hours(i64::from(n)), rest));
        }
        return None;
    }

    // <N>分钟后 / <N>分后
    if let Some(rest) = consume_any_prefix(after_n, &["分钟后", "分钟之后", "分后", "分之后"]) {
        return Some((now + Duration::minutes(i64::from(n)), rest));
    }

    // <N>秒钟后 / <N>秒后
    if let Some(rest) = consume_any_prefix(after_n, &["秒钟后", "秒钟之后", "秒后", "秒之后"]) {
        return Some((now + Duration::seconds(i64::from(n)), rest));
    }

    // <N>天后（可选带时刻）
    if let Some(after_days) = consume_any_prefix(after_n, &["天之后", "天后"]) {
        if n > 365 {
            return None;
        }
        let target_date = now.date_naive() + Duration::days(i64::from(n));
        if let Some((h, m, rest)) = consume_period_and_clock(after_days, None) {
            let naive = target_date.and_hms_opt(h, m, 0)?;
            let dt = now.offset().from_local_datetime(&naive).single()?;
            return Some((dt, rest));
        }
        return Some((now + Duration::days(i64::from(n)), after_days));
    }

    None
}

fn try_parse_relative(text: &str, now: DateTime<FixedOffset>) -> Option<(Schedule, String)> {
    for (pos, _) in text.char_indices() {
        if !is_valid_char_boundary_prefix(text, pos) {
            continue;
        }
        if let Some((run_at, after)) = try_relative_at(&text[pos..], now) {
            if run_at <= now {
                continue;
            }
            let sched = make_schedule(ScheduleType::Once, None, Some(run_at), MissedPolicy::CatchUpOnce);
            return Some((sched, combine_rest(&text[..pos], after)));
        }
    }
    None
}

/// 解析「每周...」中的星期列表，如 "一三五"、"二、四"、"日"、"天"
fn consume_weekday_list(s: &str) -> Option<(String, &str)> {
    let mut dows: Vec<&'static str> = Vec::new();
    let mut consumed_bytes = 0usize;
    let trimmed = s.trim_start();

    let chars: Vec<(usize, char)> = trimmed.char_indices().collect();
    let mut i = 0usize;
    while i < chars.len() {
        let (idx, ch) = chars[i];
        let token = match ch {
            '一' | '1' => Some("1"),
            '二' | '2' => Some("2"),
            '三' | '3' => Some("3"),
            '四' | '4' => Some("4"),
            '五' | '5' => Some("5"),
            '六' | '6' => Some("6"),
            '日' | '天' | '7' | '0' => Some("0"),
            '、' | ',' | '，' | '和' | ' ' if !dows.is_empty() => {
                i += 1;
                continue;
            }
            _ => None,
        };

        if let Some(d) = token {
            if !dows.contains(&d) {
                dows.push(d);
            }
            consumed_bytes = idx + ch.len_utf8();
            i += 1;
        } else {
            break;
        }
    }

    if dows.is_empty() {
        return None;
    }

    // 若后面紧接「到/至」范围表达式且不是「一到五」，交回上层或 LLM
    let rest = &trimmed[consumed_bytes..];
    if rest.starts_with('到') || rest.starts_with('至') {
        return None;
    }

    Some((dows.join(","), rest))
}

fn parse_weekday_char(ch: char) -> Option<u32> {
    match ch {
        '一' | '1' => Some(0),
        '二' | '2' => Some(1),
        '三' | '3' => Some(2),
        '四' | '4' => Some(3),
        '五' | '5' => Some(4),
        '六' | '6' => Some(5),
        '日' | '天' | '7' | '0' => Some(6),
        _ => None,
    }
}

fn consume_extended_number_token(s: &str) -> Option<(u32, &str)> {
    let trimmed = s.trim_start();
    if let Some(rest) = trimmed.strip_prefix('两') {
        return Some((2, rest));
    }
    consume_number_token(trimmed)
}

fn consume_interval_suffix<'a>(s: &'a str) -> Option<(u32, &'a str)> {
    let after_opt_de = s.trim_start().strip_prefix('的').unwrap_or(s.trim_start());
    let after_every = consume_any_prefix(after_opt_de, &["每隔", "每"])?;
    if let Some(rest) = consume_any_prefix(after_every, &["个小时", "小时"]) {
        return Some((60, rest));
    }
    let (n, after_n) = consume_extended_number_token(after_every)?;
    if let Some(rest) = consume_any_prefix(after_n, &["分钟", "分"]) {
        if (1..=240).contains(&n) {
            return Some((n, rest));
        }
    }
    if let Some(rest) = consume_any_prefix(after_n, &["个小时", "小时"]) {
        if (1..=24).contains(&n) {
            return Some((n * 60, rest));
        }
    }
    None
}

fn try_interval_at<'a>(
    slice: &'a str,
    now: DateTime<FixedOffset>,
) -> Option<(Schedule, &'a str)> {
    // 1. 可选日期过滤前缀 + 时段窗口 + 间隔（如「工作日 9点到18点每小时喝水」「9:00到18:00 每隔45分钟护眼」）
    let mut holiday_mode = HolidayMode::None;
    let mut expr_filter: Option<String> = None;
    let mut cursor = slice;
    let mut has_day_prefix = false;

    if let Some(rest) = consume_any_prefix(
        cursor,
        &[
            "每个法定工作日",
            "法定工作日",
            "调休工作日",
            "中国工作日",
        ],
    ) {
        holiday_mode = HolidayMode::CnWorkday;
        cursor = rest;
        has_day_prefix = true;
    } else if let Some(rest) = consume_any_prefix(
        cursor,
        &[
            "每个工作日",
            "工作日",
            "每周一到周五",
            "每周一至周五",
            "周一到周五",
            "周一至周五",
        ],
    ) {
        expr_filter = Some("1-5".to_string());
        cursor = rest;
        has_day_prefix = true;
    } else if let Some(rest) =
        consume_any_prefix(cursor, &["每周末", "周末", "每周六日", "每周六和周日", "周六日"])
    {
        expr_filter = Some("6,0".to_string());
        cursor = rest;
        has_day_prefix = true;
    } else if let Some(rest) = consume_any_prefix(cursor, &["每天", "每日"]) {
        cursor = rest;
        has_day_prefix = true;
    }

    if let Some((sh, sm, after_start)) = consume_period_and_clock(cursor, None) {
        if let Some(after_sep) = consume_any_prefix(after_start, &["到", "至", "～", "~", "-"]) {
            if let Some((mut eh, em, after_end)) = consume_period_and_clock(after_sep, None) {
                if eh < sh && eh >= 1 && eh <= 11 {
                    eh += 12;
                }
                let start_mins = sh * 60 + sm;
                let end_mins = eh * 60 + em;
                if start_mins < end_mins {
                    if let Some((interval_mins, rest)) = consume_interval_suffix(after_end) {
                        let mut sched =
                            make_schedule(ScheduleType::Interval, expr_filter, None, MissedPolicy::Skip);
                        sched.holiday_mode = holiday_mode;
                        sched.interval_minutes = Some(interval_mins);
                        sched.active_start_hhmm = Some(format!("{sh:02}:{sm:02}"));
                        sched.active_end_hhmm = Some(format!("{eh:02}:{em:02}"));
                        return Some((sched, rest));
                    }
                }
            }
        }
    }

    if has_day_prefix {
        return None;
    }

    // 2. 跨天 / 跨周 / 非 60 整除间隔（如「每隔45分钟护眼」「每隔3天浇花」「每两周周五下午4点开会」）
    let after_every = consume_any_prefix(slice, &["每隔", "每"])?;
    let (n, after_n) = consume_extended_number_token(after_every)?;

    if let Some(after_day) = consume_any_prefix(after_n, &["天", "日"]) {
        if (2..=60).contains(&n) {
            let (hh, mm, rest) =
                consume_period_and_clock(after_day, None).unwrap_or((9, 0, after_day));
            let time = NaiveTime::from_hms_opt(hh, mm, 0)?;
            let mut target_date = now.date_naive();
            let mut dt = now
                .offset()
                .from_local_datetime(&target_date.and_time(time))
                .single()?;
            if dt <= now {
                target_date += Duration::days(1);
                dt = now
                    .offset()
                    .from_local_datetime(&target_date.and_time(time))
                    .single()?;
            }
            let mut sched =
                make_schedule(ScheduleType::Interval, None, Some(dt), MissedPolicy::CatchUpOnce);
            sched.interval_minutes = Some(n * 1440);
            return Some((sched, rest));
        }
    }

    if let Some(after_wk) = consume_any_prefix(after_n, &["周", "星期", "礼拜"]) {
        if (2..=12).contains(&n) {
            let mut c = after_wk.trim_start();
            c = c.strip_prefix('的').unwrap_or(c).trim_start();
            c = consume_any_prefix(c, &["星期", "礼拜", "周"]).unwrap_or(c);
            let ch = c.chars().next()?;
            let target_wd = parse_weekday_char(ch)?;
            let after_wd = &c[ch.len_utf8()..];
            let (hh, mm, rest) = consume_period_and_clock(after_wd, None)?;
            let time = NaiveTime::from_hms_opt(hh, mm, 0)?;
            let cur_wd = now.date_naive().weekday().num_days_from_monday();
            let diff_days = (target_wd + 7 - cur_wd) % 7;
            let mut target_date = now.date_naive() + Duration::days(i64::from(diff_days));
            let mut dt = now
                .offset()
                .from_local_datetime(&target_date.and_time(time))
                .single()?;
            if dt <= now {
                target_date += Duration::days(7);
                dt = now
                    .offset()
                    .from_local_datetime(&target_date.and_time(time))
                    .single()?;
            }
            let mut sched =
                make_schedule(ScheduleType::Interval, None, Some(dt), MissedPolicy::CatchUpOnce);
            sched.interval_minutes = Some(n * 7 * 1440);
            return Some((sched, rest));
        }
    }

    if let Some(rest) = consume_any_prefix(after_n, &["分钟", "分"]) {
        if (2..=240).contains(&n) && (n > 59 || 60 % n != 0) {
            let mut sched = make_schedule(ScheduleType::Interval, None, None, MissedPolicy::Skip);
            sched.interval_minutes = Some(n);
            return Some((sched, rest));
        }
    }

    None
}

fn try_parse_interval(text: &str, now: DateTime<FixedOffset>) -> Option<(Schedule, String)> {
    for (pos, _) in text.char_indices() {
        if !is_valid_char_boundary_prefix(text, pos) {
            continue;
        }
        if let Some((sched, after)) = try_interval_at(&text[pos..], now) {
            return Some((sched, combine_rest(&text[..pos], after)));
        }
    }
    None
}

fn try_cron_at<'a>(slice: &'a str) -> Option<(Schedule, &'a str)> {
    // 1. 间隔分钟 / 小时：「每隔30分钟」「每15分钟」「每隔2小时」「每小时」
    if let Some(after_every) = consume_any_prefix(slice, &["每隔", "每"]) {
        if let Some(rest) = consume_any_prefix(after_every, &["个小时", "小时"]) {
            return Some((
                make_schedule(
                    ScheduleType::Cron,
                    Some("0 * * * *".to_string()),
                    None,
                    MissedPolicy::Skip,
                ),
                rest,
            ));
        }

        if let Some((n, after_n)) = consume_number_token(after_every) {
            if let Some(rest) = consume_any_prefix(after_n, &["分钟", "分"]) {
                if (1..=59).contains(&n) {
                    let expr = if n == 1 {
                        "* * * * *".to_string()
                    } else {
                        format!("*/{n} * * * *")
                    };
                    return Some((
                        make_schedule(ScheduleType::Cron, Some(expr), None, MissedPolicy::Skip),
                        rest,
                    ));
                }
            }
            if let Some(rest) = consume_any_prefix(after_n, &["个小时", "小时"]) {
                if (1..=23).contains(&n) {
                    let expr = if n == 1 {
                        "0 * * * *".to_string()
                    } else {
                        format!("0 */{n} * * *")
                    };
                    return Some((
                        make_schedule(ScheduleType::Cron, Some(expr), None, MissedPolicy::Skip),
                        rest,
                    ));
                }
            }
        }
    }

    // 2. 周期 + 明确时刻（支持每天/工作日/周末/每周/每月/每年 + 同分钟多时刻如「每天早上9点和晚上8点」）
    let mut holiday_mode = HolidayMode::None;
    let mut monthly_last_day = false;
    let mut month_field = "*".to_string();
    let (dom, dow, missed, after_period) = if let Some(rest) = consume_any_prefix(
        slice,
        &[
            "每个法定工作日",
            "法定工作日",
            "调休工作日",
            "中国工作日",
        ],
    ) {
        holiday_mode = HolidayMode::CnWorkday;
        ("*".to_string(), "*".to_string(), MissedPolicy::Skip, rest)
    } else if let Some(rest) = consume_any_prefix(
        slice,
        &[
            "每个工作日",
            "工作日",
            "每周一到周五",
            "每周一至周五",
            "周一到周五",
            "周一至周五",
        ],
    ) {
        ("*".to_string(), "1-5".to_string(), MissedPolicy::Skip, rest)
    } else if let Some(rest) = consume_any_prefix(
        slice,
        &["每周末", "周末", "每周六日", "每周六和周日", "周六日"],
    ) {
        ("*".to_string(), "6,0".to_string(), MissedPolicy::Skip, rest)
    } else if let Some(rest) = consume_any_prefix(slice, &["每天", "每日"]) {
        ("*".to_string(), "*".to_string(), MissedPolicy::Skip, rest)
    } else if let Some(after_week) = consume_any_prefix(slice, &["每星期", "每礼拜", "每周"]) {
        let (dows, rest) = consume_weekday_list(after_week)?;
        ("*".to_string(), dows, MissedPolicy::CatchUpOnce, rest)
    } else if let Some(rest) = consume_any_prefix(slice, &["每个月底", "每月底", "月底"]) {
        monthly_last_day = true;
        ("*".to_string(), "*".to_string(), MissedPolicy::CatchUpOnce, rest)
    } else if let Some(after_year) = consume_any_prefix(slice, &["每年的", "每年"]) {
        let (mon, after_mon) = consume_number_token(after_year)?;
        if !(1..=12).contains(&mon) {
            return None;
        }
        let after_mon_sep = consume_any_prefix(after_mon, &["月"])?;
        let (day, after_day) = consume_number_token(after_mon_sep)?;
        if !(1..=31).contains(&day) || NaiveDate::from_ymd_opt(2024, mon, day).is_none() {
            return None;
        }
        let rest = consume_any_prefix(after_day, &["号", "日"])?;
        month_field = mon.to_string();
        (day.to_string(), "*".to_string(), MissedPolicy::CatchUpOnce, rest)
    } else if let Some(after_month) = consume_any_prefix(slice, &["每月", "每个月"]) {
        if let Some(rest) = consume_any_prefix(after_month, &["最后一天", "的最后一天", "月底"])
        {
            monthly_last_day = true;
            ("*".to_string(), "*".to_string(), MissedPolicy::CatchUpOnce, rest)
        } else {
            let (day, after_day) = consume_number_token(after_month)?;
            if !(1..=31).contains(&day) {
                return None;
            }
            let rest = consume_any_prefix(after_day, &["号", "日"])?;
            (day.to_string(), "*".to_string(), MissedPolicy::CatchUpOnce, rest)
        }
    } else {
        return None;
    };

    let (first_hour, min, mut after_clock) = consume_period_and_clock(after_period, None)?;
    let mut hours = vec![first_hour];
    let mut cur_period = match first_hour {
        0..=5 => Some(DayPeriod::Dawn),
        6..=11 => Some(DayPeriod::Morning),
        12..=13 => Some(DayPeriod::Noon),
        14..=17 => Some(DayPeriod::Afternoon),
        _ => Some(DayPeriod::Evening),
    };
    while let Some(after_sep) = consume_any_prefix(after_clock, &["和", "及", "与", "、", "，", ","])
    {
        let explicit_p = consume_period(after_sep).map(|(p, _)| p);
        if let Some((next_h, next_m, after_next)) = consume_period_and_clock(after_sep, cur_period)
        {
            if next_m != min {
                break;
            }
            if let Some(ep) = explicit_p {
                cur_period = Some(ep);
            }
            if !hours.contains(&next_h) {
                hours.push(next_h);
            }
            after_clock = after_next;
        } else {
            break;
        }
    }
    hours.sort_unstable();
    hours.dedup();
    let hours_field = hours
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(",");
    let expr = format!("{min} {hours_field} {dom} {month_field} {dow}");
    let mut sched = make_schedule(ScheduleType::Cron, Some(expr), None, missed);
    sched.holiday_mode = holiday_mode;
    sched.monthly_last_day = monthly_last_day;
    Some((sched, after_clock))
}

fn try_parse_cron(text: &str) -> Option<(Schedule, String)> {
    for (pos, _) in text.char_indices() {
        if !is_valid_char_boundary_prefix(text, pos) {
            continue;
        }
        if let Some((sched, after)) = try_cron_at(&text[pos..]) {
            return Some((sched, combine_rest(&text[..pos], after)));
        }
    }
    None
}

/// 尝试在位置 pos 解析绝对单次时间（例如「今天/明天/今晚/后天 + 时刻」或「19点」或「明早」）
fn try_once_absolute_at<'a>(
    slice: &'a str,
    now: DateTime<FixedOffset>,
) -> Option<(Schedule, &'a str)> {
    let mut explicit_date: Option<NaiveDate> = None;
    let mut default_period: Option<DayPeriod> = None;
    let mut cursor = slice;
    let mut has_explicit_date = false;

    if let Some(rest) = consume_any_prefix(cursor, &["大后天"]) {
        explicit_date = Some(now.date_naive() + Duration::days(3));
        has_explicit_date = true;
        cursor = rest;
    } else if let Some(rest) = consume_any_prefix(cursor, &["后天"]) {
        explicit_date = Some(now.date_naive() + Duration::days(2));
        has_explicit_date = true;
        cursor = rest;
    } else if let Some(rest) = consume_any_prefix(cursor, &["明早"]) {
        explicit_date = Some(now.date_naive() + Duration::days(1));
        default_period = Some(DayPeriod::Morning);
        has_explicit_date = true;
        cursor = rest;
    } else if let Some(rest) = consume_any_prefix(cursor, &["明晚"]) {
        explicit_date = Some(now.date_naive() + Duration::days(1));
        default_period = Some(DayPeriod::Evening);
        has_explicit_date = true;
        cursor = rest;
    } else if let Some(rest) = consume_any_prefix(cursor, &["明天", "明日"]) {
        explicit_date = Some(now.date_naive() + Duration::days(1));
        has_explicit_date = true;
        cursor = rest;
    } else if let Some(rest) = consume_any_prefix(cursor, &["今早"]) {
        explicit_date = Some(now.date_naive());
        default_period = Some(DayPeriod::Morning);
        has_explicit_date = true;
        cursor = rest;
    } else if let Some(rest) = consume_any_prefix(cursor, &["今晚"]) {
        explicit_date = Some(now.date_naive());
        default_period = Some(DayPeriod::Evening);
        has_explicit_date = true;
        cursor = rest;
    } else if let Some(rest) = consume_any_prefix(cursor, &["今天", "今日"]) {
        explicit_date = Some(now.date_naive());
        has_explicit_date = true;
        cursor = rest;
    } else if let Some(after_nm) = consume_any_prefix(cursor, &["下个月", "下月"]) {
        let cur = now.date_naive();
        let (ny, nm) = if cur.month() == 12 {
            (cur.year() + 1, 1)
        } else {
            (cur.year(), cur.month() + 1)
        };
        if let Some(after_last) = consume_any_prefix(after_nm, &["最后一天", "月底"]) {
            let (yy, mm) = if nm == 12 { (ny + 1, 1) } else { (ny, nm + 1) };
            let last = NaiveDate::from_ymd_opt(yy, mm, 1).and_then(|d| d.pred_opt())?;
            explicit_date = Some(last);
            has_explicit_date = true;
            cursor = after_last;
        } else if let Some((day, after_d)) = consume_number_token(after_nm) {
            if let Some(after_day) = consume_any_prefix(after_d, &["号", "日"]) {
                explicit_date = NaiveDate::from_ymd_opt(ny, nm, day);
                if explicit_date.is_some() {
                    has_explicit_date = true;
                    cursor = after_day;
                }
            }
        }
    } else if let Some(after_ww) = consume_any_prefix(cursor, &["下下周", "下下星期", "下下礼拜"])
    {
        if let Some(ch) = after_ww.chars().next() {
            if let Some(wd) = parse_weekday_char(ch) {
                let today = now.date_naive();
                let monday = today - Duration::days(i64::from(today.weekday().num_days_from_monday()));
                explicit_date = Some(monday + Duration::days(14 + i64::from(wd)));
                has_explicit_date = true;
                cursor = &after_ww[ch.len_utf8()..];
            }
        }
    } else if let Some(after_w) = consume_any_prefix(cursor, &["下周", "下星期", "下礼拜"]) {
        if let Some(ch) = after_w.chars().next() {
            if let Some(wd) = parse_weekday_char(ch) {
                let today = now.date_naive();
                let monday = today - Duration::days(i64::from(today.weekday().num_days_from_monday()));
                explicit_date = Some(monday + Duration::days(7 + i64::from(wd)));
                has_explicit_date = true;
                cursor = &after_w[ch.len_utf8()..];
            }
        }
    } else if let Some((month, after_m)) = consume_number_token(cursor) {
        if (1..=12).contains(&month) {
            if let Some(after_yue) = after_m.strip_prefix('月') {
                if let Some((day, after_d)) = consume_number_token(after_yue) {
                    if let Some(after_day) = consume_any_prefix(after_d, &["号", "日"]) {
                        let year = chrono::Datelike::year(&now);
                        if let Some(date_cur) = NaiveDate::from_ymd_opt(year, month, day) {
                            explicit_date = Some(if date_cur < now.date_naive() {
                                NaiveDate::from_ymd_opt(year + 1, month, day).unwrap_or(date_cur)
                            } else {
                                date_cur
                            });
                            has_explicit_date = true;
                            cursor = after_day;
                        }
                    }
                }
            }
        }
    }

    // 尝试解析「H点 / HH:MM」；对于带默时段的「明早/明晚/今晚」，若未跟时刻则给常用默认点位
    let (hour, min, after_time) = match consume_period_and_clock(cursor, default_period) {
        Some(res) => res,
        None => {
            if matches!(default_period, Some(DayPeriod::Morning | DayPeriod::Evening))
                && !cursor.trim().is_empty()
            {
                let h = if default_period == Some(DayPeriod::Morning) {
                    9
                } else {
                    20
                };
                (h, 0, cursor)
            } else {
                return None;
            }
        }
    };

    let time = NaiveTime::from_hms_opt(hour, min, 0)?;
    let mut target_date = explicit_date.unwrap_or_else(|| now.date_naive());
    let mut dt = now
        .offset()
        .from_local_datetime(&target_date.and_time(time))
        .single()?;

    if !has_explicit_date && dt <= now {
        target_date += Duration::days(1);
        dt = now
            .offset()
            .from_local_datetime(&target_date.and_time(time))
            .single()?;
    }

    if dt <= now {
        return None;
    }

    Some((
        make_schedule(ScheduleType::Once, None, Some(dt), MissedPolicy::CatchUpOnce),
        after_time,
    ))
}

fn try_parse_once_absolute(text: &str, now: DateTime<FixedOffset>) -> Option<(Schedule, String)> {
    for (pos, _) in text.char_indices() {
        if !is_valid_char_boundary_prefix(text, pos) {
            continue;
        }
        if let Some((sched, after)) = try_once_absolute_at(&text[pos..], now) {
            return Some((sched, combine_rest(&text[..pos], after)));
        }
    }
    None
}

fn trim_leading_fillers(mut s: &str) -> &str {
    const PREFIXES: &[&str] = &[
        "，", ",", "。", ".", "：", ":", "、", "的", "时候", "准时", "定时", "自动", "请", "帮我",
        "给我",
    ];
    loop {
        s = s.trim_start();
        let mut changed = false;
        for p in PREFIXES {
            if let Some(rest) = s.strip_prefix(p) {
                s = rest;
                changed = true;
                break;
            }
        }
        if !changed {
            return s;
        }
    }
}

fn trim_trailing_punct(mut s: &str) -> &str {
    loop {
        let trimmed = s.trim_end_matches(|c: char| {
            c.is_whitespace() || matches!(c, '，' | ',' | '。' | '；' | ';' | '！' | '!' | '、')
        });
        if trimmed.len() == s.len() {
            return trimmed;
        }
        s = trimmed;
    }
}

fn strip_notify_lead(mut s: &str) -> String {
    const LEADS: &[&str] = &[
        "提醒我一下",
        "提醒我",
        "通知我",
        "提醒",
        "叫我",
        "记得",
        "别忘了",
        "帮我",
        "请",
        "去",
    ];
    loop {
        s = trim_leading_fillers(s);
        let mut matched = false;
        for kw in LEADS {
            if let Some(rest) = s.strip_prefix(kw) {
                s = rest;
                matched = true;
                break;
            }
        }
        if !matched {
            break;
        }
    }
    trim_trailing_punct(s).to_string()
}

/// 知名 Web 站点后缀强制映射（当用户明确说「打开 xxx 官网/网页/网站」时优先输出完整 URL）
fn map_known_web_alias(name: &str) -> Option<&'static str> {
    match name.trim().to_ascii_lowercase().as_str() {
        "gemini" | "google gemini" => Some("https://gemini.google.com"),
        "aistudio" | "ai studio" | "google ai studio" => Some("https://aistudio.google.com"),
        "chatgpt" => Some("https://chatgpt.com"),
        "claude" => Some("https://claude.ai"),
        "deepseek" => Some("https://chat.deepseek.com"),
        "kimi" => Some("https://kimi.moonshot.cn"),
        "豆包" | "doubao" => Some("https://www.doubao.com"),
        "github" => Some("https://github.com"),
        "b站" | "bilibili" | "哔哩哔哩" => Some("https://www.bilibili.com"),
        "youtube" | "油管" => Some("https://www.youtube.com"),
        "知乎" | "zhihu" => Some("https://www.zhihu.com"),
        "百度" | "baidu" => Some("https://www.baidu.com"),
        "谷歌" | "google" => Some("https://www.google.com"),
        "notion" => Some("https://www.notion.so"),
        "figma" => Some("https://www.figma.com"),
        _ => None,
    }
}

fn clean_open_target(raw: &str) -> Option<(String, String)> {
    let mut s = trim_trailing_punct(trim_leading_fillers(raw))
        .trim_matches(|c| matches!(c, '"' | '\'' | '「' | '」' | '《' | '》'))
        .trim()
        .to_string();

    if s.is_empty() {
        return None;
    }

    // 明确带网页/官网后缀且命中 Web 别名时直接产出 https URL
    for web_suffix in ["官网", "网页版", "网页", "网站", "页面"] {
        if let Some(stripped) = s.strip_suffix(web_suffix) {
            let core = stripped.trim();
            if let Some(url) = map_known_web_alias(core) {
                return Some((url.to_string(), core.to_string()));
            }
            if !core.is_empty() {
                s = core.to_string();
                break;
            }
        }
    }

    // 去掉「Gemini 应用」「微信客户端」等冗余修饰词，保留干净程序名
    for app_suffix in ["应用程序", "桌面应用", "应用", "客户端", "软件", "程序"] {
        if let Some(stripped) = s.strip_suffix(app_suffix) {
            let core = stripped.trim();
            if !core.is_empty() {
                s = core.to_string();
                break;
            }
        }
    }

    let display = if let Some(rest) = s
        .strip_prefix("https://")
        .or_else(|| s.strip_prefix("http://"))
    {
        rest.split('/').next().unwrap_or(&s).to_string()
    } else {
        s.clone()
    };

    Some((s, display))
}

fn looks_like_direct_target(s: &str) -> bool {
    let lower = s.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return !s.chars().any(char::is_whitespace);
    }
    // Windows 盘符路径，如 C:\Users\... 或 D:/Work
    let bytes = s.as_bytes();
    if bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/')
    {
        return true;
    }
    // 裸域名，如 github.com、aistudio.google.com
    if !s.chars().any(char::is_whitespace) && s.contains('.') {
        let host = s.split('/').next().unwrap_or("");
        return [
            ".com", ".cn", ".org", ".net", ".io", ".ai", ".dev", ".app", ".tv", ".co", ".me",
        ]
        .iter()
        .any(|tld| host.to_ascii_lowercase().ends_with(tld));
    }
    false
}

fn truncate_title(s: &str, max_chars: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= max_chars {
        s.to_string()
    } else {
        let head: String = chars[..max_chars].iter().collect();
        format!("{head}…")
    }
}

fn parse_single_open(rest: &str) -> Option<(String, Action)> {
    for kw in ["打开", "启动", "开启"] {
        if let Some(after) = rest.strip_prefix(kw) {
            let (target, display) = clean_open_target(after)?;
            if target.chars().count() > 240 {
                return None;
            }
            let title = truncate_title(&format!("打开 {display}"), 24);
            return Some((title, Action::Open { target }));
        }
    }

    if looks_like_direct_target(rest) {
        let (target, display) = clean_open_target(rest)?;
        let title = truncate_title(&format!("打开 {display}"), 24);
        return Some((title, Action::Open { target }));
    }

    None
}

fn parse_actions_and_title(raw_rest: &str) -> Option<(String, Vec<Action>)> {
    let cleaned = trim_trailing_punct(trim_leading_fillers(raw_rest));
    if cleaned.is_empty() {
        return None;
    }

    // 1. 尝试识别「提醒 + 并打开」双动作
    const DUAL_SEPS: &[&str] = &[
        "并打开",
        "，并打开",
        ",并打开",
        "，打开",
        ",打开",
        "然后打开",
        "并启动",
        "，启动",
        ",启动",
        "然后启动",
    ];
    for sep in DUAL_SEPS {
        if let Some((left, right)) = cleaned.split_once(sep) {
            let msg = strip_notify_lead(left);
            if let Some((target, display)) = clean_open_target(right) {
                let notify_msg = if msg.is_empty() {
                    format!("即将打开 {display}")
                } else {
                    msg
                };
                let title = truncate_title(&format!("{notify_msg} · 打开 {display}"), 24);
                return Some((
                    title,
                    vec![
                        Action::Notify {
                            message: notify_msg,
                            sound: true,
                        },
                        Action::Open { target },
                    ],
                ));
            }
        }
    }

    // 2. 单一「打开 / 启动」动作
    if let Some((title, open_action)) = parse_single_open(cleaned) {
        return Some((title, vec![open_action]));
    }

    // 3. 兜底为桌面提醒动作
    let msg = strip_notify_lead(cleaned);
    let final_msg = if msg.is_empty() {
        cleaned.to_string()
    } else {
        msg
    };
    let title = truncate_title(&final_msg, 24);
    Some((
        title,
        vec![Action::Notify {
            message: final_msg,
            sound: true,
        }],
    ))
}

/// 识别输入中的模糊时间待办（如“等下开会”、“待会拿东西”、“稍后拿快递”），引导用户选择倒计时或具体时刻
fn try_parse_fuzzy_todo(input: &str, now: DateTime<FixedOffset>) -> Option<ParsedTaskPreview> {
    let trimmed = input.trim();
    if trimmed.chars().count() < 3 || trimmed.chars().count() > 60 {
        return None;
    }

    // 若包含明确计时数字或日期/周期锚点，交给常规分支或大模型处理，避免截胡
    const EXPLICIT_HINTS: &[&str] = &[
        "每天", "每日", "每周", "工作日", "周末", "每隔", "小时", "分钟", "秒", "明天", "后天",
        "大后天", "昨天", "前天", "今天", "今晚", "明晚", "明早", "点", ":", "：", "月", "周",
        "星期", "下周",
    ];
    if EXPLICIT_HINTS.iter().any(|k| trimmed.contains(k))
        || trimmed.chars().any(|c| c.is_ascii_digit())
    {
        return None;
    }

    const FUZZY_PREFIXES: &[&str] = &[
        "等一下", "等会儿", "等会", "等下", "待会儿", "待会", "一会儿", "一会", "过会儿",
        "过会", "过一下", "稍后", "回头", "晚一点", "晚点", "忙完", "马上",
    ];
    const CLARIFY_TRIGGERS: &[&str] = &["提醒我", "提醒一下", "别忘了", "别忘", "记得"];

    let mut matched_fuzzy = false;
    let mut rest = trimmed.to_string();

    for p in FUZZY_PREFIXES {
        if let Some(after) = rest.strip_prefix(p) {
            matched_fuzzy = true;
            rest = after.trim().to_string();
            break;
        }
    }
    if !matched_fuzzy {
        for p in FUZZY_PREFIXES {
            if rest.contains(p) {
                matched_fuzzy = true;
                rest = rest.replace(p, "");
                break;
            }
        }
    }
    if !matched_fuzzy {
        for p in CLARIFY_TRIGGERS {
            if let Some(after) = rest.strip_prefix(p) {
                matched_fuzzy = true;
                rest = after.trim().to_string();
                break;
            }
        }
    }
    if !matched_fuzzy {
        return None;
    }

    let lead_stripped = strip_notify_lead(&rest);
    let cleaned = trim_trailing_punct(trim_leading_fillers(lead_stripped.as_str()));
    if cleaned.chars().count() < 2 {
        return None;
    }

    let (title, actions) = parse_actions_and_title(&cleaned)?;
    let reason = "包含模糊时间，请选择倒计时或指定具体几点提醒".to_string();
    let mut task = Task {
        id: String::new(),
        title,
        enabled: true,
        source: TaskSource::Manual,
        status: TaskStatus::PendingConfirm,
        fingerprint: None,
        schedule: make_schedule(ScheduleType::Once, None, None, MissedPolicy::Skip),
        condition: None,
        actions,
        state: TaskState {
            created_at: Some(now),
            ..Default::default()
        },
        suggest_reason: Some(reason.clone()),
        category: Some(crate::models::ReminderCategory::FuzzyTodo),
        companion_run_at: None,
        group_id: None,
        quota_brand_key: None,
        needs_time_clarification: true,
        priority: None,
        provenance: Some(TaskProvenance {
            captured_at: Some(now),
            source_label: source_display_label(TaskSource::Manual).to_string(),
            app_or_window: None,
            source_url: None,
            matched_snippet: clip_snippet(trimmed, 180),
            rule_reason: Some(reason),
        }),
    };

    validate_and_prepare_task(&mut task, now).ok()?;
    Some(ParsedTaskPreview {
        summary: format!("待定时间 · {}（选倒计时或具体时刻）", task.title),
        task,
        next_runs: Vec::new(),
        source: "local".to_string(),
        needs_time_clarification: true,
        extra_tasks: Vec::new(),
    })
}

fn is_wellness_interval_text(s: &str) -> bool {
    const WELLNESS_KWS: &[&str] = &[
        "喝水",
        "饮水",
        "补水",
        "护眼",
        "远眺",
        "放松眼睛",
        "眨眼",
        "眼保健操",
        "休息",
        "站立",
        "起身",
        "伸懒腰",
        "活动",
        "久坐",
    ];
    WELLNESS_KWS.iter().any(|kw| s.contains(kw))
}

fn extract_inline_lead_minutes(rest: &str) -> Option<(i64, String)> {
    for (pos, _) in rest.char_indices() {
        let slice = &rest[pos..];
        let Some(after_lead) = slice.strip_prefix("提前") else {
            continue;
        };
        let (mins, after_dur) = if let Some(after_half) =
            consume_any_prefix(after_lead, &["半个小时", "半小时"])
        {
            (30i64, after_half)
        } else if let Some((n, after_n)) = consume_extended_number_token(after_lead) {
            if let Some(r) = consume_any_prefix(after_n, &["分钟", "分"]) {
                (i64::from(n), r)
            } else if let Some(r) = consume_any_prefix(after_n, &["个小时", "小时"]) {
                (i64::from(n) * 60, r)
            } else {
                continue;
            }
        } else {
            continue;
        };

        if !(1..=1440).contains(&mins) {
            continue;
        }
        let after_notify = consume_any_prefix(
            after_dur.trim_start(),
            &["提醒我", "通知我", "叫我", "提醒"],
        )
        .unwrap_or(after_dur);
        return Some((mins, combine_rest(&rest[..pos], after_notify)));
    }
    None
}

/// 纯本地 0 Token 规则引擎：高精度匹配高频中文定时提醒与打开指令，未命中则返回 None 回退 LLM
pub fn try_parse_local(
    input: &str,
    now: DateTime<FixedOffset>,
) -> Option<ParsedTaskPreview> {
    let trimmed = input.trim();
    if trimmed.is_empty() || trimmed.starts_with('/') {
        return None;
    }
    if has_complex_fallback_marker(trimmed) {
        return None;
    }

    let Some((mut schedule, mut rest)) = try_parse_relative(trimmed, now)
        .or_else(|| try_parse_interval(trimmed, now))
        .or_else(|| try_parse_cron(trimmed))
        .or_else(|| try_parse_once_absolute(trimmed, now))
    else {
        return try_parse_fuzzy_todo(trimmed, now);
    };

    if matches!(
        schedule.schedule_type,
        ScheduleType::Cron | ScheduleType::Interval
    ) {
        for kw in ["跳过节假日", "节假日跳过", "遇节假日跳过", "法定节假日跳过"] {
            if rest.contains(kw) {
                if schedule.holiday_mode == HolidayMode::None {
                    schedule.holiday_mode = HolidayMode::CnSkipHoliday;
                }
                rest = rest.replace(kw, " ");
            }
        }
    }

    let mut companion_run_at: Option<DateTime<FixedOffset>> = None;
    let mut lead_suffix_mins: Option<i64> = None;
    if schedule.schedule_type == ScheduleType::Once {
        if let Some((lead_mins, cleaned_rest)) = extract_inline_lead_minutes(&rest) {
            if let Some(event_dt) = schedule.run_at {
                let lead_dt = event_dt - Duration::minutes(lead_mins);
                if lead_dt > now {
                    schedule.run_at = Some(lead_dt);
                    companion_run_at = Some(event_dt);
                    lead_suffix_mins = Some(lead_mins);
                    rest = cleaned_rest;
                }
            }
        }
    }

    if schedule.schedule_type == ScheduleType::Interval
        && schedule.interval_minutes.unwrap_or(60) <= 240
        && is_wellness_interval_text(&rest)
    {
        schedule.skip_when_afk = true;
    }

    let (mut title, actions) = parse_actions_and_title(&rest)?;
    if let Some(lm) = lead_suffix_mins {
        title = truncate_title(&format!("{title}（提前{lm}分钟）"), 32);
    }

    let mut task = Task {
        id: String::new(),
        title,
        enabled: true,
        source: TaskSource::Manual,
        status: TaskStatus::Active,
        fingerprint: None,
        schedule,
        condition: None,
        actions,
        state: TaskState::default(),
        suggest_reason: None,
        category: None,
        companion_run_at,
        group_id: None,
        quota_brand_key: None,
        needs_time_clarification: false,
        priority: None,
        provenance: Some(TaskProvenance {
            captured_at: Some(now),
            source_label: source_display_label(TaskSource::Manual).to_string(),
            app_or_window: None,
            source_url: None,
            matched_snippet: clip_snippet(trimmed, 180),
            rule_reason: Some("本地零 Token 规则解析".to_string()),
        }),
    };

    let next_runs = validate_and_prepare_task(&mut task, now).ok()?;

    let sched_desc = match task.schedule.schedule_type {
        ScheduleType::Once => "单次任务".to_string(),
        ScheduleType::Cron => format!("循环 ({})", task.schedule.expr.as_deref().unwrap_or("")),
        ScheduleType::Interval => format!(
            "每隔 {} 分钟",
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

    Some(ParsedTaskPreview {
        task,
        next_runs,
        summary: format!("{sched_desc} · 动作：{}", action_desc.join(" → ")),
        source: "local".to_string(),
        needs_time_clarification: false,
        extra_tasks: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now_fixed() -> DateTime<FixedOffset> {
        DateTime::parse_from_rfc3339("2026-11-19T14:00:00+08:00").unwrap()
    }

    #[test]
    fn parses_relative_minutes_and_half_hour() {
        let p1 = try_parse_local("20分钟后提醒我喝水", now_fixed()).expect("应本地解析");
        assert_eq!(p1.source, "local");
        assert_eq!(
            p1.task.schedule.run_at.unwrap().to_rfc3339(),
            "2026-11-19T14:20:00+08:00"
        );
        assert_eq!(
            p1.task.actions,
            vec![Action::Notify {
                message: "喝水".to_string(),
                sound: true
            }]
        );

        let p2 = try_parse_local("半小时后休息一下", now_fixed()).expect("应本地解析半小时后");
        assert_eq!(
            p2.task.schedule.run_at.unwrap().to_rfc3339(),
            "2026-11-19T14:30:00+08:00"
        );

        let p3 = try_parse_local("1小时30分钟后提醒我拿快递", now_fixed()).expect("应支持小时+分钟");
        assert_eq!(
            p3.task.schedule.run_at.unwrap().to_rfc3339(),
            "2026-11-19T15:30:00+08:00"
        );
    }

    #[test]
    fn parses_absolute_open_gemini_and_cleans_app_suffix() {
        let p = try_parse_local("19点打开 Gemini 应用", now_fixed()).expect("应本地解析 19点打开");
        assert_eq!(p.source, "local");
        assert_eq!(p.task.title, "打开 Gemini");
        assert_eq!(
            p.task.schedule.run_at.unwrap().to_rfc3339(),
            "2026-11-19T19:00:00+08:00"
        );
        assert_eq!(
            p.task.actions,
            vec![Action::Open {
                target: "Gemini".to_string()
            }]
        );

        // 若当前已过 10 点且没写今天/明天，自动排到明天 10:00
        let p_next = try_parse_local("10点提醒我开会", now_fixed()).expect("应自动顺延明天");
        assert_eq!(
            p_next.task.schedule.run_at.unwrap().to_rfc3339(),
            "2026-11-20T10:00:00+08:00"
        );

        // 今晚8点 -> 20:00
        let p_tonight = try_parse_local("今晚8点提醒我写周报", now_fixed()).expect("应解析今晚8点");
        assert_eq!(
            p_tonight.task.schedule.run_at.unwrap().to_rfc3339(),
            "2026-11-19T20:00:00+08:00"
        );

        // 显式月日 -> 今年或明年未来日期
        let p_date = try_parse_local("12月25日早上9点提醒我圣诞活动", now_fixed()).expect("应解析12月25日");
        assert_eq!(
            p_date.task.schedule.run_at.unwrap().to_rfc3339(),
            "2026-12-25T09:00:00+08:00"
        );
    }

    #[test]
    fn parses_cron_daily_workday_weekday_and_interval() {
        let p1 = try_parse_local("每天早上8点半吃维生素", now_fixed()).expect("每天");
        assert_eq!(p1.task.schedule.schedule_type, ScheduleType::Cron);
        assert_eq!(p1.task.schedule.expr.as_deref(), Some("30 8 * * *"));

        let p2 = try_parse_local("工作日9点打开 GitHub", now_fixed()).expect("工作日");
        assert_eq!(p2.task.schedule.expr.as_deref(), Some("0 9 * * 1-5"));
        assert_eq!(
            p2.task.actions,
            vec![Action::Open {
                target: "GitHub".to_string()
            }]
        );

        let p3 = try_parse_local("每周一三五晚上8点提醒我健身", now_fixed()).expect("每周多天");
        assert_eq!(p3.task.schedule.expr.as_deref(), Some("0 20 * * 1,3,5"));

        let p4 = try_parse_local("每隔30分钟提醒我起身活动", now_fixed()).expect("每隔30分钟");
        assert_eq!(p4.task.schedule.expr.as_deref(), Some("*/30 * * * *"));

        let p5 = try_parse_local("每个法定工作日9点提醒我报工", now_fixed()).expect("法定工作日");
        assert_eq!(p5.task.schedule.expr.as_deref(), Some("0 9 * * *"));
        assert_eq!(p5.task.schedule.holiday_mode, HolidayMode::CnWorkday);

        let p6 = try_parse_local("每天早上9点跳过节假日提醒我打卡", now_fixed()).expect("跳过节假日");
        assert_eq!(p6.task.schedule.expr.as_deref(), Some("0 9 * * *"));
        assert_eq!(p6.task.schedule.holiday_mode, HolidayMode::CnSkipHoliday);
    }

    #[test]
    fn parses_dual_notify_and_open_action() {
        let p = try_parse_local(
            "每天晚上8点提醒我创作并打开 https://aistudio.google.com",
            now_fixed(),
        )
        .expect("双动作应本地解析");
        assert_eq!(p.task.schedule.expr.as_deref(), Some("0 20 * * *"));
        assert_eq!(
            p.task.actions,
            vec![
                Action::Notify {
                    message: "创作".to_string(),
                    sound: true
                },
                Action::Open {
                    target: "https://aistudio.google.com".to_string()
                }
            ]
        );
    }

    #[test]
    fn returns_none_for_complex_cli_or_ambiguous_inputs() {
        assert!(try_parse_local(
            "每周一到周五晚上8点打开 AI Studio 并运行 harness --headless",
            now_fixed()
        )
        .is_none());
        assert!(try_parse_local("下个月第一个周三跳过节假日提醒我报税", now_fixed()).is_none());
        assert!(try_parse_local("每天记得多喝水", now_fixed()).is_none());
    }

    #[test]
    fn parses_fuzzy_todo_inputs_for_clarification() {
        let p1 = try_parse_local("等下开会", now_fixed()).expect("等下开会应进入模糊时间询问");
        assert!(p1.needs_time_clarification);
        assert!(p1.task.needs_time_clarification);
        assert_eq!(p1.task.title, "开会");
        assert_eq!(p1.task.status, TaskStatus::PendingConfirm);
        assert!(p1.task.schedule.run_at.is_none());
        assert!(p1.task.provenance.is_some());

        let p2 = try_parse_local("待会拿东西", now_fixed()).expect("待会拿东西应进入模糊时间询问");
        assert!(p2.needs_time_clarification);
        assert_eq!(p2.task.title, "拿东西");

        let p3 = try_parse_local("提醒我拿东西", now_fixed()).expect("无时间动作提醒应进入模糊时间询问");
        assert!(p3.needs_time_clarification);
        assert_eq!(p3.task.title, "拿东西");
    }

    #[test]
    fn parses_interval_window_monthly_last_day_next_month_and_lead_reminders() {
        // 1. 工作日时段窗口 + 每小时 + 久坐喝水自动开启 AFK 跳过
        let p_drink = try_parse_local("工作日 9点到18点每小时喝水", now_fixed())
            .expect("工作日时段每小时喝水");
        assert_eq!(p_drink.task.schedule.schedule_type, ScheduleType::Interval);
        assert_eq!(p_drink.task.schedule.interval_minutes, Some(60));
        assert_eq!(p_drink.task.schedule.expr.as_deref(), Some("1-5"));
        assert_eq!(
            p_drink.task.schedule.active_start_hhmm.as_deref(),
            Some("09:00")
        );
        assert_eq!(
            p_drink.task.schedule.active_end_hhmm.as_deref(),
            Some("18:00")
        );
        assert!(p_drink.task.schedule.skip_when_afk);
        assert_eq!(p_drink.task.title, "喝水");

        // 2. 时段 + 非整除 45 分钟护眼
        let p_eye = try_parse_local("9:00到18:00 每隔45分钟护眼", now_fixed())
            .expect("45分钟护眼");
        assert_eq!(p_eye.task.schedule.schedule_type, ScheduleType::Interval);
        assert_eq!(p_eye.task.schedule.interval_minutes, Some(45));
        assert!(p_eye.task.schedule.skip_when_afk);

        // 3. 每隔 3 天浇花
        let p_water = try_parse_local("每隔3天浇花", now_fixed()).expect("每隔3天浇花");
        assert_eq!(p_water.task.schedule.schedule_type, ScheduleType::Interval);
        assert_eq!(p_water.task.schedule.interval_minutes, Some(4320));
        assert!(!p_water.task.schedule.skip_when_afk);

        // 4. 每两周周五下午 4 点产品双周会
        let p_biweekly = try_parse_local("每两周周五下午4点产品双周会", now_fixed())
            .expect("每两周周五");
        assert_eq!(p_biweekly.task.schedule.schedule_type, ScheduleType::Interval);
        assert_eq!(p_biweekly.task.schedule.interval_minutes, Some(20_160));
        assert_eq!(
            p_biweekly.task.schedule.run_at.unwrap().to_rfc3339(),
            "2026-11-20T16:00:00+08:00"
        );

        // 5. 每月最后一天 18 点提交报销
        let p_last = try_parse_local("每月最后一天18点提交报销", now_fixed())
            .expect("每月最后一天");
        assert_eq!(p_last.task.schedule.schedule_type, ScheduleType::Cron);
        assert!(p_last.task.schedule.monthly_last_day);
        assert_eq!(
            p_last.next_runs[0].to_rfc3339(),
            "2026-11-30T18:00:00+08:00"
        );

        // 6. 下个月 5 号 & 下周五 & 下下周一（now = 2026-11-19 周四）
        let p_nm = try_parse_local("下个月5号10点交房租", now_fixed()).expect("下个月5号");
        assert_eq!(
            p_nm.task.schedule.run_at.unwrap().to_rfc3339(),
            "2026-12-05T10:00:00+08:00"
        );
        let p_nw = try_parse_local("下周五15点周会", now_fixed()).expect("下周五");
        assert_eq!(
            p_nw.task.schedule.run_at.unwrap().to_rfc3339(),
            "2026-11-27T15:00:00+08:00"
        );
        let p_nnw = try_parse_local("下下周一9点提交预算", now_fixed()).expect("下下周一");
        assert_eq!(
            p_nnw.task.schedule.run_at.unwrap().to_rfc3339(),
            "2026-11-30T09:00:00+08:00"
        );

        // 7. 明天下午3点开会 提前30分钟提醒 -> 14:30 主提醒 + 15:00 伴生准点
        let p_lead = try_parse_local("明天下午3点开会 提前30分钟提醒", now_fixed())
            .expect("行内提前30分钟");
        assert_eq!(
            p_lead.task.schedule.run_at.unwrap().to_rfc3339(),
            "2026-11-20T14:30:00+08:00"
        );
        assert_eq!(
            p_lead.task.companion_run_at.unwrap().to_rfc3339(),
            "2026-11-20T15:00:00+08:00"
        );
    }

    #[test]
    fn parses_annual_and_multi_hour_cron_expressions() {
        let p_year = try_parse_local("每年10月12日早上9点提醒我纪念日", now_fixed())
            .expect("每年日期应本地解析");
        assert_eq!(p_year.task.schedule.schedule_type, ScheduleType::Cron);
        assert_eq!(p_year.task.schedule.expr.as_deref(), Some("0 9 12 10 *"));

        let p_multi = try_parse_local("每天早上9点和晚上8点吃药", now_fixed())
            .expect("单句同分钟多时刻应本地解析");
        assert_eq!(p_multi.task.schedule.schedule_type, ScheduleType::Cron);
        assert_eq!(p_multi.task.schedule.expr.as_deref(), Some("0 9,20 * * *"));

        let p_work_multi = try_parse_local("工作日 10:00、15:00 和 18:00 喝水", now_fixed())
            .expect("工作日多时刻应本地解析");
        assert_eq!(p_work_multi.task.schedule.expr.as_deref(), Some("0 10,15,18 * * 1-5"));
    }
}
