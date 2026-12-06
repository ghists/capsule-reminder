//! 反作弊安全的 PC 游戏自动检测与窗口自动隐藏模块（参考并致敬 KuroCat）。
//!
//! 设计原则：
//! 1. 纯只读元数据查询，绝不注入 DLL、绝不读写游戏内存、绝不挂接低级键鼠钩子：
//!    - 优先 `OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION)` + `QueryFullProcessImageNameW` 获取完整路径；
//!    - 若被 5E / Vanguard / ACE / EAC / BattlEye 等内核反作弊拦截拒绝打开句柄，自动无侵入回退到
//!      `CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS)` 按 PID 零句柄读取可执行文件名（如 `cs2.exe`）；
//!    - 结合 `SHQueryUserNotificationState`（同时兼容 `QUNS_RUNNING_D3D_FULL_SCREEN` 与 DX11/DX12/Vulkan
//!      无边框全屏的 `QUNS_BUSY`）、游戏引擎窗口类名（`SDL_app` / `UnrealWindow` / `UnityWndClass` 等）
//!      及热门游戏标题进行综合判定。
//! 2. 严格排除浏览器、视频播放器、聊天/会议、办公文档、IDE、绘图/3D 建模软件及游戏平台启动器本体，
//!    确保看全屏视频或逛 Steam 商店时不会误触发隐藏。
//! 3. 多屏友好：不仅检测前台窗口，当用户在副屏切到聊天/浏览器而桌宠所在屏幕仍被游戏覆盖时也继续保持隐藏；
//!    进入游戏 0 延迟立刻隐藏，退出游戏或在桌宠所在屏切回桌面/普通软件约 2 秒防抖后自动无焦点恢复。

use crate::AppState;
use serde::Serialize;
use std::sync::atomic::Ordering;
use std::time::Duration;
use tauri::{AppHandle, Manager};

/// 前端与诊断查询使用的游戏自动隐藏状态负载
#[derive(Debug, Clone, Serialize)]
pub struct GameHideStatusPayload {
    pub hidden: bool,
    pub game_name: Option<String>,
}

/// 严禁误判为游戏的常见非游戏应用（系统壳、浏览器、播放器、办公、聊天、IDE、绘图建模、启动器本体）
const EXCLUDED_EXES: &[&str] = &[
    // 本程序与系统壳
    "capsule-reminder.exe",
    "explorer.exe",
    "searchhost.exe",
    "shellexperiencehost.exe",
    "startmenuexperiencehost.exe",
    "textinputhost.exe",
    "lockapp.exe",
    "applicationframehost.exe",
    "dwm.exe",
    "taskmgr.exe",
    "snippingtool.exe",
    "screenclippinghost.exe",
    // 主流浏览器（看全屏视频/网页绝不误隐藏）
    "chrome.exe",
    "msedge.exe",
    "firefox.exe",
    "brave.exe",
    "opera.exe",
    "vivaldi.exe",
    "arc.exe",
    "360chrome.exe",
    "360chromex.exe",
    "qqbrowser.exe",
    "sogouexplorer.exe",
    "quark.exe",
    "centbrowser.exe",
    "zen.exe",
    // 音视频播放器与直播客户端
    "vlc.exe",
    "potplayermini64.exe",
    "potplayermini.exe",
    "mpv.exe",
    "mpc-hc64.exe",
    "mpc-be64.exe",
    "wmplayer.exe",
    "bilibili.exe",
    "douyin.exe",
    "qiyi.exe",
    "iqiyi.exe",
    "youkumedia.exe",
    "qqlive.exe",
    "cloudmusic.exe",
    "qqmusic.exe",
    "spotify.exe",
    // 办公 / IDE / 终端 / 聊天 / 会议 / 远程 / 录屏
    "powerpnt.exe",
    "winword.exe",
    "excel.exe",
    "wps.exe",
    "wpp.exe",
    "et.exe",
    "acrobat.exe",
    "code.exe",
    "cursor.exe",
    "antigravity.exe",
    "windsurf.exe",
    "trae.exe",
    "devenv.exe",
    "idea64.exe",
    "pycharm64.exe",
    "clion64.exe",
    "rustrover64.exe",
    "wechat.exe",
    "weixin.exe",
    "wxwork.exe",
    "qq.exe",
    "qqnt.exe",
    "tim.exe",
    "dingtalk.exe",
    "feishu.exe",
    "lark.exe",
    "slack.exe",
    "discord.exe",
    "telegram.exe",
    "zoom.exe",
    "wemeetapp.exe",
    "obs64.exe",
    "obs32.exe",
    "mstsc.exe",
    "mstscax.exe",
    "todesk.exe",
    "sunloginclient.exe",
    "windowsterminal.exe",
    "cmd.exe",
    "powershell.exe",
    "pwsh.exe",
    // 绘图 / 3D / CAD 工作站软件
    "photoshop.exe",
    "clipstudiopaint.exe",
    "sai.exe",
    "sai2.exe",
    "krita.exe",
    "medibangpaintpro.exe",
    "firealpaca.exe",
    "illustrator.exe",
    "zbrush.exe",
    "blender.exe",
    "acad.exe",
    "acadlt.exe",
    "zwcad.exe",
    "gcad.exe",
    "revit.exe",
    "sldworks.exe",
    "3dsmax.exe",
    "maya.exe",
    // 游戏平台/对战平台启动器本体（仅真正启动游戏进程时才隐藏）
    "steam.exe",
    "steamwebhelper.exe",
    "epicgameslauncher.exe",
    "wegame.exe",
    "tgp_daemon.exe",
    "5eclient.exe",
    "5earena.exe",
    "pwclient.exe",
    "perfectworldarena.exe",
    "faceit.exe",
    "riotclientservices.exe",
    "riotclientux.exe",
    "battle.net.exe",
    "hyp.exe",
    "hoyoplay.exe",
    "launcher.exe",
    "upc.exe",
    "eadesktop.exe",
    "gog galaxy.exe",
    "xboxpcapp.exe",
];

