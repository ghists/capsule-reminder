// Capsule Reminder v1.1.1 右键快捷控制浮窗逻辑
const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const brandIconEl = document.getElementById("pm-brand-icon");
const brandTitleEl = document.getElementById("pm-brand-title");
const btnHdrDndEl = document.getElementById("btn-hdr-dnd");
const btnHdrFloatingEl = document.getElementById("btn-hdr-floating");
const btnHdrSettingsEl = document.getElementById("btn-hdr-settings");
const btnHdrCloseEl = document.getElementById("btn-hdr-close");

const capsuleSummaryEl = document.getElementById("pm-capsule-summary");
const btnCapExpandEl = document.getElementById("btn-cap-expand");
const btnCapCountdownEl = document.getElementById("btn-cap-countdown");
const lblCapCountdownEl = document.getElementById("lbl-cap-countdown");
const btnCapCalendarEl = document.getElementById("btn-cap-calendar");
const btnCapScanEl = document.getElementById("btn-cap-scan");
const lblCapScanEl = document.getElementById("lbl-cap-scan");
const inlineToastEl = document.getElementById("pm-inline-toast");

const tabBtns = Array.from(document.querySelectorAll(".pm-tab-btn"));
const tabPanels = Array.from(document.querySelectorAll(".pm-tab-panel"));

const skinCountEl = document.getElementById("pm-skin-count");
const skinGridEl = document.getElementById("pm-skin-grid");
const btnInlineManageSkinsEl = document.getElementById("btn-inline-manage-skins");

const swDeskEl = document.getElementById("sw-desk");
const swBubblesEl = document.getElementById("sw-bubbles");
const swDesk2El = document.getElementById("sw-desk-2");
const swBubbles2El = document.getElementById("sw-bubbles-2");
const edgeBtns = Array.from(document.querySelectorAll(".pm-seg-btn[data-edge]"));

const rangeScaleEl = document.getElementById("range-scale");
const lblScaleValEl = document.getElementById("lbl-scale-val");
const rangeOpacityEl = document.getElementById("range-opacity");
const lblOpacityValEl = document.getElementById("lbl-opacity-val");

const rigModeTagEl = document.getElementById("pm-rig-mode-tag");
const emoteBtns = Array.from(document.querySelectorAll(".pm-emote-btn[data-emote]"));
const posStatusEl = document.getElementById("pm-pos-status");
const btnResetPosEl = document.getElementById("btn-reset-pos");

const swDndEl = document.getElementById("sw-dnd");
const swFloatingEl = document.getElementById("sw-floating");
const rowClickThroughEl = document.getElementById("row-click-through");
const swClickThroughEl = document.getElementById("sw-click-through");
const swAutostartEl = document.getElementById("sw-autostart");

const btnSysSettingsEl = document.getElementById("btn-sys-settings");
const btnSysSkinsEl = document.getElementById("btn-sys-skins");
const btnSysDatadirEl = document.getElementById("btn-sys-datadir");

const btnFootSkinsEl = document.getElementById("btn-foot-skins");
const btnFootAboutEl = document.getElementById("btn-foot-about");
const btnFootQuitEl = document.getElementById("btn-foot-quit");

let menuState = null;
let inlineToastTimer = null;
let scaleThrottleTimer = null;
let opacityThrottleTimer = null;
let isScanning = false;

function setSwitchChecked(el, checked) {
  if (!el) return;
  el.setAttribute("aria-checked", checked ? "true" : "false");
}

function updateRangeVisual(inputEl, pctTextEl, val, min, max) {
  if (!inputEl) return;
  const clamped = Math.max(min, Math.min(max, Math.round(val)));
  inputEl.value = String(clamped);
  const ratio = ((clamped - min) / Math.max(1, max - min)) * 100;
  inputEl.style.setProperty("--range-pct", `${ratio.toFixed(1)}%`);
  if (pctTextEl) pctTextEl.textContent = `${clamped}%`;
}

