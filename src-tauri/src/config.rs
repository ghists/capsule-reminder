use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use tauri::Manager;

/// 用户自定义大模型服务商条目
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct CustomLlmProvider {
    pub id: String,
    pub name: String,
    pub base_url: String,
    pub api_key: String,
    pub model: String,
}

fn default_true_bool() -> bool {
    true
}

/// 大模型连接配置（仅在自然语言创建规则时按需调用一次）
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct LlmConfig {
    pub base_url: String,
    pub api_key: String,
    pub model: String,
    pub timeout_secs: u64,
    /// 当前选中的服务商标识（如 "openai"、"deepseek" 或 "custom:<id>"）
    pub active_provider: String,
    /// 用户保存的自定义服务商列表
    pub custom_providers: Vec<CustomLlmProvider>,
    /// 优先使用本地零 Token 规则引擎解析常见自然语言指令
    #[serde(default = "default_true_bool")]
    pub local_first: bool,
    /// 启用重复指令本地编译缓存（避免相同语句重复耗费 API 额度）
    #[serde(default = "default_true_bool")]
    pub enable_cache: bool,
    /// 用户输入或收藏过的常用模型名称列表（便于下次一键点选切换）
    #[serde(default)]
    pub saved_models: Vec<String>,
}

impl Default for LlmConfig {
    fn default() -> Self {
        Self {
            base_url: "https://api.openai.com/v1".to_string(),
            api_key: String::new(),
            model: "gpt-4o-mini".to_string(),
            timeout_secs: 15,
            active_provider: "openai".to_string(),
            custom_providers: Vec::new(),
            local_first: true,
            enable_cache: true,
            saved_models: Vec::new(),
        }
    }
}

fn default_dock_y_ratio() -> f64 {
    0.5
}

fn default_ui_scale() -> f64 {
    1.0
}

fn default_ui_opacity() -> f64 {
    1.0
}

fn default_ui_bg_opacity() -> f64 {
    0.94
}

fn default_pet_auto_peek_secs() -> u32 {
    30
}

fn default_pet_peek_edge() -> String {
    "none".to_string()
}

/// 悬浮胶囊界面与交互配置
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct UiConfig {
    pub dock_edge: String,
    #[serde(default = "default_dock_y_ratio")]
    pub dock_y_ratio: f64,
    pub hotkey: String,
    pub active_skin: String,
    pub auto_collapse_ms: u64,
    /// 是否免确认直接保存大模型解析结果
    pub auto_save_parsed: bool,
    /// 常驻悬浮窗模式（不自动收起，拖到屏幕任意位置记忆坐标）
    #[serde(default)]
    pub floating_mode: bool,
    /// 悬浮窗鼠标穿透（开启后点击穿透到底层应用，仅 floating_mode=true 时有效）
    #[serde(default)]
    pub click_through: bool,
    /// 悬浮窗物理 X 坐标（可选）
    #[serde(default)]
    pub float_x: Option<i32>,
    /// 悬浮窗物理 Y 坐标（可选）
    #[serde(default)]
    pub float_y: Option<i32>,
    /// 外挂桌宠自由停靠物理 X 坐标（None 表示贴靠屏幕左右边缘）
    #[serde(default)]
    pub pet_x: Option<i32>,
    /// 外挂桌宠自由停靠物理 Y 坐标（None 表示按 dock_y_ratio 贴边）
    #[serde(default)]
    pub pet_y: Option<i32>,
    /// 桌宠打字时是否飘出立体按键气泡与鼠标点击角标
    #[serde(default = "default_true_bool")]
    pub pet_key_bubbles: bool,
    /// 骨骼桌宠是否在脚下显示立体 65% 机械键盘与小白鼠
    #[serde(default = "default_true_bool")]
    pub pet_show_desk: bool,
    /// 桌宠连续无键盘输入后自动缩进屏幕边框的秒数（0 表示关闭自动缩边，默认 30 秒）
    #[serde(default = "default_pet_auto_peek_secs")]
    pub pet_auto_peek_secs: u32,
    /// 手动拖入或固定在屏幕边框的藏匿侧（"none" | "left" | "right"）
    #[serde(default = "default_pet_peek_edge")]
    pub pet_peek_edge: String,
    /// 检测到前台运行 PC 游戏或全屏播放视频/演示时自动隐藏桌宠与胶囊窗口（默认开启）
    #[serde(default = "default_true_bool")]
    pub hide_in_game: bool,
    /// 自定义强制自动隐藏黑名单进程名（如小众窗口化游戏 `mygame.exe`，前台运行即隐藏）
    #[serde(default)]
    pub hide_force_exes: Vec<String>,
    /// 自定义永不自动隐藏白名单进程名（如即使全屏也想保留桌宠的 `msedge.exe` / `powerpnt.exe`）
    #[serde(default)]
    pub hide_ignore_exes: Vec<String>,
    /// 倒计时紧凑模式
    #[serde(default)]
    pub countdown_mode: bool,
    /// 界面缩放比例（0.70 ~ 1.50）
    #[serde(default = "default_ui_scale")]
    pub ui_scale: f64,
    /// 窗口整体不透明度（0.20 ~ 1.00）
    #[serde(default = "default_ui_opacity")]
    pub opacity: f64,
    /// 背景不透明度（0.00 ~ 1.00，0.00 为纯透明无边框浮字）
    #[serde(default = "default_ui_bg_opacity")]
    pub bg_opacity: f64,
    /// 是否已完成首次启动新手引导（旧版配置反序列化默认视为已完成）
    #[serde(default = "default_true_bool")]
    pub onboarding_completed: bool,
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            dock_edge: "right".to_string(),
            dock_y_ratio: default_dock_y_ratio(),
            hotkey: "Alt+Space".to_string(),
            active_skin: "default".to_string(),
            auto_collapse_ms: 3000,
            auto_save_parsed: false,
            floating_mode: false,
            click_through: false,
            float_x: None,
            float_y: None,
            pet_x: None,
            pet_y: None,
            pet_key_bubbles: true,
            pet_show_desk: true,
            pet_auto_peek_secs: default_pet_auto_peek_secs(),
            pet_peek_edge: default_pet_peek_edge(),
            hide_in_game: true,
            hide_force_exes: Vec::new(),
            hide_ignore_exes: Vec::new(),
            countdown_mode: false,
            ui_scale: default_ui_scale(),
            opacity: default_ui_opacity(),
            bg_opacity: default_ui_bg_opacity(),
            onboarding_completed: true,
        }
    }
}

/// 系统级后台运行配置
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SystemConfig {
    pub autostart: bool,
    pub poll_interval_secs: u64,
    /// 自定义缓存与历史记录存放目录（留空则使用默认数据目录）
    #[serde(default)]
    pub storage_dir: String,
    /// 是否将全部提醒与网页监控任务（tasks.json / tasks_archive.json）一并放入自定义 storage_dir 目录，便于网盘多端同步
    #[serde(default)]
    pub sync_tasks_in_storage_dir: bool,
}

impl Default for SystemConfig {
    fn default() -> Self {
        Self {
            autostart: true,
            poll_interval_secs: 10,
            storage_dir: String::new(),
            sync_tasks_in_storage_dir: false,
        }
    }
}

/// 本地无感接入 HTTP 服务配置（V2）
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct IngestConfig {
    pub enabled: bool,
    pub host: String,
    pub port: u16,
    pub auth_token: String,
}

impl Default for IngestConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            host: "127.0.0.1".to_string(),
            port: 17321,
            auth_token: String::new(),
        }
    }
}

fn default_clipboard_poll_ms() -> u64 {
    1500
}

fn default_screen_dwell_secs() -> u64 {
    2
}

fn default_screen_min_interval_secs() -> u64 {
    20
}

fn default_passive_llm_cooldown_secs() -> u64 {
    120
}

fn default_passive_llm_daily_limit() -> u32 {
    15
}

fn default_screen_lead_minutes() -> u32 {
    5
}

fn default_meeting_lead_minutes() -> u32 {
    15
}

fn default_online_meeting_lead_minutes() -> u32 {
    5
}

fn default_quota_refresh_grace_mins() -> u32 {
    1
}

fn default_ignored_keywords() -> Vec<String> {
    vec![
        "password".to_string(),
        "BEGIN PRIVATE KEY".to_string(),
        "sk-".to_string(),
    ]
}

fn default_screen_target_apps() -> Vec<String> {
    vec![
        "qq.exe",
        "tim.exe",
        "wechat.exe",
        "weixin.exe",
        "dingtalk.exe",
        "feishu.exe",
        "lark.exe",
        "wxwork.exe",
        "telegram.exe",
        "discord.exe",
        "outlook.exe",
        "olk.exe",
        "foxmail.exe",
        "msedge.exe",
        "chrome.exe",
        "firefox.exe",
        "brave.exe",
        "arc.exe",
        "bilibili.exe",
        "antigravity.exe",
        "cursor.exe",
    ]
    .into_iter()
    .map(str::to_string)
    .collect()
}

