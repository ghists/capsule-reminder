// 纯原生 ES Module 主胶囊协调器：状态机、悬浮窗/穿透控制、输入与粘贴分发及子控制器装配

import { formatLocalTime, stripLeadSuffix } from "./shared/format.js";
import { createCapsuleProvenanceControl, fillProvenanceDrawer } from "./shared/provenance.js";
import { createToastController } from "./capsule/toast.js";
import { extractClipboardImagePayload } from "./capsule/image_paste.js";
import { createMissedDigestController } from "./capsule/missed_digest.js";
import { createCountdownController, parseTimerSlashArgs } from "./capsule/countdown.js";
import { createTaskViewsController, formatParseSource } from "./capsule/task_views.js";
import { createSuggestCardController } from "./capsule/suggest_card.js";
import { createTaskFormsController } from "./capsule/task_forms.js";
import { createSkinMediaController } from "./capsule/skin_media.js";
import { createAlertQueueController } from "./capsule/alert_queue.js";
import { setupPointerDrag } from "./capsule/pointer_drag.js";

const tauriGlobal = window.__TAURI__;
const invoke = (cmd, args = {}) => tauriGlobal.core.invoke(cmd, args);
const listen = (eventName, handler) => tauriGlobal.event.listen(eventName, handler);
const emit = (eventName, payload) => tauriGlobal.event.emit(eventName, payload);
const convertFileSrc = (path) => tauriGlobal.core.convertFileSrc(path);

const capsuleEl = document.getElementById("capsule");
const edgePillEl = document.getElementById("edge-pill");
const petDockEl = document.getElementById("pet-dock");
const petRigCanvasEl = document.getElementById("pet-rig-canvas");
const petSpriteEl = document.getElementById("pet-sprite");
const petInboxBadgeEl = document.getElementById("pet-inbox-badge");
const petSoonBubbleEl = document.getElementById("pet-soon-bubble");
const petGameHudEl = document.getElementById("pet-game-hud");
const petGameHudLabelEl = document.getElementById("pet-game-hud-label");
const btnPetGameExitEl = document.getElementById("btn-pet-game-exit");
const capsulePanelEl = document.getElementById("capsule-panel");
const btnModeTasksEl = document.getElementById("btn-mode-tasks");
const btnModeCountdownEl = document.getElementById("btn-mode-countdown");
const btnToggleFloatingEl = document.getElementById("btn-toggle-floating");
const btnToggleClickThroughEl = document.getElementById("btn-toggle-click-through");
const btnTopCalendarEl = document.getElementById("btn-top-calendar");
const btnTopSettingsEl = document.getElementById("btn-top-settings");
const clickThroughBannerEl = document.getElementById("click-through-banner");

const viewExpandEl = document.getElementById("view-expand");
const viewCountdownEl = document.getElementById("view-countdown");
const viewAlertEl = document.getElementById("view-alert");
const viewLaunchEl = document.getElementById("view-launch");
const viewSuggestEl = document.getElementById("view-suggest");
const viewToastEl = document.getElementById("view-toast");

const nlInputEl = document.getElementById("nl-input");
const btnSubmitInputEl = document.getElementById("btn-submit-input");
const slashHintsEl = document.getElementById("slash-hints");
const expandStatusEl = document.getElementById("expand-status");
const floatingUndoBannerEl = document.getElementById("floating-undo-banner");

const subviewUpcomingEl = document.getElementById("subview-upcoming");
const subviewPreviewEl = document.getElementById("subview-preview");
const subviewClarifyEl = document.getElementById("subview-clarify");
const subviewEditEl = document.getElementById("subview-edit");
const subviewListEl = document.getElementById("subview-list");
const subviewInboxEl = document.getElementById("subview-inbox");
const subviewWatchEl = document.getElementById("subview-watch");
const subviewSkinEl = document.getElementById("subview-skin");
const subviewSettingsEl = document.getElementById("subview-settings");
const subviewWelcomeEl = document.getElementById("subview-welcome");
const welcomeHotkeyLabelEl = document.getElementById("welcome-hotkey-label");
const welcomeHotkeyWarnEl = document.getElementById("welcome-hotkey-warn");
const welcomeOptScreenEl = document.getElementById("welcome-opt-screen");
const welcomeOptClipEl = document.getElementById("welcome-opt-clipboard");
const welcomeOptAutoEl = document.getElementById("welcome-opt-autostart");

const edgeInboxDotEl = document.getElementById("edge-inbox-dot");
const listSearchInputEl = document.getElementById("list-search-input");
const cdStatusHintEl = document.getElementById("cd-status-hint");
const settingsFormEl = document.getElementById("settings-form");
const btnConfirmPreviewEl = document.getElementById("btn-confirm-preview");
const alertTitleEl = document.getElementById("alert-title");
const alertMessageEl = document.getElementById("alert-message");
const alertLaunchLogEl = document.getElementById("alert-launch-log");
const btnAlertProvToggleEl = document.getElementById("btn-alert-prov-toggle");
const alertProvDrawerEl = document.getElementById("alert-prov-drawer");
const btnAlertSnoozeEl = document.getElementById("btn-alert-snooze");
const alertSnoozePresetsEl = document.getElementById("alert-snooze-presets");
const launchBadgeEl = document.getElementById("launch-badge");
const launchTaskTitleEl = document.getElementById("launch-task-title");
const launchListEl = document.getElementById("launch-list");
const launchErrorActionsEl = document.getElementById("launch-error-actions");

const LEAVE_COLLAPSE_DELAY_MS = 340;
const LEAVE_ANIMATION_MS = 225;

let currentState = "idle";
let currentSubview = "upcoming";
let currentConfig = null;
let cachedTasks = [];
let pendingPreview = null;
let isBusy = false;
let busyInputText = "";
let previewShownAt = 0;

let transitionSeq = 0;
let hoverTimer = null;
let autoCollapseTimer = null;
let leaveCollapseTimer = null;
let countdownTimer = null;
let cdTickTimer = null;
let expandOpenedAt = 0;
let expandOpenedByHover = false;
let suppressBlurUntil = 0;
let suppressClickUntil = 0;
let isPointerInside = false;
let isDragging = false;

let skinMediaCtrl = null;
let countdownCtrl = null;
let taskViewsCtrl = null;
let taskFormsCtrl = null;
let suggestCtrl = null;
let toastCtrl = null;
let missedDigestCtrl = null;
let alertQueueCtrl = null;

function openProvenanceUrlSafe(url) {
  invoke("open_provenance_url", { url }).catch((err) => showExpandStatus(String(err), "error"));
}

const isFloatingMode = () => Boolean(currentConfig?.ui?.floating_mode);
const isCountdownMode = () => Boolean(currentConfig?.ui?.countdown_mode);
const isClickThrough = () => Boolean(currentConfig?.ui?.floating_mode && currentConfig?.ui?.click_through);

function clampNumber(raw, fallback, min, max) {
  const val = typeof raw === "number" && Number.isFinite(raw) ? raw : fallback;
  return Math.min(max, Math.max(min, val));
}

const getUiScale = () => clampNumber(currentConfig?.ui?.ui_scale, 1.0, 0.7, 1.5);
const getUiOpacity = () => clampNumber(currentConfig?.ui?.opacity, 1.0, 0.2, 1.0);
const getUiBgOpacity = () => clampNumber(currentConfig?.ui?.bg_opacity, 0.94, 0.0, 1.0);

function syncModeUi() {
  const floating = isFloatingMode();
  const clickThrough = isClickThrough();
  const countdownTabActive = currentState === "countdown" || isCountdownMode();
  const scale = getUiScale();
  const opacity = getUiOpacity();
  const bgOpacity = getUiBgOpacity();

  capsuleEl.dataset.edge = currentConfig?.ui?.dock_edge === "left" ? "left" : "right";
  capsuleEl.dataset.floating = String(floating);
  capsuleEl.dataset.clickThrough = String(clickThrough);
  capsuleEl.dataset.lowBg = String(bgOpacity <= 0.35);

  capsuleEl.style.setProperty("--ui-scale", scale.toFixed(2));
  capsuleEl.style.setProperty("--ui-opacity", opacity.toFixed(2));
  capsuleEl.style.setProperty("--ui-bg-opacity", bgOpacity.toFixed(2));

  if (clickThrough) {
    countdownCtrl?.collapseInlineEditors();
  }

  btnToggleFloatingEl.classList.toggle("is-active", floating);
  btnToggleFloatingEl.textContent = floating ? "常驻中" : "常驻";
  btnToggleClickThroughEl.hidden = !floating;
  btnToggleClickThroughEl.classList.toggle("is-active", clickThrough);
  clickThroughBannerEl.hidden = !clickThrough;

  btnModeTasksEl.classList.toggle("is-active", !countdownTabActive);
  btnModeCountdownEl.classList.toggle("is-active", countdownTabActive);
}

function clearTimers() {
  if (hoverTimer) {
    clearTimeout(hoverTimer);
    hoverTimer = null;
  }
  if (autoCollapseTimer) {
    clearTimeout(autoCollapseTimer);
    autoCollapseTimer = null;
  }
  if (leaveCollapseTimer) {
    clearTimeout(leaveCollapseTimer);
    leaveCollapseTimer = null;
  }
  suggestCtrl?.clearAutoHideTimer();
  toastCtrl?.clearToastTimers();
}

function stopCountdownLoop() {
  if (countdownTimer) {
    clearInterval(countdownTimer);
    countdownTimer = null;
  }
}

function startCountdownLoop() {
  stopCountdownLoop();
  countdownTimer = setInterval(() => {
    if (currentState === "expand" && currentSubview === "upcoming") {
      taskViewsCtrl?.updateUpcomingCountdowns();
    }
  }, 1000);
}

function stopCdDisplayLoop() {
  if (cdTickTimer) {
    clearInterval(cdTickTimer);
    cdTickTimer = null;
  }
}

function startCdDisplayLoop() {
  stopCdDisplayLoop();
  cdTickTimer = setInterval(() => {
    if (currentState === "countdown") {
      countdownCtrl?.renderCountdownView();
    }
  }, 500);
}

function showExpandStatus(message, tone = "info") {
  if (!message) {
    expandStatusEl.hidden = true;
    expandStatusEl.textContent = "";
    expandStatusEl.removeAttribute("data-tone");
  } else {
    expandStatusEl.hidden = false;
    expandStatusEl.textContent = message;
    expandStatusEl.dataset.tone = tone;
  }
  syncWindowHeight();
}

function showCdHint(message, tone = "info") {
  if (!message) {
    cdStatusHintEl.hidden = true;
    cdStatusHintEl.textContent = "";
    cdStatusHintEl.removeAttribute("data-tone");
  } else {
    cdStatusHintEl.hidden = false;
    cdStatusHintEl.textContent = message;
    cdStatusHintEl.dataset.tone = tone;
  }
  syncWindowHeight();
}