function showInlineToast(text, tone = "info", durationMs = 2800) {
  if (!inlineToastEl) return;
  if (inlineToastTimer) {
    clearTimeout(inlineToastTimer);
    inlineToastTimer = null;
  }
  inlineToastEl.textContent = text;
  inlineToastEl.className = `pm-inline-toast${tone === "ok" ? " is-ok" : tone === "warn" ? " is-warn" : ""}`;
  inlineToastEl.hidden = false;
  if (durationMs > 0) {
    inlineToastTimer = setTimeout(() => {
      inlineToastEl.hidden = true;
    }, durationMs);
  }
}

function switchTab(tabId) {
  for (const btn of tabBtns) {
    const active = btn.dataset.tab === tabId;
    btn.classList.toggle("is-active", active);
    btn.setAttribute("aria-selected", active ? "true" : "false");
  }
  for (const panel of tabPanels) {
    panel.hidden = panel.dataset.panel !== tabId;
  }
}

function compactSkinLabel(raw) {
  const s = String(raw || "").trim();
  const short = s.replace(/\s*[\(（][^)）]*[\)）]\s*$/, "").trim();
  return short || s || "默认胶囊";
}

function renderMenuState(state) {
  if (!state) return;
  menuState = state;
  const cfg = state.config || {};
  const ui = cfg.ui || {};
  const fatigue = cfg.fatigue || {};
  const sys = cfg.system || {};

  // 顶部标题与快捷状态
  const skinName = compactSkinLabel(state.active_skin_name || "默认胶囊");
  brandIconEl.textContent = state.active_skin_is_rig ? "🎀" : ui.active_skin === "default" ? "💊" : "🐾";
  brandTitleEl.textContent = `提醒胶囊 · ${skinName}`;
  brandTitleEl.title = state.active_skin_name || skinName;
  btnFootAboutEl.textContent = `版本 v${state.version || "1.1.1"}`;

  const dnd = Boolean(fatigue.dnd_mode);
  const floating = Boolean(ui.floating_mode);
  const clickThrough = Boolean(floating && ui.click_through);
  const showDesk = ui.pet_show_desk !== false;
  const showBubbles = ui.pet_key_bubbles !== false;
  const edge = ui.dock_edge === "left" ? "left" : "right";
  const hasFreePos = ui.pet_x !== null && ui.pet_x !== undefined && ui.pet_y !== null && ui.pet_y !== undefined;

  btnHdrDndEl.classList.toggle("is-active", dnd);
  btnHdrDndEl.setAttribute("aria-pressed", dnd ? "true" : "false");
  btnHdrFloatingEl.classList.toggle("is-active", floating);
  btnHdrFloatingEl.setAttribute("aria-pressed", floating ? "true" : "false");

  // 提醒胶囊摘要徽章
  const summaryParts = [`待办 ${state.active_tasks_count ?? 0}`];
  if ((state.pending_suggestions_count ?? 0) > 0) {
    summaryParts.push(`轻建议 ${state.pending_suggestions_count}`);
  }
  if ((state.missed_digest_count ?? 0) > 0) {
    summaryParts.push(`补报 ${state.missed_digest_count}`);
  }
  capsuleSummaryEl.textContent = summaryParts.join(" · ");
  lblCapCountdownEl.textContent = state.countdown_running ? "计时进行中" : "专注倒计时";

  // 2 列皮肤胶囊
  const skins = Array.isArray(state.skins) ? state.skins : [];
  skinCountEl.textContent = String(skins.length);
  skinGridEl.innerHTML = "";
  for (const skin of skins) {
    const isActiveSkin = skin.id === (ui.active_skin || "default");
    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = `pm-skin-pill${isActiveSkin ? " is-active" : ""}`;
    btn.dataset.skinId = skin.id;
    btn.title = skin.description || skin.name;

    const dot = document.createElement("span");
    dot.className = "pm-skin-dot";

    const ico = document.createElement("span");
    ico.className = "pm-skin-ico";
    ico.textContent = skin.has_rig ? "🎀" : skin.idle_mode === "pet" ? "🐾" : "💊";

    const name = document.createElement("span");
    name.className = "pm-skin-name";
    name.textContent = compactSkinLabel(skin.name || skin.id);

    btn.append(dot, ico, name);
    if (skin.has_rig) {
      const spark = document.createElement("span");
      spark.className = "pm-skin-spark";
      spark.textContent = "✦";
      btn.append(spark);
    }

    btn.addEventListener("click", () => {
      runMenuAction("switch_skin", skin.id);
    });
    skinGridEl.appendChild(btn);
  }

  // 外观 & 互动开关
  setSwitchChecked(swDeskEl, showDesk);
  setSwitchChecked(swBubblesEl, showBubbles);
  setSwitchChecked(swDesk2El, showDesk);
  setSwitchChecked(swBubbles2El, showBubbles);

  for (const btn of edgeBtns) {
    btn.classList.toggle("is-active", btn.dataset.edge === edge);
  }

  // 滑块同步
  const scalePct = Math.round((Number(ui.ui_scale) || 1.0) * 100);
  const opacityPct = Math.round((Number(ui.opacity) || 1.0) * 100);
  updateRangeVisual(rangeScaleEl, lblScaleValEl, scalePct, 70, 150);
  updateRangeVisual(rangeOpacityEl, lblOpacityValEl, opacityPct, 25, 100);

  // 互动页状态
  rigModeTagEl.textContent = state.active_skin_is_rig ? "15层骨骼" : ui.active_skin === "default" ? "侧边胶囊" : "单图桌宠";
  posStatusEl.textContent = hasFreePos ? "自由停靠" : edge === "left" ? "吸附左侧" : "吸附右侧";
  btnResetPosEl.disabled = !hasFreePos;

  // 系统开关
  setSwitchChecked(swDndEl, dnd);
  setSwitchChecked(swFloatingEl, floating);
  setSwitchChecked(swClickThroughEl, clickThrough);
  rowClickThroughEl.classList.toggle("is-disabled", !floating);
  setSwitchChecked(swAutostartEl, Boolean(sys.autostart));
}

