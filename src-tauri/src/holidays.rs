use chrono::{Datelike, NaiveDate, Weekday};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

/// 日历单日法定节假日/调休角标
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CalendarDayBadge {
    /// "holiday" | "workday"
    pub kind: String,
    /// "休" | "班"
    pub label: String,
    /// 节日或调休说明，如 "国庆节"、"国庆调休补班"
    pub name: String,
}

/// 可选用户本地节假日覆盖文件 (`<data_dir>/holidays_override.json`)
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct HolidayOverrides {
    /// 额外法定假日 / 休假日：`{ "YYYY-MM-DD": "节日名" }`
    pub holidays: HashMap<String, String>,
    /// 额外调休补班日：`{ "YYYY-MM-DD": "补班说明" }`
    pub workdays: HashMap<String, String>,
}

/// 2025-2027 年中国法定节假日表（含常见公布日期与节假日日历，可用 holidays_override.json 热覆盖）
const BUILTIN_CN_HOLIDAYS: &[(&str, &str)] = &[
    // 2025
    ("2025-01-01", "元旦"),
    ("2025-01-28", "春节"),
    ("2025-01-29", "春节"),
    ("2025-01-30", "春节"),
    ("2025-01-31", "春节"),
    ("2025-02-01", "春节"),
    ("2025-02-02", "春节"),
    ("2025-02-03", "春节"),
    ("2025-02-04", "春节"),
    ("2025-04-04", "清明节"),
    ("2025-04-05", "清明节"),
    ("2025-04-06", "清明节"),
    ("2025-05-01", "劳动节"),
    ("2025-05-02", "劳动节"),
    ("2025-05-03", "劳动节"),
    ("2025-05-04", "劳动节"),
    ("2025-05-05", "劳动节"),
    ("2025-05-31", "端午节"),
    ("2025-06-01", "端午节"),
    ("2025-06-02", "端午节"),
    ("2025-10-01", "国庆节"),
    ("2025-10-02", "国庆节"),
    ("2025-10-03", "国庆节"),
    ("2025-10-04", "国庆节"),
    ("2025-10-05", "国庆节"),
    ("2025-10-06", "中秋节"),
    ("2025-10-07", "国庆节"),
    ("2025-10-08", "国庆节"),
    // 2026
    ("2026-01-01", "元旦"),
    ("2026-01-02", "元旦"),
    ("2026-01-03", "元旦"),
    ("2026-02-15", "春节"),
    ("2026-02-16", "春节"),
    ("2026-02-17", "春节"),
    ("2026-02-18", "春节"),
    ("2026-02-19", "春节"),
    ("2026-02-20", "春节"),
    ("2026-02-21", "春节"),
    ("2026-02-22", "春节"),
    ("2026-02-23", "春节"),
    ("2026-04-04", "清明节"),
    ("2026-04-05", "清明节"),
    ("2026-04-06", "清明节"),
    ("2026-05-01", "劳动节"),
    ("2026-05-02", "劳动节"),
    ("2026-05-03", "劳动节"),
    ("2026-05-04", "劳动节"),
    ("2026-05-05", "劳动节"),
    ("2026-06-19", "端午节"),
    ("2026-06-20", "端午节"),
    ("2026-06-21", "端午节"),
    ("2026-09-25", "中秋节"),
    ("2026-09-26", "中秋节"),
    ("2026-09-27", "中秋节"),
    ("2026-10-01", "国庆节"),
    ("2026-10-02", "国庆节"),
    ("2026-10-03", "国庆节"),
    ("2026-10-04", "国庆节"),
    ("2026-10-05", "国庆节"),
    ("2026-10-06", "国庆节"),
    ("2026-10-07", "国庆节"),
    // 2027
    ("2027-01-01", "元旦"),
    ("2027-01-02", "元旦"),
    ("2027-01-03", "元旦"),
    ("2027-02-06", "春节"),
    ("2027-02-07", "春节"),
    ("2027-02-08", "春节"),
    ("2027-02-09", "春节"),
    ("2027-02-10", "春节"),
    ("2027-02-11", "春节"),
    ("2027-02-12", "春节"),
    ("2027-04-03", "清明节"),
    ("2027-04-04", "清明节"),
    ("2027-04-05", "清明节"),
    ("2027-05-01", "劳动节"),
    ("2027-05-02", "劳动节"),
    ("2027-05-03", "劳动节"),
    ("2027-05-04", "劳动节"),
    ("2027-05-05", "劳动节"),
    ("2027-06-09", "端午节"),
    ("2027-06-10", "端午节"),
    ("2027-06-11", "端午节"),
    ("2027-09-15", "中秋节"),
    ("2027-09-16", "中秋节"),
    ("2027-09-17", "中秋节"),
    ("2027-10-01", "国庆节"),
    ("2027-10-02", "国庆节"),
    ("2027-10-03", "国庆节"),
    ("2027-10-04", "国庆节"),
    ("2027-10-05", "国庆节"),
    ("2027-10-06", "国庆节"),
    ("2027-10-07", "国庆节"),
];