function setSubview(name) {
  currentSubview = name;
  subviewUpcomingEl.hidden = name !== "upcoming";
  subviewPreviewEl.hidden = name !== "preview";
  if (subviewClarifyEl) {
    subviewClarifyEl.hidden = name !== "clarify";
  }
  subviewEditEl.hidden = name !== "edit";
  subviewListEl.hidden = name !== "list";
  subviewInboxEl.hidden = name !== "inbox";
  subviewWatchEl.hidden = name !== "watch";
  subviewSkinEl.hidden = name !== "skin";
  subviewSettingsEl.hidden = name !== "settings";
  if (subviewWelcomeEl) {
    subviewWelcomeEl.hidden = name !== "welcome";
  }
  if (name === "upcoming") {
    taskViewsCtrl?.renderUpcomingTasks();
    startCountdownLoop();
  } else {
    stopCountdownLoop();
    if (name === "list") {
      taskViewsCtrl?.renderAllTasks();
    } else if (name === "inbox") {
      taskViewsCtrl?.renderInboxTasks();
    } else if (name === "watch") {
      taskViewsCtrl?.renderWatchTasks();
    }
  }
  syncWindowHeight();
}

const measurePanelHeight = (fallback = 220) =>
  Math.ceil((capsulePanelEl?.scrollHeight || fallback) * getUiScale() + 14);

function syncWindowHeight() {
  if (
    currentState === "idle" ||
    isDragging ||
    capsuleEl.dataset.phase === "leaving" ||
    capsuleEl.dataset.phase === "hidden"
  ) {
    return;
  }
  requestAnimationFrame(async () => {
    if (currentState === "idle" || isDragging || capsuleEl.dataset.phase === "leaving") {
      return;
    }
    const h = measurePanelHeight(currentState === "countdown" ? 220 : 260);
    try {
      // 仅调整窗口高度，严禁在异步刷新任务/倒计时期间反复抢回焦点导致点外部无法一次收回
      await invoke("set_capsule_window_state", {
        mode: currentState,
        height: h,
        focus: false,
      });
    } catch (err) {
      console.error("调整窗口尺寸失败", err);
    }
  });
}

function shouldKeepExpandedOnLeave() {
  if (isFloatingMode() || isDragging || isBusy) return true;
  // 显式点击展开且窗口确实持有系统焦点时，鼠标移出不误收（点外部会可靠触发 blur 收回）；
  // 若窗口已失焦（如被高权限窗口阻挡聚焦或宽限期已过），移出时允许自动收回避免卡住桌面
  if (!expandOpenedByHover && document.hasFocus()) return true;
  if (Date.now() < suppressBlurUntil || nlInputEl.value.trim().length > 0) return true;
  if (currentSubview === "preview" || currentSubview === "edit" || currentSubview === "clarify") {
    return true;
  }
  return currentSubview === "settings" && settingsFormEl.contains(document.activeElement);
}

function scheduleLeaveCollapse() {
  if (isFloatingMode() || currentState !== "expand" || shouldKeepExpandedOnLeave()) return;
  if (leaveCollapseTimer) {
    clearTimeout(leaveCollapseTimer);
  }
  leaveCollapseTimer = setTimeout(() => {
    leaveCollapseTimer = null;
    if (!isFloatingMode() && !isPointerInside && currentState === "expand" && !shouldKeepExpandedOnLeave()) {
      enterState("idle");
    }
  }, LEAVE_COLLAPSE_DELAY_MS);
}

function playShowReveal(wasIdle, seq, afterShown = null) {
  if (wasIdle && !isFloatingMode()) {
    capsuleEl.dataset.phase = "entering";
    void capsulePanelEl.offsetWidth;
    requestAnimationFrame(() => {
      if (seq !== transitionSeq) return;
      capsuleEl.dataset.phase = "shown";
      afterShown?.();
    });
  } else {
    capsuleEl.dataset.phase = "shown";
    afterShown?.();
  }
}

async function enterState(nextState, options = {}) {
  if (nextState === "idle" && isFloatingMode()) {
    nextState = isCountdownMode() ? "countdown" : "expand";
    options = { ...options, focusInput: false };
  }

  const seq = ++transitionSeq;
  clearTimers();

  if (nextState === "idle") {
    stopCountdownLoop();
    stopCdDisplayLoop();
    expandOpenedByHover = false;
    const curPhase = capsuleEl.dataset.phase || "hidden";

    if (currentState === "idle" && curPhase === "hidden") {
      try {
        await invoke("set_capsule_window_state", { mode: "idle", height: null });
      } catch (err) {
        console.error("同步待机窗口失败", err);
      }
      if (seq === transitionSeq && currentState === "idle") {
        delete capsuleEl.dataset.petResizing;
        skinMediaCtrl?.setPetPose("idle");
        skinMediaCtrl?.renderSkinAvatar("idle");
      }
      return;
    }

    capsuleEl.dataset.petResizing = "true";
    skinMediaCtrl?.syncPetRigVisibility?.();
    capsuleEl.dataset.phase = "leaving";
    setTimeout(async () => {
      if (seq !== transitionSeq) return;
      currentState = "idle";
      isPointerInside = false;
      capsuleEl.dataset.state = "idle";
      capsuleEl.dataset.phase = "hidden";
      viewExpandEl.hidden = true;
      viewCountdownEl.hidden = true;
      viewAlertEl.hidden = true;
      viewLaunchEl.hidden = true;
      viewSuggestEl.hidden = true;
      if (viewToastEl) viewToastEl.hidden = true;
      suggestCtrl?.clearActiveTask();
      toastCtrl?.clearActivePayload();
      if (!isBusy) {
        pendingPreview = null;
        showExpandStatus("");
        slashHintsEl.hidden = true;
      }
      syncModeUi();
      try {
        await invoke("set_capsule_window_state", { mode: "idle", height: null });
      } catch (err) {
        console.error("收缩窗口失败", err);
      }
      if (seq !== transitionSeq) return;
      // 等待窗口收缩完成并稳定视口尺寸后再显示桌宠；附加超时兜底防止 rAF 暂停时桌宠一直不可见
      let petRevealed = false;
      const revealPet = () => {
        if (petRevealed || seq !== transitionSeq || currentState !== "idle") return;
        petRevealed = true;
        delete capsuleEl.dataset.petResizing;
        skinMediaCtrl?.setPetPose("idle");
        skinMediaCtrl?.renderSkinAvatar("idle");
      };
      requestAnimationFrame(() => requestAnimationFrame(revealPet));
      setTimeout(revealPet, 120);
    }, LEAVE_ANIMATION_MS);
    return;
  }

  if (
    currentState === nextState &&
    capsuleEl.dataset.phase === "leaving" &&
    !options.preview
  ) {
    delete capsuleEl.dataset.petResizing;
    capsuleEl.dataset.phase = "shown";
    if (nextState === "expand") {
      expandOpenedAt = Date.now();
      if (currentSubview === "upcoming") {
        startCountdownLoop();
      }
      if (options.focusInput !== false && !isFloatingMode()) {
        requestAnimationFrame(() => nlInputEl.focus());
      }
    }
    return;
  }

  const wasIdle =
    currentState === "idle" ||
    capsuleEl.dataset.phase === "hidden" ||
    capsuleEl.dataset.phase === "leaving";

  // 展开前立刻隐藏并暂停桌宠画布，防止 OS 窗口放大瞬间把桌宠拉大一帧
  capsuleEl.dataset.petResizing = "true";
  currentState = nextState;
  capsuleEl.dataset.state = nextState;
  viewExpandEl.hidden = nextState !== "expand";
  viewCountdownEl.hidden = nextState !== "countdown";
  viewAlertEl.hidden = nextState !== "alert";
  viewLaunchEl.hidden = nextState !== "launch";
  viewSuggestEl.hidden = nextState !== "suggest";
  if (viewToastEl) viewToastEl.hidden = nextState !== "toast";
  skinMediaCtrl?.renderSkinAvatar(nextState);
  syncModeUi();

  const shouldFocusWindow =
    options.focusInput === true || (!isFloatingMode() && options.focusInput !== false);

  if (nextState === "toast") {
    isPointerInside = false;
    stopCountdownLoop();
    stopCdDisplayLoop();
    let hideMs = 5000;
    if (options.afkDigest) {
      toastCtrl?.renderAfkReturnDigestToast(options.afkDigest);
      hideMs = 8000;
    } else if (options.actionUndo) {
      toastCtrl?.renderActionUndoToast(options.actionUndo);
    } else if (options.payload) {
      toastCtrl?.renderAutoToast(options.payload);
    }
    if (wasIdle && !isFloatingMode()) capsuleEl.dataset.phase = "hidden";
    const targetH = Math.max(Math.round(108 * getUiScale()), measurePanelHeight(114));
    await invoke("set_capsule_window_state", { mode: "toast", height: targetH, focus: false });
    if (seq !== transitionSeq) return;
    isPointerInside = false;
    playShowReveal(wasIdle, seq);
    toastCtrl?.scheduleToastAutoHide(hideMs);
    return;
  }

  if (nextState === "suggest") {
    isPointerInside = false;
    stopCountdownLoop();
    stopCdDisplayLoop();
    if (options.task) {
      suggestCtrl?.renderSuggestCard(options.task, options.reason);
    }
    if (wasIdle && !isFloatingMode()) capsuleEl.dataset.phase = "hidden";
    const targetH = Math.max(Math.round(146 * getUiScale()), measurePanelHeight(178));
    await invoke("set_capsule_window_state", { mode: "suggest", height: targetH, focus: false });
    if (seq !== transitionSeq) return;
    isPointerInside = false;
    suggestCtrl?.markShown();
    playShowReveal(wasIdle, seq);
    suggestCtrl?.scheduleSuggestAutoHide();
    return;
  }

  if (nextState === "expand") {
    stopCdDisplayLoop();
    expandOpenedAt = Date.now();
    expandOpenedByHover = Boolean(options.fromHover);
    if (!options.fromHover && !isFloatingMode()) {
      // 显式点击展开给予短暂焦点稳定保护期（覆盖窗口缩放定位瞬间，又不吞掉用户随后的外部点击）
      suppressBlurUntil = Math.max(suppressBlurUntil, Date.now() + 450);
    }
    if (wasIdle && !isFloatingMode()) capsuleEl.dataset.phase = "hidden";
    await Promise.all([refreshTasks(), missedDigestCtrl?.refresh?.()]);
    if (seq !== transitionSeq) return;

    if (options.preview) {
      taskViewsCtrl?.renderPreview(options.preview);
      if (options.statusText) {
        showExpandStatus(options.statusText, options.statusTone || "accent");
      }
    } else {
      setSubview(options.subview || "upcoming");
      if (isBusy && busyInputText) {
        showExpandStatus(`后台正在解析「${busyInputText}」...`, "accent");
      }
    }

    const scale = getUiScale();
    const minExpandH = isClickThrough()
      ? Math.round(64 * scale)
      : Math.round((options.height ?? 340) * scale);
    const targetHeight = Math.max(minExpandH, measurePanelHeight(isClickThrough() ? 72 : 280));
    try {
      await invoke("set_capsule_window_state", {
        mode: "expand",
        height: targetHeight,
        focus: shouldFocusWindow && !isClickThrough() ? true : false,
      });
    } catch (err) {
      console.error("展开胶囊窗口失败", err);
    }
    if (seq !== transitionSeq) return;

    playShowReveal(wasIdle, seq, () => {
      if (options.preview) {
        btnConfirmPreviewEl.focus();
      } else if (shouldFocusWindow) {
        nlInputEl.focus();
      }
      if (wasIdle && !isFloatingMode() && options.fromHover && !isPointerInside && !options.preview) {
        scheduleLeaveCollapse();
      }
    });
    return;
  }

  if (nextState === "countdown") {
    stopCountdownLoop();
    await refreshTasks();
    await countdownCtrl?.refreshCountdownState();
    await countdownCtrl?.refreshFocusStats();
    if (seq !== transitionSeq) return;
    countdownCtrl?.renderCountdownView();
    startCdDisplayLoop();

    const scale = getUiScale();
    const minCountdownH = isClickThrough()
      ? Math.round(64 * scale)
      : Math.round((options.height ?? 232) * scale);
    const targetH = Math.max(minCountdownH, measurePanelHeight(isClickThrough() ? 68 : 220));
    await invoke("set_capsule_window_state", {
      mode: "countdown",
      height: targetH,
      focus: options.focusInput === true && !isClickThrough() ? true : false,
    });
    if (seq !== transitionSeq) return;
    capsuleEl.dataset.phase = "shown";
    return;
  }

  stopCountdownLoop();
  stopCdDisplayLoop();
  const defaultH = nextState === "alert" ? 246 : 146;
  if (wasIdle && !isFloatingMode()) capsuleEl.dataset.phase = "hidden";
  const targetH = Math.max(defaultH, measurePanelHeight(defaultH));
  await invoke("set_capsule_window_state", { mode: nextState, height: targetH, focus: false });
  if (seq !== transitionSeq) return;
  playShowReveal(wasIdle, seq);
}

