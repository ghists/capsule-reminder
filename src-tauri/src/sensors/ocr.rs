use crate::models::{OcrStatusInfo, OpenWindowItem};

/// 前台应用窗口轻量元数据（不含像素缓冲）
#[derive(Debug, Clone)]
pub struct ForegroundWindowInfo {
    pub hwnd: isize,
    pub process_name: String,
    pub title: String,
    pub process_path: Option<String>,
}

/// 内存中抓取并缩略图化的帧数据（函数返回或 drop 后立即释放）
#[derive(Debug, Clone)]
pub struct CapturedFrame {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
    pub dhash: u64,
}

/// 计算 64-bit 差异感知哈希（dHash，9x8 灰度采样网格比较左右像素亮度）
pub fn compute_dhash_bgra(width: u32, height: u32, bgra: &[u8]) -> u64 {
    if width < 9 || height < 8 || bgra.len() < (width as usize * height as usize * 4) {
        return 0;
    }

    let w = width as usize;
    let h = height as usize;
    let mut hash = 0u64;
    let mut bit = 0u32;

    for row in 0..8usize {
        let y = (row * h + h / 2) / 8;
        let mut prev_luma = 0u32;
        for col in 0..9usize {
            let x = (col * w + w / 2) / 9;
            let idx = (y * w + x) * 4;
            let b = u32::from(bgra[idx]);
            let g = u32::from(bgra[idx + 1]);
            let r = u32::from(bgra[idx + 2]);
            // BT.601 近似灰度亮度
            let luma = (29 * b + 150 * g + 77 * r) >> 8;
            if col > 0 {
                if luma > prev_luma {
                    hash |= 1u64 << bit;
                }
                bit += 1;
            }
            prev_luma = luma;
        }
    }

    hash
}

/// 计算两个 dHash 指纹之间的汉明距离
pub fn hamming_distance(a: u64, b: u64) -> u32 {
    (a ^ b).count_ones()
}

/// 判断进程名是否属于常见桌面浏览器（命中弱意图后才触发地址栏 URL 提取）
pub fn is_browser_process(process_name: &str) -> bool {
    matches!(
        process_name.trim().to_ascii_lowercase().as_str(),
        "msedge.exe"
            | "chrome.exe"
            | "firefox.exe"
            | "brave.exe"
            | "arc.exe"
            | "vivaldi.exe"
            | "opera.exe"
            | "360chrome.exe"
            | "qqbrowser.exe"
    )
}

/// 判断进程名是否属于常见桌面聊天软件（截屏时自动裁掉左侧会话列表栏）
pub fn is_chat_process(process_name: &str) -> bool {
    matches!(
        process_name.trim().to_ascii_lowercase().as_str(),
        "qq.exe"
            | "qqnt.exe"
            | "tim.exe"
            | "wechat.exe"
            | "weixin.exe"
            | "dingtalk.exe"
            | "feishu.exe"
            | "lark.exe"
            | "wxwork.exe"
            | "telegram.exe"
            | "discord.exe"
    )
}

/// 裁掉 BGRA 图像左侧及顶部指定比例区域（剔除聊天软件会话栏或浏览器标签/地址栏）
pub fn crop_bgra_margins(
    width: u32,
    height: u32,
    bgra: &[u8],
    left_ratio: f32,
    top_ratio: f32,
) -> (u32, u32, Vec<u8>) {
    let expected_len = (width as usize).saturating_mul(height as usize).saturating_mul(4);
    if width < 32 || height == 0 || bgra.len() < expected_len {
        return (width, height, bgra.to_vec());
    }
    let clamped_left = if left_ratio.is_finite() {
        left_ratio.clamp(0.0, 0.5)
    } else {
        0.0
    };
    let clamped_top = if top_ratio.is_finite() {
        top_ratio.clamp(0.0, 0.38)
    } else {
        0.0
    };
    if clamped_left <= 0.001 && clamped_top <= 0.001 {
        return (width, height, bgra.to_vec());
    }
    let drop_cols = if clamped_left > 0.001 {
        ((width as f32) * clamped_left).floor() as u32
    } else {
        0
    };
    let drop_rows = if clamped_top > 0.001 {
        ((height as f32) * clamped_top).floor() as u32
    } else {
        0
    };
    let new_w = width.saturating_sub(drop_cols);
    let new_h = height.saturating_sub(drop_rows);
    if (drop_cols > 0 && new_w < 16) || (drop_rows > 0 && new_h < 16) || new_w == 0 || new_h == 0 {
        return (width, height, bgra.to_vec());
    }
    let row_stride = (width as usize) * 4;
    let skip_bytes = (drop_cols as usize) * 4;
    let keep_bytes = (new_w as usize) * 4;
    let mut out = Vec::with_capacity(keep_bytes.saturating_mul(new_h as usize));
    for y in (drop_rows as usize)..(height as usize) {
        let row_start = y * row_stride + skip_bytes;
        out.extend_from_slice(&bgra[row_start..(row_start + keep_bytes)]);
    }
    (new_w, new_h, out)
}

/// 裁掉 BGRA 图像左侧指定比例区域（用于剔除聊天软件左侧会话栏，减少跨会话噪音并提速 OCR）
#[cfg(test)]
pub fn crop_bgra_left(
    width: u32,
    height: u32,
    bgra: &[u8],
    left_ratio: f32,
) -> (u32, u32, Vec<u8>) {
    crop_bgra_margins(width, height, bgra, left_ratio, 0.0)
}

/// WinRT OCR 单词坐标框，用于按水平间距拆分多栏混排行
#[derive(Debug, Clone)]
pub struct OcrWordBox {
    pub text: String,
    pub x: f32,
    pub width: f32,
    pub height: f32,
}

/// 同一物理行内若相邻词水平间隙过大（跨左右分栏），拆分为独立逻辑行
pub fn split_ocr_line_words_into_segments(words: &[OcrWordBox]) -> Vec<String> {
    let mut sorted: Vec<&OcrWordBox> = words
        .iter()
        .filter(|w| !w.text.trim().is_empty())
        .collect();
    if sorted.is_empty() {
        return Vec::new();
    }
    sorted.sort_by(|a, b| a.x.total_cmp(&b.x));

    let mut segments = Vec::new();
    let mut cur_parts: Vec<&str> = Vec::new();
    let mut prev_right = sorted[0].x + sorted[0].width.max(0.0);
    let mut prev_h = sorted[0].height.max(8.0);
    cur_parts.push(sorted[0].text.trim());

    for w in sorted.into_iter().skip(1) {
        let gap = w.x - prev_right;
        let ref_h = prev_h.max(w.height).max(8.0);
        // 水平空白超过 3.2 倍字高且超过 48px 视为左右分栏断点
        if gap > ref_h * 3.2 && gap > 48.0 {
            let joined = cur_parts.join(" ").trim().to_string();
            if !joined.is_empty() {
                segments.push(joined);
            }
            cur_parts.clear();
        }
        cur_parts.push(w.text.trim());
        prev_right = prev_right.max(w.x + w.width.max(0.0));
        prev_h = w.height.max(8.0);
    }

    if !cur_parts.is_empty() {
        let joined = cur_parts.join(" ").trim().to_string();
        if !joined.is_empty() {
            segments.push(joined);
        }
    }
    segments
}

fn is_cjk_char(c: char) -> bool {
    matches!(
        c as u32,
        0x4E00..=0x9FFF
            | 0x3400..=0x4DBF
            | 0xF900..=0xFAFF
            | 0x3000..=0x303F
            | 0xFF00..=0xFFEF
    )
}