/// 2025-2027 年中国法定周末调休补班日
const BUILTIN_CN_WORKDAYS: &[(&str, &str)] = &[
    // 2025
    ("2025-01-26", "春节调休补班"),
    ("2025-02-08", "春节调休补班"),
    ("2025-04-27", "劳动节调休补班"),
    ("2025-09-28", "国庆节调休补班"),
    ("2025-10-11", "国庆节调休补班"),
    // 2026
    ("2026-01-04", "元旦调休补班"),
    ("2026-02-14", "春节调休补班"),
    ("2026-02-28", "春节调休补班"),
    ("2026-05-09", "劳动节调休补班"),
    ("2026-09-20", "国庆节调休补班"),
    ("2026-10-10", "国庆节调休补班"),
    // 2027
    ("2027-02-14", "春节调休补班"),
    ("2027-05-08", "劳动节调休补班"),
    ("2027-10-09", "国庆节调休补班"),
    ("2027-10-10", "国庆节调休补班"),
];

/// 从数据目录加载可选节假日覆盖文件；不存在或读取失败时返回空覆盖表
pub fn load_holiday_overrides(data_dir: &Path) -> Option<HolidayOverrides> {
    let path = data_dir.join("holidays_override.json");
    if !path.exists() {
        return None;
    }
    let raw = std::fs::read_to_string(&path).ok()?;
    let trimmed = raw.trim_start_matches('\u{feff}').trim();
    if trimmed.is_empty() {
        return None;
    }
    serde_json::from_str::<HolidayOverrides>(trimmed).ok()
}

fn find_builtin(table: &[(&'static str, &'static str)], key: &str) -> Option<&'static str> {
    table
        .iter()
        .find(|(d, _)| *d == key)
        .map(|(_, name)| *name)
}

/// 获取指定日期的「休 / 班」法定角标（普通周末不额外显示角标）
pub fn day_badge(date: NaiveDate, overrides: Option<&HolidayOverrides>) -> Option<CalendarDayBadge> {
    let key = date.format("%Y-%m-%d").to_string();

    if let Some(ov) = overrides {
        if let Some(name) = ov.workdays.get(&key) {
            return Some(CalendarDayBadge {
                kind: "workday".to_string(),
                label: "班".to_string(),
                name: if name.trim().is_empty() {
                    "调休补班".to_string()
                } else {
                    name.trim().to_string()
                },
            });
        }
        if let Some(name) = ov.holidays.get(&key) {
            return Some(CalendarDayBadge {
                kind: "holiday".to_string(),
                label: "休".to_string(),
                name: if name.trim().is_empty() {
                    "法定假日".to_string()
                } else {
                    name.trim().to_string()
                },
            });
        }
    }

    if let Some(name) = find_builtin(BUILTIN_CN_WORKDAYS, &key) {
        return Some(CalendarDayBadge {
            kind: "workday".to_string(),
            label: "班".to_string(),
            name: name.to_string(),
        });
    }
    if let Some(name) = find_builtin(BUILTIN_CN_HOLIDAYS, &key) {
        return Some(CalendarDayBadge {
            kind: "holiday".to_string(),
            label: "休".to_string(),
            name: name.to_string(),
        });
    }
    None
}