fn default_screen_ignored_titles() -> Vec<String> {
    vec![
        "密码",
        "password",
        "银行",
        "bank",
        "支付",
        "无痕",
        "inprivate",
        "incognito",
        "1password",
        "bitwarden",
        "keepass",
        "登录",
        "login",
        "网银",
        "验证码",
    ]
    .into_iter()
    .map(str::to_string)
    .collect()
}

fn default_screen_filter_mode() -> String {
    "whitelist".to_string()
}

fn default_screen_excluded_apps() -> Vec<String> {
    vec![
        "explorer.exe",
        "taskmgr.exe",
        "lockapp.exe",
        "keepass.exe",
        "keepassxc.exe",
        "1password.exe",
        "bitwarden.exe",
        "obs64.exe",
        "vlc.exe",
        "potplayermini64.exe",
        "mpv.exe",
        "windowsterminal.exe",
        "cmd.exe",
        "powershell.exe",
        "pwsh.exe",
    ]
    .into_iter()
    .map(str::to_string)
    .collect()
}

fn clean_lowercase_unique(items: &[String]) -> Vec<String> {
    let mut out = Vec::with_capacity(items.len());
    for raw in items {
        let trimmed = raw.trim().to_ascii_lowercase();
        if !trimmed.is_empty() && !out.contains(&trimmed) {
            out.push(trimmed);
        }
    }
    out
}

fn normalize_exe_rule_list(items: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for raw in items {
        for piece in raw.split([',', '，', ';', '；', '\n', '\r']) {
            let trimmed = piece.trim().replace('/', "\\");
            let file = trimmed
                .rsplit('\\')
                .next()
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            if file.is_empty() {
                continue;
            }
            let normalized = if file.contains('.') {
                file
            } else {
                format!("{file}.exe")
            };
            if !out.contains(&normalized) {
                out.push(normalized);
                if out.len() >= 60 {
                    return out;
                }
            }
        }
    }
    out
}

fn clean_trimmed_unique(items: &[String]) -> Vec<String> {
    let mut out = Vec::with_capacity(items.len());
    for raw in items {
        let trimmed = raw.trim().to_string();
        if !trimmed.is_empty() && !out.contains(&trimmed) {
            out.push(trimmed);
        }
    }
    out
}

/// 单场景默认触发处理策略：自动直设 / 轻建议待确认 / 关闭不捕捉
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum CategoryPolicy {
    #[default]
    Auto,
    Suggest,
    Off,
}

fn default_policy_auto() -> CategoryPolicy {
    CategoryPolicy::Auto
}

fn default_policy_suggest() -> CategoryPolicy {
    CategoryPolicy::Suggest
}

/// 6 大生活/工作语义场景的提醒策略矩阵（默认仅高确定性 AI 额度与会议待办直设，其余先轻建议）
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct ScenePoliciesConfig {
    /// 1. AI 额度与冷却刷新
    #[serde(default = "default_policy_auto")]
    pub ai_quota: CategoryPolicy,
    /// 2. 聊天会议与截止待办（受安全护栏保护：最低只能设 Suggest，不能设 Off）
    #[serde(default = "default_policy_auto")]
    pub meeting_todo: CategoryPolicy,
    /// 3. 模糊口语待办（默认 Suggest，最多 Suggest）
    #[serde(default = "default_policy_suggest")]
    pub fuzzy_todo: CategoryPolicy,
    /// 4. 活动抢购 / 放票 / 预告
    #[serde(default = "default_policy_suggest")]
    pub promo_event: CategoryPolicy,
    /// 5. 周期签到 / 打卡 / 例会
    #[serde(default = "default_policy_suggest")]
    pub recurring_checkin: CategoryPolicy,
    /// 6. 新品发售 / 降价盯梢（默认 Suggest）
    #[serde(default = "default_policy_suggest")]
    pub product_watch: CategoryPolicy,
}

impl Default for ScenePoliciesConfig {
    fn default() -> Self {
        Self {
            ai_quota: CategoryPolicy::Auto,
            meeting_todo: CategoryPolicy::Auto,
            fuzzy_todo: CategoryPolicy::Suggest,
            promo_event: CategoryPolicy::Suggest,
            recurring_checkin: CategoryPolicy::Suggest,
            product_watch: CategoryPolicy::Suggest,
        }
    }
}

impl ScenePoliciesConfig {
    pub fn policy_for(&self, cat: crate::models::ReminderCategory) -> CategoryPolicy {
        use crate::models::ReminderCategory;
        match cat {
            ReminderCategory::AiQuota => self.ai_quota,
            ReminderCategory::MeetingTodo => match self.meeting_todo {
                CategoryPolicy::Off => CategoryPolicy::Suggest,
                other => other,
            },
            ReminderCategory::FuzzyTodo => match self.fuzzy_todo {
                CategoryPolicy::Auto => CategoryPolicy::Suggest,
                other => other,
            },
            ReminderCategory::PromoEvent => self.promo_event,
            ReminderCategory::RecurringCheckin => self.recurring_checkin,
            ReminderCategory::ProductWatch => self.product_watch,
        }
    }

    pub fn set_policy(&mut self, cat: crate::models::ReminderCategory, policy: CategoryPolicy) -> Result<(), String> {
        use crate::models::ReminderCategory;
        match cat {
            ReminderCategory::AiQuota => self.ai_quota = policy,
            ReminderCategory::MeetingTodo => {
                if policy == CategoryPolicy::Off {
                    return Err("「会议与截止待办」受防漏提醒保护，最低只能设为轻建议待确认".to_string());
                }
                self.meeting_todo = policy;
            }
            ReminderCategory::FuzzyTodo => {
                self.fuzzy_todo = if policy == CategoryPolicy::Auto {
                    CategoryPolicy::Suggest
                } else {
                    policy
                };
            }
            ReminderCategory::PromoEvent => self.promo_event = policy,
            ReminderCategory::RecurringCheckin => self.recurring_checkin = policy,
            ReminderCategory::ProductWatch => self.product_watch = policy,
        }
        Ok(())
    }

    pub fn sanitize(&mut self) {
        if self.meeting_todo == CategoryPolicy::Off {
            self.meeting_todo = CategoryPolicy::Suggest;
        }
        if self.fuzzy_todo == CategoryPolicy::Auto {
            self.fuzzy_todo = CategoryPolicy::Suggest;
        }
    }

    pub fn disabled_categories(&self) -> Vec<crate::models::ReminderCategory> {
        use crate::models::ReminderCategory;
        [
            ReminderCategory::AiQuota,
            ReminderCategory::FuzzyTodo,
            ReminderCategory::PromoEvent,
            ReminderCategory::RecurringCheckin,
            ReminderCategory::ProductWatch,
        ]
        .into_iter()
        .filter(|c| self.policy_for(*c) == CategoryPolicy::Off)
        .collect()
    }
}