function createCardProvenanceControl(task) {
  return createCapsuleProvenanceControl(task, {
    onToggle: () => syncWindowHeight(),
    onOpenUrl: openProvenanceUrlSafe,
  });
}

async function handleToggleTask(task) {
  try {
    const nextEnabled = !task.enabled;
    await invoke("toggle_task", { id: task.id, enabled: nextEnabled });
    await refreshTasks();
    showExpandStatus(`已${nextEnabled ? "恢复" : "暂停"}「${task.title}」`, "accent");
  } catch (err) {
    showExpandStatus(String(err), "error");
  }
}

async function handleDeleteTask(task) {
  try {
    await invoke("delete_task", { id: task.id });
    await refreshTasks();
    showExpandStatus(`已删除「${task.title}」`, "info");
  } catch (err) {
    showExpandStatus(String(err), "error");
  }
}

async function handleShiftTaskTime(task, deltaMinutes) {
  try {
    const saved = await invoke("shift_task_time", { id: task.id, deltaMinutes });
    await refreshTasks();
    showExpandStatus(
      `已推迟「${saved.title}」+${deltaMinutes >= 60 ? `${Math.round(deltaMinutes / 60)}小时` : `${deltaMinutes}分钟`}`,
      "accent",
    );
  } catch (err) {
    showExpandStatus(String(err), "error");
  }
}

async function handleSkipTaskOccurrence(task) {
  try {
    const saved = await invoke("skip_task_occurrence", { id: task.id });
    await refreshTasks();
    const nextStr = saved.state?.next_run_at ? formatLocalTime(saved.state.next_run_at) : "下一周期";
    showExpandStatus(`已跳过本次「${saved.title}」，下次：${nextStr}`, "accent");
  } catch (err) {
    showExpandStatus(String(err), "error");
  }
}

async function handleFocusTask(task) {
  try {
    const cleanTitle = stripLeadSuffix(task.title || "番茄专注");
    const nextCd = await invoke("start_task_pomodoro", {
      taskId: task.id,
      title: cleanTitle,
      focusSecs: null,
      breakSecs: null,
    });
    countdownCtrl?.setState(nextCd);
    currentConfig = await invoke("set_countdown_mode", { enabled: true });
    syncModeUi();
    await enterState("countdown");
  } catch (err) {
    showExpandStatus(String(err), "error");
  }
}

async function confirmSuggestionTask(task, afterRefresh = null) {
  if (task?.needs_time_clarification) {
    taskFormsCtrl?.openClarifySubview(task, task.title, task.id);
    return;
  }
  try {
    const isWatch = task.schedule?.type === "watch";
    await invoke("confirm_suggestion", { id: task.id, patched: null });
    await refreshTasks();
    if (afterRefresh) afterRefresh();
    showExpandStatus(
      isWatch ? `已启用条件监控「${task.title}」` : `已创建提醒「${task.title}」`,
      "accent",
    );
  } catch (err) {
    showExpandStatus(String(err), "error");
  }
}

async function dismissSuggestionTask(task, afterRefresh = null) {
  try {
    await invoke("dismiss_suggestion", { id: task.id });
    await refreshTasks();
    if (afterRefresh) afterRefresh();
    showExpandStatus(`已忽略建议「${task.title}」`, "info");
  } catch (err) {
    showExpandStatus(String(err), "error");
  }
}

async function showSystemFeedbackLaunch({ badge, title, lines, isError }) {
  if (autoCollapseTimer) {
    clearTimeout(autoCollapseTimer);
    autoCollapseTimer = null;
  }

  launchListEl.innerHTML = "";
  launchTaskTitleEl.textContent = title || "后台指令反馈";
  launchTaskTitleEl.dataset.taskId = "__system_feedback__";
  launchBadgeEl.textContent = badge || (isError ? "指令失败" : "后台完成");
  launchBadgeEl.classList.toggle("is-error", Boolean(isError));
  launchErrorActionsEl.hidden = !isError;

  for (const line of lines || []) {
    if (!line) continue;
    const li = document.createElement("li");
    li.className = isError ? "launch-item is-error" : "launch-item";
    li.textContent = line;
    launchListEl.appendChild(li);
  }

  await enterState("launch");

  if (!isError) {
    skinMediaCtrl?.playCueSound("launch");
    const collapseMs = Math.max(3500, currentConfig?.ui?.auto_collapse_ms ?? 3000);
    autoCollapseTimer = setTimeout(() => {
      if (currentState === "launch") {
        enterState("idle");
      }
    }, collapseMs);
  }
}

async function confirmPendingPreview() {
  if (!pendingPreview) return;
  try {
    const extras = Array.isArray(pendingPreview.extra_tasks) ? pendingPreview.extra_tasks : [];
    if (extras.length > 0) {
      const all = [pendingPreview.task, ...extras];
      const checks = Array.from(
        document.querySelectorAll("#preview-card input[data-batch-idx]"),
      );
      const selected = checks.length
        ? checks
            .filter((el) => el.checked)
            .map((el) => all[Number(el.dataset.batchIdx)])
            .filter(Boolean)
        : all;
      if (selected.length === 0) {
        showExpandStatus("请至少勾选 1 条待保存提醒", "error");
        return;
      }
      const savedList = await invoke("save_tasks_batch", { tasks: selected });
      pendingPreview = null;
      nlInputEl.value = "";
      await refreshTasks();
      setSubview("upcoming");
      showExpandStatus(`已批量创建 ${savedList.length} 条提醒`, "accent");
      nlInputEl.focus();
      return;
    }
    const saved = await invoke("save_task", { task: pendingPreview.task });
    pendingPreview = null;
    nlInputEl.value = "";
    await refreshTasks();
    setSubview("upcoming");
    showExpandStatus(`已创建任务「${saved.title}」`, "accent");
    nlInputEl.focus();
  } catch (err) {
    showExpandStatus(`保存失败：${err}`, "error");
  }
}

function syncEdgeNotificationDot() {
  const pendingCount = cachedTasks.filter((t) => t.status === "pending_confirm").length;
  const hasInbox = pendingCount > 0;
  const hasMissed = Boolean(missedDigestCtrl?.hasUnread?.());
  const hasAny = hasInbox || hasMissed;
  capsuleEl.dataset.hasInbox = String(hasAny);
  if (edgeInboxDotEl) {
    edgeInboxDotEl.hidden = !hasAny;
    edgeInboxDotEl.classList.toggle("is-missed", hasMissed);
  }
  if (petInboxBadgeEl) {
    petInboxBadgeEl.hidden = !hasAny;
    petInboxBadgeEl.classList.toggle("is-missed", hasMissed);
    petInboxBadgeEl.textContent = hasMissed ? "!" : pendingCount > 9 ? "9+" : String(pendingCount);
  }
}

const previewedSoonTaskKeys = new Set();

function checkPetSoonPreviewBubble() {
  if (
    !skinMediaCtrl?.isPetMode?.() ||
    currentState !== "idle" ||
    isFloatingMode() ||
    skinMediaCtrl?.isPetGameActive?.()
  ) {
    return;
  }
  const nowMs = Date.now();
  let best = null;
  for (const t of cachedTasks) {
    if (!t?.enabled || t.status !== "active" || t.state?.paused) continue;
    const dueIso = t.state?.snooze_until || t.state?.next_run_at;
    if (!dueIso) continue;
    const dueMs = new Date(dueIso).getTime();
    if (!Number.isFinite(dueMs)) continue;
    const remMs = dueMs - nowMs;
    // 距离触发 15 秒 ~ 5 分钟内弹出一次临期漫画轻气泡
    if (remMs < 15000 || remMs > 305000) continue;
    const key = `${t.id}::${dueIso}`;
    if (previewedSoonTaskKeys.has(key)) continue;
    const urgent = t.priority === "urgent" || t.category === "meeting";
    if (!best || (urgent && !best.urgent) || (urgent === best.urgent && remMs < best.remMs)) {
      best = { task: t, remMs, key, urgent };
    }
  }
  if (!best) return;
  previewedSoonTaskKeys.add(best.key);
  if (previewedSoonTaskKeys.size > 60) {
    const first = previewedSoonTaskKeys.values().next().value;
    if (first) previewedSoonTaskKeys.delete(first);
  }
  const mins = Math.max(1, Math.round(best.remMs / 60000));
  const rawTitle = String(best.task.title || "即将提醒").replace(/（提前\d+分钟）$/, "").trim();
  const shortTitle = rawTitle.length > 10 ? `${rawTitle.slice(0, 10)}…` : rawTitle;
  const text = mins <= 1 ? `即将 · ${shortTitle}` : `${mins}分后 · ${shortTitle}`;
  skinMediaCtrl.showSoonBubble(text, best.urgent, 8000);
}

