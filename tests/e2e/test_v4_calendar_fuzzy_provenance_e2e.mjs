import assert from "node:assert/strict";
import { spawn } from "node:child_process";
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

async function waitCdpTarget(port, predicate, timeoutMs = 15000) {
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

function pad2(n) {
  return String(n).padStart(2, "0");
}

function formatYmd(d) {
  return `${d.getFullYear()}-${pad2(d.getMonth() + 1)}-${pad2(d.getDate())}`;
}

const E2E_TOKEN = "e2e-v4-secret-token";

async function postSuggest(port, body) {
  const res = await fetch(`http://127.0.0.1:${port}/api/v1/suggest`, {
    method: "POST",
    headers: {
      "Content-Type": "application/json",
      "X-Capsule-Token": E2E_TOKEN,
    },
    body: JSON.stringify(body),
  });
  return await res.json();
}

async function main() {
  fs.mkdirSync(SCRATCH_DIR, { recursive: true });
  const dataDir = fs.mkdtempSync(path.join(os.tmpdir(), "capsule_v4_e2e_"));
  const wv2Dir = path.join(dataDir, "wv2");
  const cdpPort = await getFreePort();
  const ingestPort = await getFreePort();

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
      hotkey: "Alt+Shift+F12",
      active_skin: "default",
      auto_collapse_ms: 4000,
      auto_save_parsed: false,
    },
    system: { autostart: false, poll_interval_secs: 60, storage_dir: "" },
    ingest: {
      enabled: true,
      host: "127.0.0.1",
      port: ingestPort,
      auth_token: E2E_TOKEN,
    },
    sensors: {
      clipboard_enabled: false, screen_enabled: false,
      auto_confirm_reminders: true,
      auto_confirm_once: true,
      auto_confirm_cron: true,
      auto_confirm_watch: false,
      auto_confirm_screen: true,
      auto_confirm_clipboard: true,
      auto_confirm_browser: true,
      auto_confirm_harness: true,
      online_meeting_lead_minutes: 5,
      meeting_lead_minutes: 15,
      event_dual_reminder: true,
    },
    fatigue: {
      dnd_mode: false,
      suggest_auto_hide_ms: 12000,
      dedup_cooldown_hours: 24,
      max_suggestions_per_day: 25,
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

  try {
    const mainTarget = await waitCdpTarget(
      cdpPort,
      (t) => t.type === "page" && t.url === "http://tauri.localhost/",
    );
    assert(mainTarget, "未找到主胶囊 CDP Target");
    mainCdp = new CdpClient(mainTarget.webSocketDebuggerUrl, "MainCapsule");
    await mainCdp.connect();
    await sleep(900);

    // 1. 线上会议(提前5分) + 5秒撤销与全链路溯源 Toast + 撤销负向冷却防重放
    const meetingFuture = new Date(Date.now() + 90 * 60_000);
    const sameDay = meetingFuture.getDate() === new Date().getDate();
    const meetingTimeStr = `${sameDay ? "今天" : "明天"} ${pad2(meetingFuture.getHours())}:${pad2(meetingFuture.getMinutes())}`;
    const onlinePayload = {
      source: "passive_screen",
      mode: "raw",
      url: "https://meeting.tencent.com/room/123456",
      page_title: "腾讯会议 - 客户端架构评审",
      raw_text: `${meetingTimeStr} 腾讯会议架构设计评审`,
    };
    const onlineRes = await postSuggest(ingestPort, onlinePayload);
    await sleep(650);

    const onlineDiffMins =
      onlineRes.task?.schedule?.run_at && onlineRes.extra_tasks?.[0]?.schedule?.run_at
        ? Math.round(
            (new Date(onlineRes.extra_tasks[0].schedule.run_at).getTime() -
              new Date(onlineRes.task.schedule.run_at).getTime()) /
              60_000,
          )
        : -1;

    // 悬停暂停 Toast 并展开溯源抽屉
    await mainCdp.mouseMove(80, 40);
    await mainCdp.clickSelector("#btn-toast-prov");
    await sleep(350);

    const toastState = await mainCdp.eval(`(() => ({
      state: document.getElementById('capsule')?.dataset?.state,
      toastHidden: Boolean(document.getElementById('view-toast')?.hidden),
      title: document.getElementById('toast-title')?.textContent,
      sub: document.getElementById('toast-sub')?.textContent,
      provHidden: Boolean(document.getElementById('toast-prov-drawer')?.hidden),
      provText: document.getElementById('toast-prov-drawer')?.textContent,
      provLinkText: document.querySelector('#toast-prov-drawer .prov-url-btn')?.textContent,
      provLinkTitle: document.querySelector('#toast-prov-drawer .prov-url-btn')?.title,
    }))()`);

    await mainCdp.screenshot(path.join(SCRATCH_DIR, "v4_undo_toast_provenance.png"), true);

    await mainCdp.clickSelector("#btn-toast-undo");
    await sleep(500);
    const afterUndoTasks = await mainCdp.eval(`window.__TAURI__.core.invoke("list_tasks")`);
    const replayOnlineRes = await postSuggest(ingestPort, onlinePayload);

    pass(
      "1. 线上会议(5m提前) + 5秒无焦点撤销+溯源Toast + 撤销后负缓存防重放",
      onlineRes.accepted === true &&
        onlineRes.reason === "auto_activated" &&
        onlineDiffMins === 5 &&
        Boolean(onlineRes.task?.group_id) &&
        onlineRes.task?.group_id === onlineRes.extra_tasks?.[0]?.group_id &&
        toastState.state === "toast" &&
        !toastState.toastHidden &&
        !toastState.provHidden &&
        toastState.provText?.includes("腾讯会议") &&
        toastState.provLinkText === "meeting.tencent.com/room/123456" &&
        toastState.provLinkTitle === "https://meeting.tencent.com/room/123456" &&
        afterUndoTasks.length === 0 &&
        replayOnlineRes.accepted === false,
      `diff=${onlineDiffMins}m, toastState=${toastState.state}, afterUndo=${afterUndoTasks.length}, replayReason=${replayOnlineRes.reason}`,
    );

    // 2. 线下会议(15m提前)成组展示与胶囊合并 + 历史聊天日期头锚定 + Gemini 同品牌额度覆盖
    const offlineFuture = new Date(Date.now() + 120 * 60_000);
    const offSameDay = offlineFuture.getDate() === new Date().getDate();
    const offlineTimeStr = `${offSameDay ? "今天" : "明天"} ${pad2(offlineFuture.getHours())}:${pad2(offlineFuture.getMinutes())}`;
    const offlineRes = await postSuggest(ingestPort, {
      source: "passive_screen",
      mode: "raw",
      page_title: "微信聊天 - 产品组",
      raw_text: `李四: ${offlineTimeStr} 到公司3号会议室线下开需求评审`,
    });
    const offlineDiffMins =
      offlineRes.task?.schedule?.run_at && offlineRes.extra_tasks?.[0]?.schedule?.run_at
        ? Math.round(
            (new Date(offlineRes.extra_tasks[0].schedule.run_at).getTime() -
              new Date(offlineRes.task.schedule.run_at).getTime()) /
              60_000,
          )
        : -1;

    // 历史聊天日期头 + 昨天明天防误报：若为前年历史消息直接拦截；若昨天消息说"明天(实为今天晚间)"强制进 pending_confirm
    const staleChatRes = await postSuggest(ingestPort, {
      source: "passive_screen",
      mode: "raw",
      raw_text: "2025-01-05 14:20\n张三: 明天下午3点去医院复查",
    });
    const yesterdayHeader = new Date(Date.now() - 86_400_000);
    const yStr = `${formatYmd(yesterdayHeader)} 18:00`;
    const todayEvening = "23:59";
    const histAnchoredRes = await postSuggest(ingestPort, {
      source: "passive_screen",
      mode: "raw",
      raw_text: `${yStr}\n王五: 明天 ${todayEvening} 提交季度汇报材料`,
    });
    if (histAnchoredRes.task?.id) {
      await mainCdp.eval(`window.__TAURI__.core.invoke("dismiss_suggestion", { id: ${JSON.stringify(histAnchoredRes.task.id)} })`);
    }

    // Gemini 同品牌额度刷新原位覆盖
    const q1Res = await postSuggest(ingestPort, {
      source: "passive_screen",
      mode: "raw",
      url: "https://aistudio.google.com/usage",
      raw_text: "Gemini Pro 用量管理\n将在 3小时后刷新",
    });
    const q2Res = await postSuggest(ingestPort, {
      source: "passive_screen",
      mode: "raw",
      url: "https://aistudio.google.com/usage",
      raw_text: "Gemini Pro 用量管理\n将在 4小时30分钟后刷新",
    });

    await sleep(300);
    // 确保从 toast 态完全退回 idle 再点边缘条展开胶囊
    const inToastBeforeExpand = await mainCdp.eval(`document.getElementById('capsule')?.dataset?.state`);
    if (inToastBeforeExpand === 'toast') {
      await mainCdp.clickSelector('#btn-toast-close');
      await sleep(360);
    }
    await mainCdp.clickSelector("#edge-pill");
    await sleep(600);
    const mergedUi = await mainCdp.eval(`(() => ({
      items: document.querySelectorAll('#upcoming-list .task-item').length,
      dualPills: document.querySelectorAll('#upcoming-list .dual-pill').length,
      titles: Array.from(document.querySelectorAll('#upcoming-list .task-title')).map((e) => e.textContent),
    }))()`);
    const geminiTasksCount = (await mainCdp.eval(`window.__TAURI__.core.invoke("list_tasks")`)).filter((t) =>
      t.quota_brand_key === "gemini",
    ).length;

    pass(
      "2. 线下会议15m分组 + 历史日期锚定过滤/待确认 + 同品牌AI额度原位覆盖",
      offlineDiffMins === 15 &&
        mergedUi.dualPills === 2 &&
        staleChatRes.accepted === false &&
        histAnchoredRes.accepted === true &&
        histAnchoredRes.reason === "suggested" &&
        q1Res.accepted === true &&
        q2Res.accepted === true &&
        q2Res.updated_existing === true &&
        q2Res.task?.id === q1Res.task?.id &&
        geminiTasksCount === 1,
      `offDiff=${offlineDiffMins}m, mergedPills=${mergedUi.dualPills}, stale=${staleChatRes.accepted}, hist=${histAnchoredRes.reason}, q2Upd=${q2Res.updated_existing}, gemCnt=${geminiTasksCount}`,
    );

    // 3. 模糊时间询问（被动待确认 + 手动胶囊输入“等下开会”进入时间澄清选择器）
    const passiveFuzzyRes = await postSuggest(ingestPort, {
      source: "passive_clipboard",
      mode: "raw",
      raw_text: "李四: 待会拿快递记得下楼",
    });

    await sleep(300);
    const ensureCapsuleExpand = async () => {
      const st = await mainCdp.eval(`document.getElementById('capsule')?.dataset?.state`);
      if (st !== "expand") {
        if (st === "toast") {
          await mainCdp.clickSelector("#btn-toast-close");
          await sleep(360);
        } else if (st === "suggest") {
          await mainCdp.eval(`window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))`);
          await sleep(360);
        }
        await mainCdp.clickSelector("#edge-pill");
        await sleep(550);
      }
      await mainCdp.mouseMove(120, 40);
    };
    await ensureCapsuleExpand();

    await mainCdp.clickSelector("#nl-input");
    await mainCdp.eval(`(() => {
      const inp = document.getElementById('nl-input');
      inp.focus();
      inp.value = '等下开会';
      inp.dispatchEvent(new Event('input', { bubbles: true }));
    })()`);
    await sleep(150);
    await mainCdp.clickSelector("#btn-submit-input");
    await sleep(750);

    const clarifyDom = await mainCdp.eval(`(() => ({
      hidden: Boolean(document.getElementById('subview-clarify')?.hidden),
      titleVal: document.getElementById('clarify-title')?.value,
      hasCountdownPane: !document.getElementById('clarify-pane-countdown')?.hidden,
      minsChips: document.querySelectorAll('#clarify-min-chips [data-mins]').length,
    }))()`);

    await mainCdp.screenshot(path.join(SCRATCH_DIR, "v4_fuzzy_clarify.png"), true);

    await mainCdp.clickSelector("#clarify-min-chips [data-mins='10']");
    await sleep(120);
    await mainCdp.clickSelector("#btn-confirm-clarify");
    await sleep(750);
    const tasksAfterClarify = await mainCdp.eval(`window.__TAURI__.core.invoke("list_tasks")`);
    const createdFuzzyTask = tasksAfterClarify.find((t) => t.title.includes("开会") && t.status === "active");

    pass(
      "3. 模糊时间双向澄清（「待会拿快递」被动待确认 + 手动「等下开会」倒计时转正式提醒）",
      passiveFuzzyRes.accepted === true &&
        passiveFuzzyRes.reason === "suggested" &&
        passiveFuzzyRes.task?.needs_time_clarification === true &&
        !clarifyDom.hidden &&
        clarifyDom.titleVal?.includes("开会") &&
        clarifyDom.minsChips === 4 &&
        Boolean(createdFuzzyTask?.state?.next_run_at),
      `passiveNeeds=${passiveFuzzyRes.task?.needs_time_clarification}, clarifyHidden=${clarifyDom.hidden}, created=${createdFuzzyTask?.title}`,
    );

    // 4. 设置工作台打开「日历与日程」直达页签 + 按选定日期创建 + 溯源展开 + V2 3分组无截断校验
    await ensureCapsuleExpand();
    await mainCdp.clickSelector("#btn-top-calendar");
    const settingsTarget = await waitCdpTarget(
      cdpPort,
      (t) => t.type === "page" && t.url.startsWith("http://tauri.localhost/settings.html"),
    );
    assert(settingsTarget, "未找到设置/日历窗口 Target");
    setCdp = new CdpClient(settingsTarget.webSocketDebuggerUrl, "SettingsWorkbench");
    await setCdp.connect();
    await sleep(750);

    const calLoaded = await setCdp.eval(`(() => ({
      calHidden: Boolean(document.getElementById('tab-calendar')?.hidden),
      cells: document.querySelectorAll('#cal-grid .cal-cell').length,
      monthLabel: document.getElementById('cal-month-label')?.textContent,
    }))()`);

    // 选中明日格子并按该日期直接新建一条提醒，再点击溯源展开
    const tomorrowStr = formatYmd(new Date(Date.now() + 86_400_000));
    await setCdp.eval(`(() => {
      const cell = document.querySelector('#cal-grid .cal-cell[data-date=${JSON.stringify(tomorrowStr)}]');
      if (cell) cell.click();
      document.getElementById('cal-add-title').value = '日历按日新建示例提醒';
      document.getElementById('cal-add-time').value = '10:30';
    })()`);
    await sleep(150);
    await setCdp.clickSelector("#cal-quick-add-form button[type='submit']");
    await sleep(550);
    // 展开第一条当日日程的溯源抽屉
    await setCdp.eval(`(() => {
      const btn = document.querySelector('#cal-day-list .cal-timeline-item button');
      if (btn && btn.textContent === '溯源') btn.click();
    })()`);
    await setCdp.send("Emulation.setDeviceMetricsOverride", {
      width: 780,
      height: 1060,
      deviceScaleFactor: 1,
      mobile: false,
    });
    await sleep(250);
    await setCdp.screenshot(path.join(SCRATCH_DIR, "v4_calendar_view.png"));

    const calAfterCreate = await setCdp.eval(`(() => ({
      dayItems: Array.from(document.querySelectorAll('#cal-day-list .cal-timeline-title')).map((e) => e.textContent),
      provVisible: Array.from(document.querySelectorAll('#cal-day-list .task-prov-drawer')).some((e) => !e.hidden),
      feedback: document.getElementById('cal-add-feedback')?.textContent,
    }))()`);

    pass(
      "4. 日历与日程视图直达、按具体日期新建提醒及时间轴溯源",
      !calLoaded.calHidden &&
        calLoaded.cells >= 28 &&
        calAfterCreate.dayItems.some((t) => t.includes("日历按日新建示例提醒")) &&
        calAfterCreate.provVisible === true,
      `cells=${calLoaded.cells}, items=${JSON.stringify(calAfterCreate.dayItems)}, provVisible=${calAfterCreate.provVisible}`,
    );

    // 切换 V2 页签验证三段式分组、标签无截断及 4 个新配置字段持久化
    await setCdp.clickSelector("#settings-nav [data-tab='v2']");
    await sleep(450);

    await setCdp.eval(`(() => {
      document.getElementById('cfg-online-meeting-lead').value = '8';
      document.getElementById('cfg-max-agent-watches').value = '4';
      document.getElementById('cfg-agent-watch-interval').value = '36';
      document.getElementById('cfg-agent-watch-ttl').value = '45';
      for (const id of ['cfg-online-meeting-lead','cfg-max-agent-watches','cfg-agent-watch-interval','cfg-agent-watch-ttl']) {
        document.getElementById(id).dispatchEvent(new Event('input', { bubbles: true }));
      }
    })()`);
    await setCdp.clickSelector("#btn-save-config");
    await sleep(500);

    const v2Audit = await setCdp.eval(`(() => {
      const spans = Array.from(document.querySelectorAll('#tab-v2 .field > span:first-child'));
      const truncated = spans
        .filter((s) => s.scrollWidth > s.clientWidth + 2)
        .map((s) => ({ text: s.textContent, sw: s.scrollWidth, cw: s.clientWidth }));
      const groupTitles = Array.from(document.querySelectorAll('#tab-v2 .v2-group-title')).map((e) => e.textContent);
      return {
        groupCount: groupTitles.length,
        truncated,
        onlineVal: document.getElementById('cfg-online-meeting-lead')?.value,
        maxAgentVal: document.getElementById('cfg-max-agent-watches')?.value,
        agentIntervalVal: document.getElementById('cfg-agent-watch-interval')?.value,
        agentTtlVal: document.getElementById('cfg-agent-watch-ttl')?.value,
      };
    })()`);

    await setCdp.send("Emulation.setDeviceMetricsOverride", {
      width: 760,
      height: 920,
      deviceScaleFactor: 1,
      mobile: false,
    });
    await sleep(150);
    await setCdp.screenshot(path.join(SCRATCH_DIR, "v4_settings_v2_full.png"));

    const persistedCfg = JSON.parse(fs.readFileSync(path.join(dataDir, "config.json"), "utf8"));
    pass(
      "5. V2 三段式无截断布局与 4 项新策略字段持久化验证",
      v2Audit.groupCount === 3 &&
        v2Audit.truncated.length === 0 &&
        persistedCfg.sensors?.online_meeting_lead_minutes === 8 &&
        persistedCfg.watcher?.max_active_agent_watches === 4 &&
        persistedCfg.watcher?.agent_search_interval_hours === 36 &&
        persistedCfg.watcher?.agent_search_ttl_days === 45,
      `groups=${v2Audit.groupCount}, truncated=${JSON.stringify(v2Audit.truncated)}, online=${persistedCfg.sensors?.online_meeting_lead_minutes}, maxAgent=${persistedCfg.watcher?.max_active_agent_watches}`,
    );

    const allOk = checks.every((c) => c.ok);
    const totalErrors = (mainCdp?.errors?.length || 0) + (setCdp?.errors?.length || 0);
    if (totalErrors > 0) {
      console.error("Console/Runtime Errors:", [...(mainCdp?.errors || []), ...(setCdp?.errors || [])]);
    }
    assert(allOk, "存在未通过的 V4 E2E 检查项");
    assert(totalErrors === 0, `存在 ${totalErrors} 条 Console/Runtime 错误`);
    console.log("ALL V4 E2E CHECKS PASSED.");
  } finally {
    try { mainCdp?.close(); } catch {}
    try { setCdp?.close(); } catch {}
    try { proc.kill("SIGKILL"); } catch {}
    await sleep(400);
    try { fs.rmSync(dataDir, { recursive: true, force: true }); } catch {}
  }
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
