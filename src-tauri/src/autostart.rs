//! Windows 开机自启（稳定 + 迅速）
//!
//! 旧方案依赖 `HKCU\...\Run` 注册表项：受 Explorer「启动延迟」(StartupDelay) 影响、与其它十几个
//! 自启程序排队低优先级串行拉起，且写入的路径未加引号（含空格时解析不稳定）。
//!
//! 新方案优先注册「任务计划程序 · 当前用户登录触发」任务：
//! - 用户登录即触发，不受 Run 启动延迟排队影响；
//! - 进程优先级 4（正常），不受电池供电限制，无执行时长上限；
//! - 带引号的绝对路径 + `--autostart` 参数，工作目录指向程序所在目录；
//! - 每次启动后台自愈（程序被移动/覆盖安装后自动修正路径）。
//!
//! 若任务计划注册失败（策略受限等），自动回退写入带引号路径的 HKCU Run 项。

pub const TASK_NAME: &str = "CapsuleReminderAutostart";
pub const RUN_VALUE_NAME: &str = "Capsule Reminder";
pub const AUTOSTART_ARG: &str = "--autostart";

/// 当前进程是否由开机自启拉起
pub fn is_autostart_launch() -> bool {
    std::env::args().any(|a| a == AUTOSTART_ARG)
}

/// 测试 / 便携隔离运行（指定了独立数据目录）时绝不触碰系统级自启配置，避免误删用户真实自启项
pub fn is_isolated_instance() -> bool {
    std::env::var_os("CAPSULE_DATA_DIR")
        .map(|v| !v.is_empty())
        .unwrap_or(false)
}

fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

/// 生成「当前用户登录即启动」计划任务 XML（纯函数，便于单测）
pub fn build_logon_task_xml(exe_path: &str, work_dir: &str, user_id: &str) -> String {
    let exe = xml_escape(exe_path);
    let dir = xml_escape(work_dir);
    let user = xml_escape(user_id);
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Description>Capsule Reminder 登录后立即启动（由应用自动维护）</Description>
  </RegistrationInfo>
  <Triggers>
    <LogonTrigger>
      <Enabled>true</Enabled>
      <UserId>{user}</UserId>
    </LogonTrigger>
  </Triggers>
  <Principals>
    <Principal id="Author">
      <UserId>{user}</UserId>
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>LeastPrivilege</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowHardTerminate>true</AllowHardTerminate>
    <StartWhenAvailable>true</StartWhenAvailable>
    <RunOnlyIfNetworkAvailable>false</RunOnlyIfNetworkAvailable>
    <IdleSettings>
      <StopOnIdleEnd>false</StopOnIdleEnd>
      <RestartOnIdle>false</RestartOnIdle>
    </IdleSettings>
    <AllowStartOnDemand>true</AllowStartOnDemand>
    <Enabled>true</Enabled>
    <Hidden>false</Hidden>
    <RunOnlyIfIdle>false</RunOnlyIfIdle>
    <WakeToRun>false</WakeToRun>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>4</Priority>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>"{exe}"</Command>
      <Arguments>{arg}</Arguments>
      <WorkingDirectory>{dir}</WorkingDirectory>
    </Exec>
  </Actions>
</Task>
"#,
        arg = AUTOSTART_ARG,
    )
}

/// 带引号的 Run 注册表命令行（回退方案）
pub fn build_run_command_line(exe_path: &str) -> String {
    format!("\"{exe_path}\" {AUTOSTART_ARG}")
}

#[cfg(windows)]
mod win {
    use super::*;
    use std::os::windows::process::CommandExt;
    use std::process::Command;
    use std::sync::Mutex;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";

    static SYNC_LOCK: Mutex<()> = Mutex::new(());

