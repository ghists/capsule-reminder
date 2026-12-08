// Capsule Reminder 右键快捷控制浮窗逻辑（内嵌实时提醒胶囊 + 4款互动小游戏中心 + 可拖动 + 皮肤主题同步）
import {
  loadPetGameProgress,
  hydratePetGameProgress,
  normalizePetGameProgress,
  savePetGameProgress,
  getAffinityInfo,
} from "./capsule/pet_games.js";

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const { getCurrentWindow } = window.__TAURI__.window;

const rootEl = document.getElementById("pet-menu-root");
const skinThemeStyleEl = document.getElementById("skin-theme-style");
const dragHeaderEl = document.getElementById("pm-drag-header");
const brandIconEl = document.getElementById("pm-brand-icon");
const brandTitleEl = document.getElementById("pm-brand-title");
const btnHdrDndEl = document.getElementById("btn-hdr-dnd");
const btnHdrFloatingEl = document.getElementById("btn-hdr-floating");
const btnHdrSettingsEl = document.getElementById("btn-hdr-settings");
const btnHdrCloseEl = document.getElementById("btn-hdr-close");

// 顶部内嵌提醒胶囊元素
const btnCapModeTasksEl = document.getElementById("btn-cap-mode-tasks");
const btnCapModeCdEl = document.getElementById("btn-cap-mode-cd");
const capViewTasksEl = document.getElementById("pm-cap-view-tasks");
const capViewCdEl = document.getElementById("pm-cap-view-cd");
const btnCapCalendarEl = document.getElementById("btn-cap-calendar");
const btnCapScanEl = document.getElementById("btn-cap-scan");
const btnCapExpandEl = document.getElementById("btn-cap-expand");

const nlInputEl = document.getElementById("pm-nl-input");
const btnNlSubmitEl = document.getElementById("btn-nl-submit");
const previewBarEl = document.getElementById("pm-preview-bar");
const previewTitleEl = document.getElementById("pm-preview-title");
const previewMetaEl = document.getElementById("pm-preview-meta");
const btnPreviewConfirmEl = document.getElementById("btn-preview-confirm");
const btnPreviewCancelEl = document.getElementById("btn-preview-cancel");
const inlineToastEl = document.getElementById("pm-inline-toast");
const inboxBarEl = document.getElementById("pm-inbox-bar");
const inboxTextEl = document.getElementById("pm-inbox-text");
const btnInboxOpenEl = document.getElementById("btn-inbox-open");
const btnUpcomingAllEl = document.getElementById("btn-upcoming-all");
const taskListEl = document.getElementById("pm-task-list");

const cdTitleEl = document.getElementById("pm-cd-title");
const cdDigitsEl = document.getElementById("pm-cd-digits");
const btnCdToggleEl = document.getElementById("btn-cd-toggle");
const btnCdAdd5El = document.getElementById("btn-cd-add5");
const btnCdResetEl = document.getElementById("btn-cd-reset");
const btnCdExpandEl = document.getElementById("btn-cd-expand");

// 下方外观 / 互动 / 系统元素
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
const affinityBadgeEl = document.getElementById("pm-affinity-badge");
const snackPillEl = document.getElementById("pm-snack-pill");
const gameBtns = Array.from(document.querySelectorAll(".pm-game-btn[data-pet-game]"));
const flavorBtns = Array.from(document.querySelectorAll(".pm-flavor-pill[data-flavor]"));
const gameStatsBarEl = document.getElementById("pm-game-stats-bar");
const btnFeedSnackEl = document.getElementById("btn-feed-snack");
const btnToggleCrownEl = document.getElementById("btn-toggle-crown");
const btnStopPetGameEl = document.getElementById("btn-stop-pet-game");
const emoteBtns = Array.from(document.querySelectorAll(".pm-emote-btn[data-emote]"));
const autoPeekBtns = Array.from(document.querySelectorAll(".pm-seg-btn[data-autopeek]"));
const btnTogglePeekEl = document.getElementById("btn-toggle-peek");
const posStatusEl = document.getElementById("pm-pos-status");
const btnResetPosEl = document.getElementById("btn-reset-pos");

