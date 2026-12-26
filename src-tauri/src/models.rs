use chrono::{
    DateTime, Datelike, Duration as ChronoDuration, FixedOffset, Local, NaiveDate, NaiveTime,
    TimeZone, Timelike, Utc,
};
use cron::Schedule as CronSchedule;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::str::FromStr;
use uuid::Uuid;

fn default_true() -> bool {
    true
}

pub fn is_false(v: &bool) -> bool {
    !*v
}

fn default_timezone() -> String {
    "local".to_string()
}

/// 提醒来源中文标签（用于前端与溯源卡片统一展示）
pub fn source_display_label(src: TaskSource) -> &'static str {
    match src {
        TaskSource::Manual => "手动/自然语言",
        TaskSource::PassiveHarness => "Harness 感知",
        TaskSource::PassiveClipboard => "剪贴板哨兵",
        TaskSource::PassiveBrowser => "浏览器伴侣",
        TaskSource::PassiveScreen => "屏幕无感识图",
        TaskSource::PassiveApi => "外部接入 API",
    }
}

/// 归一化并截断溯源原文摘录，控制持久化体积
pub fn clip_snippet(raw: &str, max_chars: usize) -> Option<String> {
    let normalized = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = normalized.trim();
    if trimmed.is_empty() {
        return None;
    }
    let count = trimmed.chars().count();
    if count <= max_chars {
        Some(trimmed.to_string())
    } else {
        let head: String = trimmed.chars().take(max_chars.max(12)).collect();
        Some(format!("{head}..."))
    }
}

/// 剥离网址中的广告、归因及渠道追踪参数（如 utm_* / gclid / spm_id_from / is_sa 等），保留业务核心参数
pub fn sanitize_tracking_url(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.len() < 8 {
        return trimmed.to_string();
    }
    let is_http = trimmed.get(..7).is_some_and(|s| s.eq_ignore_ascii_case("http://"))
        || trimmed.get(..8).is_some_and(|s| s.eq_ignore_ascii_case("https://"));
    if !is_http {
        return trimmed.to_string();
    }

    let (before_frag, frag_opt) = match trimmed.split_once('#') {
        Some((a, b)) => (a, Some(b)),
        None => (trimmed, None),
    };
    let Some((base, query)) = before_frag.split_once('?') else {
        return trimmed.to_string();
    };

    const STRIP_PREFIXES: &[&str] = &["utm_", "gad_", "track_", "tracking_"];
    const STRIP_EXACT: &[&str] = &[
        "gclid",
        "gbraid",
        "wbraid",
        "gclsrc",
        "fbclid",
        "msclkid",
        "yclid",
        "spm_id_from",
        "vd_source",
        "from_spmid",
        "spm",
        "scm",
        "share_source",
        "share_medium",
        "share_plat",
        "share_session_id",
        "share_tag",
        "bbid",
        "buvid",
        "is_sa",
        "campaign_id",
        "ad_id",
        "adgroup_id",
        "android-min-version",
        "ios-min-version",
        "pt",
        "mt",
        "ct",
        "click_id",
        "bd_vid",
        "hmsr",
        "hmpl",
        "hmcu",
        "hmkw",
        "hmci",
        "se",
    ];

    let mut kept: Vec<String> = Vec::new();
    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let key = pair.split('=').next().unwrap_or("").trim();
        if key.is_empty() {
            continue;
        }
        let key_lower = key.to_ascii_lowercase();
        if STRIP_PREFIXES.iter().any(|p| key_lower.starts_with(p))
            || STRIP_EXACT.iter().any(|k| key_lower == *k)
        {
            continue;
        }
        if !kept.iter().any(|existing| existing == pair) {
            kept.push(pair.to_string());
        }
    }

    let mut out = if kept.is_empty() {
        base.to_string()
    } else {
        format!("{base}?{}", kept.join("&"))
    };
    if let Some(frag) = frag_opt {
        if !frag.is_empty() {
            out.push('#');
            out.push_str(frag);
        }
    }
    out
}

/// 调度类型：单次定时、Cron 循环、固定间隔循环或柔性条件监听
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ScheduleType {
    Once,
    Cron,
    Interval,
    Watch,
}

/// 提醒分级优先级：轻提醒 / 标准提醒 / 强提醒
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum ReminderPriority {
    Low,
    #[default]
    Normal,
    Urgent,
}

/// 休眠/关机错过触发时间后的处理策略
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum MissedPolicy {
    #[default]
    Skip,
    CatchUpOnce,
}

/// 中国法定节假日调度过滤模式（仅作用于 Cron 循环任务）
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum HolidayMode {
    #[default]
    None,
    /// 仅中国法定工作日执行（自动跳过法定节假日，并在周末调休补班日正常执行）
    CnWorkday,
    /// 跳过法定节假日（法定休假日不触发，其余日期按 Cron 表达式执行）
    CnSkipHoliday,
}

/// 任务调度规则
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Schedule {
    #[serde(rename = "type")]
    pub schedule_type: ScheduleType,
    #[serde(default)]
    pub expr: Option<String>,
    #[serde(default)]
    pub run_at: Option<DateTime<FixedOffset>>,
    #[serde(default = "default_timezone")]
    pub timezone: String,
    #[serde(default)]
    pub missed_policy: MissedPolicy,
    /// V2 watch 任务巡检间隔（小时）
    #[serde(default)]
    pub check_interval_hours: Option<u32>,
    /// V2 watch 任务自动过期时间
    #[serde(default)]
    pub expires_at: Option<DateTime<FixedOffset>>,
    /// V2 watch 持续监控触发后的冷却时间（小时）
    #[serde(default)]
    pub cooldown_hours: Option<u32>,
    /// V5 Cron 节假日/调休过滤模式
    #[serde(default)]
    pub holiday_mode: HolidayMode,
    /// 固定间隔循环分钟数（用于 ScheduleType::Interval，范围 1..=43200）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interval_minutes: Option<u32>,
    /// 每日允许触发窗口起始时间（如 "09:00"）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_start_hhmm: Option<String>,
    /// 每日允许触发窗口结束时间（如 "18:00"）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_end_hhmm: Option<String>,
    /// 键鼠离席（>= 3 分钟）时自动跳过本次间隔提醒
    #[serde(default, skip_serializing_if = "is_false")]
    pub skip_when_afk: bool,
    /// Cron 月底触发标记（每月最后一天 28/29/30/31 日执行）
    #[serde(default, skip_serializing_if = "is_false")]
    pub monthly_last_day: bool,
}

impl Default for Schedule {
    fn default() -> Self {
        Self {
            schedule_type: ScheduleType::Once,
            expr: None,
            run_at: None,
            timezone: default_timezone(),
            missed_policy: MissedPolicy::default(),
            check_interval_hours: None,
            expires_at: None,
            cooldown_hours: None,
            holiday_mode: HolidayMode::default(),
            interval_minutes: None,
            active_start_hhmm: None,
            active_end_hhmm: None,
            skip_when_afk: false,
            monthly_last_day: false,
        }
    }
}

/// 任务生成来源（兼容 V1 默认 manual）
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum TaskSource {
    #[default]
    Manual,
    PassiveHarness,
    PassiveClipboard,
    PassiveBrowser,
    PassiveScreen,
    PassiveApi,
}

impl TaskSource {
    pub fn as_str(&self) -> &'static str {
        match self {
            TaskSource::Manual => "manual",
            TaskSource::PassiveHarness => "passive_harness",
            TaskSource::PassiveClipboard => "passive_clipboard",
            TaskSource::PassiveBrowser => "passive_browser",
            TaskSource::PassiveScreen => "passive_screen",
            TaskSource::PassiveApi => "passive_api",
        }
    }
}

/// 语义场景分类（用于精确控制每类日常/工作内容的提醒策略）
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum ReminderCategory {
    AiQuota,
    MeetingTodo,
    FuzzyTodo,
    PromoEvent,
    RecurringCheckin,
    ProductWatch,
}

impl ReminderCategory {
    pub fn as_str(&self) -> &'static str {
        match self {
            ReminderCategory::AiQuota => "ai_quota",
            ReminderCategory::MeetingTodo => "meeting_todo",
            ReminderCategory::FuzzyTodo => "fuzzy_todo",
            ReminderCategory::PromoEvent => "promo_event",
            ReminderCategory::RecurringCheckin => "recurring_checkin",
            ReminderCategory::ProductWatch => "product_watch",
        }
    }

    pub fn display_label(&self) -> &'static str {
        match self {
            ReminderCategory::AiQuota => "AI 额度刷新",
            ReminderCategory::MeetingTodo => "会议与截止待办",
            ReminderCategory::FuzzyTodo => "模糊口语待办",
            ReminderCategory::PromoEvent => "活动抢购/预告",
            ReminderCategory::RecurringCheckin => "周期签到/打卡",
            ReminderCategory::ProductWatch => "新品发售/降价盯梢",
        }
    }

    pub fn from_str_opt(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "ai_quota" | "quota" => Some(ReminderCategory::AiQuota),
            "meeting_todo" | "meeting" | "todo" => Some(ReminderCategory::MeetingTodo),
            "fuzzy_todo" | "fuzzy" => Some(ReminderCategory::FuzzyTodo),
            "promo_event" | "promo" | "event" => Some(ReminderCategory::PromoEvent),
            "recurring_checkin" | "checkin" | "cron" => Some(ReminderCategory::RecurringCheckin),
            "product_watch" | "watch" => Some(ReminderCategory::ProductWatch),
            _ => None,
        }
    }
}