async function refreshTasks() {
  try {
    cachedTasks = await invoke("list_tasks");
    syncEdgeNotificationDot();
    checkPetSoonPreviewBubble();

    if (currentSubview === "upcoming") {
      taskViewsCtrl?.renderUpcomingTasks();
    } else if (currentSubview === "list") {
      taskViewsCtrl?.renderAllTasks();
    } else if (currentSubview === "inbox") {
      taskViewsCtrl?.renderInboxTasks();
    } else if (currentSubview === "watch") {
      taskViewsCtrl?.renderWatchTasks();
    }
    if (currentState === "countdown") {
      countdownCtrl?.renderCountdownNextTask();
    }
  } catch (err) {
    console.error("加载任务列表失败", err);
  }
}

async function openStandaloneSettings(tab = null) {
  try {
    await invoke("open_settings_window", tab ? { tab } : {});
    if (!isFloatingMode() && currentState === "expand") {
      enterState("idle");
    }
  } catch (err) {
    showExpandStatus(`打开设置页面失败：${err}`, "error");
  }
}

function cancelPreview() {
  pendingPreview = null;
  setSubview("upcoming");
  showExpandStatus("");
  nlInputEl.focus();
}

async function applyParsedPreviewOutcome(preview, rawLabel) {
  const srcLabel = formatParseSource(preview.source);
  const inBackground =
    currentState !== "expand" ||
    capsuleEl.dataset.phase === "leaving" ||
    capsuleEl.dataset.phase === "hidden" ||
    (!isFloatingMode() && !document.hasFocus());

  if (preview?.needs_time_clarification || preview?.task?.needs_time_clarification) {
    nlInputEl.value = "";
    if (inBackground) {
      suppressBlurUntil = Date.now() + 1600;
      await enterState("expand", { subview: "upcoming", focusInput: true });
    }
    taskFormsCtrl?.openClarifySubview(preview.task, rawLabel);
  } else if (currentConfig?.ui?.auto_save_parsed) {
    const extras = Array.isArray(preview.extra_tasks) ? preview.extra_tasks : [];
    const savedList =
      extras.length > 0
        ? await invoke("save_tasks_batch", { tasks: [preview.task, ...extras] })
        : [await invoke("save_task", { task: preview.task })];
    const saved = savedList[0];
    nlInputEl.value = "";
    await refreshTasks();

    const firstRun = preview.next_runs?.[0] ? formatLocalTime(preview.next_runs[0]) : "已排期";
    const batchText =
      savedList.length > 1
        ? `已免确认批量保存 ${savedList.length} 条提醒`
        : `已免确认保存「${saved.title}」`;

    if (!inBackground) {
      setSubview("upcoming");
      showExpandStatus(`${batchText} · ${srcLabel}`, "accent");
    } else {
      invoke("send_system_notification", {
        title: "指令已在后台完成",
        body:
          savedList.length > 1
            ? `已批量创建 ${savedList.length} 条提醒 · ${srcLabel}`
            : `已创建「${saved.title}」(${firstRun}) · ${srcLabel}`,
      }).catch(() => {});

      await showSystemFeedbackLaunch({
        badge: "后台完成",
        title: savedList.length > 1 ? `${saved.title} 等 ${savedList.length} 项` : saved.title,
        lines: [`下次触发：${firstRun}`, `解析方式：${srcLabel}`],
        isError: false,
      });
    }
  } else if (!inBackground) {
    showExpandStatus("");
    taskViewsCtrl?.renderPreview(preview);
  } else {
    suppressBlurUntil = Date.now() + 1600;
    previewShownAt = Date.now();
    invoke("send_system_notification", {
      title: "指令已在后台解析完成",
      body: `「${preview.task.title}」待确认保存（${srcLabel}）`,
    }).catch(() => {});

    await enterState("expand", {
      subview: "preview",
      preview,
      focusInput: false,
      statusText: "后台解析完成，请按 Enter 或点击确认保存",
      statusTone: "accent",
    });
  }
}

async function handleInputSubmit() {
  if (isBusy) {
    showExpandStatus("正在后台解析上一条指令，请稍候...", "accent");
    return;
  }
  const raw = nlInputEl.value.trim();
  if (!raw) return;

  slashHintsEl.hidden = true;
  showExpandStatus("");

  if (raw === "/calendar") {
    nlInputEl.value = "";
    await openStandaloneSettings("calendar");
    return;
  }
  if (raw === "/list") {
    nlInputEl.value = "";
    if (listSearchInputEl) listSearchInputEl.value = "";
    await refreshTasks();
    taskViewsCtrl?.renderAllTasks();
    setSubview("list");
    return;
  }
  if (raw === "/find" || raw.startsWith("/find ")) {
    const kw = raw.slice(5).trim();
    nlInputEl.value = "";
    await refreshTasks();
    if (listSearchInputEl) listSearchInputEl.value = kw;
    taskViewsCtrl?.renderAllTasks();
    setSubview("list");
    requestAnimationFrame(() => listSearchInputEl?.focus());
    return;
  }
  if (raw === "/inbox") {
    nlInputEl.value = "";
    await refreshTasks();
    setSubview("inbox");
    return;
  }
  if (raw === "/watch") {
    nlInputEl.value = "";
    await refreshTasks();
    setSubview("watch");
    return;
  }
  if (raw === "/dnd") {
    nlInputEl.value = "";
    try {
      const nextDnd = !Boolean(currentConfig?.fatigue?.dnd_mode);
      await invoke("toggle_dnd", { enabled: nextDnd });
      showExpandStatus(
        nextDnd ? "已开启勿扰模式（暂停弹出无感建议）" : "已关闭勿扰模式，恢复无感感知",
        "accent",
      );
    } catch (err) {
      showExpandStatus(`切换勿扰失败：${err}`, "error");
    }
    return;
  }
  if (raw === "/settings") {
    nlInputEl.value = "";
    await openStandaloneSettings();
    return;
  }
  if (
    raw === "/timer" ||
    raw === "/countdown" ||
    raw.startsWith("/timer ") ||
    raw.startsWith("/countdown ")
  ) {
    const rest = raw.replace(/^\/(timer|countdown)\b/i, "").trim();
    nlInputEl.value = "";
    try {
      if (rest) {
        const parsedTimer = parseTimerSlashArgs(rest);
        if (!parsedTimer) {
          showExpandStatus("格式：/timer [分钟|秒s] [标题]，如 /timer 25 专注", "error");
          return;
        }
        const nextCd = await invoke("start_countdown", {
          title: parsedTimer.title,
          durationSecs: parsedTimer.durationSecs,
        });
        countdownCtrl?.setState(nextCd);
      }
      currentConfig = await invoke("set_countdown_mode", { enabled: true });
      syncModeUi();
      await enterState("countdown");
    } catch (err) {
      showExpandStatus(String(err), "error");
    }
    return;
  }
  if (raw === "/skin" || raw.startsWith("/skin ")) {
    const targetId = raw.slice(5).trim();
    nlInputEl.value = "";
    if (!targetId) {
      await skinMediaCtrl?.openSkinView();
    } else {
      await skinMediaCtrl?.switchSkinById(targetId);
    }
    return;
  }
  if (raw.startsWith("/")) {
    showExpandStatus(
      `未知指令 ${raw}，支持：/list、/find、/inbox、/watch、/dnd、/timer、/skin、/settings`,
      "error",
    );
    return;
  }
  if (raw.length < 2) {
    showExpandStatus("指令过短，请输入完整描述（例如：10分钟后提醒我喝水）", "error");
    return;
  }

  isBusy = true;
  busyInputText = raw;
  capsuleEl.dataset.busy = "true";

  const preferLocal = currentConfig?.llm?.local_first !== false;
  showExpandStatus(
    preferLocal
      ? "正在解析指令（优先本地 0 Token，后台可继续执行）..."
      : "正在调用大模型编译规则（后台可继续执行）...",
    "accent",
  );

  try {
    const preview = await invoke("parse_natural_language", { input: raw });
    await applyParsedPreviewOutcome(preview, raw);
  } catch (err) {
    const errText = String(err);
    const inBackground =
      currentState !== "expand" ||
      capsuleEl.dataset.phase === "leaving" ||
      capsuleEl.dataset.phase === "hidden" ||
      (!isFloatingMode() && !document.hasFocus());

    if (!inBackground) {
      showExpandStatus(errText, "error");
    } else {
      invoke("send_system_notification", { title: "后台指令执行失败", body: errText }).catch(() => {});
      await showSystemFeedbackLaunch({
        badge: "指令失败",
        title: raw.slice(0, 24),
        lines: [errText],
        isError: true,
      });
    }
  } finally {
    isBusy = false;
    busyInputText = "";
    delete capsuleEl.dataset.busy;
  }
}