/// 被动感知传感器配置（V2 剪贴板哨兵 + 无感屏幕感知 + 被动 AI 费用护栏）
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SensorsConfig {
    #[serde(default = "default_true_bool")]
    pub clipboard_enabled: bool,
    /// 开启剪贴板截图/海报图片离线 OCR 识别（支持 Win+Shift+S 及群聊复制图片）
    #[serde(default = "default_true_bool")]
    pub clipboard_image_ocr: bool,
    #[serde(default = "default_clipboard_poll_ms")]
    pub clipboard_poll_ms: u64,
    #[serde(default = "default_ignored_keywords")]
    pub ignored_keywords: Vec<String>,
    /// 开启屏幕无感识图（QQ/微信/浏览器等停留数秒后用 Windows 内置离线 OCR 静默识别）
    #[serde(default = "default_true_bool")]
    pub screen_enabled: bool,
    /// 同一窗口停止键鼠操作后触发识屏的停留秒数
    #[serde(default = "default_screen_dwell_secs")]
    pub screen_dwell_secs: u64,
    /// 同一窗口最小重复扫描间隔（秒）
    #[serde(default = "default_screen_min_interval_secs")]
    pub screen_min_interval_secs: u64,
    /// 识别到明确时间活动/抢购时自动提前提醒的分钟数（默认 5 分钟）
    #[serde(default = "default_screen_lead_minutes")]
    pub screen_lead_minutes: u32,
    /// 屏幕识图进程过滤模式："whitelist"（仅监听白名单）| "blacklist"（监听全部，排除黑名单）
    #[serde(default = "default_screen_filter_mode")]
    pub screen_filter_mode: String,
    /// 允许无感识屏的进程名白名单（全部小写）
    #[serde(default = "default_screen_target_apps")]
    pub screen_target_apps: Vec<String>,
    /// 黑名单模式下要跳过的进程名（全部小写）
    #[serde(default = "default_screen_excluded_apps")]
    pub screen_excluded_apps: Vec<String>,
    /// 隐私窗口标题黑名单（命中则绝不截屏）
    #[serde(default = "default_screen_ignored_titles")]
    pub screen_ignored_titles: Vec<String>,
    /// 前台窗口处于全屏状态（全屏游戏/视频/演示）时自动暂停识屏
    #[serde(default = "default_true_bool")]
    pub screen_pause_fullscreen: bool,
    /// 被动感知调用远程付费 LLM 的最小冷却秒数（默认 120 秒，避免连续耗费 API）
    #[serde(default = "default_passive_llm_cooldown_secs")]
    pub passive_llm_cooldown_secs: u64,
    /// 每日被动感知调用远程 LLM 硬上限（0 = 纯本地 0 Token，彻底不消耗外部 API）
    #[serde(default = "default_passive_llm_daily_limit")]
    pub passive_llm_daily_limit: u32,
    /// 用户自定义高优关注关键词（本地 0 Token 初筛与监控优先命中）
    #[serde(default)]
    pub screen_extra_keywords: Vec<String>,
    /// 被动捕获到候选提醒时是否默认直接启用并排期（关闭则退回待确认轻建议）
    #[serde(default = "default_true_bool")]
    pub auto_confirm_reminders: bool,
    /// 按类型针对性开关：定点提醒（AI 额度刷新、活动抢购、聊天待办，默认开启）
    #[serde(default = "default_true_bool")]
    pub auto_confirm_once: bool,
    /// 按类型针对性开关：周期提醒（每日签到、例会/周报，默认开启）
    #[serde(default = "default_true_bool")]
    pub auto_confirm_cron: bool,
    /// 按类型针对性开关：条件监控（降价/开售盯梢，默认关闭以免后台巡检误开）
    #[serde(default)]
    pub auto_confirm_watch: bool,
    /// 按来源针对性开关：屏幕无感识图
    #[serde(default = "default_true_bool")]
    pub auto_confirm_screen: bool,
    /// 按来源针对性开关：剪贴板哨兵
    #[serde(default = "default_true_bool")]
    pub auto_confirm_clipboard: bool,
    /// 按来源针对性开关：浏览器伴侣
    #[serde(default = "default_true_bool")]
    pub auto_confirm_browser: bool,
    /// 按来源针对性开关：外部 Agent / 本地 HTTP API
    #[serde(default = "default_true_bool")]
    pub auto_confirm_harness: bool,
    /// AI 额度刷新后延迟几分钟提醒（默认 1 分钟确保已解冻，设为 0 则刚好到刷新时刻准点提醒）
    #[serde(default = "default_quota_refresh_grace_mins")]
    pub quota_refresh_grace_mins: u32,
    /// 会议/出行/活动是否自动创建「提前准备 + 准点开始」双提醒（默认开启）
    #[serde(default = "default_true_bool")]
    pub event_dual_reminder: bool,
    /// 会议、体检、出行等需提前准备/路程日程的提前提醒分钟数（默认 15 分钟）
    #[serde(default = "default_meeting_lead_minutes")]
    pub meeting_lead_minutes: u32,
    /// 线上会议（腾讯会议/飞书/钉钉/Zoom 等无需通勤）提前提醒分钟数（默认 5 分钟）
    #[serde(default = "default_online_meeting_lead_minutes")]
    pub online_meeting_lead_minutes: u32,
    /// 聊天软件（QQ/微信/钉钉/飞书等）宽窗口截屏时自动裁掉左侧 28% 会话列表栏
    #[serde(default = "default_true_bool")]
    pub screen_crop_chat_sidebar: bool,
    /// 检测到浏览器伴侣扩展在线（2 分钟内有活跃心跳/上报）时自动跳过浏览器屏幕 OCR，避免重复识别
    #[serde(default = "default_true_bool")]
    pub screen_defer_to_extension: bool,
    /// 6 大语义场景三态策略矩阵（取代旧按类型开关）
    #[serde(default)]
    pub scene_policies: ScenePoliciesConfig,
    /// 标记是否已完成从旧 auto_confirm_once/cron/watch 到 scene_policies 的一次性迁移
    #[serde(default)]
    pub scene_policies_migrated: bool,
    /// 标记是否已完成灵敏度收敛迁移（将旧版默认均衡策略中的活动/签到自动直设温和降级为轻建议）
    #[serde(default)]
    pub sensitivity_v2_migrated: bool,
    /// 按域名、软件名或页面/窗口标题屏蔽捕捉（不匹配正文，防误杀有用内容）
    #[serde(default)]
    pub screen_blocked_sources: Vec<String>,
}

impl Default for SensorsConfig {
    fn default() -> Self {
        Self {
            clipboard_enabled: true,
            clipboard_image_ocr: true,
            clipboard_poll_ms: default_clipboard_poll_ms(),
            ignored_keywords: default_ignored_keywords(),
            screen_enabled: true,
            screen_dwell_secs: default_screen_dwell_secs(),
            screen_min_interval_secs: default_screen_min_interval_secs(),
            screen_lead_minutes: default_screen_lead_minutes(),
            screen_filter_mode: default_screen_filter_mode(),
            screen_target_apps: default_screen_target_apps(),
            screen_excluded_apps: default_screen_excluded_apps(),
            screen_ignored_titles: default_screen_ignored_titles(),
            screen_pause_fullscreen: true,
            passive_llm_cooldown_secs: default_passive_llm_cooldown_secs(),
            passive_llm_daily_limit: default_passive_llm_daily_limit(),
            screen_extra_keywords: Vec::new(),
            auto_confirm_reminders: true,
            auto_confirm_once: true,
            auto_confirm_cron: true,
            auto_confirm_watch: false,
            auto_confirm_screen: true,
            auto_confirm_clipboard: true,
            auto_confirm_browser: true,
            auto_confirm_harness: true,
            quota_refresh_grace_mins: default_quota_refresh_grace_mins(),
            event_dual_reminder: true,
            meeting_lead_minutes: default_meeting_lead_minutes(),
            online_meeting_lead_minutes: default_online_meeting_lead_minutes(),
            screen_crop_chat_sidebar: true,
            screen_defer_to_extension: true,
            scene_policies: ScenePoliciesConfig::default(),
            scene_policies_migrated: true,
            sensitivity_v2_migrated: true,
            screen_blocked_sources: Vec::new(),
        }
    }
}

impl SensorsConfig {
    /// 统一场景裁决权威入口：任一维度 Off -> Off；任一维度 Suggest/未开直设 -> Suggest；仅全部允许时 Auto
    pub fn resolve_category_decision(
        &self,
        source: crate::models::TaskSource,
        category: crate::models::ReminderCategory,
    ) -> CategoryPolicy {
        let base = self.scene_policies.policy_for(category);
        if base == CategoryPolicy::Off {
            return CategoryPolicy::Off;
        }
        if base == CategoryPolicy::Suggest || !self.auto_confirm_reminders {
            return CategoryPolicy::Suggest;
        }
        let source_allowed = match source {
            crate::models::TaskSource::PassiveScreen => self.auto_confirm_screen,
            crate::models::TaskSource::PassiveClipboard => self.auto_confirm_clipboard,
            crate::models::TaskSource::PassiveBrowser => self.auto_confirm_browser,
            crate::models::TaskSource::PassiveHarness | crate::models::TaskSource::PassiveApi => {
                self.auto_confirm_harness
            }
            crate::models::TaskSource::Manual => true,
        };
        if source_allowed {
            CategoryPolicy::Auto
        } else {
            CategoryPolicy::Suggest
        }
    }

    /// 检查当前请求来源（仅匹配 URL 域名、进程名、页面/窗口标题，绝不匹配正文内容）是否命中用户屏蔽列表
    pub fn is_source_blocked_by_rules(
        &self,
        url: Option<&str>,
        page_title: Option<&str>,
        process_name: Option<&str>,
    ) -> bool {
        if self.screen_blocked_sources.is_empty() {
            return false;
        }
        let host_low = url
            .map(str::trim)
            .and_then(|u| {
                let low = u.to_ascii_lowercase();
                low.strip_prefix("https://")
                    .or_else(|| low.strip_prefix("http://"))
                    .and_then(|rest| rest.split(['/', '?', '#']).next())
                    .map(str::to_string)
            })
            .unwrap_or_default();
        let title_low = page_title.unwrap_or("").trim().to_ascii_lowercase();
        let proc_low = process_name.unwrap_or("").trim().to_ascii_lowercase();

        self.screen_blocked_sources.iter().any(|raw| {
            let pat = raw.trim().to_ascii_lowercase();
            if pat.is_empty() {
                return false;
            }
            (!host_low.is_empty() && (host_low == pat || host_low.contains(&pat)))
                || (!proc_low.is_empty() && (proc_low == pat || proc_low.contains(&pat)))
                || (!title_low.is_empty() && title_low.contains(&pat))
        })
    }