/// 根据任务字段推断语义场景分类（向下兼容历史任务或未显式标注 category 的结构化推送）
pub fn infer_task_category(task: &Task) -> ReminderCategory {
    if let Some(cat) = task.category {
        return cat;
    }
    if task.quota_brand_key.is_some() {
        return ReminderCategory::AiQuota;
    }
    if task.needs_time_clarification {
        return ReminderCategory::FuzzyTodo;
    }
    match task.schedule.schedule_type {
        ScheduleType::Watch => ReminderCategory::ProductWatch,
        ScheduleType::Cron | ScheduleType::Interval => ReminderCategory::RecurringCheckin,
        ScheduleType::Once => {
            let title_low = task.title.to_ascii_lowercase();
            let reason_low = task
                .suggest_reason
                .as_deref()
                .unwrap_or("")
                .to_ascii_lowercase();
            let combined = format!("{title_low}\n{reason_low}");
            if combined.contains("额度刷新")
                || combined.contains("配额")
                || combined.contains("quota")
            {
                return ReminderCategory::AiQuota;
            }
            const PROMO_HINTS: &[&str] = &[
                "抢购", "秒杀", "周年", "福利夜", "优惠券", "领券", "百亿补贴", "发售",
                "开售", "开抢", "预售", "放票", "二开", "公测", "前瞻直播", "直播预告",
                "定档", "限免",
            ];
            if PROMO_HINTS.iter().any(|k| combined.contains(k)) {
                return ReminderCategory::PromoEvent;
            }
            ReminderCategory::MeetingTodo
        }
    }
}

/// 任务生命周期状态（兼容 V1 默认 active）
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    #[default]
    Active,
    PendingConfirm,
    Triggered,
    Expired,
    Dismissed,
}

/// V2 柔性条件探针类型
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum ProbeType {
    #[default]
    UrlFetch,
    Shell,
    AgentSearch,
}

/// V2 条件触发模式（一次性归档 / 持续冷却再监控）
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum TriggerMode {
    #[default]
    OneShot,
    #[serde(alias = "continuous")]
    Recurring,
}

/// V2 柔性条件监听规则与上次快照状态
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct WatchCondition {
    pub probe_type: ProbeType,
    pub target: String,
    pub rule: String,
    pub keywords: Vec<String>,
    pub trigger_mode: TriggerMode,
    pub last_snapshot_hash: Option<String>,
    pub last_checked_at: Option<DateTime<FixedOffset>>,
    pub last_summary: Option<String>,
    #[serde(default)]
    pub consecutive_failures: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
}

/// 任务可执行动作（支持串联）
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Action {
    Notify {
        message: String,
        #[serde(default = "default_true")]
        sound: bool,
    },
    Open {
        target: String,
    },
    Launch {
        target: String,
        #[serde(default)]
        args: Vec<String>,
        #[serde(default)]
        cwd: Option<String>,
        #[serde(default = "default_true")]
        detached: bool,
    },
}

/// 任务运行时状态
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct TaskState {
    pub created_at: Option<DateTime<FixedOffset>>,
    pub last_run_at: Option<DateTime<FixedOffset>>,
    pub next_run_at: Option<DateTime<FixedOffset>>,
    pub snooze_until: Option<DateTime<FixedOffset>>,
    /// 区分用户主动暂停与单次任务执行完毕停用
    #[serde(default)]
    pub paused: bool,
}

/// 倒计时运行状态
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum CountdownStatus {
    #[default]
    Idle,
    Running,
    Paused,
    Finished,
}

/// 番茄工作法当前阶段
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum PomodoroPhase {
    #[default]
    None,
    Focus,
    ShortBreak,
}

fn default_focus_secs() -> u64 {
    1500
}

pub(crate) fn default_break_secs() -> u64 {
    300
}

fn new_timer_id() -> String { Uuid::new_v4().to_string() }

/// 倒计时完整快照（用于前后端同步与持久化）
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CountdownState {
    #[serde(default = "new_timer_id")]
    pub id: String,
    pub title: String,
    pub total_secs: u64,
    pub remaining_secs: u64,
    pub status: CountdownStatus,
    pub end_at: Option<DateTime<FixedOffset>>,
    pub updated_at: Option<DateTime<FixedOffset>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub linked_task_id: Option<String>,
    #[serde(default)]
    pub pomodoro_enabled: bool,
    #[serde(default)]
    pub pomodoro_phase: PomodoroPhase,
    #[serde(default = "default_focus_secs")]
    pub focus_secs: u64,
    #[serde(default = "default_break_secs")]
    pub break_secs: u64,
    #[serde(default)]
    pub completed_pomodoros: u32,
}

impl Default for CountdownState {
    fn default() -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            title: "专注倒计时".to_string(),
            total_secs: 1500,
            remaining_secs: 1500,
            status: CountdownStatus::Idle,
            end_at: None,
            updated_at: None,
            linked_task_id: None,
            pomodoro_enabled: false,
            pomodoro_phase: PomodoroPhase::None,
            focus_secs: 1500,
            break_secs: default_break_secs(),
            completed_pomodoros: 0,
        }
    }
}

/// 今日及累计番茄专注统计摘要
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct FocusStatsSummary {
    pub today_pomodoros: u32,
    pub today_focus_minutes: u32,
    pub total_focus_sessions: u32,
}

/// 执行与操作历史记录条目
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HistoryEntry {
    pub id: String,
    pub timestamp: DateTime<FixedOffset>,
    pub kind: String,
    pub title: String,
    pub detail: String,
    pub ok: bool,
}

/// 自定义存储目录（缓存与历史）状态摘要
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct StorageInfo {
    pub custom_dir: String,
    pub effective_root: String,
    pub cache_dir: String,
    pub history_dir: String,
    pub cache_entries: usize,
    pub history_count: usize,
}

/// 提醒全链路溯源信息（记录捕获时刻、来源渠道、原窗口/链接、原始文本摘录与触发判断依据）
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct TaskProvenance {
    pub captured_at: Option<DateTime<FixedOffset>>,
    pub source_label: String,
    pub app_or_window: Option<String>,
    pub source_url: Option<String>,
    pub matched_snippet: Option<String>,
    pub rule_reason: Option<String>,
}

/// 任务完整模型（对应 tasks.json 数组元素；所有 V2 新增字段均为 #[serde(default)] 向下兼容 V1）
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Task {
    pub id: String,
    pub title: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub source: TaskSource,
    #[serde(default)]
    pub status: TaskStatus,
    #[serde(default)]
    pub fingerprint: Option<String>,
    pub schedule: Schedule,
    #[serde(default)]
    pub condition: Option<WatchCondition>,
    pub actions: Vec<Action>,
    #[serde(default)]
    pub state: TaskState,
    /// V2 无感建议弹出时的简短引导说明
    #[serde(default)]
    pub suggest_reason: Option<String>,
    /// 双提醒（提前准备 + 准点开始）的伴生准点触发时刻
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub companion_run_at: Option<DateTime<FixedOffset>>,
    /// 双提醒分组 ID（同组主/伴生提醒合并展示并联动暂停/恢复/删除/撤销）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_id: Option<String>,
    /// AI 额度产品去重键（同一产品再次捕获刷新倒计时时原地更新原任务）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quota_brand_key: Option<String>,
    /// 模糊时间待澄清标记（如“等下开会/拿东西”，等待用户选倒计时或具体时刻）
    #[serde(default, skip_serializing_if = "is_false")]
    pub needs_time_clarification: bool,
    /// 语义场景分类（向下兼容旧任务，缺失时按 infer_task_category 推断）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<ReminderCategory>,
    /// 提醒重要程度分级（缺失时按分类自动推断：会议/截止待办为 Urgent，其余 Normal）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<ReminderPriority>,
    /// 全链路溯源详情
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provenance: Option<TaskProvenance>,
}

/// 解析任务生效的提醒分级（未显式设置时，会议/截止待办自动升级为强提醒 Urgent）
pub fn effective_priority(task: &Task) -> ReminderPriority {
    if let Some(p) = task.priority {
        return p;
    }
    match infer_task_category(task) {
        ReminderCategory::MeetingTodo => ReminderPriority::Urgent,
        _ => ReminderPriority::Normal,
    }
}

fn default_parse_source() -> String {
    "llm".to_string()
}

/// 自然语言编译后的待确认预览载荷
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ParsedTaskPreview {
    pub task: Task,
    pub next_runs: Vec<DateTime<FixedOffset>>,
    pub summary: String,
    /// 解析来源："local"（本地零 Token）| "cache"（本地缓存）| "llm"（大模型编译）
    #[serde(default = "default_parse_source")]
    pub source: String,
    /// 是否仅含模糊时间（需前端询问倒计时或具体时刻）
    #[serde(default)]
    pub needs_time_clarification: bool,
    /// 单次图片/文本识别提取到多条日程时的附加任务列表
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extra_tasks: Vec<Task>,
}

/// 运行期自然语言解析命中与 API 节省统计
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ParseStats {
    pub local_hits: u64,
    pub cache_hits: u64,
    pub llm_calls: u64,
}

fn default_true_pet() -> bool {
    true
}

fn default_rig_eye_color() -> String {
    "#4c3840".to_string()
}

fn default_rig_paw_fill() -> String {
    "#fdf6ee".to_string()
}

fn default_rig_paw_outline() -> String {
    "#543f46".to_string()
}

fn default_rig_paw_pad() -> String {
    "#f9b2c4".to_string()
}

fn default_rig_parallax() -> f64 {
    0.5
}

/// 分层骨骼画布尺寸（兼容 KuroCat layers.json）
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PetRigCanvas {
    pub w: f64,
    pub h: f64,
}

/// 分层骨骼二维锚点
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PetRigPoint {
    pub x: f64,
    pub y: f64,
}

/// 单侧眼部矢量闭眼/笑眼几何参数
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PetRigEyeBox {
    pub cx: f64,
    pub cy: f64,
    pub rx: f64,
    pub ry: f64,
}

/// 双眼闭眼/笑眼配置
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PetRigEyes {
    pub left: PetRigEyeBox,
    pub right: PetRigEyeBox,
    #[serde(default = "default_rig_eye_color")]
    pub color: String,
}

/// 动态小猫手（打字/点击联动）参数
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PetRigPaws {
    #[serde(rename = "leftShoulder")]
    pub left_shoulder: PetRigPoint,
    #[serde(rename = "rightShoulder")]
    pub right_shoulder: PetRigPoint,
    #[serde(default = "default_rig_paw_fill")]
    pub fill: String,
    #[serde(default = "default_rig_paw_outline")]
    pub outline: String,
    #[serde(default = "default_rig_paw_pad")]
    pub pad: String,
}

