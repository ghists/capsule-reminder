use super::text_filters::is_llm_past_tense_line;
use chrono::{DateTime, Datelike, Duration as ChronoDuration, FixedOffset, NaiveDate};
use regex::Regex;
use std::sync::OnceLock;

fn parse_hour_token(tok: &str) -> Option<u32> {
    let t = tok.trim();
    if let Ok(n) = t.parse::<u32>() {
        return Some(n);
    }
    match t {
        "零" | "〇" => Some(0),
        "一" => Some(1),
        "二" | "两" => Some(2),
        "三" => Some(3),
        "四" => Some(4),
        "五" => Some(5),
        "六" => Some(6),
        "七" => Some(7),
        "八" => Some(8),
        "九" => Some(9),
        "十" => Some(10),
        "十一" => Some(11),
        "十二" => Some(12),
        _ => None,
    }
}

fn parse_english_month(mon: &str) -> Option<u32> {
    let low = mon.trim().trim_end_matches('.').to_ascii_lowercase();
    match low.as_str() {
        "jan" | "january" => Some(1),
        "feb" | "february" => Some(2),
        "mar" | "march" => Some(3),
        "apr" | "april" => Some(4),
        "may" => Some(5),
        "jun" | "june" => Some(6),
        "jul" | "july" => Some(7),
        "aug" | "august" => Some(8),
        "sep" | "sept" | "september" => Some(9),
        "oct" | "october" => Some(10),
        "nov" | "november" => Some(11),
        "dec" | "december" => Some(12),
        _ => None,
    }
}