/// 热门 PC 游戏精准进程名表（覆盖 MOBA / FPS / 战术竞技 / 开放世界二游 / RPG / 独立 / 沙盒 / 音游）
const KNOWN_GAME_EXES: &[(&str, &str)] = &[
    // MOBA / FPS / 吃鸡 / 竞技
    ("league of legends.exe", "英雄联盟"),
    ("valorant-win64-shipping.exe", "无畏契约"),
    ("cs2.exe", "Counter-Strike 2"),
    ("csgo.exe", "CS:GO"),
    ("dota2.exe", "Dota 2"),
    ("r5apex.exe", "Apex Legends"),
    ("r5apex_dx12.exe", "Apex Legends"),
    ("tslgame.exe", "PUBG"),
    ("overwatch.exe", "守望先锋"),
    ("narakabladepoint.exe", "永劫无间"),
    ("deltaforceclient-win64-shipping.exe", "三角洲行动"),
    ("df_client.exe", "三角洲行动"),
    ("crossfire.exe", "穿越火线"),
    ("crossfire_x64.exe", "穿越火线"),
    ("dnf.exe", "地下城与勇士"),
    ("rainbowsix.exe", "彩虹六号：围攻"),
    ("rainbowsix_vulkan.exe", "彩虹六号：围攻"),
    ("rainbowsix_be.exe", "彩虹六号：围攻"),
    ("fortniteclient-win64-shipping.exe", "堡垒之夜"),
    ("cod.exe", "Call of Duty"),
    ("bf2042.exe", "Battlefield 2042"),
    ("deadlock.exe", "Deadlock"),
    ("discovery.exe", "THE FINALS"),
    ("escapefromtarkov.exe", "逃离塔科夫"),
    ("worldoftanks.exe", "坦克世界"),
    ("aces.exe", "战争雷霆"),
    ("marvel-win64-shipping.exe", "漫威争锋"),
    // 开放世界 / 二游 / ARPG / 大型单机
    ("genshinimpact.exe", "原神"),
    ("yuanshen.exe", "原神"),
    ("starrail.exe", "崩坏：星穹铁道"),
    ("zenlesszonezero.exe", "绝区零"),
    ("honkai3rd.exe", "崩坏3"),
    ("bh3.exe", "崩坏3"),
    ("client-win64-shipping.exe", "鸣潮"),
    ("b1-win64-shipping.exe", "黑神话：悟空"),
    ("eldenring.exe", "艾尔登法环"),
    ("sekiro.exe", "只狼"),
    ("darksoulsiii.exe", "Dark Souls III"),
    ("cyberpunk2077.exe", "赛博朋克 2077"),
    ("gta5.exe", "GTA V"),
    ("gta5_enhanced.exe", "GTA V"),
    ("rdr2.exe", "荒野大镖客 2"),
    ("witcher3.exe", "巫师 3"),
    ("bg3.exe", "博德之门 3"),
    ("bg3_dx11.exe", "博德之门 3"),
    ("monsterhunterwilds.exe", "怪物猎人：荒野"),
    ("monsterhunterworld.exe", "怪物猎人：世界"),
    ("monsterhunterrise.exe", "怪物猎人：崛起"),
    ("palworld-win64-shipping.exe", "幻兽帕鲁"),
    ("helldivers2.exe", "绝地潜兵 2"),
    ("wow.exe", "魔兽世界"),
    ("wowclassic.exe", "魔兽世界怀旧服"),
    ("ffxiv_dx11.exe", "最终幻想 XIV"),
    ("diablo iv.exe", "暗黑破坏神 IV"),
    ("pathofexile.exe", "流放之路"),
    ("pathofexile2.exe", "流放之路 2"),
    ("pathofexilesteam.exe", "流放之路"),
    ("lostark.exe", "命运方舟"),
    ("jx3client.exe", "剑网3"),
    ("jx3clientx64.exe", "剑网3"),
    ("nsh.exe", "逆水寒"),
    ("hearthstone.exe", "炉石传说"),
    ("nikke.exe", "NIKKE"),
    ("identityv.exe", "第五人格"),
    ("yys.exe", "阴阳师"),
    // 沙盒 / 独立 / 音游 / 策略 / 联机派对
    ("minecraft.windows.exe", "Minecraft"),
    ("robloxplayerbeta.exe", "Roblox"),
    ("osu!.exe", "osu!"),
    ("terraria.exe", "泰拉瑞亚"),
    ("stardew valley.exe", "星露谷物语"),
    ("hollow_knight.exe", "空洞骑士"),
    ("celeste.exe", "蔚蓝"),
    ("hades.exe", "黑帝斯"),
    ("hades2.exe", "黑帝斯 II"),
    ("balatro.exe", "小丑牌"),
    ("among us.exe", "Among Us"),
    ("lethal company.exe", "致命公司"),
    ("partyanimals.exe", "猛兽派对"),
    ("factorio.exe", "异星工厂"),
    ("rimworldwin64.exe", "边缘世界"),
    ("civilizationvi.exe", "文明 VI"),
    ("civilizationvii.exe", "文明 VII"),
    ("eurotrucks2.exe", "欧洲卡车模拟 2"),
    ("forzahorizon5.exe", "极限竞速：地平线 5"),
    ("fc24.exe", "EA SPORTS FC 24"),
    ("fc25.exe", "EA SPORTS FC 25"),
    ("nba2k25.exe", "NBA 2K25"),
    ("splitfiction.exe", "双影奇境"),
    ("ittakestwo.exe", "双人成行"),
    ("dontstarve_steam_x64.exe", "饥荒联机版"),
    ("human.exe", "人类一败涂地"),
    ("fallguys_client_game.exe", "糖豆人"),
    ("rocketleague.exe", "火箭联盟"),
    ("deadbydaylight-win64-shipping.exe", "黎明杀机"),
    ("phasmophobia.exe", "恐鬼症"),
    ("rustclient.exe", "Rust"),
    ("valheim.exe", "英灵神殿"),
    ("subnautica.exe", "深海迷航"),
    ("left4dead2.exe", "求生之路 2"),
    ("hl2.exe", "Half-Life 2"),
    ("tf_win64.exe", "Team Fortress 2"),
    ("destiny2.exe", "命运 2"),
    ("warframe.x64.exe", "星际战甲"),
];

