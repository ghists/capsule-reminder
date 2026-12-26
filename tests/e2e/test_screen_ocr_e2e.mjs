import {focusScript} from "./isolated.mjs";
import assert from "node:assert/strict";
import { execSync, spawn } from "node:child_process";
import fs from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const SCRATCH_DIR = process.env.CAPSULE_E2E_OUT || path.join(os.tmpdir(), "capsule-e2e-artifacts");
const EXE_PATH = process.env.CAPSULE_E2E_EXE || path.resolve(__dirname, "../../src-tauri/target/release/capsule-reminder.exe");

function sleep(ms) {
  return new Promise((r) => setTimeout(r, ms));
}

function getFreePort() {
  return new Promise((resolve, reject) => {
    const srv = net.createServer();
    srv.listen(0, "127.0.0.1", () => {
      const port = srv.address().port;
      srv.close(() => resolve(port));
    });
    srv.on("error", reject);
  });
}

class CdpClient {
  constructor(wsUrl, name) {
    this.wsUrl = wsUrl;
    this.name = name;
    this.nextId = 1;
    this.pending = new Map();
    this.errors = [];
    this.ws = null;
  }

  async connect() {
    this.ws = new WebSocket(this.wsUrl);
    await new Promise((resolve, reject) => {
      this.ws.addEventListener("open", resolve, { once: true });
      this.ws.addEventListener("error", reject, { once: true });
    });
    this.ws.addEventListener("message", (ev) => {
      const msg = JSON.parse(ev.data.toString());
      if (msg.id && this.pending.has(msg.id)) {
        const { resolve, reject } = this.pending.get(msg.id);
        this.pending.delete(msg.id);
        if (msg.error) {
          reject(new Error(`${this.name} CDP error: ${JSON.stringify(msg.error)}`));
        } else {
          resolve(msg.result);
        }
      } else if (msg.method === "Runtime.exceptionThrown") {
        this.errors.push(
          `[Exception] ${msg.params?.exceptionDetails?.text || ""} ${msg.params?.exceptionDetails?.exception?.description || ""}`,
        );
      } else if (
        msg.method === "Runtime.consoleAPICalled" &&
        msg.params?.type === "error"
      ) {
        this.errors.push(
          `[ConsoleError] ${(msg.params.args || []).map((a) => a.value ?? a.description).join(" ")}`,
        );
      }
    });
    await this.send("Runtime.enable");
    await this.send("Page.enable");
  }

  send(method, params = {}) {
    const id = this.nextId++;
    return new Promise((resolve, reject) => {
      this.pending.set(id, { resolve, reject });
      this.ws.send(JSON.stringify({ id, method, params }));
    });
  }

  async eval(expression) {
    const res = await this.send("Runtime.evaluate", {
      expression,
      awaitPromise: true,
      returnByValue: true,
    });
    if (res.exceptionDetails) {
      throw new Error(
        `${this.name} eval exception: ${res.exceptionDetails.text} ${res.exceptionDetails.exception?.description || ""}`,
      );
    }
    return res.result?.value;
  }

  async screenshot(filePath, transparent = false) {
    if (transparent) {
      await this.send("Emulation.setDefaultBackgroundColorOverride", {
        color: { r: 0, g: 0, b: 0, a: 0 },
      });
    }
    const res = await this.send("Page.captureScreenshot", {
      format: "png",
      fromSurface: true,
    });
    fs.writeFileSync(filePath, Buffer.from(res.data, "base64"));
  }

  async mouseMove(x, y) {
    await this.send("Input.dispatchMouseEvent", {
      type: "mouseMoved",
      x,
      y,
      button: "none",
    });
  }

  async click(x, y) {
    await this.mouseMove(x, y);
    await this.send("Input.dispatchMouseEvent", {
      type: "mousePressed",
      x,
      y,
      button: "left",
      clickCount: 1,
    });
    await sleep(30);
    await this.send("Input.dispatchMouseEvent", {
      type: "mouseReleased",
      x,
      y,
      button: "left",
      clickCount: 1,
    });
  }

  async clickSelector(selector) {
    const box = await this.eval(`(() => {
      const el = document.querySelector(${JSON.stringify(selector)});
      if (!el) return null;
      el.scrollIntoView({ block: 'center', behavior: 'instant' });
      const r = el.getBoundingClientRect();
      return { x: r.left + r.width / 2, y: r.top + r.height / 2, w: r.width, h: r.height };
    })()`);
    assert(box && box.w > 0 && box.h > 0, `元素不可点击或不存在: ${selector}`);
    await this.click(box.x, box.y);
  }

  close() {
    try {
      this.ws?.close();
    } catch {}
  }
}

async function listCdpTargets(port) {
  const res = await fetch(`http://127.0.0.1:${port}/json`);
  return await res.json();
}

async function waitCdpTarget(port, predicate, timeoutMs = 14000) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    try {
      const list = await listCdpTargets(port);
      const hit = list.find(predicate);
      if (hit) return hit;
    } catch {}
    await sleep(150);
  }
  return null;
}

function measureWorkingSetMiB(pid) {
  try {
    const wsRaw = execSync(
      `powershell -NoProfile -Command "(Get-Process -Id ${pid}).WorkingSet64"`,
      { encoding: "utf8" },
    ).trim();
    const wsBytes = Number(wsRaw);
    if (Number.isFinite(wsBytes) && wsBytes > 0) {
      return Number((wsBytes / (1024 * 1024)).toFixed(2));
    }
  } catch {}
  return null;
}