pub(super) fn extract_quota_refresh_datetime(
    text: &str,
    now: DateTime<FixedOffset>,
) -> Option<(DateTime<FixedOffset>, String)> {
    static RE_ZH_COUNTDOWN: OnceLock<Regex> = OnceLock::new();
    static RE_ZH_COUNTDOWN_PREFIX: OnceLock<Regex> = OnceLock::new();
    static RE_EN_RESET_IN: OnceLock<Regex> = OnceLock::new();
    static RE_COMPACT_HM: OnceLock<Regex> = OnceLock::new();
    static RE_ZH_LABEL_DATE_TIME: OnceLock<Regex> = OnceLock::new();
    static RE_ZH_LABEL_TIME: OnceLock<Regex> = OnceLock::new();
    static RE_ZH_DATE_TIME_BEFORE_RESET: OnceLock<Regex> = OnceLock::new();
    static RE_EN_LABEL_TIME: OnceLock<Regex> = OnceLock::new();
    static RE_EN_RESET_AT: OnceLock<Regex> = OnceLock::new();
    static RE_EN_MONTH_DAY_TIME: OnceLock<Regex> = OnceLock::new();
    static RE_ZH_RESET_AT: OnceLock<Regex> = OnceLock::new();

    let re_zh_cd = RE_ZH_COUNTDOWN.get_or_init(|| {
        Regex::new(r"(?P<lead>剩余|还有|将在|约)?\s*(?:(?P<d>\d{1,2})\s*天(?:\s*(?P<h1>\d{1,2})\s*(?:个)?小时(?:\s*(?P<m1>\d{1,2})\s*分钟?)?|\s*(?P<m1b>\d{1,2})\s*分钟?)?|(?P<h2>\d{1,2})\s*(?:个)?小时(?:\s*(?P<m2>\d{1,2})\s*分钟?)?|(?P<m3>\d{1,3})\s*分钟?)\s*(?P<after>后|之后)?\s*(?:刷新|重置|恢复|解除|可用)").unwrap()
    });
    let re_zh_prefix = RE_ZH_COUNTDOWN_PREFIX.get_or_init(|| {
        Regex::new(r"(?:刷新|重置|恢复)(?:倒计时|时间)[:：\s]*(?:(?P<h>\d{1,2})\s*(?:个)?(?:小时|h)\s*)?(?:(?P<m>\d{1,2})\s*(?:分钟?|m))?").unwrap()
    });
    let re_en_in = RE_EN_RESET_IN.get_or_init(|| {
        Regex::new(r"(?i)(?:resets?|refresh(?:es)?|try\s+again|available\s+again|cooldown)\s+(?:in\s+)?(?:(?P<h>\d{1,2})\s*(?:h|hr|hrs|hours?)(?:\s*(?P<m1>\d{1,2})\s*(?:m|min|mins|minutes?))?|(?P<m2>\d{1,3})\s*(?:m|min|mins|minutes?))").unwrap()
    });
    let re_compact = RE_COMPACT_HM.get_or_init(|| {
        Regex::new(r"(?i)\b(?P<h>\d{1,2})\s*(?:h|hr|hrs)\s*(?P<m>\d{1,2})\s*(?:m|min|mins)\b|\b(?P<h2>\d{1,2})\s*(?:h|hr|hrs)\b").unwrap()
    });
    let re_zh_label_dt = RE_ZH_LABEL_DATE_TIME.get_or_init(|| {
        Regex::new(r"(?:[重望][置詈]|[刷恢][新复]?|重置|刷新|恢复|下次可用)(?:[时盯][间闫]|时间|时刻|日期)?\s*[:：;]?\s*(?P<m>\d{1,2})\s*(?:[月/.\-])\s*(?P<d>\d{1,2})\s*(?:[日号])?\s*(?P<h>\d{1,2})\s*(?:[:：](?P<min1>\d{2})|[点时](?:(?P<half>半)|(?P<min2>\d{1,2})\s*分?)?)").unwrap()
    });
    let re_zh_label_time = RE_ZH_LABEL_TIME.get_or_init(|| {
        Regex::new(r"(?:[重望][置詈]|[刷恢][新复]?|重置|刷新|恢复|可用|解除)(?:[时盯][间闫]|时刻)?\s*[:：;]?\s*(?P<tomorrow>明天|明日)?\s*(?P<p>凌晨|早上?|上午|中午|下午|傍晚|晚上?)?\s*(?P<h>\d{1,2})\s*(?:[:：](?P<min1>\d{2})|[点时](?:(?P<half>半)|(?P<min2>\d{1,2})\s*分?)?)").unwrap()
    });
    let re_zh_dt_before = RE_ZH_DATE_TIME_BEFORE_RESET.get_or_init(|| {
        Regex::new(r"(?P<m>\d{1,2})\s*(?:[月/.\-])\s*(?P<d>\d{1,2})\s*(?:[日号])?\s*(?P<h>\d{1,2})\s*(?:[:：](?P<min1>\d{2})|[点时](?:(?P<half>半)|(?P<min2>\d{1,2})\s*分?)?)\s*(?:重置|刷新|恢复)").unwrap()
    });
    let re_en_label = RE_EN_LABEL_TIME.get_or_init(|| {
        Regex::new(r"(?i)(?:reset|refresh|available)\s+time\s*[:：;]?\s*(?P<h>\d{1,2})(?::(?P<m>\d{2}))?\s*(?P<ampm>am|pm)?\b").unwrap()
    });
    let re_en_at = RE_EN_RESET_AT.get_or_init(|| {
        Regex::new(r"(?i)(?:resets?|refresh(?:es)?|available\s+again)\s+(?:at\s+)?(?P<h>\d{1,2})(?::(?P<m>\d{2}))?\s*(?P<ampm>am|pm)?\b").unwrap()
    });
    let re_en_md_time = RE_EN_MONTH_DAY_TIME.get_or_init(|| {
        Regex::new(r"(?i)(?:resets?|refresh(?:es)?|available\s+again)(?:\s+on)?\s+(?P<mon>jan(?:uary)?|feb(?:ruary)?|mar(?:ch)?|apr(?:il)?|may|jun(?:e)?|jul(?:y)?|aug(?:ust)?|sep(?:tember|t)?|oct(?:ober)?|nov(?:ember)?|dec(?:ember)?)\.?\s+(?P<d>\d{1,2})(?:st|nd|rd|th)?(?:\s*(?:,|at)\s*|\s+)(?P<h>\d{1,2})(?::(?P<m>\d{2}))?\s*(?P<ampm>am|pm)?\b").unwrap()
    });
    let re_zh_at = RE_ZH_RESET_AT.get_or_init(|| {
        Regex::new(r"(?P<tomorrow>明天|明日)?\s*(?:将于|将在|于)?\s*(?P<h>\d{1,2})\s*(?:[:：](?P<m1>\d{2})|[点时](?:(?P<half>半)|(?P<m2>\d{1,2})\s*分?)?)\s*(?:刷新|重置|恢复|解除)").unwrap()
    });

    let mut candidates: Vec<(DateTime<FixedOffset>, String)> = Vec::new();

    let push_rel = |d: i64, h: i64, m: i64, out: &mut Vec<(DateTime<FixedOffset>, String)>| {
        let total_mins = d * 1440 + h * 60 + m;
        if (1..=10_080).contains(&total_mins) {
            let dt = now + ChronoDuration::minutes(total_mins);
            let mut desc = String::new();
            if d > 0 {
                desc.push_str(&format!("{d}天"));
            }
            if h > 0 {
                desc.push_str(&format!("{h}小时"));
            }
            if m > 0 {
                desc.push_str(&format!("{m}分钟"));
            }
            desc.push('后');
            out.push((dt, desc));
        }
    };

    for cap in re_zh_cd.captures_iter(text) {
        let Some(whole) = cap.get(0) else {
            continue;
        };
        let before = text[..whole.start()].trim_end();
        if before.ends_with('每')
            || before.ends_with("每隔")
            || (cap.name("lead").is_none() && cap.name("after").is_none())
        {
            continue;
        }
        let d = cap.name("d").and_then(|v| v.as_str().parse::<i64>().ok()).unwrap_or(0);
        let h = cap
            .name("h1")
            .or_else(|| cap.name("h2"))
            .and_then(|v| v.as_str().parse::<i64>().ok())
            .unwrap_or(0);
        let m = cap
            .name("m1")
            .or_else(|| cap.name("m1b"))
            .or_else(|| cap.name("m2"))
            .or_else(|| cap.name("m3"))
            .and_then(|v| v.as_str().parse::<i64>().ok())
            .unwrap_or(0);
        push_rel(d, h, m, &mut candidates);
    }

    for cap in re_zh_prefix.captures_iter(text) {
        let h = cap.name("h").and_then(|v| v.as_str().parse::<i64>().ok()).unwrap_or(0);
        let m = cap.name("m").and_then(|v| v.as_str().parse::<i64>().ok()).unwrap_or(0);
        push_rel(0, h, m, &mut candidates);
    }

    for cap in re_en_in.captures_iter(text) {
        let h = cap.name("h").and_then(|v| v.as_str().parse::<i64>().ok()).unwrap_or(0);
        let m = cap
            .name("m1")
            .or_else(|| cap.name("m2"))
            .and_then(|v| v.as_str().parse::<i64>().ok())
            .unwrap_or(0);
        push_rel(0, h, m, &mut candidates);
    }

    let explicit_quota = text.to_ascii_lowercase();
    if explicit_quota.contains("刷新")
        || explicit_quota.contains("重置")
        || explicit_quota.contains("恢复")
        || explicit_quota.contains("reset")
        || explicit_quota.contains("refresh")
        || explicit_quota.contains("quota")
    {
        for cap in re_compact.captures_iter(text) {
            let h = cap
                .name("h")
                .or_else(|| cap.name("h2"))
                .and_then(|v| v.as_str().parse::<i64>().ok())
                .unwrap_or(0);
            let m = cap.name("m").and_then(|v| v.as_str().parse::<i64>().ok()).unwrap_or(0);
            let total_mins = h * 60 + m;
            if (1..=1440).contains(&total_mins) {
                let dt = now + ChronoDuration::minutes(total_mins);
                let desc = if m > 0 {
                    format!("{h}小时{m}分钟后")
                } else {
                    format!("{h}小时后")
                };
                candidates.push((dt, desc));
            }
        }
    }

    let collect_month_day_time =
        |cap: regex::Captures<'_>, out: &mut Vec<(DateTime<FixedOffset>, String)>| {
            let Some(m) = cap.name("m").and_then(|v| v.as_str().parse::<u32>().ok()) else {
                return;
            };
            let Some(d) = cap.name("d").and_then(|v| v.as_str().parse::<u32>().ok()) else {
                return;
            };
            let Some(h) = cap.name("h").and_then(|v| v.as_str().parse::<u32>().ok()) else {
                return;
            };
            let min = if cap.name("half").is_some() {
                30
            } else {
                cap.name("min1")
                    .or_else(|| cap.name("min2"))
                    .and_then(|v| v.as_str().parse::<u32>().ok())
                    .unwrap_or(0)
            };
            if !(1..=12).contains(&m) || !(1..=31).contains(&d) || h > 23 || min > 59 {
                return;
            }
            let year = now.year();
            if let Some(nd) = NaiveDate::from_ymd_opt(year, m, d) {
                if let Some(mut dt) = local_dt_from_parts(now, nd, h, min) {
                    if dt <= now && (now - dt) > ChronoDuration::days(180) {
                        if let Some(next_nd) = NaiveDate::from_ymd_opt(year + 1, m, d) {
                            if let Some(next_dt) = local_dt_from_parts(now, next_nd, h, min) {
                                dt = next_dt;
                            }
                        }
                    }
                    if dt > now {
                        out.push((dt, format!("{m}月{d}日 {h:02}:{min:02}")));
                    }
                }
            }
        };
    for cap in re_zh_label_dt.captures_iter(text) {
        collect_month_day_time(cap, &mut candidates);
    }
    for cap in re_zh_dt_before.captures_iter(text) {
        collect_month_day_time(cap, &mut candidates);
    }

    for cap in re_zh_label_time.captures_iter(text) {
        let Some(h_raw) = cap.name("h").and_then(|v| v.as_str().parse::<u32>().ok()) else {
            continue;
        };
        let hour = apply_day_period_to_hour(h_raw, cap.name("p").map(|v| v.as_str()));
        let min = if cap.name("half").is_some() {
            30
        } else {
            cap.name("min1")
                .or_else(|| cap.name("min2"))
                .and_then(|v| v.as_str().parse::<u32>().ok())
                .unwrap_or(0)
        };
        if hour <= 23 && min <= 59 {
            let mut days = if cap.name("tomorrow").is_some() { 1 } else { 0 };
            if let Some(mut dt) =
                local_dt_from_parts(now, now.date_naive() + ChronoDuration::days(days), hour, min)
            {
                if dt <= now && days == 0 {
                    days = 1;
                    if let Some(next_dt) = local_dt_from_parts(
                        now,
                        now.date_naive() + ChronoDuration::days(days),
                        hour,
                        min,
                    ) {
                        dt = next_dt;
                    }
                }
                if dt > now {
                    candidates.push((dt, format!("{hour:02}:{min:02}")));
                }
            }
        }
    }

    for cap in re_en_md_time.captures_iter(text) {
        let Some(month) = cap.name("mon").and_then(|v| parse_english_month(v.as_str())) else {
            continue;
        };
        let Some(day) = cap.name("d").and_then(|v| v.as_str().parse::<u32>().ok()) else {
            continue;
        };
        let Some(h_raw) = cap.name("h").and_then(|v| v.as_str().parse::<u32>().ok()) else {
            continue;
        };
        let min = cap.name("m").and_then(|v| v.as_str().parse::<u32>().ok()).unwrap_or(0);
        let ampm = cap.name("ampm").map(|v| v.as_str().to_ascii_lowercase());
        let hour_opt = match ampm.as_deref() {
            Some("am") if (1..=12).contains(&h_raw) => Some(if h_raw == 12 { 0 } else { h_raw }),
            Some("pm") if (1..=12).contains(&h_raw) => {
                Some(if h_raw == 12 { 12 } else { h_raw + 12 })
            }
            None if h_raw <= 23 => Some(h_raw),
            _ => None,
        };
        if let Some(hour) = hour_opt {
            if min <= 59 && (1..=31).contains(&day) {
                let year = now.year();
                if let Some(nd) = NaiveDate::from_ymd_opt(year, month, day) {
                    if let Some(mut dt) = local_dt_from_parts(now, nd, hour, min) {
                        if dt <= now && (now - dt) > ChronoDuration::days(180) {
                            if let Some(next_nd) = NaiveDate::from_ymd_opt(year + 1, month, day) {
                                if let Some(next_dt) = local_dt_from_parts(now, next_nd, hour, min) {
                                    dt = next_dt;
                                }
                            }
                        }
                        if dt > now {
                            candidates.push((dt, format!("{month}月{day}日 {hour:02}:{min:02}")));
                        }
                    }
                }
            }
        }
    }

    for re_en in [re_en_label, re_en_at] {
        for cap in re_en.captures_iter(text) {
            let Some(h_raw) = cap.name("h").and_then(|v| v.as_str().parse::<u32>().ok()) else {
                continue;
            };
            let m = cap.name("m").and_then(|v| v.as_str().parse::<u32>().ok()).unwrap_or(0);
            let ampm = cap.name("ampm").map(|v| v.as_str().to_ascii_lowercase());
            let hour_opt = match ampm.as_deref() {
                Some("am") if (1..=12).contains(&h_raw) => Some(if h_raw == 12 { 0 } else { h_raw }),
                Some("pm") if (1..=12).contains(&h_raw) => {
                    Some(if h_raw == 12 { 12 } else { h_raw + 12 })
                }
                None if h_raw <= 23 => Some(h_raw),
                _ => None,
            };
            if let Some(hour) = hour_opt {
                if m <= 59 {
                    if let Some(mut dt) = local_dt_from_parts(now, now.date_naive(), hour, m) {
                        if dt <= now {
                            if let Some(next_dt) = local_dt_from_parts(
                                now,
                                now.date_naive() + ChronoDuration::days(1),
                                hour,
                                m,
                            ) {
                                dt = next_dt;
                            }
                        }
                        if dt > now {
                            candidates.push((dt, format!("{hour:02}:{m:02}")));
                        }
                    }
                }
            }
        }
    }

    for cap in re_zh_at.captures_iter(text) {
        let Some(h) = cap.name("h").and_then(|v| v.as_str().parse::<u32>().ok()) else {
            continue;
        };
        let m = if cap.name("half").is_some() {
            30
        } else {
            cap.name("m1")
                .or_else(|| cap.name("m2"))
                .and_then(|v| v.as_str().parse::<u32>().ok())
                .unwrap_or(0)
        };
        if h <= 23 && m <= 59 {
            let mut days = if cap.name("tomorrow").is_some() { 1 } else { 0 };
            if let Some(mut dt) =
                local_dt_from_parts(now, now.date_naive() + ChronoDuration::days(days), h, m)
            {
                if dt <= now && days == 0 {
                    days = 1;
                    if let Some(next_dt) = local_dt_from_parts(
                        now,
                        now.date_naive() + ChronoDuration::days(days),
                        h,
                        m,
                    ) {
                        dt = next_dt;
                    }
                }
                if dt > now {
                    candidates.push((dt, format!("{h:02}:{m:02}")));
                }
            }
        }
    }

    let future: Vec<(DateTime<FixedOffset>, String)> =
        candidates.into_iter().filter(|(dt, _)| *dt > now).collect();
    let is_precise = |desc: &str| desc.contains("分钟") || desc.contains(':');
    let filtered: Vec<(DateTime<FixedOffset>, String)> = future
        .iter()
        .filter(|(dt, desc)| {
            if is_precise(desc) {
                return true;
            }
            // 同段文本同时含精确时刻/分钟与被换行截断的粗粒度整小时下界时，丢弃截断粗粒度候选
            !future.iter().any(|(p_dt, p_desc)| {
                is_precise(p_desc)
                    && *p_dt >= *dt
                    && (*p_dt - *dt) < ChronoDuration::minutes(60)
            })
        })
        .cloned()
        .collect();
    filtered.into_iter().min_by_key(|(dt, _)| *dt)
}

