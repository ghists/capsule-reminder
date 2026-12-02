# 轻量级本地智能提醒与自动化启动胶囊（Capsule Reminder）技术规格书

## 1. 项目定位与核心目标

开发一款**极轻量、纯本地运行、贴边胶囊形态**的桌面提醒与自动化启动工具。

* **核心定位**：不作为重度干活主力，只负责**准点提醒、自动打开（软件/网页/文件夹）、按需拉起外部 Agent/脚本**。
* **核心解耦原则**：完全独立于 Harness 等主程序运行。主程序关闭时，本工具依然在系统后台常驻并准点触发任务；仅在任务明确需要 Agent 介入时，以无头（Headless）子进程方式懒加载拉起，执行完即回收。
* **资源约束**：常驻待机内存控制在 **15~30 MB** 以内，待机 CPU 占用趋近于 0%，安装包体积小于 10 MB。
* **零日常 Token 消耗**：大模型仅在“自然语言创建/修改规则”时调用一次，将其编译为结构化 JSON 落盘；日常调度与静态触发 0 Token 消耗。

---

## 2. 技术栈选型

* **桌面框架**：**Tauri v2**（Rust 后端 + 原生 WebView）
* **前端技术**：**Vanilla HTML + CSS + ES Module JS**（禁止引入 React/Vue/Tailwind 等重型构建链，保持极致轻量与皮肤系统零耦合）
* **后端核心（Rust Crates）**：
  * 异步运行时：`tokio`
  * 定时解析：`cron` + `chrono`
  * 本地存储：`serde` + `serde_json`（MVP 阶段采用原子写入的本地 JSON 文件，预留平滑迁移至 `rusqlite` 的 Trait 接口）
  * HTTP 请求（调大模型）：`reqwest`（rustls-tls）
  * 跨平台打开资源：`opener`
  * 系统通知与托盘：`tauri-plugin-notification`、`tauri-plugin-global-shortcut`、`tauri-plugin-autostart`、Tauri 原生 TrayIcon

---

## 3. 目录结构规范

```text
capsule-reminder/
├── src-tauri/
│   ├── Cargo.toml
│   ├── tauri.conf.json          # 无边框、透明、置顶、不占任务栏配置
│   └── src/
│       ├── main.rs              # 入口与 Tauri 插件注册
│       ├── config.rs            # 应用配置（LLM API、热键、当前皮肤、贴边位置）
│       ├── models.rs            # Task / Action / Schedule / SkinManifest 数据结构
│       ├── storage.rs           # 本地任务与配置持久化（原子写入）
│       ├── scheduler.rs         # 后台定时轮询引擎 + 休眠漏跑补发逻辑
│       ├── executor.rs          # 三类动作执行器（notify / open / launch）
│       ├── llm.rs               # OpenAI 兼容接口调用 + Prompt + JSON 校验
│       ├── skin.rs              # 皮肤目录扫描、manifest 解析、安全降级
│       └── commands.rs          # 暴露给前端的 Tauri IPC Commands
└── src/                         # 纯静态前端
    ├── index.html               # 极简胶囊 DOM（含皮肤媒体插槽）
    ├── base.css                 # 布局骨架与基础过渡动画（不写死颜色）
    ├── app.js                   # 状态机、IPC 交互、斜杠指令解析
    └── default-skin/            # 内置兜底皮肤（打包进应用，不可删除）
        ├── manifest.json
        └── theme.css
```

**用户本地数据目录结构**（运行期自动初始化，路径为系统标准 AppData 目录，如 `%APPDATA%/capsule-reminder/` 或 `~/Library/Application Support/capsule-reminder/`）：

```text
<APP_DATA_DIR>/
├── config.json                  # 用户配置
├── tasks.json                   # 任务列表与执行状态
└── skins/                       # 扩展皮肤目录
    ├── default/                 # 首次启动自动释放的默认皮肤副本
    └── <custom_skin_id>/        # 用户自行放入的皮肤包
        ├── manifest.json
        ├── theme.css
        └── assets/              # 可选：待机/提醒动图(WebP/APNG)、音效(MP3/WAV)
```

