# Capsule Reminder 真机端到端（E2E）测试集

本目录收录了面向 Windows 真机环境的 WebView2 CDP 端到端回归测试脚本，所有测试均使用独立临时目录（`CAPSULE_DATA_DIR` 与 `WEBVIEW2_USER_DATA_FOLDER`），不会读写当前登录用户的 `%APPDATA%\capsule-reminder` 真实数据。

## 前置准备

先构建 Release 二进制（无需安装）：

```powershell
npx --yes @tauri-apps/cli@2 build --bundles nsis
```

默认读取仓库下的 `src-tauri/target/release/capsule-reminder.exe`。如需指定自定义可执行文件路径或截图输出目录，可设置环境变量：

- `CAPSULE_E2E_EXE`：自定义 `capsule-reminder.exe` 路径
- `CAPSULE_E2E_OUT`：测试截图输出目录（默认写入系统临时目录 `capsule-e2e-artifacts`）

## 测试用例一览

| 脚本 | 覆盖范围 |
| --- | --- |
| `test_fullscreen_video_e2e.mjs` | Win32 真机窗口测试：普通最大化窗口零误伤、无边框真全屏视频自动隐藏、退出全屏防抖恢复 |
| `test_v4_calendar_fuzzy_provenance_e2e.mjs` | 日程月历视图、模糊自然语言解析、提醒溯源链接安全校验与点击流转 |
| `test_screen_ocr_e2e.mjs` | Windows 离线 OCR 截屏识别、被动发现卡片防疲劳去重与弹窗交互 |

## 运行方式

```powershell
node tests/e2e/test_fullscreen_video_e2e.mjs
node tests/e2e/test_v4_calendar_fuzzy_provenance_e2e.mjs
node tests/e2e/test_screen_ocr_e2e.mjs
```