/// 游戏引擎专用窗口类名（用于反作弊拦截路径读取或非标准目录独立游戏的精准识别）
const GAME_WINDOW_CLASSES: &[&str] = &[
    "sdl_app",          // CS2 / Source 2 / Dota 2 / 大量 SDL 游戏
    "valve001",         // Source 1 游戏（CS:GO / L4D2 / TF2）
    "unrealwindow",     // Unreal Engine 4/5 游戏
    "unitywndclass",    // Unity 游戏（原神/星铁/鸣潮/独立游戏）
    "riotwindowclass",  // 英雄联盟
    "respawn001",       // Apex Legends / Titanfall
    "cryengine",        // CryEngine 游戏
    "glfw30",           // Minecraft / OpenGL/Vulkan 独立游戏
    "grcwindow",        // GTA V / RDR2 (RAGE Engine)
    "launchunrealuws",  // Unreal Engine 3
    "tankwindowclass",  // 守望先锋
];

/// 当反作弊极端限制导致路径与进程名都不可用时的热门游戏精确窗口标题兜底
const KNOWN_GAME_TITLES: &[(&str, &str)] = &[
    ("counter-strike 2", "Counter-Strike 2"),
    ("counter-strike: global offensive", "CS:GO"),
    ("valorant", "无畏契约"),
    ("league of legends (tm) client", "英雄联盟"),
    ("dota 2", "Dota 2"),
    ("apex legends", "Apex Legends"),
    ("overwatch", "守望先锋"),
    ("naraka: bladepoint", "永劫无间"),
    ("永劫无间", "永劫无间"),
    ("三角洲行动", "三角洲行动"),
    ("delta force", "三角洲行动"),
    ("原神", "原神"),
    ("genshin impact", "原神"),
    ("崩坏：星穹铁道", "崩坏：星穹铁道"),
    ("绝区零", "绝区零"),
    ("鸣潮", "鸣潮"),
    ("黑神话：悟空", "黑神话：悟空"),
    ("pubg: battlegrounds", "PUBG"),
];

/// 主流游戏平台库目录特征
const GAME_LIBRARY_PATH_MARKERS: &[&str] = &[
    "\\steamapps\\common\\",
    "\\epic games\\",
    "\\riot games\\",
    "\\wegameapps\\",
    "\\rail_apps\\",
    "\\hoyoplay\\games\\",
    "\\mihoyo\\",
    "\\kuro games\\",
    "\\ubisoft game launcher\\games\\",
    "\\ea games\\",
    "\\xboxgames\\",
    "\\gog galaxy\\games\\",
    "\\blizzard\\",
];

/// 游戏目录下常见的非游戏本体辅助程序关键字（排除更新器/崩溃上报/反作弊弹窗等）
const NON_GAME_HELPER_WORDS: &[&str] = &[
    "launcher",
    "updater",
    "update",
    "crash",
    "reporter",
    "unins",
    "setup",
    "install",
    "redist",
    "vcredist",
    "anticheat",
    "helper",
    "cef",
    "webhelper",
    "config",
    "overlay",
    "patcher",
];

