# Capsule Reminder 浏览器伴侣扩展（v0.2.4 · Manifest V3）

本扩展运行于 Chrome / Edge，与本机运行的 Capsule Reminder 桌面端安全配对通信（仅限 `http://127.0.0.1` 本地回环地址）。

## 核心组件与架构

- `background.js`（Manifest V3 Service Worker）：按需代发本地回环接口请求并透传 `X-Capsule-Token`，彻底隔离网页上下文与桌面端令牌；不长期常驻轮询外部网络。
- `popup.html` / `popup.js`：浏览器工具栏快捷面板，点击扩展图标即可：
  - 输入自然语言口令一键创建提醒（`/api/v1/quick_nl`）；
  - 一键盯梢当前网页价格/发售变化（自动提取直达商城或目标 URL）；
  - 实时查看桌面端运行状态与即将触发提醒。
- `content.js`：在前台页面停留达标（默认 8 秒）且标题/可见正文命中意图特征时本地提取摘要（10 分钟去重缓存），并自动抽取嵌套电商直达链接。
- `defaults.js`：由桌面端每次更新配置或端口/Token 时自动写入最新默认连接信息，加载扩展即可免手填配对。
- `options.html` / `options.js`：支持自定义监听端口、鉴权 Token、停留秒数与自定义意图关键词，并测试连接。

## 安装与配置方法（Chrome / Edge）

1. 打开 `chrome://extensions/` 或 `edge://extensions/`；
2. 打开右上角 **「开发者模式」**；
3. 点击 **「加载已解压的扩展程序」**，选择 Capsule Reminder 自动释放的 `companion-extension` 目录（在桌面端 **「设置 → 智能感知与提醒 → 打开伴侣扩展目录」** 一键直达，或在便携压缩包根目录中查找）；
4. 如修改过桌面端监听端口或重新生成了 Token，右键扩展图标 → **「扩展程序选项」** 修改后点击 **「测试连接」** 即可。