async function refreshMenuState() {
  try {
    const state = await invoke("get_pet_menu_state");
    renderMenuState(state);
  } catch (err) {
    showInlineToast(`读取状态失败：${String(err)}`, "warn");
  }
}

async function runMenuAction(action, value = null) {
  try {
    const next = await invoke("pet_menu_action", { action, value });
    if (next) renderMenuState(next);
  } catch (err) {
    showInlineToast(`操作失败：${String(err)}`, "warn");
  }
}

// 事件绑定：顶部与页签
for (const btn of tabBtns) {
  btn.addEventListener("click", () => switchTab(btn.dataset.tab));
}

btnHdrDndEl.addEventListener("click", () => runMenuAction("toggle_dnd"));
btnHdrFloatingEl.addEventListener("click", () => runMenuAction("toggle_floating"));
btnHdrSettingsEl.addEventListener("click", () => runMenuAction("open_settings"));
btnHdrCloseEl.addEventListener("click", () => invoke("hide_pet_context_menu").catch(() => {}));

// 提醒胶囊四大置顶功能
btnCapExpandEl.addEventListener("click", () => runMenuAction("expand_capsule"));
btnCapCountdownEl.addEventListener("click", () => runMenuAction("open_countdown"));
btnCapCalendarEl.addEventListener("click", () => runMenuAction("open_calendar"));
btnCapScanEl.addEventListener("click", async () => {
  if (isScanning) return;
  isScanning = true;
  btnCapScanEl.classList.add("is-busy");
  lblCapScanEl.textContent = "识屏中...";
  try {
    const res = await invoke("scan_screen_now");
    const msg = res?.message || (res?.created_count > 0 ? `已识别并生成 ${res.created_count} 条提醒` : "已完成识屏扫描");
    showInlineToast(msg, res?.created_count > 0 ? "ok" : "info", 3200);
    await refreshMenuState();
  } catch (err) {
    showInlineToast(`识屏失败：${String(err)}`, "warn", 3200);
  } finally {
    isScanning = false;
    btnCapScanEl.classList.remove("is-busy");
    lblCapScanEl.textContent = "识屏提提醒";
  }
});