---

## 4. 核心数据协议（JSON Schema）

### 4.1 任务规则模型（`tasks.json`）

支持单次触发与 Cron 循环，支持一条任务串联多个动作（`actions` 数组）：

```json
{
  "id": "uuid-v4",
  "title": "晚间创作准备",
  "enabled": true,
  "schedule": {
    "type": "cron",
    "expr": "0 20 * * 1-5",
    "run_at": null,
    "timezone": "local",
    "missed_policy": "skip"
  },
  "actions": [
    {
      "type": "notify",
      "message": "20:00 了，开始今天的剪辑与脚本整理",
      "sound": true
    },
    {
      "type": "open",
      "target": "https://aistudio.google.com"
    },
    {
      "type": "launch",
      "target": "harness",
      "args": ["run", "--headless", "--prompt", "检查今日待办并生成简报"],
      "cwd": null,
      "detached": true
    }
  ],
  "state": {
    "created_at": "2026-11-19T14:00:00+09:00",
    "last_run_at": null,
    "next_run_at": "2026-11-19T20:00:00+09:00",
    "snooze_until": null
  }
}
```

**字段约束**：

* `schedule.type`：枚举 `"once"`（使用 `run_at` ISO-8601 时间戳）或 `"cron"`（使用 5 位标准 Cron 表达式 `min hour dom month dow`，后端统一补全秒位以适配 Rust `cron` crate）。
* `schedule.missed_policy`：枚举 `"skip"`（错过即跳过，适用于高频/日常提醒）或 `"catch_up_once"`（开机或休眠唤醒后若发现错过，立即补发一次并更新 `last_run_at`）。
* `actions[].type`：仅限 `"notify"` | `"open"` | `"launch"`。

### 4.2 应用配置模型（`config.json`）

```json
{
  "llm": {
    "base_url": "https://api.openai.com/v1",
    "api_key": "",
    "model": "gpt-4o-mini",
    "timeout_secs": 15
  },
  "ui": {
    "dock_edge": "right",
    "hotkey": "Alt+Space",
    "active_skin": "default",
    "auto_collapse_ms": 3000
  },
  "system": {
    "autostart": true,
    "poll_interval_secs": 10
  }
}
```

---

## 5. 功能模块详细设计

### 5.1 悬浮窗交互与状态机（UI/UX）

窗口属性（`tauri.conf.json`）：

* `decorations: false`、`transparent: true`、`alwaysOnTop: true`、`skipTaskbar: true`、`resizable: false`。
* 窗口定位在主屏幕右侧边缘垂直居中（或按 `dock_edge` 配置），通过调整窗口尺寸与 CSS `transform` 实现丝滑贴边显隐；在 `idle` 态时仅保留边缘 4~6px 可触发区域，避免遮挡桌面点击。

前端根节点 `#capsule` 维护唯一状态属性 `data-state`，包含 4 个互斥状态：

1. **`idle`（贴边静默态）**
   * 紧贴屏幕边缘，仅露出一道细条（默认 `4px` 宽，半透明）。
   * 鼠标悬停超过 `150ms` 或按下全局热键（默认 `Alt+Space`）进入 `expand` 态。
2. **`expand`（输入与预览态）**
   * 胶囊向内平滑展开（宽约 `320px`）。
   * 顶部为自然语言输入框（自动聚焦），支持直接输入自然语言或内置斜杠指令：
     * `/list`：查看全部任务并支持开关/删除
     * `/skin <id>`：热切换皮肤
     * `/settings`：打开极简配置面板（配置 LLM Base URL / Key / Model / 热键）
   * 输入框下方默认仅展示**即将触发的最近 3 条任务**及倒计时。
   * 窗口失焦（`blur`）或按 `Esc` 键立即收回 `idle` 态。
3. **`alert`（提醒触发态）**
   * 任务命中 `notify` 动作时，胶囊主动滑出并置顶显示提醒标题与正文（同时触发系统原生通知兜底与可选音效）。
   * 提供两个操作按钮：**`知道了`**（关闭并回 `idle`）、**`延后 10 分钟`**（写入 `snooze_until` 并回 `idle`）。