const swDndEl = document.getElementById("sw-dnd");
const swHideInGameEl = document.getElementById("sw-hide-in-game");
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
let pendingParsedTask = null;
let inlineToastTimer = null;
let scaleThrottleTimer = null;
let opacityThrottleTimer = null;
let isScanning = false;
let isParsing = false;
let activeCapMode = "tasks";
let lastAppliedThemeKey = "";
let activePetGame = null;
let selectedTreatFlavor = loadPetGameProgress().lastFlavor || "tuna";

function renderPetGameSection(snap = null) {
  const prog = snap?.progress || loadPetGameProgress();
  const aff = snap?.affinity || getAffinityInfo(prog.affinity);
  if (snap && "activeGame" in snap) {
    activePetGame = snap.activeGame || null;
  }
  if (snap?.treatFlavor || prog.lastFlavor) {
    selectedTreatFlavor = snap?.treatFlavor || prog.lastFlavor || "tuna";
  }

  if (affinityBadgeEl) {
    affinityBadgeEl.textContent = `Lv.${aff.level} ${aff.title}`;
    affinityBadgeEl.title = aff.nextMin
      ? `亲密度 ${aff.points}/${aff.nextMin}`
      : `亲密度 ${aff.points}（已满级）`;
  }
  if (snackPillEl) {
    snackPillEl.textContent = `🐟 ${prog.fishSnacks ?? 0}`;
  }
  for (const btn of gameBtns) {
    btn.classList.toggle("is-active", Boolean(activePetGame && btn.dataset.petGame === activePetGame));
  }
  for (const btn of flavorBtns) {
    btn.classList.toggle("is-active", btn.dataset.flavor === selectedTreatFlavor);
  }
  if (gameStatsBarEl) {
    gameStatsBarEl.textContent = `喂食 ${prog.treatsFed || 0} · 钓鱼 ${prog.fishCaught || 0} · 激光连扑 ${prog.laserBestCombo || 0} · 接鱼最高 ${prog.whackBestScore || 0}`;
  }
  if (btnFeedSnackEl) {
    btnFeedSnackEl.disabled = (prog.fishSnacks || 0) <= 0;
  }
  if (btnToggleCrownEl) {
    if (prog.crownUnlocked) {
      btnToggleCrownEl.disabled = false;
      btnToggleCrownEl.textContent = prog.wearCrown ? "👑 摘下小皇冠" : "👑 佩戴小皇冠";
    } else {
      btnToggleCrownEl.disabled = true;
      btnToggleCrownEl.textContent = "👑 钓皇冠/Lv.4解锁";
    }
  }
  if (btnStopPetGameEl) {
    btnStopPetGameEl.hidden = !activePetGame;
  }
}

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

function compactSkinLabel(raw) {
  const s = String(raw || "").trim();
  const short = s.replace(/\s*[\(（][^)）]*[\)）]\s*$/, "").trim();
  return short || s || "默认胶囊";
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