// 外观与互动控件
btnInlineManageSkinsEl.addEventListener("click", () => runMenuAction("open_settings_skins"));
swDeskEl.addEventListener("click", () => runMenuAction("toggle_desk"));
swDesk2El.addEventListener("click", () => runMenuAction("toggle_desk"));
swBubblesEl.addEventListener("click", () => runMenuAction("toggle_bubbles"));
swBubbles2El.addEventListener("click", () => runMenuAction("toggle_bubbles"));

for (const btn of edgeBtns) {
  btn.addEventListener("click", () => runMenuAction("set_dock_edge", btn.dataset.edge));
}

rangeScaleEl.addEventListener("input", () => {
  const val = Number(rangeScaleEl.value) || 100;
  updateRangeVisual(rangeScaleEl, lblScaleValEl, val, 70, 150);
  if (scaleThrottleTimer) clearTimeout(scaleThrottleTimer);
  scaleThrottleTimer = setTimeout(() => {
    runMenuAction("set_scale", Number((val / 100).toFixed(2)));
  }, 40);
});

rangeOpacityEl.addEventListener("input", () => {
  const val = Number(rangeOpacityEl.value) || 100;
  updateRangeVisual(rangeOpacityEl, lblOpacityValEl, val, 25, 100);
  if (opacityThrottleTimer) clearTimeout(opacityThrottleTimer);
  opacityThrottleTimer = setTimeout(() => {
    runMenuAction("set_opacity", Number((val / 100).toFixed(2)));
  }, 30);
});

for (const btn of emoteBtns) {
  btn.addEventListener("click", () => {
    runMenuAction("emote", btn.dataset.emote);
    const labelMap = { happy: "已触发开心摸头 💖", sleep: "已切换打盹模式 💤", wake: "已唤醒小猫 ⚡" };
    showInlineToast(labelMap[btn.dataset.emote] || "已触发互动", "ok", 1800);
  });
}

btnResetPosEl.addEventListener("click", () => {
  runMenuAction("reset_pos");
  showInlineToast("已将桌宠复位并吸附回屏幕边缘", "ok", 2000);
});

// 系统开关与工作台入口
swDndEl.addEventListener("click", () => runMenuAction("toggle_dnd"));
swFloatingEl.addEventListener("click", () => runMenuAction("toggle_floating"));
swClickThroughEl.addEventListener("click", () => runMenuAction("toggle_click_through"));
swAutostartEl.addEventListener("click", () => runMenuAction("toggle_autostart"));

btnSysSettingsEl.addEventListener("click", () => runMenuAction("open_settings"));
btnSysSkinsEl.addEventListener("click", () => runMenuAction("open_settings_skins"));
btnSysDatadirEl.addEventListener("click", () => runMenuAction("open_data_dir"));

// 底部三按钮
btnFootSkinsEl.addEventListener("click", () => runMenuAction("open_settings_skins"));
btnFootAboutEl.addEventListener("click", () => runMenuAction("open_settings_about"));
btnFootQuitEl.addEventListener("click", () => runMenuAction("quit"));

// Esc 关闭，屏蔽浮窗自身右键菜单
window.addEventListener("keydown", (e) => {
  if (e.key === "Escape") {
    invoke("hide_pet_context_menu").catch(() => {});
  }
});
window.addEventListener("contextmenu", (e) => e.preventDefault());

// 监听后端实时推送，每次呼出或状态变更即时刷新
(async () => {
  await listen("capsule://pet-menu-sync", (event) => {
    if (event.payload) {
      renderMenuState(event.payload);
    } else {
      refreshMenuState();
    }
  });
  await listen("capsule://config-changed", () => refreshMenuState());
  await listen("capsule://skin-changed", () => refreshMenuState());
  await listen("capsule://tasks-changed", () => refreshMenuState());
  await refreshMenuState();
})();