function wireControllers() {
  skinMediaCtrl = createSkinMediaController({
    elements: {
      capsuleEl,
      petDockEl,
      petRigCanvasEl,
      petSpriteEl,
      petInboxBadgeEl,
      petSoonBubbleEl,
      petGameHudEl,
      petGameHudLabelEl,
      avatarSlotEl: document.getElementById("skin-avatar-slot"),
      skinAudioEl: document.getElementById("skin-audio"),
      skinStyleEl: document.getElementById("skin-theme-style"),
      skinListEl: document.getElementById("skin-list"),
    },
    invoke,
    convertFileSrc,
    getCurrentState: () => currentState,
    getCurrentConfig: () => currentConfig,
    setSubview,
    showExpandStatus,
    focusInput: () => nlInputEl.focus(),
    onPetGameStateChange: (snap) => {
      emit("capsule://pet-game-sync", snap).catch(() => {});
    },
  });

  taskViewsCtrl = createTaskViewsController({
    elements: {
      upcomingPendingBoxEl: document.getElementById("upcoming-pending-box"),
      upcomingPendingCountEl: document.getElementById("upcoming-pending-count"),
      upcomingPendingListEl: document.getElementById("upcoming-pending-list"),
      upcomingCountEl: document.getElementById("upcoming-count"),
      upcomingListEl: document.getElementById("upcoming-list"),
      previewCardEl: document.getElementById("preview-card"),
      btnConfirmPreviewEl,
      allTasksListEl: document.getElementById("all-tasks-list"),
      listSearchInputEl,
      inboxListEl: document.getElementById("inbox-list"),
      watchListEl: document.getElementById("watch-list"),
    },
    invoke,
    getCachedTasks: () => cachedTasks,
    refreshTasks,
    syncWindowHeight,
    showExpandStatus,
    openEditTaskView: (task, ret) => taskFormsCtrl?.openEditTaskView(task, ret),
    onConfirmSuggestion: confirmSuggestionTask,
    onDismissSuggestion: dismissSuggestionTask,
    onToggleTask: handleToggleTask,
    onDeleteTask: handleDeleteTask,
    onShiftTaskTime: handleShiftTaskTime,
    onSkipTaskOccurrence: handleSkipTaskOccurrence,
    onFocusTask: handleFocusTask,
    createCardProvenanceControl,
    setSubview,
    onPreviewRendered: (preview) => {
      pendingPreview = preview;
      previewShownAt = Date.now();
    },
  });

  countdownCtrl = createCountdownController({
    elements: {
      cdTitleEl: document.getElementById("cd-title"),
      cdTitleInputEl: document.getElementById("cd-title-input"),
      cdStatusBadgeEl: document.getElementById("cd-status-badge"),
      cdDisplayEl: document.getElementById("cd-display"),
      cdSegHEl: document.getElementById("cd-seg-h"),
      cdSegMEl: document.getElementById("cd-seg-m"),
      cdSegSEl: document.getElementById("cd-seg-s"),
      cdSepHEl: document.getElementById("cd-sep-h"),
      cdValHEl: document.getElementById("cd-val-h"),
      cdValMEl: document.getElementById("cd-val-m"),
      cdValSEl: document.getElementById("cd-val-s"),
      cdInlineInputEl: document.getElementById("cd-inline-input"),
      cdProgressFillEl: document.getElementById("cd-progress-fill"),
      btnCdPrimaryEl: document.getElementById("btn-cd-primary"),
      btnCdAdd1El: document.getElementById("btn-cd-add1"),
      btnCdResetEl: document.getElementById("btn-cd-reset"),
      btnCdCustomToggleEl: document.getElementById("btn-cd-custom-toggle"),
      cdCustomFormEl: document.getElementById("cd-custom-form"),
      cdCustomTitleEl: document.getElementById("cd-custom-title"),
      cdCustomMinEl: document.getElementById("cd-custom-min"),
      cdCustomSecEl: document.getElementById("cd-custom-sec"),
      cdNextTaskBarEl: document.getElementById("cd-next-task-bar"),
      btnCdPomoCycleEl: document.getElementById("btn-cd-pomo-cycle"),
      cdFocusStatsEl: document.getElementById("cd-focus-stats"),
      presetBtns: document.querySelectorAll(".cd-preset-btn"),
    },
    invoke,
    getCachedTasks: () => cachedTasks,
    getCurrentState: () => currentState,
    isClickThrough,
    getSuppressClickUntil: () => suppressClickUntil,
    showCdHint,
    syncWindowHeight,
  });

  taskFormsCtrl = createTaskFormsController({
    elements: {
      editTaskFormEl: document.getElementById("edit-task-form"),
      editTaskTitleEl: document.getElementById("edit-task-title"),
      editTaskTypeEl: document.getElementById("edit-task-type"),
      editTaskPriorityEl: document.getElementById("edit-task-priority"),
      editWrapOnceEl: document.getElementById("edit-wrap-once"),
      editWrapCronEl: document.getElementById("edit-wrap-cron"),
      editWrapIntervalEl: document.getElementById("edit-wrap-interval"),
      editWrapWatchEl: document.getElementById("edit-wrap-watch"),
      editIntervalMinsEl: document.getElementById("edit-interval-mins"),
      editIntervalStartEl: document.getElementById("edit-interval-start"),
      editIntervalEndEl: document.getElementById("edit-interval-end"),
      editIntervalAfkEl: document.getElementById("edit-interval-afk"),
      editWatchProbeEl: document.getElementById("edit-watch-probe"),
      editWatchIntervalEl: document.getElementById("edit-watch-interval"),
      editWatchTargetEl: document.getElementById("edit-watch-target"),
      editWatchRuleEl: document.getElementById("edit-watch-rule"),
      editTaskRunAtEl: document.getElementById("edit-task-run-at"),
      editTaskCronEl: document.getElementById("edit-task-cron"),
      editTaskHolidayModeEl: document.getElementById("edit-task-holiday-mode"),
      editTaskMissedEl: document.getElementById("edit-task-missed"),
      editTaskNotifyEl: document.getElementById("edit-task-notify"),
      editTaskOpenEl: document.getElementById("edit-task-open"),
      editTaskLaunchEl: document.getElementById("edit-task-launch"),
      editTaskArgsEl: document.getElementById("edit-task-args"),
      clarifyTitleEl: document.getElementById("clarify-title"),
      clarifyHintEl: document.getElementById("clarify-hint"),
      clarifyModeTabsEl: document.getElementById("clarify-mode-tabs"),
      clarifyPaneCountdownEl: document.getElementById("clarify-pane-countdown"),
      clarifyMinChipsEl: document.getElementById("clarify-min-chips"),
      clarifyCustomMinsEl: document.getElementById("clarify-custom-mins"),
      clarifyStartCdEl: document.getElementById("clarify-start-cd"),
      clarifyPaneTimeEl: document.getElementById("clarify-pane-time"),
      clarifyDayChipsEl: document.getElementById("clarify-day-chips"),
      clarifyAtTimeEl: document.getElementById("clarify-at-time"),
      btnConfirmClarifyEl: document.getElementById("btn-confirm-clarify"),
    },
    invoke,
    refreshTasks,
    refreshCountdownState: () => countdownCtrl?.refreshCountdownState(),
    syncWindowHeight,
    showExpandStatus,
    setSubview,
    renderAllTasks: () => taskViewsCtrl?.renderAllTasks(),
    renderWatchTasks: () => taskViewsCtrl?.renderWatchTasks(),
    renderInboxTasks: () => taskViewsCtrl?.renderInboxTasks(),
    focusInput: () => nlInputEl.focus(),
  });

  suggestCtrl = createSuggestCardController({
    elements: {
      suggestCategoryBadgeEl: document.getElementById("suggest-category-badge"),
      suggestSourceBadgeEl: document.getElementById("suggest-source-badge"),
      suggestTitleEl: document.getElementById("suggest-title"),
      suggestReasonEl: document.getElementById("suggest-reason"),
      suggestRuleSummaryEl: document.getElementById("suggest-rule-summary"),
      btnSuggestConfirmEl: document.getElementById("btn-suggest-confirm"),
      btnSuggestEditEl: document.getElementById("btn-suggest-edit"),
      btnSuggestDismissEl: document.getElementById("btn-suggest-dismiss"),
      btnSuggestMuteSourceEl: document.getElementById("btn-suggest-mute-source"),
      btnSuggestDisableCategoryEl: document.getElementById("btn-suggest-disable-category"),
      suggestLeadRowEl: document.getElementById("suggest-lead-row"),
      suggestFuzzyPickerEl: document.getElementById("suggest-fuzzy-picker"),
      suggestFuzzyModeChipsEl: document.getElementById("suggest-fuzzy-mode-chips"),
      suggestFuzzyMinRowEl: document.getElementById("suggest-fuzzy-min-row"),
      suggestFuzzyMinsEl: document.getElementById("suggest-fuzzy-mins"),
      suggestFuzzyTimeRowEl: document.getElementById("suggest-fuzzy-time-row"),
      suggestFuzzyTimeEl: document.getElementById("suggest-fuzzy-time"),
      btnSuggestProvToggleEl: document.getElementById("btn-suggest-prov-toggle"),
      suggestProvDrawerEl: document.getElementById("suggest-prov-drawer"),
    },
    invoke,
    getCurrentState: () => currentState,
    getCurrentConfig: () => currentConfig,
    isPointerInside: () => isPointerInside,
    isFloatingMode,
    isCountdownMode,
    enterState,
    refreshTasks,
    syncWindowHeight,
    showExpandStatus,
    openEditTaskView: (task, ret) => taskFormsCtrl?.openEditTaskView(task, ret),
    openProvenanceUrl: openProvenanceUrlSafe,
    onShowActionUndo: (actionUndo) =>
      isFloatingMode()
        ? toastCtrl?.showFloatingActionUndoBanner(actionUndo)
        : enterState("toast", { actionUndo, focusInput: false }),
  });

  toastCtrl = createToastController({
    elements: {
      viewToastEl,
      toastBadgeEl: document.getElementById("toast-badge"),
      toastTitleEl: document.getElementById("toast-title"),
      toastSubEl: document.getElementById("toast-sub"),
      btnToastUndoEl: document.getElementById("btn-toast-undo"),
      btnToastOpenDigestEl: document.getElementById("btn-toast-open-digest"),
      btnToastDismissDigestEl: document.getElementById("btn-toast-dismiss-digest"),
      btnToastProvEl: document.getElementById("btn-toast-prov"),
      btnToastCalendarEl: document.getElementById("btn-toast-calendar"),
      btnToastCloseEl: document.getElementById("btn-toast-close"),
      toastProvDrawerEl: document.getElementById("toast-prov-drawer"),
      toastProgressBarEl: document.getElementById("toast-progress-bar"),
      floatingUndoBannerEl,
    },
    invoke,
    getCurrentState: () => currentState,
    isPointerInside: () => isPointerInside,
    enterState,
    refreshTasks,
    refreshMissedDigest: () => missedDigestCtrl?.refresh(),
    syncWindowHeight,
    showExpandStatus,
    openStandaloneSettings,
    openProvenanceUrl: openProvenanceUrlSafe,
  });

  missedDigestCtrl = createMissedDigestController({
    boxEl: document.getElementById("missed-digest-box"),
    countEl: document.getElementById("missed-digest-count"),
    listEl: document.getElementById("missed-digest-list"),
    dismissAllBtnEl: document.getElementById("btn-dismiss-all-missed"),
    invoke,
    onStatus: (msg, tone) => showExpandStatus(msg, tone),
    onSyncHeight: () => syncWindowHeight(),
    onUpdateDot: () => syncEdgeNotificationDot(),
    onOpenUrl: openProvenanceUrlSafe,
  });

  setupPointerDrag({
    capsuleEl,
    invoke,
    getCurrentState: () => currentState,
    isClickThrough,
    isPointerInside: () => isPointerInside,
    clearTimers,
    isDragging: () => isDragging,
    setDragging: (v) => {
      isDragging = v;
    },
    setSuppressClickUntil: (v) => {
      suppressClickUntil = v;
    },
    onConfigUpdated: (updated) => {
      currentConfig = updated;
      syncModeUi();
    },
    scheduleLeaveCollapse,
    onDragStart: () => {
      skinMediaCtrl?.setPetDragging(true);
    },
    onDragEnd: () => {
      skinMediaCtrl?.setPetDragging(false);
      skinMediaCtrl?.syncPetPassthrough?.();
    },
    isPetGameActive: () => skinMediaCtrl?.isPetGameActive?.() || false,
    isPetHitAt: (clientX, clientY) => skinMediaCtrl?.hitTestPetClient?.(clientX, clientY) ?? true,
  });

  alertQueueCtrl = createAlertQueueController({
    elements: {
      dotEl: document.querySelector("#view-alert .alert-dot"),
      queueBadgeEl: document.getElementById("alert-queue-badge"),
      priorityBadgeEl: document.getElementById("alert-priority-badge"),
      titleEl: alertTitleEl,
      messageEl: alertMessageEl,
      launchLogEl: alertLaunchLogEl,
      provToggleEl: btnAlertProvToggleEl,
      provDrawerEl: alertProvDrawerEl,
      btnDismissEl: document.getElementById("btn-alert-dismiss"),
      btnDismissAllEl: document.getElementById("btn-alert-dismiss-all"),
      btnOpenTargetEl: document.getElementById("btn-alert-open-target"),
      btnFollowupEl: document.getElementById("btn-alert-followup"),
      btnCancelCompanionEl: document.getElementById("btn-alert-cancel-companion"),
      btnSnoozeEl: btnAlertSnoozeEl,
      snoozePresetsEl: alertSnoozePresetsEl,
      customSnoozeInputEl: document.getElementById("alert-snooze-custom-mins"),
      customSnoozeBtnEl: document.getElementById("btn-alert-snooze-custom"),
      snoozeAtInputEl: document.getElementById("alert-snooze-at-time"),
      snoozeAtBtnEl: document.getElementById("btn-alert-snooze-at"),
    },
    invoke,
    getCurrentState: () => currentState,
    enterState,
    syncWindowHeight,
    fillProvenanceDrawer,
    openProvenanceUrlSafe,
    getCountdownCtrl: () => countdownCtrl,
    getSkinMediaCtrl: () => skinMediaCtrl,
    refreshTasks,
  });
}