/// 清洗 WinRT OCR 在中文词句之间偶发插入的多余单空格，保留英文单词空格
pub fn clean_ocr_line(line: &str) -> String {
    let chars: Vec<char> = line.trim().chars().collect();
    if chars.is_empty() {
        return String::new();
    }

    let mut out = String::with_capacity(line.len());
    for i in 0..chars.len() {
        let ch = chars[i];
        if ch == ' ' {
            let prev_cjk = i > 0 && is_cjk_char(chars[i - 1]);
            let next_cjk = i + 1 < chars.len() && is_cjk_char(chars[i + 1]);
            // 仅剔除两侧至少一侧紧邻中文/全角标点且非列表分隔的多余空格
            if prev_cjk && next_cjk {
                continue;
            }
            if prev_cjk
                && i + 1 < chars.len()
                && (chars[i + 1].is_ascii_digit() || matches!(chars[i + 1], ':' | '：' | '%'))
            {
                // 中文与数字之间保留空格不影响可读性，但日期时间如 "11 月 25 日" 清理后更易匹配
                if matches!(chars.get(i + 1), Some('月' | '日' | '号' | '点' | '分' | '年'))
                    || matches!(chars.get(i - 1), Some('月' | '日' | '号' | '点' | '分' | '年'))
                {
                    continue;
                }
            }
            if next_cjk
                && i > 0
                && matches!(chars[i - 1], '年' | '月' | '日' | '号')
            {
                continue;
            }
        }
        out.push(ch);
    }

    // 针对 WinRT 把 "11 月 25 日" 拆开的数字前空格做二次规范化
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn is_han_char(c: char) -> bool {
    matches!(
        c as u32,
        0x4E00..=0x9FFF | 0x3400..=0x4DBF | 0xF900..=0xFAFF
    )
}

fn has_meaningful_time_or_trigger(line: &str) -> bool {
    static RE_SAFE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let re = RE_SAFE.get_or_init(|| {
        regex::Regex::new(
            r"(?i)(?:\d{1,2}\s*[:：]\s*\d{2}|\d{1,2}\s*月\s*\d{1,2}|\d{1,3}\s*%|重置|刷新|恢复|额度|配额|限额|用量|开会|会议|评审|开售|预售|抢购|降价|等下|待会|稍后|reset|refresh|quota|limit)",
        )
        .unwrap()
    });
    re.is_match(line)
}

/// 剥离 OCR 行首与行尾孤立图标误识噪点（如 `00 `、`0 ×`、`‰ `、`(。`），绝不误伤时刻和数字编号
pub fn strip_edge_ocr_icon_noise(line: &str) -> String {
    static RE_PREFIX: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    static RE_SUFFIX: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let re_prefix = RE_PREFIX.get_or_init(|| {
        regex::Regex::new(r"^(?:[\(（]\s*[。\.oO0×□■●○]\s*[\)）]?|[oO0]{1,2}\s+|[口×‰□■●○▲▼▶¯°]\s*)+")
            .unwrap()
    });
    let re_suffix = RE_SUFFIX.get_or_init(|| {
        regex::Regex::new(r"(?:\s+(?:[0oO口□■●○]\s*)*[×‰□■●○▲▼▶])+$").unwrap()
    });

    let trimmed = line.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let after_prefix = re_prefix.replace(trimmed, "").trim().to_string();
    let candidate = if after_prefix.chars().count() >= 2 {
        after_prefix
    } else {
        trimmed.to_string()
    };
    let after_suffix = re_suffix.replace(&candidate, "").trim().to_string();
    if after_suffix.chars().count() >= 2 {
        after_suffix
    } else {
        candidate
    }
}

/// 识别网页图标/按钮被 OCR 误识成的低信噪比短乱码行（如 `0口×`、`C -0`、`‰`）
pub fn is_ocr_icon_garbage_line(line: &str) -> bool {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return true;
    }
    if has_meaningful_time_or_trigger(trimmed) {
        return false;
    }

    let mut han_cnt = 0usize;
    let mut ascii_run = 0usize;
    let mut has_ascii_word = false;
    let mut icon_cnt = 0usize;
    let mut alnum_han_cnt = 0usize;
    let mut noisy_sym_cnt = 0usize;
    let mut non_ws_cnt = 0usize;

    for ch in trimmed.chars() {
        if ch.is_whitespace() {
            ascii_run = 0;
            continue;
        }
        non_ws_cnt += 1;
        if is_han_char(ch) {
            han_cnt += 1;
            alnum_han_cnt += 1;
            ascii_run = 0;
        } else if ch.is_ascii_alphanumeric() {
            alnum_han_cnt += 1;
            ascii_run += 1;
            if ascii_run >= 2 {
                has_ascii_word = true;
            }
        } else {
            ascii_run = 0;
            if matches!(
                ch,
                '×' | '口' | '‰' | '⁻' | '°' | '□' | '■' | '●' | '○' | '▶' | '▼' | '▲' | '¯'
            ) {
                icon_cnt += 1;
                noisy_sym_cnt += 1;
            } else if !matches!(
                ch,
                '，' | '。'
                    | '！'
                    | '？'
                    | '；'
                    | '：'
                    | '“'
                    | '”'
                    | '‘'
                    | '’'
                    | '（'
                    | '）'
                    | '【'
                    | '】'
                    | '《'
                    | '》'
                    | '、'
                    | '·'
                    | '—'
                    | ','
                    | '.'
                    | '!'
                    | '?'
                    | ':'
                    | ';'
                    | '\''
                    | '"'
                    | '('
                    | ')'
                    | '['
                    | ']'
                    | '/'
                    | '-'
                    | '_'
                    | '+'
                    | '@'
                    | '#'
                    | '&'
                    | '*'
                    | '='
                    | '%'
                    | '¥'
                    | '$'
            ) {
                noisy_sym_cnt += 1;
            }
        }
    }

    if han_cnt == 0 && !has_ascii_word {
        return true;
    }
    if icon_cnt > 0 && alnum_han_cnt <= 6 {
        return true;
    }
    if non_ws_cnt > 0 && non_ws_cnt <= 24 && (noisy_sym_cnt * 100 > non_ws_cnt * 45) {
        return true;
    }
    false
}

/// 统一清洗多行 OCR 文本（剔除空行、图标噪点与 中文-空格-月/日 拆词）
pub fn normalize_ocr_lines(lines: &[String]) -> String {
    let cleaned_lines: Vec<String> = lines
        .iter()
        .map(|l| strip_edge_ocr_icon_noise(&normalize_cjk_date_spaces(&clean_ocr_line(l))))
        .filter(|l| !l.is_empty() && !is_ocr_icon_garbage_line(l))
        .collect();
    cleaned_lines.join("\n")
}

fn normalize_cjk_date_spaces(s: &str) -> String {
    // 第一遍：剔除汉字邻接空格、日期单位（年/月/日/号/点/时/分）与数字间空格、时间冒号两侧空格
    let first: Vec<char> = s.chars().collect();
    let mut pass1 = String::with_capacity(s.len());
    for i in 0..first.len() {
        if first[i] == ' ' && i > 0 && i + 1 < first.len() {
            let prev = first[i - 1];
            let next = first[i + 1];
            let date_unit_next = matches!(next, '年' | '月' | '日' | '号' | '点' | '时' | '分');
            let date_unit_prev = matches!(prev, '年' | '月' | '日' | '号' | '点' | '时');
            let near_colon = matches!(prev, ':' | '：') || matches!(next, ':' | '：');

            if (prev.is_ascii_digit() && date_unit_next)
                || (date_unit_prev && next.is_ascii_digit())
                || (is_cjk_char(prev) && is_cjk_char(next))
                || (near_colon && (prev.is_ascii_digit() || next.is_ascii_digit()))
            {
                continue;
            }
        }
        pass1.push(first[i]);
    }

    // 第二遍：合并日期单位或时间冒号邻接的数字内部多余空格（如 "1 1月2 5日" -> "11月25日"）
    let second: Vec<char> = pass1.chars().collect();
    let mut pass2 = String::with_capacity(pass1.len());
    for i in 0..second.len() {
        if second[i] == ' ' && i > 0 && i + 1 < second.len() {
            let prev = second[i - 1];
            let next = second[i + 1];
            let prev2 = i.checked_sub(2).and_then(|idx| second.get(idx).copied());
            let next2 = second.get(i + 2).copied();

            let digit_pair_before_unit = prev.is_ascii_digit()
                && next.is_ascii_digit()
                && matches!(
                    next2,
                    Some('年' | '月' | '日' | '号' | '点' | '时' | '分' | ':' | '：')
                );
            let digit_pair_after_unit = prev.is_ascii_digit()
                && next.is_ascii_digit()
                && matches!(prev2, Some('年' | '月' | '日' | '号' | ':' | '：'));

            if digit_pair_before_unit || digit_pair_after_unit {
                continue;
            }
        }
        pass2.push(second[i]);
    }
    pass2
}

/// 在 `max_dim` 上限内计算用于离线 OCR 的目标尺寸，支持最多 2.0x 智能放大以提升小字识别率
pub fn compute_ocr_target_dims(src_w: i32, src_h: i32, max_dim: u32) -> (i32, i32) {
    if src_w <= 0 || src_h <= 0 {
        return (16, 16);
    }
    let max_d = max_dim.clamp(256, 3840) as f64;
    let longest = f64::from(src_w.max(src_h));
    let scale = (max_d / longest).min(2.0);
    let dst_w = ((f64::from(src_w) * scale).round() as i32).max(16);
    let dst_h = ((f64::from(src_h) * scale).round() as i32).max(16);
    (dst_w, dst_h)
}