4. **`launch`（自动化执行反馈态）**
   * 任务命中 `open` 或 `launch` 动作时，胶囊短暂滑出显示执行反馈（例如 `已自动打开：aistudio.google.com` 或 `已拉起：harness`）。
   * 默认 `3 秒`（`auto_collapse_ms`）后自动收回 `idle` 态；若执行失败，停留并显示简短错误信息。

### 5.2 大模型规则编译器（`llm.rs`）

* **调用时机**：仅在用户输入非 `/` 开头的自然语言并回车时触发。
* **System Prompt 要求**：
  * 注入当前本地精确时间（含星期几与时区），防止相对时间（如“明早9点”、“20分钟后”、“下周三”）解析偏移。
  * 强制要求返回严格符合 4.1 节规范的纯 JSON（开启 `response_format: { "type": "json_object" }` 兼容模式，同时后端做 Markdown 代码块剥离兜底）。
* **二次校验与回显**：
  * Rust 后端解析返回的 JSON，使用 `cron` crate 严格校验表达式合法性。
  * 计算并向前端回显**未来 3 次具体触发时间**，用户在胶囊内按 `Enter` 确认后才正式写入 `tasks.json` 激活（或提供配置项支持“免确认直接保存”）。

### 5.3 后台调度与漏跑补发引擎（`scheduler.rs`）

* Rust 后台独立 `tokio::spawn` 任务，每 `10 秒`（可配置）扫描一次 `tasks.json` 中 `enabled == true` 的任务。
* **到期判定**：
  * 若存在 `snooze_until` 且 `now >= snooze_until`，触发提醒并清空 `snooze_until`。
  * 否则对比 `now >= next_run_at`。
* **休眠/关机漏跑处理**：
  * 判定阈值：若 `now - next_run_at > 60s`（判定为系统曾休眠或程序未运行）：
    * `missed_policy == "skip"`：不执行动作，直接重新计算大于 `now` 的下一个 `next_run_at` 并持久化。
    * `missed_policy == "catch_up_once"`：立即执行一次动作，更新 `last_run_at = now`，并重新计算下一个 `next_run_at`（单次任务 `once` 执行后将 `enabled` 设为 `false`）。

### 5.4 三类动作执行器（`executor.rs`）

按任务 `actions` 数组顺序异步执行，互不阻塞：

1. **`notify`**：通过 Tauri Event (`capsule://alert`) 唤醒前端胶囊进入 `alert` 态，同时调用 `tauri-plugin-notification` 发送系统级通知。
2. **`open`**：调用 `opener::open(&action.target)`，自动适配 URL、本地文件夹路径、本地文档或可执行文件。
3. **`launch`**：使用 `std::process::Command::new(&action.target).args(&action.args)` 异步派生子进程：
   * Windows 下需设置 `CREATE_NO_WINDOW`（`0x08000000`）标志，避免弹出黑框控制台窗口。
   * 默认 `detached: true`（拉起即撒手，不阻塞调度器）；通过 Tauri Event (`capsule://launch`) 向前端推送启动成功/失败回执。

---

## 6. 皮肤系统预留规范（`skin.rs` + 前端钩子）

设计目标：**零性能损耗、热切换、损坏自动降级**，支持从纯色主题到动态角色立绘/自定义音效的无缝扩展。

### 6.1 皮肤清单协议（`manifest.json`）

```json
{
  "id": "default",
  "name": "极简暗夜",
  "version": "1.0.0",
  "layout": {
    "edge_width": "4px",
    "capsule_radius": "16px"
  },
  "assets": {
    "avatar_idle": "",
    "avatar_alert": "",
    "sound_notify": "",
    "sound_launch": ""
  }
}
```

### 6.2 前端必须预留的 3 个钩子

1. **CSS 变量契约（`theme.css`）**：
   `base.css` 中所有视觉属性必须引用以下变量，禁止硬编码颜色或阴影：
   ```css
   :root {
     --edge-color: rgba(99, 102, 241, 0.78);
     --capsule-bg: rgba(24, 24, 27, 0.85);
     --capsule-blur: 14px;
     --capsule-border: rgba(255, 255, 255, 0.12);
     --text-primary: #f4f4f5;
     --text-secondary: #a1a1aa;
     --accent-color: #818cf8;
     --danger-color: #f87171;
   }
   ```