fn apply_day_period_to_hour(hour: u32, period: Option<&str>) -> u32 {
    let p = period.unwrap_or("").trim();
    match p {
        "下午" | "傍晚" | "晚" | "晚上" | "今晚" | "明晚" | "今夜" => {
            if (1..=11).contains(&hour) {
                hour + 12
            } else {
                hour
            }
        }
        "中午" => {
            if (1..=10).contains(&hour) {
                hour + 12
            } else {
                hour
            }
        }
        "凌晨" => {
            if hour == 12 {
                0
            } else {
                hour
            }
        }
        _ => hour,
    }
}

pub(super) fn local_dt_from_parts(
    now: DateTime<FixedOffset>,
    date: NaiveDate,
    hour: u32,
    minute: u32,
) -> Option<DateTime<FixedOffset>> {
    use chrono::TimeZone as _;
    let nt = chrono::NaiveTime::from_hms_opt(hour.min(23), minute.min(59), 0)?;
    let ndt = date.and_time(nt);
    now.offset().from_local_datetime(&ndt).single()
}

pub(super) fn extract_local_cron_suggestion(combined: &str) -> Option<(String, String, bool)> {
    static RE_DAILY_CHECKIN: OnceLock<Regex> = OnceLock::new();
    static RE_WEEKLY_CHECKIN: OnceLock<Regex> = OnceLock::new();
    static RE_MONTHLY_CHECKIN: OnceLock<Regex> = OnceLock::new();
    static RE_WORKDAY_CHECKIN: OnceLock<Regex> = OnceLock::new();
    static RE_CLOCK: OnceLock<Regex> = OnceLock::new();

    let re_daily = RE_DAILY_CHECKIN.get_or_init(|| {
        Regex::new(r"(每日|每天|天天)\s*(?:\d{1,2}[:：点时].{0,8})?(?:记得|请|别忘)?(?:签到|打卡|打卡领|领福利|必领|发日报|交日报|写总结|汇报|站会|晨会)").unwrap()
    });
    let re_weekly = RE_WEEKLY_CHECKIN.get_or_init(|| {
        Regex::new(r"每周([一二三四五六日天]).{0,22}(?:签到|打卡|领|抢|优惠|活动|福利|周报|汇报|开会|例会|周会)").unwrap()
    });
    let re_monthly = RE_MONTHLY_CHECKIN.get_or_init(|| {
        Regex::new(r"(?:每月|每个月)\s*(?P<d>\d{1,2})\s*[日号].{0,24}(?:签到|打卡|领|领取|福利|汇报|报销|交房租|还房贷|还信用卡|还款|抄表|汇总)").unwrap()
    });
    let re_workday = RE_WORKDAY_CHECKIN.get_or_init(|| {
        Regex::new(r"(?:每个?工作日|工作日每天).{0,22}(?:签到|打卡|领|汇报|日报|晨会|站会|例会|报工)").unwrap()
    });
    let re_clock = RE_CLOCK.get_or_init(|| {
        Regex::new(r"(?:(凌晨|早上?|早晨|清晨|上午|中午|下午|傍晚|晚上?)\s*)?(\d{1,2})\s*(?:[:：](\d{2})|[点时](?:(半)|(?:\s*(\d{1,2})\s*分?))?)").unwrap()
    });

    let clock_cap = re_clock.captures(combined);
    let has_explicit_clock = clock_cap.is_some();
    let (hour, min) = if let Some(cap) = clock_cap {
        let h_raw = cap.get(2)?.as_str().parse::<u32>().ok()?;
        let h = apply_day_period_to_hour(h_raw, cap.get(1).map(|m| m.as_str()));
        let m = if cap.get(4).is_some() {
            30
        } else {
            cap.get(3)
                .or_else(|| cap.get(5))
                .and_then(|x| x.as_str().parse::<u32>().ok())
                .unwrap_or(0)
        };
        if h <= 23 && m <= 59 {
            (h, m)
        } else {
            (9, 0)
        }
    } else {
        (9, 0)
    };

    if let Some(cap) = re_monthly.captures(combined) {
        if let Some(day) = cap.name("d").and_then(|m| m.as_str().parse::<u32>().ok()) {
            if (1..=31).contains(&day) {
                let expr = format!("{min} {hour} {day} * *");
                let desc = format!("每月{day}日 {hour:02}:{min:02}");
                return Some((expr, desc, has_explicit_clock));
            }
        }
    }

    if let Some(cap) = re_weekly.captures(combined) {
        let dow = match cap.get(1).map(|m| m.as_str()) {
            Some("一") => "1",
            Some("二") => "2",
            Some("三") => "3",
            Some("四") => "4",
            Some("五") => "5",
            Some("六") => "6",
            Some("日") | Some("天") => "0",
            _ => "*",
        };
        let expr = format!("{min} {hour} * * {dow}");
        let desc = format!(
            "每周{} {:02}:{:02}",
            cap.get(1).map(|m| m.as_str()).unwrap_or(""),
            hour,
            min
        );
        return Some((expr, desc, has_explicit_clock));
    }

    if re_workday.is_match(combined) {
        let expr = format!("{min} {hour} * * 1-5");
        let desc = format!("每工作日 {:02}:{:02}", hour, min);
        return Some((expr, desc, has_explicit_clock));
    }

    if re_daily.is_match(combined) {
        let expr = format!("{min} {hour} * * *");
        let desc = format!("每天 {:02}:{:02}", hour, min);
        return Some((expr, desc, has_explicit_clock));
    }

    None
}