/// 分层骨骼单层部件定义
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PetRigLayer {
    pub file: String,
    #[serde(default)]
    pub resolved_path: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub name: String,
    #[serde(default)]
    pub z: i32,
    #[serde(default = "default_rig_parallax")]
    pub parallax: f64,
    #[serde(default)]
    pub role: String,
    #[serde(default, rename = "headGroup")]
    pub head_group: bool,
    #[serde(default, rename = "pivotX")]
    pub pivot_x: Option<f64>,
    #[serde(default, rename = "pivotY")]
    pub pivot_y: Option<f64>,
}

/// 兼容 KuroCat layers.json 的完整 2D 分层骨骼清单
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PetRigManifest {
    pub canvas: PetRigCanvas,
    #[serde(default, rename = "headPivot")]
    pub head_pivot: Option<PetRigPoint>,
    #[serde(default)]
    pub eyes: Option<PetRigEyes>,
    #[serde(default, rename = "showPaws")]
    pub show_paws: bool,
    #[serde(default)]
    pub paws: Option<PetRigPaws>,
    #[serde(default)]
    pub layers: Vec<PetRigLayer>,
}

/// 皮肤布局配置
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SkinLayout {
    pub edge_width: String,
    pub capsule_radius: String,
    /// 贴边待机形态："pill"（默认极简侧边条）| "pet"（可选外挂桌宠精灵/骨骼）
    pub idle_mode: String,
    /// 桌宠待机态逻辑宽度（px，自动钳位 48..=300）
    pub idle_width: f64,
    /// 桌宠待机态逻辑高度（px，自动钳位 48..=320）
    pub idle_height: f64,
    /// 桌宠展开胶囊的触发方式："click"（点击展开，防误触）| "hover"（悬停展开）
    pub pet_trigger: String,
    /// 贴靠屏幕左侧时是否自动水平翻转桌宠朝向
    pub pet_flip_on_left: bool,
    /// 是否允许桌宠自由拖放至桌面任意位置（拖近左右边缘 28px 内自动贴边吸附）
    #[serde(default = "default_true_pet")]
    pub pet_free_drag: bool,
    /// 骨骼桌宠是否在脚下渲染 KuroCat 同款迷你机械键盘与小白鼠（None 时由 rig.showPaws 自动决定）
    #[serde(default)]
    pub pet_show_desk: Option<bool>,
}

impl Default for SkinLayout {
    fn default() -> Self {
        Self {
            edge_width: "4px".to_string(),
            capsule_radius: "16px".to_string(),
            idle_mode: "pill".to_string(),
            idle_width: 112.0,
            idle_height: 128.0,
            pet_trigger: "click".to_string(),
            pet_flip_on_left: true,
            pet_free_drag: true,
            pet_show_desk: None,
        }
    }
}

impl SkinLayout {
    pub fn is_pet_mode(&self) -> bool {
        self.idle_mode.eq_ignore_ascii_case("pet")
    }

    pub fn normalized_idle_size(&self) -> (f64, f64) {
        let w = if self.idle_width.is_finite() {
            self.idle_width.clamp(48.0, 360.0)
        } else {
            112.0
        };
        let h = if self.idle_height.is_finite() {
            self.idle_height.clamp(48.0, 380.0)
        } else {
            128.0
        };
        (w, h)
    }
}

/// 皮肤可选媒体资源路径（相对于皮肤包根目录）
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SkinAssets {
    pub avatar_idle: String,
    pub avatar_alert: String,
    pub avatar_suggest: String,
    pub pet_idle: String,
    pub pet_hover: String,
    pub pet_drag: String,
    pub pet_alert: String,
    pub pet_suggest: String,
    /// 可选：兼容 KuroCat 的分层骨骼清单路径（如 "rig/layers.json" 或 "layers.json"）
    pub pet_rig: String,
    pub sound_notify: String,
    pub sound_launch: String,
    pub sound_suggest: String,
}

/// 皮肤清单协议（对应 manifest.json）
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SkinManifest {
    pub id: String,
    pub name: String,
    #[serde(default = "default_skin_version")]
    pub version: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub layout: SkinLayout,
    #[serde(default)]
    pub assets: SkinAssets,
}

fn default_skin_version() -> String {
    "1.0.0".to_string()
}

fn default_skin_idle_mode() -> String {
    "pill".to_string()
}

/// 皮肤列表摘要项
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SkinSummary {
    pub id: String,
    pub name: String,
    pub version: String,
    pub is_builtin: bool,
    #[serde(default = "default_skin_idle_mode")]
    pub idle_mode: String,
    #[serde(default)]
    pub has_rig: bool,
    #[serde(default)]
    pub description: String,
}

/// 已解析为规范本地路径的皮肤媒体资源（供前端通过 convertFileSrc 加载）
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SkinResolvedAssets {
    pub avatar_idle: String,
    pub avatar_alert: String,
    pub avatar_suggest: String,
    pub pet_idle: String,
    pub pet_hover: String,
    pub pet_drag: String,
    pub pet_alert: String,
    pub pet_suggest: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pet_rig: Option<PetRigManifest>,
    pub sound_notify: String,
    pub sound_launch: String,
    pub sound_suggest: String,
}

/// 推送给前端的完整皮肤激活载荷
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SkinPayload {
    pub manifest: SkinManifest,
    pub theme_css: String,
    pub assets: SkinResolvedAssets,
    pub degraded: bool,
    pub message: Option<String>,
}

/// 休眠错过或离座未读提醒补报条目
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MissedReminderItem {
    pub task_id: String,
    pub title: String,
    pub due_at: DateTime<FixedOffset>,
    pub detected_at: DateTime<FixedOffset>,
    pub schedule_type: ScheduleType,
    /// "missed_sleep"（休眠/关机错过）| "afk_unread"（离座期间触发未读）
    pub reason_kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_url: Option<String>,
}

/// 离座归来主动汇总未读提醒事件载荷（capsule://afk-return-digest）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AfkReturnDigestPayload {
    pub items: Vec<MissedReminderItem>,
    pub away_mins: u64,
}

/// 后端发往前端的提醒事件负载（capsule://alert）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AlertEventPayload {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub countdown_title: Option<String>,
    pub task_id: String,
    pub title: String,
    pub message: String,
    pub sound: bool,
    pub triggered_at: DateTime<FixedOffset>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provenance: Option<TaskProvenance>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_url: Option<String>,
    #[serde(default)]
    pub user_idle: bool,
    /// 生效分级优先级（Low / Normal / Urgent）
    #[serde(default)]
    pub priority: ReminderPriority,
    /// 强提醒未确认复响间隔秒数（0 = 不复响）
    #[serde(default)]
    pub nag_repeat_secs: u64,
    /// 强提醒未确认最大复响次数
    #[serde(default)]
    pub nag_max_repeats: u8,
    /// 弹窗直达主动作目标（如会议链接 / 网页 / 应用名）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub primary_open_target: Option<String>,
    /// 弹窗直达主动作按钮文案
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub primary_open_label: Option<String>,
    /// 当前是否属于「提前准备 + 准点开始」组内且伴生准点任务仍在激活待发状态
    #[serde(default)]
    pub has_companion_pending: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_id: Option<String>,
}

/// 后端发往前端的自动化执行反馈事件负载（capsule://launch）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LaunchEventPayload {
    pub task_id: String,
    pub title: String,
    pub action_type: String,
    pub target: String,
    pub ok: bool,
    pub message: String,
}

/// 后端发往前端的无感轻建议事件负载（capsule://suggest）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SuggestEventPayload {
    pub task: Task,
    pub reason: String,
}

/// 后端自动激活正式提醒后推送给胶囊的 5 秒撤销提示载荷（capsule://auto-activated）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AutoActivatedEventPayload {
    pub task: Task,
    #[serde(default)]
    pub extra_tasks: Vec<Task>,
    pub reason: String,
    #[serde(default)]
    pub updated_existing: bool,
}

/// 日历单日日程展示项
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CalendarOccurrence {
    pub date: String,
    pub time_label: String,
    pub sort_at: DateTime<FixedOffset>,
    pub task_id: String,
    #[serde(default)]
    pub group_id: Option<String>,
    pub title: String,
    pub schedule_type: ScheduleType,
    pub status: TaskStatus,
    pub enabled: bool,
    pub is_companion: bool,
    pub needs_time_clarification: bool,
    pub source: TaskSource,
    #[serde(default)]
    pub provenance: Option<TaskProvenance>,
}

/// 日历整月日程响应结构
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CalendarMonthView {
    pub year: i32,
    pub month: u32,
    pub occurrences: Vec<CalendarOccurrence>,
    /// 本月中国法定节假日/调休角标（key 为 YYYY-MM-DD）
    #[serde(default)]
    pub day_badges: HashMap<String, crate::holidays::CalendarDayBadge>,
}

/// 条件探针单次检查结果（用于 run_watch_now 与 capsule://watch_update）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WatchCheckResult {
    pub task_id: String,
    pub matched: bool,
    pub skipped_unchanged: bool,
    pub confidence: f64,
    pub summary: String,
    pub extracted_value: Option<String>,
    pub checked_at: DateTime<FixedOffset>,
    pub error: Option<String>,
}

/// 本地接入服务运行信息与 Harness 接入提示（get_ingest_info）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IngestInfo {
    pub enabled: bool,
    pub base_url: String,
    pub suggest_url: String,
    pub health_url: String,
    pub auth_required: bool,
    pub active_watches: usize,
    pub pending_suggestions: usize,
    pub harness_prompt: String,
}

/// 防打扰状态快照（get_fatigue_status）
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct FatigueStatus {
    pub dnd_mode: bool,
    pub today_date: String,
    pub today_suggestions: u32,
    pub max_suggestions_per_day: u32,
    pub muted_sources: Vec<String>,
    #[serde(default)]
    pub downgraded_sources: Vec<String>,
    #[serde(default)]
    pub today_passive_llm_calls: u32,
    #[serde(default)]
    pub passive_llm_daily_limit: u32,
}

/// 本地 Windows 离线 OCR 引擎就绪状态（get_ocr_status）
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OcrStatusInfo {
    pub available: bool,
    pub languages: Vec<String>,
    pub preferred_language: Option<String>,
    pub hint: String,
}