    /// 兼容旧接口：委托给统一场景裁决引擎判断被动捕获的候选提醒是否应直接设为正式提醒并排期
    pub fn should_auto_confirm(
        &self,
        source: crate::models::TaskSource,
        schedule_type: &crate::models::ScheduleType,
    ) -> bool {
        let cat = match schedule_type {
            crate::models::ScheduleType::Once => crate::models::ReminderCategory::PromoEvent,
            crate::models::ScheduleType::Cron | crate::models::ScheduleType::Interval => {
                crate::models::ReminderCategory::RecurringCheckin
            }
            crate::models::ScheduleType::Watch => crate::models::ReminderCategory::ProductWatch,
        };
        self.resolve_category_decision(source, cat) == CategoryPolicy::Auto
    }
}

fn default_agent_search_cmd() -> String {
    String::new()
}

fn default_max_active_agent_watches() -> usize {
    3
}

fn default_agent_search_interval_hours() -> u32 {
    24
}

fn default_agent_search_ttl_days() -> u32 {
    30
}

/// 柔性条件探针配置（V2）
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct WatcherConfig {
    pub default_check_interval_hours: u32,
    pub default_ttl_days: u32,
    pub max_active_watches: usize,
    pub max_fetch_kb: usize,
    pub match_confidence_threshold: f64,
    /// 外部 Agent 搜索 CLI 模板（{prompt} / {target} 占位符）
    #[serde(default = "default_agent_search_cmd")]
    pub agent_search_cmd: String,
    /// 全网 AgentSearch 监控最大同时活跃数量（默认 3，避免看多个视频叠加调用大模型）
    #[serde(default = "default_max_active_agent_watches")]
    pub max_active_agent_watches: usize,
    /// 全网 AgentSearch 监控默认巡检间隔（小时，默认 24 小时）
    #[serde(default = "default_agent_search_interval_hours")]
    pub agent_search_interval_hours: u32,
    /// 全网 AgentSearch 监控默认有效期（天，默认 30 天）
    #[serde(default = "default_agent_search_ttl_days")]
    pub agent_search_ttl_days: u32,
}

impl Default for WatcherConfig {
    fn default() -> Self {
        Self {
            default_check_interval_hours: 12,
            default_ttl_days: 60,
            max_active_watches: 20,
            max_fetch_kb: 512,
            match_confidence_threshold: 0.75,
            agent_search_cmd: default_agent_search_cmd(),
            max_active_agent_watches: default_max_active_agent_watches(),
            agent_search_interval_hours: default_agent_search_interval_hours(),
            agent_search_ttl_days: default_agent_search_ttl_days(),
        }
    }
}

/// 防打扰与疲劳控制配置（V2）
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct FatigueConfig {
    pub dnd_mode: bool,
    pub suggest_auto_hide_ms: u64,
    pub dedup_cooldown_hours: u32,
    pub max_suggestions_per_day: u32,
    pub auto_mute_after_ignores: u32,
}

impl Default for FatigueConfig {
    fn default() -> Self {
        Self {
            dnd_mode: false,
            suggest_auto_hide_ms: 6000,
            dedup_cooldown_hours: 24,
            max_suggestions_per_day: 8,
            auto_mute_after_ignores: 3,
        }
    }
}

fn default_webhook_preset() -> String {
    "generic".to_string()
}

fn default_quiet_start() -> String {
    "23:00".to_string()
}

fn default_quiet_end() -> String {
    "08:00".to_string()
}

fn default_urgent_nag_interval_secs() -> u64 {
    120
}

fn default_urgent_nag_max_repeats() -> u8 {
    3
}

fn default_open_action_mode() -> String {
    "auto".to_string()
}

fn default_afk_return_min_secs() -> u64 {
    300
}

/// 可选手机端同步触达与提醒分级/防打扰配置
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct NotifyConfig {
    pub webhook_enabled: bool,
    /// 推送模板预设："bark" | "feishu" | "dingtalk" | "wecom" | "generic"
    #[serde(default = "default_webhook_preset")]
    pub webhook_preset: String,
    pub webhook_url: String,
    /// 可选签名密钥 / Bearer Token
    pub webhook_secret: String,
    /// 仅当键鼠离席超过 60 秒时才转发到手机（人在电脑前避免双端轰炸）
    #[serde(default)]
    pub webhook_only_when_afk: bool,
    /// 是否开启静音时段（Quiet Hours）
    #[serde(default)]
    pub quiet_hours_enabled: bool,
    #[serde(default = "default_quiet_start")]
    pub quiet_hours_start: String,
    #[serde(default = "default_quiet_end")]
    pub quiet_hours_end: String,
    /// 全屏演示/游戏时将非强提醒延迟收入补报箱
    #[serde(default = "default_true_bool")]
    pub defer_normal_in_fullscreen: bool,
    /// 强提醒（会议/截止待办等）未点击知道了时是否按间隔轻复响
    #[serde(default = "default_true_bool")]
    pub urgent_nag_enabled: bool,
    #[serde(default = "default_urgent_nag_interval_secs")]
    pub urgent_nag_interval_secs: u64,
    #[serde(default = "default_urgent_nag_max_repeats")]
    pub urgent_nag_max_repeats: u8,
    /// 含 open 动作任务的到点行为："auto"（自动打开）| "alert_button"（仅在弹窗显示直达按钮）
    #[serde(default = "default_open_action_mode")]
    pub open_action_mode: String,
    /// 离座归来且补报箱有未读项时主动轻弹无焦点汇总提示
    #[serde(default = "default_true_bool")]
    pub afk_return_digest_enabled: bool,
    /// 触发回座汇总所需的最小离座秒数（默认 300 秒 / 5 分钟）
    #[serde(default = "default_afk_return_min_secs")]
    pub afk_return_min_secs: u64,
}

impl Default for NotifyConfig {
    fn default() -> Self {
        Self {
            webhook_enabled: false,
            webhook_preset: default_webhook_preset(),
            webhook_url: String::new(),
            webhook_secret: String::new(),
            webhook_only_when_afk: false,
            quiet_hours_enabled: false,
            quiet_hours_start: default_quiet_start(),
            quiet_hours_end: default_quiet_end(),
            defer_normal_in_fullscreen: true,
            urgent_nag_enabled: true,
            urgent_nag_interval_secs: default_urgent_nag_interval_secs(),
            urgent_nag_max_repeats: default_urgent_nag_max_repeats(),
            open_action_mode: default_open_action_mode(),
            afk_return_digest_enabled: true,
            afk_return_min_secs: default_afk_return_min_secs(),
        }
    }
}

impl NotifyConfig {
    pub fn parse_hhmm(raw: &str) -> Option<(u32, u32)> {
        let (h_raw, m_raw) = raw.trim().split_once(':')?;
        let h: u32 = h_raw.trim().parse().ok()?;
        let m: u32 = m_raw.trim().parse().ok()?;
        if h <= 23 && m <= 59 {
            Some((h, m))
        } else {
            None
        }
    }

    pub fn is_in_quiet_hours(&self, now: chrono::DateTime<chrono::FixedOffset>) -> bool {
        use chrono::Timelike;
        if !self.quiet_hours_enabled {
            return false;
        }
        let Some((sh, sm)) = Self::parse_hhmm(&self.quiet_hours_start) else {
            return false;
        };
        let Some((eh, em)) = Self::parse_hhmm(&self.quiet_hours_end) else {
            return false;
        };
        let start = sh * 60 + sm;
        let end = eh * 60 + em;
        if start == end {
            return false;
        }
        let cur = now.hour() * 60 + now.minute();
        if start < end {
            cur >= start && cur < end
        } else {
            cur >= start || cur < end
        }
    }
}

/// 应用总配置（对应 config.json；V2/V5 字段全部带 #[serde(default)] 向下兼容）
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Config {
    pub llm: LlmConfig,
    pub ui: UiConfig,
    pub system: SystemConfig,
    pub ingest: IngestConfig,
    pub sensors: SensorsConfig,
    pub watcher: WatcherConfig,
    pub fatigue: FatigueConfig,
    pub notify: NotifyConfig,
}

