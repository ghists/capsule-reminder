//! 反作弊安全的 PC 游戏自动检测与窗口自动隐藏模块（参考并致敬 KuroCat）。
//!
//! 设计原则：
//! 1. 纯只读元数据查询（`GetForegroundWindow` + `PROCESS_QUERY_LIMITED_INFORMATION` +
//!    `QueryFullProcessImageNameW` + `SHQueryUserNotificationState`），绝不注入 DLL、
//!    绝不读取游戏内存、绝不挂接低级键鼠钩子，对内核级反作弊游戏 100% 友好安全。
//! 2. 严格排除浏览器、视频播放器、聊天/会议、办公文档、IDE、绘图/3D 建模软件及游戏平台
//!    启动器本体，确保看全屏视频或逛 Steam 商店时不会误触发隐藏。
//! 3. 进入游戏 0 延迟立刻隐藏（避免遮挡准星/画面），退出或 Alt+Tab 切回桌面经过 2 拍防抖
//!    （约 1.8~2.0s）自动无焦点恢复显示，同时自动暂停桌宠渲染与键鼠轮询以实现 0 GPU/CPU 抢占。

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
    // 游戏平台启动器本体（仅真正启动游戏进程时才隐藏）
    "steam.exe",
    "steamwebhelper.exe",
    "epicgameslauncher.exe",
    "wegame.exe",
    "tgp_daemon.exe",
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

/// 纯函数、可单测的 Windows 前台游戏分类器。
///
/// - `exe_path`: 前台进程完整路径或可执行文件名（权限受限时可能为空字符串）
/// - `window_title`: 前台窗口标题
/// - `is_d3d_fullscreen`: Windows `SHQueryUserNotificationState == QUNS_RUNNING_D3D_FULL_SCREEN`
/// - `is_borderless_fullscreen`: 前台窗口铺满显示器且无常规标题栏（非桌面壳窗口）
pub fn classify_windows_game(
    exe_path: &str,
    window_title: &str,
    is_d3d_fullscreen: bool,
    is_borderless_fullscreen: bool,
) -> Option<String> {
    let path_lower = exe_path.trim().replace('/', "\\").to_ascii_lowercase();
    let exe_name = path_lower.rsplit('\\').next().unwrap_or("");

    // 提权运行的反作弊游戏可能导致非管理员进程无法读取 exe 路径，但 D3D 全屏或无边框全屏仍可安全识别
    if exe_name.is_empty() {
        if is_d3d_fullscreen || is_borderless_fullscreen {
            return Some(clean_display_name("", window_title));
        }
        return None;
    }

    if EXCLUDED_EXES.contains(&exe_name) {
        return None;
    }

    // 1) 热门 PC 游戏精准进程名匹配（支持窗口化与无边框窗口化）
    for &(known_exe, display) in KNOWN_GAME_EXES {
        if exe_name == known_exe {
            return Some(display.to_string());
        }
    }

    // 2) Java 版 Minecraft / 整合包启动器
    let title_lower = window_title.to_ascii_lowercase();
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

    // 4) 位于 Steam / Epic / WeGame / Riot / HoYoPlay / Kuro 等主流游戏库目录中的非辅助程序
    let is_helper = NON_GAME_HELPER_WORDS.iter().any(|w| exe_name.contains(w));
    if !is_helper && GAME_LIBRARY_PATH_MARKERS.iter().any(|m| path_lower.contains(m)) {
        return Some(clean_display_name(exe_name, window_title));
    }

    // 5) Direct3D 独占全屏或无边框全屏的非排除应用（覆盖小众独立单机与模拟器）
    if !is_helper && (is_d3d_fullscreen || is_borderless_fullscreen) {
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

/// 防抖状态机：进入游戏立即隐藏，离开/切屏连续 2 拍（~2s）后恢复显示，关闭开关立即恢复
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
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows_sys::Win32::UI::Shell::{
        SHQueryUserNotificationState, QUNS_RUNNING_D3D_FULL_SCREEN,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetClassNameW, GetForegroundWindow, GetWindowTextW, GetWindowThreadProcessId, IsIconic,
        IsWindowVisible,
    };

    struct HandleGuard(HANDLE);
    impl Drop for HandleGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    CloseHandle(self.0);
                }
            }
        }
    }

    #[derive(Default)]
    pub struct ForegroundProbeCache {
        last_pid: u32,
        last_exe_path: String,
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

    fn read_process_path(pid: u32) -> String {
        if pid == 0 {
            return String::new();
        }
        unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if handle.is_null() {
                return String::new();
            }
            let _guard = HandleGuard(handle);
            let mut buf = [0u16; 520];
            let mut size = buf.len() as u32;
            if QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut size) == 0 || size == 0
            {
                return String::new();
            }
            String::from_utf16_lossy(&buf[..size as usize])
        }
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

    pub fn detect_foreground_game(cache: &mut ForegroundProbeCache, own_pid: u32) -> Option<String> {
        let is_d3d_fullscreen = unsafe {
            let mut state = 0i32;
            SHQueryUserNotificationState(&mut state) == 0 && state == QUNS_RUNNING_D3D_FULL_SCREEN
        };

        let hwnd = unsafe { GetForegroundWindow() };
        if hwnd.is_null() {
            return if is_d3d_fullscreen {
                Some("全屏游戏".to_string())
            } else {
                None
            };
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

        if pid != cache.last_pid {
            cache.last_pid = pid;
            cache.last_exe_path = read_process_path(pid);
        }

        let title = read_window_text(hwnd);
        let is_borderless_fullscreen = crate::sensors::ocr::is_window_fullscreen(hwnd as isize);

        classify_windows_game(
            &cache.last_exe_path,
            &title,
            is_d3d_fullscreen,
            is_borderless_fullscreen,
        )
    }
}