/// 单次屏幕窗口无感扫描结果（scan_screen_now）
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ScreenScanResult {
    pub window_title: String,
    pub process_name: String,
    pub ocr_chars: usize,
    pub snippet: String,
    pub matched_reason: Option<String>,
    pub url: Option<String>,
    pub suggested: bool,
    pub status_reason: String,
    pub task_title: Option<String>,
    #[serde(default)]
    pub extra_count: usize,
}

/// 当前桌面可见应用窗口摘要（供设置页一键勾选进程使用）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OpenWindowItem {
    pub process_name: String,
    pub title: String,
}

/// 计算输入文本的小写十六进制 SHA-256 摘要
pub fn sha256_hex(input: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(input.as_bytes());
    let bytes = hasher.finalize();
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

/// 为任务或监听主题生成稳定指纹，供防打扰去重冷却使用
pub fn compute_task_fingerprint(title: &str, target: Option<&str>) -> String {
    let norm = |s: &str| -> String {
        s.split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .trim()
            .to_ascii_lowercase()
    };
    let raw_target = target.map(norm).unwrap_or_default();
    let seed = if !raw_target.is_empty() {
        if raw_target.starts_with("http://") || raw_target.starts_with("https://") {
            raw_target
                .split('#')
                .next()
                .unwrap_or(&raw_target)
                .trim_end_matches('/')
                .to_string()
        } else {
            format!("{}::{}", norm(title), raw_target)
        }
    } else {
        norm(title)
    };
    sha256_hex(&seed)
}

/// 剥离双提醒提前主任务标题末尾的「（提前XX分钟）」后缀，恢复纯净事件名称
pub fn strip_lead_suffix(title: &str) -> String {
    let trimmed = title.trim();
    if let Some(pos) = trimmed.rfind("（提前").or_else(|| trimmed.rfind("(提前")) {
        let tail = &trimmed[pos..];
        if (tail.ends_with("分钟）") || tail.ends_with("分钟)"))
            && trimmed[..pos].trim().chars().count() >= 2
        {
            return trimmed[..pos].trim().to_string();
        }
    }
    trimmed.to_string()
}

/// 根据提前准备主任务构建配套的准点开始提醒任务（一次确认/激活双提醒）
pub fn build_companion_ontime_task(
    primary: &Task,
    on_time_dt: DateTime<FixedOffset>,
    now: DateTime<FixedOffset>,
) -> Result<Task, String> {
    let base_title = strip_lead_suffix(&primary.title);
    let event_str = on_time_dt.format("%m-%d %H:%M").to_string();
    let mut actions = vec![Action::Notify {
        message: format!("「{base_title}」已到开始时间（{event_str}）"),
        sound: true,
    }];
    for act in &primary.actions {
        if !matches!(act, Action::Notify { .. }) {
            actions.push(act.clone());
        }
    }
    let fp = compute_task_fingerprint(
        &format!("{base_title}::ontime@{}", on_time_dt.format("%Y-%m-%dT%H:%M")),
        None,
    );
    let companion_provenance = primary.provenance.as_ref().map(|p| {
        let mut cp = p.clone();
        let suffix = "伴生准点开始提醒";
        cp.rule_reason = Some(match cp.rule_reason.as_deref() {
            Some(r) if !r.trim().is_empty() => format!("{r}（{suffix}）"),
            _ => suffix.to_string(),
        });
        cp
    });
    let mut task = Task {
        id: String::new(),
        title: base_title,
        enabled: true,
        source: primary.source,
        status: TaskStatus::Active,
        fingerprint: Some(fp),
        schedule: Schedule {
            schedule_type: ScheduleType::Once,
            expr: None,
            run_at: Some(on_time_dt),
            timezone: if primary.schedule.timezone.trim().is_empty() {
                "local".to_string()
            } else {
                primary.schedule.timezone.clone()
            },
            missed_policy: primary.schedule.missed_policy.clone(),
            check_interval_hours: None,
            expires_at: None,
            cooldown_hours: None,
            holiday_mode: HolidayMode::None,
            ..Default::default()
        },
        condition: None,
        actions,
        state: TaskState {
            created_at: Some(now),
            last_run_at: None,
            next_run_at: None,
            snooze_until: None,
            paused: false,
        },
        suggest_reason: primary.suggest_reason.clone(),
        companion_run_at: None,
        group_id: primary.group_id.clone(),
        quota_brand_key: None,
        needs_time_clarification: false,
        category: primary.category,
        priority: primary.priority,
        provenance: companion_provenance,
    };
    validate_and_prepare_task(&mut task, now)?;
    Ok(task)
}

const DOW_NAMES: [&str; 7] = ["SUN", "MON", "TUE", "WED", "THU", "FRI", "SAT"];

fn dow_num_to_name(num: u32) -> Result<&'static str, String> {
    match num {
        0 | 7 => Ok("SUN"),
        1 => Ok("MON"),
        2 => Ok("TUE"),
        3 => Ok("WED"),
        4 => Ok("THU"),
        5 => Ok("FRI"),
        6 => Ok("SAT"),
        _ => Err(format!("周几数值越界: {num}（仅支持 0-7）")),
    }
}

fn parse_dow_index(token: &str) -> Result<usize, String> {
    if let Ok(n) = token.parse::<u32>() {
        return match n {
            0 | 7 => Ok(0),
            1..=6 => Ok(n as usize),
            _ => Err(format!("周几数值越界: {n}（仅支持 0-7）")),
        };
    }
    match token.to_ascii_uppercase().as_str() {
        "SUN" => Ok(0),
        "MON" => Ok(1),
        "TUE" => Ok(2),
        "WED" => Ok(3),
        "THU" => Ok(4),
        "FRI" => Ok(5),
        "SAT" => Ok(6),
        _ => Err(format!("不支持的周几标识: {token}")),
    }
}

/// 将标准 5 位 Unix Cron 的星期字段（0/7=周日, 1=周一..6=周六）标准化为英文缩写，消除 Rust cron crate 的 0/1 偏移歧义
fn normalize_unix_dow_field(dow: &str) -> Result<String, String> {
    let trimmed = dow.trim();
    if trimmed.is_empty() {
        return Err("Cron 星期字段不能为空".to_string());
    }

    let mut out_parts = Vec::new();
    for item in trimmed.split(',') {
        let item = item.trim();
        if item.is_empty() {
            return Err(format!("非法 Cron 星期表达式: {dow}"));
        }

        let (base, step_opt) = match item.split_once('/') {
            Some((b, s)) => {
                let step: usize = s
                    .parse()
                    .map_err(|_| format!("非法 Cron 步长: {item}"))?;
                if step == 0 {
                    return Err(format!("Cron 步长不能为 0: {item}"));
                }
                (b.trim(), Some(step))
            }
            None => (item, None),
        };

        if base == "*" || base == "?" {
            if let Some(step) = step_opt {
                let indices: Vec<&str> = (0..7).step_by(step).map(|i| DOW_NAMES[i]).collect();
                out_parts.push(indices.join(","));
            } else {
                out_parts.push(base.to_string());
            }
            continue;
        }

        if let Some((start_raw, end_raw)) = base.split_once('-') {
            let start_idx = parse_dow_index(start_raw.trim())?;
            let end_idx = parse_dow_index(end_raw.trim())?;
            let step = step_opt.unwrap_or(1);

            if start_idx <= end_idx && start_idx >= 1 && step == 1 {
                out_parts.push(format!("{}-{}", DOW_NAMES[start_idx], DOW_NAMES[end_idx]));
            } else {
                // 含周日(0/7)或带步长/跨周边界时直接展开为精确英文缩写列表
                let mut seq = Vec::new();
                let mut cur = start_idx;
                loop {
                    seq.push(cur);
                    if cur == end_idx {
                        break;
                    }
                    cur = (cur + 1) % 7;
                    if seq.len() > 7 {
                        break;
                    }
                }
                let mapped: Vec<&str> = seq
                    .into_iter()
                    .step_by(step)
                    .map(|i| DOW_NAMES[i])
                    .collect();
                out_parts.push(mapped.join(","));
            }
            continue;
        }

        if let Ok(num) = base.parse::<u32>() {
            let name = dow_num_to_name(num)?;
            if let Some(step) = step_opt {
                let start = parse_dow_index(name)?;
                let mapped: Vec<&str> = (start..7).step_by(step).map(|i| DOW_NAMES[i]).collect();
                out_parts.push(mapped.join(","));
            } else {
                out_parts.push(name.to_string());
            }
        } else {
            let idx = parse_dow_index(base)?;
            if let Some(step) = step_opt {
                let mapped: Vec<&str> = (idx..7).step_by(step).map(|i| DOW_NAMES[i]).collect();
                out_parts.push(mapped.join(","));
            } else {
                out_parts.push(DOW_NAMES[idx].to_string());
            }
        }
    }

    Ok(out_parts.join(","))
}

/// 将标准 5 位 Unix Cron（min hour dom month dow）转换为 6 位格式（秒位补 0）并解析校验
pub fn normalize_to_5_field_cron(expr: &str) -> Result<String, String> {
    let parts: Vec<&str> = expr.split_whitespace().collect();
    let five = match parts.len() {
        5 => parts,
        6 => {
            // 容忍大模型偶发带上首部秒位（例如 "0 0 20 * * 1-5"）
            if parts[0] == "0" {
                parts[1..].to_vec()
            } else {
                return Err(format!("Cron 表达式必须为 5 位标准格式: {expr}"));
            }
        }
        _ => return Err(format!("Cron 表达式必须为 5 位标准格式（当前 {} 位）: {expr}", parts.len())),
    };
    Ok(five.join(" "))
}

/// 解析标准 5 位 Unix Cron 表达式为 cron::Schedule
pub fn parse_unix_cron_schedule(expr: &str) -> Result<CronSchedule, String> {
    let canonical = normalize_to_5_field_cron(expr)?;
    let parts: Vec<&str> = canonical.split_whitespace().collect();
    let normalized_dow = normalize_unix_dow_field(parts[4])?;
    let six_field = format!(
        "0 {} {} {} {} {}",
        parts[0], parts[1], parts[2], parts[3], normalized_dow
    );
    CronSchedule::from_str(&six_field)
        .map_err(|e| format!("Cron 表达式解析失败 ({canonical}): {e}"))
}