fn clean_display_name(exe_name: &str, window_title: &str) -> String {
    let title = window_title.trim();
    if !title.is_empty() && title.chars().count() <= 48 {
        return title.to_string();
    }
    let stem = exe_name
        .trim_end_matches(".exe")
        .trim_end_matches(".EXE")
        .trim();
    if !stem.is_empty() {
        return stem.to_string();
    }
    "全屏游戏".to_string()
}

/// 纯函数、可单测的 Windows 窗口游戏分类器。
///
/// - `exe_path_or_name`: 前台进程完整路径或由快照读取的可执行文件名（如 `cs2.exe`，极端受限时可为空）
/// - `window_title`: 窗口标题
/// - `window_class`: 窗口类名（如 `SDL_app` / `UnrealWindow` / `UnityWndClass`）
/// - `is_fullscreen_notif`: `SHQueryUserNotificationState` 返回 `QUNS_RUNNING_D3D_FULL_SCREEN (3)` 或 `QUNS_BUSY (2)`
/// - `is_window_fullscreen`: 窗口铺满所在显示器（支持无边框/拉伸全屏）
pub fn classify_windows_game(
    exe_path_or_name: &str,
    window_title: &str,
    window_class: &str,
    is_fullscreen_notif: bool,
    is_window_fullscreen: bool,
) -> Option<String> {
    let path_lower = exe_path_or_name.trim().replace('/', "\\").to_ascii_lowercase();
    let exe_name = path_lower.rsplit('\\').next().unwrap_or("");
    let class_lower = window_class.trim().to_ascii_lowercase();
    let title_trimmed = window_title.trim();
    let title_lower = title_trimmed.to_ascii_lowercase();

    if !exe_name.is_empty() && EXCLUDED_EXES.contains(&exe_name) {
        return None;
    }

    // 1) 热门 PC 游戏精准进程名匹配（覆盖窗口化/无边框/全屏，含快照仅拿到 cs2.exe 名称的场景）
    if !exe_name.is_empty() {
        for &(known_exe, display) in KNOWN_GAME_EXES {
            if exe_name == known_exe {
                return Some(display.to_string());
            }
        }
    }

    // 2) Java 版 Minecraft / 整合包启动器
    if (exe_name == "javaw.exe" || exe_name == "java.exe")
        && (title_lower.contains("minecraft") || title_lower.contains("我的世界"))
    {
        return Some("Minecraft".to_string());
    }

    // 3) Unreal Engine 游戏打包体（*-Win64-Shipping.exe 等）
    if exe_name.ends_with("-win64-shipping.exe")
        || exe_name.ends_with("-wingdk-shipping.exe")
        || exe_name.ends_with("_shipping.exe")
    {
        return Some(clean_display_name(exe_name, window_title));
    }

    // 4) 游戏引擎专用窗口类（如 CS2 的 SDL_app、UnrealWindow、UnityWndClass、RiotWindowClass）
    let is_helper = !exe_name.is_empty()
        && NON_GAME_HELPER_WORDS.iter().any(|w| exe_name.contains(w));
    if !is_helper && !class_lower.is_empty() && GAME_WINDOW_CLASSES.contains(&class_lower.as_str()) {
        return Some(clean_display_name(exe_name, window_title));
    }

    // 5) 位于 Steam / Epic / WeGame / Riot / HoYoPlay / Kuro 等主流游戏库目录中的非辅助程序
    if !is_helper
        && !path_lower.is_empty()
        && GAME_LIBRARY_PATH_MARKERS.iter().any(|m| path_lower.contains(m))
    {
        return Some(clean_display_name(exe_name, window_title));
    }

    // 6) 若路径/进程名完全不可读（极端反作弊保护），按精确游戏窗口标题兜底
    if exe_name.is_empty() && !title_lower.is_empty() {
        for &(known_title, display) in KNOWN_GAME_TITLES {
            if title_lower == known_title {
                return Some(display.to_string());
            }
        }
    }

    // 7) Windows 全屏通知态（D3D 全屏 / QUNS_BUSY）或窗口铺满屏幕的非排除应用
    if !is_helper && (is_fullscreen_notif || is_window_fullscreen) {
        return Some(clean_display_name(exe_name, window_title));
    }

    None
}

/// 游戏自动隐藏状态跃迁指令
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GameHideTransition {
    Hide(String),
    Show,
}

/// 防抖状态机：进入游戏立即隐藏，离开/切屏连续 2 拍（~1.8s）后恢复显示，关闭开关立即恢复
#[derive(Debug, Default)]
pub struct GameHideTracker {
    hidden: bool,
    game_name: Option<String>,
    clear_streak: u8,
}

impl GameHideTracker {
    pub const EXIT_GRACE_TICKS: u8 = 2;

    pub fn new() -> Self {
        Self::default()
    }

    #[cfg(test)]
    pub fn is_hidden(&self) -> bool {
        self.hidden
    }