function wireWindowAndViewListeners() {
  for (const selId of ["cfg-dock-edge", "edit-task-type", "edit-task-priority", "edit-task-missed", "edit-task-holiday-mode", "edit-watch-probe"]) {
    document.getElementById(selId)?.addEventListener("mousedown", () => {
      suppressBlurUntil = Date.now() + 1200;
    });
  }

  document.documentElement.addEventListener("mouseenter", () => {
    if (currentState === "suggest" && Date.now() - (suggestCtrl?.getShownAt() || 0) < 320) {
      return;
    }
    isPointerInside = true;
    if (leaveCollapseTimer) {
      clearTimeout(leaveCollapseTimer);
      leaveCollapseTimer = null;
    }
    suggestCtrl?.clearAutoHideTimer();
    if (currentState === "toast") toastCtrl?.pauseProgressOnHover();
    if (!isFloatingMode() && currentState === "expand" && capsuleEl.dataset.phase === "leaving") {
      enterState("expand", { focusInput: false });
    }
  });

  document.documentElement.addEventListener("mousemove", () => {
    if (currentState === "suggest" && Date.now() - (suggestCtrl?.getShownAt() || 0) >= 320) {
      isPointerInside = true;
      suggestCtrl?.clearAutoHideTimer();
    } else if (currentState === "toast") {
      isPointerInside = true;
      toastCtrl?.pauseProgressOnHover();
    }
  });

  document.documentElement.addEventListener("mouseleave", () => {
    isPointerInside = false;
    if (hoverTimer) {
      clearTimeout(hoverTimer);
      hoverTimer = null;
    }
    if (!isDragging) {
      skinMediaCtrl?.onPetHover(false);
    }
    if (!isFloatingMode() && currentState === "expand") {
      scheduleLeaveCollapse();
    } else if (currentState === "suggest") {
      suggestCtrl?.scheduleSuggestAutoHide();
    } else if (currentState === "toast") {
      toastCtrl?.resumeProgressOnLeave();
    }
  });

  edgePillEl.addEventListener("mouseenter", () => {
    if (isFloatingMode() || currentState !== "idle" || isDragging) return;
    clearTimeout(hoverTimer);
    hoverTimer = setTimeout(() => {
      if (!isFloatingMode() && !isDragging && currentState === "idle" && isPointerInside) {
        enterState("expand", { fromHover: true });
      }
    }, 150);
  });

  edgePillEl.addEventListener("mouseleave", () => {
    if (hoverTimer) {
      clearTimeout(hoverTimer);
      hoverTimer = null;
    }
  });

  edgePillEl.addEventListener("click", () => {
    if (Date.now() < suppressClickUntil || isDragging) return;
    invoke("hide_pet_context_menu").catch(() => {});
    if (currentState === "idle") enterState("expand");
  });

  edgePillEl.addEventListener("contextmenu", (e) => {
    if (currentState !== "idle" || isDragging) return;
    e.preventDefault();
    e.stopPropagation();
    invoke("show_pet_context_menu").catch((err) => console.error("打开右键快捷浮窗失败", err));
  });

  if (petDockEl) {
    let lastPetPtrX = null;
    let lastPetPtrY = null;

    petDockEl.addEventListener("mouseenter", (e) => {
      if (isFloatingMode() || currentState !== "idle" || isDragging) return;
      lastPetPtrX = null;
      lastPetPtrY = null;
      const syntheticZero = e.clientX === 0 && e.clientY === 0;
      const hit = syntheticZero ? true : skinMediaCtrl?.hitTestPetClient?.(e.clientX, e.clientY) ?? true;
      if (!hit) {
        skinMediaCtrl?.onPetHover(false);
        return;
      }
      skinMediaCtrl?.onPetHover(true);
      if (skinMediaCtrl?.getPetTrigger() === "hover") {
        clearTimeout(hoverTimer);
        hoverTimer = setTimeout(() => {
          if (!isFloatingMode() && !isDragging && currentState === "idle" && isPointerInside) {
            enterState("expand", { fromHover: true });
          }
        }, 350);
      }
    });

    petDockEl.addEventListener("pointermove", (e) => {
      if (isFloatingMode() || currentState !== "idle" || isDragging) return;
      const rect = petDockEl.getBoundingClientRect();
      if (rect.width <= 0 || rect.height <= 0) return;
      const nx = (e.clientX - rect.left) / rect.width;
      const ny = (e.clientY - rect.top) / rect.height;
      const hit = skinMediaCtrl?.isPetGameActive?.() || skinMediaCtrl?.hitTestPet?.(nx, ny);
      if (!hit) {
        lastPetPtrX = null;
        lastPetPtrY = null;
        if (hoverTimer) {
          clearTimeout(hoverTimer);
          hoverTimer = null;
        }
        skinMediaCtrl?.onPetHover(false);
        return;
      }
      skinMediaCtrl?.onPetHover(true);
      const dist =
        lastPetPtrX === null ? 0 : Math.hypot(e.clientX - lastPetPtrX, e.clientY - lastPetPtrY);
      lastPetPtrX = e.clientX;
      lastPetPtrY = e.clientY;
      skinMediaCtrl?.onPetPointerMove(nx, ny, dist);
    });

    petDockEl.addEventListener("mouseleave", () => {
      lastPetPtrX = null;
      lastPetPtrY = null;
      if (hoverTimer) {
        clearTimeout(hoverTimer);
        hoverTimer = null;
      }
      if (!isDragging) {
        skinMediaCtrl?.onPetHover(false);
      }
    });

    if (petSoonBubbleEl) {
      petSoonBubbleEl.addEventListener("click", (e) => {
        e.preventDefault();
        e.stopPropagation();
        skinMediaCtrl?.hideSoonBubble?.();
        invoke("hide_pet_context_menu").catch(() => {});
        if (currentState === "idle") enterState("expand");
      });
    }

    if (btnPetGameExitEl) {
      btnPetGameExitEl.addEventListener("click", (e) => {
        e.preventDefault();
        e.stopPropagation();
        skinMediaCtrl?.handlePetGameCommand?.({ cmd: "stop" });
      });
    }

    petDockEl.addEventListener("click", (e) => {
      if (Date.now() < suppressClickUntil || isDragging) return;
      if (e.target instanceof Element && e.target.closest("#pet-game-hud")) return;
      if (currentState === "idle" && skinMediaCtrl?.isPetGameActive?.()) {
        const rect = petDockEl.getBoundingClientRect();
        if (rect.width > 0 && rect.height > 0) {
          const nx = (e.clientX - rect.left) / rect.width;
          const ny = (e.clientY - rect.top) / rect.height;
          skinMediaCtrl.onPetGameClick(nx, ny);
        }
        return;
      }
      const syntheticZero = e.clientX === 0 && e.clientY === 0;
      if (!syntheticZero && !skinMediaCtrl?.hitTestPetClient?.(e.clientX, e.clientY)) {
        return;
      }
      invoke("hide_pet_context_menu").catch(() => {});
      if (currentState === "idle") enterState("expand");
    });

    petDockEl.addEventListener("contextmenu", (e) => {
      if (currentState !== "idle" || isDragging) return;
      const syntheticZero = e.clientX === 0 && e.clientY === 0;
      if (!syntheticZero && !skinMediaCtrl?.hitTestPetClient?.(e.clientX, e.clientY)) {
        return;
      }
      e.preventDefault();
      e.stopPropagation();
      invoke("show_pet_context_menu").catch((err) => console.error("打开桌宠右键菜单失败", err));
    });
  }

  window.addEventListener("blur", () => {
    if (isFloatingMode() || isDragging || Date.now() < suppressBlurUntil || currentSubview === "welcome") return;
    if (
      currentState === "expand" &&
      currentSubview === "preview" &&
      pendingPreview &&
      Date.now() - previewShownAt < 1600
    ) {
      return;
    }
    if (currentState === "expand" && (isBusy || Date.now() - expandOpenedAt > 280)) {
      enterState("idle");
    }
  });

  window.addEventListener("keydown", (e) => {
    if (countdownCtrl?.isEditingInline()) return;
    if (currentState === "idle" && skinMediaCtrl?.isPetGameActive?.()) {
      if (skinMediaCtrl.onPetGameKey(e.key)) {
        e.preventDefault();
        return;
      }
    }
    if (e.key === "Escape") {
      if (currentState === "expand" && currentSubview !== "upcoming") {
        const retView = currentSubview === "edit" ? taskFormsCtrl?.getEditReturnSubview() : "upcoming";
        pendingPreview = null;
        taskFormsCtrl?.clearDrafts();
        setSubview(retView || "upcoming");
        showExpandStatus("");
        nlInputEl.focus();
        return;
      }
      if (currentState !== "idle") enterState("idle");
      return;
    }
    if (
      e.key === "Enter" &&
      !e.isComposing &&
      currentState === "expand" &&
      currentSubview === "clarify" &&
      document.activeElement !== nlInputEl
    ) {
      e.preventDefault();
      taskFormsCtrl?.submitClarifyForm();
      return;
    }
    if (
      e.key === "Enter" &&
      !e.isComposing &&
      currentState === "expand" &&
      currentSubview === "preview" &&
      pendingPreview &&
      document.activeElement !== nlInputEl
    ) {
      e.preventDefault();
      confirmPendingPreview();
    }
  });

  btnModeTasksEl.addEventListener("click", async () => {
    try {
      currentConfig = await invoke("set_countdown_mode", { enabled: false });
      syncModeUi();
      await enterState("expand", { focusInput: false });
    } catch (err) {
      showExpandStatus(`切换任务模式失败：${err}`, "error");
    }
  });

  btnModeCountdownEl.addEventListener("click", async () => {
    try {
      currentConfig = await invoke("set_countdown_mode", { enabled: true });
      syncModeUi();
      await enterState("countdown");
    } catch (err) {
      showExpandStatus(`切换倒计时模式失败：${err}`, "error");
    }
  });

  btnToggleFloatingEl.addEventListener("click", async () => {
    const next = !isFloatingMode();
    try {
      currentConfig = await invoke("set_floating_mode", { enabled: next });
      syncModeUi();
      if (next) {
        showExpandStatus("已开启常驻悬浮窗模式（不自动收起，不影响前台点击）", "accent");
      } else {
        await enterState("idle");
      }
    } catch (err) {
      showExpandStatus(`切换悬浮窗失败：${err}`, "error");
    }
  });

  btnToggleClickThroughEl.addEventListener("click", async () => {
    try {
      currentConfig = await invoke("set_click_through", { enabled: !isClickThrough() });
      syncModeUi();
      syncWindowHeight();
      if (isClickThrough()) {
        invoke("send_system_notification", {
          title: "悬浮窗已进入鼠标穿透模式",
          body: "鼠标点击将直接穿透到底层窗口；点击系统托盘图标或按全局热键可恢复控制。",
        }).catch(() => {});
      }
    } catch (err) {
      showExpandStatus(String(err), "error");
    }
  });

  nlInputEl.addEventListener("input", () => {
    slashHintsEl.hidden = !nlInputEl.value.trimStart().startsWith("/");
    syncWindowHeight();
  });
  nlInputEl.addEventListener("keydown", (e) => {
    if (e.key === "Enter" && !e.isComposing) {
      e.preventDefault();
      handleInputSubmit();
    }
  });
  btnSubmitInputEl.addEventListener("click", () => handleInputSubmit());

  document.getElementById("btn-open-settings").addEventListener("click", () => openStandaloneSettings());
  btnTopSettingsEl.addEventListener("click", () => openStandaloneSettings());
  btnTopCalendarEl?.addEventListener("click", () => openStandaloneSettings("calendar"));
  document.getElementById("btn-popout-settings").addEventListener("click", () => openStandaloneSettings());
  document.getElementById("btn-quick-all-tasks").addEventListener("click", async () => {
    if (listSearchInputEl) listSearchInputEl.value = "";
    await refreshTasks();
    taskViewsCtrl?.renderAllTasks();
    setSubview("list");
  });
  listSearchInputEl?.addEventListener("input", () => {
    if (currentSubview === "list") taskViewsCtrl?.renderAllTasks();
  });
  for (const chip of slashHintsEl.querySelectorAll(".slash-chip")) {
    chip.addEventListener("click", () => {
      nlInputEl.value = chip.dataset.cmd;
      slashHintsEl.hidden = true;
      handleInputSubmit();
    });
  }

  document.addEventListener("paste", async (e) => {
    if (currentState !== "expand" || isBusy || !["upcoming", "preview"].includes(currentSubview)) return;
    const hasImageFile = Array.from(e.clipboardData?.items || []).some(
      (item) => item.kind === "file" && String(item.type || "").startsWith("image/"),
    );
    if (!hasImageFile) return;

    e.preventDefault();
    isBusy = true;
    busyInputText = "粘贴图片识别";
    capsuleEl.dataset.busy = "true";
    slashHintsEl.hidden = true;
    showExpandStatus("正在离线识别粘贴的图片...", "accent");
    try {
      const payload = await extractClipboardImagePayload(e.clipboardData, 1600);
      if (!payload) {
        showExpandStatus("未读取到有效的粘贴图片数据", "error");
        return;
      }
      const preview = await invoke("parse_image_natural_language", {
        width: payload.width,
        height: payload.height,
        rgbaBase64: payload.rgbaBase64,
      });
      await applyParsedPreviewOutcome(preview, preview.task?.title || "截图粘贴提醒");
    } catch (err) {
      showExpandStatus(String(err), "error");
    } finally {
      isBusy = false;
      busyInputText = "";
      delete capsuleEl.dataset.busy;
    }
  });

  btnConfirmPreviewEl.addEventListener("click", confirmPendingPreview);
  document.getElementById("btn-cancel-preview").addEventListener("click", cancelPreview);
  document.getElementById("btn-discard-preview").addEventListener("click", cancelPreview);
  for (const id of ["btn-back-from-list", "btn-back-from-inbox", "btn-back-from-watch", "btn-back-from-settings"]) {
    document.getElementById(id).addEventListener("click", () => {
      setSubview("upcoming");
      showExpandStatus("");
      nlInputEl.focus();
    });
  }
  document.getElementById("btn-refresh-watches").addEventListener("click", async () => {
    await refreshTasks();
    taskViewsCtrl?.renderWatchTasks();
  });
  document.getElementById("btn-open-data-dir").addEventListener("click", async () => {
    try {
      await invoke("open_data_dir");
    } catch (err) {
      showExpandStatus(String(err), "error");
    }
  });

  settingsFormEl.addEventListener("submit", async (e) => {
    e.preventDefault();
    const nextCfg = {
      llm: {
        base_url: document.getElementById("cfg-base-url").value.trim(),
        api_key: document.getElementById("cfg-api-key").value.trim(),
        model: document.getElementById("cfg-model").value.trim(),
        timeout_secs: Number(document.getElementById("cfg-timeout").value) || 15,
        active_provider: currentConfig?.llm?.active_provider || "",
        custom_providers: currentConfig?.llm?.custom_providers || [],
        local_first: currentConfig?.llm?.local_first ?? true,
        enable_cache: currentConfig?.llm?.enable_cache ?? true,
      },
      ui: {
        dock_edge: document.getElementById("cfg-dock-edge").value,
        dock_y_ratio: currentConfig?.ui?.dock_y_ratio ?? 0.5,
        hotkey: document.getElementById("cfg-hotkey").value.trim(),
        active_skin: currentConfig?.ui?.active_skin || "default",
        auto_collapse_ms: Number(document.getElementById("cfg-collapse-ms").value) || 3000,
        auto_save_parsed: document.getElementById("cfg-auto-save").checked,
        floating_mode: currentConfig?.ui?.floating_mode ?? false,
        click_through: currentConfig?.ui?.click_through ?? false,
        float_x: currentConfig?.ui?.float_x ?? null,
        float_y: currentConfig?.ui?.float_y ?? null,
        pet_x: currentConfig?.ui?.pet_x ?? null,
        pet_y: currentConfig?.ui?.pet_y ?? null,
        pet_key_bubbles: currentConfig?.ui?.pet_key_bubbles !== false,
        pet_show_desk: currentConfig?.ui?.pet_show_desk !== false,
        pet_auto_peek_secs: currentConfig?.ui?.pet_auto_peek_secs ?? 30,
        pet_peek_edge: currentConfig?.ui?.pet_peek_edge || "none",
        hide_in_game: currentConfig?.ui?.hide_in_game !== false,
        hide_force_exes: currentConfig?.ui?.hide_force_exes || [],
        hide_ignore_exes: currentConfig?.ui?.hide_ignore_exes || [],
        countdown_mode: currentConfig?.ui?.countdown_mode ?? false,
        ui_scale: getUiScale(),
        opacity: getUiOpacity(),
        bg_opacity: getUiBgOpacity(),
      },
      system: {
        autostart: document.getElementById("cfg-autostart").checked,
        poll_interval_secs: Number(document.getElementById("cfg-poll-secs").value) || 10,
        storage_dir: currentConfig?.system?.storage_dir || "",
        sync_tasks_in_storage_dir: Boolean(currentConfig?.system?.sync_tasks_in_storage_dir),
      },
      ingest: currentConfig?.ingest || undefined,
      sensors: currentConfig?.sensors || undefined,
      watcher: currentConfig?.watcher || undefined,
      fatigue: currentConfig?.fatigue || undefined,
      notify: currentConfig?.notify || undefined,
    };
    try {
      const saved = await invoke("save_config", { config: nextCfg });
      currentConfig = saved;
      syncModeUi();
      setSubview("upcoming");
      showExpandStatus("设置已保存并生效", "accent");
      nlInputEl.focus();
    } catch (err) {
      showExpandStatus(`保存设置失败：${err}`, "error");
    }
  });

  document.getElementById("btn-launch-close").addEventListener("click", () => enterState("idle"));

  async function finishOnboarding(useSelected) {
    try {
      const saved = await invoke("complete_onboarding", {
        enableScreen: useSelected ? Boolean(welcomeOptScreenEl?.checked) : false,
        enableClipboard: useSelected ? Boolean(welcomeOptClipEl?.checked) : false,
        enableAutostart: useSelected ? Boolean(welcomeOptAutoEl?.checked) : false,
      });
      currentConfig = saved;
      syncModeUi();
      setSubview("upcoming");
      showExpandStatus("已完成上手设置，试着输入「20分钟后提醒我喝水」吧！", "accent");
      nlInputEl.focus();
    } catch (err) {
      showExpandStatus(`保存引导设置失败：${err}`, "error");
    }
  }

  document.getElementById("btn-welcome-start")?.addEventListener("click", () => finishOnboarding(true));
  document.getElementById("btn-welcome-manual-only")?.addEventListener("click", () => finishOnboarding(false));
}

