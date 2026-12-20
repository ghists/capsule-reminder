//! 反作弊安全的 PC 游戏与全屏视频/演示自动检测与窗口自动隐藏模块（参考并致敬 KuroCat）。
//!
//! 设计原则：
//! 1. 纯只读元数据查询，绝不注入 DLL、绝不读写游戏内存、绝不挂接低级键鼠钩子：
//!    - 优先 `OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION)` + `QueryFullProcessImageNameW` 获取完整路径；
//!    - 若被 5E / Vanguard / ACE / EAC / BattlEye 等内核反作弊拦截拒绝打开句柄，自动无侵入回退到
//!      `CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS)` 按 PID 零句柄读取可执行文件名（如 `cs2.exe`）；
//!    - 结合 `SHQueryUserNotificationState`（`QUNS_RUNNING_D3D_FULL_SCREEN` / `QUNS_BUSY`）、
//!      游戏引擎窗口类名（`SDL_app` / `UnrealWindow` / `UnityWndClass` 等）及热门游戏标题识别 PC 游戏。
//! 2. 全屏视频与全屏演示自动隐藏（零误伤普通最大化窗口）：
//!    - 使用 `DwmGetWindowAttribute(DWMWA_EXTENDED_FRAME_BOUNDS)` 剔除 Win10/11 不可见阴影边框，
//!      配合 `DWMWA_CLOAKED` 过滤后台挂起/异虚拟桌面幽灵窗口，精确区分「真正全屏（覆盖整块显示器，
//!      含浏览器 HTML5 全屏视频/F11、PotPlayer/VLC/mpv/B站/爱奇艺/腾讯视频/UWP 媒体播放器/PPT 全屏放映）」
//!      与「普通最大化窗口（包括 2K/4K 屏、无任务栏副屏和自动隐藏任务栏场景）」。
//! 3. 多屏友好：
//!    - PC 游戏无论全屏还是窗口化均立即隐藏（避免掉帧与误触）；
//!    - 全屏视频/演示仅在覆盖**桌宠所在显示器**时隐藏，且在副屏回消息或暂点任务栏时通过 Z-order 扫描
//!      保持视频屏不穿帮；退出全屏或切回桌面约 1.7 秒防抖后自动无焦点恢复。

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

/// 永远不触发自动隐藏的系统桌面壳、锁屏、截屏选区、动态壁纸与本程序自身
const SYSTEM_SHELL_EXES: &[&str] = &[
    "capsule-reminder.exe",
    "explorer.exe",
    "searchhost.exe",
    "shellexperiencehost.exe",
    "startmenuexperiencehost.exe",
    "textinputhost.exe",
    "lockapp.exe",
    "dwm.exe",
    "taskmgr.exe",
    "snippingtool.exe",
    "screenclippinghost.exe",
    "wallpaper32.exe",
    "wallpaper64.exe",
    "lively.exe",
];