    pub fn evaluate(
        &mut self,
        feature_enabled: bool,
        detected_game: Option<String>,
    ) -> Option<GameHideTransition> {
        if !feature_enabled {
            self.clear_streak = 0;
            if self.hidden {
                self.hidden = false;
                self.game_name = None;
                return Some(GameHideTransition::Show);
            }
            return None;
        }

        if let Some(name) = detected_game {
            self.clear_streak = 0;
            if !self.hidden {
                self.hidden = true;
                self.game_name = Some(name.clone());
                return Some(GameHideTransition::Hide(name));
            }
            self.game_name = Some(name);
            return None;
        }

        if self.hidden {
            self.clear_streak = self.clear_streak.saturating_add(1);
            if self.clear_streak >= Self::EXIT_GRACE_TICKS {
                self.hidden = false;
                self.game_name = None;
                self.clear_streak = 0;
                return Some(GameHideTransition::Show);
            }
        } else {
            self.clear_streak = 0;
        }
        None
    }
}

#[cfg(windows)]
mod win_impl {
    use super::classify_windows_game;
    use std::collections::HashMap;
    use windows_sys::Win32::Foundation::{BOOL, CloseHandle, HANDLE, INVALID_HANDLE_VALUE, LPARAM, RECT};
    use windows_sys::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromWindow, HMONITOR, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows_sys::Win32::UI::Shell::{
        SHQueryUserNotificationState, QUNS_BUSY, QUNS_RUNNING_D3D_FULL_SCREEN,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetClassNameW, GetForegroundWindow, GetWindowLongW, GetWindowRect,
        GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible, IsZoomed,
        GWL_EXSTYLE, GWL_STYLE, WS_CAPTION, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    };