async function main() {
  fs.mkdirSync(SCRATCH_DIR, { recursive: true });
  const dataDir = fs.mkdtempSync(path.join(os.tmpdir(), "capsule_screen_ocr_"));
  const wv2Dir = path.join(dataDir, "wv2");
  const cdpPort = await getFreePort();
  const ingestPort = await getFreePort();
  const E2E_TOKEN = "e2e-ocr-secret-token";
  const authHeaders = {
    "Content-Type": "application/json",
    "X-Capsule-Token": E2E_TOKEN,
  };
  const postSuggest = async (body) =>
    (
      await fetch(`http://127.0.0.1:${ingestPort}/api/v1/suggest`, {
        method: "POST",
        headers: authHeaders,
        body: JSON.stringify(body),
      })
    ).json();

  // 零配置（无 LLM API Key）隔离环境，验证下载即用 + 0 Token 本地智能分流
  const cfg = {
    llm: {
      base_url: "https://api.openai.com/v1",
      api_key: "",
      model: "gpt-4o-mini",
      timeout_secs: 10,
      local_first: true,
      enable_cache: true,
    },
    ui: {
      dock_edge: "right",
      dock_y_ratio: 0.5,
      hotkey: "Alt+Shift+F11",
      active_skin: "default",
      auto_collapse_ms: 3000,
      auto_save_parsed: false,
    },
    sensors: {clipboard_enabled:false},
    system: { autostart: false, poll_interval_secs: 60, storage_dir: "" },
    ingest: {
      enabled: true,
      host: "127.0.0.1",
      port: ingestPort,
      auth_token: E2E_TOKEN,
    },
    fatigue: {
      dnd_mode: false,
      suggest_auto_hide_ms: 12000,
      dedup_cooldown_hours: 24,
      max_suggestions_per_day: 20,
      auto_mute_after_ignores: 3,
    },
  };
  fs.writeFileSync(path.join(dataDir, "config.json"), JSON.stringify(cfg, null, 2));
  fs.writeFileSync(path.join(dataDir, "tasks.json"), "[]");

  const proc = spawn(EXE_PATH, [], {
    env: {
      ...process.env,
      CAPSULE_DATA_DIR: dataDir,
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${cdpPort}`,
      WEBVIEW2_USER_DATA_FOLDER: wv2Dir,
    },
    stdio: "ignore",
  });

  const checks = [];
  const pass = (name, ok, info = "") => {
    checks.push({ name, ok, info });
    console.log(`[${ok ? "PASS" : "FAIL"}] ${name}${info ? " :: " + info : ""}`);
  };

  let mainCdp = null;
  let setCdp = null;
  let posterProc = null;

  try {
    const mainTarget = await waitCdpTarget(
      cdpPort,
      (t) => t.type === "page" && t.url === "http://tauri.localhost/",
    );
    assert(mainTarget, "未发现主胶囊 WebView2 CDP Target");
    mainCdp = new CdpClient(mainTarget.webSocketDebuggerUrl, "MainCapsule");
    await mainCdp.connect();
    await sleep(900);

    // 1. 待机内存红线与 Windows 离线 OCR 就绪检查
    const idleRustMiB = measureWorkingSetMiB(proc.pid);
    const ocrStatus = await mainCdp.eval(`window.__TAURI__.core.invoke("get_ocr_status")`);
    pass(
      "1. Windows 原生离线中文 OCR 就绪且待机内存 <= 35 MiB",
      Boolean(ocrStatus?.available) &&
        Array.isArray(ocrStatus?.languages) &&
        ocrStatus.languages.some((l) => l.toLowerCase().startsWith("zh")) &&
        idleRustMiB !== null &&
        idleRustMiB <= 35,
      `idleRustMiB=${idleRustMiB} MiB, ocr=${JSON.stringify(ocrStatus)}`,
    );

    // 2. 无 API Key 环境下，测试克制默认策略：
    // B站活动时间 -> once（提前 5 分钟提醒 + 附带原网页 open），在默认克制均衡下进入待确认轻建议
    const futureYear = new Date().getFullYear() + 1;
    const rawOnceRes = await postSuggest({
      source: "passive_screen",
      mode: "raw",
      url: "https://www.bilibili.com/blackboard/era/promo-e2e",
      page_title: "B站周年福利夜",
      raw_text: `B站周年庆典 ${futureYear}年11月25日 20:00 限时抢购大额优惠券`,
    });
    await sleep(500);

    const tasksAfterOnce = await mainCdp.eval(`window.__TAURI__.core.invoke("list_tasks")`);
    const savedOnce = tasksAfterOnce.find((t) => t.id === rawOnceRes?.task?.id);
    const runAtDate = savedOnce?.schedule?.run_at ? new Date(savedOnce.schedule.run_at) : null;
    await mainCdp.eval(`document.getElementById('btn-mode-tasks').click()`);
    await sleep(300);
    const pendingTitlesOnce = await mainCdp.eval(
      `Array.from(document.querySelectorAll('#upcoming-pending-list .task-title')).map((e) => e.textContent)`,
    );
    await mainCdp.eval(
      `window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))`,
    );
    await sleep(450);

    pass(
      "2. 零 API Key 智能分流为 once（提前 5 分钟）并在默认策略下收为活动抢购轻建议",
      rawOnceRes.accepted === true &&
        rawOnceRes.reason === "suggested" &&
        rawOnceRes.task?.schedule?.type === "once" &&
        savedOnce?.status === "pending_confirm" &&
        Boolean(savedOnce?.schedule?.run_at) &&
        !savedOnce?.state?.next_run_at &&
        runAtDate !== null &&
        runAtDate.getHours() === 19 &&
        runAtDate.getMinutes() === 55 &&
        pendingTitlesOnce.some((t) => t.includes("B站")) &&
        savedOnce.actions?.some(
          (a) =>
            a.type === "open" &&
            a.target === "https://www.bilibili.com/blackboard/era/promo-e2e",
        ),
      `reason=${rawOnceRes.reason}, status=${savedOnce?.status}, runAt=${savedOnce?.schedule?.run_at}, pending=${JSON.stringify(pendingTitlesOnce)}`,
    );

    if (rawOnceRes?.task?.id) {
      await mainCdp.eval(`window.__TAURI__.core.invoke("delete_task", { id: ${JSON.stringify(rawOnceRes.task.id)} })`);
    }
    await sleep(200);

    // 3. 测试每日签到（cron 默认退回待确认轻建议）与未上市商品（watch 默认维持待确认轻建议）
    const rawCronRes = await postSuggest({
      source: "passive_screen",
      mode: "raw",
      url: "https://www.bilibili.com/checkin-e2e",
      page_title: "B站每日签到领福利",
      raw_text: "每天 08:30 记得来每日签到领大会员福利碎片",
    });
    await sleep(350);

    const rawWatchRes = await postSuggest({
      source: "passive_clipboard",
      mode: "raw",
      url: "https://item.jd.com/1000999888.html",
      page_title: "XX 新款掌机",
      raw_text: "XX 新款掌机暂未上市，敬请期待正式价格公布",
    });
    await sleep(450);

    const watchDom = await mainCdp.eval(`(() => ({
      ruleSummary: document.getElementById('suggest-rule-summary')?.textContent,
      confirmText: document.getElementById('btn-suggest-confirm')?.textContent,
    }))()`);
    await mainCdp.screenshot(
      path.join(SCRATCH_DIR, "screen_ocr_suggest_once.png"),
      true,
    );
    await mainCdp.clickSelector("#btn-suggest-dismiss");
    await sleep(300);

    pass(
      "3. 每日签到 cron 与新品 watch 在默认克制策略下均保留为待确认轻建议（防误开排期与巡检）",
      rawCronRes.accepted === true &&
        rawCronRes.reason === "suggested" &&
        rawCronRes.task?.schedule?.type === "cron" &&
        rawCronRes.task?.schedule?.expr === "30 8 * * *" &&
        rawCronRes.task?.status === "pending_confirm" &&
        !rawCronRes.task?.state?.next_run_at &&
        rawWatchRes.accepted === true &&
        rawWatchRes.reason === "suggested" &&
        rawWatchRes.task?.schedule?.type === "watch" &&
        rawWatchRes.task?.status === "pending_confirm" &&
        watchDom.confirmText === "盯一下" &&
        watchDom.ruleSummary?.includes("静默盯"),
      `cronReason=${rawCronRes.reason}, watchReason=${rawWatchRes.reason}, watchDom=${JSON.stringify(watchDom)}`,
    );

    if (rawCronRes?.task?.id) {
      await mainCdp.eval(`window.__TAURI__.core.invoke("delete_task", { id: ${JSON.stringify(rawCronRes.task.id)} })`);
    }
    if (rawWatchRes?.task?.id) {
      await mainCdp.eval(`window.__TAURI__.core.invoke("delete_task", { id: ${JSON.stringify(rawWatchRes.task.id)} })`);
    }
    await sleep(200);

    // 3b. 测试 QQ 会议收到待办消息（提前 15 分钟 + 15:30 准点双提醒）及 Gemini 用量 5h 刷新后 +1 分钟缓冲
    const beforeTodoMs = Date.now();
    const rawTodoRes = await postSuggest({
      source: "passive_screen",
      mode: "raw",
      page_title: "QQ",
      raw_text: "李四: 昨天下午3点已经开完会了\n张三: 明天下午3点半开需求评审会，别忘了带上文档",
    });
    await sleep(300);

    const rawQuotaHttpRes = await postSuggest({
      source: "passive_screen",
      mode: "raw",
      url: "https://aistudio.google.com/usage",
      page_title: "用量管理 - Google AI Studio",
      raw_text: "Gemini Pro 用量管理\n已达使用上限，5小时后刷新",
    });
    const afterQuotaMs = Date.now();
    await sleep(300);

    const todoRunAt = rawTodoRes?.task?.schedule?.run_at
      ? new Date(rawTodoRes.task.schedule.run_at)
      : null;
    const todoCompanion = Array.isArray(rawTodoRes.extra_tasks) ? rawTodoRes.extra_tasks[0] : null;
    const todoCompanionAt = todoCompanion?.schedule?.run_at
      ? new Date(todoCompanion.schedule.run_at)
      : null;
    const quotaRunAt = rawQuotaHttpRes?.task?.schedule?.run_at
      ? new Date(rawQuotaHttpRes.task.schedule.run_at).getTime()
      : 0;
    const quotaDiffMins = Math.round((quotaRunAt - afterQuotaMs) / 60000);

    pass(
      "3b. 聊天会议双提醒（15:15 准备 + 15:30 正点）与 Gemini 5h 刷新后缓冲提醒精确激活",
      rawTodoRes.accepted === true &&
        rawTodoRes.reason === "auto_activated" &&
        rawTodoRes.task?.status === "active" &&
        rawTodoRes.task?.title !== "QQ" &&
        rawTodoRes.task?.title?.includes("开需求评审会") &&
        rawTodoRes.task?.title?.includes("提前15分钟") &&
        todoRunAt !== null &&
        todoRunAt.getHours() === 15 &&
        todoRunAt.getMinutes() === 15 &&
        Array.isArray(rawTodoRes.extra_tasks) &&
        rawTodoRes.extra_tasks.length === 1 &&
        todoCompanion?.status === "active" &&
        todoCompanionAt !== null &&
        todoCompanionAt.getHours() === 15 &&
        todoCompanionAt.getMinutes() === 30 &&
        rawQuotaHttpRes.accepted === true &&
        rawQuotaHttpRes.reason === "auto_activated" &&
        rawQuotaHttpRes.task?.status === "active" &&
        rawQuotaHttpRes.task?.title === "Gemini 额度刷新提醒" &&
        (!Array.isArray(rawQuotaHttpRes.extra_tasks) || rawQuotaHttpRes.extra_tasks.length === 0) &&
        quotaDiffMins >= 300 &&
        quotaDiffMins <= 302 &&
        quotaRunAt >= beforeTodoMs,
      `todoTitle=${rawTodoRes.task?.title}, extraLen=${rawTodoRes.extra_tasks?.length ?? 0}, quotaTitle=${rawQuotaHttpRes.task?.title}, quotaDiffMins=${quotaDiffMins}`,
    );

    // 3c. 反误报验证 + B站数码前瞻视频识别为 watch (agent_search + open 原链接)
    const antiFalsePosVideoRes = await postSuggest({
      source: "passive_screen",
      mode: "raw",
      url: "https://bilibili.com/video/BV1yeyhzxET4/?spm_id_from=333.1365",
      page_title: "【科技补全129】Claude成功证明黎曼猜想 - 哔哩哔哩",
      raw_text:
        "首页 番剧 直播 游戏中心 会员购 漫画 赛事\n" +
        "【科技补全129】Claude成功证明黎曼猜想；百度连续上线多款工具\n" +
        "2026-03-08 10:00 发布于上海 未经作者授权，禁止转载\n" +
        "评论区：Claude 3.8 表现太惊艳了\n" +
        "04:30 / 12:15",
    });

    const antiFalsePosArticleRes = await postSuggest({
      source: "passive_screen",
      mode: "raw",
      page_title: "AI 前沿周刊",
      raw_text:
        "活动专区\n日常科普图文\nClaude 3.8 版本更新已正式发布\n发布于 2026-03-08 10:00",
    });

    const biliDigitalWatchRes = await postSuggest({
      source: "passive_screen",
      mode: "raw",
      url: "https://bilibili.com/video/BV1hardware99",
      page_title: "【极客湾】RTX 5070 Ti 评测前瞻 - 哔哩哔哩",
      raw_text: "实测参数抢先看，RTX 5070 Ti 暂未上市，预计下月发售",
    });
    await sleep(450);
    await mainCdp.clickSelector("#btn-suggest-dismiss");
    await sleep(300);

    pass(
      "3c. 普通视频/噪音零误报拦截，且B站数码前瞻精准识别为 AgentSearch 盯梢",
      antiFalsePosVideoRes.accepted === false &&
        antiFalsePosArticleRes.accepted === false &&
        biliDigitalWatchRes.accepted === true &&
        biliDigitalWatchRes.reason === "suggested" &&
        biliDigitalWatchRes.task?.schedule?.type === "watch" &&
        biliDigitalWatchRes.task?.condition?.probe_type === "agent_search" &&
        biliDigitalWatchRes.task?.condition?.target === "RTX 5070 Ti 评测前瞻" &&
        Boolean(
          biliDigitalWatchRes.task?.actions?.some(
            (a) =>
              a.type === "open" &&
              a.target === "https://bilibili.com/video/BV1hardware99",
          ),
        ),
      `videoReason=${antiFalsePosVideoRes.reason}, articleReason=${antiFalsePosArticleRes.reason}, digitalReason=${biliDigitalWatchRes.reason}, probe=${biliDigitalWatchRes.task?.condition?.probe_type}, target=${biliDigitalWatchRes.task?.condition?.target}`,
    );

    // 4. 启动独立白底黑字模拟 Gemini 用量管理窗口，打开设置页 V2 卡片点击「立即测试识别身后窗口」实测真实 Win32 PrintWindow + WinRT OCR
    const posterScript = `
${focusScript}
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
$form = New-Object System.Windows.Forms.Form
$form.Text = "Gemini 用量管理 - Google AI Studio"
$form.BackColor = [System.Drawing.Color]::White
$form.Size = New-Object System.Drawing.Size(1020, 420)
$form.StartPosition = "CenterScreen"
$lbl = New-Object System.Windows.Forms.Label
$lbl.Text = "Gemini Pro 5小时额度限制，将在 4小时30分钟后刷新 Resets in 4h 30m"
$lbl.Font = New-Object System.Drawing.Font("Microsoft YaHei", 22, [System.Drawing.FontStyle]::Bold)
$lbl.ForeColor = [System.Drawing.Color]::Black
$lbl.Dock = [System.Windows.Forms.DockStyle]::Fill
$lbl.TextAlign = [System.Drawing.ContentAlignment]::MiddleCenter
$form.Controls.Add($lbl)
$form.Add_Shown({ Set-TestForeground $form })
$timer = New-Object System.Windows.Forms.Timer
$timer.Interval = 100
$timer.Add_Tick({
  if (Test-Path -LiteralPath "$PSScriptRoot/focus") {
    $timer.Stop()
    Set-TestForeground $form
    if ([CapsuleQA.Focus]::GetForegroundWindow() -eq $form.Handle) {
      [IO.File]::WriteAllText("$PSScriptRoot/ready", "1")
    }
  }
})
$timer.Start()
[System.Windows.Forms.Application]::Run($form)
`;
    const posterScriptPath = path.join(dataDir, "poster_window.ps1");
    fs.writeFileSync(posterScriptPath, "\ufeff" + posterScript, "utf8");
    posterProc = spawn(
      "powershell",
      ["-NoProfile", "-WindowStyle", "Hidden", "-STA", "-ExecutionPolicy", "Bypass", "-File", posterScriptPath],
      { stdio: "ignore" },
    );
    const posterWaitStart = Date.now();
    while (Date.now() - posterWaitStart < 3000) {
      const openWins = await mainCdp.eval(`window.__TAURI__.core.invoke("list_open_windows")`);
      if (Array.isArray(openWins) && openWins.some((w) => (w?.title || "").includes("Gemini 用量管理"))) {
        break;
      }
      await sleep(100);
    }

    await mainCdp.eval(`window.__TAURI__.core.invoke("open_settings_window")`);
    const setTarget = await waitCdpTarget(
      cdpPort,
      (t) => t.type === "page" && t.url.includes("settings.html"),
    );
    assert(setTarget, "未发现设置窗口 CDP Target");
    setCdp = new CdpClient(setTarget.webSocketDebuggerUrl, "Settings");
    await setCdp.connect();
    await sleep(600);

    await setCdp.clickSelector('.nav-item[data-tab="v2"]');
    await sleep(500);

    const v2ScreenUi = await setCdp.eval(`(() => ({
      ocrText: document.getElementById('v2-ocr-status')?.textContent || '',
      autoConfirmReminders: Boolean(document.getElementById('cfg-auto-confirm-reminders')?.checked),
      scenePolicy: {
        ai_quota: document.querySelector('#scene-policies-matrix .scene-row[data-scene-key="ai_quota"] .seg-btn.is-active')?.dataset?.policy || '',
        meeting_todo: document.querySelector('#scene-policies-matrix .scene-row[data-scene-key="meeting_todo"] .seg-btn.is-active')?.dataset?.policy || '',
        fuzzy_todo: document.querySelector('#scene-policies-matrix .scene-row[data-scene-key="fuzzy_todo"] .seg-btn.is-active')?.dataset?.policy || '',
        promo_event: document.querySelector('#scene-policies-matrix .scene-row[data-scene-key="promo_event"] .seg-btn.is-active')?.dataset?.policy || '',
        recurring_checkin: document.querySelector('#scene-policies-matrix .scene-row[data-scene-key="recurring_checkin"] .seg-btn.is-active')?.dataset?.policy || '',
        product_watch: document.querySelector('#scene-policies-matrix .scene-row[data-scene-key="product_watch"] .seg-btn.is-active')?.dataset?.policy || '',
        meetingHasOff: Boolean(document.querySelector('#scene-policies-matrix .scene-row[data-scene-key="meeting_todo"] [data-policy="off"]')),
        fuzzyHasAuto: Boolean(document.querySelector('#scene-policies-matrix .scene-row[data-scene-key="fuzzy_todo"] [data-policy="auto"]')),
      },
      autoConfirmScreen: Boolean(document.getElementById('cfg-auto-confirm-screen')?.checked),
      autoConfirmClipboard: Boolean(document.getElementById('cfg-auto-confirm-clipboard')?.checked),
      autoConfirmBrowser: Boolean(document.getElementById('cfg-auto-confirm-browser')?.checked),
      autoConfirmHarness: Boolean(document.getElementById('cfg-auto-confirm-harness')?.checked),
      screenBlockedSourcesEl: Boolean(document.getElementById('cfg-screen-blocked-sources')),
      btnPresetMinimal: Boolean(document.getElementById('btn-preset-minimal')),
      btnPresetBalanced: Boolean(document.getElementById('btn-preset-balanced')),
      btnRegenToken: Boolean(document.getElementById('btn-regenerate-ingest-token')),
      screenEnabled: Boolean(document.getElementById('cfg-screen-enabled')?.checked),
      pauseFullscreen: Boolean(document.getElementById('cfg-screen-pause-fullscreen')?.checked),
      filterMode: document.querySelector('#screen-filter-mode-segmented .seg-btn.is-active')?.dataset?.mode || '',
      appsLabel: document.getElementById('screen-apps-label')?.textContent || '',
      chipCount: document.querySelectorAll('#screen-apps-chips .app-chip').length,
      dwell: document.getElementById('cfg-screen-dwell')?.value,
      minInterval: document.getElementById('cfg-screen-min-interval')?.value,
      leadMins: document.getElementById('cfg-screen-lead-mins')?.value,
      meetingLeadMins: document.getElementById('cfg-meeting-lead-mins')?.value,
      quotaRefreshGrace: document.getElementById('cfg-quota-refresh-grace')?.value,
      eventDualReminder: Boolean(document.getElementById('cfg-event-dual-reminder')?.checked),
      passiveCooldown: document.getElementById('cfg-passive-llm-cooldown')?.value,
      passiveLimit: document.getElementById('cfg-passive-llm-limit')?.value,
      extraKeywords: document.getElementById('cfg-screen-extra-keywords')?.value || '',
      apps: document.getElementById('cfg-screen-apps')?.value || '',
      ignoredTitles: document.getElementById('cfg-screen-ignored-titles')?.value || '',
    }))()`);

    // 校验“从当前窗口选择”浮层列表可拉取并闭合
    await setCdp.clickSelector("#btn-pick-open-apps");
    await sleep(450);
    const pickerState = await setCdp.eval(`(() => {
      const box = document.getElementById('open-apps-picker');
      const items = Array.from(document.querySelectorAll('#open-apps-list .open-app-option')).map((el) => ({
        proc: el.querySelector('.open-app-proc')?.textContent || '',
        title: el.querySelector('.open-app-title')?.textContent || '',
      }));
      return { visible: Boolean(box && !box.hidden), count: items.length, items };
    })()`);
    await setCdp.clickSelector("#btn-close-open-apps");
    await sleep(150);

    // 白名单模式下通过标签输入框新增 customtool.exe
    await setCdp.eval(`(() => {
      const input = document.getElementById('screen-app-add-input');
      input.value = 'customtool.exe';
      input.dispatchEvent(new Event('input', { bubbles: true }));
    })()`);
    await setCdp.clickSelector("#btn-add-screen-app");
    await sleep(150);
    const whitelistAdded = await setCdp.eval(
      `document.getElementById('cfg-screen-apps')?.value || ''`,
    );

    // 切换到黑名单模式并关闭“全屏应用自动暂停”，验证标签文案切换与持久化
    await setCdp.clickSelector('#screen-filter-mode-segmented .seg-btn[data-mode="blacklist"]');
    await sleep(200);
    const blacklistUi = await setCdp.eval(`(() => ({
      filterMode: document.querySelector('#screen-filter-mode-segmented .seg-btn.is-active')?.dataset?.mode || '',
      appsLabel: document.getElementById('screen-apps-label')?.textContent || '',
      chipCount: document.querySelectorAll('#screen-apps-chips .app-chip').length,
      apps: document.getElementById('cfg-screen-apps')?.value || '',
    }))()`);
    await setCdp.clickSelector("#cfg-screen-pause-fullscreen");
    await sleep(120);

    // 若后台识屏哨兵因快车道已在打开设置页前提前将 Gemini 任务同步到 ~4h30m (<285m)，先清理该记录再测手动扫描按钮
    await mainCdp.eval(`(async () => {
      const tasks = await window.__TAURI__.core.invoke("list_tasks");
      const nowMs = Date.now();
      for (const t of tasks || []) {
        if (t?.quota_brand_key === "gemini" && t?.schedule?.run_at) {
          const minsAway = (new Date(t.schedule.run_at).getTime() - nowMs) / 60000;
          if (minsAway < 285) {
            await window.__TAURI__.core.invoke("delete_task", { id: t.id });
          }
        }
      }
    })()`);

    // 默认直设开启状态下点击测试识别身后 Gemini 窗口，应直接激活提醒
    // 仅在模拟窗口确认前台后触发识别，避免误扫用户窗口。
    fs.writeFileSync(path.join(dataDir,"focus"),"1");
    for(let n=0;n<40 && !fs.existsSync(path.join(dataDir,"ready"));n++) await sleep(100);
    assert(fs.existsSync(path.join(dataDir,"ready")), "测试海报无法激活，终止识屏");
    await setCdp.clickSelector("#btn-test-screen-scan");
    await sleep(1600);
    const scanFeedback = await setCdp.eval(
      `document.getElementById('v2-screen-test-result')?.textContent || ''`,
    );
    await mainCdp.screenshot(
      path.join(SCRATCH_DIR, "screen_ocr_gemini_suggest.png"),
      true,
    );

    // 停掉后台 posterProc 以免干扰，修改停留延迟、将每日被动 AI 上限设为 0、配置自定义关键词并先截图保存 V2 策略面板
    await setCdp.eval(`(() => {
      const el = document.getElementById('cfg-screen-dwell');
      el.value = '5';
      el.dispatchEvent(new Event('input', { bubbles: true }));
      const ml = document.getElementById('cfg-meeting-lead-mins');
      ml.value = '20';
      ml.dispatchEvent(new Event('input', { bubbles: true }));
      const qr = document.getElementById('cfg-quota-refresh-grace');
      qr.value = '0';
      qr.dispatchEvent(new Event('input', { bubbles: true }));
      const lim = document.getElementById('cfg-passive-llm-limit');
      lim.value = '0';
      lim.dispatchEvent(new Event('input', { bubbles: true }));
      const kw = document.getElementById('cfg-screen-extra-keywords');
      kw.value = 'RTX 5090, 开放公测';
      kw.dispatchEvent(new Event('input', { bubbles: true }));
    })()`);
    await setCdp.clickSelector("#btn-save-config");
    await sleep(450);
    await setCdp.clickSelector('.nav-item[data-tab="v2"]');
    await sleep(250);
    await setCdp.eval(`document.getElementById('cfg-auto-confirm-reminders')?.scrollIntoView({ block: 'start', behavior: 'instant' })`);
    await sleep(150);
    await setCdp.screenshot(path.join(SCRATCH_DIR, "screen_ocr_settings_v2.png"));

    // 先关闭全局「默认直接设为正式提醒」开关并保存，验证来源子组联动禁用而场景矩阵保持可编辑
    await setCdp.clickSelector("#cfg-auto-confirm-reminders");
    await sleep(150);
    const subDisabledWhenMasterOff = await setCdp.eval(`(() => ({
      sourcesGroupDisabled: document.getElementById('auto-confirm-sources-group')?.classList.contains('is-disabled'),
      sceneMatrixDisabled: document.getElementById('scene-policies-group')?.classList.contains('is-disabled'),
      screenDisabled: Boolean(document.getElementById('cfg-auto-confirm-screen')?.disabled),
    }))()`);
    await setCdp.clickSelector("#btn-save-config");
    await sleep(400);

    const savedCfgJson = JSON.parse(
      fs.readFileSync(path.join(dataDir, "config.json"), "utf8"),
    );

    const step4Predicates = {
      autoConfirmMasterOn: v2ScreenUi.autoConfirmReminders === true,
      sceneDefaultsBalanced:
        v2ScreenUi.scenePolicy.ai_quota === "auto" &&
        v2ScreenUi.scenePolicy.meeting_todo === "auto" &&
        v2ScreenUi.scenePolicy.fuzzy_todo === "suggest" &&
        v2ScreenUi.scenePolicy.promo_event === "suggest" &&
        v2ScreenUi.scenePolicy.recurring_checkin === "suggest" &&
        v2ScreenUi.scenePolicy.product_watch === "suggest",
      sceneGuardrailsOk:
        v2ScreenUi.scenePolicy.meetingHasOff === false &&
        v2ScreenUi.scenePolicy.fuzzyHasAuto === false,
      newControlsPresent:
        v2ScreenUi.screenBlockedSourcesEl &&
        v2ScreenUi.btnPresetMinimal &&
        v2ScreenUi.btnPresetBalanced &&
        v2ScreenUi.btnRegenToken,
      autoConfirmAllSourcesOn:
        v2ScreenUi.autoConfirmScreen &&
        v2ScreenUi.autoConfirmClipboard &&
        v2ScreenUi.autoConfirmBrowser &&
        v2ScreenUi.autoConfirmHarness,
      screenEnabled: v2ScreenUi.screenEnabled === true,
      pauseFullscreen: v2ScreenUi.pauseFullscreen === true,
      filterModeWhitelist: v2ScreenUi.filterMode === "whitelist",
      chipCountGe8: v2ScreenUi.chipCount >= 8,
      ocrZhHans: v2ScreenUi.ocrText.includes("zh-Hans-CN"),
      dwell2: v2ScreenUi.dwell === "2",
      minInterval20: v2ScreenUi.minInterval === "20",
      leadMins5: v2ScreenUi.leadMins === "5",
      meetingLead15: v2ScreenUi.meetingLeadMins === "15",
      quotaGrace1: v2ScreenUi.quotaRefreshGrace === "1",
      eventDualOn: v2ScreenUi.eventDualReminder === true,
      passiveCooldown120: v2ScreenUi.passiveCooldown === "120",
      passiveLimit15: v2ScreenUi.passiveLimit === "15",
      appsQq: v2ScreenUi.apps.includes("qq.exe"),
      appsDingtalk: v2ScreenUi.apps.includes("dingtalk.exe"),
      ignoredPwd: v2ScreenUi.ignoredTitles.includes("密码"),
      pickerVisible: pickerState.visible === true,
      pickerCountGt0: pickerState.count > 0,
      whitelistAdded: whitelistAdded.includes("customtool.exe"),
      blacklistMode: blacklistUi.filterMode === "blacklist",
      blacklistLabel: blacklistUi.appsLabel.includes("排除进程黑名单"),
      blacklistChipCount: blacklistUi.chipCount >= 10,
      blacklistExplorer: blacklistUi.apps.includes("explorer.exe"),
      subDisabledOk:
        subDisabledWhenMasterOff.sourcesGroupDisabled &&
        !subDisabledWhenMasterOff.sceneMatrixDisabled &&
        subDisabledWhenMasterOff.screenDisabled,
      savedAutoConfirmOff: savedCfgJson.sensors?.auto_confirm_reminders === false,
      savedDwell5: savedCfgJson.sensors?.screen_dwell_secs === 5,
      savedMeetingLead20: savedCfgJson.sensors?.meeting_lead_minutes === 20,
      savedQuotaGrace0: savedCfgJson.sensors?.quota_refresh_grace_mins === 0,
      savedEventDualOn: savedCfgJson.sensors?.event_dual_reminder === true,
      savedCooldown120: savedCfgJson.sensors?.passive_llm_cooldown_secs === 120,
      savedLimit0: savedCfgJson.sensors?.passive_llm_daily_limit === 0,
      savedExtraKw:
        Array.isArray(savedCfgJson.sensors?.screen_extra_keywords) &&
        savedCfgJson.sensors.screen_extra_keywords.includes("RTX 5090") &&
        savedCfgJson.sensors.screen_extra_keywords.includes("开放公测"),
      savedModeBlacklist: savedCfgJson.sensors?.screen_filter_mode === "blacklist",
      savedPauseFalse: savedCfgJson.sensors?.screen_pause_fullscreen === false,
      savedCustomtool:
        Array.isArray(savedCfgJson.sensors?.screen_target_apps) &&
        savedCfgJson.sensors.screen_target_apps.includes("customtool.exe"),
      savedExplorer:
        Array.isArray(savedCfgJson.sensors?.screen_excluded_apps) &&
        savedCfgJson.sensors.screen_excluded_apps.includes("explorer.exe"),
      scanChars: scanFeedback.includes("字"),
      scanAutoActivated: scanFeedback.includes("已自动设为正式提醒"),
    };
    const failedKeys = Object.entries(step4Predicates)
      .filter(([, v]) => !v)
      .map(([k]) => k);

    pass(
      "4. 设置页默认设提醒策略 + 屏幕无感感知双模式与持久化全部通过",
      failedKeys.length === 0,
      `failed=[${failedKeys.join(",")}], scanFeedback="${scanFeedback}", savedAutoConfirm=${savedCfgJson.sensors?.auto_confirm_reminders}`,
    );

    // 4b. 关闭总开关后，新捕捉建议退回 pending_confirm，并在主胶囊与设置页精准展示且可一键「设提醒」激活；随后验证针对性局部开关
    const futureManualConfirmIso = new Date(Date.now() + 2 * 3600 * 1000).toISOString();
    const pendingFallbackRes = await postSuggest({
      source: "passive_screen",
      mode: "structured",
      reason: "总开关关闭后退回待确认建议",
      task: {
        title: "Gemini 高峰限额重置手动确认",
        category: "ai_quota",
        schedule: { type: "once", run_at: futureManualConfirmIso },
        actions: [{ type: "notify", message: "Gemini 限额已重置", sound: true }],
      },
    });
    await sleep(450);

    await mainCdp.eval(`document.getElementById('btn-mode-tasks').click()`);
    await sleep(400);

    const capsulePendingUi = await mainCdp.eval(`(() => {
      const box = document.getElementById('upcoming-pending-box');
      const items = Array.from(document.querySelectorAll('#upcoming-pending-list .task-item.is-pending')).map((el) => ({
        title: el.querySelector('.task-title')?.textContent || '',
        confirmText: el.querySelector('.btn-card-confirm')?.textContent || '',
      }));
      return {
        visible: Boolean(box && !box.hidden),
        count: items.length,
        items,
      };
    })()`);

    await setCdp.clickSelector('.nav-item[data-tab="system"]');
    await sleep(350);
    const settingsPendingBefore = await setCdp.eval(`(() => {
      const items = Array.from(document.querySelectorAll('#settings-task-list .task-manage-item.is-pending')).map((el) => ({
        title: el.querySelector('.task-manage-title')?.textContent || '',
        meta: el.querySelector('.task-manage-meta')?.textContent || '',
        buttons: Array.from(el.querySelectorAll('.task-manage-ops button')).map((b) => b.textContent),
      }));
      return items;
    })()`);

    // 在设置页点击「设提醒」按钮确认该建议
    await setCdp.clickSelector('#settings-task-list .task-manage-item.is-pending .task-manage-ops button.btn-secondary');
    await sleep(450);

    const afterConfirmState = await setCdp.eval(`(() => {
      const pending = document.querySelectorAll('#settings-task-list .task-manage-item.is-pending').length;
      const items = Array.from(document.querySelectorAll('#settings-task-list .task-manage-item')).map((el) => ({
        title: el.querySelector('.task-manage-title')?.textContent || '',
        meta: el.querySelector('.task-manage-meta')?.textContent || '',
      }));
      return { pending, items };
    })()`);

    const capsuleAfterConfirm = await mainCdp.eval(`(() => ({
      pendingBoxHidden: Boolean(document.getElementById('upcoming-pending-box')?.hidden),
      upcomingTitles: Array.from(document.querySelectorAll('#upcoming-list .task-title')).map((e) => e.textContent),
    }))()`);

    // 测试针对性局部打开/关闭：重开总开关 -> 单独关闭「屏幕无感 OCR」并在场景矩阵将「新品发售 / 降价盯梢」设为 Auto，保存并验证精准分流
    await setCdp.clickSelector('.nav-item[data-tab="v2"]');
    await sleep(250);
    await setCdp.clickSelector("#cfg-auto-confirm-reminders");
    await sleep(100);
    await setCdp.clickSelector("#cfg-auto-confirm-screen");
    await sleep(100);
    await setCdp.clickSelector('#scene-policies-matrix .scene-row[data-scene-key="product_watch"] [data-policy="auto"]');
    await sleep(100);
    await setCdp.clickSelector("#btn-save-config");
    await sleep(400);

    const targetedScreenRes = await postSuggest({
      source: "passive_screen",
      mode: "structured",
      reason: "屏幕来源已针对性关闭直设",
      task: {
        title: "仅关闭屏幕直设验证",
        category: "promo_event",
        schedule: { type: "once", run_at: futureManualConfirmIso },
        actions: [{ type: "notify", message: "验证", sound: true }],
      },
    });

    const targetedWatchRes = await postSuggest({
      source: "passive_harness",
      mode: "structured",
      reason: "盯梢场景已针对性开启直设",
      task: {
        title: "针对性开启 watch 直接盯梢",
        category: "product_watch",
        schedule: { type: "watch", check_interval_hours: 6 },
        condition: {
          probe_type: "url_fetch",
          target: "https://example.com/targeted-watch",
          rule: "降价通知",
        },
      },
    });

    const targetPendingItem = settingsPendingBefore.find((x) => x.title.includes("手动确认"));
    const targetActiveItem = afterConfirmState.items.find((x) => x.title.includes("手动确认"));
    pass(
      "4b. 关闭总开关退回待确认且「设提醒」生效，针对性按场景/来源开关精准分流",
      pendingFallbackRes.reason === "suggested" &&
        pendingFallbackRes.task?.status === "pending_confirm" &&
        capsulePendingUi.visible === true &&
        capsulePendingUi.items.some((x) => x.title.includes("手动确认") && x.confirmText === "设提醒") &&
        Boolean(targetPendingItem) &&
        !targetPendingItem.meta.includes("未排期") &&
        targetPendingItem.meta.includes("待确认建议") &&
        targetPendingItem.buttons.includes("设提醒") &&
        Boolean(targetActiveItem) &&
        targetActiveItem.meta.includes("下次 ") &&
        !targetActiveItem.meta.includes("未排期") &&
        capsuleAfterConfirm.upcomingTitles.some((t) => t.includes("手动确认")) &&
        targetedScreenRes.reason === "suggested" &&
        targetedScreenRes.task?.status === "pending_confirm" &&
        targetedWatchRes.reason === "auto_activated" &&
        targetedWatchRes.task?.status === "active",
      `fallbackReason=${pendingFallbackRes.reason}, targetedScreen=${targetedScreenRes.reason}, targetedWatch=${targetedWatchRes.reason}`,
    );

    // 4c. Stage 4 验证：轻建议浮卡内「不再提醒此来源」/「关闭此类场景」+ 5秒撤销 Toast
    await setCdp.clickSelector('#scene-policies-matrix .scene-row[data-scene-key="promo_event"] [data-policy="suggest"]');
    await sleep(100);
    await setCdp.clickSelector("#btn-save-config");
    await sleep(300);
    await mainCdp.eval(`window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))`);
    await sleep(450);

    await postSuggest({
      source: "passive_browser",
      mode: "structured",
      url: "https://mute-demo.example/event",
      page_title: "测试活动页",
      reason: "测试快捷静默来源",
      task: {
        title: "活动建议一键静默来源测试",
        category: "promo_event",
        schedule: { type: "once", run_at: futureManualConfirmIso },
        actions: [{ type: "notify", message: "ok", sound: true }],
      },
    });
    await sleep(450);
    const muteBeforeClick = await mainCdp.eval(`(() => ({
      state: document.getElementById("capsule")?.dataset?.state,
      catText: document.getElementById("suggest-category-badge")?.textContent || "",
      disableHidden: Boolean(document.getElementById("btn-suggest-disable-category")?.hidden),
    }))()`);
    await mainCdp.clickSelector("#btn-suggest-mute-source");
    await sleep(350);
    const muteToastState = await mainCdp.eval(`(() => ({
      state: document.getElementById("capsule")?.dataset?.state,
      badge: document.getElementById("toast-badge")?.textContent || "",
    }))()`);
    await mainCdp.clickSelector("#btn-toast-undo");
    await sleep(350);

    await postSuggest({
      source: "passive_browser",
      mode: "structured",
      url: "https://cat-demo.example/event",
      page_title: "测试关闭场景页",
      reason: "测试快捷关闭场景",
      task: {
        title: "活动建议一键关闭场景测试",
        category: "promo_event",
        schedule: { type: "once", run_at: futureManualConfirmIso },
        actions: [{ type: "notify", message: "ok", sound: true }],
      },
    });
    await sleep(450);
    await mainCdp.clickSelector("#btn-suggest-disable-category");
    await sleep(350);
    const catToastState = await mainCdp.eval(`(() => ({
      state: document.getElementById("capsule")?.dataset?.state,
      badge: document.getElementById("toast-badge")?.textContent || "",
    }))()`);
    await mainCdp.clickSelector("#btn-toast-undo");
    await sleep(350);
    const restoredCfg = await mainCdp.eval(`window.__TAURI__.core.invoke("get_config")`);

    pass(
      "4c. 轻建议卡片「不再提醒此来源」「关闭此类场景」与 5 秒撤销 Toast 全部生效",
      muteBeforeClick.state === "suggest" &&
        muteBeforeClick.catText === "活动抢购" &&
        muteBeforeClick.disableHidden === false &&
        muteToastState.state === "toast" &&
        muteToastState.badge === "已静默来源" &&
        catToastState.state === "toast" &&
        catToastState.badge === "已关闭场景" &&
        restoredCfg?.sensors?.scene_policies?.promo_event === "suggest",
      `muteToast=${muteToastState.badge}, catToast=${catToastState.badge}, restoredPolicy=${restoredCfg?.sensors?.scene_policies?.promo_event}`,
    );

    const allErrors = [...mainCdp.errors, ...setCdp.errors];
    pass(
      "5. 全流程零前端 JS 异常与未捕获 Promise 错误",
      allErrors.length === 0,
      allErrors.join(" | "),
    );
  } finally {
    mainCdp?.close();
    setCdp?.close();
    if (posterProc && posterProc.exitCode === null) {
      try {
        posterProc.kill();
      } catch {}
    }
    if (proc.exitCode === null) {
      try {
        proc.kill();
      } catch {}
    }
    await sleep(800);
    try {
      fs.rmSync(dataDir, { recursive: true, force: true });
    } catch {}
    console.log("\n=== SCREEN OCR + SMART ROUTING E2E SUMMARY ===");
    const okCount = checks.filter((c) => c.ok).length;
    console.log(`Passed: ${okCount}/${checks.length}`);
    if (okCount !== checks.length) {
      process.exitCode = 1;
    }
  }
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