// 解析任意 CSS 颜色计算感知亮度，确保任何皮肤主题色上高亮文字都具备高对比度
function computeAccentContrastText() {
  try {
    const probe = document.createElement("span");
    probe.style.color = "var(--pm-accent)";
    probe.style.display = "none";
    document.body.appendChild(probe);
    const rgbStr = getComputedStyle(probe).color;
    probe.remove();
    const m = rgbStr.match(/rgba?\((\d+),\s*(\d+),\s*(\d+)/);
    if (!m) return "#161318";
    const r = Number(m[1]) / 255;
    const g = Number(m[2]) / 255;
    const b = Number(m[3]) / 255;
    const luma = 0.299 * r + 0.587 * g + 0.114 * b;
    return luma > 0.57 ? "#161318" : "#ffffff";
  } catch {
    return "#161318";
  }
}

function applySkinTheme(state) {
  const skinId = state?.active_skin_id || state?.config?.ui?.active_skin || "default";
  const cssText = String(state?.theme_css || "");
  const key = `${skinId}:${cssText.length}:${cssText.slice(0, 64)}`;
  if (rootEl) {
    rootEl.dataset.skinId = skinId;
    rootEl.dataset.skinRig = state?.active_skin_is_rig ? "true" : "false";
  }
  if (key !== lastAppliedThemeKey) {
    lastAppliedThemeKey = key;
    if (skinThemeStyleEl) {
      skinThemeStyleEl.textContent = cssText;
    }
    // 同步立即计算高亮对比文字色，杜绝首帧闪色
    const hasCustomText = getComputedStyle(document.documentElement)
      .getPropertyValue("--pet-menu-accent-text")
      .trim();
    if (!hasCustomText) {
      document.documentElement.style.setProperty("--pm-accent-text", computeAccentContrastText());
    } else {
      document.documentElement.style.removeProperty("--pm-accent-text");
    }
  }
  if (rootEl && !rootEl.classList.contains("is-hydrated")) {
    requestAnimationFrame(() => {
      requestAnimationFrame(() => rootEl.classList.add("is-hydrated"));
    });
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

function switchCapMode(mode) {
  activeCapMode = mode === "countdown" ? "countdown" : "tasks";
  btnCapModeTasksEl.classList.toggle("is-active", activeCapMode === "tasks");
  btnCapModeCdEl.classList.toggle("is-active", activeCapMode === "countdown");
  capViewTasksEl.hidden = activeCapMode !== "tasks";
  capViewCdEl.hidden = activeCapMode !== "countdown";
}

function formatCountdownEta(isoStr, paused) {
  if (paused) return "已暂停";
  if (!isoStr) return "待排期";
  const diffSec = Math.floor((new Date(isoStr).getTime() - Date.now()) / 1000);
  if (Number.isNaN(diffSec)) return "待排期";
  if (diffSec <= 0) return "即将触发";
  if (diffSec < 60) return `${diffSec}秒后`;
  const mins = Math.floor(diffSec / 60);
  if (mins < 60) return `${mins}分钟后`;
  const hrs = Math.floor(mins / 60);
  const remMins = mins % 60;
  if (hrs < 24) return remMins > 0 ? `${hrs}小时${remMins}分后` : `${hrs}小时后`;
  const days = Math.floor(hrs / 24);
  const remHrs = hrs % 24;
  return remHrs > 0 ? `${days}天${remHrs}小时后` : `${days}天后`;
}

function formatScheduleMeta(task) {
  const sched = task?.schedule || {};
  const nextIso = task?.state?.next_run_at || sched.run_at;
  let timePart = "";
  if (nextIso) {
    const d = new Date(nextIso);
    if (!Number.isNaN(d.getTime())) {
      const mm = String(d.getMonth() + 1).padStart(2, "0");
      const dd = String(d.getDate()).padStart(2, "0");
      const hh = String(d.getHours()).padStart(2, "0");
      const mi = String(d.getMinutes()).padStart(2, "0");
      const ss = String(d.getSeconds()).padStart(2, "0");
      timePart = `${mm}/${dd} ${hh}:${mi}:${ss}`;
    }
  }
  const kindMap = { once: "单次", cron: "周期", watch: "盯梢", interval: "间隔" };
  const kind = kindMap[sched.type] || "单次";
  return timePart ? `${kind} · ${timePart}` : kind;
}

function inferCategoryBadge(task) {
  const cat = String(task?.category || "").toLowerCase();
  if (cat === "ai_quota") return "AI 额度";
  if (cat === "meeting_todo") return "会议";
  if (cat === "product_watch") return "盯梢";
  if (cat === "promo_event") return "活动";
  if (cat === "recurring_checkin") return "签到";
  return "";
}

function formatMmSs(totalSecs) {
  const s = Math.max(0, Math.floor(Number(totalSecs) || 0));
  const hrs = Math.floor(s / 3600);
  const mins = Math.floor((s % 3600) / 60);
  const secs = s % 60;
  if (hrs > 0) {
    return `${String(hrs).padStart(2, "0")}:${String(mins).padStart(2, "0")}:${String(secs).padStart(2, "0")}`;
  }
  return `${String(mins).padStart(2, "0")}:${String(secs).padStart(2, "0")}`;
}

function renderMiniCountdown(cd) {
  const state = cd || {};
  const status = String(state.status || "idle").toLowerCase();
  let remaining = Number(state.remaining_secs ?? state.total_secs ?? 1500);
  if (status === "running" && state.end_at) {
    const left = Math.ceil((new Date(state.end_at).getTime() - Date.now()) / 1000);
    if (!Number.isNaN(left)) remaining = Math.max(0, left);
  }
  cdTitleEl.textContent = state.title || "专注倒计时";
  cdDigitsEl.textContent = formatMmSs(remaining);
  btnCdToggleEl.textContent = status === "running" ? "暂停" : status === "paused" ? "继续" : "开始";
  btnCapModeCdEl.textContent = status === "running" ? `计时 ${formatMmSs(remaining)}` : "倒计时";
}

function renderUpcomingTasks(state) {
  const tasks = Array.isArray(state?.upcoming_tasks) ? state.upcoming_tasks : [];
  const totalCount = state?.active_tasks_count ?? tasks.length;
  btnUpcomingAllEl.textContent = `全部 ${totalCount} 条`;

  // 补报 / 待确认轻建议汇总条
  const missed = state?.missed_digest_count ?? 0;
  const pending = state?.pending_suggestions_count ?? 0;
  if (missed > 0 || pending > 0) {
    const parts = [];
    if (pending > 0) parts.push(`${pending} 条待确认轻建议`);
    if (missed > 0) parts.push(`${missed} 条离线补报`);
    inboxTextEl.textContent = `✨ ${parts.join(" · ")}`;
    inboxBarEl.hidden = false;
  } else {
    inboxBarEl.hidden = true;
  }

  taskListEl.innerHTML = "";
  if (tasks.length === 0) {
    const empty = document.createElement("div");
    empty.className = "pm-task-empty";
    empty.textContent = "暂无即将触发的提醒，上方输入一句话立刻创建";
    taskListEl.appendChild(empty);
    return;
  }

  for (const task of tasks) {
    const paused = Boolean(task?.state?.paused || task?.enabled === false);
    const card = document.createElement("div");
    card.className = `pm-task-item${paused ? " is-paused" : ""}`;
    card.dataset.taskId = task.id;

    const row1 = document.createElement("div");
    row1.className = "pm-task-row1";

    const titleWrap = document.createElement("div");
    titleWrap.className = "pm-task-title-wrap";
    const titleEl = document.createElement("span");
    titleEl.className = "pm-task-title";
    titleEl.textContent = task.title || "未命名提醒";
    titleEl.title = task.title || "";
    titleWrap.appendChild(titleEl);

    const badgeText = inferCategoryBadge(task);
    if (badgeText) {
      const tag = document.createElement("span");
      tag.className = "pm-task-tag";
      tag.textContent = badgeText;
      titleWrap.appendChild(tag);
    }

    const eta = document.createElement("span");
    eta.className = "pm-task-eta";
    eta.dataset.etaIso = task?.state?.next_run_at || task?.schedule?.run_at || "";
    eta.dataset.etaPaused = paused ? "1" : "0";
    eta.textContent = formatCountdownEta(eta.dataset.etaIso, paused);

    row1.append(titleWrap, eta);

    const meta = document.createElement("div");
    meta.className = "pm-task-meta";
    meta.textContent = formatScheduleMeta(task);

    const actions = document.createElement("div");
    actions.className = "pm-task-actions";

    const mkBtn = (label, cls, onClick) => {
      const b = document.createElement("button");
      b.type = "button";
      b.className = `pm-task-act${cls ? ` ${cls}` : ""}`;
      b.textContent = label;
      b.addEventListener("click", (e) => {
        e.stopPropagation();
        onClick();
      });
      return b;
    };

    actions.append(
      mkBtn("专注", "pm-task-act-primary", async () => {
        try {
          await invoke("start_task_pomodoro", { taskId: task.id, title: task.title, focusSecs: null });
          switchCapMode("countdown");
          await refreshMenuState();
          showInlineToast(`已开始专注：${task.title}`, "ok", 2200);
        } catch (err) {
          showInlineToast(`启动专注失败：${String(err)}`, "warn");
        }
      }),
      mkBtn("+15m", "", async () => {
        try {
          await invoke("shift_task_time", { id: task.id, deltaMinutes: 15 });
          await refreshMenuState();
          showInlineToast(`已顺延 15 分钟：${task.title}`, "ok", 1800);
        } catch (err) {
          showInlineToast(`顺延失败：${String(err)}`, "warn");
        }
      }),
      mkBtn("+1h", "", async () => {
        try {
          await invoke("shift_task_time", { id: task.id, deltaMinutes: 60 });
          await refreshMenuState();
          showInlineToast(`已顺延 1 小时：${task.title}`, "ok", 1800);
        } catch (err) {
          showInlineToast(`顺延失败：${String(err)}`, "warn");
        }
      }),
      mkBtn(paused ? "恢复" : "暂停", "", async () => {
        try {
          await invoke("toggle_task", { id: task.id, enabled: paused });
          await refreshMenuState();
        } catch (err) {
          showInlineToast(`切换状态失败：${String(err)}`, "warn");
        }
      }),
      mkBtn("删除", "pm-task-act-danger", async () => {
        try {
          await invoke("delete_task", { id: task.id });
          await refreshMenuState();
          showInlineToast(`已删除：${task.title}`, "info", 1600);
        } catch (err) {
          showInlineToast(`删除失败：${String(err)}`, "warn");
        }
      }),
    );

    card.append(row1, meta, actions);
    taskListEl.appendChild(card);
  }
}

function renderMenuState(state) {
  if (!state) return;
  menuState = state;
  applySkinTheme(state);

  const cfg = state.config || {};
  const ui = cfg.ui || {};
  const fatigue = cfg.fatigue || {};
  const sys = cfg.system || {};

  // 顶部标题与快捷状态
  const skinName = compactSkinLabel(state.active_skin_name || "默认胶囊");
  brandIconEl.textContent = state.active_skin_is_rig ? "🎀" : ui.active_skin === "default" ? "💊" : "🐾";
  brandTitleEl.textContent = `提醒胶囊 · ${skinName}`;
  brandTitleEl.title = state.active_skin_name || skinName;
  btnFootAboutEl.textContent = state.version ? `检查更新 v${state.version}` : "检查更新";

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

  // 渲染顶部内嵌提醒胶囊
  renderUpcomingTasks(state);
  renderMiniCountdown(state.countdown);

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

    btn.addEventListener("click", () => runMenuAction("switch_skin", skin.id));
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
  renderPetGameSection();
  const autoPeekSecs = Number.isFinite(Number(ui.pet_auto_peek_secs)) ? Number(ui.pet_auto_peek_secs) : 30;
  const peekEdge = ui.pet_peek_edge === "left" || ui.pet_peek_edge === "right" ? ui.pet_peek_edge : "none";
  for (const btn of autoPeekBtns) {
    btn.classList.toggle("is-active", Number(btn.dataset.autopeek) === autoPeekSecs);
  }
  rigModeTagEl.textContent = state.active_skin_is_rig ? "15层骨骼" : ui.active_skin === "default" ? "侧边胶囊" : "单图桌宠";
  posStatusEl.textContent =
    peekEdge !== "none"
      ? peekEdge === "left"
        ? "藏匿左边框"
        : "藏匿右边框"
      : hasFreePos
        ? "自由停靠"
        : edge === "left"
          ? "吸附左侧"
          : "吸附右侧";
  if (btnTogglePeekEl) {
    btnTogglePeekEl.textContent = peekEdge !== "none" ? "从边框拉出桌面" : "缩进屏幕边框";
  }
  btnResetPosEl.disabled = !hasFreePos && peekEdge === "none";

  // 系统开关
  setSwitchChecked(swDndEl, dnd);
  setSwitchChecked(swHideInGameEl, ui.hide_in_game !== false);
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

function showParsedPreview(preview) {
  const task = preview?.task;
  if (!task) return;
  pendingParsedTask = task;
  previewTitleEl.textContent = task.title || "新建提醒";
  previewMetaEl.textContent = formatScheduleMeta(task);
  previewBarEl.hidden = false;
}

function clearParsedPreview() {
  pendingParsedTask = null;
  previewBarEl.hidden = true;
}

async function submitQuickInput() {
  const raw = (nlInputEl.value || "").trim();
  if (!raw || isParsing) return;

  // 支持 /timer 25m 快捷开启倒计时
  const timerMatch = raw.match(/^\/(?:timer|cd|pomo)\s+(\d+)\s*([smh]?)(?:\s+(.*))?$/i);
  if (timerMatch) {
    const n = Math.max(1, Number(timerMatch[1]));
    const unit = (timerMatch[2] || "m").toLowerCase();
    const secs = unit === "h" ? n * 3600 : unit === "s" ? n : n * 60;
    const title = (timerMatch[3] || "").trim() || "快捷专注";
    try {
      await invoke("start_countdown", { title, durationSecs: secs });
      nlInputEl.value = "";
      switchCapMode("countdown");
      await refreshMenuState();
      showInlineToast(`已启动倒计时：${title}`, "ok", 2200);
    } catch (err) {
      showInlineToast(`倒计时失败：${String(err)}`, "warn");
    }
    return;
  }

  isParsing = true;
  btnNlSubmitEl.textContent = "…";
  try {
    const preview = await invoke("parse_natural_language", { input: raw });
    if (preview?.task) {
      if (menuState?.config?.ui?.auto_save_parsed) {
        await invoke("save_task", { task: preview.task });
        nlInputEl.value = "";
        clearParsedPreview();
        await refreshMenuState();
        showInlineToast(`已创建提醒：${preview.task.title}`, "ok", 2400);
      } else {
        showParsedPreview(preview);
      }
    } else {
      showInlineToast("未能识别出时间，试试「15分钟后开会」", "warn");
    }
  } catch (err) {
    showInlineToast(`解析失败：${String(err)}`, "warn");
  } finally {
    isParsing = false;
    btnNlSubmitEl.textContent = "↵";
  }
}

async function handleImagePaste(file) {
  if (!file || isParsing) return;
  isParsing = true;
  showInlineToast("正在离线 OCR 识别截图内容...", "info", 0);
  try {
    const bmp = await createImageBitmap(file);
    const canvas = document.createElement("canvas");
    canvas.width = bmp.width;
    canvas.height = bmp.height;
    const g = canvas.getContext("2d");
    g.drawImage(bmp, 0, 0);
    const imgData = g.getImageData(0, 0, bmp.width, bmp.height);
    bmp.close();
    let binary = "";
    const bytes = imgData.data;
    const chunk = 0x8000;
    for (let i = 0; i < bytes.length; i += chunk) {
      binary += String.fromCharCode(...bytes.subarray(i, i + chunk));
    }
    const rgbaBase64 = btoa(binary);
    const preview = await invoke("parse_image_natural_language", {
      width: canvas.width,
      height: canvas.height,
      rgbaBase64,
    });
    if (preview?.task) {
      showParsedPreview(preview);
      showInlineToast("已从截图识别出提醒，点击确认保存", "ok", 2600);
    } else {
      showInlineToast("截图中未检测到明确提醒时间", "warn", 2600);
    }
  } catch (err) {
    showInlineToast(`截图识别失败：${String(err)}`, "warn", 3000);
  } finally {
    isParsing = false;
  }
}

// ==================== 顶部标题栏原生拖动（防失焦误关） ====================
dragHeaderEl.addEventListener("mousedown", async (e) => {
  if (e.button !== 0) return;
  if (e.target.closest("button")) return;
  e.preventDefault();
  try {
    await invoke("pet_menu_action", { action: "begin_drag", value: null });
    await getCurrentWindow().startDragging();
  } catch {
    // 忽略拖放中断
  } finally {
    invoke("pet_menu_action", { action: "end_drag", value: null }).catch(() => {});
  }
});

// 顶部快捷图标
btnHdrDndEl.addEventListener("click", () => runMenuAction("toggle_dnd"));
btnHdrFloatingEl.addEventListener("click", () => runMenuAction("toggle_floating"));
btnHdrSettingsEl.addEventListener("click", () => runMenuAction("open_settings"));
btnHdrCloseEl.addEventListener("click", () => invoke("hide_pet_context_menu").catch(() => {}));

// 顶部内嵌提醒胶囊事件
btnCapModeTasksEl.addEventListener("click", () => switchCapMode("tasks"));
btnCapModeCdEl.addEventListener("click", () => switchCapMode("countdown"));
btnCapCalendarEl.addEventListener("click", () => runMenuAction("open_calendar"));
btnCapExpandEl.addEventListener("click", () => runMenuAction("expand_capsule"));
btnUpcomingAllEl.addEventListener("click", () => runMenuAction("expand_capsule"));
btnInboxOpenEl.addEventListener("click", () => runMenuAction("expand_capsule"));

btnCapScanEl.addEventListener("click", async () => {
  if (isScanning) return;
  isScanning = true;
  btnCapScanEl.classList.add("is-busy");
  btnCapScanEl.textContent = "识屏中";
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
    btnCapScanEl.textContent = "识屏";
  }
});

btnNlSubmitEl.addEventListener("click", submitQuickInput);
nlInputEl.addEventListener("keydown", (e) => {
  if (e.key === "Enter" && !e.isComposing) {
    e.preventDefault();
    submitQuickInput();
  }
});
nlInputEl.addEventListener("paste", (e) => {
  const items = Array.from(e.clipboardData?.items || []);
  const imgItem = items.find((it) => it.type.startsWith("image/"));
  if (imgItem) {
    e.preventDefault();
    handleImagePaste(imgItem.getAsFile());
  }
});

btnPreviewConfirmEl.addEventListener("click", async () => {
  if (!pendingParsedTask) return;
  const toSave = pendingParsedTask;
  try {
    await invoke("save_task", { task: toSave });
    nlInputEl.value = "";
    clearParsedPreview();
    await refreshMenuState();
    showInlineToast(`已创建提醒：${toSave.title}`, "ok", 2200);
  } catch (err) {
    showInlineToast(`保存失败：${String(err)}`, "warn");
  }
});
btnPreviewCancelEl.addEventListener("click", clearParsedPreview);

// 迷你倒计时按钮
btnCdToggleEl.addEventListener("click", async () => {
  const st = String(menuState?.countdown?.status || "idle").toLowerCase();
  try {
    if (st === "running") {
      await invoke("pause_countdown");
    } else if (st === "paused") {
      await invoke("resume_countdown");
    } else {
      await invoke("start_countdown", { title: "专注倒计时", durationSecs: 1500 });
    }
    await refreshMenuState();
  } catch (err) {
    showInlineToast(`倒计时操作失败：${String(err)}`, "warn");
  }
});
btnCdAdd5El.addEventListener("click", async () => {
  try {
    await invoke("add_countdown_seconds", { deltaSecs: 300 });
    await refreshMenuState();
  } catch (err) {
    showInlineToast(`加时失败：${String(err)}`, "warn");
  }
});
btnCdResetEl.addEventListener("click", async () => {
  try {
    await invoke("reset_countdown");
    await refreshMenuState();
  } catch (err) {
    showInlineToast(`重置失败：${String(err)}`, "warn");
  }
});
btnCdExpandEl.addEventListener("click", () => runMenuAction("open_countdown"));

// 下方页签与外挂皮肤/外观/互动/系统事件
for (const btn of tabBtns) {
  btn.addEventListener("click", () => switchTab(btn.dataset.tab));
}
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

for (const btn of gameBtns) {
  btn.addEventListener("click", () => {
    if (!menuState?.active_skin_is_rig) {
      showInlineToast("请先在「外观」页切换为骨骼桌宠皮肤再畅玩互动小游戏~", "warn", 2600);
      return;
    }
    const game = btn.dataset.petGame;
    runMenuAction("pet_game", {
      cmd: "start",
      game,
      flavor: selectedTreatFlavor,
    });
  });
}

for (const btn of flavorBtns) {
  btn.addEventListener("click", () => {
    const flavor = btn.dataset.flavor || "tuna";
    selectedTreatFlavor = flavor;
    for (const b of flavorBtns) {
      b.classList.toggle("is-active", b.dataset.flavor === flavor);
    }
    runMenuAction("pet_game", { cmd: "set_flavor", flavor });
    showInlineToast(`已选择${btn.textContent.trim()}口味`, "ok", 1400);
  });
}

if (btnFeedSnackEl) {
  btnFeedSnackEl.addEventListener("click", () => {
    if (!menuState?.active_skin_is_rig) {
      showInlineToast("切换为骨骼桌宠即可喂小鱼干互动~", "warn", 2200);
      return;
    }
    runMenuAction("pet_game", { cmd: "feed_snack" });
    showInlineToast("已投喂小鱼干 🐟 亲密度 +12", "ok", 1800);
  });
}

if (btnToggleCrownEl) {
  btnToggleCrownEl.addEventListener("click", () => {
    runMenuAction("pet_game", { cmd: "toggle_crown" });
  });
}

if (btnStopPetGameEl) {
  btnStopPetGameEl.addEventListener("click", () => {
    activePetGame = null;
    runMenuAction("pet_game", { cmd: "stop" });
    renderPetGameSection();
    showInlineToast("已结束互动小游戏", "info", 1500);
  });
}

for (const btn of emoteBtns) {
  btn.addEventListener("click", () => {
    runMenuAction("emote", btn.dataset.emote);
    const labelMap = { happy: "已触发开心摸头 💖", sleep: "已切换打盹模式 💤", wake: "已唤醒小猫 ⚡" };
    showInlineToast(labelMap[btn.dataset.emote] || "已触发互动", "ok", 1800);
  });
}

for (const btn of autoPeekBtns) {
  btn.addEventListener("click", () => {
    const secs = Number(btn.dataset.autopeek) || 0;
    runMenuAction("set_auto_peek_secs", secs);
    showInlineToast(secs > 0 ? `已设为 ${secs} 秒不打字自动缩进边框` : "已关闭空闲自动缩边", "ok", 1800);
  });
}

if (btnTogglePeekEl) {
  btnTogglePeekEl.addEventListener("click", () => {
    runMenuAction("toggle_manual_peek");
  });
}

btnResetPosEl.addEventListener("click", () => {
  runMenuAction("reset_pos");
  showInlineToast("已将桌宠复位并吸附回屏幕边缘", "ok", 2000);
});

swDndEl.addEventListener("click", () => runMenuAction("toggle_dnd"));
if (swHideInGameEl) {
  swHideInGameEl.addEventListener("click", () => runMenuAction("toggle_hide_in_game"));
}
swFloatingEl.addEventListener("click", () => runMenuAction("toggle_floating"));
swClickThroughEl.addEventListener("click", () => runMenuAction("toggle_click_through"));
swAutostartEl.addEventListener("click", () => runMenuAction("toggle_autostart"));

btnSysSettingsEl.addEventListener("click", () => runMenuAction("open_settings"));
btnSysSkinsEl.addEventListener("click", () => runMenuAction("open_settings_skins"));
btnSysDatadirEl.addEventListener("click", () => runMenuAction("open_data_dir"));

btnFootSkinsEl.addEventListener("click", () => runMenuAction("open_settings_skins"));
let checkingUpdate = false;
btnFootAboutEl.addEventListener("click", async () => {
  if (checkingUpdate) return;
  checkingUpdate = true;
  const oldLabel = btnFootAboutEl.textContent;
  btnFootAboutEl.textContent = "检查中...";
  try {
    const res = await invoke("check_github_update");
    if (res?.has_update) {
      showInlineToast(`发现新版本 v${res.latest_version}，正在打开下载页`, "ok", 3200);
      if (res.html_url) {
        invoke("open_provenance_url", { url: res.html_url }).catch(() => {});
      }
    } else {
      showInlineToast(`当前 v${res?.current_version || menuState?.version || ""} 已是最新版本`, "ok", 2600);
    }
  } catch (err) {
    showInlineToast(`检查更新失败，可点关于页重试`, "error", 2800);
    console.error("检查更新失败", err);
  } finally {
    checkingUpdate = false;
    btnFootAboutEl.textContent = oldLabel;
  }
});
btnFootQuitEl.addEventListener("click", () => runMenuAction("quit"));

window.addEventListener("keydown", (e) => {
  if (e.key === "Escape") {
    if (pendingParsedTask) {
      clearParsedPreview();
      return;
    }
    invoke("hide_pet_context_menu").catch(() => {});
  }
});
window.addEventListener("contextmenu", (e) => {
  if (e.target !== nlInputEl) e.preventDefault();
});

// 每秒轻量刷新任务倒计时与专注计时器显示（浮窗隐藏时不消耗额外渲染）
setInterval(() => {
  if (document.hidden || !menuState) return;
  for (const el of taskListEl.querySelectorAll(".pm-task-eta")) {
    el.textContent = formatCountdownEta(el.dataset.etaIso, el.dataset.etaPaused === "1");
  }
  if (menuState.countdown?.status === "running") {
    renderMiniCountdown(menuState.countdown);
  }
}, 1000);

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
  await listen("capsule://pet-game-sync", (event) => {
    renderPetGameSection(event.payload || null);
  });
  await listen("capsule://pet-progress-updated", (event) => {
    if (event.payload) {
      const normalized = normalizePetGameProgress(event.payload);
      savePetGameProgress(normalized, { skipDiskSync: true });
      renderPetGameSection({ progress: normalized });
    }
  });
  await listen("capsule://countdown-updated", (event) => {
    if (menuState && event.payload) {
      menuState.countdown = event.payload;
      renderMiniCountdown(event.payload);
    }
  });
  await hydratePetGameProgress(invoke);
  await refreshMenuState();
})();