#[cfg(windows)]
mod win_impl {
    use super::*;
    use std::collections::{HashMap, VecDeque};
    use std::ffi::c_void;
    use std::sync::{Mutex, OnceLock};
    use std::time::{Duration, Instant};
    use windows::core::{Interface, HSTRING};
    use windows::Globalization::Language;
    use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
    use windows::Media::Ocr::OcrEngine;
    use windows::Security::Cryptography::CryptographicBuffer;
    use windows::Win32::Foundation::{HWND, RPC_E_CHANGED_MODE, S_FALSE, S_OK};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
        COINIT_MULTITHREADED,
    };
    use windows::Win32::UI::Accessibility::{
        CUIAutomation, IUIAutomation, IUIAutomationElement, IUIAutomationValuePattern,
        TreeScope_Children, UIA_DocumentControlTypeId, UIA_EditControlTypeId,
        UIA_ValuePatternId,
    };
    use windows_sys::Win32::Foundation::{BOOL, CloseHandle, HANDLE, LPARAM, RECT};
    use windows_sys::Win32::Graphics::Gdi::{
        BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC,
        GetDIBits, GetMonitorInfoW, MonitorFromWindow, ReleaseDC, SelectObject, SetStretchBltMode,
        StretchBlt, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HALFTONE, HBITMAP, HDC,
        HGDIOBJ, MONITORINFO, MONITOR_DEFAULTTONEAREST, SRCCOPY,
    };
    use windows_sys::Win32::Storage::Xps::PrintWindow;
    use windows_sys::Win32::System::SystemInformation::GetTickCount;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetForegroundWindow, GetWindowLongW, GetWindowRect, GetWindowTextLengthW,
        GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible, GWL_EXSTYLE,
        GWL_STYLE, WS_CAPTION, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    };

    const PW_RENDERFULLCONTENT: u32 = 2;

    pub(super) fn make_top_down_bmi(width: i32, height: i32) -> BITMAPINFO {
        BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                // 负高度要求 GDI 返回从上到下（Top-Down）像素顺序，保证 OCR 文字方向正确
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                biSizeImage: 0,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            },
            bmiColors: [unsafe { std::mem::zeroed() }; 1],
        }
    }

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

    struct DcGuard(HDC);
    impl Drop for DcGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    DeleteDC(self.0);
                }
            }
        }
    }

    struct WindowDcGuard {
        hwnd: windows_sys::Win32::Foundation::HWND,
        hdc: HDC,
    }
    impl Drop for WindowDcGuard {
        fn drop(&mut self) {
            if !self.hdc.is_null() {
                unsafe {
                    ReleaseDC(self.hwnd, self.hdc);
                }
            }
        }
    }

    struct BitmapGuard(HBITMAP);
    impl Drop for BitmapGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    DeleteObject(self.0 as HGDIOBJ);
                }
            }
        }
    }

    struct SelectGuard {
        hdc: HDC,
        prev: HGDIOBJ,
    }
    impl Drop for SelectGuard {
        fn drop(&mut self) {
            if !self.hdc.is_null() && !self.prev.is_null() {
                unsafe {
                    SelectObject(self.hdc, self.prev);
                }
            }
        }
    }

    struct ThreadComGuard(bool);
    impl Drop for ThreadComGuard {
        fn drop(&mut self) {
            if self.0 {
                unsafe {
                    CoUninitialize();
                }
            }
        }
    }

    thread_local! {
        static THREAD_COM_INIT: Result<ThreadComGuard, String> = {
            let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            if hr == S_OK || hr == S_FALSE {
                Ok(ThreadComGuard(true))
            } else if hr == RPC_E_CHANGED_MODE {
                Ok(ThreadComGuard(false))
            } else {
                Err(format!("COM 初始化失败: {hr:?}"))
            }
        };
    }

    fn init_com_mta() -> Result<(), String> {
        THREAD_COM_INIT.with(|res| res.as_ref().map(|_| ()).map_err(Clone::clone))
    }

    fn read_window_title(hwnd: windows_sys::Win32::Foundation::HWND) -> String {
        unsafe {
            let len = GetWindowTextLengthW(hwnd);
            if len <= 0 {
                return String::new();
            }
            let mut buf = vec![0u16; (len as usize) + 2];
            let copied = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
            if copied <= 0 {
                return String::new();
            }
            String::from_utf16_lossy(&buf[..copied as usize])
                .trim()
                .to_string()
        }
    }

    fn read_process_name_and_path(pid: u32) -> (String, Option<String>) {
        if pid == 0 {
            return (String::new(), None);
        }
        unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if handle.is_null() {
                return (String::new(), None);
            }
            let _guard = HandleGuard(handle);
            let mut buf = vec![0u16; 520];
            let mut size = buf.len() as u32;
            if QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut size) == 0 || size == 0
            {
                return (String::new(), None);
            }
            let full = String::from_utf16_lossy(&buf[..size as usize]);
            let name = std::path::Path::new(&full)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let path_opt = (!full.trim().is_empty()).then_some(full);
            (name, path_opt)
        }
    }

    fn build_window_info(
        hwnd: windows_sys::Win32::Foundation::HWND,
        own_pid: u32,
    ) -> Option<ForegroundWindowInfo> {
        if hwnd.is_null() {
            return None;
        }
        unsafe {
            if IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 {
                return None;
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if pid == 0 || pid == own_pid {
                return None;
            }
            let mut rect = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            if GetWindowRect(hwnd, &mut rect) == 0 {
                return None;
            }
            let width = rect.right - rect.left;
            let height = rect.bottom - rect.top;
            if width < 240 || height < 180 {
                return None;
            }

            let title = read_window_title(hwnd);
            if title.is_empty() {
                return None;
            }
            let (process_name, process_path) = read_process_name_and_path(pid);
            if process_name.is_empty() {
                return None;
            }

            Some(ForegroundWindowInfo {
                hwnd: hwnd as isize,
                process_name,
                title,
                process_path,
            })
        }
    }

    pub fn get_foreground_window_info() -> Option<ForegroundWindowInfo> {
        let fg = unsafe { GetForegroundWindow() };
        build_window_info(fg, std::process::id())
    }

    struct EnumWinCollector {
        own_pid: u32,
        max_normal: usize,
        normal: Vec<ForegroundWindowInfo>,
        topmost: Vec<ForegroundWindowInfo>,
    }

    unsafe extern "system" fn collect_app_windows_proc(
        hwnd: windows_sys::Win32::Foundation::HWND,
        lparam: LPARAM,
    ) -> BOOL {
        if hwnd.is_null() {
            return 1;
        }
        let ctx = &mut *(lparam as *mut EnumWinCollector);
        let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if (ex_style & WS_EX_TOOLWINDOW) != 0 {
            return 1;
        }
        if let Some(info) = build_window_info(hwnd, ctx.own_pid) {
            let ignored_shell = matches!(
                info.process_name.as_str(),
                "shellexperiencehost.exe"
                    | "searchhost.exe"
                    | "startmenuexperiencehost.exe"
                    | "textinputhost.exe"
                    | "lockapp.exe"
            ) || info.title == "Program Manager"
                || info.title.contains("Windows 输入体验");
            if !ignored_shell {
                if (ex_style & WS_EX_TOPMOST) != 0 {
                    ctx.topmost.push(info);
                } else {
                    ctx.normal.push(info);
                }
                if ctx.normal.len() >= ctx.max_normal {
                    return 0;
                }
            }
        }
        1
    }

    pub fn find_next_target_window(
        own_pid: u32,
        _preferred_apps: &[String],
        ignored_titles: &[String],
    ) -> Option<ForegroundWindowInfo> {
        let mut ctx = EnumWinCollector {
            own_pid,
            max_normal: 12,
            normal: Vec::new(),
            topmost: Vec::new(),
        };
        unsafe {
            EnumWindows(
                Some(collect_app_windows_proc),
                (&mut ctx as *mut EnumWinCollector) as LPARAM,
            );
        }

        let is_non_private = |w: &ForegroundWindowInfo| -> bool {
            let lower = w.title.to_ascii_lowercase();
            !ignored_titles.iter().any(|kw| {
                let needle = kw.trim().to_ascii_lowercase();
                !needle.is_empty() && lower.contains(&needle)
            })
        };

        // 按严格 Z-order 返回设置窗正后方的首个可见普通应用窗；若无普通窗则回退到最前置顶窗
        ctx.normal
            .into_iter()
            .find(is_non_private)
            .or_else(|| ctx.topmost.into_iter().find(is_non_private))
    }

    /// 枚举当前桌面可见应用窗口列表（按进程名去重，供设置页一键勾选）
    pub fn list_open_app_windows(own_pid: u32) -> Vec<OpenWindowItem> {
        let mut ctx = EnumWinCollector {
            own_pid,
            max_normal: 48,
            normal: Vec::new(),
            topmost: Vec::new(),
        };
        unsafe {
            EnumWindows(
                Some(collect_app_windows_proc),
                (&mut ctx as *mut EnumWinCollector) as LPARAM,
            );
        }

        let mut seen = std::collections::HashSet::new();
        let mut out = Vec::new();
        for w in ctx.normal.into_iter().chain(ctx.topmost.into_iter()) {
            let key = w.process_name.to_ascii_lowercase();
            if seen.insert(key.clone()) {
                out.push(OpenWindowItem {
                    process_name: key,
                    title: w.title.chars().take(48).collect(),
                });
                if out.len() >= 30 {
                    break;
                }
            }
        }
        out
    }

    /// 检测目标窗口是否处于全屏独占或无边框全屏状态（区分常规有标题栏的最大化窗口）
    pub fn is_window_fullscreen(hwnd_raw: isize) -> bool {
        let hwnd = hwnd_raw as windows_sys::Win32::Foundation::HWND;
        if hwnd.is_null() {
            return false;
        }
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
            let covers_monitor = wr.left <= mr.left + 2
                && wr.top <= mr.top + 2
                && wr.right >= mr.right - 2
                && wr.bottom >= mr.bottom - 2;
            if !covers_monitor {
                return false;
            }
            let monitor_differs_from_work = mr.left != wk.left
                || mr.top != wk.top
                || mr.right != wk.right
                || mr.bottom != wk.bottom;
            let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
            let has_caption = (style & WS_CAPTION) == WS_CAPTION;
            monitor_differs_from_work || !has_caption
        }
    }

    pub fn get_input_idle_ms() -> u64 {
        unsafe {
            let mut lii = LASTINPUTINFO {
                cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
                dwTime: 0,
            };
            if GetLastInputInfo(&mut lii) == 0 {
                return 0;
            }
            let now_ticks = GetTickCount();
            u64::from(now_ticks.wrapping_sub(lii.dwTime))
        }
    }

    fn buffer_looks_blank(bgra: &[u8]) -> bool {
        if bgra.is_empty() {
            return true;
        }
        let step = (bgra.len() / 4 / 256).max(1) * 4;
        let mut non_zero = 0usize;
        let mut idx = 0usize;
        while idx + 2 < bgra.len() {
            if bgra[idx] != 0 || bgra[idx + 1] != 0 || bgra[idx + 2] != 0 {
                non_zero += 1;
                if non_zero >= 8 {
                    return false;
                }
            }
            idx += step;
        }
        true
    }

    #[allow(clippy::too_many_arguments)]
    fn read_scaled_bgra_region(
        screen_dc: HDC,
        src_dc: HDC,
        src_x: i32,
        src_y: i32,
        src_w: i32,
        src_h: i32,
        dst_w: i32,
        dst_h: i32,
    ) -> Result<Vec<u8>, String> {
        let ddc = unsafe { CreateCompatibleDC(screen_dc) };
        if ddc.is_null() {
            return Err("创建目标缩放 DC 失败".to_string());
        }
        let _ddc_guard = DcGuard(ddc);
        let dbmp = unsafe { CreateCompatibleBitmap(screen_dc, dst_w, dst_h) };
        if dbmp.is_null() {
            return Err("创建目标缩放位图失败".to_string());
        }
        let _dbmp_guard = BitmapGuard(dbmp);

        {
            let prev = unsafe { SelectObject(ddc, dbmp as HGDIOBJ) };
            let _sel = SelectGuard { hdc: ddc, prev };
            unsafe {
                SetStretchBltMode(ddc, HALFTONE);
                StretchBlt(
                    ddc, 0, 0, dst_w, dst_h, src_dc, src_x, src_y, src_w, src_h, SRCCOPY,
                );
            }
        }

        let mut bmi = make_top_down_bmi(dst_w, dst_h);
        let buf_len = (dst_w as usize) * (dst_h as usize) * 4;
        let mut bgra = vec![0u8; buf_len];
        let lines = unsafe {
            GetDIBits(
                ddc,
                dbmp,
                0,
                dst_h as u32,
                bgra.as_mut_ptr() as *mut c_void,
                &mut bmi,
                DIB_RGB_COLORS,
            )
        };
        if lines == 0 {
            return Err("读取窗口像素缓冲失败".to_string());
        }
        Ok(bgra)
    }

    fn read_scaled_bgra(
        screen_dc: HDC,
        src_dc: HDC,
        src_w: i32,
        src_h: i32,
        dst_w: i32,
        dst_h: i32,
    ) -> Result<Vec<u8>, String> {
        read_scaled_bgra_region(screen_dc, src_dc, 0, 0, src_w, src_h, dst_w, dst_h)
    }

    fn capture_frame_with_hash_check(
        hwnd_raw: isize,
        max_dim: u32,
        prev_dhash: Option<u64>,
        max_dhash_dist: u32,
        crop_left_ratio: f32,
        crop_top_ratio: f32,
    ) -> Result<Option<CapturedFrame>, String> {
        let hwnd = hwnd_raw as windows_sys::Win32::Foundation::HWND;
        if hwnd.is_null() {
            return Err("无效的窗口句柄".to_string());
        }

        let rect = unsafe {
            let mut r = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            if GetWindowRect(hwnd, &mut r) == 0 {
                return Err("获取窗口尺寸失败".to_string());
            }
            r
        };

        let src_w = rect.right - rect.left;
        let src_h = rect.bottom - rect.top;
        if src_w < 64 || src_h < 64 {
            return Err("目标窗口尺寸过小".to_string());
        }

        let screen_dc_raw = unsafe { GetDC(std::ptr::null_mut()) };
        if screen_dc_raw.is_null() {
            return Err("获取屏幕 DC 失败".to_string());
        }
        let _screen_guard = WindowDcGuard {
            hwnd: std::ptr::null_mut(),
            hdc: screen_dc_raw,
        };

        let src_dc = unsafe { CreateCompatibleDC(screen_dc_raw) };
        if src_dc.is_null() {
            return Err("创建源内存 DC 失败".to_string());
        }
        let _src_dc_guard = DcGuard(src_dc);

        let src_bmp = unsafe { CreateCompatibleBitmap(screen_dc_raw, src_w, src_h) };
        if src_bmp.is_null() {
            return Err("创建源兼容位图失败".to_string());
        }
        let _src_bmp_guard = BitmapGuard(src_bmp);
        let prev_src = unsafe { SelectObject(src_dc, src_bmp as HGDIOBJ) };
        let _sel_src = SelectGuard {
            hdc: src_dc,
            prev: prev_src,
        };

        let mut captured_ok = unsafe { PrintWindow(hwnd, src_dc, PW_RENDERFULLCONTENT) != 0 };

        // 先读取 128x72 轻量缩略图（~36 KB）校验空屏与 dHash 变化，未变则零大图分配直接跳过
        let thumb_w = 128i32;
        let thumb_h = 72i32;
        let mut thumb_bgra = read_scaled_bgra(screen_dc_raw, src_dc, src_w, src_h, thumb_w, thumb_h)?;

        // 若硬件加速窗口使 PrintWindow 返回全黑，尝试桌面 BitBlt 兜底抓取可见区域
        if !captured_ok || buffer_looks_blank(&thumb_bgra) {
            captured_ok = unsafe {
                BitBlt(src_dc, 0, 0, src_w, src_h, screen_dc_raw, rect.left, rect.top, SRCCOPY)
                    != 0
            };
            if captured_ok {
                thumb_bgra = read_scaled_bgra(screen_dc_raw, src_dc, src_w, src_h, thumb_w, thumb_h)?;
            }
        }

        if buffer_looks_blank(&thumb_bgra) {
            return Err("窗口画面为空或受 DRM 保护无法抓取".to_string());
        }

        let eff_left = if crop_left_ratio > 0.0 && src_w >= 720 {
            crop_left_ratio.clamp(0.0, 0.5)
        } else {
            0.0
        };
        let eff_top = if crop_top_ratio > 0.0 && src_h >= 420 {
            crop_top_ratio.clamp(0.0, 0.38)
        } else {
            0.0
        };
        let (hash_w, hash_h, hash_bgra) =
            crop_bgra_margins(thumb_w as u32, thumb_h as u32, &thumb_bgra, eff_left, eff_top);
        let dhash = compute_dhash_bgra(hash_w, hash_h, &hash_bgra);
        drop(hash_bgra);
        drop(thumb_bgra);
        if let Some(prev) = prev_dhash {
            if hamming_distance(dhash, prev) <= max_dhash_dist {
                return Ok(None);
            }
        }

        // 源矩形直裁前置进 StretchBlt，省去整窗大图二次拷贝分配
        let drop_x = ((src_w as f32) * eff_left).floor() as i32;
        let drop_y = ((src_h as f32) * eff_top).floor() as i32;
        let (crop_x, crop_w) = if drop_x > 0 && src_w - drop_x >= 16 {
            (drop_x, src_w - drop_x)
        } else {
            (0, src_w)
        };
        let (crop_y, crop_h) = if drop_y > 0 && src_h - drop_y >= 16 {
            (drop_y, src_h - drop_y)
        } else {
            (0, src_h)
        };

        let (dst_w, dst_h) = compute_ocr_target_dims(crop_w, crop_h, max_dim.clamp(256, 3840));
        let mut bgra = read_scaled_bgra_region(
            screen_dc_raw,
            src_dc,
            crop_x,
            crop_y,
            crop_w,
            crop_h,
            dst_w,
            dst_h,
        )?;
        // 强制将 32-bit BGRA 的 Alpha 通道置为 255，防止 GDI 残留 0 导致 WinRT OCR 视作全透明
        for px in bgra.chunks_exact_mut(4) {
            px[3] = 255;
        }

        Ok(Some(CapturedFrame {
            width: dst_w as u32,
            height: dst_h as u32,
            bgra,
            dhash,
        }))
    }

    #[allow(dead_code)]
    pub fn capture_window_frame(hwnd_raw: isize, max_dim: u32) -> Result<CapturedFrame, String> {
        capture_frame_with_hash_check(hwnd_raw, max_dim.clamp(256, 3840), None, 0, 0.0, 0.0)?
            .ok_or_else(|| "窗口画面抓取结果为空".to_string())
    }

    /// 抓图并按指定左侧/顶部裁剪比例仅识别核心视口，在画面相对 `prev_dhash` 变化时离线 OCR
    pub fn capture_window_and_ocr_with_margins(
        hwnd_raw: isize,
        prev_dhash: Option<u64>,
        max_dhash_dist: u32,
        crop_left_ratio: f32,
        crop_top_ratio: f32,
    ) -> Result<Option<(u64, String)>, String> {
        let Some(frame) = capture_frame_with_hash_check(
            hwnd_raw,
            3840,
            prev_dhash,
            max_dhash_dist,
            crop_left_ratio,
            crop_top_ratio,
        )?
        else {
            return Ok(None);
        };
        let dhash = frame.dhash;
        let text = ocr_bgra_buffer(frame.width, frame.height, &frame.bgra)?;
        Ok(Some((dhash, text)))
    }

    /// 抓图并在画面相对 `prev_dhash` 发生变化时按指定左侧裁剪比例执行离线 OCR
    #[allow(dead_code)]
    pub fn capture_window_and_ocr_if_changed_with_crop(
        hwnd_raw: isize,
        prev_dhash: Option<u64>,
        max_dhash_dist: u32,
        crop_left_ratio: f32,
    ) -> Result<Option<(u64, String)>, String> {
        capture_window_and_ocr_with_margins(
            hwnd_raw,
            prev_dhash,
            max_dhash_dist,
            crop_left_ratio,
            0.0,
        )
    }

    /// 抓图并在画面相对 `prev_dhash` 发生变化时按最高 2.0x（上限 3840px）放大后离线 OCR
    #[allow(dead_code)]
    pub fn capture_window_and_ocr_if_changed(
        hwnd_raw: isize,
        prev_dhash: Option<u64>,
        max_dhash_dist: u32,
    ) -> Result<Option<(u64, String)>, String> {
        capture_window_and_ocr_if_changed_with_crop(hwnd_raw, prev_dhash, max_dhash_dist, 0.0)
    }

    pub fn get_ocr_status() -> OcrStatusInfo {
        let _ = init_com_mta();
        let mut languages = Vec::new();
        if let Ok(list) = OcrEngine::AvailableRecognizerLanguages() {
            if let Ok(size) = list.Size() {
                for idx in 0..size {
                    if let Ok(lang) = list.GetAt(idx) {
                        if let Ok(tag) = lang.LanguageTag() {
                            languages.push(tag.to_string());
                        }
                    }
                }
            }
        }

        let preferred_language = languages
            .iter()
            .find(|t| t.eq_ignore_ascii_case("zh-Hans-CN"))
            .cloned()
            .or_else(|| {
                languages
                    .iter()
                    .find(|t| t.to_ascii_lowercase().starts_with("zh"))
                    .cloned()
            })
            .or_else(|| languages.first().cloned());

        let available = !languages.is_empty();
        let hint = if let Some(ref lang) = preferred_language {
            if lang.to_ascii_lowercase().starts_with("zh") {
                format!("Windows 离线中文 OCR 已就绪（{lang}，零模型打包 / 下载即用）")
            } else {
                format!(
                    "已检测到系统 OCR（{lang}），建议在 Windows 设置中安装「中文(简体)」语言包以提升中文活动海报识别率"
                )
            }
        } else {
            "未检测到可用 Windows OCR 语言包，请在「Windows 设置 → 时间和语言 → 语言」中安装中文语言包".to_string()
        };

        OcrStatusInfo {
            available,
            languages,
            preferred_language,
            hint,
        }
    }

    fn create_ocr_engine() -> Result<OcrEngine, String> {
        if let Ok(list) = OcrEngine::AvailableRecognizerLanguages() {
            if let Ok(size) = list.Size() {
                for idx in 0..size {
                    if let Ok(lang) = list.GetAt(idx) {
                        let tag = lang
                            .LanguageTag()
                            .map(|t| t.to_string())
                            .unwrap_or_default();
                        if tag.eq_ignore_ascii_case("zh-Hans-CN")
                            || tag.to_ascii_lowercase().starts_with("zh")
                        {
                            if let Ok(engine) = OcrEngine::TryCreateFromLanguage(&lang) {
                                return Ok(engine);
                            }
                        }
                    }
                }
            }
        }
        for tag in ["zh-Hans-CN", "zh-Hans"] {
            if let Ok(lang) = Language::CreateLanguage(&HSTRING::from(tag)) {
                if let Ok(engine) = OcrEngine::TryCreateFromLanguage(&lang) {
                    return Ok(engine);
                }
            }
        }
        OcrEngine::TryCreateFromUserProfileLanguages()
            .map_err(|e| format!("初始化 Windows 离线 OCR 引擎失败（请检查系统是否安装中文语言包）: {e}"))
    }

    pub fn ocr_bgra_buffer(width: u32, height: u32, bgra: &[u8]) -> Result<String, String> {
        if width < 16 || height < 16 {
            return Err("OCR 图像尺寸过小".to_string());
        }
        let expected = (width as usize) * (height as usize) * 4;
        if bgra.len() < expected {
            return Err("OCR 像素缓冲长度不足".to_string());
        }

        init_com_mta()?;
        let engine = create_ocr_engine()?;
        let buf = CryptographicBuffer::CreateFromByteArray(&bgra[..expected])
            .map_err(|e| format!("构建 WinRT 字节缓冲失败: {e}"))?;
        let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
            &buf,
            BitmapPixelFormat::Bgra8,
            width as i32,
            height as i32,
        )
        .map_err(|e| format!("构建 SoftwareBitmap 失败: {e}"))?;

        let op = engine
            .RecognizeAsync(&bitmap)
            .map_err(|e| format!("调用 RecognizeAsync 失败: {e}"))?;
        let result = op.join().map_err(|e| format!("执行离线 OCR 识别失败: {e}"))?;

        let lines_view = result
            .Lines()
            .map_err(|e| format!("读取 OCR 结果行失败: {e}"))?;
        let count = lines_view.Size().unwrap_or(0);
        let mut lines = Vec::with_capacity(count as usize);
        for i in 0..count {
            if let Ok(line) = lines_view.GetAt(i) {
                let split_segs = line.Words().ok().and_then(|words_view| {
                    let w_cnt = words_view.Size().ok()?;
                    if w_cnt == 0 {
                        return None;
                    }
                    let mut boxes = Vec::with_capacity(w_cnt as usize);
                    for wi in 0..w_cnt {
                        if let Ok(word) = words_view.GetAt(wi) {
                            let txt = word.Text().ok().map(|t| t.to_string()).unwrap_or_default();
                            if let Ok(rect) = word.BoundingRect() {
                                boxes.push(OcrWordBox {
                                    text: txt,
                                    x: rect.X,
                                    width: rect.Width,
                                    height: rect.Height,
                                });
                            }
                        }
                    }
                    let segs = split_ocr_line_words_into_segments(&boxes);
                    if segs.is_empty() { None } else { Some(segs) }
                });
                if let Some(segs) = split_segs {
                    lines.extend(segs);
                } else if let Ok(txt) = line.Text() {
                    lines.push(txt.to_string());
                }
            }
        }
        Ok(normalize_ocr_lines(&lines))
    }

    fn normalize_browser_bar_url(raw: &str) -> Option<String> {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.len() > 1000 || trimmed.chars().any(char::is_whitespace) {
            return None;
        }
        let lower = trimmed.to_ascii_lowercase();
        if lower.starts_with("http://") || lower.starts_with("https://") {
            return Some(crate::models::sanitize_tracking_url(trimmed));
        }
        // Chrome/Edge 地址栏常隐藏 "https://" 前缀（如 "www.bilibili.com/blackboard/..."）
        if let Some((host, _rest)) = trimmed.split_once('/').or(Some((trimmed, ""))) {
            if host.contains('.')
                && !host.starts_with('.')
                && host
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':'))
            {
                return Some(crate::models::sanitize_tracking_url(&format!("https://{trimmed}")));
            }
        }
        None
    }

    /// 浅层有界 BFS 遍历浏览器窗口 UI（遇网页 Document 主体即停，避免全 DOM 序列化卡顿），
    /// 一次提取 `(地址栏净化 URL, 视口边距 (left_ratio, top_ratio))`
    pub fn try_extract_browser_meta(hwnd_raw: isize) -> (Option<String>, Option<(f32, f32)>) {
        if hwnd_raw == 0 {
            return (None, None);
        }
        let win_hwnd = hwnd_raw as windows_sys::Win32::Foundation::HWND;
        let win_rc = unsafe {
            let mut r = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            if GetWindowRect(win_hwnd, &mut r) == 0 {
                return (None, None);
            }
            r
        };
        let win_w = win_rc.right - win_rc.left;
        let win_h = win_rc.bottom - win_rc.top;
        if win_w < 320 || win_h < 240 {
            return (None, None);
        }

        static VIEWPORT_CACHE: OnceLock<
            Mutex<HashMap<isize, (i32, i32, (f32, f32), Instant)>>,
        > = OnceLock::new();
        let cache = VIEWPORT_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
        let cached_margins = cache.lock().ok().and_then(|map| {
            map.get(&hwnd_raw).and_then(|&(cw, ch, margins, ts)| {
                if cw == win_w && ch == win_h && ts.elapsed() < Duration::from_secs(30) {
                    Some(margins)
                } else {
                    None
                }
            })
        });

        if init_com_mta().is_err() {
            return (None, cached_margins);
        }

        let mut found_url: Option<String> = None;
        let mut best_area = 0i64;
        let mut best_rect = None;

        unsafe {
            let Ok(uia) = CoCreateInstance::<_, IUIAutomation>(
                &CUIAutomation,
                None,
                CLSCTX_INPROC_SERVER,
            ) else {
                return (None, cached_margins);
            };
            let Ok(root) = uia.ElementFromHandle(HWND(hwnd_raw as *mut c_void)) else {
                return (None, cached_margins);
            };
            let Ok(true_cond) = uia.CreateTrueCondition() else {
                return (None, cached_margins);
            };

            let mut queue: VecDeque<(IUIAutomationElement, u8)> = VecDeque::new();
            queue.push_back((root, 0));
            let mut visited = 0usize;

            while let Some((elem, depth)) = queue.pop_front() {
                visited += 1;
                if visited > 160 {
                    break;
                }

                if let Ok(ctrl_type) = elem.CurrentControlType() {
                    if ctrl_type == UIA_DocumentControlTypeId {
                        if cached_margins.is_none() {
                            if let Ok(doc_rc) = elem.CurrentBoundingRectangle() {
                                let doc_w = doc_rc.right - doc_rc.left;
                                let doc_h = doc_rc.bottom - doc_rc.top;
                                if doc_w * 100 >= win_w * 45
                                    && doc_h * 100 >= win_h * 45
                                    && doc_rc.top >= win_rc.top
                                    && doc_rc.top < win_rc.top + (win_h * 35 / 100)
                                    && doc_rc.left >= win_rc.left
                                {
                                    let area = i64::from(doc_w) * i64::from(doc_h);
                                    if area > best_area {
                                        best_area = area;
                                        best_rect = Some(doc_rc);
                                    }
                                }
                            }
                        }
                        // 命中网页主体 Document 后绝不展开子元素，避免序列化整棵网页 DOM 树
                        continue;
                    }

                    if ctrl_type == UIA_EditControlTypeId && found_url.is_none() {
                        if let Ok(pat_unk) = elem.GetCurrentPattern(UIA_ValuePatternId) {
                            if let Ok(val_pat) = pat_unk.cast::<IUIAutomationValuePattern>() {
                                if let Ok(bstr) = val_pat.CurrentValue() {
                                    if let Some(url) = normalize_browser_bar_url(&bstr.to_string())
                                    {
                                        found_url = Some(url);
                                    }
                                }
                            }
                        }
                    }
                }

                if found_url.is_some() && (cached_margins.is_some() || best_rect.is_some()) {
                    break;
                }

                if depth < 10 {
                    if let Ok(children) = elem.FindAll(TreeScope_Children, &true_cond) {
                        let len = children.Length().unwrap_or(0).min(48);
                        for i in 0..len {
                            if visited + queue.len() >= 160 {
                                break;
                            }
                            if let Ok(child) = children.GetElement(i) {
                                queue.push_back((child, depth + 1));
                            }
                        }
                    }
                }
            }
        }

        let computed_margins = cached_margins.or_else(|| {
            let doc = best_rect?;
            let left_ratio = (((doc.left - win_rc.left).max(0) as f32) / (win_w as f32))
                .clamp(0.0, 0.25);
            let top_ratio = (((doc.top - win_rc.top).max(0) as f32) / (win_h as f32))
                .clamp(0.0, 0.35);
            if left_ratio <= 0.01 && top_ratio <= 0.01 {
                None
            } else {
                let m = (left_ratio, top_ratio);
                if let Ok(mut map) = cache.lock() {
                    if map.len() >= 16 {
                        map.clear();
                    }
                    map.insert(hwnd_raw, (win_w, win_h, m, Instant::now()));
                }
                Some(m)
            }
        });

        (found_url, computed_margins)
    }

    #[allow(dead_code)]
    pub fn try_extract_browser_url(hwnd_raw: isize) -> Option<String> {
        try_extract_browser_meta(hwnd_raw).0
    }

    #[allow(dead_code)]
    pub fn try_extract_browser_viewport_margins(hwnd_raw: isize) -> Option<(f32, f32)> {
        try_extract_browser_meta(hwnd_raw).1
    }
}