fn parse_hhmm_mins(raw: &str) -> Option<u32> {
    let (h_raw, m_raw) = raw.trim().split_once(':')?;
    let h: u32 = h_raw.trim().parse().ok()?;
    let m: u32 = m_raw.trim().parse().ok()?;
    if h <= 23 && m <= 59 {
        Some(h * 60 + m)
    } else {
        None
    }
}

fn is_last_day_of_month(d: NaiveDate) -> bool {
    d.succ_opt().is_some_and(|n| n.month() != d.month())
}

fn matches_interval_day(
    d: NaiveDate,
    schedule: &Schedule,
    overrides: Option<&crate::holidays::HolidayOverrides>,
) -> bool {
    let ok_holiday = match schedule.holiday_mode {
        HolidayMode::None => true,
        HolidayMode::CnWorkday => crate::holidays::is_cn_workday(d, overrides),
        HolidayMode::CnSkipHoliday => !crate::holidays::is_cn_statutory_holiday(d, overrides),
    };
    if !ok_holiday {
        return false;
    }
    match schedule.expr.as_deref().map(str::trim) {
        Some("1-5") => d.weekday().number_from_monday() <= 5,
        Some("6,0") | Some("0,6") => d.weekday().number_from_monday() >= 6,
        _ => true,
    }
}

/// 计算指定调度规则在 after 之后的最多 count 次触发时间
pub fn compute_next_runs(
    schedule: &Schedule,
    after: DateTime<FixedOffset>,
    count: usize,
) -> Result<Vec<DateTime<FixedOffset>>, String> {
    if count == 0 {
        return Ok(Vec::new());
    }

    match schedule.schedule_type {
        ScheduleType::Once => {
            let run_at = schedule
                .run_at
                .ok_or_else(|| "单次任务缺少 schedule.run_at 时间戳".to_string())?;
            if run_at > after {
                Ok(vec![run_at])
            } else {
                Ok(Vec::new())
            }
        }
        ScheduleType::Cron => {
            let expr = schedule
                .expr
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "循环任务缺少 schedule.expr 表达式".to_string())?;
            let parsed = parse_unix_cron_schedule(expr)?;
            let tz = schedule.timezone.trim();
            let h_mode = schedule.holiday_mode;
            let monthly_last = schedule.monthly_last_day;
            let matches_holiday_mode = |dt: DateTime<FixedOffset>| -> bool {
                let d = dt.date_naive();
                if monthly_last && !is_last_day_of_month(d) {
                    return false;
                }
                match h_mode {
                    HolidayMode::None => true,
                    HolidayMode::CnWorkday => crate::holidays::is_cn_workday(d, None),
                    HolidayMode::CnSkipHoliday => {
                        !crate::holidays::is_cn_statutory_holiday(d, None)
                    }
                }
            };

            let max_scan = if h_mode == HolidayMode::None && !monthly_last {
                count
            } else {
                2048usize
            };

            let mut results = Vec::with_capacity(count);
            if tz.eq_ignore_ascii_case("utc") {
                let after_utc = after.with_timezone(&Utc);
                for dt in parsed.after(&after_utc).take(max_scan) {
                    let fixed = dt.fixed_offset();
                    if matches_holiday_mode(fixed) {
                        results.push(fixed);
                        if results.len() >= count {
                            break;
                        }
                    }
                }
            } else if tz.is_empty() || tz.eq_ignore_ascii_case("local") {
                let after_local = after.with_timezone(&Local);
                for dt in parsed.after(&after_local).take(max_scan) {
                    let fixed = dt.fixed_offset();
                    if matches_holiday_mode(fixed) {
                        results.push(fixed);
                        if results.len() >= count {
                            break;
                        }
                    }
                }
            } else if let Ok(offset) = FixedOffset::from_str(tz) {
                let after_offset = offset.from_utc_datetime(&after.naive_utc());
                for dt in parsed.after(&after_offset).take(max_scan) {
                    if matches_holiday_mode(dt) {
                        results.push(dt);
                        if results.len() >= count {
                            break;
                        }
                    }
                }
            } else {
                // 其他未知时区字符串默认按本地时区处理，避免崩溃
                let after_local = after.with_timezone(&Local);
                for dt in parsed.after(&after_local).take(max_scan) {
                    let fixed = dt.fixed_offset();
                    if matches_holiday_mode(fixed) {
                        results.push(fixed);
                        if results.len() >= count {
                            break;
                        }
                    }
                }
            }
            Ok(results)
        }
        ScheduleType::Interval => {
            let interval_mins = i64::from(schedule.interval_minutes.unwrap_or(60).clamp(1, 43_200));
            let win_start = schedule
                .active_start_hhmm
                .as_deref()
                .and_then(parse_hhmm_mins);
            let win_end = schedule
                .active_end_hhmm
                .as_deref()
                .and_then(parse_hhmm_mins);
            let mut results = Vec::with_capacity(count);
            let offset = *after.offset();

            if interval_mins < 1440 && win_start.is_some() {
                let s_mins = win_start.unwrap_or(0);
                let e_mins = win_end.unwrap_or(23 * 60 + 59).max(s_mins);
                for day_off in 0..400i64 {
                    let d = after.date_naive() + ChronoDuration::days(day_off);
                    if !matches_interval_day(d, schedule, None) {
                        continue;
                    }
                    let mut m = s_mins as i64;
                    while m <= e_mins as i64 {
                        let hh = (m / 60) as u32;
                        let mm = (m % 60) as u32;
                        if let Some(t) = NaiveTime::from_hms_opt(hh, mm, 0) {
                            if let Some(cand) = offset.from_local_datetime(&d.and_time(t)).earliest()
                            {
                                if cand > after {
                                    results.push(cand);
                                    if results.len() >= count {
                                        return Ok(results);
                                    }
                                }
                            }
                        }
                        m += interval_mins;
                    }
                }
                return Ok(results);
            }

            let base_anchor = schedule.run_at.unwrap_or(after);
            let mut cur = if base_anchor > after {
                base_anchor
            } else {
                let diff = (after - base_anchor).num_minutes().max(0);
                let steps = diff / interval_mins + 1;
                base_anchor + ChronoDuration::minutes(steps * interval_mins)
            };
            for _ in 0..2048 {
                let d = cur.date_naive();
                let mins_of_day = cur.hour() * 60 + cur.minute();
                let in_win = match (win_start, win_end) {
                    (Some(s), Some(e)) if s <= e => mins_of_day >= s && mins_of_day <= e,
                    (Some(s), None) => mins_of_day >= s,
                    (None, Some(e)) => mins_of_day <= e,
                    _ => true,
                };
                if cur > after && in_win && matches_interval_day(d, schedule, None) {
                    results.push(cur);
                    if results.len() >= count {
                        break;
                    }
                }
                cur += ChronoDuration::minutes(interval_mins);
            }
            Ok(results)
        }
        ScheduleType::Watch => {
            let interval_h = schedule.check_interval_hours.unwrap_or(12).clamp(1, 168);
            let mut results = Vec::with_capacity(count);
            let mut cur = after;
            for _ in 0..count {
                cur += ChronoDuration::hours(i64::from(interval_h));
                results.push(cur);
            }
            Ok(results)
        }
    }
}