/// 非游戏常规应用（不当作窗口化游戏，但当其真正全屏铺满显示器——如全屏看视频/全屏演示时自动隐藏）
const NON_GAME_EXES: &[&str] = &[
    // UWP 应用宿主（Win10/11 自带媒体播放器、电影和电视等全屏视频均运行在此宿主下）
    "applicationframehost.exe",
    // 主流浏览器（普通最大化绝不隐藏；HTML5 全屏播放视频 / F11 全屏时自动隐藏）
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
    // 音视频播放器与视频/直播客户端
    "vlc.exe",
    "potplayermini64.exe",
    "potplayermini.exe",
    "mpv.exe",
    "mpc-hc64.exe",
    "mpc-be64.exe",
    "wmplayer.exe",
    "microsoft.media.player.exe",
    "video.ui.exe",
    "bilibili.exe",
    "douyin.exe",
    "qiyi.exe",
    "iqiyi.exe",
    "qyplayer.exe",
    "youkumedia.exe",
    "qqlive.exe",
    "mgtv.exe",
    "xmp.exe",
    "qqplayer.exe",
    "stellarplayer.exe",
    "kodi.exe",
    "cloudmusic.exe",
    "qqmusic.exe",
    "spotify.exe",
    // 办公 / 演示 / IDE / 终端 / 聊天 / 会议 / 远程 / 录屏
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
    // 游戏平台/对战平台启动器、游戏大厅、语音与显卡面板（普通浏览/退回大厅不隐藏；仅真全屏时隐藏）
    "steam.exe",
    "steamwebhelper.exe",
    "epicgameslauncher.exe",
    "wegame.exe",
    "tgp_daemon.exe",
    "tgp_browser.exe",
    "rail.exe",
    "rail_browser.exe",
    "5eclient.exe",
    "5earena.exe",
    "5ebox.exe",
    "5eplay.exe",
    "pwclient.exe",
    "perfectworldarena.exe",
    "faceit.exe",
    "riotclientservices.exe",
    "riotclientux.exe",
    "riotclientuxrender.exe",
    "leagueclient.exe",
    "leagueclientux.exe",
    "battle.net.exe",
    "hyp.exe",
    "hoyoplay.exe",
    "launcher.exe",
    "upc.exe",
    "eadesktop.exe",
    "gog galaxy.exe",
    "xboxpcapp.exe",
    "gamebar.exe",
    "gamebarftserver.exe",
    "kook.exe",
    "oopz.exe",
    "yy.exe",
    "heybox.exe",
    "uu.exe",
    "leigod.exe",
    "biubiu.exe",
    "qiyou.exe",
    "radeonsoftware.exe",
    "amdrsserv.exe",
    "nvcontainer.exe",
    "nvidia app.exe",
    "lghub.exe",
    "clash-verge.exe",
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
    ("deltaforce.exe", "三角洲行动"),
    ("uagame.exe", "暗区突围：无限"),
    ("crossfire.exe", "穿越火线"),
    ("crossfire_x64.exe", "穿越火线"),
    ("dnf.exe", "地下城与勇士"),
    ("rainbowsix.exe", "彩虹六号：围攻"),
    ("rainbowsix_vulkan.exe", "彩虹六号：围攻"),
    ("rainbowsix_be.exe", "彩虹六号：围攻"),
    ("fortniteclient-win64-shipping.exe", "堡垒之夜"),
    ("cod.exe", "Call of Duty"),
    ("bf2042.exe", "Battlefield 2042"),
    ("bf6.exe", "Battlefield"),
    ("bf1.exe", "Battlefield 1"),
    ("bfv.exe", "Battlefield V"),
    ("deadlock.exe", "Deadlock"),
    ("discovery.exe", "THE FINALS"),
    ("escapefromtarkov.exe", "逃离塔科夫"),
    ("worldoftanks.exe", "坦克世界"),
    ("worldofwarships64.exe", "战舰世界"),
    ("aces.exe", "战争雷霆"),
    ("marvel-win64-shipping.exe", "漫威争锋"),
    ("eternalreturn.exe", "永恒轮回"),
    // 开放世界 / 二游 / ARPG / 大型单机
    ("genshinimpact.exe", "原神"),
    ("yuanshen.exe", "原神"),
    ("starrail.exe", "崩坏：星穹铁道"),
    ("zenlesszonezero.exe", "绝区零"),
    ("honkai3rd.exe", "崩坏3"),
    ("bh3.exe", "崩坏3"),
    ("client-win64-shipping.exe", "鸣潮"),
    ("endfield.exe", "明日方舟：终末地"),
    ("yysls.exe", "燕云十六声"),
    ("wherewindsmeet.exe", "燕云十六声"),
    ("b1-win64-shipping.exe", "黑神话：悟空"),
    ("eldenring.exe", "艾尔登法环"),
    ("nightreign.exe", "艾尔登法环：黑夜君临"),
    ("sekiro.exe", "只狼"),
    ("armoredcore6.exe", "装甲核心 VI"),
    ("darksoulsiii.exe", "Dark Souls III"),
    ("kingdomcome.exe", "天国：拯救"),
    ("kingdomcome2.exe", "天国：拯救 2"),
    ("kcd2.exe", "天国：拯救 2"),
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
    "sdl_app",                    // CS2 / Source 2 / Dota 2 / 大量 SDL 游戏
    "valve001",                   // Source 1 游戏（CS:GO / L4D2 / TF2）
    "unrealwindow",               // Unreal Engine 4/5 游戏
    "unitywndclass",              // Unity 游戏（原神/星铁/鸣潮/独立游戏）
    "riotwindowclass",            // 英雄联盟
    "respawn001",                 // Apex Legends / Titanfall
    "cryengine",                  // CryEngine 游戏
    "glfw30",                     // Minecraft / OpenGL/Vulkan 独立游戏
    "grcwindow",                  // GTA V / RDR2 (RAGE Engine)
    "launchunrealuws",            // Unreal Engine 3
    "launchunrealuwindowsclient", // Unreal Engine 3/4 部分打包体
    "tankwindowclass",            // 守望先锋
    "direct3dwindowclass",        // 通用 Direct3D 全屏/游戏渲染窗
    "frostbite",                  // EA 寒霜引擎游戏
    "re_engine",                  // Capcom RE 引擎游戏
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

fn clean_display_name(exe_name: &str, window_title: &str, fallback: &str) -> String {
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
    fallback.to_string()
}

/// 窗口/显示器像素矩形（供纯函数全屏判定与单元测试使用）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RectBounds {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

/// 自动隐藏目标分类：区分 PC 游戏（跨屏均隐藏）与全屏视频/演示（仅覆盖桌宠所在屏时隐藏）
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AutoHideTarget {
    Game(String),
    FullscreenMedia(String),
}

impl AutoHideTarget {
    pub fn into_name(self) -> String {
        match self {
            Self::Game(name) | Self::FullscreenMedia(name) => name,
        }
    }
}

/// 精确判定目标窗口可视外框是否为「真正全屏」（杜绝把 2K/4K 屏、无任务栏副屏或自动隐藏任务栏上的普通最大化窗口误判为全屏）
pub fn evaluate_true_fullscreen(
    vis: RectBounds,
    mr: RectBounds,
    wk: RectBounds,
    has_caption: bool,
    has_thickframe: bool,
    is_zoomed: bool,
) -> bool {
    let mon_w = (mr.right - mr.left).max(1);
    let mon_h = (mr.bottom - mr.top).max(1);
    if mon_w < 320 || mon_h < 240 {
        return false;
    }

    // 四条可视边界必须严格覆盖整块物理显示器（容差 4px，兼容混合 DPI 舍入误差）
    let covers_full_monitor = vis.left <= mr.left + 4
        && vis.top <= mr.top + 4
        && vis.right >= mr.right - 4
        && vis.bottom >= mr.bottom - 4;
    if !covers_full_monitor {
        return false;
    }

    // 存在可见任务栏（任意一边工作区缩进 >= 16px）：
    // vis 已通过 DWMWA_EXTENDED_FRAME_BOUNDS 去除不可见阴影框，普通最大化窗口绝不会覆盖任务栏，
    // 因此四边贴满物理显示器即 100% 为真全屏（如浏览器全屏视频、PotPlayer/VLC/B站/爱奇艺/腾讯视频/PPT 放映）。
    let has_visible_taskbar = (wk.left - mr.left).abs() >= 16
        || (wk.top - mr.top).abs() >= 16
        || (mr.right - wk.right).abs() >= 16
        || (mr.bottom - wk.bottom).abs() >= 16;
    if has_visible_taskbar {
        return true;
    }

    // 无任务栏副屏或开启了「自动隐藏任务栏」：
    // 普通最大化窗口带有 WS_MAXIMIZE (is_zoomed=true) 且保留 WS_CAPTION 或 WS_THICKFRAME；
    // 浏览器/播放器/UWP/PPT 真全屏会清除 WS_MAXIMIZE（is_zoomed=false）或同时去掉标题栏与可调边框。
    !is_zoomed || (!has_caption && !has_thickframe)
}

/// 用户自定义的自动隐藏黑白名单（白名单优先级最高，黑名单次之）
#[derive(Debug, Clone, Default)]
pub struct CustomHideRules {
    pub force_exes: Vec<String>,
    pub ignore_exes: Vec<String>,
}

/// 纯函数、可单测的 Windows 窗口自动隐藏分类器（覆盖自定义黑白名单 + PC 游戏 + 浏览器/播放器/UWP 全屏视频与演示）。
#[cfg(test)]
pub fn classify_auto_hide_window(
    exe_path_or_name: &str,
    window_title: &str,
    window_class: &str,
    is_quns_busy: bool,
    is_true_fullscreen: bool,
    is_near_fullscreen: bool,
) -> Option<AutoHideTarget> {
    classify_auto_hide_window_with_rules(
        exe_path_or_name,
        window_title,
        window_class,
        false,
        is_quns_busy,
        is_true_fullscreen,
        is_near_fullscreen,
        None,
    )
}

/// 支持用户自定义强制隐藏黑名单与永不隐藏白名单的自动隐藏分类器
/// 区分 `is_d3d_fullscreen`（`QUNS_RUNNING_D3D_FULL_SCREEN`，Windows 独占 Direct3D 全屏明确信号）
/// 与 `is_quns_busy`（`QUNS_BUSY`，易残留，需叠加 `is_true_fullscreen` 防止误伤普通窗口）
pub fn classify_auto_hide_window_with_rules(
    exe_path_or_name: &str,
    window_title: &str,
    window_class: &str,
    is_d3d_fullscreen: bool,
    is_quns_busy: bool,
    is_true_fullscreen: bool,
    is_near_fullscreen: bool,
    rules: Option<&CustomHideRules>,
) -> Option<AutoHideTarget> {
    let path_lower = exe_path_or_name.trim().replace('/', "\\").to_ascii_lowercase();
    let exe_name = path_lower.rsplit('\\').next().unwrap_or("");
    let class_lower = window_class.trim().to_ascii_lowercase();
    let title_trimmed = window_title.trim();
    let title_lower = title_trimmed.to_ascii_lowercase();

    // 0) 系统桌面壳、锁屏、截屏工具、动态壁纸与本程序自身永远不隐藏
    if !exe_name.is_empty() && SYSTEM_SHELL_EXES.contains(&exe_name) {
        return None;
    }

    // 0a) 用户自定义规则优先：白名单永不隐藏 > 黑名单强制隐藏（窗口化也会隐藏）
    if !exe_name.is_empty() {
        if let Some(custom) = rules {
            if custom.ignore_exes.iter().any(|x| x == exe_name) {
                return None;
            }
            if custom.force_exes.iter().any(|x| x == exe_name) {
                return Some(AutoHideTarget::Game(clean_display_name(
                    exe_name,
                    window_title,
                    "自定义隐藏应用",
                )));
            }
        }
    }

    // 0b) 浏览器、视频播放器、办公/演示、IDE、聊天、启动器等非游戏应用：
    //     普通窗口化/普通最大化绝不误触发；进入真正全屏（如全屏看视频/PPT 放映）时自动隐藏！
    if !exe_name.is_empty() && NON_GAME_EXES.contains(&exe_name) {
        if is_true_fullscreen {
            return Some(AutoHideTarget::FullscreenMedia(clean_display_name(
                exe_name,
                window_title,
                "全屏视频",
            )));
        }
        return None;
    }

    // 1) 热门 PC 游戏精准进程名匹配（覆盖窗口化/无边框/全屏，含快照仅拿到 cs2.exe 名称的场景）
    if !exe_name.is_empty() {
        for &(known_exe, display) in KNOWN_GAME_EXES {
            if exe_name == known_exe {
                return Some(AutoHideTarget::Game(display.to_string()));
            }
        }
    }

    // 2) Java 版 Minecraft / 整合包启动器
    if (exe_name == "javaw.exe" || exe_name == "java.exe")
        && (title_lower.contains("minecraft") || title_lower.contains("我的世界"))
    {
        return Some(AutoHideTarget::Game("Minecraft".to_string()));
    }

    // 3) Unreal Engine 游戏打包体（*-Win64-Shipping.exe 等）
    if exe_name.ends_with("-win64-shipping.exe")
        || exe_name.ends_with("-wingdk-shipping.exe")
        || exe_name.ends_with("_shipping.exe")
    {
        return Some(AutoHideTarget::Game(clean_display_name(
            exe_name,
            window_title,
            "全屏游戏",
        )));
    }

    // 4) 游戏引擎专用窗口类（如 CS2 的 SDL_app、UnrealWindow、UnityWndClass、RiotWindowClass）
    let is_helper = !exe_name.is_empty()
        && NON_GAME_HELPER_WORDS.iter().any(|w| exe_name.contains(w));
    if !is_helper && !class_lower.is_empty() && GAME_WINDOW_CLASSES.contains(&class_lower.as_str()) {
        return Some(AutoHideTarget::Game(clean_display_name(
            exe_name,
            window_title,
            "全屏游戏",
        )));
    }

    // 5) 位于 Steam / Epic / WeGame / Riot / HoYoPlay / Kuro 等主流游戏库目录中的非辅助程序
    if !is_helper
        && !path_lower.is_empty()
        && GAME_LIBRARY_PATH_MARKERS.iter().any(|m| path_lower.contains(m))
    {
        return Some(AutoHideTarget::Game(clean_display_name(
            exe_name,
            window_title,
            "全屏游戏",
        )));
    }

    // 6) 若路径/进程名完全不可读（极端反作弊保护），按精确游戏窗口标题兜底
    if exe_name.is_empty() && !title_lower.is_empty() {
        for &(known_title, display) in KNOWN_GAME_TITLES {
            if title_lower == known_title {
                return Some(AutoHideTarget::Game(display.to_string()));
            }
        }
    }

    // 7) Windows 全屏通知态或未列出的全屏游戏/全屏播放器窗口：
    //    - QUNS_RUNNING_D3D_FULL_SCREEN（is_d3d_fullscreen）是 Direct3D 独占全屏专用信号，
    //      即便处于分辨率切换瞬间（如 4:3 拉伸）或反作弊拦截路径读取，也应立即识别为游戏；
    //    - QUNS_BUSY（is_quns_busy）常在退出全屏后短暂滞留，必须叠加 is_true_fullscreen 才判定，绝不误伤普通窗口。
    if !is_helper {
        if is_d3d_fullscreen || is_near_fullscreen || (is_quns_busy && is_true_fullscreen) {
            return Some(AutoHideTarget::Game(clean_display_name(
                exe_name,
                window_title,
                "全屏游戏",
            )));
        }
        if is_true_fullscreen {
            return Some(AutoHideTarget::FullscreenMedia(clean_display_name(
                exe_name,
                window_title,
                "全屏应用",
            )));
        }
    }

    None
}

/// 兼容旧签名的游戏分类封装（仅返回命中为 Game 的情况，供已有语义校验使用）
#[cfg(test)]
pub fn classify_windows_game(
    exe_path_or_name: &str,
    window_title: &str,
    window_class: &str,
    is_fullscreen_notif: bool,
    is_window_fullscreen: bool,
) -> Option<String> {
    match classify_auto_hide_window(
        exe_path_or_name,
        window_title,
        window_class,
        is_fullscreen_notif,
        is_window_fullscreen,
        is_window_fullscreen,
    ) {
        Some(AutoHideTarget::Game(name)) => Some(name),
        _ => None,
    }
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
    use super::{
        classify_auto_hide_window_with_rules, evaluate_true_fullscreen, AutoHideTarget,
        CustomHideRules, RectBounds, SYSTEM_SHELL_EXES,
    };
    use std::collections::HashMap;
    use std::time::{Duration, Instant};
    use windows_sys::Win32::Foundation::{
        BOOL, CloseHandle, HANDLE, HWND, INVALID_HANDLE_VALUE, LPARAM, RECT,
    };
    use windows_sys::Win32::Graphics::Dwm::{
        DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS,
    };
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
        EnumWindows, FindWindowExW, GetClassNameW, GetForegroundWindow, GetWindowLongW,
        GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
        IsZoomed, GWL_EXSTYLE, GWL_STYLE, WS_CAPTION, WS_EX_TOOLWINDOW, WS_THICKFRAME,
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

    /// PID -> 进程路径/文件名短时 TTL 缓存：
    /// 1. 绝不缓存空字符串（避免游戏启动瞬间或反作弊瞬时拒访导致整局无法识别）；
    /// 2. 3 秒 TTL 过期自动刷新（杜绝 Windows PID 复用把新开的游戏错认成旧浏览器或把普通应用错认成已退出游戏）。
    #[derive(Default)]
    pub struct ForegroundProbeCache {
        pid_to_exe: HashMap<u32, (String, Instant)>,
    }

    impl ForegroundProbeCache {
        const ENTRY_TTL: Duration = Duration::from_secs(3);

        pub fn resolve_exe(&mut self, pid: u32) -> String {
            self.resolve_exe_with(pid, Instant::now(), read_process_path_or_snapshot_name)
        }

        pub fn resolve_exe_with<F>(&mut self, pid: u32, now: Instant, resolver: F) -> String
        where
            F: FnOnce(u32) -> String,
        {
            if pid == 0 {
                return String::new();
            }
            if let Some((cached, cached_at)) = self.pid_to_exe.get(&pid) {
                if now.saturating_duration_since(*cached_at) < Self::ENTRY_TTL {
                    return cached.clone();
                }
            }
            if self.pid_to_exe.len() >= 128 {
                self.pid_to_exe
                    .retain(|_, (_, ts)| now.saturating_duration_since(*ts) < Self::ENTRY_TTL);
                if self.pid_to_exe.len() >= 128 {
                    self.pid_to_exe.clear();
                }
            }
            let resolved = resolver(pid);
            if !resolved.trim().is_empty() {
                self.pid_to_exe.insert(pid, (resolved.clone(), now));
            } else {
                self.pid_to_exe.remove(&pid);
            }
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
        )
    }

    /// 检查窗口是否被 DWM 隐藏（如后台挂起的 UWP 幽灵窗口或其它虚拟桌面窗口）
    fn is_window_cloaked(hwnd: HWND) -> bool {
        let mut cloaked: u32 = 0;
        let hr = unsafe {
            DwmGetWindowAttribute(
                hwnd,
                DWMWA_CLOAKED as u32,
                (&mut cloaked as *mut u32).cast(),
                std::mem::size_of::<u32>() as u32,
            )
        };
        hr == 0 && cloaked != 0
    }

    /// 读取窗口的真实可见外框（优先 DWMWA_EXTENDED_FRAME_BOUNDS 剔除不可见阴影外框，失败回退 GetWindowRect）
    fn read_visible_window_rect(hwnd: HWND) -> Option<RectBounds> {
        let mut r = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        let dwm_ok = unsafe {
            DwmGetWindowAttribute(
                hwnd,
                DWMWA_EXTENDED_FRAME_BOUNDS as u32,
                (&mut r as *mut RECT).cast(),
                std::mem::size_of::<RECT>() as u32,
            ) == 0
        };
        if dwm_ok && r.right > r.left && r.bottom > r.top {
            return Some(RectBounds {
                left: r.left,
                top: r.top,
                right: r.right,
                bottom: r.bottom,
            });
        }
        if unsafe { GetWindowRect(hwnd, &mut r) } == 0 {
            return None;
        }
        Some(RectBounds {
            left: r.left,
            top: r.top,
            right: r.right,
            bottom: r.bottom,
        })
    }

    fn read_monitor_rects(hwnd: HWND) -> Option<(RectBounds, RectBounds)> {
        unsafe {
            let hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            if hmon.is_null() {
                return None;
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
                return None;
            }
            Some((
                RectBounds {
                    left: mi.rcMonitor.left,
                    top: mi.rcMonitor.top,
                    right: mi.rcMonitor.right,
                    bottom: mi.rcMonitor.bottom,
                },
                RectBounds {
                    left: mi.rcWork.left,
                    top: mi.rcWork.top,
                    right: mi.rcWork.right,
                    bottom: mi.rcWork.bottom,
                },
            ))
        }
    }

    /// 检测窗口是否大面积覆盖所在显示器（≥ 75% 宽高，用于多屏 Z-order 扫描判定哪款应用正占据桌宠屏）
    fn window_dominates_monitor(hwnd: HWND) -> bool {
        let Some(vis) = read_visible_window_rect(hwnd) else {
            return false;
        };
        let Some((mr, _)) = read_monitor_rects(hwnd) else {
            return false;
        };
        let mon_w = (mr.right - mr.left).max(1);
        let mon_h = (mr.bottom - mr.top).max(1);
        let win_w = (vis.right - vis.left).max(0);
        let win_h = (vis.bottom - vis.top).max(0);
        win_w * 100 >= mon_w * 75 && win_h * 100 >= mon_h * 75
    }

    /// 区分「精确真全屏（浏览器/播放器/UWP/PPT 通用）」与「宽松近全屏（仅用于未知拉伸游戏）」
    fn measure_window_fullscreen(hwnd: HWND) -> (bool, bool) {
        let Some(vis) = read_visible_window_rect(hwnd) else {
            return (false, false);
        };
        let Some((mr, wk)) = read_monitor_rects(hwnd) else {
            return (false, false);
        };
        let style = unsafe { GetWindowLongW(hwnd, GWL_STYLE) as u32 };
        let has_caption = (style & WS_CAPTION) == WS_CAPTION;
        let has_thickframe = (style & WS_THICKFRAME) == WS_THICKFRAME;
        let is_zoomed = unsafe { IsZoomed(hwnd) != 0 };

        let is_true_fs =
            evaluate_true_fullscreen(vis, mr, wk, has_caption, has_thickframe, is_zoomed);

        let mon_w = (mr.right - mr.left).max(1);
        let mon_h = (mr.bottom - mr.top).max(1);
        let win_w = (vis.right - vis.left).max(0);
        let win_h = (vis.bottom - vis.top).max(0);
        let near_full = vis.left <= mr.left + 8
            && vis.top <= mr.top + 8
            && win_w * 100 >= mon_w * 96
            && win_h * 100 >= mon_h * 96
            && !has_caption;

        (is_true_fs, is_true_fs || near_full)
    }

    /// 检查窗口是否为承载桌面图标层（SHELLDLL_DefView）的真实 Windows 桌面层（Win+D 显示桌面时该层会升至游戏/视频之上）
    fn is_desktop_surface_hwnd(hwnd: HWND, cls: &str) -> bool {
        if cls != "Progman" && cls != "WorkerW" {
            return false;
        }
        const DEFVIEW_W: &[u16] = &[
            b'S' as u16, b'H' as u16, b'E' as u16, b'L' as u16, b'L' as u16, b'D' as u16,
            b'L' as u16, b'L' as u16, b'_' as u16, b'D' as u16, b'e' as u16, b'f' as u16,
            b'V' as u16, b'i' as u16, b'e' as u16, b'w' as u16, 0,
        ];
        unsafe {
            !FindWindowExW(hwnd, std::ptr::null_mut(), DEFVIEW_W.as_ptr(), std::ptr::null())
                .is_null()
        }
    }

    fn is_shell_or_own_hwnd(hwnd: HWND, cache: &mut ForegroundProbeCache, own_pid: u32) -> bool {
        if hwnd.is_null() {
            return true;
        }
        let mut pid = 0u32;
        unsafe {
            GetWindowThreadProcessId(hwnd, &mut pid);
        }
        if pid == 0 || pid == own_pid {
            return true;
        }
        let cls = read_class_name(hwnd);
        if is_shell_desktop_class(&cls) {
            return true;
        }
        let exe = cache.resolve_exe(pid);
        let lower = exe.trim().replace('/', "\\").to_ascii_lowercase();
        let name = lower.rsplit('\\').next().unwrap_or("");
        // 注意：explorer.exe 的普通文件夹窗口（CabinetWClass）属于常规前台窗口，不当作系统壳穿透
        if name == "explorer.exe" && cls.eq_ignore_ascii_case("CabinetWClass") {
            return false;
        }
        !name.is_empty() && SYSTEM_SHELL_EXES.contains(&name)
    }

    fn inspect_hwnd_target(
        hwnd: HWND,
        cache: &mut ForegroundProbeCache,
        own_pid: u32,
        is_d3d_fullscreen: bool,
        is_quns_busy: bool,
        rules: &CustomHideRules,
    ) -> Option<AutoHideTarget> {
        if hwnd.is_null() {
            return None;
        }
        unsafe {
            if IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 {
                return None;
            }
        }
        if is_window_cloaked(hwnd) {
            return None;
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
        let (is_true_fs, is_near_fs) = measure_window_fullscreen(hwnd);
        classify_auto_hide_window_with_rules(
            &exe,
            &title,
            &cls,
            is_d3d_fullscreen,
            is_quns_busy,
            is_true_fs,
            is_near_fs,
            Some(rules),
        )
    }

    struct MonitorTopScan {
        target_mon: HMONITOR,
        own_pid: u32,
        found_hwnd: HWND,
    }

    /// 查找指定显示器上处于 Z-order 最顶层的大面积可见窗口（保留置顶全屏视频/游戏窗口，过滤工具窗与幽灵窗；遇到 Win+D 升起的真实桌面层立即终止防穿透）
    unsafe extern "system" fn find_top_covering_window_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        if hwnd.is_null() {
            return 1;
        }
        let ctx = &mut *(lparam as *mut MonitorTopScan);
        if IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 || is_window_cloaked(hwnd) {
            return 1;
        }
        let cls = read_class_name(hwnd);
        // Win+D 显示桌面时，Windows 不会把无边框游戏/全屏视频设为最小化，而是把承载 SHELLDLL_DefView 的桌面层升至它们之上；
        // 扫描到达真实桌面层即说明其下方窗口已被桌面遮住，必须立刻终止扫描以免桌宠无法恢复
        if is_desktop_surface_hwnd(hwnd, &cls) {
            return 0;
        }
        let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if (ex_style & WS_EX_TOOLWINDOW) != 0 {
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
        rules: &CustomHideRules,
        own_panel_active: bool,
    ) -> Option<String> {
        let mut qstate = 0i32;
        let q_ok = unsafe { SHQueryUserNotificationState(&mut qstate) == 0 };
        let is_d3d_fs = q_ok && qstate == QUNS_RUNNING_D3D_FULL_SCREEN;
        let is_quns_busy = q_ok && qstate == QUNS_BUSY;

        let pet_mon = pet_hwnd
            .map(|raw| raw as HWND)
            .filter(|h| !h.is_null())
            .map(|h| unsafe { MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST) })
            .filter(|m| !m.is_null());

        let fg = unsafe { GetForegroundWindow() };
        let fg_is_own = if !fg.is_null() {
            let mut fg_pid = 0u32;
            unsafe {
                GetWindowThreadProcessId(fg, &mut fg_pid);
            }
            fg_pid == own_pid
        } else {
            false
        };
        // 用户正主动展开胶囊/提醒/快捷菜单查看或处理提醒时，绝不因底层窗口触发自动隐藏把面板收走
        if fg_is_own && own_panel_active {
            return None;
        }
        let fg_mon = if !fg.is_null() {
            let m = unsafe { MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST) };
            if m.is_null() {
                None
            } else {
                Some(m)
            }
        } else {
            None
        };
        let fg_is_shell_or_own = fg.is_null() || is_shell_or_own_hwnd(fg, cache, own_pid);

        // 1) 首要检测：当前前台激活窗口是否为 PC 游戏，或位于桌宠所在屏的全屏视频/全屏演示
        if !fg.is_null() && !fg_is_shell_or_own {
            if let Some(target) =
                inspect_hwnd_target(fg, cache, own_pid, is_d3d_fs, is_quns_busy, rules)
            {
                match target {
                    AutoHideTarget::Game(name) => return Some(name),
                    AutoHideTarget::FullscreenMedia(name) => {
                        if pet_mon.is_none() || fg_mon == pet_mon {
                            return Some(name);
                        }
                    }
                }
            }
        } else if fg.is_null() && is_d3d_fs {
            return Some("全屏游戏".to_string());
        }

        // 2) 桌宠所在屏 Z-order 顶部覆盖扫描：
        //    - 多屏场景：用户在副屏聊天/工作，但桌宠屏仍被全屏视频或游戏铺满 -> 继续隐藏不穿帮；
        //    - 单屏场景：全屏看视频期间短暂点任务栏调音量/出现系统浮层 -> 继续保持隐藏不闪烁；
        //    - Win+D 场景：扫描撞到升起的 SHELLDLL_DefView 桌面层即停，确保切桌面立刻恢复桌宠。
        if let Some(target_mon) = pet_mon {
            if fg_mon != Some(target_mon) || fg_is_shell_or_own {
                let mut scan = MonitorTopScan {
                    target_mon,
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
                    if let Some(target) =
                        inspect_hwnd_target(scan.found_hwnd, cache, own_pid, false, false, rules)
                    {
                        return Some(target.into_name());
                    }
                }
            }
        }

        None
    }
}