async function init() {
  wireControllers();
  wireWindowAndViewListeners();

  try {
    currentConfig = await invoke("get_config");
    syncModeUi();
  } catch (err) {
    console.error("初始化配置失败", err);
  }
  let hotkeyStatus = null;
  try {
    hotkeyStatus = await invoke("get_hotkey_status");
  } catch {}
  if (welcomeHotkeyLabelEl) {
    welcomeHotkeyLabelEl.textContent =
      hotkeyStatus?.active || currentConfig?.ui?.hotkey || "Alt+Shift+Space";
  }
  if (hotkeyStatus?.warning) {
    if (welcomeHotkeyWarnEl) {
      welcomeHotkeyWarnEl.textContent = hotkeyStatus.warning;
      welcomeHotkeyWarnEl.hidden = false;
    }
  }
  try {
    const skin = await invoke("get_active_skin");
    skinMediaCtrl?.applySkinPayload(skin);
  } catch (err) {
    console.error("加载默认皮肤失败", err);
  }

  await countdownCtrl?.refreshCountdownState();
  await refreshTasks();
  await countdownCtrl?.refreshFocusStats();
  await missedDigestCtrl?.refresh();

  if (currentConfig?.ui?.onboarding_completed === false) {
    if (welcomeOptScreenEl) welcomeOptScreenEl.checked = Boolean(currentConfig?.sensors?.screen_enabled);
    if (welcomeOptClipEl) welcomeOptClipEl.checked = Boolean(currentConfig?.sensors?.clipboard_enabled);
    if (welcomeOptAutoEl) welcomeOptAutoEl.checked = Boolean(currentConfig?.system?.autostart);
    await enterState("expand", {
      subview: "welcome",
      focusInput: false,
      statusText: hotkeyStatus?.warning || "",
      statusTone: hotkeyStatus?.warning ? "warn" : "info",
    });
  } else if (hotkeyStatus?.warning) {
    showExpandStatus(hotkeyStatus.warning, "error");
  }

  await listen("capsule://replay-onboarding", async () => {
    if (welcomeOptScreenEl) welcomeOptScreenEl.checked = Boolean(currentConfig?.sensors?.screen_enabled);
    if (welcomeOptClipEl) welcomeOptClipEl.checked = Boolean(currentConfig?.sensors?.clipboard_enabled);
    if (welcomeOptAutoEl) welcomeOptAutoEl.checked = Boolean(currentConfig?.system?.autostart);
    suppressBlurUntil = Date.now() + 2000;
    await enterState("expand", { subview: "welcome", focusInput: false });
  });

  await listen("capsule://missed-updated", () => missedDigestCtrl?.refresh());
  await listen("capsule://afk-return-digest", async (event) => {
    const payload = event.payload || {};
    await missedDigestCtrl?.refresh();
    const items = Array.isArray(payload.items) ? payload.items : [];
    if (items.length === 0) return;
    const idleLike =
      currentState === "idle" ||
      currentState === "toast" ||
      capsuleEl.dataset.phase === "leaving";
    if (!isFloatingMode() && idleLike) {
      await enterState("toast", { afkDigest: payload, focusInput: false });
    } else if (currentState === "expand") {
      showExpandStatus(
        `欢迎回来！离开约 ${payload.away_mins || 5} 分钟，补报箱有 ${items.length} 条未读提醒`,
        "accent",
      );
    }
  });
  await listen("capsule://history-updated", () => countdownCtrl?.refreshFocusStats());
  await listen("capsule://toggle-expand", () => {
    const targetHome = isCountdownMode() ? "countdown" : "expand";
    if (isFloatingMode()) {
      enterState(targetHome, { focusInput: !isClickThrough() });
    } else if (currentState === "idle" || capsuleEl.dataset.phase === "leaving") {
      enterState(targetHome);
    } else if (currentState === "expand" || currentState === "countdown") {
      enterState("idle");
    } else {
      enterState(targetHome);
    }
  });
  await listen("capsule://force-expand", () => {
    suppressBlurUntil = Date.now() + 450;
    enterState(isCountdownMode() ? "countdown" : "expand", { focusInput: !isClickThrough() });
  });
  await listen("capsule://outside-click", () => {
    const activeTag = document.activeElement?.tagName;
    if (
      !isFloatingMode() &&
      !isDragging &&
      currentState === "expand" &&
      currentSubview !== "welcome" &&
      currentSubview !== "preview" &&
      currentSubview !== "edit" &&
      currentSubview !== "clarify" &&
      activeTag !== "SELECT" &&
      !(currentSubview === "settings" && settingsFormEl.contains(document.activeElement)) &&
      Date.now() >= suppressBlurUntil &&
      Date.now() - expandOpenedAt > 400
    ) {
      enterState("idle");
    }
  });
  await listen("capsule://open-tasks", () => {
    suppressBlurUntil = Date.now() + 450;
    enterState("expand", { subview: "upcoming", focusInput: !isClickThrough() });
  });
  await listen("capsule://open-countdown", () => {
    suppressBlurUntil = Date.now() + 450;
    enterState("countdown", { focusInput: false });
  });
  await listen("capsule://countdown-updated", (event) => {
    if (event.payload) {
      countdownCtrl?.setState(event.payload);
      if (currentState === "countdown") countdownCtrl?.renderCountdownView();
    }
  });
  await listen("capsule://alert", async (event) => {
    await alertQueueCtrl?.enqueue(event.payload || {});
  });
  await listen("capsule://launch", async (event) => {
    const payload = event.payload || {};
    if (alertQueueCtrl?.appendLaunchLog(payload)) {
      return;
    }
    const isSameLaunchBurst =
      currentState === "launch" && launchTaskTitleEl.dataset.taskId === (payload.task_id || "");
    if (!isSameLaunchBurst) {
      launchListEl.innerHTML = "";
      launchTaskTitleEl.textContent = payload.title || "自动化动作";
      launchTaskTitleEl.dataset.taskId = payload.task_id || "";
      launchBadgeEl.textContent = payload.ok ? "已触发" : "执行异常";
      launchBadgeEl.classList.toggle("is-error", !payload.ok);
      launchErrorActionsEl.hidden = Boolean(payload.ok);
      await enterState("launch");
    } else if (!payload.ok) {
      launchBadgeEl.textContent = "部分异常";
      launchBadgeEl.classList.add("is-error");
      launchErrorActionsEl.hidden = false;
    }
    const li = document.createElement("li");
    li.className = payload.ok ? "launch-item" : "launch-item is-error";
    li.textContent = payload.message || payload.target || "";
    launchListEl.appendChild(li);
    syncWindowHeight();
    if (payload.ok) skinMediaCtrl?.playCueSound("launch");
    if (autoCollapseTimer) {
      clearTimeout(autoCollapseTimer);
      autoCollapseTimer = null;
    }
    if (!launchListEl.querySelector(".is-error")) {
      const collapseMs = currentConfig?.ui?.auto_collapse_ms ?? 3000;
      autoCollapseTimer = setTimeout(() => {
        if (currentState === "launch") enterState("idle");
      }, collapseMs);
    }
  });
  await listen("capsule://skin-changed", (event) => skinMediaCtrl?.applySkinPayload(event.payload));
  await listen("capsule://pet-input", (event) => skinMediaCtrl?.onPetInputPulse(event.payload));
  await listen("capsule://pet-emote", (event) => skinMediaCtrl?.triggerPetEmote?.(String(event.payload || "happy")));
  await listen("capsule://pet-game", async (event) => {
    const payload = event.payload || {};
    if (payload.cmd === "start" && currentState !== "idle" && !isFloatingMode()) {
      await enterState("idle");
      setTimeout(() => {
        skinMediaCtrl?.handlePetGameCommand?.(payload);
      }, 260);
      return;
    }
    skinMediaCtrl?.handlePetGameCommand?.(payload);
  });
  await listen("capsule://pet-peek-preview", (event) =>
    skinMediaCtrl?.setPetPeekPreview?.(String(event.payload || "none")),
  );
  await listen("capsule://game-hidden", (event) => {
    const hidden = Boolean(event.payload?.hidden);
    if (!hidden && currentState === "idle") {
      delete capsuleEl.dataset.petResizing;
    }
    skinMediaCtrl?.setGameHidden?.(hidden);
  });
  await listen("capsule://pet-power-pause", (event) => {
    skinMediaCtrl?.setPowerPaused?.(Boolean(event.payload?.paused));
  });
  await listen("capsule://pet-progress-updated", (event) => {
    if (event.payload) {
      skinMediaCtrl?.applyExternalPetGameProgress?.(event.payload);
    }
  });
  skinMediaCtrl?.syncPetGameProgressFromDisk?.();
  setInterval(() => checkPetSoonPreviewBubble(), 25000);
  window.__capsulePetRigStats = () => skinMediaCtrl?.getPetRigStats?.() || null;
  window.__capsulePetHitTest = (nx, ny) => skinMediaCtrl?.hitTestPet?.(nx, ny) ?? false;
  window.__capsuleTriggerSoonBubble = (text, urgent = false) =>
    skinMediaCtrl?.showSoonBubble?.(text, Boolean(urgent), 8000) ?? false;
  await listen("capsule://config-changed", (event) => {
    const prevFloating = isFloatingMode();
    const prevCountdown = isCountdownMode();
    const prevClickThrough = isClickThrough();
    const prevScale = getUiScale();
    currentConfig = event.payload;
    syncModeUi();
    skinMediaCtrl?.syncPetRuntimeConfig?.();
    const nextFloating = isFloatingMode();
    const nextCountdown = isCountdownMode();
    const nextClickThrough = isClickThrough();
    const nextScale = getUiScale();
    if (nextFloating !== prevFloating || nextCountdown !== prevCountdown) {
      if (nextFloating) {
        enterState(nextCountdown ? "countdown" : "expand", { focusInput: false });
      } else if (nextCountdown !== prevCountdown && currentState !== "idle") {
        enterState(nextCountdown ? "countdown" : "expand", { focusInput: false });
      } else if (!nextFloating && currentState !== "alert" && currentState !== "launch") {
        enterState("idle");
      }
    } else if (nextClickThrough !== prevClickThrough || Math.abs(nextScale - prevScale) > 0.001) {
      syncWindowHeight();
    }
  });
  await listen("capsule://tasks-updated", () => refreshTasks());
  await listen("capsule://auto-activated", async (event) => {
    const payload = event.payload || {};
    await refreshTasks();
    if (!payload.task) return;
    const canToast =
      !isFloatingMode() &&
      (currentState === "idle" ||
        currentState === "toast" ||
        capsuleEl.dataset.phase === "leaving");
    if (canToast) {
      await enterState("toast", { payload, focusInput: false });
    } else if (currentState === "expand") {
      toastCtrl?.showFloatingUndoBanner(payload);
    }
  });
  await listen("capsule://suggest", async (event) => {
    const payload = event.payload || {};
    await refreshTasks();
    if (!payload.task) return;
    const idleLike =
      currentState === "idle" ||
      currentState === "toast" ||
      currentState === "suggest" ||
      capsuleEl.dataset.phase === "leaving";
    if (idleLike && !isFloatingMode()) {
      await enterState("suggest", { task: payload.task, reason: payload.reason, focusInput: false });
      if (skinMediaCtrl?.getCurrentSkin()?.assets?.sound_suggest) skinMediaCtrl.playCueSound("suggest");
    }
  });
  await listen("capsule://watch_update", () => refreshTasks());
  await listen("capsule://delivery-error", event => showExpandStatus(event.payload, "error"));

  if (isFloatingMode()) {
    await enterState(isCountdownMode() ? "countdown" : "expand", { focusInput: false });
  }
  try {
    await invoke("mark_ui_ready");
  } catch (err) {
    await enterState("expand", {statusText: String(err), statusTone: "error", focusInput: false});
  }
}

init();
