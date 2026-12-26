# Capsule Reminder 真机端到端（E2E）测试集

本目录收录了面向 Windows 真机环境的 WebView2 CDP 端到端回归测试脚本，所有测试均使用独立临时目录（`CAPSULE_DATA_DIR` 与 `WEBVIEW2_USER_DATA_FOLDER`），不会读写当前登录用户的 `%APPDATA%\capsule-reminder` 真实数据。

## 前置准备

先构建 Release 二进制（无需安装）：

```powershell
$qa = Join-Path $PWD "src-tauri/target/qa140"
cargo build --manifest-path src-tauri/Cargo.toml --release --features custom-protocol --target-dir "$qa/build"
$env:CAPSULE_E2E_EXE = "$qa/build/release/capsule-reminder.exe"
$env:CAPSULE_E2E_OUT = "$qa/out"
New-Item -ItemType Directory -Path $env:CAPSULE_E2E_OUT -Force
```

默认读取仓库下的 `src-tauri/target/release/capsule-reminder.exe`。如需指定自定义可执行文件路径或截图输出目录，可设置环境变量：

- `CAPSULE_E2E_EXE`：自定义 `capsule-reminder.exe` 路径
- `CAPSULE_E2E_OUT`：测试截图输出目录（默认写入系统临时目录 `capsule-e2e-artifacts`）

## 测试用例一览

| 脚本 | 覆盖范围 |
| --- | --- |
| `test_delivery.mjs` | 启动投递、免打扰、游戏和全屏延后、番茄钟继续运行 |
| `test_core.mjs` | 本地解析、任务与队列、延后、桌宠存档、日历和全量备份 |
| `test_hidden.mjs` | 手动隐藏时停止输入检测，后台调度仍可触发 |
| `test_recovery.mjs` | 异常退出恢复、快照回滚、五项自检、旧计时器迁移、只读故障及八路到期 |
| `bench_memory.mjs` | Windows 主进程和全部 WebView2 后代的工作集与私有字节，含五分钟静置 |
| `test_fullscreen_video_e2e.mjs` | Win32 真机窗口测试：普通最大化窗口零误伤、无边框真全屏视频自动隐藏、退出全屏防抖恢复 |
| `test_v4_calendar_fuzzy_provenance_e2e.mjs` | 日程月历视图、模糊自然语言解析、提醒溯源链接安全校验与点击流转 |
| `test_screen_ocr_e2e.mjs` | Windows 离线 OCR 截屏识别、被动发现卡片防疲劳去重与弹窗交互 |

## 运行方式

```powershell
node tests/alert_queue.mjs
node tests/e2e/test_delivery.mjs
node tests/e2e/test_core.mjs
node tests/e2e/test_hidden.mjs
node tests/e2e/test_recovery.mjs
node tests/e2e/test_fullscreen_video_e2e.mjs
node tests/e2e/test_v4_calendar_fuzzy_provenance_e2e.mjs
node tests/e2e/test_screen_ocr_e2e.mjs
node tests/e2e/bench_memory.mjs
```

需要可交互的 Windows 桌面和带内置 WebSocket 的 Node.js。按顺序运行，避免全屏、OCR 和基准脚本争用前台窗口。基准使用仓库图标构造 15 层桌宠，用 Tauri 输入事件回放模拟持续互动，在恢复后静置 300 秒。原始逐进程样本写入输出目录的 `memory.json`。