/// 校验并规范化任务对象，填充默认 id / created_at / next_run_at，返回未来 3 次触发时间
pub fn validate_and_prepare_task(
    task: &mut Task,
    now: DateTime<FixedOffset>,
) -> Result<Vec<DateTime<FixedOffset>>, String> {
    task.title = task.title.trim().to_string();
    if task.title.is_empty() {
        return Err("任务标题不能为空".to_string());
    }

    if task.actions.is_empty() {
        return Err("任务至少需要包含一个动作（notify / open / launch）".to_string());
    }

    for action in &mut task.actions {
        match action {
            Action::Notify { message, .. } => {
                *message = message.trim().to_string();
                if message.is_empty() {
                    *message = task.title.clone();
                }
            }
            Action::Open { target } => {
                *target = target.trim().to_string();
                if target.is_empty() {
                    return Err("open 动作缺少 target 目标".to_string());
                }
            }
            Action::Launch { target, cwd, .. } => {
                *target = target.trim().to_string();
                if target.is_empty() {
                    return Err("launch 动作缺少 target 命令".to_string());
                }
                if let Some(dir) = cwd {
                    let trimmed = dir.trim().to_string();
                    *cwd = if trimmed.is_empty() { None } else { Some(trimmed) };
                }
            }
        }
    }

    if task.id.trim().is_empty() {
        task.id = Uuid::new_v4().to_string();
    }

    if task.state.created_at.is_none() {
        task.state.created_at = Some(now);
    }

    let first_open_url = task.actions.iter().find_map(|a| {
        if let Action::Open { target } = a {
            let t = target.trim();
            (!t.is_empty()).then_some(t.to_string())
        } else {
            None
        }
    });

    match task.schedule.schedule_type {
        ScheduleType::Once => {
            task.schedule.expr = None;
            if task.needs_time_clarification
                && task.status == TaskStatus::PendingConfirm
                && task.schedule.run_at.is_none()
            {
                if task
                    .fingerprint
                    .as_deref()
                    .map(str::trim)
                    .unwrap_or("")
                    .is_empty()
                {
                    task.fingerprint = Some(compute_task_fingerprint(
                        &task.title,
                        first_open_url.as_deref(),
                    ));
                }
                task.state.next_run_at = None;
                return Ok(Vec::new());
            }
            let run_at = task
                .schedule
                .run_at
                .ok_or_else(|| "单次任务缺少 run_at 时间".to_string())?;
            if task.enabled && run_at <= now {
                return Err("单次任务的触发时间必须晚于当前时间".to_string());
            }
            if task.status == TaskStatus::PendingConfirm
                && task
                    .fingerprint
                    .as_deref()
                    .map(str::trim)
                    .unwrap_or("")
                    .is_empty()
            {
                task.fingerprint = Some(compute_task_fingerprint(
                    &task.title,
                    first_open_url.as_deref(),
                ));
            }
            if task.status == TaskStatus::PendingConfirm {
                // 待确认建议阶段不激活调度，确认后才计算并激活 next_run_at
                task.state.next_run_at = None;
                Ok(Vec::new())
            } else {
                task.state.next_run_at = if task.enabled { Some(run_at) } else { None };
                Ok(if task.enabled { vec![run_at] } else { Vec::new() })
            }
        }
        ScheduleType::Cron => {
            let expr = task
                .schedule
                .expr
                .as_deref()
                .ok_or_else(|| "循环任务缺少 cron 表达式".to_string())?;
            let canonical = normalize_to_5_field_cron(expr)?;
            let _ = parse_unix_cron_schedule(&canonical)?;
            task.schedule.expr = Some(canonical);
            task.schedule.run_at = None;
            if task.schedule.timezone.trim().is_empty() {
                task.schedule.timezone = "local".to_string();
            }
            if task.status == TaskStatus::PendingConfirm
                && task
                    .fingerprint
                    .as_deref()
                    .map(str::trim)
                    .unwrap_or("")
                    .is_empty()
            {
                task.fingerprint = Some(compute_task_fingerprint(
                    &task.title,
                    first_open_url.as_deref(),
                ));
            }

            let next_runs = compute_next_runs(&task.schedule, now, 3)?;
            if next_runs.is_empty() {
                return Err("该 Cron 表达式在未来无法触发".to_string());
            }
            if task.status == TaskStatus::PendingConfirm {
                task.state.next_run_at = None;
                Ok(Vec::new())
            } else {
                task.state.next_run_at = if task.enabled {
                    Some(next_runs[0])
                } else {
                    None
                };
                Ok(next_runs)
            }
        }
        ScheduleType::Interval => {
            let interval_m = task.schedule.interval_minutes.unwrap_or(60).clamp(1, 43_200);
            task.schedule.interval_minutes = Some(interval_m);
            if let Some(s) = task.schedule.active_start_hhmm.as_deref() {
                let mins = parse_hhmm_mins(s)
                    .ok_or_else(|| format!("间隔任务起始时间格式无效: {s}"))?;
                task.schedule.active_start_hhmm = Some(format!("{:02}:{:02}", mins / 60, mins % 60));
            }
            if let Some(e) = task.schedule.active_end_hhmm.as_deref() {
                let mins = parse_hhmm_mins(e)
                    .ok_or_else(|| format!("间隔任务结束时间格式无效: {e}"))?;
                task.schedule.active_end_hhmm = Some(format!("{:02}:{:02}", mins / 60, mins % 60));
            }
            if task.schedule.timezone.trim().is_empty() {
                task.schedule.timezone = "local".to_string();
            }
            if task.status == TaskStatus::PendingConfirm
                && task
                    .fingerprint
                    .as_deref()
                    .map(str::trim)
                    .unwrap_or("")
                    .is_empty()
            {
                task.fingerprint = Some(compute_task_fingerprint(
                    &task.title,
                    first_open_url.as_deref(),
                ));
            }
            let next_runs = compute_next_runs(&task.schedule, now, 3)?;
            if next_runs.is_empty() {
                return Err("间隔循环规则在未来无法计算出触发时间".to_string());
            }
            if task.status == TaskStatus::PendingConfirm {
                task.state.next_run_at = None;
                Ok(Vec::new())
            } else {
                task.state.next_run_at = if task.enabled {
                    Some(next_runs[0])
                } else {
                    None
                };
                Ok(next_runs)
            }
        }
        ScheduleType::Watch => {
            let cond = task
                .condition
                .as_mut()
                .ok_or_else(|| "条件监控任务缺少 condition 配置".to_string())?;
            cond.target = cond.target.trim().to_string();
            cond.rule = cond.rule.trim().to_string();
            if cond.target.is_empty() {
                return Err("条件监控任务缺少 condition.target 目标".to_string());
            }
            if cond.rule.is_empty() {
                return Err("条件监控任务缺少 condition.rule 触发规则".to_string());
            }
            cond.keywords = cond
                .keywords
                .iter()
                .map(|k| k.trim().to_string())
                .filter(|k| !k.is_empty())
                .collect();

            task.schedule.expr = None;
            task.schedule.run_at = None;
            if task.schedule.timezone.trim().is_empty() {
                task.schedule.timezone = "local".to_string();
            }
            let interval_h = task.schedule.check_interval_hours.unwrap_or(12).clamp(1, 168);
            task.schedule.check_interval_hours = Some(interval_h);
            let cooldown_h = task.schedule.cooldown_hours.unwrap_or(24).clamp(1, 720);
            task.schedule.cooldown_hours = Some(cooldown_h);
            if task.schedule.expires_at.is_none() {
                task.schedule.expires_at = Some(now + ChronoDuration::days(60));
            }

            if task
                .fingerprint
                .as_deref()
                .map(str::trim)
                .unwrap_or("")
                .is_empty()
            {
                task.fingerprint = Some(compute_task_fingerprint(&task.title, Some(&cond.target)));
            }

            if task.enabled && task.status == TaskStatus::Active {
                let next_at = match task.state.next_run_at {
                    Some(existing) if existing > now => existing,
                    _ => now + ChronoDuration::hours(i64::from(interval_h)),
                };
                task.state.next_run_at = Some(next_at);
                Ok(vec![next_at])
            } else {
                if task.status != TaskStatus::Active {
                    task.state.next_run_at = None;
                }
                Ok(Vec::new())
            }
        }
    }
}

/// 展开指定年月的全部日历日程（支持可选本地节假日覆盖文件）
pub fn compute_calendar_month_occurrences_with_overrides(
    tasks: &[Task],
    year: i32,
    month: u32,
    now: DateTime<FixedOffset>,
    overrides: Option<&crate::holidays::HolidayOverrides>,
) -> CalendarMonthView {
    let day_badges = crate::holidays::month_day_badges(year, month, overrides);
    if !(1..=12).contains(&month) {
        return CalendarMonthView {
            year,
            month: month.clamp(1, 12),
            occurrences: Vec::new(),
            day_badges,
        };
    }

    let Some(start_date) = NaiveDate::from_ymd_opt(year, month, 1) else {
        return CalendarMonthView {
            year,
            month,
            occurrences: Vec::new(),
            day_badges,
        };
    };
    let (next_year, next_month) = if month == 12 {
        (year + 1, 1)
    } else {
        (year, month + 1)
    };
    let Some(next_date) = NaiveDate::from_ymd_opt(next_year, next_month, 1) else {
        return CalendarMonthView {
            year,
            month,
            occurrences: Vec::new(),
            day_badges,
        };
    };

    let offset = *now.offset();
    let Some(month_start) = start_date
        .and_hms_opt(0, 0, 0)
        .and_then(|ndt| offset.from_local_datetime(&ndt).earliest())
    else {
        return CalendarMonthView {
            year,
            month,
            occurrences: Vec::new(),
            day_badges,
        };
    };
    let Some(month_end) = next_date
        .and_hms_opt(0, 0, 0)
        .and_then(|ndt| offset.from_local_datetime(&ndt).earliest())
    else {
        return CalendarMonthView {
            year,
            month,
            occurrences: Vec::new(),
            day_badges,
        };
    };

    let mut occurrences = Vec::new();
    for task in tasks {
        if task.status == TaskStatus::Dismissed {
            continue;
        }
        let is_companion = task.group_id.is_some() && task.companion_run_at.is_none();

        match task.schedule.schedule_type {
            ScheduleType::Once => {
                if task.needs_time_clarification
                    && task.status == TaskStatus::PendingConfirm
                    && task.schedule.run_at.is_none()
                {
                    let d = now.date_naive();
                    if d >= start_date && d < next_date {
                        occurrences.push(CalendarOccurrence {
                            date: d.format("%Y-%m-%d").to_string(),
                            time_label: "待定时间".to_string(),
                            sort_at: now,
                            task_id: task.id.clone(),
                            group_id: task.group_id.clone(),
                            title: task.title.clone(),
                            schedule_type: task.schedule.schedule_type.clone(),
                            status: task.status,
                            enabled: task.enabled,
                            is_companion: false,
                            needs_time_clarification: true,
                            source: task.source,
                            provenance: task.provenance.clone(),
                        });
                    }
                    continue;
                }

                if let Some(raw_dt) = task.state.snooze_until.or(task.schedule.run_at) {
                    let local_dt = raw_dt.with_timezone(&offset);
                    if local_dt >= month_start && local_dt < month_end {
                        occurrences.push(CalendarOccurrence {
                            date: local_dt.date_naive().format("%Y-%m-%d").to_string(),
                            time_label: local_dt.format("%H:%M").to_string(),
                            sort_at: local_dt,
                            task_id: task.id.clone(),
                            group_id: task.group_id.clone(),
                            title: task.title.clone(),
                            schedule_type: task.schedule.schedule_type.clone(),
                            status: task.status,
                            enabled: task.enabled,
                            is_companion,
                            needs_time_clarification: task.needs_time_clarification,
                            source: task.source,
                            provenance: task.provenance.clone(),
                        });
                    }
                }
            }
            ScheduleType::Cron => {
                if matches!(task.status, TaskStatus::Triggered | TaskStatus::Expired) {
                    continue;
                }
                let Some(expr) = task
                    .schedule
                    .expr
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                else {
                    continue;
                };
                let Ok(parsed) = parse_unix_cron_schedule(expr) else {
                    continue;
                };
                let cursor_fixed = month_start - ChronoDuration::seconds(1);
                let mut day_counts: HashMap<NaiveDate, usize> = HashMap::new();
                let ticks: Vec<DateTime<FixedOffset>> =
                    if task.schedule.timezone.trim().eq_ignore_ascii_case("utc") {
                        let c_utc = cursor_fixed.with_timezone(&Utc);
                        parsed
                            .after(&c_utc)
                            .take(5000)
                            .map(|dt| dt.with_timezone(&offset))
                            .collect()
                    } else {
                        parsed.after(&cursor_fixed).take(5000).collect()
                    };

                for dt in ticks {
                    if dt >= month_end {
                        break;
                    }
                    if dt < month_start {
                        continue;
                    }
                    let d = dt.date_naive();
                    if task.schedule.monthly_last_day && !is_last_day_of_month(d) {
                        continue;
                    }
                    let allowed_by_holiday = match task.schedule.holiday_mode {
                        HolidayMode::None => true,
                        HolidayMode::CnWorkday => crate::holidays::is_cn_workday(d, overrides),
                        HolidayMode::CnSkipHoliday => {
                            !crate::holidays::is_cn_statutory_holiday(d, overrides)
                        }
                    };
                    if !allowed_by_holiday {
                        continue;
                    }
                    let cnt = day_counts.entry(d).or_insert(0);
                    if *cnt >= 3 {
                        continue;
                    }
                    *cnt += 1;
                    occurrences.push(CalendarOccurrence {
                        date: d.format("%Y-%m-%d").to_string(),
                        time_label: dt.format("%H:%M").to_string(),
                        sort_at: dt,
                        task_id: task.id.clone(),
                        group_id: task.group_id.clone(),
                        title: task.title.clone(),
                        schedule_type: task.schedule.schedule_type.clone(),
                        status: task.status,
                        enabled: task.enabled,
                        is_companion: false,
                        needs_time_clarification: false,
                        source: task.source,
                        provenance: task.provenance.clone(),
                    });
                }
            }
            ScheduleType::Interval => {
                if matches!(task.status, TaskStatus::Triggered | TaskStatus::Expired) {
                    continue;
                }
                let cursor = month_start - ChronoDuration::seconds(1);
                let Ok(ticks) = compute_next_runs(&task.schedule, cursor, 96) else {
                    continue;
                };
                let mut day_counts: HashMap<NaiveDate, usize> = HashMap::new();
                for dt in ticks {
                    if dt >= month_end {
                        break;
                    }
                    if dt < month_start {
                        continue;
                    }
                    let d = dt.date_naive();
                    if !matches_interval_day(d, &task.schedule, overrides) {
                        continue;
                    }
                    let cnt = day_counts.entry(d).or_insert(0);
                    if *cnt >= 3 {
                        continue;
                    }
                    *cnt += 1;
                    occurrences.push(CalendarOccurrence {
                        date: d.format("%Y-%m-%d").to_string(),
                        time_label: dt.format("%H:%M").to_string(),
                        sort_at: dt,
                        task_id: task.id.clone(),
                        group_id: task.group_id.clone(),
                        title: task.title.clone(),
                        schedule_type: task.schedule.schedule_type.clone(),
                        status: task.status,
                        enabled: task.enabled,
                        is_companion: false,
                        needs_time_clarification: false,
                        source: task.source,
                        provenance: task.provenance.clone(),
                    });
                }
            }
            ScheduleType::Watch => {
                if !matches!(task.status, TaskStatus::Active | TaskStatus::PendingConfirm) {
                    continue;
                }
                let raw_dt = task
                    .state
                    .next_run_at
                    .or(task.state.created_at)
                    .unwrap_or(now);
                let local_dt = raw_dt.with_timezone(&offset);
                if local_dt >= month_start && local_dt < month_end {
                    occurrences.push(CalendarOccurrence {
                        date: local_dt.date_naive().format("%Y-%m-%d").to_string(),
                        time_label: "条件盯梢".to_string(),
                        sort_at: local_dt,
                        task_id: task.id.clone(),
                        group_id: task.group_id.clone(),
                        title: task.title.clone(),
                        schedule_type: task.schedule.schedule_type.clone(),
                        status: task.status,
                        enabled: task.enabled,
                        is_companion: false,
                        needs_time_clarification: false,
                        source: task.source,
                        provenance: task.provenance.clone(),
                    });
                }
            }
        }
    }

    occurrences.sort_by(|a, b| a.sort_at.cmp(&b.sort_at).then_with(|| a.task_id.cmp(&b.task_id)));
    CalendarMonthView {
        year,
        month,
        occurrences,
        day_badges,
    }
}