2. **状态属性选择器**：
   通过 `#capsule[data-state="idle" | "expand" | "alert" | "launch"]` 允许皮肤包在 `theme.css` 中覆盖任意状态的动效、边框光晕与排版。
3. **懒加载媒体插槽**：
   HTML 中预留 `<div id="skin-avatar-slot" hidden></div>` 和 `<audio id="skin-audio"></audio>`：
   * 若 `manifest.json` 中对应资源路径为空，保持 `hidden`，**零 DOM/显存开销**。
   * 若配置了本地图片/动图（WebP/APNG/GIF），通过 Tauri `convertFileSrc` 映射为 `asset://` URL，仅在进入 `expand` 或 `alert` 态时加载显示，退回 `idle` 态时隐藏。

### 6.3 后端安全兜底

* Rust 侧提供 `list_skins`、`get_active_skin`、`set_active_skin(id)` 三个 IPC 命令。
* 加载皮肤时若目录不存在或 `manifest.json` 解析报错，记录日志并**静默降级至内置 `default` 皮肤**，严禁影响调度与提醒主流程。
* 系统托盘右键菜单需包含：显示/隐藏胶囊、切换皮肤子菜单、开机自启开关、打开数据目录、退出程序。

---

## 7. 前后端 IPC 接口清单（`commands.rs`）

| Command 名称 | 参数 | 返回值 | 说明 |
| --- | --- | --- | --- |
| `parse_natural_language` | `input: String` | `ParsedTaskPreview` | 调用 LLM 解析自然语言，返回任务 JSON 及未来 3 次触发时间 |
| `save_task` | `task: Task` | `Task` | 校验并持久化新任务或更新任务 |
| `list_tasks` | 无 | `Vec<Task>` | 获取全部任务（按 `next_run_at` 升序） |
| `toggle_task` | `id: String, enabled: bool` | `()` | 启用/禁用指定任务 |
| `delete_task` | `id: String` | `()` | 删除任务 |
| `snooze_task` | `id: String, minutes: u32` | `()` | 将提醒延后指定分钟 |
| `get_config` / `save_config` | `Config` | `Config` | 读写 LLM、热键、贴边与自启配置 |
| `list_skins` / `set_active_skin` | `skin_id: String` | `SkinPayload` | 扫描皮肤目录并热切换皮肤 |

---

## 8. 分阶段交付与验收标准（给 Agent 的执行指令）

请按以下 4 个里程碑分步实现，每步确保编译通过后再推进下一步：

1. **M1：脚手架与贴边胶囊外壳**
   * 初始化 Tauri v2 项目，配置无边框、透明、置顶、不占任务栏、系统托盘与全局热键。
   * 实现 `idle` / `expand` 贴边滑入滑出交互与失焦自动收回。
2. **M2：本地调度器与三类动作执行器**
   * 实现 `tasks.json` 原子读写、`scheduler.rs` 定时轮询、`missed_policy` 漏跑处理。
   * 跑通 `notify`（胶囊 `alert` 态 + 系统通知 + 延后 10 分钟）、`open`、`launch`（无黑框后台拉起外部命令）。
3. **M3：大模型接入与自然语言创建闭环**
   * 实现 OpenAI 兼容接口调用、当前时间注入、Cron 合法性校验与未来 3 次触发时间回显确认。
   * 实现 `/list`、`/settings` 极简内置指令。
4. **M4：皮肤系统预留与打包验证**
   * 落地 `skins/` 目录初始化、默认皮肤、`manifest.json` 解析、`asset://` 映射、`/skin` 热切换与损坏降级。
   * **最终验收**：关闭所有外部主程序（如 Harness），验证本应用在待机态内存占用低、定时提醒准点滑出、能自动打开网页/软件并无黑框拉起外部 CLI，且切换/损坏皮肤不影响核心功能。