    struct HandleGuard(HANDLE);
    impl Drop for HandleGuard {
        fn drop(&mut self) {
            if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
                unsafe {
                    CloseHandle(self.0);
                }
            }
        }
    }

    #[derive(Default)]
    pub struct ForegroundProbeCache {
        pid_to_exe: HashMap<u32, String>,
    }

    impl ForegroundProbeCache {
        pub fn resolve_exe(&mut self, pid: u32) -> String {
            if pid == 0 {
                return String::new();
            }
            if let Some(cached) = self.pid_to_exe.get(&pid) {
                return cached.clone();
            }
            if self.pid_to_exe.len() >= 128 {
                self.pid_to_exe.clear();
            }
            let resolved = read_process_path_or_snapshot_name(pid);
            self.pid_to_exe.insert(pid, resolved.clone());
            resolved
        }
    }

    fn read_window_text(hwnd: windows_sys::Win32::Foundation::HWND) -> String {
        let mut buf = [0u16; 256];
        let len = unsafe { GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
        if len <= 0 {
            return String::new();
        }
        String::from_utf16_lossy(&buf[..len as usize])
            .trim()
            .to_string()
    }

    fn read_class_name(hwnd: windows_sys::Win32::Foundation::HWND) -> String {
        let mut buf = [0u16; 128];
        let len = unsafe { GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
        if len <= 0 {
            return String::new();
        }
        String::from_utf16_lossy(&buf[..len as usize])
            .trim()
            .to_string()
    }

    /// 零句柄快照读取指定 PID 的可执行文件名（如 `cs2.exe`），即使游戏受 5E / Vanguard / ACE 内核反作弊保护也能安全读取
    fn lookup_exe_name_via_snapshot(target_pid: u32) -> String {
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snap.is_null() || snap == INVALID_HANDLE_VALUE {
                return String::new();
            }
            let _guard = HandleGuard(snap);
            let mut pe: PROCESSENTRY32W = std::mem::zeroed();
            pe.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
            if Process32FirstW(snap, &mut pe) == 0 {
                return String::new();
            }
            loop {
                if pe.th32ProcessID == target_pid {
                    let end = pe
                        .szExeFile
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(pe.szExeFile.len());
                    return String::from_utf16_lossy(&pe.szExeFile[..end])
                        .trim()
                        .to_string();
                }
                if Process32NextW(snap, &mut pe) == 0 {
                    break;
                }
            }
        }
        String::new()
    }

    fn read_process_path_or_snapshot_name(pid: u32) -> String {
        if pid == 0 {
            return String::new();
        }
        unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if !handle.is_null() {
                let _guard = HandleGuard(handle);
                let mut buf = [0u16; 520];
                let mut size = buf.len() as u32;
                if QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut size) != 0
                    && size > 0
                {
                    let full = String::from_utf16_lossy(&buf[..size as usize]);
                    if !full.trim().is_empty() {
                        return full;
                    }
                }
            }
        }
        // OpenProcess 被提权或反作弊拦截时，无侵入回退到系统进程快照按 PID 读取文件名
        lookup_exe_name_via_snapshot(pid)
    }

    fn is_shell_desktop_class(cls: &str) -> bool {
        matches!(
            cls,
            "Progman"
                | "WorkerW"
                | "Shell_TrayWnd"
                | "Shell_SecondaryTrayWnd"
                | "NotifyIconOverflowWindow"
                | "TopLevelWindowForOverflowXamlIsland"
                | "Windows.UI.Core.CoreWindow"
                | "ApplicationFrameWindow"
        )
    }

    /// 检测窗口是否大面积覆盖所在显示器（≥ 75% 宽高，用于多屏 Z-order 扫描判定哪款应用正占据桌宠屏）
    fn window_dominates_monitor(hwnd: windows_sys::Win32::Foundation::HWND) -> bool {
        unsafe {
            let mut wr = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            if GetWindowRect(hwnd, &mut wr) == 0 {
                return false;
            }
            let hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            if hmon.is_null() {
                return false;
            }
            let mut mi = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                rcMonitor: RECT {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                },
                rcWork: RECT {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                },
                dwFlags: 0,
            };
            if GetMonitorInfoW(hmon, &mut mi) == 0 {
                return false;
            }
            let mr = mi.rcMonitor;
            let mon_w = (mr.right - mr.left).max(1);
            let mon_h = (mr.bottom - mr.top).max(1);
            let win_w = (wr.right - wr.left).max(0);
            let win_h = (wr.bottom - wr.top).max(0);
            win_w * 100 >= mon_w * 75 && win_h * 100 >= mon_h * 75
        }
    }

    /// 检测目标窗口是否为真正的全屏或无边框全屏（排除副屏无任务栏时普通带标题栏的最大化办公软件）
    fn window_covers_monitor(hwnd: windows_sys::Win32::Foundation::HWND) -> bool {
        unsafe {
            let mut wr = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            if GetWindowRect(hwnd, &mut wr) == 0 {
                return false;
            }
            let hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            if hmon.is_null() {
                return false;
            }
            let mut mi = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                rcMonitor: RECT {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                },
                rcWork: RECT {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                },
                dwFlags: 0,
            };
            if GetMonitorInfoW(hmon, &mut mi) == 0 {
                return false;
            }
            let mr = mi.rcMonitor;
            let wk = mi.rcWork;
            let mon_w = (mr.right - mr.left).max(1);
            let mon_h = (mr.bottom - mr.top).max(1);
            let win_w = (wr.right - wr.left).max(0);
            let win_h = (wr.bottom - wr.top).max(0);
            let full_bounds = wr.left <= mr.left + 4
                && wr.top <= mr.top + 4
                && wr.right >= mr.right - 4
                && wr.bottom >= mr.bottom - 4;
            let near_full = wr.left <= mr.left + 8
                && wr.top <= mr.top + 8
                && win_w * 100 >= mon_w * 96
                && win_h * 100 >= mon_h * 96;
            if !(full_bounds || near_full) {
                return false;
            }
            let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
            let has_caption = (style & WS_CAPTION) == WS_CAPTION;
            let is_zoomed = IsZoomed(hwnd) != 0;
            let same_work = mr.left == wk.left
                && mr.top == wk.top
                && mr.right == wk.right
                && mr.bottom == wk.bottom;
            // 无任务栏显示器上带标题栏的普通最大化窗口不视为全屏游戏
            !(has_caption && is_zoomed && same_work)
        }
    }

    fn inspect_hwnd_as_game(
        hwnd: windows_sys::Win32::Foundation::HWND,
        cache: &mut ForegroundProbeCache,
        own_pid: u32,
        is_fullscreen_notif: bool,
    ) -> Option<String> {
        if hwnd.is_null() {
            return None;
        }
        unsafe {
            if IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 {
                return None;
            }
        }
        let mut pid = 0u32;
        unsafe {
            GetWindowThreadProcessId(hwnd, &mut pid);
        }
        if pid == 0 || pid == own_pid {
            return None;
        }
        let cls = read_class_name(hwnd);
        if is_shell_desktop_class(&cls) {
            return None;
        }
        let exe = cache.resolve_exe(pid);
        let title = read_window_text(hwnd);
        let is_win_fs = crate::sensors::ocr::is_window_fullscreen(hwnd as isize)
            || window_covers_monitor(hwnd);
        classify_windows_game(&exe, &title, &cls, is_fullscreen_notif, is_win_fs)
    }

    struct MonitorTopScan {
        target_mon: HMONITOR,
        own_pid: u32,
        found_hwnd: windows_sys::Win32::Foundation::HWND,
    }

    /// 查找指定显示器上处于 Z-order 最顶层的全屏/大面积非置顶可见窗口（用于多屏防穿帮）
    unsafe extern "system" fn find_top_covering_window_proc(
        hwnd: windows_sys::Win32::Foundation::HWND,
        lparam: LPARAM,
    ) -> BOOL {
        if hwnd.is_null() {
            return 1;
        }
        let ctx = &mut *(lparam as *mut MonitorTopScan);
        if IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 {
            return 1;
        }
        let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if (ex_style & WS_EX_TOOLWINDOW) != 0 || (ex_style & WS_EX_TOPMOST) != 0 {
            return 1;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == 0 || pid == ctx.own_pid {
            return 1;
        }
        let hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        if hmon != ctx.target_mon {
            return 1;
        }
        let cls = read_class_name(hwnd);
        if is_shell_desktop_class(&cls) {
            return 1;
        }
        if window_dominates_monitor(hwnd) {
            ctx.found_hwnd = hwnd;
            return 0; // 找到该显示器最顶层大窗口即停，绝不穿透到底层被遮住的窗口
        }
        1
    }

    pub fn detect_active_game(
        cache: &mut ForegroundProbeCache,
        own_pid: u32,
        pet_hwnd: Option<isize>,
    ) -> Option<String> {
        let mut qstate = 0i32;
        let q_ok = unsafe { SHQueryUserNotificationState(&mut qstate) == 0 };
        let is_d3d_fs = q_ok && qstate == QUNS_RUNNING_D3D_FULL_SCREEN;
        let is_quns_busy = q_ok && qstate == QUNS_BUSY;
        let is_fullscreen_notif = is_d3d_fs || is_quns_busy;

        let fg = unsafe { GetForegroundWindow() };
        if fg.is_null() {
            return if is_d3d_fs {
                Some("全屏游戏".to_string())
            } else {
                None
            };
        }

        // 1) 首要检测：当前前台激活窗口是否为游戏
        if let Some(game) = inspect_hwnd_as_game(fg, cache, own_pid, is_fullscreen_notif) {
            return Some(game);
        }

        // 2) 多屏防穿帮：若用户在副屏切到聊天/浏览器，但桌宠所在屏幕最顶层仍被全屏游戏铺满，继续保持隐藏
        if let Some(pet_raw) = pet_hwnd {
            let pet_h = pet_raw as windows_sys::Win32::Foundation::HWND;
            if !pet_h.is_null() {
                let pet_mon = unsafe { MonitorFromWindow(pet_h, MONITOR_DEFAULTTONEAREST) };
                let fg_mon = unsafe { MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST) };
                if !pet_mon.is_null() && pet_mon != fg_mon {
                    let mut scan = MonitorTopScan {
                        target_mon: pet_mon,
                        own_pid,
                        found_hwnd: std::ptr::null_mut(),
                    };
                    unsafe {
                        EnumWindows(
                            Some(find_top_covering_window_proc),
                            (&mut scan as *mut MonitorTopScan) as LPARAM,
                        );
                    }
                    if !scan.found_hwnd.is_null() {
                        if let Some(game) =
                            inspect_hwnd_as_game(scan.found_hwnd, cache, own_pid, false)
                        {
                            return Some(game);
                        }
                    }
                }
            }
        }

        None
    }
}