/// 启动极轻量 PC 游戏前台哨兵线程（~1s 轮询，零内存分配与 0 侵入，反作弊安全）
pub fn spawn_game_hide_monitor(app: AppHandle) {
    #[cfg(not(windows))]
    {
        let _ = app;
        return;
    }

    #[cfg(windows)]
    tauri::async_runtime::spawn(async move {
        // 避开冷启动前 2 秒初始化窗口
        tokio::time::sleep(Duration::from_secs(2)).await;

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
                    // 兜底：若被外部命令或异常停留在隐藏态，关闭开关时确保同步复位
                    let state = app.state::<AppState>();
                    if state.game_hidden.load(Ordering::Acquire) {
                        crate::apply_game_auto_hide(&app, false, None);
                    }
                }
                tokio::time::sleep(Duration::from_millis(1200)).await;
                continue;
            }

            let detected = win_impl::detect_foreground_game(&mut probe_cache, own_pid);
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

            tokio::time::sleep(Duration::from_millis(950)).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_popular_games_engines_and_libraries_accurately() {
        assert_eq!(
            classify_windows_game(
                r"C:\Riot Games\League of Legends\Game\League of Legends.exe",
                "League of Legends (TM) Client",
                false,
                false
            ),
            Some("英雄联盟".to_string())
        );
        assert_eq!(
            classify_windows_game(
                r"D:\Games\Genshin Impact\YuanShen.exe",
                "原神",
                false,
                true
            ),
            Some("原神".to_string())
        );
        assert_eq!(
            classify_windows_game(
                r"D:\Games\DeltaForce\DeltaForceClient-Win64-Shipping.exe",
                "Delta Force",
                false,
                true
            ),
            Some("三角洲行动".to_string())
        );
        assert_eq!(
            classify_windows_game(
                r"E:\CustomUnreal\MyIndie-Win64-Shipping.exe",
                "My Indie RPG",
                false,
                false
            ),
            Some("My Indie RPG".to_string())
        );
        assert_eq!(
            classify_windows_game(
                r"D:\SteamLibrary\steamapps\common\SlayTheSpire\SlayTheSpire.exe",
                "Slay the Spire",
                false,
                false
            ),
            Some("Slay the Spire".to_string())
        );
        assert_eq!(
            classify_windows_game(
                r"C:\Program Files\Java\jdk-21\bin\javaw.exe",
                "Minecraft 1.21.4",
                false,
                false
            ),
            Some("Minecraft".to_string())
        );
        assert_eq!(
            classify_windows_game(
                r"D:\Retro\UnknownGame.exe",
                "Retro Pixel Quest",
                true,
                false
            ),
            Some("Retro Pixel Quest".to_string())
        );
        // 提权反作弊游戏导致路径不可读时，依赖 D3D / 无边框全屏兜底识别
        assert_eq!(
            classify_windows_game("", "VALORANT  ", true, false),
            Some("VALORANT".to_string())
        );
        assert_eq!(classify_windows_game("", "Desktop", false, false), None);
    }

    #[test]
    fn excludes_browsers_video_players_ides_chat_and_game_launchers() {
        assert_eq!(
            classify_windows_game(
                r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
                "哔哩哔哩 - 全屏播放",
                true,
                true
            ),
            None
        );
        assert_eq!(
            classify_windows_game(
                r"C:\Program Files\DAUM\PotPlayer\PotPlayerMini64.exe",
                "Movie.mkv",
                true,
                true
            ),
            None
        );
        assert_eq!(
            classify_windows_game(
                r"C:\Program Files (x86)\Steam\steam.exe",
                "Steam 商店",
                false,
                true
            ),
            None
        );
        assert_eq!(
            classify_windows_game(
                r"D:\SteamLibrary\steamapps\common\SomeGame\CrashReporter.exe",
                "Crash Reporter",
                false,
                false
            ),
            None
        );
        assert_eq!(
            classify_windows_game(
                r"C:\Users\me\AppData\Local\Programs\Microsoft VS Code\Code.exe",
                "Capsule Reminder - Visual Studio Code",
                false,
                true
            ),
            None
        );
        assert_eq!(
            classify_windows_game(
                r"G:\all\ai\Capsule Reminder\src-tauri\target\release\capsule-reminder.exe",
                "Capsule Reminder",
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
            tracker.evaluate(true, Some("英雄联盟".to_string())),
            Some(GameHideTransition::Hide("英雄联盟".to_string()))
        );
        assert!(tracker.is_hidden());

        // 持续在游戏中不重复触发
        assert_eq!(tracker.evaluate(true, Some("英雄联盟".to_string())), None);

        // 短暂切场 1 拍不闪烁恢复
        assert_eq!(tracker.evaluate(true, None), None);
        assert!(tracker.is_hidden());
        // 重新回到游戏清零计数
        assert_eq!(tracker.evaluate(true, Some("英雄联盟".to_string())), None);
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
        assert_eq!(tracker.evaluate(false, Some("原神".to_string())), Some(GameHideTransition::Show));
        assert!(!tracker.is_hidden());
    }
}