#[cfg(not(windows))]
mod win_impl {
    use super::*;

    pub fn get_foreground_window_info() -> Option<ForegroundWindowInfo> {
        None
    }

    pub fn find_next_target_window(
        _own_pid: u32,
        _preferred_apps: &[String],
        _ignored_titles: &[String],
    ) -> Option<ForegroundWindowInfo> {
        None
    }

    pub fn list_open_app_windows(_own_pid: u32) -> Vec<OpenWindowItem> {
        Vec::new()
    }

    pub fn is_window_fullscreen(_hwnd_raw: isize) -> bool {
        false
    }

    pub fn get_input_idle_ms() -> u64 {
        0
    }

    #[allow(dead_code)]
    pub fn capture_window_frame(_hwnd_raw: isize, _max_dim: u32) -> Result<CapturedFrame, String> {
        Err("仅 Windows 平台支持本地屏幕抓取".to_string())
    }

    #[allow(dead_code)]
    pub fn capture_window_and_ocr_with_margins(
        _hwnd_raw: isize,
        _prev_dhash: Option<u64>,
        _max_dhash_dist: u32,
        _crop_left_ratio: f32,
        _crop_top_ratio: f32,
    ) -> Result<Option<(u64, String)>, String> {
        Err("仅 Windows 平台支持本地屏幕抓取".to_string())
    }