/// 前台窗口切换 / 最小化事件唤醒器（SetWinEventHook 进程外钩子，零注入、反作弊安全）。
/// 退出游戏 / Alt+Tab / 最小化时立即唤醒哨兵重新评估，而不必等待下一个轮询周期。
#[cfg(windows)]
mod fg_events {
    use std::sync::{Arc, OnceLock};
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::Accessibility::{SetWinEventHook, HWINEVENTHOOK};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, GetMessageW, TranslateMessage, EVENT_SYSTEM_FOREGROUND,
        EVENT_SYSTEM_MINIMIZEEND, EVENT_SYSTEM_MINIMIZESTART, MSG, WINEVENT_OUTOFCONTEXT,
        WINEVENT_SKIPOWNPROCESS,
    };

    static WAKE: OnceLock<Arc<tokio::sync::Notify>> = OnceLock::new();

    unsafe extern "system" fn on_win_event(
        _hook: HWINEVENTHOOK,
        _event: u32,
        _hwnd: HWND,
        _id_object: i32,
        _id_child: i32,
        _thread: u32,
        _time: u32,
    ) {
        if let Some(n) = WAKE.get() {
            n.notify_one();
        }
    }

    /// 获取（首次调用时启动钩子线程）前台变化唤醒信号
    pub fn wake_signal() -> Arc<tokio::sync::Notify> {
        let mut started = false;
        let notify = WAKE
            .get_or_init(|| {
                started = true;
                Arc::new(tokio::sync::Notify::new())
            })
            .clone();
        if started {
            let _ = std::thread::Builder::new()
                .name("capsule-fg-hook".into())
                .spawn(|| unsafe {
                    let flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
                    let h1 = SetWinEventHook(
                        EVENT_SYSTEM_FOREGROUND,
                        EVENT_SYSTEM_FOREGROUND,
                        std::ptr::null_mut(),
                        Some(on_win_event),
                        0,
                        0,
                        flags,
                    );
                    let h2 = SetWinEventHook(
                        EVENT_SYSTEM_MINIMIZESTART,
                        EVENT_SYSTEM_MINIMIZEEND,
                        std::ptr::null_mut(),
                        Some(on_win_event),
                        0,
                        0,
                        flags,
                    );
                    if h1.is_null() && h2.is_null() {
                        eprintln!("[game_detect] 前台事件钩子注册失败，退回纯轮询");
                        return;
                    }
                    let mut msg: MSG = std::mem::zeroed();
                    while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                        TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                });
        }
        notify
    }
}