impl Config {
    /// 全新首次安装无 config.json 时的隐私优先默认配置（默认展示 1 屏欢迎引导，知情同意后再启用识屏与自启）
    pub fn for_first_run() -> Self {
        let mut cfg = Self::default();
        cfg.ui.onboarding_completed = false;
        cfg.ui.hotkey = "Alt+Shift+Space".to_string();
        cfg.system.autostart = false;
        cfg.sensors.screen_enabled = false;
        cfg.sensors.clipboard_enabled = false;
        cfg.watcher.agent_search_cmd = String::new();
        cfg
    }

    /// 规范化并校验配置字段边界，防止异常值导致调度阻塞或接口失败
    pub fn validate(&mut self) -> Result<(), String> {
        self.llm.base_url = self.llm.base_url.trim().trim_end_matches('/').to_string();
        if self.llm.base_url.is_empty() {
            self.llm.base_url = LlmConfig::default().base_url;
        }
        self.llm.model = self.llm.model.trim().to_string();
        if self.llm.model.is_empty() {
            self.llm.model = LlmConfig::default().model;
        }
        if self.llm.timeout_secs < 3 {
            self.llm.timeout_secs = 3;
        }
        self.llm.active_provider = self.llm.active_provider.trim().to_string();

        let mut cleaned_providers = Vec::with_capacity(self.llm.custom_providers.len());
        for (idx, mut p) in std::mem::take(&mut self.llm.custom_providers)
            .into_iter()
            .enumerate()
        {
            p.id = p.id.trim().to_string();
            p.name = p.name.trim().to_string();
            p.base_url = p.base_url.trim().trim_end_matches('/').to_string();
            p.api_key = p.api_key.trim().to_string();
            p.model = p.model.trim().to_string();
            if p.name.is_empty() || p.base_url.is_empty() {
                continue;
            }
            if p.id.is_empty() {
                p.id = format!("custom-{}", idx + 1);
            }
            cleaned_providers.push(p);
        }
        self.llm.custom_providers = cleaned_providers;
        self.llm.saved_models = clean_trimmed_unique(&self.llm.saved_models);
        if self.llm.saved_models.len() > 50 {
            self.llm.saved_models.truncate(50);
        }

        let edge = self.ui.dock_edge.trim().to_lowercase();
        self.ui.dock_edge = if edge == "left" {
            "left".to_string()
        } else {
            "right".to_string()
        };

        if !self.ui.dock_y_ratio.is_finite() {
            self.ui.dock_y_ratio = default_dock_y_ratio();
        } else {
            self.ui.dock_y_ratio = self.ui.dock_y_ratio.clamp(0.05, 0.95);
        }

        self.ui.hotkey = self.ui.hotkey.trim().to_string();
        if self.ui.hotkey.is_empty() {
            self.ui.hotkey = "Alt+Shift+Space".to_string();
        }

        self.ui.active_skin = self.ui.active_skin.trim().to_string();
        if self.ui.active_skin.is_empty() {
            self.ui.active_skin = "default".to_string();
        }

        if self.ui.auto_collapse_ms < 500 {
            self.ui.auto_collapse_ms = 500;
        }

        if !self.ui.floating_mode {
            self.ui.click_through = false;
        }

        self.ui.pet_auto_peek_secs = self.ui.pet_auto_peek_secs.min(600);
        let peek_norm = self.ui.pet_peek_edge.trim().to_ascii_lowercase();
        self.ui.pet_peek_edge = match peek_norm.as_str() {
            "left" | "right" => peek_norm,
            _ => "none".to_string(),
        };
        self.ui.hide_force_exes = normalize_exe_rule_list(&self.ui.hide_force_exes);
        self.ui.hide_ignore_exes = normalize_exe_rule_list(&self.ui.hide_ignore_exes);

        if !self.ui.ui_scale.is_finite() {
            self.ui.ui_scale = default_ui_scale();
        } else {
            self.ui.ui_scale = self.ui.ui_scale.clamp(0.70, 1.50);
        }

        if !self.ui.opacity.is_finite() {
            self.ui.opacity = default_ui_opacity();
        } else {
            self.ui.opacity = self.ui.opacity.clamp(0.20, 1.00);
        }

        if !self.ui.bg_opacity.is_finite() {
            self.ui.bg_opacity = default_ui_bg_opacity();
        } else {
            self.ui.bg_opacity = self.ui.bg_opacity.clamp(0.0, 1.0);
        }

        if self.system.poll_interval_secs < 1 {
            self.system.poll_interval_secs = 1;
        }
        self.system.storage_dir = self.system.storage_dir.trim().to_string();

        // 安全红线：本地 HTTP 接入仅允许回环地址，禁止绑定 0.0.0.0
        let host_trimmed = self.ingest.host.trim().to_ascii_lowercase();
        self.ingest.host = match host_trimmed.as_str() {
            "127.0.0.1" | "localhost" | "::1" | "[::1]" => host_trimmed,
            _ => "127.0.0.1".to_string(),
        };
        if self.ingest.port < 1024 {
            self.ingest.port = 17321;
        }
        self.ingest.auth_token = self.ingest.auth_token.trim().to_string();

        self.sensors.clipboard_poll_ms = self.sensors.clipboard_poll_ms.clamp(500, 60_000);
        self.sensors.ignored_keywords = self
            .sensors
            .ignored_keywords
            .iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        self.sensors.screen_dwell_secs = self.sensors.screen_dwell_secs.clamp(1, 30);
        self.sensors.screen_min_interval_secs =
            self.sensors.screen_min_interval_secs.clamp(5, 600);
        self.sensors.screen_lead_minutes = self.sensors.screen_lead_minutes.clamp(0, 60);
        self.sensors.quota_refresh_grace_mins = self.sensors.quota_refresh_grace_mins.clamp(0, 10);
        self.sensors.meeting_lead_minutes = self.sensors.meeting_lead_minutes.clamp(0, 120);
        self.sensors.online_meeting_lead_minutes =
            self.sensors.online_meeting_lead_minutes.clamp(0, 60);
        self.sensors.screen_filter_mode =
            if self.sensors.screen_filter_mode.trim().eq_ignore_ascii_case("blacklist") {
                "blacklist".to_string()
            } else {
                "whitelist".to_string()
            };
        self.sensors.screen_target_apps = clean_lowercase_unique(&self.sensors.screen_target_apps);
        self.sensors.screen_excluded_apps =
            clean_lowercase_unique(&self.sensors.screen_excluded_apps);
        self.sensors.screen_ignored_titles =
            clean_trimmed_unique(&self.sensors.screen_ignored_titles);
        self.sensors.passive_llm_cooldown_secs =
            self.sensors.passive_llm_cooldown_secs.min(3600);
        self.sensors.passive_llm_daily_limit = self.sensors.passive_llm_daily_limit.min(200);
        self.sensors.screen_extra_keywords =
            clean_trimmed_unique(&self.sensors.screen_extra_keywords);
        self.sensors.screen_blocked_sources =
            clean_lowercase_unique(&self.sensors.screen_blocked_sources);

        // 仅在从旧版首次升级时，将用户改过的 once/cron/watch 开关一次性迁移至 scene_policies
        if !self.sensors.scene_policies_migrated {
            let sp = &mut self.sensors.scene_policies;
            if !self.sensors.auto_confirm_once {
                if sp.ai_quota == CategoryPolicy::Auto {
                    sp.ai_quota = CategoryPolicy::Suggest;
                }
                if sp.meeting_todo == CategoryPolicy::Auto {
                    sp.meeting_todo = CategoryPolicy::Suggest;
                }
                if sp.promo_event == CategoryPolicy::Auto {
                    sp.promo_event = CategoryPolicy::Suggest;
                }
            }
            if !self.sensors.auto_confirm_cron && sp.recurring_checkin == CategoryPolicy::Auto {
                sp.recurring_checkin = CategoryPolicy::Suggest;
            }
            if self.sensors.auto_confirm_watch && sp.product_watch == CategoryPolicy::Suggest {
                sp.product_watch = CategoryPolicy::Auto;
            }
            self.sensors.scene_policies_migrated = true;
        }
        // 灵敏度收敛一次性迁移：若仍保留旧版均衡默认模板（仅活动抢购与周期签到为 Auto），
        // 温和降级为轻建议待确认，不覆盖用户主动修改过的其他自定义策略组合
        if !self.sensors.sensitivity_v2_migrated {
            let sp = &mut self.sensors.scene_policies;
            if sp.ai_quota == CategoryPolicy::Auto
                && sp.meeting_todo == CategoryPolicy::Auto
                && sp.fuzzy_todo == CategoryPolicy::Suggest
                && sp.promo_event == CategoryPolicy::Auto
                && sp.recurring_checkin == CategoryPolicy::Auto
                && sp.product_watch == CategoryPolicy::Suggest
            {
                sp.promo_event = CategoryPolicy::Suggest;
                sp.recurring_checkin = CategoryPolicy::Suggest;
            }
            self.sensors.sensitivity_v2_migrated = true;
        }
        self.sensors.scene_policies.sanitize();

        self.watcher.default_check_interval_hours =
            self.watcher.default_check_interval_hours.clamp(1, 168);
        self.watcher.default_ttl_days = self.watcher.default_ttl_days.clamp(1, 365);
        self.watcher.max_active_watches = self.watcher.max_active_watches.clamp(1, 100);
        self.watcher.max_fetch_kb = self.watcher.max_fetch_kb.clamp(32, 2048);
        if !self.watcher.match_confidence_threshold.is_finite() {
            self.watcher.match_confidence_threshold = 0.75;
        } else {
            self.watcher.match_confidence_threshold =
                self.watcher.match_confidence_threshold.clamp(0.1, 1.0);
        }
        self.watcher.agent_search_cmd = self.watcher.agent_search_cmd.trim().to_string();
        self.watcher.max_active_agent_watches = self.watcher.max_active_agent_watches.clamp(1, 20);
        self.watcher.agent_search_interval_hours =
            self.watcher.agent_search_interval_hours.clamp(6, 168);
        self.watcher.agent_search_ttl_days = self.watcher.agent_search_ttl_days.clamp(1, 180);

        self.fatigue.suggest_auto_hide_ms =
            self.fatigue.suggest_auto_hide_ms.clamp(2000, 30_000);
        self.fatigue.dedup_cooldown_hours = self.fatigue.dedup_cooldown_hours.clamp(1, 720);
        self.fatigue.max_suggestions_per_day = self.fatigue.max_suggestions_per_day.clamp(1, 50);
        self.fatigue.auto_mute_after_ignores =
            self.fatigue.auto_mute_after_ignores.clamp(1, 20);

        self.notify.webhook_url = self.notify.webhook_url.trim().to_string();
        self.notify.webhook_secret = self.notify.webhook_secret.trim().to_string();
        let preset_lower = self.notify.webhook_preset.trim().to_ascii_lowercase();
        self.notify.webhook_preset = match preset_lower.as_str() {
            "bark" | "feishu" | "dingtalk" | "wecom" | "generic" => preset_lower,
            _ => default_webhook_preset(),
        };
        if let Some((h, m)) = NotifyConfig::parse_hhmm(&self.notify.quiet_hours_start) {
            self.notify.quiet_hours_start = format!("{h:02}:{m:02}");
        } else {
            self.notify.quiet_hours_start = default_quiet_start();
        }
        if let Some((h, m)) = NotifyConfig::parse_hhmm(&self.notify.quiet_hours_end) {
            self.notify.quiet_hours_end = format!("{h:02}:{m:02}");
        } else {
            self.notify.quiet_hours_end = default_quiet_end();
        }
        self.notify.urgent_nag_interval_secs =
            self.notify.urgent_nag_interval_secs.clamp(30, 600);
        self.notify.urgent_nag_max_repeats = self.notify.urgent_nag_max_repeats.min(10);
        let open_mode = self.notify.open_action_mode.trim().to_ascii_lowercase();
        self.notify.open_action_mode = if open_mode == "alert_button" {
            "alert_button".to_string()
        } else {
            default_open_action_mode()
        };
        self.notify.afk_return_min_secs = self.notify.afk_return_min_secs.clamp(60, 3600);
        if self.notify.webhook_enabled {
            if self.notify.webhook_url.is_empty() {
                return Err("启用手机 Webhook 推送时必须填写目标 URL".to_string());
            }
            if !(self.notify.webhook_url.starts_with("http://")
                || self.notify.webhook_url.starts_with("https://"))
            {
                return Err("手机 Webhook URL 必须以 http:// 或 https:// 开头".to_string());
            }
        }

        Ok(())
    }
}