    pub fn capture_window_and_ocr_if_changed_with_crop(
        _hwnd_raw: isize,
        _prev_dhash: Option<u64>,
        _max_dhash_dist: u32,
        _crop_left_ratio: f32,
    ) -> Result<Option<(u64, String)>, String> {
        Err("仅 Windows 平台支持本地屏幕抓取".to_string())
    }

    #[allow(dead_code)]
    pub fn capture_window_and_ocr_if_changed(
        _hwnd_raw: isize,
        _prev_dhash: Option<u64>,
        _max_dhash_dist: u32,
    ) -> Result<Option<(u64, String)>, String> {
        Err("仅 Windows 平台支持本地屏幕抓取".to_string())
    }

    pub fn get_ocr_status() -> OcrStatusInfo {
        OcrStatusInfo {
            available: false,
            languages: Vec::new(),
            preferred_language: None,
            hint: "当前系统非 Windows，本地 WinRT OCR 不可用".to_string(),
        }
    }

    pub fn ocr_bgra_buffer(_width: u32, _height: u32, _bgra: &[u8]) -> Result<String, String> {
        Err("当前系统非 Windows".to_string())
    }

    pub fn try_extract_browser_meta(_hwnd_raw: isize) -> (Option<String>, Option<(f32, f32)>) {
        (None, None)
    }