fn chinese_dow_to_mon0(ch: &str) -> Option<i64> {
    match ch {
        "一" => Some(0),
        "二" => Some(1),
        "三" => Some(2),
        "四" => Some(3),
        "五" => Some(4),
        "六" => Some(5),
        "日" | "天" => Some(6),
        _ => None,
    }
}

fn has_clean_date_boundary(text: &str, start: usize, end: usize) -> bool {
    let prev_char = text[..start].chars().next_back();
    let next_char = text[end..].chars().next();
    let prev_ok =
        !matches!(prev_char, Some(c) if c.is_ascii_digit() || c == '.' || c == 'v' || c == 'V');
    let next_ok = !matches!(next_char, Some(c) if c.is_ascii_digit() || c == '.');
    prev_ok && next_ok
}

pub(super) fn extract_local_event_datetime(
    combined: &str,
    now: DateTime<FixedOffset>,
) -> Option<DateTime<FixedOffset>> {
    static RE_ZH_DATE: OnceLock<Regex> = OnceLock::new();
    static RE_SYM_YEAR_DATE: OnceLock<Regex> = OnceLock::new();
    static RE_SYM_NOYEAR_DATE: OnceLock<Regex> = OnceLock::new();
    static RE_REL_DAY: OnceLock<Regex> = OnceLock::new();
    static RE_WEEKDAY_EVENT: OnceLock<Regex> = OnceLock::new();
    static RE_REL_DURATION: OnceLock<Regex> = OnceLock::new();
    static RE_SAME_DAY_ACTION: OnceLock<Regex> = OnceLock::new();
    static RE_SAME_DAY_ZH_ACTION: OnceLock<Regex> = OnceLock::new();
    static RE_EVENT_CONTEXT: OnceLock<Regex> = OnceLock::new();
    static RE_STRONG_DATE_ACTION: OnceLock<Regex> = OnceLock::new();

    let re_zh_date = RE_ZH_DATE.get_or_init(|| {
        Regex::new(r"(?:(?P<y>\d{4})\s*年\s*)?(?P<m>\d{1,2})\s*月\s*(?P<d>\d{1,2})\s*[日号](?:[，,\s]*(?:周|星期|礼拜)[一二三四五六日天])?(?:\s*(?P<p>凌晨|早上?|上午|中午|下午|傍晚|晚上?|今晚|明晚)?\s*(?P<h>\d{1,2})\s*(?:[:：](?P<m1>\d{2})|[点时](?:(?P<half>半)|(?:\s*(?P<m2>\d{1,2})\s*分?))?))?").unwrap()
    });
    let re_sym_year = RE_SYM_YEAR_DATE.get_or_init(|| {
        Regex::new(r"(?P<y>\d{4})\s*[-/.]\s*(?P<m>\d{1,2})\s*[-/.]\s*(?P<d>\d{1,2})(?:\s+(?P<p>凌晨|早上?|上午|中午|下午|傍晚|晚上?|今晚|明晚)?\s*(?P<h>\d{1,2})\s*(?:[:：](?P<m1>\d{2})|[点时](?:(?P<half>半)|(?:\s*(?P<m2>\d{1,2})\s*分?))?))?").unwrap()
    });
    let re_sym_noyear = RE_SYM_NOYEAR_DATE.get_or_init(|| {
        Regex::new(r"(?P<m>\d{1,2})\s*[-/]\s*(?P<d>\d{1,2})\s+(?P<p>凌晨|早上?|上午|中午|下午|傍晚|晚上?|今晚|明晚)?\s*(?P<h>\d{1,2})\s*(?:[:：](?P<m1>\d{2})|[点时](?:(?P<half>半)|(?:\s*(?P<m2>\d{1,2})\s*分?))?)").unwrap()
    });
    let re_rel = RE_REL_DAY.get_or_init(|| {
        Regex::new(r"(?P<rel>今天|今日|今早|今晚|明天|明日|明早|明晚|后天|大后天)\s*(?P<p>凌晨|早上?|上午|中午|下午|傍晚|晚上?)?\s*(?P<h>\d{1,2}|十二|十一|十|[一二两三四五六七八九])\s*(?:[:：](?P<m1>\d{2})|[点时](?:(?P<half>半)|(?:\s*(?P<m2>\d{1,2})\s*分?))?)").unwrap()
    });
    let re_weekday = RE_WEEKDAY_EVENT.get_or_init(|| {
        Regex::new(r"(?P<wk_prefix>这|本|下下|下)?(?:周|星期)(?P<wk>[一二三四五六日天])\s*(?:(?P<p>凌晨|早上?|上午|中午|下午|傍晚|晚上?)?\s*(?P<h>\d{1,2}|十二|十一|十|[一二两三四五六七八九])\s*(?:[:：](?P<m1>\d{2})|[点时](?:(?P<half>半)|(?:\s*(?P<m2>\d{1,2})\s*分?))?)|前|之前|截止|提交|交|发|开会|面试|体检|答辩|核对|评审|上线|演示)").unwrap()
    });
    let re_rel_dur = RE_REL_DURATION.get_or_init(|| {
        Regex::new(r"(?:(?P<half_h>半\s*(?:个)?小时)|(?P<quarter>一刻钟)|(?P<rh>\d{1,2})\s*(?:个)?小时(?:\s*(?P<rm>\d{1,2})\s*分钟?)?|(?P<only_m>\d{1,3})\s*分钟?)\s*(?:后|之后)").unwrap()
    });
    let re_same = RE_SAME_DAY_ACTION.get_or_init(|| {
        Regex::new(r"(?P<p>今晚|今夜|明晚|今早|明早|今天|明天|凌晨|早上?|上午|中午|下午|傍晚|晚上?)?\s*(?P<h>\d{1,2})\s*(?:[:：](?P<m1>\d{2})|[点时](?:(?P<half>半)|(?:\s*(?P<m2>\d{1,2})\s*分?)?)?)\s*(?:前|之前|准时)?\s*(?:帮我|请|记得|一起)?\s*(?:开抢|开售|开服|公测|放票|二开|放货|秒杀|超级秒杀|限时秒杀|抢购|前瞻直播|直播预告|活动开始|会议开始|直播开始|开播|抽奖|抽签|领券|截止|开会|会议|腾讯会议|飞书会议|钉钉会议|例会|站会|评审|面试|答辩|汇报|提交|上交|发我|发给我|发一下|发邮件|发版|取快递|拿快递|体检|看一下|看下|审一下|核对|确认一下|对一下|过一下|对齐|同步一下|碰一下|演示|正式上线|上线方案|部署|提测|验收|复盘|讲座|挂号|复诊|复查|接人|接机|接站|值机|登机|赶高铁|赶飞机|集合|聚餐|约饭|交作业|交报告|交论文|抢课|选课|还房贷|还车贷|交房租|报税|退税|还信用卡|续订|取消订阅|退订|买票|付尾款|兑奖|领奖|查分|出成绩)").unwrap()
    });
    let re_same_zh = RE_SAME_DAY_ZH_ACTION.get_or_init(|| {
        Regex::new(r"(?P<p>今晚|今夜|明晚|今早|明早|今天|明天|凌晨|早上?|上午|中午|下午|傍晚|晚上?)\s*(?P<h>十二|十一|十|[一二两三四五六七八九])\s*点(?:(?P<half>半)|(?P<m2>\d{1,2})\s*分?)?\s*(?:前|之前|准时)?\s*(?:帮我|请|记得|一起)?\s*(?:开抢|开售|开服|公测|放票|二开|放货|秒杀|超级秒杀|限时秒杀|抢购|前瞻直播|直播预告|活动开始|会议开始|直播开始|开播|抽奖|抽签|领券|截止|开会|会议|腾讯会议|飞书会议|钉钉会议|例会|站会|评审|面试|答辩|汇报|提交|上交|发我|发给我|发一下|发邮件|发版|取快递|拿快递|体检|看一下|看下|审一下|核对|确认一下|对一下|过一下|对齐|同步一下|碰一下|演示|正式上线|上线方案|部署|提测|验收|复盘|讲座|挂号|复诊|复查|接人|接机|接站|值机|登机|赶高铁|赶飞机|集合|聚餐|约饭|交作业|交报告|交论文|抢课|选课|还房贷|还车贷|交房租|报税|退税|还信用卡|续订|取消订阅|退订|买票|付尾款|兑奖|领奖|查分|出成绩)").unwrap()
    });
    let re_ctx = RE_EVENT_CONTEXT.get_or_init(|| {
        Regex::new(r"(抢购|秒杀|超级秒杀|限时秒杀|放货|抽签|摇号|开抢|开售|发售日?|开服|公测|放票|二开|开启预约|活动开始|活动预告|限时活动|福利夜|前瞻直播|直播预告|截止|抢票|开票|开会|会议|腾讯会议|飞书会议|钉钉会议|例会|站会|晨会|周会|月会|班会|组会|启动会|宣讲会|评审|面试|答辩|汇报|提交|报销|周报|日报|体检|考试|查分|出成绩|取快递|拿快递|回电话|回电|看一下|看下|审一下|核对|确认一下|对一下|过一下|对齐|同步一下|碰一下|演示|上线方案|正式上线|项目上线|发版|部署|提测|验收|复盘|讲座|挂号|复诊|复查|接人|接机|接站|值机|登机|赶高铁|赶飞机|集合|聚餐|约饭|交作业|交报告|交论文|抢课|选课|还房贷|还车贷|交房租|报税|退税|还信用卡|还花呗|续订|取消订阅|退订|买票|付尾款|兑奖|领奖|记得|别忘|千万别忘)").unwrap()
    });
    let re_strong_date_action = RE_STRONG_DATE_ACTION.get_or_init(|| {
        Regex::new(r"(开抢|开售|发售|开服|公测|放票|二开|放货|秒杀|抢购|截止|开票|付尾款|报名截止|提交|汇报|开会|会议|面试|体检|答辩|考试|出成绩|查分|报销|交作业|交报告|交论文|交房租|还房贷|值机|登机|复诊|挂号|前瞻直播|抽签|摇号|中签公布|开奖)").unwrap()
    });

    let mut saw_explicit_date = false;
    let mut eval_date_cap =
        |cap: regex::Captures<'_>, is_zh_date: bool| -> Option<DateTime<FixedOffset>> {
            let full_m = cap.get(0)?;
            if !has_clean_date_boundary(combined, full_m.start(), full_m.end()) {
                return None;
            }
            let m = cap.name("m").and_then(|v| v.as_str().parse::<u32>().ok())?;
            let d = cap.name("d").and_then(|v| v.as_str().parse::<u32>().ok())?;
            if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
                return None;
            }
            let explicit_year = cap.name("y").and_then(|v| v.as_str().parse::<i32>().ok());
            let year = explicit_year.unwrap_or_else(|| now.year());
            let nd = NaiveDate::from_ymd_opt(year, m, d)?;
            saw_explicit_date = true;

            let has_clock = cap.name("h").is_some();
            if !re_ctx.is_match(combined) {
                return None;
            }
            if !has_clock && (!is_zh_date || !re_strong_date_action.is_match(combined)) {
                return None;
            }

            let (hour, min) = if let Some(h_m) = cap.name("h") {
                let h_raw = parse_hour_token(h_m.as_str()).unwrap_or(10);
                let h = apply_day_period_to_hour(h_raw, cap.name("p").map(|v| v.as_str()));
                let mm = if cap.name("half").is_some() {
                    30
                } else {
                    cap.name("m1")
                        .or_else(|| cap.name("m2"))
                        .and_then(|v| v.as_str().parse::<u32>().ok())
                        .unwrap_or(0)
                };
                (h, mm)
            } else {
                (10, 0)
            };
            if hour > 23 || min > 59 {
                return None;
            }

            let mut dt = local_dt_from_parts(now, nd, hour, min)?;
            if explicit_year.is_none() && dt <= now && is_zh_date {
                if let Some(next_nd) = NaiveDate::from_ymd_opt(year + 1, m, d) {
                    if let Some(next_dt) = local_dt_from_parts(now, next_nd, hour, min) {
                        if (next_dt - now) <= ChronoDuration::days(60) {
                            dt = next_dt;
                        }
                    }
                }
            }
            if dt <= now {
                return None;
            }
            let horizon = dt - now;
            if explicit_year.is_none() && horizon > ChronoDuration::days(120) {
                return None;
            }
            if explicit_year.is_some() && horizon > ChronoDuration::days(400) {
                return None;
            }
            Some(dt)
        };

    for cap in re_zh_date.captures_iter(combined) {
        if let Some(dt) = eval_date_cap(cap, true) {
            return Some(dt);
        }
    }
    for cap in re_sym_year.captures_iter(combined) {
        if let Some(dt) = eval_date_cap(cap, false) {
            return Some(dt);
        }
    }
    for cap in re_sym_noyear.captures_iter(combined) {
        if let Some(dt) = eval_date_cap(cap, false) {
            return Some(dt);
        }
    }
    // 句中已出现明确的公历日期但均已过期/无效时，禁止回落到“星期X / 下午Y点”将其错算为下周
    if saw_explicit_date {
        return None;
    }

    if re_ctx.is_match(combined) {
        if let Some(cap) = re_rel.captures(combined) {
            let rel = cap.name("rel").map(|v| v.as_str()).unwrap_or("今天");
            let days = match rel {
                "明天" | "明日" | "明早" | "明晚" => 1,
                "后天" => 2,
                "大后天" => 3,
                _ => 0,
            };
            let period = cap
                .name("p")
                .map(|v| v.as_str())
                .or_else(|| (rel == "今晚" || rel == "明晚").then_some("晚"))
                .or_else(|| (rel == "今早" || rel == "明早").then_some("早"));
            if let Some(h_raw) = cap.name("h").and_then(|v| parse_hour_token(v.as_str())) {
                let hour = apply_day_period_to_hour(h_raw, period);
                let min = if cap.name("half").is_some() {
                    30
                } else {
                    cap.name("m1")
                        .or_else(|| cap.name("m2"))
                        .and_then(|v| v.as_str().parse::<u32>().ok())
                        .unwrap_or(0)
                };
                if hour <= 23 && min <= 59 {
                    let target_date = now.date_naive() + ChronoDuration::days(days);
                    if let Some(dt) = local_dt_from_parts(now, target_date, hour, min) {
                        if dt > now {
                            return Some(dt);
                        }
                    }
                }
            }
        }
    }

    if re_ctx.is_match(combined) {
        static RE_REL_MONTH_DAY: OnceLock<Regex> = OnceLock::new();
        static RE_MONTH_END: OnceLock<Regex> = OnceLock::new();
        let re_rel_md = RE_REL_MONTH_DAY.get_or_init(|| {
            Regex::new(r"(?:(?P<nm>下个月|下月)|本月|这个月)\s*(?P<d>\d{1,2})\s*[日号](?:\s*(?P<p>凌晨|早上?|上午|中午|下午|傍晚|晚上?)?\s*(?P<h>\d{1,2}|十二|十一|十|[一二两三四五六七八九])\s*(?:[:：](?P<m1>\d{2})|[点时](?:(?P<half>半)|(?:\s*(?P<m2>\d{1,2})\s*分?))?))?").unwrap()
        });
        let re_month_end = RE_MONTH_END.get_or_init(|| {
            Regex::new(r"(?P<me>下个月底|下月底|本月底|这个月底|月底前?)\s*(?:(?P<p>凌晨|早上?|上午|中午|下午|傍晚|晚上?)?\s*(?P<h>\d{1,2}|十二|十一|十|[一二两三四五六七八九])\s*(?:[:：](?P<m1>\d{2})|[点时](?:(?P<half>半)|(?:\s*(?P<m2>\d{1,2})\s*分?))?))?").unwrap()
        });

        if let Some(cap) = re_rel_md.captures(combined) {
            if let Some(day) = cap.name("d").and_then(|v| v.as_str().parse::<u32>().ok()) {
                if (1..=31).contains(&day) {
                    let has_clock = cap.name("h").is_some();
                    if has_clock || re_strong_date_action.is_match(combined) {
                        let cur = now.date_naive();
                        let (ty, tm) = if cap.name("nm").is_some() {
                            if cur.month() == 12 {
                                (cur.year() + 1, 1)
                            } else {
                                (cur.year(), cur.month() + 1)
                            }
                        } else {
                            (cur.year(), cur.month())
                        };
                        if let Some(nd) = NaiveDate::from_ymd_opt(ty, tm, day) {
                            let (hour, min) = if let Some(h_m) = cap.name("h") {
                                let h_raw = parse_hour_token(h_m.as_str()).unwrap_or(10);
                                let h = apply_day_period_to_hour(h_raw, cap.name("p").map(|v| v.as_str()));
                                let mm = if cap.name("half").is_some() {
                                    30
                                } else {
                                    cap.name("m1")
                                        .or_else(|| cap.name("m2"))
                                        .and_then(|v| v.as_str().parse::<u32>().ok())
                                        .unwrap_or(0)
                                };
                                (h, mm)
                            } else {
                                (10, 0)
                            };
                            if hour <= 23 && min <= 59 {
                                if let Some(dt) = local_dt_from_parts(now, nd, hour, min) {
                                    if dt > now {
                                        return Some(dt);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        if let Some(cap) = re_month_end.captures(combined) {
            let has_clock = cap.name("h").is_some();
            if has_clock || re_strong_date_action.is_match(combined) {
                let me = cap.name("me").map(|v| v.as_str()).unwrap_or("");
                let cur = now.date_naive();
                let (ty, tm) = if me.starts_with('下') {
                    if cur.month() == 12 {
                        (cur.year() + 1, 1)
                    } else {
                        (cur.year(), cur.month() + 1)
                    }
                } else {
                    (cur.year(), cur.month())
                };
                let next_first = if tm == 12 {
                    NaiveDate::from_ymd_opt(ty + 1, 1, 1)
                } else {
                    NaiveDate::from_ymd_opt(ty, tm + 1, 1)
                };
                if let Some(last_day) = next_first.and_then(|d| d.pred_opt()) {
                    let (hour, min) = if let Some(h_m) = cap.name("h") {
                        let h_raw = parse_hour_token(h_m.as_str()).unwrap_or(10);
                        let h = apply_day_period_to_hour(h_raw, cap.name("p").map(|v| v.as_str()));
                        let mm = if cap.name("half").is_some() {
                            30
                        } else {
                            cap.name("m1")
                                .or_else(|| cap.name("m2"))
                                .and_then(|v| v.as_str().parse::<u32>().ok())
                                .unwrap_or(0)
                        };
                        (h, mm)
                    } else {
                        (10, 0)
                    };
                    if hour <= 23 && min <= 59 {
                        if let Some(dt) = local_dt_from_parts(now, last_day, hour, min) {
                            if dt > now {
                                return Some(dt);
                            }
                        }
                    }
                }
            }
        }

        if let Some(cap) = re_weekday.captures(combined) {
            if let Some(target_dow) = cap.name("wk").and_then(|v| chinese_dow_to_mon0(v.as_str())) {
                let today_dow = i64::from(now.weekday().num_days_from_monday());
                let prefix = cap.name("wk_prefix").map(|v| v.as_str());
                let (hour, min) =
                    if let Some(h_raw) = cap.name("h").and_then(|v| parse_hour_token(v.as_str())) {
                        let h = apply_day_period_to_hour(h_raw, cap.name("p").map(|v| v.as_str()));
                        let mm = if cap.name("half").is_some() {
                            30
                        } else {
                            cap.name("m1")
                                .or_else(|| cap.name("m2"))
                                .and_then(|v| v.as_str().parse::<u32>().ok())
                                .unwrap_or(0)
                        };
                        (h, mm)
                    } else {
                        (9, 30)
                    };
                if hour <= 23 && min <= 59 {
                    let mut days = if prefix == Some("下下") {
                        (14 - today_dow) + target_dow
                    } else if prefix == Some("下") {
                        (7 - today_dow) + target_dow
                    } else {
                        (target_dow + 7 - today_dow) % 7
                    };
                    let target_date = now.date_naive() + ChronoDuration::days(days);
                    if let Some(mut dt) = local_dt_from_parts(now, target_date, hour, min) {
                        if dt <= now && prefix.is_none() {
                            days += 7;
                            dt = local_dt_from_parts(
                                now,
                                now.date_naive() + ChronoDuration::days(days),
                                hour,
                                min,
                            )?;
                        }
                        if dt > now {
                            return Some(dt);
                        }
                    }
                }
            }
        }
    }

    if re_ctx.is_match(combined) {
        if let Some(cap) = re_rel_dur.captures(combined) {
            let total_mins = if cap.name("half_h").is_some() {
                30
            } else if cap.name("quarter").is_some() {
                15
            } else {
                let h = cap
                    .name("rh")
                    .and_then(|v| v.as_str().parse::<i64>().ok())
                    .unwrap_or(0);
                let m = cap
                    .name("rm")
                    .or_else(|| cap.name("only_m"))
                    .and_then(|v| v.as_str().parse::<i64>().ok())
                    .unwrap_or(0);
                h * 60 + m
            };
            if (1..=4320).contains(&total_mins) {
                return Some(now + ChronoDuration::minutes(total_mins));
            }
        }
    }

    if let Some(cap) = re_same
        .captures(combined)
        .or_else(|| re_same_zh.captures(combined))
    {
        let whole_str = cap.get(0).map(|m| m.as_str()).unwrap_or("");
        let p = cap.name("p").map(|v| v.as_str());
        let has_explicit_clock =
            whole_str.contains(':') || whole_str.contains('：') || whole_str.contains('点');
        if (p.is_some() || has_explicit_clock) && !whole_str.contains("小时") {
            let days = if matches!(p, Some("明天" | "明晚" | "明早")) {
                1
            } else {
                0
            };
            if let Some(h_raw) = cap.name("h").and_then(|v| parse_hour_token(v.as_str())) {
                let hour = apply_day_period_to_hour(h_raw, p);
                let min = if cap.name("half").is_some() {
                    30
                } else {
                    cap.name("m1")
                        .or_else(|| cap.name("m2"))
                        .and_then(|v| v.as_str().parse::<u32>().ok())
                        .unwrap_or(0)
                };
                if hour <= 23 && min <= 59 {
                    let mut dt = local_dt_from_parts(
                        now,
                        now.date_naive() + ChronoDuration::days(days),
                        hour,
                        min,
                    )?;
                    if dt <= now && days == 0 {
                        dt = local_dt_from_parts(
                            now,
                            now.date_naive() + ChronoDuration::days(1),
                            hour,
                            min,
                        )?;
                    }
                    if dt > now {
                        return Some(dt);
                    }
                }
            }
        }
    }

    None
}

/// 识别聊天窗口中目标消息前方的独立历史日期分隔头（如 "昨天 14:20"、"2026-11-20 18:10"、"11月20日 18:10"），
/// 防止将历史消息中的“明天下午3点”错算成真正的明天。
pub(super) fn detect_chat_date_anchor(
    clean_lines: &[&str],
    orig_idx: usize,
    now: DateTime<FixedOffset>,
) -> Option<(NaiveDate, String)> {
    static RE_YESTERDAY_HDR: OnceLock<Regex> = OnceLock::new();
    static RE_DAYBEFORE_HDR: OnceLock<Regex> = OnceLock::new();
    static RE_DATE_HDR: OnceLock<Regex> = OnceLock::new();

    let re_yest = RE_YESTERDAY_HDR.get_or_init(|| {
        Regex::new(r"^\s*(?:—\s*)?(?:昨天|昨日)(?:\s+\d{1,2}[:：]\d{2})?(?:\s*—)?\s*$").unwrap()
    });
    let re_dbf = RE_DAYBEFORE_HDR.get_or_init(|| {
        Regex::new(r"^\s*(?:—\s*)?(?:前天|前日)(?:\s+\d{1,2}[:：]\d{2})?(?:\s*—)?\s*$").unwrap()
    });
    let re_date = RE_DATE_HDR.get_or_init(|| {
        Regex::new(r"^\s*(?:—\s*)?(?:(?P<y>\d{4})\s*[-/年.]\s*)?(?P<m>\d{1,2})\s*(?:月|[-/.])\s*(?P<d>\d{1,2})\s*[日号]?(?:\s+\d{1,2}[:：]\d{2})?(?:\s*—)?\s*$").unwrap()
    });

    let start = orig_idx.saturating_sub(4);
    for idx in (start..orig_idx).rev() {
        let line = clean_lines[idx].trim();
        if line.is_empty() || line.chars().count() > 28 {
            continue;
        }
        if re_yest.is_match(line) {
            return Some((now.date_naive() - ChronoDuration::days(1), line.to_string()));
        }
        if re_dbf.is_match(line) {
            return Some((now.date_naive() - ChronoDuration::days(2), line.to_string()));
        }
        if let Some(cap) = re_date.captures(line) {
            let y = cap
                .name("y")
                .and_then(|v| v.as_str().parse::<i32>().ok())
                .unwrap_or_else(|| now.year());
            let m = cap.name("m").and_then(|v| v.as_str().parse::<u32>().ok())?;
            let d = cap.name("d").and_then(|v| v.as_str().parse::<u32>().ok())?;
            if let Some(nd) = NaiveDate::from_ymd_opt(y, m, d) {
                let diff = (now.date_naive() - nd).num_days();
                if (1..=3650).contains(&diff) {
                    return Some((nd, line.to_string()));
                }
            }
        }
    }
    None
}

pub(super) fn contains_relative_day_word(text: &str) -> bool {
    const REL: &[&str] = &[
        "今天", "今日", "今早", "今晚", "明天", "明日", "明早", "明晚", "后天", "大后天",
    ];
    REL.iter().any(|w| text.contains(w))
}

pub(super) fn extract_fuzzy_todo_line<'a>(lines: &[&'a str]) -> Option<&'a str> {
    static RE_FUZZY_TIME: OnceLock<Regex> = OnceLock::new();
    static RE_FUZZY_ACT: OnceLock<Regex> = OnceLock::new();
    static RE_FUZZY_NEG: OnceLock<Regex> = OnceLock::new();

    let re_time = RE_FUZZY_TIME.get_or_init(|| {
        Regex::new(r"(等下|等一下|等会儿?|待会儿?|一会儿?|稍后|过会儿?|过一下|回头|晚点|晚一点|忙完|马上)").unwrap()
    });
    let re_act = RE_FUZZY_ACT.get_or_init(|| {
        Regex::new(r"(?i)(开会|会议|评审|拉会|腾讯会议|飞书会议|钉钉会议|zoom|teams|拿东西|取东西|拿快递|取快递|拿外卖|寄快递|发邮件|回邮件|回消息|回微信|回QQ|回电话|回电|联系|提交|上交|交报告|交作业|核对|看一下|看下|买东西|买菜|吃药|出门|出发|接人|打卡|报销|关火|汇报|演示|上线|部署)").unwrap()
    });
    let re_neg = RE_FUZZY_NEG.get_or_init(|| {
        Regex::new(r"(不用|不必|别去|算了|取消|改天再说|再说吧|凉了|黄了|为您|客服|工作人员|系统将|请耐心等待|预计稍后|敬请谅解)").unwrap()
    });

    lines.iter().copied().rev().find(|l| {
        l.chars().count() <= 60
            && !is_llm_past_tense_line(l)
            && !re_neg.is_match(l)
            && re_time.is_match(l)
            && re_act.is_match(l)
    })
}

pub(super) fn apply_lead_minutes(
    event_dt: DateTime<FixedOffset>,
    lead_minutes: u32,
    now: DateTime<FixedOffset>,
) -> (DateTime<FixedOffset>, bool) {
    if lead_minutes > 0 {
        let shifted = event_dt - ChronoDuration::minutes(i64::from(lead_minutes));
        if shifted > now + ChronoDuration::seconds(30) {
            return (shifted, true);
        }
    }
    (event_dt, false)
}