    fn run_hidden(program: &str, args: &[&str]) -> Result<(), String> {
        let out = Command::new(program)
            .args(args)
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("无法执行 {program}: {e}"))?;
        if out.status.success() {
            Ok(())
        } else {
            Err(format!(
                "{program} 退出码 {:?}: {}",
                out.status.code(),
                String::from_utf8_lossy(&out.stderr).trim()
            ))
        }
    }

    pub fn query_enabled() -> Result<bool, String> {
        let output = Command::new("schtasks.exe")
            .args(["/Query", "/TN", TASK_NAME, "/XML"])
            .creation_flags(CREATE_NO_WINDOW).output()
            .map_err(|e| format!("无法查询计划任务：{e}"))?;
        if !output.status.success() {
            return Err("未查到自启计划任务或无读取权限".into());
        }
        // 仅匹配 XML 中的 ASCII 标签，不输出用户名或启动路径。
        let xml = String::from_utf8_lossy(&output.stdout).replace('\0', "");
        if !xml.contains("<LogonTrigger>") || !xml.contains(AUTOSTART_ARG) {
            return Err("计划任务缺少登录触发器或启动参数".into());
        }
        Ok(!xml.contains("<Enabled>false</Enabled>"))
    }

    fn current_user_id() -> String {
        let user = std::env::var("USERNAME").unwrap_or_default();
        match std::env::var("USERDOMAIN") {
            Ok(domain) if !domain.trim().is_empty() => format!("{domain}\\{user}"),
            _ => user,
        }
    }

    fn register_logon_task(exe: &str, dir: &str) -> Result<(), String> {
        let xml = build_logon_task_xml(exe, dir, &current_user_id());
        // schtasks /XML 要求 UTF-16 LE（带 BOM）
        let mut bytes: Vec<u8> = vec![0xFF, 0xFE];
        for unit in xml.encode_utf16() {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
        let xml_path = std::env::temp_dir().join(format!(
            "capsule_reminder_autostart_{}.xml",
            std::process::id()
        ));
        std::fs::write(&xml_path, bytes).map_err(|e| format!("写入任务 XML 失败: {e}"))?;
        let xml_path_str = xml_path.to_string_lossy().to_string();
        let res = run_hidden(
            "schtasks.exe",
            &["/Create", "/TN", TASK_NAME, "/XML", &xml_path_str, "/F"],
        );
        let _ = std::fs::remove_file(&xml_path);
        res
    }

    fn delete_logon_task() {
        let _ = run_hidden("schtasks.exe", &["/Delete", "/TN", TASK_NAME, "/F"]);
    }

    fn write_run_value(exe: &str) -> Result<(), String> {
        let cmd = build_run_command_line(exe);
        run_hidden(
            "reg.exe",
            &["add", RUN_KEY, "/v", RUN_VALUE_NAME, "/t", "REG_SZ", "/d", &cmd, "/f"],
        )
    }

    fn delete_run_value() {
        let _ = run_hidden("reg.exe", &["delete", RUN_KEY, "/v", RUN_VALUE_NAME, "/f"]);
    }

    pub fn apply_blocking(enabled: bool) -> Result<&'static str, String> {
        let _guard = SYNC_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        if !enabled {
            delete_logon_task();
            delete_run_value();
            return Ok("disabled");
        }
        let exe = std::env::current_exe().map_err(|e| format!("无法获取程序路径: {e}"))?;
        let exe_str = exe.to_string_lossy().to_string();
        let dir_str = exe
            .parent()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default();
        match register_logon_task(&exe_str, &dir_str) {
            Ok(()) => {
                // 任务计划已接管：清理旧 Run 项，避免登录时重复拉起与排队延迟
                delete_run_value();
                Ok("scheduled_task")
            }
            Err(task_err) => {
                eprintln!("[autostart] 注册登录计划任务失败，回退 Run 注册表: {task_err}");
                write_run_value(&exe_str)?;
                Ok("run_registry")
            }
        }
    }
}

/// 同步开机自启（后台线程执行，绝不阻塞 UI 与启动流程）
pub fn scheduled_autostart_enabled() -> Result<bool, String> {
    #[cfg(windows)]
    { win::query_enabled() }
    #[cfg(not(windows))]
    { Err("此系统没有 Windows 计划任务".into()) }
}

pub fn sync_in_background(enabled: bool) {
    if is_isolated_instance() {
        return;
    }
    #[cfg(windows)]
    std::thread::spawn(move || match win::apply_blocking(enabled) {
        Ok(mode) => eprintln!("[autostart] 已同步开机自启 enabled={enabled} via {mode}"),
        Err(e) => eprintln!("[autostart] 同步开机自启({enabled})失败: {e}"),
    });
    #[cfg(not(windows))]
    let _ = enabled;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logon_task_xml_quotes_path_escapes_and_sets_fast_priority() {
        let xml = build_logon_task_xml(
            r"G:\all\A&B Tools\capsule-reminder.exe",
            r"G:\all\A&B Tools",
            r"PC\ghist",
        );
        assert!(xml.contains(r#"<Command>"G:\all\A&amp;B Tools\capsule-reminder.exe"</Command>"#));
        assert!(xml.contains(r"<WorkingDirectory>G:\all\A&amp;B Tools</WorkingDirectory>"));
        assert!(xml.contains("<Arguments>--autostart</Arguments>"));
        assert!(xml.contains(r"<UserId>PC\ghist</UserId>"));
        assert!(xml.contains("<LogonTrigger>"));
        assert!(!xml.contains("<Delay>"));
        assert!(xml.contains("<Priority>4</Priority>"));
        assert!(xml.contains("<DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>"));
        assert!(xml.contains("<ExecutionTimeLimit>PT0S</ExecutionTimeLimit>"));
        assert!(xml.contains("<RunLevel>LeastPrivilege</RunLevel>"));
    }

    #[test]
    fn run_command_line_is_quoted_with_autostart_flag() {
        assert_eq!(
            build_run_command_line(r"G:\all\ai\Capsule Reminder\capsule-reminder.exe"),
            r#""G:\all\ai\Capsule Reminder\capsule-reminder.exe" --autostart"#
        );
    }
}