/// 展开指定年月的全部日历日程（覆盖单次定时、Cron 月内全展开、条件监控及模糊待定事项）
#[allow(dead_code)]
pub fn compute_calendar_month_occurrences(
    tasks: &[Task],
    year: i32,
    month: u32,
    now: DateTime<FixedOffset>,
) -> CalendarMonthView {
    compute_calendar_month_occurrences_with_overrides(tasks, year, month, now, None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Datelike, Weekday};

    #[test]
    fn cron_weekday_range_1_to_5_matches_mon_to_fri_only() {
        let sched = parse_unix_cron_schedule("0 20 * * 1-5").expect("应正确解析 0 20 * * 1-5");
        let start = DateTime::parse_from_rfc3339("2026-11-16T00:00:00+08:00").unwrap();
        let runs: Vec<DateTime<FixedOffset>> = sched.after(&start).take(7).collect();
        assert_eq!(runs.len(), 7);
        for dt in &runs {
            let wd = dt.weekday();
            assert!(
                matches!(
                    wd,
                    Weekday::Mon | Weekday::Tue | Weekday::Wed | Weekday::Thu | Weekday::Fri
                ),
                "1-5 不应包含周末，实际得到 {wd:?} ({dt})"
            );
        }
    }

    #[test]
    fn cron_sunday_0_and_7_and_saturday_6_match_expected_weekdays() {
        let start = DateTime::parse_from_rfc3339("2026-11-16T00:00:00+08:00").unwrap();

        let sun0 = parse_unix_cron_schedule("0 9 * * 0").unwrap();
        let next0 = sun0.after(&start).next().unwrap();
        assert_eq!(next0.weekday(), Weekday::Sun);

        let sun7 = parse_unix_cron_schedule("0 9 * * 7").unwrap();
        let next7 = sun7.after(&start).next().unwrap();
        assert_eq!(next7.weekday(), Weekday::Sun);

        let sat6 = parse_unix_cron_schedule("0 9 * * 6").unwrap();
        let next6 = sat6.after(&start).next().unwrap();
        assert_eq!(next6.weekday(), Weekday::Sat);
    }

    #[test]
    fn cron_invalid_expressions_fail() {
        assert!(parse_unix_cron_schedule("* * *").is_err());
        assert!(parse_unix_cron_schedule("65 20 * * 1-5").is_err());
        assert!(parse_unix_cron_schedule("0 20 * * 8").is_err());
    }

    #[test]
    fn legacy_v1_task_deserializes_with_v2_defaults_and_watch_prepares() {
        let legacy_json = r#"{
          "id": "v1-1",
          "title": "V1 旧任务",
          "enabled": true,
          "schedule": {
            "type": "once",
            "run_at": "2027-01-01T09:00:00+08:00"
          },
          "actions": [{ "type": "notify", "message": "旧任务提醒" }]
        }"#;
        let v1: Task = serde_json::from_str(legacy_json).expect("应无报错解析 V1 任务");
        assert_eq!(v1.source, TaskSource::Manual);
        assert_eq!(v1.status, TaskStatus::Active);
        assert!(v1.condition.is_none());
        assert!(v1.fingerprint.is_none());

        let now = DateTime::parse_from_rfc3339("2026-11-20T12:00:00+08:00").unwrap();
        let mut watch_task = Task {
            id: String::new(),
            title: "关注 XX 手机上市".to_string(),
            enabled: true,
            source: TaskSource::PassiveHarness,
            status: TaskStatus::PendingConfirm,
            fingerprint: None,
            schedule: Schedule {
                schedule_type: ScheduleType::Watch,
                expr: None,
                run_at: None,
                timezone: "local".to_string(),
                missed_policy: MissedPolicy::Skip,
                check_interval_hours: Some(6),
                expires_at: None,
                cooldown_hours: None,
                holiday_mode: HolidayMode::None,
                ..Default::default()
            },
            condition: Some(WatchCondition {
                probe_type: ProbeType::UrlFetch,
                target: "https://example.com/phone-x#top".to_string(),
                rule: "已正式开售".to_string(),
                keywords: vec!["开售".to_string(), "  ".to_string()],
                trigger_mode: TriggerMode::OneShot,
                ..Default::default()
            }),
            actions: vec![Action::Notify {
                message: String::new(),
                sound: true,
            }],
            state: TaskState::default(),
            suggest_reason: Some("检测到你在看未上市商品".to_string()),
            category: None,
            companion_run_at: None,
            group_id: None,
            quota_brand_key: None,
            needs_time_clarification: false,
            priority: None,
            provenance: None,
        };

        let runs = validate_and_prepare_task(&mut watch_task, now).expect("Watch 建议应校验通过");
        assert!(runs.is_empty(), "PendingConfirm 状态下不应预先排期");
        assert!(watch_task.state.next_run_at.is_none());
        assert!(watch_task.schedule.expires_at.is_some());
        assert_eq!(watch_task.condition.as_ref().unwrap().keywords, vec!["开售"]);
        assert_eq!(
            watch_task.fingerprint.as_deref(),
            Some(sha256_hex("https://example.com/phone-x").as_str())
        );

        watch_task.status = TaskStatus::Active;
        let active_runs = validate_and_prepare_task(&mut watch_task, now).unwrap();
        assert_eq!(active_runs.len(), 1);
        assert_eq!(active_runs[0], now + ChronoDuration::hours(6));
    }

    #[test]
    fn pending_confirm_once_and_cron_stay_unscheduled_until_confirmed() {
        let now = DateTime::parse_from_rfc3339("2026-11-20T12:00:00+08:00").unwrap();
        let target_dt = now + ChronoDuration::hours(2);

        let mut once_pending = Task {
            id: String::new(),
            title: "B站限时抢购".to_string(),
            enabled: true,
            source: TaskSource::PassiveScreen,
            status: TaskStatus::PendingConfirm,
            fingerprint: None,
            schedule: Schedule {
                schedule_type: ScheduleType::Once,
                expr: None,
                run_at: Some(target_dt),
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
                    message: "活动即将开始".to_string(),
                    sound: true,
                },
                Action::Open {
                    target: "https://www.bilibili.com/activity".to_string(),
                },
            ],
            state: TaskState::default(),
            suggest_reason: Some("提前 5 分钟提醒".to_string()),
            category: None,
            companion_run_at: None,
            group_id: None,
            quota_brand_key: None,
            needs_time_clarification: false,
            priority: None,
            provenance: None,
        };

        let r1 = validate_and_prepare_task(&mut once_pending, now).unwrap();
        assert!(r1.is_empty());
        assert!(once_pending.state.next_run_at.is_none());
        assert!(once_pending.fingerprint.is_some());

        once_pending.status = TaskStatus::Active;
        let r1_active = validate_and_prepare_task(&mut once_pending, now).unwrap();
        assert_eq!(r1_active, vec![target_dt]);
        assert_eq!(once_pending.state.next_run_at, Some(target_dt));

        let mut cron_pending = Task {
            id: String::new(),
            title: "每日签到领积分".to_string(),
            enabled: true,
            source: TaskSource::PassiveScreen,
            status: TaskStatus::PendingConfirm,
            fingerprint: None,
            schedule: Schedule {
                schedule_type: ScheduleType::Cron,
                expr: Some("0 9 * * *".to_string()),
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
                message: "记得每日签到".to_string(),
                sound: true,
            }],
            state: TaskState::default(),
            suggest_reason: None,
            category: None,
            companion_run_at: None,
            group_id: None,
            quota_brand_key: None,
            needs_time_clarification: false,
            priority: None,
            provenance: None,
        };

        let r2 = validate_and_prepare_task(&mut cron_pending, now).unwrap();
        assert!(r2.is_empty());
        assert!(cron_pending.state.next_run_at.is_none());
        cron_pending.status = TaskStatus::Active;
        let r2_active = validate_and_prepare_task(&mut cron_pending, now).unwrap();
        assert_eq!(r2_active.len(), 3);
        assert!(cron_pending.state.next_run_at.is_some());
    }

    #[test]
    fn build_companion_ontime_task_strips_lead_suffix_and_preserves_open_action() {
        let now = DateTime::parse_from_rfc3339("2026-11-21T12:00:00+08:00").unwrap();
        let on_time = DateTime::parse_from_rfc3339("2026-11-21T15:30:00+08:00").unwrap();
        let lead_time = DateTime::parse_from_rfc3339("2026-11-21T15:15:00+08:00").unwrap();
        let primary = Task {
            id: "t-primary".to_string(),
            title: "开需求评审会（提前15分钟）".to_string(),
            enabled: true,
            source: TaskSource::PassiveScreen,
            status: TaskStatus::Active,
            fingerprint: Some("fp-1".to_string()),
            schedule: Schedule {
                schedule_type: ScheduleType::Once,
                expr: None,
                run_at: Some(lead_time),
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
                    message: "提前准备".to_string(),
                    sound: true,
                },
                Action::Open {
                    target: "https://meeting.example.com".to_string(),
                },
            ],
            state: TaskState::default(),
            suggest_reason: Some("双提醒".to_string()),
            category: None,
            companion_run_at: Some(on_time),
            group_id: Some("grp-1".to_string()),
            quota_brand_key: None,
            needs_time_clarification: false,
            priority: None,
            provenance: Some(TaskProvenance {
                captured_at: Some(now),
                source_label: "屏幕无感识图".to_string(),
                app_or_window: Some("QQ".to_string()),
                source_url: None,
                matched_snippet: Some("下午3点半开需求评审会".to_string()),
                rule_reason: Some("匹配会议双提醒".to_string()),
            }),
        };

        let companion = build_companion_ontime_task(&primary, on_time, now).unwrap();
        assert_eq!(companion.title, "开需求评审会");
        assert_eq!(companion.status, TaskStatus::Active);
        assert_eq!(companion.schedule.run_at, Some(on_time));
        assert_eq!(companion.state.next_run_at, Some(on_time));
        assert_eq!(companion.group_id.as_deref(), Some("grp-1"));
        assert!(companion.provenance.is_some());
        assert_ne!(companion.fingerprint, primary.fingerprint);
        assert!(companion.companion_run_at.is_none());
        assert!(companion.actions.iter().any(|a| matches!(
            a,
            Action::Open { target } if target == "https://meeting.example.com"
        )));
    }

    #[test]
    fn calendar_month_occurrences_expands_cron_once_fuzzy_and_skips_dismissed() {
        let now = DateTime::parse_from_rfc3339("2026-11-22T10:00:00+08:00").unwrap();

        let cron_weekly = Task {
            id: "c-wk".to_string(),
            title: "每周一晨会".to_string(),
            enabled: true,
            source: TaskSource::Manual,
            status: TaskStatus::Active,
            fingerprint: None,
            schedule: Schedule {
                schedule_type: ScheduleType::Cron,
                expr: Some("0 9 * * 1".to_string()),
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
                message: "晨会".to_string(),
                sound: true,
            }],
            state: TaskState::default(),
            suggest_reason: None,
            category: None,
            companion_run_at: None,
            group_id: None,
            quota_brand_key: None,
            needs_time_clarification: false,
            priority: None,
            provenance: None,
        };

        let mut fuzzy_pending = cron_weekly.clone();
        fuzzy_pending.id = "f-1".to_string();
        fuzzy_pending.title = "等下开会".to_string();
        fuzzy_pending.status = TaskStatus::PendingConfirm;
        fuzzy_pending.schedule.schedule_type = ScheduleType::Once;
        fuzzy_pending.schedule.expr = None;
        fuzzy_pending.needs_time_clarification = true;

        let mut dismissed_once = fuzzy_pending.clone();
        dismissed_once.id = "d-1".to_string();
        dismissed_once.status = TaskStatus::Dismissed;
        dismissed_once.needs_time_clarification = false;
        dismissed_once.schedule.run_at =
            Some(DateTime::parse_from_rfc3339("2026-11-25T15:00:00+08:00").unwrap());

        let cal = compute_calendar_month_occurrences(
            &[cron_weekly, fuzzy_pending, dismissed_once],
            2026,
            11,
            now,
        );
        // 2026年11月共 5 个周一 (2, 9, 16, 23, 30) + 1 条当天待定时间
        let cron_dates: Vec<&str> = cal
            .occurrences
            .iter()
            .filter(|o| o.task_id == "c-wk")
            .map(|o| o.date.as_str())
            .collect();
        assert_eq!(
            cron_dates,
            vec!["2026-11-02", "2026-11-09", "2026-11-16", "2026-11-23", "2026-11-30"]
        );
        assert!(cal
            .occurrences
            .iter()
            .any(|o| o.task_id == "f-1" && o.date == "2026-11-22" && o.time_label == "待定时间"));
        assert!(!cal.occurrences.iter().any(|o| o.task_id == "d-1"));
    }

    #[test]
    fn holiday_mode_filters_cron_next_runs_and_calendar_month() {
        let now_oct = DateTime::parse_from_rfc3339("2026-09-30T10:00:00+08:00").unwrap();
        let sched = Schedule {
            schedule_type: ScheduleType::Cron,
            expr: Some("0 9 * * *".to_string()),
            run_at: None,
            timezone: "+08:00".to_string(),
            missed_policy: MissedPolicy::Skip,
            check_interval_hours: None,
            expires_at: None,
            cooldown_hours: None,
            holiday_mode: HolidayMode::CnWorkday,
            ..Default::default()
        };
        // 2026-10-01~07 为国庆假期，10-08(周四)、10-09(周五)、10-10(周六补班) 为法定工作日
        let next_runs = compute_next_runs(&sched, now_oct, 3).unwrap();
        let run_dates: Vec<String> = next_runs
            .iter()
            .map(|d| d.date_naive().format("%Y-%m-%d").to_string())
            .collect();
        assert_eq!(run_dates, vec!["2026-10-08", "2026-10-09", "2026-10-10"]);

        let task = Task {
            id: "c-hol".to_string(),
            title: "法定工作日打卡".to_string(),
            enabled: true,
            source: TaskSource::Manual,
            status: TaskStatus::Active,
            fingerprint: None,
            schedule: sched,
            condition: None,
            actions: vec![Action::Notify {
                message: "打卡".to_string(),
                sound: true,
            }],
            state: TaskState::default(),
            suggest_reason: None,
            category: None,
            companion_run_at: None,
            group_id: None,
            quota_brand_key: None,
            needs_time_clarification: false,
            priority: None,
            provenance: None,
        };
        let oct_cal = compute_calendar_month_occurrences(&[task], 2026, 10, now_oct);
        assert_eq!(oct_cal.day_badges.get("2026-10-01").unwrap().label, "休");
        assert_eq!(oct_cal.day_badges.get("2026-10-10").unwrap().label, "班");
        assert!(!oct_cal.occurrences.iter().any(|o| o.date == "2026-10-01"));
        assert!(oct_cal.occurrences.iter().any(|o| o.date == "2026-10-10"));
    }

    #[test]
    fn sanitize_tracking_url_strips_ads_and_preserves_meaningful_query() {
        let noisy_gemini = "https://gemini.google.com/usage?is_sa=1&is_sa=1&android-min-version=301356232&ios-min-version=322.0&campaign_id=bkws&utm_source=sem&utm_medium=paid-media&utm_campaign=bkws&pt=9008&mt=8&ct=p-growth-sem-bkws&gclsrc=aw.ds&gad_source=1&gad_campaignid=20437330680&gbraid=0AAAAADpk5Bhl&gclid=Cj0KCQiAworY";
        assert_eq!(sanitize_tracking_url(noisy_gemini), "https://gemini.google.com/usage");

        let bili = "https://www.bilibili.com/video/BV11S4y1M7vQ?spm_id_from=333.1365&p=2&vd_source=abc#reply";
        assert_eq!(
            sanitize_tracking_url(bili),
            "https://www.bilibili.com/video/BV11S4y1M7vQ?p=2#reply"
        );

        let yt = "https://www.youtube.com/watch?v=abc123&utm_source=x&fbclid=y";
        assert_eq!(
            sanitize_tracking_url(yt),
            "https://www.youtube.com/watch?v=abc123"
        );
    }
}