    #[allow(dead_code)]
    pub fn try_extract_browser_url(_hwnd_raw: isize) -> Option<String> {
        None
    }

    #[allow(dead_code)]
    pub fn try_extract_browser_viewport_margins(_hwnd_raw: isize) -> Option<(f32, f32)> {
        None
    }
}

#[allow(unused_imports)]
pub use win_impl::{
    capture_window_and_ocr_if_changed, capture_window_and_ocr_if_changed_with_crop,
    capture_window_and_ocr_with_margins, capture_window_frame, find_next_target_window,
    get_foreground_window_info, get_input_idle_ms, get_ocr_status, is_window_fullscreen,
    list_open_app_windows, ocr_bgra_buffer, try_extract_browser_meta, try_extract_browser_url,
    try_extract_browser_viewport_margins,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dhash_distinguishes_changed_frames_and_cleans_cjk_spacing() {
        let w = 64u32;
        let h = 64u32;
        let mut dark_left = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let v = if x < w / 2 { 20 } else { 230 };
                let idx = ((y * w + x) * 4) as usize;
                dark_left[idx] = v;
                dark_left[idx + 1] = v;
                dark_left[idx + 2] = v;
                dark_left[idx + 3] = 255;
            }
        }
        let mut dark_right = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let v = if x < w / 2 { 230 } else { 20 };
                let idx = ((y * w + x) * 4) as usize;
                dark_right[idx] = v;
                dark_right[idx + 1] = v;
                dark_right[idx + 2] = v;
                dark_right[idx + 3] = 255;
            }
        }
        let h1 = compute_dhash_bgra(w, h, &dark_left);
        let h2 = compute_dhash_bgra(w, h, &dark_right);
        assert_eq!(hamming_distance(h1, h1), 0);
        assert!(hamming_distance(h1, h2) >= 8);

        let raw = vec!["B站 限 时 活 动 1 1 月 2 5 日 20 ： 00 限时 抢购".to_string()];
        let joined = normalize_ocr_lines(&raw);
        assert!(joined.contains("11月25日20：00") || joined.contains("11月25日"), "实际得到: {joined}");
        assert!(joined.contains("20：00") || joined.contains("20:00"), "实际得到: {joined}");
        assert!(joined.contains("限时抢购") || joined.contains("限时 抢购"), "{joined}");
    }

    #[cfg(windows)]
    fn render_banner_bgra(banner: &str, w: i32, h: i32) -> Vec<u8> {
        use std::ffi::c_void;
        use windows_sys::Win32::Foundation::RECT;
        use windows_sys::Win32::Graphics::Gdi::{
            CreateCompatibleDC, CreateDIBSection, CreateFontW, DeleteDC, DeleteObject, DrawTextW,
            PatBlt, SelectObject, SetBkMode, SetTextColor, DIB_RGB_COLORS, DT_LEFT, DT_WORDBREAK,
            HGDIOBJ, TRANSPARENT, WHITENESS,
        };

        let bmi = win_impl::make_top_down_bmi(w, h);
        unsafe {
            let hdc = CreateCompatibleDC(std::ptr::null_mut());
            assert!(!hdc.is_null());
            let mut bits_ptr: *mut c_void = std::ptr::null_mut();
            let hbm = CreateDIBSection(
                hdc,
                &bmi,
                DIB_RGB_COLORS,
                &mut bits_ptr,
                std::ptr::null_mut(),
                0,
            );
            assert!(!hbm.is_null() && !bits_ptr.is_null());
            let old_bmp = SelectObject(hdc, hbm as HGDIOBJ);

            PatBlt(hdc, 0, 0, w, h, WHITENESS);
            let font_face: Vec<u16> = "Microsoft YaHei\0".encode_utf16().collect();
            let hfont = CreateFontW(
                44,
                0,
                0,
                0,
                700,
                0,
                0,
                0,
                1,
                0,
                0,
                4,
                0,
                font_face.as_ptr(),
            );
            let old_font = SelectObject(hdc, hfont as HGDIOBJ);
            SetBkMode(hdc, TRANSPARENT as i32);
            SetTextColor(hdc, 0x0010_1010);

            let wide: Vec<u16> = banner.encode_utf16().collect();
            let mut rc = RECT {
                left: 36,
                top: 48,
                right: w - 36,
                bottom: h - 36,
            };
            DrawTextW(hdc, wide.as_ptr(), wide.len() as i32, &mut rc, DT_LEFT | DT_WORDBREAK);

            let byte_len = (w as usize) * (h as usize) * 4;
            let raw_slice = std::slice::from_raw_parts(bits_ptr as *const u8, byte_len);
            let mut out = raw_slice.to_vec();
            for px in out.chunks_exact_mut(4) {
                px[3] = 255;
            }

            SelectObject(hdc, old_font);
            DeleteObject(hfont as HGDIOBJ);
            SelectObject(hdc, old_bmp);
            DeleteObject(hbm as HGDIOBJ);
            DeleteDC(hdc);
            out
        }
    }

    #[cfg(windows)]
    #[test]
    fn windows_offline_ocr_recognizes_gdi_rendered_chinese_event_banner() {
        let status = get_ocr_status();
        assert!(
            status.available,
            "当前 Windows 机器应至少安装一个 OCR 语言包: {:?}",
            status
        );

        let w = 980i32;
        let h = 280i32;
        let bgra = render_banner_bgra("B站周年活动 11月25日 20:00 限时抢购优惠券", w, h);

        let recognized = ocr_bgra_buffer(w as u32, h as u32, &bgra).expect("离线 OCR 识别应成功");
        assert!(
            recognized.contains("活动")
                && recognized.contains("11月25日")
                && (recognized.contains("20:00") || recognized.contains("20：00"))
                && recognized.contains("抢购"),
            "Windows 原生离线 OCR + 清洗后应精确识别活动时间与意图，实际识别: {recognized}"
        );

        let now = chrono::DateTime::parse_from_rfc3339("2026-11-20T14:00:00+08:00").unwrap();
        let outcome = crate::llm::build_local_passive_suggestion(
            crate::models::TaskSource::PassiveScreen,
            &recognized,
            Some("https://www.bilibili.com/blackboard/activity-demo"),
            Some("B站周年庆活动"),
            12,
            5,
            now,
        )
        .expect("真实 OCR 文本应产出智能分流建议");
        let task = outcome.task.unwrap();
        assert_eq!(task.schedule.schedule_type, crate::models::ScheduleType::Once);
        assert_eq!(
            task.schedule.run_at,
            Some(chrono::DateTime::parse_from_rfc3339("2026-11-25T19:55:00+08:00").unwrap())
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_offline_ocr_recognizes_gemini_quota_reset_and_chat_todo() {
        let w = 1040i32;
        let h = 280i32;

        // 1. Gemini 用量管理 5h 额度刷新 -> 经过离线 OCR + 初筛 + 智能分流生成准点提醒
        let bgra_quota =
            render_banner_bgra("Gemini 用量管理：额度将在 4h 30m 后刷新 Resets in 4h 30m", w, h);
        let text_quota =
            ocr_bgra_buffer(w as u32, h as u32, &bgra_quota).expect("Gemini 额度图 OCR 应成功");
        let sig = crate::sensors::clipboard::prefilter_intent_text(&text_quota, &[], 4000)
            .expect("Gemini 额度刷新 OCR 文本应通过本地初筛");
        assert!(sig.matched_reason.starts_with("quota_refresh:"), "{sig:?}");

        let now = chrono::DateTime::parse_from_rfc3339("2026-11-20T14:00:00+08:00").unwrap();
        let out_quota = crate::llm::build_local_passive_suggestion(
            crate::models::TaskSource::PassiveScreen,
            &text_quota,
            Some("https://aistudio.google.com/usage"),
            Some("用量管理 - Google AI Studio"),
            12,
            5,
            now,
        )
        .expect("Gemini 额度 OCR 文本应产出准点刷新建议");
        let task_quota = out_quota.task.unwrap();
        assert_eq!(task_quota.title, "Gemini 额度刷新提醒");
        assert_eq!(
            task_quota.schedule.run_at,
            Some(chrono::DateTime::parse_from_rfc3339("2026-11-20T18:31:00+08:00").unwrap()),
            "额度刷新应默认延后1分钟提醒（不提前），实际 OCR={text_quota}"
        );

        // 2. 聊天窗口待办信息 -> 经过离线 OCR + 初筛 + 提炼精准待办标题（会议默认提前15分钟 + 准点双提醒）
        let bgra_chat = render_banner_bgra("张三: 明天下午3点半开需求评审会，记得带文档", w, h);
        let text_chat =
            ocr_bgra_buffer(w as u32, h as u32, &bgra_chat).expect("聊天待办图 OCR 应成功");
        let sig_chat = crate::sensors::clipboard::prefilter_intent_text(&text_chat, &[], 4000)
            .expect("聊天待办 OCR 文本应通过本地初筛");
        assert!(
            sig_chat.matched_reason.starts_with("received_todo:")
                || sig_chat.matched_reason.starts_with("weak_kw:"),
            "{sig_chat:?}"
        );

        let out_chat = crate::llm::build_local_passive_suggestion(
            crate::models::TaskSource::PassiveScreen,
            &text_chat,
            None,
            Some("QQ"),
            12,
            5,
            now,
        )
        .expect("聊天待办 OCR 文本应产出会议提前15分钟+准点双提醒");
        let task_chat = out_chat.task.unwrap();
        assert_ne!(task_chat.title, "QQ");
        assert_eq!(
            task_chat.schedule.run_at,
            Some(chrono::DateTime::parse_from_rfc3339("2026-11-21T15:15:00+08:00").unwrap()),
            "实际 OCR={text_chat}"
        );
        assert_eq!(
            task_chat.companion_run_at,
            Some(chrono::DateTime::parse_from_rfc3339("2026-11-21T15:30:00+08:00").unwrap()),
            "实际 OCR={text_chat}"
        );
    }

    #[test]
    fn compute_ocr_target_dims_supports_2x_upscale_within_limit() {
        assert_eq!(compute_ocr_target_dims(1920, 1080, 3840), (3840, 2160));
        assert_eq!(compute_ocr_target_dims(900, 700, 3840), (1800, 1400));
        assert_eq!(compute_ocr_target_dims(2560, 1440, 3840), (3840, 2160));
        assert_eq!(compute_ocr_target_dims(3840, 2160, 3840), (3840, 2160));
    }

    #[cfg(windows)]
    #[test]
    fn windows_offline_ocr_recognizes_dark_mode_gemini_usage_with_2x_upscale() {
        use std::ffi::c_void;
        use windows_sys::Win32::Foundation::RECT;
        use windows_sys::Win32::Graphics::Gdi::{
            CreateCompatibleDC, CreateDIBSection, CreateFontW, CreateSolidBrush, DeleteDC,
            DeleteObject, DrawTextW, FillRect, SelectObject, SetBkMode, SetStretchBltMode,
            SetTextColor, StretchBlt, DIB_RGB_COLORS, DT_LEFT, HALFTONE, HGDIOBJ, SRCCOPY,
            TRANSPARENT,
        };

        let src_w = 1920i32;
        let src_h = 1080i32;
        let (dst_w, dst_h) = compute_ocr_target_dims(src_w, src_h, 3840);
        assert_eq!((dst_w, dst_h), (3840, 2160));

        let src_bmi = win_impl::make_top_down_bmi(src_w, src_h);
        let dst_bmi = win_impl::make_top_down_bmi(dst_w, dst_h);

        let bgra = unsafe {
            let src_dc = CreateCompatibleDC(std::ptr::null_mut());
            let mut src_bits: *mut c_void = std::ptr::null_mut();
            let src_bmp = CreateDIBSection(
                src_dc,
                &src_bmi,
                DIB_RGB_COLORS,
                &mut src_bits,
                std::ptr::null_mut(),
                0,
            );
            assert!(!src_bmp.is_null() && !src_bits.is_null());
            let old_src = SelectObject(src_dc, src_bmp as HGDIOBJ);

            // 使用 COLORREF (0x00BBGGRR)：#131314 -> 0x00141313，#1e1f20 -> 0x00201f1e
            let bg_brush = CreateSolidBrush(0x0014_1313);
            let card_brush = CreateSolidBrush(0x0020_1f1e);
            let full_rc = RECT {
                left: 0,
                top: 0,
                right: src_w,
                bottom: src_h,
            };
            FillRect(src_dc, &full_rc, bg_brush);
            let card1_rc = RECT {
                left: 700,
                top: 240,
                right: 1480,
                bottom: 350,
            };
            let card2_rc = RECT {
                left: 700,
                top: 370,
                right: 1480,
                bottom: 465,
            };
            FillRect(src_dc, &card1_rc, card_brush);
            FillRect(src_dc, &card2_rc, card_brush);

            let face: Vec<u16> = "Microsoft YaHei UI\0".encode_utf16().collect();
            // Win32 CreateFontW 传负高度对应 CSS/GDI+ 等效像素字号（12px/14px/22px）
            let font_h1 = CreateFontW(
                -22, 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 4, 0, face.as_ptr(),
            );
            let font_card = CreateFontW(
                -14, 0, 0, 0, 700, 0, 0, 0, 1, 0, 0, 4, 0, face.as_ptr(),
            );
            let font_small = CreateFontW(
                -12, 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 4, 0, face.as_ptr(),
            );
            SetBkMode(src_dc, TRANSPARENT as i32);

            let draw_line = |font: HGDIOBJ, color: u32, x: i32, y: i32, text: &str| {
                let prev = SelectObject(src_dc, font);
                SetTextColor(src_dc, color);
                let wide: Vec<u16> = text.encode_utf16().collect();
                let mut rc = RECT {
                    left: x,
                    top: y,
                    right: src_w - 40,
                    bottom: src_h - 40,
                };
                DrawTextW(src_dc, wide.as_ptr(), wide.len() as i32, &mut rc, DT_LEFT);
                SelectObject(src_dc, prev);
            };

            draw_line(font_h1 as HGDIOBJ, 0x00e3_e3e3, 700, 110, "用量限额  PRO");
            draw_line(font_card as HGDIOBJ, 0x00e3_e3e3, 720, 260, "当前用量");
            draw_line(font_card as HGDIOBJ, 0x00e3_e3e3, 1380, 260, "已使用 92%");
            draw_line(font_small as HGDIOBJ, 0x00a6_a09a, 720, 316, "重置时间：19:01");
            draw_line(font_card as HGDIOBJ, 0x00e3_e3e3, 720, 388, "每周限额");
            draw_line(font_small as HGDIOBJ, 0x00a6_a09a, 720, 428, "重置时间：11月23日11:01");

            // 2.0x HALFTONE 放大到 dst_dc
            let dst_dc = CreateCompatibleDC(std::ptr::null_mut());
            let mut dst_bits: *mut c_void = std::ptr::null_mut();
            let dst_bmp = CreateDIBSection(
                dst_dc,
                &dst_bmi,
                DIB_RGB_COLORS,
                &mut dst_bits,
                std::ptr::null_mut(),
                0,
            );
            assert!(!dst_bmp.is_null() && !dst_bits.is_null());
            let old_dst = SelectObject(dst_dc, dst_bmp as HGDIOBJ);
            SetStretchBltMode(dst_dc, HALFTONE);
            StretchBlt(
                dst_dc, 0, 0, dst_w, dst_h, src_dc, 0, 0, src_w, src_h, SRCCOPY,
            );

            let byte_len = (dst_w as usize) * (dst_h as usize) * 4;
            let raw_slice = std::slice::from_raw_parts(dst_bits as *const u8, byte_len);
            let mut out = raw_slice.to_vec();
            for px in out.chunks_exact_mut(4) {
                px[3] = 255;
            }

            SelectObject(dst_dc, old_dst);
            DeleteObject(dst_bmp as HGDIOBJ);
            DeleteDC(dst_dc);

            DeleteObject(font_h1 as HGDIOBJ);
            DeleteObject(font_card as HGDIOBJ);
            DeleteObject(font_small as HGDIOBJ);
            DeleteObject(bg_brush as HGDIOBJ);
            DeleteObject(card_brush as HGDIOBJ);
            SelectObject(src_dc, old_src);
            DeleteObject(src_bmp as HGDIOBJ);
            DeleteDC(src_dc);
            out
        };

        let recognized = ocr_bgra_buffer(dst_w as u32, dst_h as u32, &bgra)
            .expect("暗色 2x 放大 OCR 识别应成功");
        assert!(
            recognized.contains("用量限额")
                && (recognized.contains("19:01") || recognized.contains("19：01"))
                && (recognized.contains("11月23日11:01") || recognized.contains("11月23日11：01")),
            "暗色主题 12px 真实 Gemini 用量卡 2x 放大后应识别出重置时间，实际 OCR={recognized}"
        );
    }

    #[test]
    fn chat_process_and_left_sidebar_crop_behave_cleanly() {
        assert!(is_chat_process("QQ.exe"));
        assert!(is_chat_process("WeChat.exe"));
        assert!(is_chat_process("feishu.exe"));
        assert!(!is_chat_process("msedge.exe"));

        // 100x4 图像，前 28 列设为蓝色 10，后 72 列设为绿色 220，裁掉左侧 28% 应全剩 220
        let w = 100u32;
        let h = 4u32;
        let mut buf = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let idx = ((y * w + x) * 4) as usize;
                let val = if x < 28 { 10u8 } else { 220u8 };
                buf[idx] = val;
                buf[idx + 1] = val;
                buf[idx + 2] = val;
                buf[idx + 3] = 255;
            }
        }
        let (nw, nh, cropped) = crop_bgra_left(w, h, &buf, 0.28);
        assert_eq!((nw, nh), (72, 4));
        assert_eq!(cropped.len(), 72 * 4 * 4);
        assert!(cropped.chunks_exact(4).all(|px| px[0] == 220 && px[3] == 255));
    }

    #[test]
    fn crop_margins_and_ocr_column_split_filter_chrome_noise() {
        // 1. 测试左+上联合裁剪：40x40 图像中仅右下角 x>=10 && y>=8 为 200，裁剪 (0.25, 0.20) 应仅余 200
        let w = 40u32;
        let h = 40u32;
        let mut buf = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let v = if x >= 10 && y >= 8 { 200u8 } else { 15u8 };
                let idx = ((y * w + x) * 4) as usize;
                buf[idx] = v;
                buf[idx + 1] = v;
                buf[idx + 2] = v;
                buf[idx + 3] = 255;
            }
        }
        let (cw, ch, out) = crop_bgra_margins(w, h, &buf, 0.25, 0.20);
        assert_eq!((cw, ch), (30, 32));
        assert!(out.chunks_exact(4).all(|px| px[0] == 200));

        // 2. 测试左右分栏单词按水平间隙拆分为独立行
        let words = vec![
            OcrWordBox { text: "新对话".to_string(), x: 16.0, width: 48.0, height: 16.0 },
            OcrWordBox { text: "您的额度将在".to_string(), x: 320.0, width: 96.0, height: 16.0 },
            OcrWordBox { text: "16:01".to_string(), x: 422.0, width: 40.0, height: 16.0 },
            OcrWordBox { text: "重置".to_string(), x: 468.0, width: 32.0, height: 16.0 },
        ];
        let segs = split_ocr_line_words_into_segments(&words);
        assert_eq!(segs.len(), 2, "segs={segs:?}");
        assert_eq!(segs[0], "新对话");
        assert!(segs[1].contains("您的额度将在"));

        // 3. 测试图标乱码过滤与核心正文/时间豁免
        assert!(is_ocr_icon_garbage_line("0口×"));
        assert!(is_ocr_icon_garbage_line("C -0"));
        assert!(is_ocr_icon_garbage_line("‰ °"));
        assert!(!is_ocr_icon_garbage_line("16:01"));
        assert!(!is_ocr_icon_garbage_line("您的 Gemini 用量限额将在 16:01 重置"));
        assert!(!is_ocr_icon_garbage_line("B站 11月25日 20:00 抢购"));

        let normalized = normalize_ocr_lines(&[
            "0口×".to_string(),
            "(。) Gemini 发起新对话 0 ×".to_string(),
            "您的额度将在 16 : 01 重置".to_string(),
            "‰".to_string(),
        ]);
        assert!(!normalized.contains("0口×"), "{normalized}");
        assert!(!normalized.contains('‰'), "{normalized}");
        assert!(normalized.contains("16:01 重置"), "{normalized}");
        assert!(normalized.contains("Gemini 发起新对话"), "{normalized}");
    }
}