/// 判断是否为法定休息日或常规双休日（调休补班日返回 false）
pub fn is_cn_holiday(date: NaiveDate, overrides: Option<&HolidayOverrides>) -> bool {
    if let Some(badge) = day_badge(date, overrides) {
        return badge.kind == "holiday";
    }
    matches!(date.weekday(), Weekday::Sat | Weekday::Sun)
}

/// 判断是否为中国法定显式放假日（仅含法定节假日，不含普通双休日）
pub fn is_cn_statutory_holiday(date: NaiveDate, overrides: Option<&HolidayOverrides>) -> bool {
    day_badge(date, overrides).is_some_and(|b| b.kind == "holiday")
}

/// 判断是否为中国法定工作日（非法定假日，包含周一~周五工作日及周末调休补班日）
pub fn is_cn_workday(date: NaiveDate, overrides: Option<&HolidayOverrides>) -> bool {
    !is_cn_holiday(date, overrides)
}

/// 返回整月所有包含「休 / 班」角标的日期映射
pub fn month_day_badges(
    year: i32,
    month: u32,
    overrides: Option<&HolidayOverrides>,
) -> HashMap<String, CalendarDayBadge> {
    let mut map = HashMap::new();
    if !(1..=12).contains(&month) {
        return map;
    }
    for day in 1..=31 {
        let Some(date) = NaiveDate::from_ymd_opt(year, month, day) else {
            break;
        };
        if let Some(badge) = day_badge(date, overrides) {
            map.insert(date.format("%Y-%m-%d").to_string(), badge);
        }
    }
    map
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_builtin_cn_holidays_and_makeup_workdays() {
        // 2026 国庆与前后调休补班
        let oct1 = NaiveDate::from_ymd_opt(2026, 10, 1).unwrap();
        let oct10 = NaiveDate::from_ymd_opt(2026, 10, 10).unwrap(); // 周六补班
        let oct11 = NaiveDate::from_ymd_opt(2026, 10, 11).unwrap(); // 普通周日
        let oct12 = NaiveDate::from_ymd_opt(2026, 10, 12).unwrap(); // 普通周一

        assert!(is_cn_holiday(oct1, None));
        assert!(!is_cn_workday(oct1, None));
        assert_eq!(day_badge(oct1, None).unwrap().label, "休");

        assert!(!is_cn_holiday(oct10, None));
        assert!(is_cn_workday(oct10, None));
        assert_eq!(day_badge(oct10, None).unwrap().label, "班");

        assert!(is_cn_holiday(oct11, None));
        assert!(!is_cn_statutory_holiday(oct11, None));
        assert!(day_badge(oct11, None).is_none());

        assert!(is_cn_workday(oct12, None));
        assert!(day_badge(oct12, None).is_none());

        let badges = month_day_badges(2026, 10, None);
        assert_eq!(badges.get("2026-10-01").unwrap().label, "休");
        assert_eq!(badges.get("2026-10-10").unwrap().label, "班");
        assert!(!badges.contains_key("2026-10-11"));
    }

    #[test]
    fn custom_json_overrides_take_precedence() {
        let dir = std::env::temp_dir().join(format!("capsule_hol_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let json = r#"{
            "holidays": { "2028-05-01": "自定义五一" },
            "workdays": { "2026-10-04": "紧急值班" }
        }"#;
        std::fs::write(dir.join("holidays_override.json"), json).unwrap();
        let ov = load_holiday_overrides(&dir).expect("应读取到覆盖文件");

        let custom_hol = NaiveDate::from_ymd_opt(2028, 5, 1).unwrap();
        assert!(is_cn_holiday(custom_hol, Some(&ov)));
        assert_eq!(day_badge(custom_hol, Some(&ov)).unwrap().name, "自定义五一");

        let override_work = NaiveDate::from_ymd_opt(2026, 10, 4).unwrap();
        assert!(is_cn_workday(override_work, Some(&ov)));
        assert_eq!(day_badge(override_work, Some(&ov)).unwrap().label, "班");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