/// 哨兵轮询间隔：已隐藏时高频复查以便第一时间恢复（看视频时键鼠空闲也不降频），未隐藏时空闲降频省电
pub fn compute_hide_monitor_sleep_ms(currently_hidden: bool, idle_ms: u64) -> u64 {
    if currently_hidden {
        350
    } else if idle_ms >= 5 * 60 * 1000 {
        1800
    } else {
        850
    }
}

/// 启动极轻量 PC 游戏前台哨兵线程（前台事件即时唤醒 + 自适应轮询，反作弊安全，支持内核反作弊进程名快照与多屏防穿帮）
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
        let fg_wake = fg_events::wake_signal();

        loop {
            let (feature_enabled, custom_rules) = {
                let state = app.state::<AppState>();
                state
                    .config
                    .read()
                    .map(|c| {
                        (
                            c.ui.hide_in_game,
                            CustomHideRules {
                                force_exes: c.ui.hide_force_exes.clone(),
                                ignore_exes: c.ui.hide_ignore_exes.clone(),
                            },
                        )
                    })
                    .unwrap_or_else(|_| (true, CustomHideRules::default()))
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
            let own_panel_active = {
                let state = app.state::<AppState>();
                let mode_active = state
                    .window_mode
                    .read()
                    .map(|m| matches!(m.as_str(), "expand" | "countdown" | "alert"))
                    .unwrap_or(false);
                mode_active || state.pet_menu_visible.load(Ordering::Acquire)
            };
            let detected = win_impl::detect_active_game(
                &mut probe_cache,
                own_pid,
                pet_hwnd,
                &custom_rules,
                own_panel_active,
            );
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

            let idle_ms = crate::sensors::ocr::get_input_idle_ms();
            let sleep_ms = compute_hide_monitor_sleep_ms(tracker.is_hidden(), idle_ms as u64);
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_millis(sleep_ms)) => {}
                _ = fg_wake.notified() => {
                    // 稍等窗口切换动画 / 全屏退出重绘完成再评估，并合并连续事件
                    tokio::time::sleep(Duration::from_millis(140)).await;
                }
            }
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
                true
            ),
            Some("Retro Pixel Quest".to_string())
        );
        // 仅有全屏通知态（可能为残留）但窗口并未铺满屏幕：不再误判为游戏
        assert_eq!(
            classify_windows_game(
                r"D:\Retro\UnknownGame.exe",
                "Retro Pixel Quest",
                "",
                true,
                false
            ),
            None
        );
        assert_eq!(classify_windows_game("", "Desktop", "", false, false), None);
    }

    #[test]
    fn hides_fullscreen_video_players_and_browsers_without_false_positive_on_maximized() {
        // 浏览器全屏播放视频（Chrome / Edge / Firefox）：真全屏时返回 FullscreenMedia
        assert_eq!(
            classify_auto_hide_window(
                r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
                "哔哩哔哩 - 全屏播放",
                "Chrome_WidgetWin_1",
                false,
                true,
                true
            ),
            Some(AutoHideTarget::FullscreenMedia("哔哩哔哩 - 全屏播放".to_string()))
        );
        // 普通最大化浏览网页（is_true_fullscreen=false）：绝不隐藏！
        assert_eq!(
            classify_auto_hide_window(
                r"C:\Program Files\Google\Chrome\Application\chrome.exe",
                "哔哩哔哩 (゜-゜)つロ 干杯~-bilibili - Google Chrome",
                "Chrome_WidgetWin_1",
                false,
                false,
                true
            ),
            None
        );
        // PotPlayer / VLC / B站桌面端 / UWP 媒体播放器全屏播放视频：立即隐藏
        assert_eq!(
            classify_auto_hide_window(
                r"C:\Program Files\DAUM\PotPlayer\PotPlayerMini64.exe",
                "Movie.mkv",
                "PotPlayer64",
                false,
                true,
                true
            ),
            Some(AutoHideTarget::FullscreenMedia("Movie.mkv".to_string()))
        );
        assert_eq!(
            classify_auto_hide_window(
                r"C:\Windows\System32\ApplicationFrameHost.exe",
                "媒体播放器",
                "ApplicationFrameWindow",
                false,
                true,
                true
            ),
            Some(AutoHideTarget::FullscreenMedia("媒体播放器".to_string()))
        );
        assert_eq!(
            classify_auto_hide_window(
                r"C:\Program Files\Bilibili\bilibili.exe",
                "哔哩哔哩",
                "Chrome_WidgetWin_1",
                false,
                true,
                true
            ),
            Some(AutoHideTarget::FullscreenMedia("哔哩哔哩".to_string()))
        );
        // 非全屏的 PotPlayer / Steam 商店 / 5E 启动器 / VS Code / 本程序：绝不隐藏
        assert_eq!(
            classify_auto_hide_window(
                r"C:\Program Files\DAUM\PotPlayer\PotPlayerMini64.exe",
                "Movie.mkv",
                "PotPlayer64",
                false,
                false,
                false
            ),
            None
        );
        assert_eq!(
            classify_auto_hide_window(
                r"C:\Program Files (x86)\Steam\steam.exe",
                "Steam 商店",
                "SDL_app",
                false,
                false,
                false
            ),
            None
        );
        assert_eq!(
            classify_auto_hide_window("5EClient.exe", "5E对战平台", "Chrome_WidgetWin_1", false, false, false),
            None
        );
        assert_eq!(
            classify_auto_hide_window(
                r"C:\Users\me\AppData\Local\Programs\Microsoft VS Code\Code.exe",
                "Capsule Reminder - Visual Studio Code",
                "Chrome_WidgetWin_1",
                false,
                false,
                false
            ),
            None
        );
        // 系统桌面壳、动态壁纸与本程序自身：即使全屏尺寸也绝不隐藏
        assert_eq!(
            classify_auto_hide_window(
                r"G:\all\ai\Capsule Reminder\src-tauri\target\release\capsule-reminder.exe",
                "Capsule Reminder",
                "",
                false,
                true,
                true
            ),
            None
        );
        assert_eq!(
            classify_auto_hide_window(
                r"C:\Program Files (x86)\Steam\steamapps\common\wallpaper_engine\wallpaper64.exe",
                "Wallpaper",
                "",
                false,
                true,
                true
            ),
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
    }

    #[test]
    fn evaluates_true_fullscreen_geometry_accurately_across_taskbar_modes() {
        let mon_4k = RectBounds { left: 0, top: 0, right: 3840, bottom: 2160 };
        let wk_4k = RectBounds { left: 0, top: 0, right: 3840, bottom: 2100 };
        // 1) 4K 屏普通最大化浏览器（高占比 97.2%，但在任务栏上方）：绝非全屏！
        assert!(!evaluate_true_fullscreen(wk_4k, mon_4k, wk_4k, true, true, true));
        // 2) 4K 屏浏览器/播放器真全屏（盖住任务栏）：确认全屏！
        assert!(evaluate_true_fullscreen(mon_4k, mon_4k, wk_4k, false, false, false));
        // 3) 4K 屏某些播放器全屏盖住任务栏但保留 WS_CAPTION：依然确认全屏！
        assert!(evaluate_true_fullscreen(mon_4k, mon_4k, wk_4k, true, true, true));

        let mon_1080 = RectBounds { left: 1920, top: 0, right: 3840, bottom: 1080 };
        // 4) 无任务栏副屏（rcWork == rcMonitor）普通最大化浏览器：is_zoomed=true 且带边框 -> 绝非全屏！
        assert!(!evaluate_true_fullscreen(mon_1080, mon_1080, mon_1080, true, true, true));
        // 5) 无任务栏副屏浏览器全屏看视频 / F11：is_zoomed=false -> 确认全屏！
        assert!(evaluate_true_fullscreen(mon_1080, mon_1080, mon_1080, false, false, false));
        // 6) 自动隐藏任务栏（底部仅差 2px）普通最大化窗口 -> 绝非全屏！
        let wk_autohide = RectBounds { left: 1920, top: 0, right: 3840, bottom: 1078 };
        assert!(!evaluate_true_fullscreen(mon_1080, mon_1080, wk_autohide, true, true, true));
        // 7) 自动隐藏任务栏下的 UWP 媒体播放器真全屏（is_zoomed=false）-> 确认全屏！
        assert!(evaluate_true_fullscreen(mon_1080, mon_1080, wk_autohide, true, true, false));
    }

    #[test]
    fn custom_hide_whitelist_and_blacklist_override_builtin_rules() {
        let rules = CustomHideRules {
            force_exes: vec!["indie_niche.exe".to_string()],
            ignore_exes: vec!["msedge.exe".to_string(), "cs2.exe".to_string()],
        };
        // 自定义白名单优先级最高：即使浏览器全屏或内置游戏也不隐藏
        assert_eq!(
            classify_auto_hide_window_with_rules(
                r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
                "全屏视频",
                "Chrome_WidgetWin_1",
                false,
                false,
                true,
                true,
                Some(&rules)
            ),
            None
        );
        assert_eq!(
            classify_auto_hide_window_with_rules(
                "cs2.exe",
                "Counter-Strike 2",
                "SDL_app",
                true,
                false,
                true,
                true,
                Some(&rules)
            ),
            None
        );
        // 自定义黑名单：小众窗口化程序也能强制触发自动隐藏
        assert_eq!(
            classify_auto_hide_window_with_rules(
                r"D:\Games\IndieNiche\indie_niche.exe",
                "小众窗口化游戏",
                "",
                false,
                false,
                false,
                false,
                Some(&rules)
            ),
            Some(AutoHideTarget::Game("小众窗口化游戏".to_string()))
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
    fn lingering_quns_busy_never_hides_normal_windows_and_hidden_state_polls_fast() {
        // 退出游戏后 QUNS_BUSY 残留：普通非全屏浏览器/IDE 不得再被判定为游戏
        assert_eq!(
            classify_auto_hide_window(
                r"C:\Program Files\Google\Chrome\Application\chrome.exe",
                "新标签页 - Google Chrome",
                "Chrome_WidgetWin_1",
                true,
                false,
                false
            ),
            None
        );
        assert_eq!(
            classify_auto_hide_window(r"D:\Tools\notes.exe", "我的笔记", "NotesWnd", true, false, false),
            None
        );
        // 真正铺满屏幕的未知全屏程序在通知态下仍然隐藏
        assert!(classify_auto_hide_window(
            r"D:\Tools\notes.exe",
            "我的笔记",
            "NotesWnd",
            true,
            true,
            false
        )
        .is_some());

        // 隐藏期间即使长时间无键鼠输入（看视频）也保持 350ms 高频复查，保证退出后第一时间恢复
        assert_eq!(compute_hide_monitor_sleep_ms(true, 30 * 60 * 1000), 350);
        assert_eq!(compute_hide_monitor_sleep_ms(false, 1_000), 850);
        assert_eq!(compute_hide_monitor_sleep_ms(false, 6 * 60 * 1000), 1800);
    }

    #[test]
    fn d3d_exclusive_fullscreen_hides_even_mid_resolution_switch_and_game_lobbies_never_stick() {
        // 未知独占 Direct3D 全屏游戏（如 4:3 拉伸切换瞬间边界未对齐）凭借 QUNS_RUNNING_D3D_FULL_SCREEN 仍应立即隐藏
        assert_eq!(
            classify_auto_hide_window_with_rules(
                r"D:\Games\UnlistedD3D\my_shooter.exe",
                "My Shooter",
                "CustomWnd",
                true,
                false,
                false,
                false,
                None
            ),
            Some(AutoHideTarget::Game("My Shooter".to_string()))
        );
        // 退出英雄联盟对局回到 Riot Games 目录下的 LeagueClientUx.exe 大厅：绝不误判为游戏导致桌宠不恢复
        assert_eq!(
            classify_auto_hide_window_with_rules(
                r"C:\Riot Games\League of Legends\LeagueClientUx.exe",
                "League of Legends",
                "RCLIENT",
                false,
                false,
                false,
                false,
                None
            ),
            None
        );
        // 即使短暂残留 D3D 全屏状态，切回 Chrome 或 AMD Radeon 面板也不会误隐藏
        assert_eq!(
            classify_auto_hide_window_with_rules(
                r"C:\Program Files\Google\Chrome\Application\chrome.exe",
                "Google Chrome",
                "Chrome_WidgetWin_1",
                true,
                false,
                false,
                false,
                None
            ),
            None
        );
        assert_eq!(
            classify_auto_hide_window_with_rules(
                r"C:\Program Files\AMD\CNext\CNext\RadeonSoftware.exe",
                "AMD Software: Adrenalin Edition",
                "",
                true,
                false,
                false,
                false,
                None
            ),
            None
        );
    }

    #[cfg(windows)]
    #[test]
    fn probe_cache_never_caches_empty_and_expires_after_ttl_against_pid_reuse() {
        use std::time::Instant;
        let mut cache = win_impl::ForegroundProbeCache::default();
        let t0 = Instant::now();

        // 首次解析失败返回空串不得被缓存，下一拍必须重新探测并拿到真实进程名
        assert_eq!(cache.resolve_exe_with(4242, t0, |_| String::new()), "");
        assert_eq!(
            cache.resolve_exe_with(4242, t0 + Duration::from_millis(200), |_| "cs2.exe".to_string()),
            "cs2.exe"
        );
        // TTL 内命中缓存
        assert_eq!(
            cache.resolve_exe_with(4242, t0 + Duration::from_secs(1), |_| "should_not_run.exe".to_string()),
            "cs2.exe"
        );
        // 超过 3 秒 TTL 后，即使 Windows 将 PID 4242 复用于普通浏览器，也能立刻刷新避免永久隐藏
        assert_eq!(
            cache.resolve_exe_with(4242, t0 + Duration::from_secs(4), |_| "chrome.exe".to_string()),
            "chrome.exe"
        );
    }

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