/// 解析应用本地数据目录：优先读取 CAPSULE_DATA_DIR（用于隔离测试），否则使用系统标准 AppData/capsule-reminder
pub fn resolve_app_data_dir(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    let dir = if let Ok(custom) = std::env::var("CAPSULE_DATA_DIR") {
        let trimmed = custom.trim();
        if !trimmed.is_empty() {
            PathBuf::from(trimmed)
        } else {
            default_system_data_dir(app)?
        }
    } else {
        default_system_data_dir(app)?
    };

    std::fs::create_dir_all(&dir).map_err(|e| format!("创建数据目录失败: {e}"))?;
    Ok(dir)
}

fn default_system_data_dir(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    let base = app
        .path()
        .data_dir()
        .map_err(|e| format!("获取系统 AppData 目录失败: {e}"))?;
    Ok(base.join("capsule-reminder"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dock_y_ratio_defaults_and_clamps_properly() {
        // 兼容旧配置（缺失 dock_y_ratio 字段）
        let legacy = r#"{"ui":{"dock_edge":"left"}}"#;
        let mut cfg: Config = serde_json::from_str(legacy).unwrap();
        assert_eq!(cfg.ui.dock_edge, "left");
        assert!((cfg.ui.dock_y_ratio - 0.5).abs() < f64::EPSILON);

        cfg.ui.dock_y_ratio = 1.8;
        cfg.validate().unwrap();
        assert!((cfg.ui.dock_y_ratio - 0.95).abs() < f64::EPSILON);

        cfg.ui.dock_y_ratio = -0.3;
        cfg.validate().unwrap();
        assert!((cfg.ui.dock_y_ratio - 0.05).abs() < f64::EPSILON);

        cfg.ui.dock_y_ratio = f64::NAN;
        cfg.validate().unwrap();
        assert!((cfg.ui.dock_y_ratio - 0.5).abs() < f64::EPSILON);
    }

    #[test]
    fn custom_providers_validate_cleans_and_preserves_legacy_compat() {
        let mut cfg: Config = serde_json::from_str(r#"{"llm":{"base_url":"https://a.test/v1/"}}"#).unwrap();
        assert_eq!(cfg.llm.active_provider, "openai");
        assert!(cfg.llm.custom_providers.is_empty());
        assert!(cfg.llm.local_first, "旧配置缺失 local_first 时应默认开启");
        assert!(cfg.llm.enable_cache, "旧配置缺失 enable_cache 时应默认开启");

        cfg.llm.custom_providers = vec![
            CustomLlmProvider {
                id: "".to_string(),
                name: " 我的中转 ".to_string(),
                base_url: " https://proxy.example.com/v1/ ".to_string(),
                api_key: " sk-123 ".to_string(),
                model: " gpt-4o ".to_string(),
            },
            CustomLlmProvider {
                id: "bad".to_string(),
                name: "  ".to_string(),
                base_url: "https://skip.me".to_string(),
                api_key: "".to_string(),
                model: "".to_string(),
            },
        ];
        cfg.validate().unwrap();
        assert_eq!(cfg.llm.custom_providers.len(), 1);
        assert_eq!(cfg.llm.custom_providers[0].id, "custom-1");
        assert_eq!(cfg.llm.custom_providers[0].name, "我的中转");
        assert_eq!(cfg.llm.custom_providers[0].base_url, "https://proxy.example.com/v1");
        assert_eq!(cfg.llm.custom_providers[0].api_key, "sk-123");
    }

    #[test]
    fn floating_and_storage_fields_default_and_clamp_click_through() {
        let legacy = r#"{"ui":{"dock_edge":"right","click_through":true,"floating_mode":false},"system":{"storage_dir":"  D:\\MyCache  "}}"#;
        let mut cfg: Config = serde_json::from_str(legacy).unwrap();
        assert!(!cfg.ui.floating_mode);
        assert!(!cfg.ui.countdown_mode);
        assert_eq!(cfg.ui.float_x, None);

        cfg.validate().unwrap();
        // 非悬浮模式下自动关闭鼠标穿透，避免 8px 细条误穿透锁死
        assert!(!cfg.ui.click_through);
        assert_eq!(cfg.system.storage_dir, r"D:\MyCache");
        assert!((cfg.ui.ui_scale - 1.0).abs() < f64::EPSILON);
        assert!((cfg.ui.opacity - 1.0).abs() < f64::EPSILON);
        assert!((cfg.ui.bg_opacity - 0.94).abs() < f64::EPSILON);

        cfg.ui.ui_scale = 3.0;
        cfg.ui.opacity = 0.01;
        cfg.ui.bg_opacity = -0.5;
        cfg.validate().unwrap();
        assert!((cfg.ui.ui_scale - 1.50).abs() < f64::EPSILON);
        assert!((cfg.ui.opacity - 0.20).abs() < f64::EPSILON);
        assert!((cfg.ui.bg_opacity - 0.0).abs() < f64::EPSILON);
    }

    #[test]
    fn v2_ingest_and_policy_fields_default_and_clamp_loopback() {
        let v1_raw = r#"{"ui":{"dock_edge":"left"}}"#;
        let mut cfg: Config = serde_json::from_str(v1_raw).unwrap();
        assert!(cfg.ingest.enabled);
        assert_eq!(cfg.ingest.host, "127.0.0.1");
        assert_eq!(cfg.ingest.port, 17321);
        assert!(cfg.sensors.clipboard_enabled);
        assert_eq!(cfg.fatigue.max_suggestions_per_day, 8);

        cfg.ingest.host = "0.0.0.0".to_string();
        cfg.ingest.port = 80;
        cfg.watcher.match_confidence_threshold = 2.0;
        cfg.validate().unwrap();

        assert_eq!(cfg.ingest.host, "127.0.0.1", "禁止绑定 0.0.0.0");
        assert_eq!(cfg.ingest.port, 17321);
        assert!((cfg.watcher.match_confidence_threshold - 1.0).abs() < f64::EPSILON);
    }

    #[test]
    fn screen_sensor_defaults_preserve_legacy_compat_and_clamp() {
        let v1_or_v2_legacy = r#"{"sensors":{"clipboard_enabled":false,"clipboard_poll_ms":2000}}"#;
        let mut cfg: Config = serde_json::from_str(v1_or_v2_legacy).unwrap();
        assert!(!cfg.sensors.clipboard_enabled);
        assert!(cfg.sensors.screen_enabled, "缺失 screen_enabled 时应默认开启");
        assert_eq!(cfg.sensors.screen_dwell_secs, 2);
        assert_eq!(cfg.sensors.screen_min_interval_secs, 20);
        assert_eq!(cfg.sensors.screen_lead_minutes, 5);
        assert_eq!(cfg.sensors.passive_llm_cooldown_secs, 120);
        assert_eq!(cfg.sensors.passive_llm_daily_limit, 15);
        assert!(cfg.sensors.screen_extra_keywords.is_empty());
        assert!(cfg
            .sensors
            .screen_target_apps
            .iter()
            .any(|a| a == "qq.exe"));
        assert!(cfg
            .sensors
            .screen_ignored_titles
            .iter()
            .any(|t| t == "密码"));

        cfg.sensors.screen_dwell_secs = 0;
        cfg.sensors.screen_min_interval_secs = 999;
        cfg.sensors.screen_lead_minutes = 200;
        cfg.sensors.passive_llm_cooldown_secs = 9999;
        cfg.sensors.passive_llm_daily_limit = 999;
        cfg.sensors.screen_extra_keywords =
            vec![" 公测 ".to_string(), "".to_string(), "公测".to_string()];
        cfg.sensors.screen_target_apps = vec!["  MsEdge.EXE ".to_string(), " ".to_string()];
        cfg.sensors.screen_ignored_titles = vec![" 银行 ".to_string(), "".to_string()];
        cfg.validate().unwrap();

        assert_eq!(cfg.sensors.screen_dwell_secs, 1);
        assert_eq!(cfg.sensors.screen_min_interval_secs, 600);
        assert_eq!(cfg.sensors.screen_lead_minutes, 60);
        assert_eq!(cfg.sensors.passive_llm_cooldown_secs, 3600);
        assert_eq!(cfg.sensors.passive_llm_daily_limit, 200);
        assert_eq!(cfg.sensors.screen_extra_keywords, vec!["公测"]);
        assert_eq!(cfg.sensors.screen_target_apps, vec!["msedge.exe"]);
        assert_eq!(cfg.sensors.screen_ignored_titles, vec!["银行"]);

        cfg.sensors.screen_min_interval_secs = 1;
        cfg.sensors.passive_llm_daily_limit = 0;
        cfg.validate().unwrap();
        assert_eq!(cfg.sensors.screen_min_interval_secs, 5);
        assert_eq!(cfg.sensors.passive_llm_daily_limit, 0);
        assert_eq!(cfg.sensors.screen_filter_mode, "whitelist");
        assert!(cfg.sensors.screen_pause_fullscreen);
        assert!(cfg
            .sensors
            .screen_excluded_apps
            .iter()
            .any(|a| a == "explorer.exe"));

        cfg.sensors.screen_filter_mode = "BLACKLIST".to_string();
        cfg.sensors.screen_excluded_apps =
            vec!["  VLC.exe ".to_string(), "vlc.exe".to_string(), "".to_string()];
        cfg.validate().unwrap();
        assert_eq!(cfg.sensors.screen_filter_mode, "blacklist");
        assert_eq!(cfg.sensors.screen_excluded_apps, vec!["vlc.exe"]);

        cfg.sensors.screen_filter_mode = "unknown".to_string();
        cfg.validate().unwrap();
        assert_eq!(cfg.sensors.screen_filter_mode, "whitelist");
    }

    #[test]
    fn auto_confirm_strategy_defaults_and_targeted_toggles() {
        use crate::models::{ScheduleType, TaskSource};

        // 旧配置缺失新字段时，默认总开关/定点/周期/全来源均开启，仅条件监控 watch 默认关闭
        let legacy = r#"{"sensors":{"screen_enabled":true}}"#;
        let mut cfg: Config = serde_json::from_str(legacy).unwrap();
        assert!(cfg.sensors.auto_confirm_reminders);
        assert!(cfg.sensors.auto_confirm_once);
        assert!(cfg.sensors.auto_confirm_cron);
        assert!(!cfg.sensors.auto_confirm_watch);
        assert!(cfg.sensors.auto_confirm_screen);
        assert!(cfg.sensors.auto_confirm_clipboard);
        assert!(cfg.sensors.auto_confirm_browser);
        assert!(cfg.sensors.auto_confirm_harness);

        assert!(!cfg
            .sensors
            .should_auto_confirm(TaskSource::PassiveScreen, &ScheduleType::Once));
        assert!(!cfg
            .sensors
            .should_auto_confirm(TaskSource::PassiveClipboard, &ScheduleType::Cron));
        assert!(!cfg
            .sensors
            .should_auto_confirm(TaskSource::PassiveHarness, &ScheduleType::Watch));

        // 通过场景策略开启「新品发售 / 降价盯梢」与「活动抢购」自动直设，并验证来源开关与护栏
        cfg.sensors.scene_policies.product_watch = CategoryPolicy::Auto;
        cfg.sensors.scene_policies.promo_event = CategoryPolicy::Auto;
        assert!(cfg
            .sensors
            .should_auto_confirm(TaskSource::PassiveHarness, &ScheduleType::Watch));

        // 仅关闭某个来源时，只有该来源退回待确认，其他来源保持自动设提醒
        cfg.sensors.auto_confirm_screen = false;
        assert!(!cfg
            .sensors
            .should_auto_confirm(TaskSource::PassiveScreen, &ScheduleType::Once));
        assert!(cfg
            .sensors
            .should_auto_confirm(TaskSource::PassiveBrowser, &ScheduleType::Once));

        // 场景策略设为 Suggest 时，仅该场景退回待确认
        cfg.sensors.auto_confirm_screen = true;
        cfg.sensors.scene_policies.recurring_checkin = CategoryPolicy::Suggest;
        assert!(!cfg
            .sensors
            .should_auto_confirm(TaskSource::PassiveScreen, &ScheduleType::Cron));
        assert!(cfg
            .sensors
            .should_auto_confirm(TaskSource::PassiveScreen, &ScheduleType::Once));

        // 关闭全局总开关后，所有被动来源与场景均退回待确认
        cfg.sensors.auto_confirm_reminders = false;
        assert!(!cfg
            .sensors
            .should_auto_confirm(TaskSource::PassiveScreen, &ScheduleType::Once));
        assert!(!cfg
            .sensors
            .should_auto_confirm(TaskSource::PassiveHarness, &ScheduleType::Watch));
        assert!(!cfg
            .sensors
            .should_auto_confirm(TaskSource::PassiveClipboard, &ScheduleType::Cron));

        // 额度缓冲与会议双提醒策略默认值及边界裁剪
        assert_eq!(cfg.sensors.quota_refresh_grace_mins, 1);
        assert!(cfg.sensors.event_dual_reminder);
        assert_eq!(cfg.sensors.meeting_lead_minutes, 15);
        assert_eq!(cfg.sensors.online_meeting_lead_minutes, 5);
        assert_eq!(cfg.watcher.max_active_agent_watches, 3);
        assert_eq!(cfg.watcher.agent_search_interval_hours, 24);
        assert_eq!(cfg.watcher.agent_search_ttl_days, 30);
        cfg.sensors.quota_refresh_grace_mins = 99;
        cfg.sensors.meeting_lead_minutes = 999;
        cfg.sensors.online_meeting_lead_minutes = 999;
        cfg.watcher.max_active_agent_watches = 99;
        cfg.watcher.agent_search_interval_hours = 1;
        cfg.watcher.agent_search_ttl_days = 999;
        cfg.validate().unwrap();
        assert_eq!(cfg.sensors.quota_refresh_grace_mins, 10);
        assert_eq!(cfg.sensors.meeting_lead_minutes, 120);
        assert_eq!(cfg.sensors.online_meeting_lead_minutes, 60);
        assert_eq!(cfg.watcher.max_active_agent_watches, 20);
        assert_eq!(cfg.watcher.agent_search_interval_hours, 6);
        assert_eq!(cfg.watcher.agent_search_ttl_days, 180);
    }

    #[test]
    fn screen_crop_and_notify_webhook_validate_properly() {
        let legacy: Config = serde_json::from_str(r#"{"sensors":{"screen_enabled":true}}"#).unwrap();
        assert!(legacy.sensors.screen_crop_chat_sidebar);
        assert!(!legacy.notify.webhook_enabled);
        assert_eq!(legacy.notify.webhook_preset, "generic");
        assert!(!legacy.system.sync_tasks_in_storage_dir);

        let mut cfg = Config::default();
        assert!(!cfg.system.sync_tasks_in_storage_dir);
        cfg.notify.webhook_enabled = true;
        cfg.notify.webhook_preset = "Bark".to_string();
        cfg.notify.webhook_url = "  ftp://invalid.example  ".to_string();
        assert!(cfg.validate().is_err());

        cfg.notify.webhook_url = " https://api.day.app/mykey ".to_string();
        cfg.validate().unwrap();
        assert_eq!(cfg.notify.webhook_preset, "bark");
        assert_eq!(cfg.notify.webhook_url, "https://api.day.app/mykey");
    }

    #[test]
    fn scene_policies_migration_guardrails_and_source_blocklist_work() {
        use crate::models::ReminderCategory;

        // 1. 旧版配置自动迁移（scene_policies_migrated = false）
        let legacy_json = r#"{
            "sensors": {
                "auto_confirm_once": false,
                "auto_confirm_cron": true,
                "auto_confirm_watch": false
            }
        }"#;
        let mut legacy_cfg: Config = serde_json::from_str(legacy_json).unwrap();
        assert!(!legacy_cfg.sensors.scene_policies_migrated);
        legacy_cfg.validate().unwrap();
        assert!(legacy_cfg.sensors.scene_policies_migrated);
        assert!(legacy_cfg.sensors.sensitivity_v2_migrated);
        assert_eq!(
            legacy_cfg.sensors.scene_policies.ai_quota,
            CategoryPolicy::Suggest
        );
        assert_eq!(
            legacy_cfg.sensors.scene_policies.meeting_todo,
            CategoryPolicy::Suggest
        );
        assert_eq!(
            legacy_cfg.sensors.scene_policies.recurring_checkin,
            CategoryPolicy::Suggest
        );
        assert_eq!(
            legacy_cfg.sensors.scene_policies.product_watch,
            CategoryPolicy::Suggest
        );

        // 2. 护栏限制：meeting_todo 不能设 Off，fuzzy_todo 最多 Suggest
        assert!(legacy_cfg
            .sensors
            .scene_policies
            .set_policy(ReminderCategory::MeetingTodo, CategoryPolicy::Off)
            .is_err());
        legacy_cfg.sensors.scene_policies.meeting_todo = CategoryPolicy::Off;
        legacy_cfg.sensors.scene_policies.fuzzy_todo = CategoryPolicy::Auto;
        legacy_cfg.validate().unwrap();
        assert_eq!(
            legacy_cfg.sensors.scene_policies.meeting_todo,
            CategoryPolicy::Suggest
        );
        assert_eq!(
            legacy_cfg.sensors.scene_policies.fuzzy_todo,
            CategoryPolicy::Suggest
        );

        // 3. 来源黑名单只匹配 URL/进程/标题，不因正文词汇误封
        legacy_cfg.sensors.screen_blocked_sources =
            vec!["bilibili.com".to_string(), "code.exe".to_string()];
        legacy_cfg.validate().unwrap();
        assert!(legacy_cfg.sensors.is_source_blocked_by_rules(
            Some("https://www.bilibili.com/video/BV1xx"),
            Some("测评视频"),
            None
        ));
        assert!(legacy_cfg.sensors.is_source_blocked_by_rules(
            None,
            Some("main.rs"),
            Some("Code.exe")
        ));
        assert!(!legacy_cfg.sensors.is_source_blocked_by_rules(
            Some("https://claude.ai/settings/usage"),
            Some("Usage"),
            Some("chrome.exe")
        ));
    }

    #[test]
    fn first_run_config_defaults_are_privacy_first_and_uncompleted() {
        let mut fresh = Config::for_first_run();
        fresh.validate().unwrap();
        assert!(!fresh.ui.onboarding_completed);
        assert_eq!(fresh.ui.hotkey, "Alt+Shift+Space");
        assert!(!fresh.system.autostart);
        assert!(!fresh.sensors.screen_enabled);
        assert!(!fresh.sensors.clipboard_enabled);
        assert!(fresh.watcher.agent_search_cmd.is_empty());

        // 老版本配置缺失 onboarding_completed 时默认视为已完成，不打扰升级用户
        let legacy: Config = serde_json::from_str(r#"{"ui":{"dock_edge":"right"}}"#).unwrap();
        assert!(legacy.ui.onboarding_completed);
    }

    #[test]
    fn saved_models_validate_dedups_trims_caps_and_preserves_legacy_compat() {
        let legacy: Config = serde_json::from_str(r#"{"llm":{"model":"gpt-4o-mini"}}"#).unwrap();
        assert!(
            legacy.llm.saved_models.is_empty(),
            "旧配置缺失 saved_models 时应默认为空列表"
        );

        let mut cfg = Config::default();
        let mut raw = vec![
            "  gemini-3.5-flash-lite ".to_string(),
            "".to_string(),
            "   ".to_string(),
            "deepseek-chat".to_string(),
            "gemini-3.5-flash-lite".to_string(),
        ];
        for idx in 0..60 {
            raw.push(format!("custom-model-{idx}"));
        }
        cfg.llm.saved_models = raw;
        cfg.validate().unwrap();

        assert_eq!(cfg.llm.saved_models.len(), 50);
        assert_eq!(cfg.llm.saved_models[0], "gemini-3.5-flash-lite");
        assert_eq!(cfg.llm.saved_models[1], "deepseek-chat");
        assert_eq!(cfg.llm.saved_models[2], "custom-model-0");
        assert_eq!(cfg.llm.saved_models[49], "custom-model-47");
    }

    #[test]
    fn sensitivity_v2_migration_downgrades_old_default_without_overwriting_custom() {
        let old_default_json = r#"{
            "sensors": {
                "scene_policies_migrated": true,
                "scene_policies": {
                    "ai_quota": "auto",
                    "meeting_todo": "auto",
                    "fuzzy_todo": "suggest",
                    "promo_event": "auto",
                    "recurring_checkin": "auto",
                    "product_watch": "suggest"
                }
            }
        }"#;
        let mut old_default: Config = serde_json::from_str(old_default_json).unwrap();
        assert!(!old_default.sensors.sensitivity_v2_migrated);
        old_default.validate().unwrap();
        assert!(old_default.sensors.sensitivity_v2_migrated);
        assert_eq!(old_default.sensors.scene_policies.ai_quota, CategoryPolicy::Auto);
        assert_eq!(old_default.sensors.scene_policies.meeting_todo, CategoryPolicy::Auto);
        assert_eq!(old_default.sensors.scene_policies.promo_event, CategoryPolicy::Suggest);
        assert_eq!(
            old_default.sensors.scene_policies.recurring_checkin,
            CategoryPolicy::Suggest
        );

        let custom_json = r#"{
            "sensors": {
                "scene_policies_migrated": true,
                "scene_policies": {
                    "ai_quota": "auto",
                    "meeting_todo": "auto",
                    "fuzzy_todo": "off",
                    "promo_event": "auto",
                    "recurring_checkin": "auto",
                    "product_watch": "suggest"
                }
            }
        }"#;
        let mut custom_cfg: Config = serde_json::from_str(custom_json).unwrap();
        custom_cfg.validate().unwrap();
        assert!(custom_cfg.sensors.sensitivity_v2_migrated);
        assert_eq!(
            custom_cfg.sensors.scene_policies.promo_event,
            CategoryPolicy::Auto,
            "用户主动调整过其他场景时，不应覆盖其显式开启的 Auto 配置"
        );
        assert_eq!(
            custom_cfg.sensors.scene_policies.recurring_checkin,
            CategoryPolicy::Auto
        );
    }
}