/// 启动极轻量 PC 游戏前台哨兵线程（~0.85s 轮询，反作弊安全，支持内核反作弊进程名快照与多屏防穿帮）
pub fn spawn_game_hide_monitor(app: AppHandle) {
    #[cfg(not(windows))]
    {
        let _ = app;
        return;
    }

    #[cfg(windows)]
    tauri::async_runtime::spawn(async move {
        // 避开冷启动前 1.5 秒初始化窗口
        tokio::time::sleep(Duration::from_millis(1500)).await;

        let own_pid = std::process::id();
        let mut tracker = GameHideTracker::new();
        let mut probe_cache = win_impl::ForegroundProbeCache::default();

        loop {
            let feature_enabled = {
                let state = app.state::<AppState>();
                state
                    .config
                    .read()
                    .map(|c| c.ui.hide_in_game)
                    .unwrap_or(true)
            };

            if !feature_enabled {
                if let Some(GameHideTransition::Show) = tracker.evaluate(false, None) {
                    crate::apply_game_auto_hide(&app, false, None);
                } else {
                    let state = app.state::<AppState>();
                    if state.game_hidden.load(Ordering::Acquire) {
                        crate::apply_game_auto_hide(&app, false, None);
                    }
                }
                tokio::time::sleep(Duration::from_millis(1100)).await;
                continue;
            }

            let pet_hwnd = app
                .get_webview_window("main")
                .and_then(|w| w.hwnd().ok())
                .map(|h| h.0 as isize);
            let detected = win_impl::detect_active_game(&mut probe_cache, own_pid, pet_hwnd);
            if let Some(transition) = tracker.evaluate(true, detected) {
                match transition {
                    GameHideTransition::Hide(game_name) => {
                        crate::apply_game_auto_hide(&app, true, Some(game_name));
                    }
                    GameHideTransition::Show => {
                        crate::apply_game_auto_hide(&app, false, None);
                    }
                }
            }

            tokio::time::sleep(Duration::from_millis(850)).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_popular_games_engines_anticheat_snapshots_and_libraries_accurately() {
        // 5E / Vanguard / ACE 拦截 OpenProcess 后，Toolhelp 快照仅返回裸进程名 `cs2.exe`
        assert_eq!(
            classify_windows_game("cs2.exe", "Counter-Strike 2", "SDL_app", true, true),
            Some("Counter-Strike 2".to_string())
        );
        // 即使窗口化非全屏，只要快照拿到 cs2.exe 也准确识别
        assert_eq!(
            classify_windows_game("cs2.exe", "Counter-Strike 2", "SDL_app", false, false),
            Some("Counter-Strike 2".to_string())
        );
        // 极端受限连进程名都空时，SDL_app 类名或精确游戏标题均可识别
        assert_eq!(
            classify_windows_game("", "Counter-Strike 2", "SDL_app", false, false),
            Some("Counter-Strike 2".to_string())
        );
        assert_eq!(
            classify_windows_game("", "Counter-Strike 2", "", false, false),
            Some("Counter-Strike 2".to_string())
        );
        assert_eq!(
            classify_windows_game(
                r"C:\Riot Games\League of Legends\Game\League of Legends.exe",
                "League of Legends (TM) Client",
                "RiotWindowClass",
                false,
                false
            ),
            Some("英雄联盟".to_string())
        );
        assert_eq!(
            classify_windows_game(
                r"D:\Games\Genshin Impact\YuanShen.exe",
                "原神",
                "UnityWndClass",
                false,
                true
            ),
            Some("原神".to_string())
        );
        assert_eq!(
            classify_windows_game(
                r"D:\Games\DeltaForce\DeltaForceClient-Win64-Shipping.exe",
                "Delta Force",
                "UnrealWindow",
                false,
                true
            ),
            Some("三角洲行动".to_string())
        );
        assert_eq!(
            classify_windows_game(
                r"E:\CustomUnreal\MyIndie-Win64-Shipping.exe",
                "My Indie RPG",
                "UnrealWindow",
                false,
                false
            ),
            Some("My Indie RPG".to_string())
        );
        assert_eq!(
            classify_windows_game(
                r"D:\SteamLibrary\steamapps\common\SlayTheSpire\SlayTheSpire.exe",
                "Slay the Spire",
                "",
                false,
                false
            ),
            Some("Slay the Spire".to_string())
        );
        assert_eq!(
            classify_windows_game(
                r"C:\Program Files\Java\jdk-21\bin\javaw.exe",
                "Minecraft 1.21.4",
                "GLFW30",
                false,
                false
            ),
            Some("Minecraft".to_string())
        );
        assert_eq!(
            classify_windows_game(
                r"D:\Retro\UnknownGame.exe",
                "Retro Pixel Quest",
                "",
                true,
                false
            ),
            Some("Retro Pixel Quest".to_string())
        );
        assert_eq!(classify_windows_game("", "Desktop", "", false, false), None);
    }

    #[test]
    fn excludes_browsers_video_players_ides_chat_and_game_launchers() {
        assert_eq!(
            classify_windows_game(
                r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
                "哔哩哔哩 - 全屏播放",
                "Chrome_WidgetWin_1",
                true,
                true
            ),
            None
        );
        assert_eq!(
            classify_windows_game(
                r"C:\Program Files\DAUM\PotPlayer\PotPlayerMini64.exe",
                "Movie.mkv",
                "PotPlayer64",
                true,
                true
            ),
            None
        );
        assert_eq!(
            classify_windows_game(
                r"C:\Program Files (x86)\Steam\steam.exe",
                "Steam 商店",
                "SDL_app",
                false,
                true
            ),
            None
        );
        assert_eq!(
            classify_windows_game("5EClient.exe", "5E对战平台", "Chrome_WidgetWin_1", false, true),
            None
        );
        assert_eq!(
            classify_windows_game(
                r"D:\SteamLibrary\steamapps\common\SomeGame\CrashReporter.exe",
                "Crash Reporter",
                "",
                false,
                false
            ),
            None
        );
        assert_eq!(
            classify_windows_game(
                r"C:\Users\me\AppData\Local\Programs\Microsoft VS Code\Code.exe",
                "Capsule Reminder - Visual Studio Code",
                "Chrome_WidgetWin_1",
                false,
                true
            ),
            None
        );
        assert_eq!(
            classify_windows_game(
                r"G:\all\ai\Capsule Reminder\src-tauri\target\release\capsule-reminder.exe",
                "Capsule Reminder",
                "",
                false,
                true
            ),
            None
        );
    }

    #[test]
    fn debounce_tracker_hides_immediately_and_restores_after_grace_or_disable() {
        let mut tracker = GameHideTracker::new();
        assert_eq!(tracker.evaluate(true, None), None);
        assert!(!tracker.is_hidden());

        // 进入游戏：0 延迟立即隐藏
        assert_eq!(
            tracker.evaluate(true, Some("Counter-Strike 2".to_string())),
            Some(GameHideTransition::Hide("Counter-Strike 2".to_string()))
        );
        assert!(tracker.is_hidden());

        // 持续在游戏中不重复触发
        assert_eq!(
            tracker.evaluate(true, Some("Counter-Strike 2".to_string())),
            None
        );

        // 短暂切场 1 拍不闪烁恢复
        assert_eq!(tracker.evaluate(true, None), None);
        assert!(tracker.is_hidden());
        // 重新回到游戏清零计数
        assert_eq!(
            tracker.evaluate(true, Some("Counter-Strike 2".to_string())),
            None
        );
        assert!(tracker.is_hidden());

        // 连续 2 拍非游戏 -> 恢复显示
        assert_eq!(tracker.evaluate(true, None), None);
        assert_eq!(tracker.evaluate(true, None), Some(GameHideTransition::Show));
        assert!(!tracker.is_hidden());

        // 再次进入游戏后，若用户直接关闭开关 -> 立刻恢复显示
        assert_eq!(
            tracker.evaluate(true, Some("原神".to_string())),
            Some(GameHideTransition::Hide("原神".to_string()))
        );
        assert_eq!(
            tracker.evaluate(false, Some("原神".to_string())),
            Some(GameHideTransition::Show)
        );
        assert!(!tracker.is_hidden());
    }

    #[cfg(windows)]
    #[test]
    fn snapshot_fallback_resolves_current_process_name_without_open_process() {
        let mut cache = win_impl::ForegroundProbeCache::default();
        let resolved = cache.resolve_exe(std::process::id());
        assert!(
            resolved.to_ascii_lowercase().ends_with(".exe"),
            "expected current test exe name, got: {resolved}"
        );
    }
}
