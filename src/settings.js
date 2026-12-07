// 独立设置窗口逻辑（纯原生 ES Module，与主胶囊实时同步配置、皮肤与任务）

import {
  defaultLocalDatetimeValue,
  escapeHtml,
  formatIntervalLabel,
  formatLocalHm,
  formatLocalIsoWithOffset,
  formatLocalTime,
  groupDualTasks,
  holidayModeLabel,
  priorityDisplayLabel,
  stripLeadSuffix,
  toDatetimeLocalValue,
} from "./shared/format.js";
import { buildSettingsProvenanceDrawer } from "./shared/provenance.js";
import { createCalendarController } from "./settings/calendar.js";

const tauriGlobal = window.__TAURI__;
const invoke = (cmd, args = {}) => tauriGlobal.core.invoke(cmd, args);
const listen = (eventName, handler) => tauriGlobal.event.listen(eventName, handler);
const emitEvent = (eventName, payload) => tauriGlobal.event.emit(eventName, payload);

function openProvenanceUrlSafe(url) {
  invoke("open_provenance_url", { url }).catch((err) => setFooterStatus(String(err), "error"));
}

const skinStyleEl = document.getElementById("skin-theme-style");
const footerStatusEl = document.getElementById("footer-status");

const baseUrlEl = document.getElementById("cfg-base-url");
const apiKeyEl = document.getElementById("cfg-api-key");
const modelEl = document.getElementById("cfg-model");
const timeoutEl = document.getElementById("cfg-timeout");
const yRatioEl = document.getElementById("cfg-y-ratio");
const yRatioLabelEl = document.getElementById("y-ratio-label");
const uiScaleEl = document.getElementById("cfg-ui-scale");
const uiScaleLabelEl = document.getElementById("ui-scale-label");
const uiOpacityEl = document.getElementById("cfg-ui-opacity");
const uiOpacityLabelEl = document.getElementById("ui-opacity-label");
const bgOpacityEl = document.getElementById("cfg-bg-opacity");
const bgOpacityLabelEl = document.getElementById("bg-opacity-label");
const btnResetAppearanceEl = document.getElementById("btn-reset-appearance");
const hotkeyEl = document.getElementById("cfg-hotkey");
const hotkeyHintEl = document.getElementById("hotkey-hint");
const btnRecordHotkeyEl = document.getElementById("btn-record-hotkey");
const collapseMsEl = document.getElementById("cfg-collapse-ms");
const autoSaveEl = document.getElementById("cfg-auto-save");
const autostartEl = document.getElementById("cfg-autostart");
const pollSecsEl = document.getElementById("cfg-poll-secs");
const llmTestResultEl = document.getElementById("llm-test-result");

const skinListEl = document.getElementById("settings-skin-list");
const taskListEl = document.getElementById("settings-task-list");
const tasksTotalLabelEl = document.getElementById("tasks-total-label");
const newTaskFormEl = document.getElementById("new-task-form");
const newTaskFeedbackEl = document.getElementById("new-task-feedback");

const customProviderListEl = document.getElementById("custom-provider-list");
const customProviderFormEl = document.getElementById("custom-provider-form");
const btnSaveModelEl = document.getElementById("btn-save-model");
const savedModelsListEl = document.getElementById("saved-models-list");
const savedModelsCountEl = document.getElementById("saved-models-count");
const btnFetchModelsEl = document.getElementById("btn-fetch-models");
const modelPickerPanelEl = document.getElementById("model-picker-panel");
const modelSearchInputEl = document.getElementById("model-search-input");
const modelPickerCountEl = document.getElementById("model-picker-count");
const modelPickerListEl = document.getElementById("model-picker-list");
const fetchedModelsDatalistEl = document.getElementById("fetched-models-datalist");
const localFirstEl = document.getElementById("cfg-local-first");
const enableCacheEl = document.getElementById("cfg-enable-cache");
const parseStatsBarEl = document.getElementById("parse-stats-bar");

const clickThroughEl = document.getElementById("cfg-click-through");
const countdownModeEl = document.getElementById("cfg-countdown-mode");
const hideInGameEl = document.getElementById("cfg-hide-in-game");
const storageDirEl = document.getElementById("cfg-storage-dir");
const syncTasksDirEl = document.getElementById("cfg-sync-tasks-dir");
const storageSummaryBoxEl = document.getElementById("storage-summary-box");
const backupIncludeSecretsEl = document.getElementById("backup-include-secrets");
const backupMergeTasksEl = document.getElementById("backup-merge-tasks");
const btnExportBackupEl = document.getElementById("btn-export-backup");
const btnImportBackupEl = document.getElementById("btn-import-backup");
const backupFeedbackEl = document.getElementById("backup-feedback");
const historyListEl = document.getElementById("settings-history-list");
const historyTotalLabelEl = document.getElementById("history-total-label");
const taskFormTitleEl = document.getElementById("task-form-title");
const btnSubmitNewTaskEl = document.getElementById("btn-submit-new-task");
const btnCancelEditTaskEl = document.getElementById("btn-cancel-edit-task");

const screenEnabledEl = document.getElementById("cfg-screen-enabled");
const screenPauseFullscreenEl = document.getElementById("cfg-screen-pause-fullscreen");
const screenCropChatSidebarEl = document.getElementById("cfg-screen-crop-chat-sidebar");
const screenDeferToExtensionEl = document.getElementById("cfg-screen-defer-to-extension");
const screenDwellEl = document.getElementById("cfg-screen-dwell");
const screenMinIntervalEl = document.getElementById("cfg-screen-min-interval");
const screenLeadMinsEl = document.getElementById("cfg-screen-lead-mins");
const meetingLeadMinsEl = document.getElementById("cfg-meeting-lead-mins");
const onlineMeetingLeadEl = document.getElementById("cfg-online-meeting-lead");
const quotaRefreshGraceEl = document.getElementById("cfg-quota-refresh-grace");
const eventDualReminderEl = document.getElementById("cfg-event-dual-reminder");
const passiveLlmCooldownEl = document.getElementById("cfg-passive-llm-cooldown");
const passiveLlmLimitEl = document.getElementById("cfg-passive-llm-limit");
const maxAgentWatchesEl = document.getElementById("cfg-max-agent-watches");
const agentWatchIntervalEl = document.getElementById("cfg-agent-watch-interval");
const agentWatchTtlEl = document.getElementById("cfg-agent-watch-ttl");
const screenExtraKeywordsEl = document.getElementById("cfg-screen-extra-keywords");
const screenFilterModeHintEl = document.getElementById("screen-filter-mode-hint");
const screenAppsLabelEl = document.getElementById("screen-apps-label");
const screenAppsChipsEl = document.getElementById("screen-apps-chips");
const screenAppAddInputEl = document.getElementById("screen-app-add-input");
const btnAddScreenAppEl = document.getElementById("btn-add-screen-app");
const btnPickOpenAppsEl = document.getElementById("btn-pick-open-apps");
const btnResetScreenAppsEl = document.getElementById("btn-reset-screen-apps");
const openAppsPickerEl = document.getElementById("open-apps-picker");
const openAppsListEl = document.getElementById("open-apps-list");
const btnRefreshOpenAppsEl = document.getElementById("btn-refresh-open-apps");
const btnCloseOpenAppsEl = document.getElementById("btn-close-open-apps");
const screenAppsEl = document.getElementById("cfg-screen-apps");
const screenIgnoredTitlesEl = document.getElementById("cfg-screen-ignored-titles");
const v2OcrStatusEl = document.getElementById("v2-ocr-status");
const btnTestScreenScanEl = document.getElementById("btn-test-screen-scan");
const v2ScreenTestResultEl = document.getElementById("v2-screen-test-result");
const companionExtBadgeEl = document.getElementById("companion-ext-badge");
const companionExtStatusEl = document.getElementById("companion-ext-status");
const btnInstallExtPrimaryEl = document.getElementById("btn-install-ext-primary");
const btnInstallExtSecondaryEl = document.getElementById("btn-install-ext-secondary");
const btnCopyExtPathEl = document.getElementById("btn-copy-ext-path");
const btnOpenExtDirEl = document.getElementById("btn-open-ext-dir");
const btnRefreshExtStatusEl = document.getElementById("btn-refresh-ext-status");
const companionExtGuideEl = document.getElementById("companion-ext-guide");

let cachedCompanionExtStatus = null;

const ingestEnabledEl = document.getElementById("cfg-ingest-enabled");
const ingestPortEl = document.getElementById("cfg-ingest-port");
const ingestTokenEl = document.getElementById("cfg-ingest-token");
const btnRegenerateIngestTokenEl = document.getElementById("btn-regenerate-ingest-token");
const v2IngestStatusEl = document.getElementById("v2-ingest-status");
const v2HarnessPromptEl = document.getElementById("v2-harness-prompt");
const clipboardEnabledEl = document.getElementById("cfg-clipboard-enabled");
const clipboardImageOcrEl = document.getElementById("cfg-clipboard-image-ocr");
const clipboardPollEl = document.getElementById("cfg-clipboard-poll");
const watchIntervalEl = document.getElementById("cfg-watch-interval");
const watchTtlEl = document.getElementById("cfg-watch-ttl");
const watchThresholdEl = document.getElementById("cfg-watch-threshold");
const ignoredKeywordsEl = document.getElementById("cfg-ignored-keywords");
const agentSearchCmdEl = document.getElementById("cfg-agent-search-cmd");
const dndModeEl = document.getElementById("cfg-dnd-mode");
const autoConfirmRemindersEl = document.getElementById("cfg-auto-confirm-reminders");
const autoConfirmSourcesGroupEl = document.getElementById("auto-confirm-sources-group");
const sceneMatrixEl = document.getElementById("scene-policies-matrix");
const btnPresetMinimalEl = document.getElementById("btn-preset-minimal");
const btnPresetBalancedEl = document.getElementById("btn-preset-balanced");
const autoConfirmScreenEl = document.getElementById("cfg-auto-confirm-screen");
const autoConfirmClipboardEl = document.getElementById("cfg-auto-confirm-clipboard");
const autoConfirmBrowserEl = document.getElementById("cfg-auto-confirm-browser");
const autoConfirmHarnessEl = document.getElementById("cfg-auto-confirm-harness");
const screenBlockedSourcesEl = document.getElementById("cfg-screen-blocked-sources");
const suggestHideMsEl = document.getElementById("cfg-suggest-hide-ms");
const dedupHoursEl = document.getElementById("cfg-dedup-hours");
const dailyQuotaEl = document.getElementById("cfg-daily-quota");
const muteIgnoresEl = document.getElementById("cfg-mute-ignores");
const v2FatigueStatusEl = document.getElementById("v2-fatigue-status");
const v2FatigueSourceChipsEl = document.getElementById("v2-fatigue-source-chips");
const quietEnabledEl = document.getElementById("cfg-quiet-enabled");
const quietStartEl = document.getElementById("cfg-quiet-start");
const quietEndEl = document.getElementById("cfg-quiet-end");
const deferFullscreenEl = document.getElementById("cfg-defer-fullscreen");
const urgentNagEnabledEl = document.getElementById("cfg-urgent-nag-enabled");
const urgentNagSecsEl = document.getElementById("cfg-urgent-nag-secs");
const urgentNagMaxEl = document.getElementById("cfg-urgent-nag-max");
const openActionModeEl = document.getElementById("cfg-open-action-mode");
const afkReturnDigestEl = document.getElementById("cfg-afk-return-digest");
const webhookEnabledEl = document.getElementById("cfg-webhook-enabled");
const webhookOnlyAfkEl = document.getElementById("cfg-webhook-only-afk");
const webhookPresetEl = document.getElementById("cfg-webhook-preset");
const webhookUrlEl = document.getElementById("cfg-webhook-url");
const webhookSecretEl = document.getElementById("cfg-webhook-secret");
const btnTestWebhookEl = document.getElementById("btn-test-webhook");
const webhookTestResultEl = document.getElementById("webhook-test-result");

const calMonthLabelEl = document.getElementById("cal-month-label");
const calGridEl = document.getElementById("cal-grid");
const calFilterTypeEl = document.getElementById("cal-filter-type");
const calSelectedDateLabelEl = document.getElementById("cal-selected-date-label");
const calDayCountEl = document.getElementById("cal-day-count");
const calDayListEl = document.getElementById("cal-day-list");
const calQuickAddFormEl = document.getElementById("cal-quick-add-form");
const calAddTitleEl = document.getElementById("cal-add-title");
const calAddTimeEl = document.getElementById("cal-add-time");
const calAddNotifyEl = document.getElementById("cal-add-notify");
const calAddFeedbackEl = document.getElementById("cal-add-feedback");
const btnCalPrevEl = document.getElementById("btn-cal-prev");
const btnCalNextEl = document.getElementById("btn-cal-next");
const btnCalTodayEl = document.getElementById("btn-cal-today");
const btnCalImportIcsEl = document.getElementById("btn-cal-import-ics");
const btnCalExportIcsEl = document.getElementById("btn-cal-export-ics");

let activeTab = "llm";
let calCtrl = null;

let savedConfig = null;
let selectedEdge = "right";
let selectedFloatingMode = false;
let editingTaskOrigin = null;
let activeProvider = "openai";
let customProviders = [];
let savedModels = [];
const removedSavedModels = new Set();
let fetchedModels = [];
let isRecordingHotkey = false;
let isDirty = false;
let selectedScreenFilterMode = "whitelist";
let screenWhitelistApps = [];
let screenBlacklistApps = [];
let openWindowsCache = [];

const SCENE_PRESETS = {
  minimal: {
    ai_quota: "auto",
    meeting_todo: "auto",
    fuzzy_todo: "off",
    promo_event: "off",
    recurring_checkin: "off",
    product_watch: "off",
  },
  balanced: {
    ai_quota: "auto",
    meeting_todo: "auto",
    fuzzy_todo: "suggest",
    promo_event: "suggest",
    recurring_checkin: "suggest",
    product_watch: "suggest",
  },
};

let currentScenePolicies = { ...SCENE_PRESETS.balanced };

function normalizeScenePolicies(raw) {
  const src = raw && typeof raw === "object" ? raw : {};
  const next = {
    ai_quota: src.ai_quota || "auto",
    meeting_todo: src.meeting_todo === "off" ? "suggest" : src.meeting_todo || "auto",
    fuzzy_todo: src.fuzzy_todo === "auto" ? "suggest" : src.fuzzy_todo || "suggest",
    promo_event: src.promo_event || "suggest",
    recurring_checkin: src.recurring_checkin || "suggest",
    product_watch: src.product_watch || "suggest",
  };
  return next;
}

function renderScenePolicies() {
  if (!sceneMatrixEl) return;
  for (const row of sceneMatrixEl.querySelectorAll("[data-scene-key]")) {
    const key = row.dataset.sceneKey;
    const activeVal = currentScenePolicies[key] || "suggest";
    for (const btn of row.querySelectorAll("[data-policy]")) {
      btn.classList.toggle("is-active", btn.dataset.policy === activeVal);
    }
  }
}

const DEFAULT_WHITELIST_APPS = [
  "qq.exe",
  "tim.exe",
  "wechat.exe",
  "weixin.exe",
  "dingtalk.exe",
  "feishu.exe",
  "lark.exe",
  "wxwork.exe",
  "telegram.exe",
  "discord.exe",
  "outlook.exe",
  "olk.exe",
  "foxmail.exe",
  "msedge.exe",
  "chrome.exe",
  "firefox.exe",
  "brave.exe",
  "arc.exe",
  "bilibili.exe",
  "antigravity.exe",
  "cursor.exe",
];

const DEFAULT_BLACKLIST_APPS = [
  "explorer.exe",
  "taskmgr.exe",
  "lockapp.exe",
  "keepass.exe",
  "keepassxc.exe",
  "1password.exe",
  "bitwarden.exe",
  "obs64.exe",
  "vlc.exe",
  "potplayermini64.exe",
  "mpv.exe",
  "windowsterminal.exe",
  "cmd.exe",
  "powershell.exe",
  "pwsh.exe",
];

function getActiveScreenAppList() {
  return selectedScreenFilterMode === "blacklist"
    ? screenBlacklistApps
    : screenWhitelistApps;
}

function setActiveScreenAppList(nextList) {
  const cleaned = [];
  for (const raw of nextList) {
    const val = String(raw || "").trim().toLowerCase();
    if (val && !cleaned.includes(val)) {
      cleaned.push(val);
    }
  }
  if (selectedScreenFilterMode === "blacklist") {
    screenBlacklistApps = cleaned;
  } else {
    screenWhitelistApps = cleaned;
  }
}

function setScreenFilterMode(mode) {
  selectedScreenFilterMode = mode === "blacklist" ? "blacklist" : "whitelist";
  for (const btn of document.querySelectorAll("#screen-filter-mode-segmented .seg-btn")) {
    btn.classList.toggle("is-active", btn.dataset.mode === selectedScreenFilterMode);
  }
  renderScreenAppsUi();
}

function renderScreenAppsUi() {
  const isBlacklist = selectedScreenFilterMode === "blacklist";
  const list = getActiveScreenAppList();

  screenAppsEl.value = list.join(", ");
  screenAppsLabelEl.textContent = isBlacklist
    ? `排除进程黑名单 (${list.length})`
    : `监听进程白名单 (${list.length})`;
  screenFilterModeHintEl.textContent = isBlacklist
    ? "零漏抓全覆盖：除系统壳、隐私标题与下方排除软件外，其余应用停留即自动识别"
    : "隐私安全优先：只扫描下方白名单内的聊天、浏览器、邮件和 AI 客户端，其他程序零截屏";

  screenAppsChipsEl.innerHTML = "";
  if (list.length === 0) {
    const hint = document.createElement("span");
    hint.className = "field-hint";
    hint.textContent = isBlacklist
      ? "暂无排除进程（将监听除系统壳与隐私标题外的所有应用）"
      : "白名单为空（请在下方输入或从当前窗口选择需要监听的软件）";
    screenAppsChipsEl.appendChild(hint);
  } else {
    for (const procName of list) {
      const chip = document.createElement("span");
      chip.className = "app-chip";
      chip.dataset.proc = procName;

      const label = document.createElement("span");
      label.textContent = procName;

      const delBtn = document.createElement("button");
      delBtn.type = "button";
      delBtn.className = "app-chip-del";
      delBtn.title = `移除 ${procName}`;
      delBtn.textContent = "×";
      delBtn.addEventListener("click", () => {
        setActiveScreenAppList(list.filter((item) => item !== procName));
        renderScreenAppsUi();
        markDirty();
      });

      chip.append(label, delBtn);
      screenAppsChipsEl.appendChild(chip);
    }
  }

  if (!openAppsPickerEl.hidden) {
    renderOpenAppsPicker();
  }
}

function renderOpenAppsPicker() {
  const activeList = getActiveScreenAppList();
  openAppsListEl.innerHTML = "";
  if (!openWindowsCache.length) {
    const empty = document.createElement("span");
    empty.className = "field-hint";
    empty.textContent = "当前没有检测到其他可见桌面应用窗口";
    openAppsListEl.appendChild(empty);
    return;
  }

  for (const item of openWindowsCache) {
    const selected = activeList.includes(item.process_name.toLowerCase());
    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = selected
      ? "model-option open-app-option is-selected"
      : "model-option open-app-option";

    const procSpan = document.createElement("span");
    procSpan.className = "open-app-proc";
    procSpan.textContent = `${selected ? "✓ " : ""}${item.process_name}`;

    const titleSpan = document.createElement("span");
    titleSpan.className = "open-app-title";
    titleSpan.textContent = item.title || "";

    btn.append(procSpan, titleSpan);
    btn.addEventListener("click", () => {
      const cur = getActiveScreenAppList();
      const lower = item.process_name.toLowerCase();
      if (cur.includes(lower)) {
        setActiveScreenAppList(cur.filter((p) => p !== lower));
      } else {
        setActiveScreenAppList([...cur, lower]);
      }
      renderScreenAppsUi();
      markDirty();
    });
    openAppsListEl.appendChild(btn);
  }
}

async function refreshOpenAppsPicker() {
  openAppsListEl.innerHTML = `<span class="field-hint">正在扫描当前桌面打开的窗口...</span>`;
  try {
    openWindowsCache = await invoke("list_open_windows");
    renderOpenAppsPicker();
  } catch (err) {
    openAppsListEl.innerHTML = `<span class="field-hint">获取窗口列表失败：${escapeHtml(String(err))}</span>`;
  }
}

function setFooterStatus(text, tone = "info") {
  footerStatusEl.textContent = text;
  footerStatusEl.dataset.tone = tone;
}

function markDirty() {
  if (!isDirty) {
    isDirty = true;
    setFooterStatus("有尚未保存的更改", "warn");
  }
}

function applySkinPayload(payload) {
  skinStyleEl.textContent = payload?.theme_css || "";
}

function setEdgeSelection(edge) {
  selectedEdge = edge === "left" ? "left" : "right";
  for (const btn of document.querySelectorAll("#edge-segmented .seg-btn")) {
    btn.classList.toggle("is-active", btn.dataset.edge === selectedEdge);
  }
}

function setWindowModeSelection(floating) {
  selectedFloatingMode = Boolean(floating);
  for (const btn of document.querySelectorAll("#window-mode-segmented .seg-btn")) {
    btn.classList.toggle("is-active", (btn.dataset.floating === "true") === selectedFloatingMode);
  }
  clickThroughEl.disabled = !selectedFloatingMode;
  if (!selectedFloatingMode) {
    clickThroughEl.checked = false;
  }
}

function syncProviderHighlights() {
  for (const chip of document.querySelectorAll("#llm-presets .btn-chip")) {
    chip.classList.toggle("is-active", chip.dataset.provider === activeProvider);
  }
  for (const chip of customProviderListEl.querySelectorAll(".custom-prov-chip")) {
    chip.classList.toggle("is-active", `custom:${chip.dataset.id}` === activeProvider);
  }
}

function renderCustomProviders() {
  customProviderListEl.innerHTML = "";
  if (customProviders.length === 0) {
    const hint = document.createElement("span");
    hint.className = "field-hint";
    hint.textContent = "暂无自定义服务商，可点击右上角新增或将当前填写内容直接存为自定义。";
    customProviderListEl.appendChild(hint);
    syncProviderHighlights();
    return;
  }

  for (const prov of customProviders) {
    const wrap = document.createElement("div");
    wrap.className = "custom-prov-chip";
    wrap.dataset.id = prov.id;

    const selBtn = document.createElement("button");
    selBtn.type = "button";
    selBtn.className = "custom-prov-select";
    selBtn.textContent = prov.name;
    selBtn.title = `${prov.base_url} (${prov.model || "未设默认模型"})`;
    selBtn.addEventListener("click", () => {
      activeProvider = `custom:${prov.id}`;
      baseUrlEl.value = prov.base_url || "";
      apiKeyEl.value = prov.api_key || "";
      if (prov.model) {
        modelEl.value = prov.model;
      }
      llmTestResultEl.textContent = "";
      clearFetchedModels();
      syncProviderHighlights();
      syncSavedModelHighlights();
      markDirty();
    });

    const delBtn = document.createElement("button");
    delBtn.type = "button";
    delBtn.className = "custom-prov-del";
    delBtn.title = `删除自定义服务商 ${prov.name}`;
    delBtn.textContent = "×";
    delBtn.addEventListener("click", async () => {
      customProviders = customProviders.filter((p) => p.id !== prov.id);
      if (activeProvider === `custom:${prov.id}`) {
        activeProvider = "";
      }
      renderCustomProviders();
      await saveConfigNow();
      setFooterStatus(`已删除自定义服务商「${prov.name}」`, "info");
    });

    wrap.append(selBtn, delBtn);
    customProviderListEl.appendChild(wrap);
  }

  syncProviderHighlights();
}

/** 重建模型输入框 datalist 候选项（已保存模型优先，合并拉取到的模型并去重） */
function rebuildModelDatalist() {
  if (!fetchedModelsDatalistEl) return;
  const merged = [];
  const seen = new Set();
  for (const raw of [...savedModels, ...fetchedModels]) {
    const id = String(raw || "").trim();
    if (!id || seen.has(id)) continue;
    seen.add(id);
    merged.push(id);
  }
  fetchedModelsDatalistEl.innerHTML = "";
  for (const id of merged) {
    const opt = document.createElement("option");
    opt.value = id;
    fetchedModelsDatalistEl.appendChild(opt);
  }
}

/** 将模型名称写入常用列表（不存在时置顶插入；已存在时按需置顶），返回是否新增 */
function upsertSavedModel(rawName, { moveToFront = false } = {}) {
  const name = String(rawName || "").trim();
  if (!name) return false;
  removedSavedModels.delete(name);
  const idx = savedModels.indexOf(name);
  if (idx !== -1) {
    if (moveToFront && idx > 0) {
      savedModels.splice(idx, 1);
      savedModels.unshift(name);
    }
    return false;
  }
  savedModels.unshift(name);
  if (savedModels.length > 50) {
    savedModels = savedModels.slice(0, 50);
  }
  return true;
}

/** 同步已保存模型胶囊与当前输入框的选中高亮状态 */
function syncSavedModelHighlights() {
  if (!savedModelsListEl) return;
  const cur = modelEl.value.trim();
  for (const chip of savedModelsListEl.querySelectorAll(".saved-model-chip")) {
    chip.classList.toggle("is-active", chip.dataset.model === cur);
  }
}

/** 渲染已保存模型胶囊列表 */
function renderSavedModels() {
  if (!savedModelsListEl) return;
  if (savedModelsCountEl) {
    savedModelsCountEl.textContent = `${savedModels.length} 个`;
  }
  savedModelsListEl.innerHTML = "";
  if (savedModels.length === 0) {
    const hint = document.createElement("span");
    hint.className = "field-hint";
    hint.textContent = "暂无已保存模型，输入模型名称后点击「保存模型」或「保存设置」即可记住";
    savedModelsListEl.appendChild(hint);
    return;
  }

  for (const name of savedModels) {
    const wrap = document.createElement("div");
    wrap.className = "saved-model-chip";
    wrap.dataset.model = name;

    const selBtn = document.createElement("button");
    selBtn.type = "button";
    selBtn.className = "saved-model-select";
    selBtn.textContent = name;
    selBtn.title = `切换到模型 ${name}`;
    selBtn.addEventListener("click", () => {
      modelEl.value = name;
      syncSavedModelHighlights();
      if (!modelPickerPanelEl.hidden) {
        renderModelPicker();
      }
      markDirty();
    });

    const delBtn = document.createElement("button");
    delBtn.type = "button";
    delBtn.className = "saved-model-del";
    delBtn.title = `移除已保存模型 ${name}`;
    delBtn.textContent = "×";
    delBtn.addEventListener("click", async () => {
      savedModels = savedModels.filter((m) => m !== name);
      removedSavedModels.add(name);
      renderSavedModels();
      rebuildModelDatalist();
      await saveConfigNow();
      setFooterStatus(`已移除已保存模型「${name}」`, "info");
    });

    wrap.append(selBtn, delBtn);
    savedModelsListEl.appendChild(wrap);
  }
  syncSavedModelHighlights();
}

/** 若当前输入的模型未刚被用户手动移除，则静默记住到常用模型列表 */
function rememberCurrentModelIfEligible() {
  const cur = modelEl.value.trim();
  if (!cur || removedSavedModels.has(cur)) return false;
  return upsertSavedModel(cur, { moveToFront: false });
}

function clearFetchedModels() {
  fetchedModels = [];
  rebuildModelDatalist();
  modelPickerPanelEl.hidden = true;
  modelPickerListEl.innerHTML = "";
  modelSearchInputEl.value = "";
}

function renderModelPicker() {
  const kw = modelSearchInputEl.value.trim().toLowerCase();
  const filtered = kw
    ? fetchedModels.filter((m) => m.toLowerCase().includes(kw))
    : fetchedModels;

  modelPickerCountEl.textContent = kw
    ? `${filtered.length}/${fetchedModels.length}`
    : `${fetchedModels.length} 个`;
  modelPickerListEl.innerHTML = "";

  if (filtered.length === 0) {
    const empty = document.createElement("span");
    empty.className = "field-hint";
    empty.textContent = "未匹配到符合关键字的模型";
    modelPickerListEl.appendChild(empty);
    return;
  }

  const currentModel = modelEl.value.trim();
  for (const id of filtered) {
    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = id === currentModel ? "model-option is-selected" : "model-option";
    btn.textContent = id;
    btn.addEventListener("click", () => {
      modelEl.value = id;
      renderModelPicker();
      syncSavedModelHighlights();
      markDirty();
    });
    modelPickerListEl.appendChild(btn);
  }
}

function populateForm(cfg) {
  savedConfig = cfg;
  baseUrlEl.value = cfg.llm.base_url || "";
  apiKeyEl.value = cfg.llm.api_key || "";
  modelEl.value = cfg.llm.model || "";
  timeoutEl.value = cfg.llm.timeout_secs ?? 15;
  activeProvider = cfg.llm.active_provider || "";
  customProviders = Array.isArray(cfg.llm.custom_providers)
    ? cfg.llm.custom_providers.map((p) => ({ ...p }))
    : [];
  renderCustomProviders();
  savedModels = Array.isArray(cfg.llm.saved_models) ? [...cfg.llm.saved_models] : [];
  renderSavedModels();
  rebuildModelDatalist();

  setWindowModeSelection(Boolean(cfg.ui.floating_mode));
  clickThroughEl.checked = Boolean(cfg.ui.floating_mode && cfg.ui.click_through);
  countdownModeEl.checked = Boolean(cfg.ui.countdown_mode);
  if (hideInGameEl) hideInGameEl.checked = cfg.ui.hide_in_game !== false;

  setEdgeSelection(cfg.ui.dock_edge || "right");
  const pct = Math.round((cfg.ui.dock_y_ratio ?? 0.5) * 100);
  yRatioEl.value = String(Math.min(95, Math.max(5, pct)));
  yRatioLabelEl.textContent = `${yRatioEl.value}%`;

  const scaleRaw = typeof cfg.ui.ui_scale === "number" ? cfg.ui.ui_scale : 1.0;
  const scalePct = Math.min(150, Math.max(70, Math.round(scaleRaw * 100)));
  uiScaleEl.value = String(scalePct);
  uiScaleLabelEl.textContent = `${scalePct}%`;

  const opRaw = typeof cfg.ui.opacity === "number" ? cfg.ui.opacity : 1.0;
  const opPct = Math.min(100, Math.max(20, Math.round(opRaw * 100)));
  uiOpacityEl.value = String(opPct);
  uiOpacityLabelEl.textContent = `${opPct}%`;

  const bgOpRaw = typeof cfg.ui.bg_opacity === "number" ? cfg.ui.bg_opacity : 0.94;
  const bgOpPct = Math.min(100, Math.max(0, Math.round(bgOpRaw * 100)));
  bgOpacityEl.value = String(bgOpPct);
  bgOpacityLabelEl.textContent = `${bgOpPct}%`;

  hotkeyEl.value = cfg.ui.hotkey || "Alt+Shift+Space";
  collapseMsEl.value = cfg.ui.auto_collapse_ms ?? 3000;
  autoSaveEl.checked = Boolean(cfg.ui.auto_save_parsed);

  localFirstEl.checked = cfg.llm.local_first !== false;
  enableCacheEl.checked = cfg.llm.enable_cache !== false;

  autostartEl.checked = Boolean(cfg.system.autostart);
  pollSecsEl.value = cfg.system.poll_interval_secs ?? 10;
  storageDirEl.value = cfg.system.storage_dir || "";
  if (syncTasksDirEl) {
    syncTasksDirEl.checked = Boolean(cfg.system.sync_tasks_in_storage_dir);
  }

  ingestEnabledEl.checked = cfg.ingest?.enabled !== false;
  ingestPortEl.value = String(cfg.ingest?.port ?? 17321);
  ingestTokenEl.value = cfg.ingest?.auth_token || "";

  clipboardEnabledEl.checked = cfg.sensors?.clipboard_enabled !== false;
  if (clipboardImageOcrEl) {
    clipboardImageOcrEl.checked = cfg.sensors?.clipboard_image_ocr !== false;
  }
  clipboardPollEl.value = String(cfg.sensors?.clipboard_poll_ms ?? 1500);
  ignoredKeywordsEl.value = Array.isArray(cfg.sensors?.ignored_keywords)
    ? cfg.sensors.ignored_keywords.join(", ")
    : "password, BEGIN PRIVATE KEY, sk-";

  screenEnabledEl.checked = cfg.sensors?.screen_enabled !== false;
  screenPauseFullscreenEl.checked = cfg.sensors?.screen_pause_fullscreen !== false;
  if (screenCropChatSidebarEl) {
    screenCropChatSidebarEl.checked = cfg.sensors?.screen_crop_chat_sidebar !== false;
  }
  if (screenDeferToExtensionEl) {
    screenDeferToExtensionEl.checked = cfg.sensors?.screen_defer_to_extension !== false;
  }
  screenDwellEl.value = String(cfg.sensors?.screen_dwell_secs ?? 2);
  screenMinIntervalEl.value = String(cfg.sensors?.screen_min_interval_secs ?? 20);
  screenLeadMinsEl.value = String(cfg.sensors?.screen_lead_minutes ?? 5);
  meetingLeadMinsEl.value = String(cfg.sensors?.meeting_lead_minutes ?? 15);
  if (onlineMeetingLeadEl) {
    onlineMeetingLeadEl.value = String(cfg.sensors?.online_meeting_lead_minutes ?? 5);
  }
  quotaRefreshGraceEl.value = String(cfg.sensors?.quota_refresh_grace_mins ?? 1);
  eventDualReminderEl.checked = cfg.sensors?.event_dual_reminder !== false;
  passiveLlmCooldownEl.value = String(cfg.sensors?.passive_llm_cooldown_secs ?? 120);
  passiveLlmLimitEl.value = String(cfg.sensors?.passive_llm_daily_limit ?? 15);
  screenExtraKeywordsEl.value = Array.isArray(cfg.sensors?.screen_extra_keywords)
    ? cfg.sensors.screen_extra_keywords.join(", ")
    : "";
  screenWhitelistApps = Array.isArray(cfg.sensors?.screen_target_apps)
    ? cfg.sensors.screen_target_apps.map((s) => String(s).trim().toLowerCase()).filter(Boolean)
    : [...DEFAULT_WHITELIST_APPS];
  screenBlacklistApps = Array.isArray(cfg.sensors?.screen_excluded_apps)
    ? cfg.sensors.screen_excluded_apps.map((s) => String(s).trim().toLowerCase()).filter(Boolean)
    : [...DEFAULT_BLACKLIST_APPS];
  setScreenFilterMode(
    cfg.sensors?.screen_filter_mode === "blacklist" ? "blacklist" : "whitelist",
  );
  screenIgnoredTitlesEl.value = Array.isArray(cfg.sensors?.screen_ignored_titles)
    ? cfg.sensors.screen_ignored_titles.join(", ")
    : "密码, password, 银行, bank, 支付, 无痕, inprivate, incognito, 1password, bitwarden, keepass, 登录, login, 网银, 验证码";
  if (screenBlockedSourcesEl) {
    screenBlockedSourcesEl.value = Array.isArray(cfg.sensors?.screen_blocked_sources)
      ? cfg.sensors.screen_blocked_sources.join(", ")
      : "";
  }

  autoConfirmRemindersEl.checked = cfg.sensors?.auto_confirm_reminders !== false;
  currentScenePolicies = normalizeScenePolicies(cfg.sensors?.scene_policies);
  renderScenePolicies();
  autoConfirmScreenEl.checked = cfg.sensors?.auto_confirm_screen !== false;
  autoConfirmClipboardEl.checked = cfg.sensors?.auto_confirm_clipboard !== false;
  autoConfirmBrowserEl.checked = cfg.sensors?.auto_confirm_browser !== false;
  autoConfirmHarnessEl.checked = cfg.sensors?.auto_confirm_harness !== false;
  syncAutoConfirmSubControls();

  watchIntervalEl.value = String(cfg.watcher?.default_check_interval_hours ?? 12);
  watchTtlEl.value = String(cfg.watcher?.default_ttl_days ?? 60);
  if (maxAgentWatchesEl) {
    maxAgentWatchesEl.value = String(cfg.watcher?.max_active_agent_watches ?? 3);
  }
  if (agentWatchIntervalEl) {
    agentWatchIntervalEl.value = String(cfg.watcher?.agent_search_interval_hours ?? 24);
  }
  if (agentWatchTtlEl) {
    agentWatchTtlEl.value = String(cfg.watcher?.agent_search_ttl_days ?? 30);
  }
  watchThresholdEl.value = String(cfg.watcher?.match_confidence_threshold ?? 0.75);
  agentSearchCmdEl.value = cfg.watcher?.agent_search_cmd || "";

  dndModeEl.checked = Boolean(cfg.fatigue?.dnd_mode);
  suggestHideMsEl.value = String(cfg.fatigue?.suggest_auto_hide_ms ?? 6000);
  dedupHoursEl.value = String(cfg.fatigue?.dedup_cooldown_hours ?? 24);
  dailyQuotaEl.value = String(cfg.fatigue?.max_suggestions_per_day ?? 8);
  muteIgnoresEl.value = String(cfg.fatigue?.auto_mute_after_ignores ?? 3);

  if (quietEnabledEl) quietEnabledEl.checked = Boolean(cfg.notify?.quiet_hours_enabled);
  if (quietStartEl) quietStartEl.value = cfg.notify?.quiet_hours_start || "23:00";
  if (quietEndEl) quietEndEl.value = cfg.notify?.quiet_hours_end || "08:00";
  if (deferFullscreenEl) {
    deferFullscreenEl.checked = cfg.notify?.defer_normal_in_fullscreen !== false;
  }
  if (urgentNagEnabledEl) {
    urgentNagEnabledEl.checked = cfg.notify?.urgent_nag_enabled !== false;
  }
  if (urgentNagSecsEl) {
    urgentNagSecsEl.value = String(cfg.notify?.urgent_nag_interval_secs ?? 45);
  }
  if (urgentNagMaxEl) {
    urgentNagMaxEl.value = String(cfg.notify?.urgent_nag_max_repeats ?? 3);
  }
  if (openActionModeEl) {
    openActionModeEl.value = cfg.notify?.open_action_mode || "auto";
  }
  if (afkReturnDigestEl) {
    afkReturnDigestEl.checked = cfg.notify?.afk_return_digest_enabled !== false;
  }

  if (webhookEnabledEl) webhookEnabledEl.checked = Boolean(cfg.notify?.webhook_enabled);
  if (webhookOnlyAfkEl) webhookOnlyAfkEl.checked = Boolean(cfg.notify?.webhook_only_when_afk);
  if (webhookPresetEl) webhookPresetEl.value = cfg.notify?.webhook_preset || "generic";
  if (webhookUrlEl) webhookUrlEl.value = cfg.notify?.webhook_url || "";
  if (webhookSecretEl) webhookSecretEl.value = cfg.notify?.webhook_secret || "";
  if (webhookTestResultEl) webhookTestResultEl.textContent = "";

  isDirty = false;
  setFooterStatus("配置已同步", "info");
}

function collectConfig() {
  const baseUrl = baseUrlEl.value.trim();
  const apiKey = apiKeyEl.value.trim();
  const model = modelEl.value.trim();

  // 若当前选中某自定义服务商，主表单保存时同步更新该自定义配置条目
  const syncedCustom = customProviders.map((p) => {
    if (`custom:${p.id}` === activeProvider) {
      return {
        ...p,
        base_url: baseUrl || p.base_url,
        api_key: apiKey,
        model: model || p.model,
      };
    }
    return { ...p };
  });

  const scaleNum = Number(uiScaleEl.value);
  const opNum = Number(uiOpacityEl.value);
  const bgOpNum = Number(bgOpacityEl.value);

  return {
    llm: {
      base_url: baseUrl,
      api_key: apiKey,
      model,
      timeout_secs: Number(timeoutEl.value) || 15,
      active_provider: activeProvider,
      custom_providers: syncedCustom,
      saved_models: [...savedModels],
      local_first: localFirstEl.checked,
      enable_cache: enableCacheEl.checked,
    },
    ui: {
      dock_edge: selectedEdge,
      dock_y_ratio: (Number(yRatioEl.value) || 50) / 100,
      hotkey: hotkeyEl.value.trim(),
      active_skin: savedConfig?.ui?.active_skin || "default",
      auto_collapse_ms: Number(collapseMsEl.value) || 3000,
      auto_save_parsed: autoSaveEl.checked,
      floating_mode: selectedFloatingMode,
      click_through: selectedFloatingMode ? clickThroughEl.checked : false,
      float_x: savedConfig?.ui?.float_x ?? null,
      float_y: savedConfig?.ui?.float_y ?? null,
      pet_x: savedConfig?.ui?.pet_x ?? null,
      pet_y: savedConfig?.ui?.pet_y ?? null,
      pet_key_bubbles: savedConfig?.ui?.pet_key_bubbles !== false,
      pet_show_desk: savedConfig?.ui?.pet_show_desk !== false,
      pet_auto_peek_secs: Number.isFinite(Number(savedConfig?.ui?.pet_auto_peek_secs))
        ? Number(savedConfig.ui.pet_auto_peek_secs)
        : 30,
      pet_peek_edge: savedConfig?.ui?.pet_peek_edge || "none",
      hide_in_game: hideInGameEl ? hideInGameEl.checked : savedConfig?.ui?.hide_in_game !== false,
      countdown_mode: countdownModeEl.checked,
      ui_scale: (Number.isFinite(scaleNum) ? scaleNum : 100) / 100,
      opacity: (Number.isFinite(opNum) ? opNum : 100) / 100,
      bg_opacity: (Number.isFinite(bgOpNum) ? bgOpNum : 94) / 100,
    },
    system: {
      autostart: autostartEl.checked,
      poll_interval_secs: Number(pollSecsEl.value) || 10,
      storage_dir: storageDirEl.value.trim(),
      sync_tasks_in_storage_dir: Boolean(syncTasksDirEl?.checked),
    },
    ingest: {
      enabled: ingestEnabledEl.checked,
      host: savedConfig?.ingest?.host || "127.0.0.1",
      port: Number(ingestPortEl.value) || 17321,
      auth_token: ingestTokenEl.value.trim(),
    },
    sensors: {
      clipboard_enabled: clipboardEnabledEl.checked,
      clipboard_image_ocr: clipboardImageOcrEl ? clipboardImageOcrEl.checked : true,
      clipboard_poll_ms: Number(clipboardPollEl.value) || 1500,
      ignored_keywords: ignoredKeywordsEl.value
        .split(/[,，\n]/)
        .map((s) => s.trim())
        .filter(Boolean),
      screen_enabled: screenEnabledEl.checked,
      screen_dwell_secs: Number(screenDwellEl.value) || 2,
      screen_min_interval_secs: Number(screenMinIntervalEl.value) || 20,
      screen_lead_minutes:
        screenLeadMinsEl.value.trim() !== "" && Number.isFinite(Number(screenLeadMinsEl.value))
          ? Number(screenLeadMinsEl.value)
          : 5,
      meeting_lead_minutes:
        meetingLeadMinsEl.value.trim() !== "" && Number.isFinite(Number(meetingLeadMinsEl.value))
          ? Number(meetingLeadMinsEl.value)
          : 15,
      online_meeting_lead_minutes:
        onlineMeetingLeadEl &&
        onlineMeetingLeadEl.value.trim() !== "" &&
        Number.isFinite(Number(onlineMeetingLeadEl.value))
          ? Number(onlineMeetingLeadEl.value)
          : 5,
      quota_refresh_grace_mins:
        quotaRefreshGraceEl.value.trim() !== "" &&
        Number.isFinite(Number(quotaRefreshGraceEl.value))
          ? Number(quotaRefreshGraceEl.value)
          : 1,
      event_dual_reminder: eventDualReminderEl.checked,
      passive_llm_cooldown_secs:
        passiveLlmCooldownEl.value.trim() !== "" && Number.isFinite(Number(passiveLlmCooldownEl.value))
          ? Number(passiveLlmCooldownEl.value)
          : 120,
      passive_llm_daily_limit:
        passiveLlmLimitEl.value.trim() !== "" && Number.isFinite(Number(passiveLlmLimitEl.value))
          ? Number(passiveLlmLimitEl.value)
          : 15,
      screen_extra_keywords: screenExtraKeywordsEl.value
        .split(/[,，\n]/)
        .map((s) => s.trim())
        .filter(Boolean),
      screen_filter_mode: selectedScreenFilterMode,
      screen_target_apps: [...screenWhitelistApps],
      screen_excluded_apps: [...screenBlacklistApps],
      screen_ignored_titles: screenIgnoredTitlesEl.value
        .split(/[,，\n]/)
        .map((s) => s.trim())
        .filter(Boolean),
      screen_pause_fullscreen: screenPauseFullscreenEl.checked,
      screen_crop_chat_sidebar: screenCropChatSidebarEl
        ? screenCropChatSidebarEl.checked
        : true,
      screen_defer_to_extension: screenDeferToExtensionEl
        ? screenDeferToExtensionEl.checked
        : true,
      screen_blocked_sources: screenBlockedSourcesEl
        ? screenBlockedSourcesEl.value
            .split(/[,，\n]/)
            .map((s) => s.trim())
            .filter(Boolean)
        : savedConfig?.sensors?.screen_blocked_sources ?? [],
      auto_confirm_reminders: autoConfirmRemindersEl.checked,
      scene_policies: normalizeScenePolicies(currentScenePolicies),
      scene_policies_migrated: true,
      sensitivity_v2_migrated: true,
      auto_confirm_screen: autoConfirmScreenEl.checked,
      auto_confirm_clipboard: autoConfirmClipboardEl.checked,
      auto_confirm_browser: autoConfirmBrowserEl.checked,
      auto_confirm_harness: autoConfirmHarnessEl.checked,
    },
    watcher: {
      default_check_interval_hours: Number(watchIntervalEl.value) || 12,
      default_ttl_days: Number(watchTtlEl.value) || 60,
      max_active_watches: savedConfig?.watcher?.max_active_watches ?? 20,
      max_active_agent_watches:
        maxAgentWatchesEl &&
        maxAgentWatchesEl.value.trim() !== "" &&
        Number.isFinite(Number(maxAgentWatchesEl.value))
          ? Number(maxAgentWatchesEl.value)
          : 3,
      agent_search_interval_hours: Number(agentWatchIntervalEl?.value) || 24,
      agent_search_ttl_days: Number(agentWatchTtlEl?.value) || 30,
      max_fetch_kb: savedConfig?.watcher?.max_fetch_kb ?? 512,
      match_confidence_threshold: Number(watchThresholdEl.value) || 0.75,
      agent_search_cmd: agentSearchCmdEl.value.trim(),
    },
    fatigue: {
      dnd_mode: dndModeEl.checked,
      suggest_auto_hide_ms: Number(suggestHideMsEl.value) || 6000,
      dedup_cooldown_hours: Number(dedupHoursEl.value) || 24,
      max_suggestions_per_day: Number(dailyQuotaEl.value) || 8,
      auto_mute_after_ignores: Number(muteIgnoresEl.value) || 3,
    },
    notify: {
      webhook_enabled: Boolean(webhookEnabledEl?.checked),
      webhook_preset: webhookPresetEl?.value || "generic",
      webhook_url: webhookUrlEl?.value?.trim() || "",
      webhook_secret: webhookSecretEl?.value?.trim() || "",
      webhook_only_when_afk: Boolean(webhookOnlyAfkEl?.checked),
      quiet_hours_enabled: Boolean(quietEnabledEl?.checked),
      quiet_hours_start: quietStartEl?.value || "23:00",
      quiet_hours_end: quietEndEl?.value || "08:00",
      defer_normal_in_fullscreen: Boolean(deferFullscreenEl?.checked ?? true),
      urgent_nag_enabled: Boolean(urgentNagEnabledEl?.checked ?? true),
      urgent_nag_interval_secs: Math.min(
        600,
        Math.max(15, Math.round(Number(urgentNagSecsEl?.value) || 45)),
      ),
      urgent_nag_max_repeats: (() => {
        const raw = Number(urgentNagMaxEl?.value);
        return Number.isFinite(raw) ? Math.min(10, Math.max(0, Math.round(raw))) : 3;
      })(),
      open_action_mode: openActionModeEl?.value || "auto",
      afk_return_digest_enabled: Boolean(afkReturnDigestEl?.checked ?? true),
      afk_return_min_secs: savedConfig?.notify?.afk_return_min_secs ?? 300,
    },
  };
}

async function saveConfigNow() {
  rememberCurrentModelIfEligible();
  const nextCfg = collectConfig();
  setFooterStatus("正在保存设置...", "info");
  try {
    const saved = await invoke("save_config", { config: nextCfg });
    populateForm(saved);
    await refreshHotkeyStatus();
    setFooterStatus("设置已保存并立即生效", "ok");
    await refreshStorageAndHistory();
  } catch (err) {
    setFooterStatus(`保存失败：${err}`, "error");
  }
}

function activateTab(tab) {
  if (!tab) return;
  const panelEl = document.getElementById(`tab-${tab}`);
  if (!panelEl) return;
  activeTab = tab;
  for (const item of document.querySelectorAll("#settings-nav .nav-item")) {
    item.classList.toggle("is-active", item.dataset.tab === tab);
  }
  for (const panel of document.querySelectorAll(".tab-panel")) {
    panel.hidden = panel.id !== `tab-${tab}`;
  }
  if (tab === "llm") refreshParseStats();
  if (tab === "ui") refreshHotkeyStatus();
  if (tab === "skins") refreshSkins();
  if (tab === "system") refreshTasks();
  if (tab === "calendar") calCtrl?.refreshCalendarMonth();
  if (tab === "v2") refreshV2Status();
  if (tab === "storage") refreshStorageAndHistory();
  if (tab === "about") refreshAboutDiagnostics();
}

// 左侧导航切页
for (const btn of document.querySelectorAll("#settings-nav .nav-item")) {
  btn.addEventListener("click", () => {
    activateTab(btn.dataset.tab);
  });
}

// LLM 服务商预设
for (const chip of document.querySelectorAll("#llm-presets .btn-chip")) {
  chip.addEventListener("click", () => {
    activeProvider = chip.dataset.provider || "";
    baseUrlEl.value = chip.dataset.url;
    modelEl.value = chip.dataset.model;
    llmTestResultEl.textContent = "";
    clearFetchedModels();
    syncProviderHighlights();
    syncSavedModelHighlights();
    markDirty();
  });
}

// 自定义服务商新增 / 当前配置另存为自定义
function openCustomProviderForm(prefillFromCurrent) {
  customProviderFormEl.hidden = false;
  document.getElementById("custom-prov-name").value = "";
  document.getElementById("custom-prov-url").value = prefillFromCurrent
    ? baseUrlEl.value.trim()
    : "";
  document.getElementById("custom-prov-key").value = prefillFromCurrent
    ? apiKeyEl.value.trim()
    : "";
  document.getElementById("custom-prov-model").value = prefillFromCurrent
    ? modelEl.value.trim()
    : "";
  document.getElementById("custom-prov-name").focus();
}

document.getElementById("btn-toggle-custom-form").addEventListener("click", () => {
  if (customProviderFormEl.hidden) {
    openCustomProviderForm(false);
  } else {
    customProviderFormEl.hidden = true;
  }
});

document.getElementById("btn-save-as-custom").addEventListener("click", () => {
  openCustomProviderForm(true);
});

document.getElementById("btn-cancel-custom-form").addEventListener("click", () => {
  customProviderFormEl.hidden = true;
});

customProviderFormEl.addEventListener("submit", async (e) => {
  e.preventDefault();
  const name = document.getElementById("custom-prov-name").value.trim();
  const url = document.getElementById("custom-prov-url").value.trim().replace(/\/+$/, "");
  const key = document.getElementById("custom-prov-key").value.trim();
  const model = document.getElementById("custom-prov-model").value.trim();
  if (!name || !url) return;

  const id = `custom-${Date.now().toString(36)}`;
  customProviders.push({ id, name, base_url: url, api_key: key, model });
  activeProvider = `custom:${id}`;
  baseUrlEl.value = url;
  apiKeyEl.value = key;
  if (model) {
    modelEl.value = model;
    upsertSavedModel(model, { moveToFront: true });
  }
  customProviderFormEl.hidden = true;
  clearFetchedModels();
  renderCustomProviders();
  await saveConfigNow();
  setFooterStatus(`已添加并启用自定义服务商「${name}」`, "ok");
});

// 手动保存当前输入的模型名称到常用列表
if (btnSaveModelEl) {
  btnSaveModelEl.addEventListener("click", async () => {
    const name = modelEl.value.trim();
    if (!name) {
      setFooterStatus("请先输入模型名称", "warn");
      modelEl.focus();
      return;
    }
    const added = upsertSavedModel(name, { moveToFront: true });
    renderSavedModels();
    rebuildModelDatalist();
    await saveConfigNow();
    setFooterStatus(
      added ? `已保存常用模型「${name}」` : `已将常用模型「${name}」置顶`,
      "ok",
    );
  });
}

// 一键拉取可用模型列表
btnFetchModelsEl.addEventListener("click", async () => {
  btnFetchModelsEl.disabled = true;
  btnFetchModelsEl.textContent = "拉取中...";
  llmTestResultEl.textContent = "正在拉取可用模型列表...";
  llmTestResultEl.dataset.tone = "info";
  try {
    const models = await invoke("fetch_llm_models", { llm: collectConfig().llm });
    fetchedModels = models;
    rebuildModelDatalist();
    modelSearchInputEl.value = "";
    modelPickerPanelEl.hidden = false;
    renderModelPicker();
    llmTestResultEl.textContent = `已拉取 ${models.length} 个模型，点击即可选用`;
    llmTestResultEl.dataset.tone = "ok";
  } catch (err) {
    llmTestResultEl.textContent = String(err);
    llmTestResultEl.dataset.tone = "error";
  } finally {
    btnFetchModelsEl.disabled = false;
    btnFetchModelsEl.textContent = "一键拉取模型";
  }
});

modelSearchInputEl.addEventListener("input", renderModelPicker);
document.getElementById("btn-close-model-picker").addEventListener("click", () => {
  modelPickerPanelEl.hidden = true;
});

modelEl.addEventListener("input", () => {
  const cur = modelEl.value.trim();
  if (cur) {
    removedSavedModels.delete(cur);
  }
  syncSavedModelHighlights();
  if (!modelPickerPanelEl.hidden) {
    renderModelPicker();
  }
});

baseUrlEl.addEventListener("input", () => {
  if (activeProvider && !activeProvider.startsWith("custom:")) {
    activeProvider = "";
    syncProviderHighlights();
  }
});

// 显示 / 隐藏 API Key
const btnToggleKeyEl = document.getElementById("btn-toggle-key");
btnToggleKeyEl.addEventListener("click", () => {
  const show = apiKeyEl.type === "password";
  apiKeyEl.type = show ? "text" : "password";
  btnToggleKeyEl.textContent = show ? "隐藏" : "显示";
});

// 测试 LLM 连接
document.getElementById("btn-test-llm").addEventListener("click", async () => {
  llmTestResultEl.textContent = "正在检测接口连通性...";
  llmTestResultEl.dataset.tone = "info";
  try {
    const msg = await invoke("test_llm_connection", { llm: collectConfig().llm });
    llmTestResultEl.textContent = msg;
    llmTestResultEl.dataset.tone = "ok";
    if (rememberCurrentModelIfEligible()) {
      renderSavedModels();
      rebuildModelDatalist();
      markDirty();
    }
  } catch (err) {
    llmTestResultEl.textContent = String(err);
    llmTestResultEl.dataset.tone = "error";
  }
});

// 窗口显示模式、停靠边缘切换与垂直滑块
for (const seg of document.querySelectorAll("#window-mode-segmented .seg-btn")) {
  seg.addEventListener("click", () => {
    setWindowModeSelection(seg.dataset.floating === "true");
    markDirty();
  });
}

for (const seg of document.querySelectorAll("#edge-segmented .seg-btn")) {
  seg.addEventListener("click", () => {
    setEdgeSelection(seg.dataset.edge);
    markDirty();
  });
}

yRatioEl.addEventListener("input", () => {
  yRatioLabelEl.textContent = `${yRatioEl.value}%`;
  markDirty();
});

uiScaleEl.addEventListener("input", () => {
  uiScaleLabelEl.textContent = `${uiScaleEl.value}%`;
  markDirty();
});

uiOpacityEl.addEventListener("input", () => {
  uiOpacityLabelEl.textContent = `${uiOpacityEl.value}%`;
  markDirty();
});

bgOpacityEl.addEventListener("input", () => {
  bgOpacityLabelEl.textContent = `${bgOpacityEl.value}%`;
  markDirty();
});

btnResetAppearanceEl.addEventListener("click", () => {
  uiScaleEl.value = "100";
  uiScaleLabelEl.textContent = "100%";
  uiOpacityEl.value = "100";
  uiOpacityLabelEl.textContent = "100%";
  bgOpacityEl.value = "94";
  bgOpacityLabelEl.textContent = "94%";
  markDirty();
});

// 热键录制器
function stopHotkeyRecording() {
  isRecordingHotkey = false;
  btnRecordHotkeyEl.textContent = "录制热键";
  hotkeyHintEl.textContent = "点击「录制热键」后直接按下组合键，按 Esc 取消录制。";
}

function mapKeyCodeToTauriKey(e) {
  const code = e.code || "";
  if (code === "Space") return "Space";
  if (code.startsWith("Key")) return code.slice(3);
  if (code.startsWith("Digit")) return code.slice(5);
  if (/^F([1-9]|1[0-2])$/.test(code)) return code;
  const special = {
    Enter: "Enter",
    Tab: "Tab",
    Backspace: "Backspace",
    ArrowUp: "Up",
    ArrowDown: "Down",
    ArrowLeft: "Left",
    ArrowRight: "Right",
    Backquote: "`",
    Minus: "-",
    Equal: "=",
    BracketLeft: "[",
    BracketRight: "]",
    Backslash: "\\",
    Semicolon: ";",
    Quote: "'",
    Comma: ",",
    Period: ".",
    Slash: "/",
  };
  return special[code] || null;
}

btnRecordHotkeyEl.addEventListener("click", () => {
  if (isRecordingHotkey) {
    stopHotkeyRecording();
    return;
  }
  isRecordingHotkey = true;
  btnRecordHotkeyEl.textContent = "等待按键...";
  hotkeyHintEl.textContent = "请直接按下目标组合键（如 Alt+Shift+Space 或 Ctrl+Shift+K），按 Esc 取消。";
});

document.getElementById("btn-reset-hotkey").addEventListener("click", () => {
  stopHotkeyRecording();
  hotkeyEl.value = "Alt+Shift+Space";
  markDirty();
});

window.addEventListener(
  "keydown",
  (e) => {
    if (isRecordingHotkey) {
      e.preventDefault();
      e.stopPropagation();

      if (e.key === "Escape") {
        stopHotkeyRecording();
        return;
      }

      if (["Control", "Shift", "Alt", "Meta"].includes(e.key)) {
        return;
      }

      const parts = [];
      if (e.ctrlKey) parts.push("Ctrl");
      if (e.altKey) parts.push("Alt");
      if (e.shiftKey) parts.push("Shift");
      if (e.metaKey) parts.push("Super");

      const mainKey = mapKeyCodeToTauriKey(e);
      if (!mainKey) {
        hotkeyHintEl.textContent = `暂不支持按键 ${e.code}，请改用字母、数字、空格或 F1-F12。`;
        return;
      }

      if (parts.length === 0 && !mainKey.startsWith("F")) {
        hotkeyHintEl.textContent = "全局热键建议包含 Ctrl / Alt / Shift 修饰键，以免影响日常打字。";
        return;
      }

      parts.push(mainKey);
      hotkeyEl.value = parts.join("+");
      stopHotkeyRecording();
      markDirty();
      return;
    }

    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "s") {
      e.preventDefault();
      e.stopPropagation();
      saveConfigNow();
    }
  },
  { capture: true },
);

for (const el of [baseUrlEl, apiKeyEl, modelEl, timeoutEl, hotkeyEl, collapseMsEl, autoSaveEl, localFirstEl, enableCacheEl, clickThroughEl, countdownModeEl, autostartEl, pollSecsEl, storageDirEl, syncTasksDirEl]) {
  el?.addEventListener("input", markDirty);
  el?.addEventListener("change", markDirty);
}

async function refreshParseStats() {
  try {
    const s = await invoke("get_parse_stats");
    parseStatsBarEl.textContent = `本次运行统计：本地零 Token ${s.local_hits ?? 0} 次 · 缓存命中 ${s.cache_hits ?? 0} 次 · 大模型调用 ${s.llm_calls ?? 0} 次`;
  } catch (err) {
    console.warn("读取解析统计失败", err);
  }
}

// 皮肤管理
const SKIN_REPO_URL = "https://github.com/ghists/capsule-reminder-skins";
const skinUrlInputEl = document.getElementById("skin-url-input");
const skinInstallFeedbackEl = document.getElementById("skin-install-feedback");
const btnImportSkinZipEl = document.getElementById("btn-import-skin-zip");
const btnInstallSkinUrlEl = document.getElementById("btn-install-skin-url");

function setSkinInstallFeedback(msg, tone = "") {
  if (!skinInstallFeedbackEl) return;
  skinInstallFeedbackEl.textContent = msg || "";
  if (tone) {
    skinInstallFeedbackEl.dataset.tone = tone;
  } else {
    skinInstallFeedbackEl.removeAttribute("data-tone");
  }
}

async function refreshSkins() {
  try {
    const [skins, active] = await Promise.all([
      invoke("list_skins"),
      invoke("get_active_skin"),
    ]);
    const activeId = active?.manifest?.id || savedConfig?.ui?.active_skin || "default";
    skinListEl.innerHTML = "";

    for (const s of skins) {
      const card = document.createElement("div");
      card.className = s.id === activeId ? "skin-card is-active" : "skin-card";
      card.dataset.skinId = s.id;

      const head = document.createElement("div");
      head.className = "skin-card-head";

      const title = document.createElement("div");
      title.className = "skin-card-title";
      title.textContent = s.name;
      head.appendChild(title);

      if (s.has_rig) {
        const badge = document.createElement("span");
        badge.className = "skin-card-badge";
        badge.textContent = "骨骼桌宠";
        head.appendChild(badge);
      } else if (s.idle_mode === "pet") {
        const badge = document.createElement("span");
        badge.className = "skin-card-badge";
        badge.textContent = "桌宠皮肤";
        head.appendChild(badge);
      } else if (s.is_builtin) {
        const badge = document.createElement("span");
        badge.className = "skin-card-badge is-builtin";
        badge.textContent = "内置";
        head.appendChild(badge);
      }

      const meta = document.createElement("div");
      meta.className = "skin-card-meta";
      meta.textContent = `ID: ${s.id} · v${s.version}`;

      card.append(head);
      if (s.description) {
        const desc = document.createElement("div");
        desc.className = "skin-card-desc";
        desc.textContent = s.description;
        card.appendChild(desc);
      }
      card.appendChild(meta);

      const actions = document.createElement("div");
      actions.className = "skin-card-actions";

      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = s.id === activeId ? "btn-primary" : "btn-ghost";
      btn.textContent = s.id === activeId ? "当前使用" : "应用此皮肤";
      btn.disabled = s.id === activeId;
      btn.addEventListener("click", async () => {
        try {
          const payload = await invoke("set_active_skin", { skinId: s.id });
          applySkinPayload(payload);
          if (savedConfig) {
            savedConfig.ui.active_skin = payload.manifest.id;
          }
          if (payload.degraded) {
            setFooterStatus(payload.message || "皮肤损坏，已降级为默认皮肤", "error");
          } else {
            setFooterStatus(`已切换皮肤：${payload.manifest.name}`, "ok");
          }
          await refreshSkins();
        } catch (err) {
          setFooterStatus(`切换皮肤失败：${err}`, "error");
        }
      });
      actions.appendChild(btn);

      if (!s.is_builtin) {
        const delBtn = document.createElement("button");
        delBtn.type = "button";
        delBtn.className = "btn-danger-mini";
        delBtn.textContent = "卸载";
        delBtn.addEventListener("click", async () => {
          try {
            const payload = await invoke("delete_skin", { skinId: s.id });
            applySkinPayload(payload);
            if (savedConfig) {
              savedConfig.ui.active_skin = payload?.manifest?.id || "default";
            }
            setSkinInstallFeedback(`已卸载皮肤「${s.name}」`, "ok");
            setFooterStatus(`已卸载皮肤：${s.name}`, "ok");
            await refreshSkins();
          } catch (err) {
            setSkinInstallFeedback(`卸载失败：${err}`, "error");
            setFooterStatus(`卸载皮肤失败：${err}`, "error");
          }
        });
        actions.appendChild(delBtn);
      }

      card.appendChild(actions);
      skinListEl.appendChild(card);
    }
  } catch (err) {
    setFooterStatus(`加载皮肤列表失败：${err}`, "error");
  }
}

document.getElementById("btn-refresh-skins").addEventListener("click", refreshSkins);
document.getElementById("btn-open-skins-dir").addEventListener("click", () => {
  invoke("open_skins_dir").catch((err) => setFooterStatus(String(err), "error"));
});
document.getElementById("btn-open-skin-repo")?.addEventListener("click", () => {
  invoke("open_provenance_url", { url: SKIN_REPO_URL }).catch((err) =>
    setFooterStatus(`打开皮肤仓库失败：${err}`, "error"),
  );
});

btnImportSkinZipEl?.addEventListener("click", async () => {
  btnImportSkinZipEl.disabled = true;
  setSkinInstallFeedback("正在导入皮肤压缩包...");
  try {
    const summary = await invoke("import_skin_zip", { path: null, activate: true });
    if (!summary) {
      setSkinInstallFeedback("");
      return;
    }
    const modeTag = summary.has_rig ? "骨骼桌宠" : summary.idle_mode === "pet" ? "桌宠皮肤" : "主题皮肤";
    setSkinInstallFeedback(`已安装并启用${modeTag}「${summary.name}」`, "ok");
    setFooterStatus(`已安装并启用皮肤：${summary.name}`, "ok");
    const active = await invoke("get_active_skin");
    applySkinPayload(active);
    if (savedConfig) savedConfig.ui.active_skin = active?.manifest?.id || summary.id;
    await refreshSkins();
  } catch (err) {
    setSkinInstallFeedback(`导入失败：${err}`, "error");
    setFooterStatus(`导入皮肤包失败：${err}`, "error");
  } finally {
    btnImportSkinZipEl.disabled = false;
  }
});

btnInstallSkinUrlEl?.addEventListener("click", async () => {
  const url = String(skinUrlInputEl?.value || "").trim();
  if (!url) {
    setSkinInstallFeedback("请先粘贴 .zip 皮肤包下载链接", "error");
    skinUrlInputEl?.focus();
    return;
  }
  btnInstallSkinUrlEl.disabled = true;
  setSkinInstallFeedback("正在从远程链接下载并校验皮肤包...");
  try {
    const summary = await invoke("install_skin_from_url", { url, activate: true });
    const modeTag = summary.has_rig ? "骨骼桌宠" : summary.idle_mode === "pet" ? "桌宠皮肤" : "主题皮肤";
    if (skinUrlInputEl) skinUrlInputEl.value = "";
    setSkinInstallFeedback(`已下载并启用${modeTag}「${summary.name}」`, "ok");
    setFooterStatus(`已安装并启用皮肤：${summary.name}`, "ok");
    const active = await invoke("get_active_skin");
    applySkinPayload(active);
    if (savedConfig) savedConfig.ui.active_skin = active?.manifest?.id || summary.id;
    await refreshSkins();
  } catch (err) {
    setSkinInstallFeedback(`下载安装失败：${err}`, "error");
    setFooterStatus(`远程安装皮肤失败：${err}`, "error");
  } finally {
    btnInstallSkinUrlEl.disabled = false;
  }
});

// 打开数据目录
function handleOpenDataDir() {
  invoke("open_data_dir").catch((err) => setFooterStatus(String(err), "error"));
}
document.getElementById("btn-sidebar-data-dir").addEventListener("click", handleOpenDataDir);
document.getElementById("btn-open-data-dir").addEventListener("click", handleOpenDataDir);

// 任务管理 & 手动新建任务
async function refreshTasks() {
  try {
    const tasks = await invoke("list_tasks");
    const grouped = groupDualTasks(tasks, { onlyActive: true });
    tasksTotalLabelEl.textContent = `全部任务 (${tasks.length})`;
    taskListEl.innerHTML = "";

    if (grouped.length === 0) {
      const li = document.createElement("li");
      li.className = "field-hint";
      li.textContent = "暂无任务，可通过胶囊自然语言或上方「展开表单」手动创建。";
      taskListEl.appendChild(li);
      return;
    }

    for (const grp of grouped) {
      const task = grp.primary;
      const companion = grp.companion;
      const isPending = task.status === "pending_confirm";
      const isWatch = task.schedule?.type === "watch";
      const confirmLabel = isWatch ? "盯一下" : "设提醒";

      const li = document.createElement("li");
      li.className = isPending
        ? "task-manage-item is-pending"
        : task.enabled
          ? "task-manage-item"
          : "task-manage-item is-disabled";

      const topRow = document.createElement("div");
      topRow.className = "task-manage-top";

      const info = document.createElement("div");
      info.className = "task-manage-info";

      const title = document.createElement("div");
      title.className = "task-manage-title";
      title.textContent = companion ? stripLeadSuffix(task.title) : task.title;

      const meta = document.createElement("div");
      meta.className = "task-manage-meta";
      const holTag =
        task.schedule?.type === "cron" && holidayModeLabel(task.schedule?.holiday_mode)
          ? ` (${holidayModeLabel(task.schedule.holiday_mode)})`
          : "";
      const sched = isWatch
        ? `条件监听 每${task.schedule?.check_interval_hours || 12}h`
        : task.schedule?.type === "interval"
          ? formatIntervalLabel(task.schedule)
          : task.schedule?.type === "cron"
            ? `Cron ${task.schedule.expr}${holTag}`
            : companion
              ? `双提醒（提前 ${formatLocalHm(task.schedule?.run_at)} + 准点 ${formatLocalHm(companion.schedule?.run_at)}）`
              : `单次 ${formatLocalTime(task.schedule?.run_at)}`;
      const prioStr = priorityDisplayLabel(task.priority);
      const prioPart = prioStr ? ` [${prioStr}]` : "";
      const statusLabels = {
        triggered: "已达标触发",
        expired: "已过期",
        dismissed: "已忽略",
      };
      let nextStr;
      if (isPending) {
        nextStr = task.needs_time_clarification
          ? "待澄清模糊时间"
          : `待确认建议（点击「${confirmLabel}」启用）`;
      } else if (task.status && task.status !== "active") {
        nextStr = statusLabels[task.status] || task.status;
      } else if (task.enabled) {
        nextStr = `下次 ${formatLocalTime(task.state?.snooze_until || task.state?.next_run_at)}`;
      } else {
        nextStr = "已停用";
      }
      meta.textContent = `${sched}${prioPart} · ${nextStr}`;

      info.append(title, meta);
      if (companion) {
        const pills = document.createElement("div");
        pills.className = "dual-time-pills";
        const p1 = document.createElement("span");
        p1.className = "dual-pill";
        p1.textContent = `提前 ${formatLocalHm(task.schedule?.run_at)}`;
        const p2 = document.createElement("span");
        p2.className = "dual-pill";
        p2.textContent = `准点 ${formatLocalHm(companion.schedule?.run_at)}`;
        pills.append(p1, p2);
        info.appendChild(pills);
      }

      const ops = document.createElement("div");
      ops.className = "task-manage-ops";

      const openActUrl = (task.actions || []).find(
        (a) => a.type === "open" && /^https?:\/\//i.test(String(a.target || "")),
      )?.target;
      const provDrawer = buildSettingsProvenanceDrawer(
        task.provenance,
        task.suggest_reason,
        task.source,
        task.condition?.target || openActUrl,
        { onOpenUrl: openProvenanceUrlSafe },
      );
      const provBtn = document.createElement("button");
      provBtn.type = "button";
      provBtn.className = "btn-ghost";
      provBtn.textContent = "溯源";
      provBtn.addEventListener("click", () => {
        provDrawer.hidden = !provDrawer.hidden;
        provBtn.textContent = provDrawer.hidden ? "溯源" : "收起";
      });

      const editBtn = document.createElement("button");
      editBtn.type = "button";
      editBtn.className = "btn-ghost";
      editBtn.textContent = "修改";
      editBtn.addEventListener("click", () => beginEditTaskInSettings(task));

      const delBtn = document.createElement("button");
      delBtn.type = "button";
      delBtn.className = "btn-danger-mini";
      delBtn.textContent = "删除";
      delBtn.addEventListener("click", async () => {
        try {
          await invoke("delete_task", { id: task.id });
          await refreshTasks();
          setFooterStatus(`已删除「${title.textContent}」`, "info");
        } catch (err) {
          setFooterStatus(String(err), "error");
        }
      });

      if (isPending) {
        const confirmBtn = document.createElement("button");
        confirmBtn.type = "button";
        confirmBtn.className = "btn-secondary btn-compact";
        confirmBtn.textContent = confirmLabel;
        confirmBtn.addEventListener("click", async () => {
          try {
            await invoke("confirm_suggestion", { id: task.id, patched: null });
            await refreshTasks();
            setFooterStatus(`已启用「${task.title}」`, "ok");
          } catch (err) {
            setFooterStatus(String(err), "error");
          }
        });

        const dismissBtn = document.createElement("button");
        dismissBtn.type = "button";
        dismissBtn.className = "btn-ghost";
        dismissBtn.textContent = "算了";
        dismissBtn.addEventListener("click", async () => {
          try {
            await invoke("dismiss_suggestion", { id: task.id });
            await refreshTasks();
            setFooterStatus(`已忽略建议「${task.title}」`, "info");
          } catch (err) {
            setFooterStatus(String(err), "error");
          }
        });

        ops.append(confirmBtn, provBtn, editBtn, dismissBtn, delBtn);
      } else {
        const toggleBtn = document.createElement("button");
        toggleBtn.type = "button";
        toggleBtn.className = "btn-ghost";
        toggleBtn.textContent = task.enabled ? "暂停" : "恢复";
        toggleBtn.addEventListener("click", async () => {
          try {
            await invoke("toggle_task", { id: task.id, enabled: !task.enabled });
            await refreshTasks();
            setFooterStatus(`已${task.enabled ? "暂停" : "恢复"}「${title.textContent}」`, "ok");
          } catch (err) {
            setFooterStatus(String(err), "error");
          }
        });

        ops.append(provBtn, editBtn);
        if (
          task.enabled &&
          (task.schedule?.type === "cron" || task.schedule?.type === "interval")
        ) {
          const skipBtn = document.createElement("button");
          skipBtn.type = "button";
          skipBtn.className = "btn-ghost";
          skipBtn.textContent = "跳过本次";
          skipBtn.addEventListener("click", async () => {
            try {
              const saved = await invoke("skip_task_occurrence", { id: task.id });
              await refreshTasks();
              const nextStr = saved.state?.next_run_at
                ? formatLocalTime(saved.state.next_run_at)
                : "下一周期";
              setFooterStatus(`已跳过本次「${title.textContent}」，下次：${nextStr}`, "ok");
            } catch (err) {
              setFooterStatus(String(err), "error");
            }
          });
          ops.append(skipBtn);
        }
        ops.append(toggleBtn, delBtn);
      }

      topRow.append(info, ops);
      li.append(topRow, provDrawer);
      taskListEl.appendChild(li);
    }
  } catch (err) {
    setFooterStatus(`加载任务失败：${err}`, "error");
  }
}

// ===== 日历与日程工作台（委托 src/settings/calendar.js） =====
calCtrl = createCalendarController({
  elements: {
    calMonthLabelEl,
    calGridEl,
    calFilterTypeEl,
    calSelectedDateLabelEl,
    calDayCountEl,
    calDayListEl,
    calQuickAddFormEl,
    calAddTitleEl,
    calAddTimeEl,
    calAddNotifyEl,
    calAddFeedbackEl,
    btnCalPrevEl,
    btnCalNextEl,
    btnCalTodayEl,
    btnCalImportIcsEl,
    btnCalExportIcsEl,
  },
  invoke,
  setFooterStatus,
  onTasksMutated: () => refreshTasks(),
  onEditTaskInSystem: (found) => {
    activateTab("system");
    beginEditTaskInSettings(found);
  },
  openProvenanceUrl: openProvenanceUrlSafe,
});

document.getElementById("btn-refresh-tasks").addEventListener("click", refreshTasks);

const btnToggleNewTaskEl = document.getElementById("btn-toggle-new-task");
const newTaskTypeEl = document.getElementById("new-task-type");
const newTaskPriorityEl = document.getElementById("new-task-priority");
const newTaskRunAtEl = document.getElementById("new-task-run-at");
const wrapHolidayModeEl = document.getElementById("wrap-holiday-mode");
const newTaskHolidayModeEl = document.getElementById("new-task-holiday-mode");
const wrapIntervalCfgEl = document.getElementById("wrap-interval-cfg");
const wrapIntervalAfkEl = document.getElementById("wrap-interval-afk");
const newTaskIntervalMinsEl = document.getElementById("new-task-interval-mins");
const newTaskIntervalStartEl = document.getElementById("new-task-interval-start");
const newTaskIntervalEndEl = document.getElementById("new-task-interval-end");
const newTaskIntervalAfkEl = document.getElementById("new-task-interval-afk");

function syncSettingsTaskTypeVisibility(schedType) {
  const isCron = schedType === "cron";
  const isInterval = schedType === "interval";
  document.getElementById("wrap-once-at").hidden = isCron || isInterval;
  document.getElementById("wrap-cron-expr").hidden = !isCron;
  if (wrapHolidayModeEl) wrapHolidayModeEl.hidden = !isCron;
  if (wrapIntervalCfgEl) wrapIntervalCfgEl.hidden = !isInterval;
  if (wrapIntervalAfkEl) wrapIntervalAfkEl.hidden = !isInterval;
}

function resetTaskFormToCreateMode() {
  editingTaskOrigin = null;
  taskFormTitleEl.textContent = "新建本地任务（无需大模型）";
  btnSubmitNewTaskEl.textContent = "创建并启用任务";
  btnCancelEditTaskEl.hidden = true;
  newTaskFormEl.reset();
  newTaskTypeEl.value = "once";
  if (newTaskPriorityEl) newTaskPriorityEl.value = "";
  syncSettingsTaskTypeVisibility("once");
  if (newTaskHolidayModeEl) newTaskHolidayModeEl.value = "none";
  if (newTaskIntervalMinsEl) newTaskIntervalMinsEl.value = "60";
  if (newTaskIntervalStartEl) newTaskIntervalStartEl.value = "";
  if (newTaskIntervalEndEl) newTaskIntervalEndEl.value = "";
  if (newTaskIntervalAfkEl) newTaskIntervalAfkEl.checked = false;
  newTaskRunAtEl.value = defaultLocalDatetimeValue(10);
}

function beginEditTaskInSettings(task) {
  editingTaskOrigin = structuredClone(task);
  taskFormTitleEl.textContent = `修改任务：${task.title}`;
  btnSubmitNewTaskEl.textContent = "保存修改";
  btnCancelEditTaskEl.hidden = false;
  newTaskFormEl.hidden = false;
  btnToggleNewTaskEl.textContent = "收起表单";
  newTaskFeedbackEl.textContent = "";

  document.getElementById("new-task-title").value = task.title || "";
  const st = task.schedule?.type === "cron" || task.schedule?.type === "interval" ? task.schedule.type : "once";
  newTaskTypeEl.value = st;
  if (newTaskPriorityEl) newTaskPriorityEl.value = task.priority || "";
  syncSettingsTaskTypeVisibility(st);
  if (newTaskHolidayModeEl) newTaskHolidayModeEl.value = task.schedule?.holiday_mode || "none";
  if (newTaskIntervalMinsEl) newTaskIntervalMinsEl.value = String(task.schedule?.interval_minutes || 60);
  if (newTaskIntervalStartEl) newTaskIntervalStartEl.value = task.schedule?.active_start_hhmm || "";
  if (newTaskIntervalEndEl) newTaskIntervalEndEl.value = task.schedule?.active_end_hhmm || "";
  if (newTaskIntervalAfkEl) newTaskIntervalAfkEl.checked = Boolean(task.schedule?.skip_when_afk);
  newTaskRunAtEl.value = toDatetimeLocalValue(task.schedule?.run_at) || defaultLocalDatetimeValue(10);
  document.getElementById("new-task-cron").value = task.schedule?.expr || "0 9 * * *";
  document.getElementById("new-task-missed").value = task.schedule?.missed_policy || "skip";

  const notifyAct = (task.actions || []).find((a) => a.type === "notify");
  const openAct = (task.actions || []).find((a) => a.type === "open");
  const launchAct = (task.actions || []).find((a) => a.type === "launch");
  document.getElementById("new-task-notify").value = notifyAct?.message || "";
  document.getElementById("new-task-open").value = openAct?.target || "";
  document.getElementById("new-task-launch").value = launchAct?.target || "";
  document.getElementById("new-task-args").value = Array.isArray(launchAct?.args) ? launchAct.args.join(" ") : "";

  document.getElementById("new-task-title").focus();
}

btnCancelEditTaskEl.addEventListener("click", resetTaskFormToCreateMode);

btnToggleNewTaskEl.addEventListener("click", () => {
  const nextHidden = !newTaskFormEl.hidden;
  newTaskFormEl.hidden = nextHidden;
  btnToggleNewTaskEl.textContent = nextHidden ? "展开表单" : "收起表单";
  if (nextHidden) {
    resetTaskFormToCreateMode();
  } else if (!newTaskRunAtEl.value) {
    newTaskRunAtEl.value = defaultLocalDatetimeValue(10);
  }
});

newTaskTypeEl.addEventListener("change", () => {
  syncSettingsTaskTypeVisibility(newTaskTypeEl.value);
});

newTaskFormEl.addEventListener("submit", async (e) => {
  e.preventDefault();
  newTaskFeedbackEl.textContent = "";

  const title = document.getElementById("new-task-title").value.trim();
  const schedType = newTaskTypeEl.value;
  const missedPolicy = document.getElementById("new-task-missed").value;
  const notifyMsg = document.getElementById("new-task-notify").value.trim();
  const openTarget = document.getElementById("new-task-open").value.trim();
  const launchTarget = document.getElementById("new-task-launch").value.trim();
  const launchArgsRaw = document.getElementById("new-task-args").value.trim();

  const actions = [];
  if (notifyMsg) {
    actions.push({ type: "notify", message: notifyMsg, sound: true });
  }
  if (openTarget) {
    actions.push({ type: "open", target: openTarget });
  }
  if (launchTarget) {
    const args = launchArgsRaw ? launchArgsRaw.split(/\s+/).filter(Boolean) : [];
    actions.push({ type: "launch", target: launchTarget, args, cwd: null, detached: true });
  }

  if (actions.length === 0) {
    newTaskFeedbackEl.textContent = "请至少填写一种动作（提醒、打开或拉起命令）";
    newTaskFeedbackEl.dataset.tone = "error";
    return;
  }

  let schedule;
  if (schedType === "cron") {
    const expr = document.getElementById("new-task-cron").value.trim();
    schedule = {
      type: "cron",
      expr,
      run_at: null,
      timezone: "local",
      missed_policy: missedPolicy,
      holiday_mode: newTaskHolidayModeEl?.value || "none",
      monthly_last_day: Boolean(editingTaskOrigin?.schedule?.monthly_last_day),
    };
  } else if (schedType === "interval") {
    const mins = Math.min(
      43200,
      Math.max(1, Math.round(Number(newTaskIntervalMinsEl?.value) || 60)),
    );
    schedule = {
      type: "interval",
      expr: editingTaskOrigin?.schedule?.expr || null,
      run_at: editingTaskOrigin?.schedule?.run_at || null,
      timezone: "local",
      missed_policy: missedPolicy,
      holiday_mode: editingTaskOrigin?.schedule?.holiday_mode || "none",
      interval_minutes: mins,
      active_start_hhmm: newTaskIntervalStartEl?.value?.trim() || null,
      active_end_hhmm: newTaskIntervalEndEl?.value?.trim() || null,
      skip_when_afk: Boolean(newTaskIntervalAfkEl?.checked),
    };
  } else {
    const rawDt = newTaskRunAtEl.value;
    if (!rawDt) {
      newTaskFeedbackEl.textContent = "请选择单次触发时间";
      newTaskFeedbackEl.dataset.tone = "error";
      return;
    }
    const parsedDate = new Date(rawDt);
    if (Number.isNaN(parsedDate.getTime())) {
      newTaskFeedbackEl.textContent = "时间格式无效";
      newTaskFeedbackEl.dataset.tone = "error";
      return;
    }
    schedule = {
      type: "once",
      expr: null,
      run_at: formatLocalIsoWithOffset(parsedDate),
      timezone: "local",
      missed_policy: missedPolicy,
    };
  }

  const priorityVal = newTaskPriorityEl?.value || "";
  const isEditing = Boolean(editingTaskOrigin);
  const wasPending = isEditing && editingTaskOrigin.status === "pending_confirm";
  const taskPayload = isEditing
    ? {
        ...editingTaskOrigin,
        title,
        priority: priorityVal || null,
        enabled: true,
        status: wasPending ? "active" : editingTaskOrigin.status || "active",
        schedule,
        actions,
        state: {
          ...(editingTaskOrigin.state || {}),
          paused: false,
          snooze_until: null,
        },
      }
    : {
        id: "",
        title,
        priority: priorityVal || null,
        enabled: true,
        schedule,
        actions,
        state: {
          created_at: null,
          last_run_at: null,
          next_run_at: null,
          snooze_until: null,
          paused: false,
        },
      };

  try {
    const saved = wasPending
      ? await invoke("confirm_suggestion", { id: editingTaskOrigin.id, patched: taskPayload })
      : await invoke("save_task", { task: taskPayload });
    resetTaskFormToCreateMode();
    newTaskFeedbackEl.textContent = `${isEditing ? "已修改" : "已创建"}「${saved.title}」`;
    newTaskFeedbackEl.dataset.tone = "ok";
    await refreshTasks();
  } catch (err) {
    newTaskFeedbackEl.textContent = String(err);
    newTaskFeedbackEl.dataset.tone = "error";
  }
});

function syncAutoConfirmSubControls() {
  const masterOn = Boolean(autoConfirmRemindersEl?.checked);
  if (autoConfirmSourcesGroupEl) {
    autoConfirmSourcesGroupEl.classList.toggle("is-disabled", !masterOn);
  }
  for (const subEl of [
    autoConfirmScreenEl,
    autoConfirmClipboardEl,
    autoConfirmBrowserEl,
    autoConfirmHarnessEl,
  ]) {
    if (subEl) {
      subEl.disabled = !masterOn;
    }
  }
}

// ===== 自定义缓存文件夹与历史记录管理 =====
const HISTORY_KIND_LABELS = {
  task_exec: "任务执行",
  task_created: "创建任务",
  task_updated: "修改任务",
  task_paused: "暂停任务",
  task_resumed: "恢复任务",
  task_deleted: "删除任务",
  suggest_created: "轻建议",
  suggest_auto_activated: "自动设提醒",
  suggest_dismissed: "忽略建议",
  source_muted: "静默来源",
  category_disabled: "关闭场景",
  watch_confirmed: "启用监控",
  watch_triggered: "条件达标触发",
  task_snoozed: "延后提醒",
  task_missed: "休眠错过",
  task_deferred: "防打扰延后",
  task_open: "直达打开",
  companion_cancelled: "取消伴生提醒",
  focus_completed: "番茄专注",
  ics_imported: "日历导入",
  task_archived: "历史归档",
  backup_exported: "全量备份",
  backup_restored: "恢复备份",
  webhook_error: "手机推送异常",
  onboarding_completed: "完成首次引导",
  diagnostic_exported: "导出诊断报告",
  countdown: "倒计时完成",
};

async function refreshStorageAndHistory() {
  try {
    const [info, history, focus] = await Promise.all([
      invoke("get_storage_info"),
      invoke("list_history", { limit: 100 }),
      invoke("get_focus_stats").catch(() => ({
        today_pomodoros: 0,
        today_focus_minutes: 0,
        total_focus_sessions: 0,
      })),
    ]);

    const syncModeLabel = savedConfig?.system?.sync_tasks_in_storage_dir
      ? "已开启任务随目录同步（tasks.json 与网盘夹自动双端热加载）"
      : "未开启任务同步（默认独立存放在本地应用目录）";

    storageSummaryBoxEl.innerHTML = [
      `<div><b>当前生效根目录：</b>${escapeHtml(info.effective_root)}</div>`,
      `<div><b>任务多端同步：</b>${escapeHtml(syncModeLabel)}</div>`,
      `<div><b>编译缓存目录：</b>${escapeHtml(info.cache_dir)}（${info.cache_entries} 条缓存）</div>`,
      `<div><b>历史记录目录：</b>${escapeHtml(info.history_dir)}（${info.history_count} 条记录）</div>`,
      `<div><b>番茄专注统计：</b>今日 ${focus.today_pomodoros ?? 0} 个番茄（${focus.today_focus_minutes ?? 0} 分钟） · 累计 ${focus.total_focus_sessions ?? 0} 次专注</div>`,
    ].join("");

    historyTotalLabelEl.textContent = `执行与操作历史 (${history.length})`;
    historyListEl.innerHTML = "";

    if (history.length === 0) {
      const li = document.createElement("li");
      li.className = "field-hint";
      li.textContent = "暂无历史记录，任务执行、修改或倒计时完成后会自动记录在这里。";
      historyListEl.appendChild(li);
      return;
    }

    for (const item of history) {
      const li = document.createElement("li");
      li.className = item.ok ? "history-item" : "history-item is-error";

      const row = document.createElement("div");
      row.className = "history-row";

      const wrap = document.createElement("div");
      wrap.className = "history-title-wrap";

      const badge = document.createElement("span");
      badge.className = "history-badge";
      badge.textContent = HISTORY_KIND_LABELS[item.kind] || item.kind;

      const title = document.createElement("span");
      title.className = "history-title";
      title.textContent = item.title;

      wrap.append(badge, title);

      const timeEl = document.createElement("span");
      timeEl.className = "history-time";
      timeEl.textContent = formatLocalTime(item.timestamp);

      row.append(wrap, timeEl);

      const detail = document.createElement("div");
      detail.className = "history-detail";
      detail.textContent = item.detail || "";

      li.append(row, detail);
      historyListEl.appendChild(li);
    }
  } catch (err) {
    setFooterStatus(`读取缓存与历史失败：${err}`, "error");
  }
}

document.getElementById("btn-pick-storage-dir").addEventListener("click", async () => {
  try {
    const picked = await invoke("pick_storage_dir");
    if (picked) {
      storageDirEl.value = picked;
      markDirty();
      setFooterStatus("已选择新文件夹，请点击右下角「保存设置」生效并迁移数据", "warn");
    }
  } catch (err) {
    setFooterStatus(String(err), "error");
  }
});

document.getElementById("btn-reset-storage-dir").addEventListener("click", () => {
  if (storageDirEl.value.trim() !== "") {
    storageDirEl.value = "";
    markDirty();
    setFooterStatus("已重置为默认目录，保存后生效", "warn");
  }
});

document.getElementById("btn-open-storage-dir").addEventListener("click", () => {
  invoke("open_storage_dir").catch((err) => setFooterStatus(String(err), "error"));
});

document.getElementById("btn-clear-cache").addEventListener("click", async () => {
  try {
    await invoke("clear_parse_cache");
    await refreshStorageAndHistory();
    setFooterStatus("已清空持久化编译缓存", "ok");
  } catch (err) {
    setFooterStatus(String(err), "error");
  }
});

document.getElementById("btn-clear-history").addEventListener("click", async () => {
  try {
    await invoke("clear_history");
    await refreshStorageAndHistory();
    setFooterStatus("已清空历史记录", "ok");
  } catch (err) {
    setFooterStatus(String(err), "error");
  }
});

document.getElementById("btn-refresh-history").addEventListener("click", refreshStorageAndHistory);

btnExportBackupEl?.addEventListener("click", async () => {
  if (backupFeedbackEl) {
    backupFeedbackEl.textContent = "正在生成全量快照备份...";
    backupFeedbackEl.dataset.tone = "info";
  }
  btnExportBackupEl.disabled = true;
  try {
    const incSecrets = Boolean(backupIncludeSecretsEl?.checked);
    const outPath = await invoke("export_full_backup", {
      path: null,
      includeSecrets: incSecrets,
    });
    if (!outPath) {
      if (backupFeedbackEl) backupFeedbackEl.textContent = "";
      return;
    }
    const msg = `备份已导出：${outPath}${incSecrets ? "（包含密钥，请妥善保管）" : "（已自动脱敏密钥）"}`;
    if (backupFeedbackEl) {
      backupFeedbackEl.textContent = msg;
      backupFeedbackEl.dataset.tone = "ok";
    }
    setFooterStatus(msg, "ok");
    await refreshStorageAndHistory();
  } catch (err) {
    const errText = `导出备份失败：${err}`;
    if (backupFeedbackEl) {
      backupFeedbackEl.textContent = errText;
      backupFeedbackEl.dataset.tone = "error";
    }
    setFooterStatus(errText, "error");
  } finally {
    btnExportBackupEl.disabled = false;
  }
});

btnImportBackupEl?.addEventListener("click", async () => {
  if (backupFeedbackEl) {
    backupFeedbackEl.textContent = "等待选择备份文件...";
    backupFeedbackEl.dataset.tone = "info";
  }
  btnImportBackupEl.disabled = true;
  try {
    const mergeTasks = backupMergeTasksEl ? Boolean(backupMergeTasksEl.checked) : true;
    const res = await invoke("import_full_backup", {
      path: null,
      jsonContent: null,
      mergeTasks,
      keepCurrentSecrets: true,
    });
    if (!res) {
      if (backupFeedbackEl) backupFeedbackEl.textContent = "";
      return;
    }
    const latestCfg = await invoke("get_config");
    populateForm(latestCfg);
    await Promise.all([refreshTasks(), refreshStorageAndHistory()]);
    const secretNote = res.preserved_local_secrets ? " · 已保留本机密钥" : "";
    const msg = `恢复成功：导入 ${res.restored_tasks} 条任务、${res.restored_history} 条历史${secretNote}`;
    if (backupFeedbackEl) {
      backupFeedbackEl.textContent = msg;
      backupFeedbackEl.dataset.tone = "ok";
    }
    setFooterStatus(msg, "ok");
  } catch (err) {
    const errText = `恢复备份失败：${err}`;
    if (backupFeedbackEl) {
      backupFeedbackEl.textContent = errText;
      backupFeedbackEl.dataset.tone = "error";
    }
    setFooterStatus(errText, "error");
  } finally {
    btnImportBackupEl.disabled = false;
  }
});

function renderCompanionExtStatus(extStatus) {
  cachedCompanionExtStatus = extStatus || null;
  if (!companionExtBadgeEl || !companionExtStatusEl || !extStatus) return;

  const browsers = Array.isArray(extStatus.browsers) ? extStatus.browsers : [];
  const loadedBrowsers = browsers.filter((b) => b.extension_loaded).map((b) => b.name);

  if (extStatus.connected) {
    companionExtBadgeEl.className = "companion-ext-badge is-online";
    companionExtBadgeEl.textContent = "已在线连接";
  } else if (loadedBrowsers.length > 0) {
    companionExtBadgeEl.className = "companion-ext-badge is-loaded";
    companionExtBadgeEl.textContent = "已安装待唤醒";
  } else {
    companionExtBadgeEl.className = "companion-ext-badge is-idle";
    companionExtBadgeEl.textContent = "未连接";
  }

  const parts = [];
  if (extStatus.connected) {
    const secs = extStatus.last_seen_secs_ago ?? 0;
    parts.push(`扩展心跳活跃（${secs} 秒前）`);
  } else if (loadedBrowsers.length > 0) {
    parts.push(`检测到已在 ${loadedBrowsers.join(" / ")} 加载，浏览任意 http(s) 网页后自动连线`);
  } else if (browsers.length > 0) {
    parts.push(`检测到 ${browsers.map((b) => b.name).join("、")}，点击一键安装即可引导拖放加载`);
  } else {
    parts.push("未自动探测到 Chrome/Edge 安装路径，可复制路径在浏览器扩展页手动加载");
  }
  parts.push(`释放目录（已自动同步端口与密钥）：${extStatus.extracted_dir}`);
  companionExtStatusEl.textContent = parts.join(" · ");

  if (btnInstallExtPrimaryEl) {
    const first = browsers[0];
    btnInstallExtPrimaryEl.textContent = first
      ? `一键安装到 ${first.name.replace("Google ", "").replace("Microsoft ", "")}`
      : "一键安装伴侣扩展";
    btnInstallExtPrimaryEl.dataset.browserId = first ? first.id : "";
  }
  if (btnInstallExtSecondaryEl) {
    const second = browsers[1];
    if (second) {
      btnInstallExtSecondaryEl.hidden = false;
      btnInstallExtSecondaryEl.textContent = `安装到 ${second.name.replace("Google ", "").replace("Microsoft ", "")}`;
      btnInstallExtSecondaryEl.dataset.browserId = second.id;
    } else {
      btnInstallExtSecondaryEl.hidden = true;
      btnInstallExtSecondaryEl.dataset.browserId = "";
    }
  }
}

async function handleLaunchCompanionInstall(browserId) {
  try {
    const res = await invoke("install_companion_extension", {
      browserId: browserId || null,
      dryRun: false,
    });
    let copied = Boolean(res.clipboard_copied);
    if (res.extracted_dir && navigator.clipboard?.writeText) {
      await navigator.clipboard
        .writeText(res.extracted_dir)
        .then(() => {
          copied = true;
        })
        .catch(() => {});
    }
    if (companionExtGuideEl) {
      companionExtGuideEl.textContent =
        `${res.guidance}\n` +
        `扩展目录${copied ? "（已复制到剪贴板）" : ""}：${res.extracted_dir}\n` +
        "说明：受 Windows Chrome/Edge 安全策略限制，未上架官方商店的本地扩展需您在扩展管理页打开开发者模式后拖放确认一次。";
      companionExtGuideEl.hidden = false;
    }
    setFooterStatus(
      res.opened_browser
        ? `已打开 ${res.browser_name || "浏览器"} 扩展页与扩展目录，请开启「开发者模式」后直接拖入文件夹`
        : "已打开伴侣扩展目录并复制路径，请在浏览器扩展管理页加载该文件夹",
      "ok"
    );
    const latest = await invoke("get_companion_extension_status").catch(() => null);
    if (latest) renderCompanionExtStatus(latest);
  } catch (err) {
    setFooterStatus(`启动伴侣扩展安装失败：${err}`, "error");
  }
}

btnInstallExtPrimaryEl?.addEventListener("click", () => {
  handleLaunchCompanionInstall(btnInstallExtPrimaryEl.dataset.browserId || null);
});
btnInstallExtSecondaryEl?.addEventListener("click", () => {
  handleLaunchCompanionInstall(btnInstallExtSecondaryEl.dataset.browserId || null);
});
btnCopyExtPathEl?.addEventListener("click", async () => {
  const status =
    cachedCompanionExtStatus ||
    (await invoke("get_companion_extension_status").catch(() => null));
  const dir = status?.extracted_dir || "";
  if (!dir) {
    setFooterStatus("尚未获取扩展目录路径", "error");
    return;
  }
  try {
    if (navigator.clipboard?.writeText) {
      await navigator.clipboard.writeText(dir);
    }
    setFooterStatus(`已复制扩展目录路径：${dir}`, "ok");
  } catch (err) {
    setFooterStatus(`复制路径失败，请手动复制：${dir}（${err}）`, "warn");
  }
});
btnOpenExtDirEl?.addEventListener("click", async () => {
  try {
    const dir = await invoke("open_companion_extension_dir");
    setFooterStatus(`已打开并高亮选中扩展目录：${dir}`, "ok");
  } catch (err) {
    setFooterStatus(`打开扩展目录失败：${err}`, "error");
  }
});
btnRefreshExtStatusEl?.addEventListener("click", async () => {
  await refreshV2Status();
  setFooterStatus("已刷新伴侣扩展安装与连接状态", "ok");
});

function renderFatigueSourceChips(mutedList, downgradedList) {
  if (!v2FatigueSourceChipsEl) return;
  v2FatigueSourceChipsEl.innerHTML = "";
  const items = [
    ...mutedList.map((bucket) => ({ bucket, kind: "已静默" })),
    ...downgradedList.map((bucket) => ({ bucket, kind: "降级观察" })),
  ];
  v2FatigueSourceChipsEl.hidden = items.length === 0;
  for (const { bucket, kind } of items) {
    const chip = document.createElement("button");
    chip.type = "button";
    chip.className = "btn-chip";
    chip.textContent = `${kind}：${bucket} ×`;
    chip.title = `点击解除「${bucket}」的${kind}限制`;
    chip.addEventListener("click", async () => {
      try {
        await invoke("unmute_source", { sourceBucket: bucket });
        await refreshV2Status();
        setFooterStatus(`已解除「${bucket}」来源限制`, "ok");
      } catch (err) {
        setFooterStatus(`解除来源限制失败：${err}`, "error");
      }
    });
    v2FatigueSourceChipsEl.appendChild(chip);
  }
}

async function refreshV2Status() {
  try {
    const [ingest, fatigue, ocr, extStatus] = await Promise.all([
      invoke("get_ingest_info"),
      invoke("get_fatigue_status"),
      invoke("get_ocr_status"),
      invoke("get_companion_extension_status").catch(() => null),
    ]);
    if (extStatus) {
      renderCompanionExtStatus(extStatus);
    }
    v2OcrStatusEl.textContent = ocr.hint || (ocr.available ? "Windows OCR 已就绪" : "未检测到 OCR 语言包");
    v2IngestStatusEl.textContent = ingest.enabled
      ? `${ingest.base_url} · 监听中 ${ingest.active_watches} / 待确认 ${ingest.pending_suggestions}`
      : "本地 HTTP 接入已禁用";
    v2HarnessPromptEl.value = ingest.harness_prompt || "";

    const mutedList = Array.isArray(fatigue.muted_sources) ? fatigue.muted_sources : [];
    const downgradedList = Array.isArray(fatigue.downgraded_sources)
      ? fatigue.downgraded_sources
      : [];
    const mutedText = mutedList.length ? mutedList.join("、") : "无";
    const downText = downgradedList.length ? ` · 降级观察：${downgradedList.length} 项` : "";
    v2FatigueStatusEl.textContent =
      `今日建议：${fatigue.today_suggestions} / ${fatigue.max_suggestions_per_day} · ` +
      `今日被动 AI：${fatigue.today_passive_llm_calls ?? 0} / ${fatigue.passive_llm_daily_limit ?? 15} 次 · ` +
      `勿扰：${fatigue.dnd_mode ? "已开启" : "关闭"} · 已静默来源：${mutedText}${downText}`;
    renderFatigueSourceChips(mutedList, downgradedList);
  } catch (err) {
    v2FatigueStatusEl.textContent = `读取状态失败：${err}`;
  }
}

btnTestScreenScanEl.addEventListener("click", async () => {
  btnTestScreenScanEl.disabled = true;
  btnTestScreenScanEl.textContent = "识屏中...";
  v2ScreenTestResultEl.textContent = "正在抓取身后应用窗口并执行离线 OCR...";
  v2ScreenTestResultEl.dataset.tone = "info";
  try {
    const res = await invoke("scan_screen_now");
    if (res.suggested) {
      const actionDesc =
        res.status_reason === "auto_activated"
          ? res.extra_count > 0
            ? `已自动设为双提醒「${res.task_title || ""}」+ 准点开始`
            : `已自动设为正式提醒「${res.task_title || ""}」`
          : res.status_reason === "quota_brand_updated"
            ? `已自动设为正式提醒「${res.task_title || ""}」（已同步更新重置时间）`
            : `已生成待确认轻建议「${res.task_title || ""}」`;
      v2ScreenTestResultEl.textContent = `识别到「${res.window_title}」(${res.ocr_chars}字)，${actionDesc}`;
      v2ScreenTestResultEl.dataset.tone = "ok";
    } else if (res.matched_reason) {
      if (res.status_reason === "quota_brand_duplicate") {
        v2ScreenTestResultEl.textContent = `识别到「${res.window_title}」(${res.ocr_chars}字)，同类额度提醒已自动同步在队列中（无需重复创建）`;
        v2ScreenTestResultEl.dataset.tone = "ok";
      } else if (res.status_reason === "duplicate") {
        v2ScreenTestResultEl.textContent = `识别到「${res.window_title}」(${res.ocr_chars}字)，相同提醒已在队列中（跳过重复推送）`;
        v2ScreenTestResultEl.dataset.tone = "info";
      } else {
        v2ScreenTestResultEl.textContent = `识别「${res.window_title}」(${res.ocr_chars}字) 命中(${res.matched_reason})，未推送：${res.status_reason}`;
        v2ScreenTestResultEl.dataset.tone = "warn";
      }
    } else {
      v2ScreenTestResultEl.textContent = `识别「${res.window_title}」(${res.ocr_chars}字)，本地初筛判定无活动/抢购意图（0 Token）`;
      v2ScreenTestResultEl.dataset.tone = "info";
    }
  } catch (err) {
    v2ScreenTestResultEl.textContent = `识屏测试失败：${err}`;
    v2ScreenTestResultEl.dataset.tone = "error";
  } finally {
    btnTestScreenScanEl.disabled = false;
    btnTestScreenScanEl.textContent = "立即测试识别身后窗口";
  }
});

document.getElementById("btn-copy-harness-prompt").addEventListener("click", async () => {
  try {
    await navigator.clipboard.writeText(v2HarnessPromptEl.value || "");
    setFooterStatus("已复制 AI 接入提示词", "ok");
  } catch {
    v2HarnessPromptEl.select();
    document.execCommand("copy");
    setFooterStatus("已复制 AI 接入提示词", "ok");
  }
});

document.getElementById("btn-unmute-all").addEventListener("click", async () => {
  try {
    await invoke("clear_muted_sources");
    await refreshV2Status();
    setFooterStatus("已解除全部自动静默来源", "ok");
  } catch (err) {
    setFooterStatus(`解除静默失败：${err}`, "error");
  }
});

// 屏幕过滤模式切换与进程标签交互
for (const btn of document.querySelectorAll("#screen-filter-mode-segmented .seg-btn")) {
  btn.addEventListener("click", () => {
    setScreenFilterMode(btn.dataset.mode);
    markDirty();
  });
}

function addScreenAppsFromInput() {
  const parts = screenAppAddInputEl.value
    .split(/[,，\s]+/)
    .map((s) => s.trim().toLowerCase())
    .filter(Boolean);
  if (parts.length === 0) return;
  setActiveScreenAppList([...getActiveScreenAppList(), ...parts]);
  screenAppAddInputEl.value = "";
  renderScreenAppsUi();
  markDirty();
}

btnAddScreenAppEl.addEventListener("click", addScreenAppsFromInput);
screenAppAddInputEl.addEventListener("keydown", (e) => {
  if (e.key === "Enter" && !e.isComposing) {
    e.preventDefault();
    addScreenAppsFromInput();
  }
});

btnResetScreenAppsEl.addEventListener("click", () => {
  setActiveScreenAppList(
    selectedScreenFilterMode === "blacklist"
      ? DEFAULT_BLACKLIST_APPS
      : DEFAULT_WHITELIST_APPS,
  );
  renderScreenAppsUi();
  markDirty();
});

btnPickOpenAppsEl.addEventListener("click", async () => {
  const willOpen = openAppsPickerEl.hidden;
  openAppsPickerEl.hidden = !willOpen;
  if (willOpen) {
    await refreshOpenAppsPicker();
  }
});

btnRefreshOpenAppsEl.addEventListener("click", refreshOpenAppsPicker);
btnCloseOpenAppsEl.addEventListener("click", () => {
  openAppsPickerEl.hidden = true;
});

autoConfirmRemindersEl?.addEventListener("change", () => {
  syncAutoConfirmSubControls();
  markDirty();
});

sceneMatrixEl?.addEventListener("click", (e) => {
  const btn = e.target.closest("[data-policy]");
  const row = btn?.closest("[data-scene-key]");
  if (!btn || !row) return;
  const key = row.dataset.sceneKey;
  currentScenePolicies = normalizeScenePolicies({
    ...currentScenePolicies,
    [key]: btn.dataset.policy,
  });
  renderScenePolicies();
  markDirty();
});

btnPresetMinimalEl?.addEventListener("click", () => {
  currentScenePolicies = normalizeScenePolicies(SCENE_PRESETS.minimal);
  renderScenePolicies();
  markDirty();
});

btnPresetBalancedEl?.addEventListener("click", () => {
  currentScenePolicies = normalizeScenePolicies(SCENE_PRESETS.balanced);
  renderScenePolicies();
  markDirty();
});

btnRegenerateIngestTokenEl?.addEventListener("click", () => {
  const buf = new Uint8Array(16);
  crypto.getRandomValues(buf);
  ingestTokenEl.value = Array.from(buf, (b) => b.toString(16).padStart(2, "0")).join("");
  markDirty();
  setFooterStatus("已生成新鉴权 Token（保存设置后自动同步至伴侣扩展）", "info");
});

btnTestWebhookEl?.addEventListener("click", async () => {
  if (!webhookTestResultEl) return;
  const notify = {
    webhook_enabled: Boolean(webhookEnabledEl?.checked),
    webhook_preset: webhookPresetEl?.value || "generic",
    webhook_url: webhookUrlEl?.value?.trim() || "",
    webhook_secret: webhookSecretEl?.value?.trim() || "",
  };
  btnTestWebhookEl.disabled = true;
  btnTestWebhookEl.textContent = "发送中...";
  webhookTestResultEl.textContent = "正在向手机 Webhook 发送测试推送...";
  webhookTestResultEl.dataset.tone = "info";
  try {
    const msg = await invoke("test_webhook_notify", { notify });
    webhookTestResultEl.textContent = msg || "测试推送成功";
    webhookTestResultEl.dataset.tone = "ok";
  } catch (err) {
    webhookTestResultEl.textContent = String(err);
    webhookTestResultEl.dataset.tone = "error";
  } finally {
    btnTestWebhookEl.disabled = false;
    btnTestWebhookEl.textContent = "发送测试推送";
  }
});

// V2 控件脏标记监听
for (const el of [
  autoConfirmScreenEl,
  autoConfirmClipboardEl,
  autoConfirmBrowserEl,
  autoConfirmHarnessEl,
  screenEnabledEl,
  screenPauseFullscreenEl,
  screenCropChatSidebarEl,
  screenDeferToExtensionEl,
  screenDwellEl,
  screenMinIntervalEl,
  screenLeadMinsEl,
  meetingLeadMinsEl,
  onlineMeetingLeadEl,
  quotaRefreshGraceEl,
  eventDualReminderEl,
  passiveLlmCooldownEl,
  passiveLlmLimitEl,
  screenExtraKeywordsEl,
  screenIgnoredTitlesEl,
  screenBlockedSourcesEl,
  ingestEnabledEl,
  ingestPortEl,
  ingestTokenEl,
  clipboardEnabledEl,
  clipboardImageOcrEl,
  clipboardPollEl,
  watchIntervalEl,
  watchTtlEl,
  maxAgentWatchesEl,
  agentWatchIntervalEl,
  agentWatchTtlEl,
  watchThresholdEl,
  ignoredKeywordsEl,
  agentSearchCmdEl,
  dndModeEl,
  suggestHideMsEl,
  dedupHoursEl,
  dailyQuotaEl,
  muteIgnoresEl,
  quietEnabledEl,
  quietStartEl,
  quietEndEl,
  deferFullscreenEl,
  urgentNagEnabledEl,
  urgentNagSecsEl,
  urgentNagMaxEl,
  openActionModeEl,
  webhookEnabledEl,
  webhookOnlyAfkEl,
  webhookPresetEl,
  webhookUrlEl,
  webhookSecretEl,
]) {
  el?.addEventListener("input", markDirty);
  el?.addEventListener("change", markDirty);
}

// 底部保存 / 重置
document.getElementById("btn-save-config").addEventListener("click", saveConfigNow);
document.getElementById("btn-reset-changes").addEventListener("click", () => {
  if (savedConfig) {
    populateForm(savedConfig);
  }
});

let lastDiagSnapshot = null;

async function refreshHotkeyStatus() {
  const statusEl = document.getElementById("hotkey-runtime-status");
  if (!statusEl) return;
  try {
    const info = await invoke("get_hotkey_status");
    if (info?.warning) {
      statusEl.textContent = `⚠ ${info.warning}`;
      statusEl.dataset.tone = "warn";
    } else if (info?.active) {
      statusEl.textContent = `当前全局热键「${info.active}」已正常激活`;
      statusEl.dataset.tone = "ok";
    } else {
      statusEl.textContent = "";
    }
  } catch {
    statusEl.textContent = "";
  }
}

async function refreshAboutDiagnostics() {
  const verEl = document.getElementById("about-version-pill");
  const sumEl = document.getElementById("about-diag-summary");
  if (!sumEl) return;
  try {
    const diag = await invoke("get_app_diagnostics");
    lastDiagSnapshot = diag;
    if (verEl && diag?.version) {
      verEl.textContent = `v${diag.version}`;
    }
    const hkText = diag?.hotkey?.warning
      ? `${diag.hotkey.active || "未激活"}（⚠ ${diag.hotkey.warning}）`
      : `${diag?.hotkey?.active || diag?.hotkey?.configured || "Alt+Shift+Space"}（正常）`;
    const ocrText = diag?.ocr?.available
      ? `就绪 (${diag.ocr.preferred_language || "zh-Hans-CN"})`
      : "未检测到中文 OCR 语言包";
    const extVer = diag?.companion_extension?.version || "0.2.4";
    sumEl.innerHTML = [
      `<div><b>版本与系统：</b>v${escapeHtml(diag?.version || "1.2.2")} · ${escapeHtml(diag?.os || "windows")} (${escapeHtml(diag?.arch || "x64")})</div>`,
      `<div><b>全局热键：</b>${escapeHtml(hkText)}</div>`,
      `<div><b>离线 OCR：</b>${escapeHtml(ocrText)}</div>`,
      `<div><b>任务概况：</b>总计 ${diag?.task_total ?? 0} 条（启用 ${diag?.task_active ?? 0} / 待确认 ${diag?.task_pending ?? 0}）</div>`,
      `<div><b>感知开关：</b>无感识屏 ${diag?.sensors?.screen_enabled ? "开启" : "关闭"} · 剪贴板识图 ${diag?.sensors?.clipboard_enabled ? "开启" : "关闭"} · 开机自启 ${diag?.sensors?.autostart ? "开启" : "关闭"}</div>`,
      `<div><b>伴侣扩展：</b>v${escapeHtml(extVer)} · 数据目录 <code>${escapeHtml(diag?.data_dir || "")}</code></div>`,
    ].join("");
  } catch (err) {
    sumEl.textContent = `读取诊断信息失败：${err}`;
  }
}

document.getElementById("btn-refresh-diagnostics")?.addEventListener("click", refreshAboutDiagnostics);

document.getElementById("btn-export-diagnostics")?.addEventListener("click", async () => {
  const fbEl = document.getElementById("about-diag-feedback");
  if (fbEl) fbEl.textContent = "";
  try {
    const outPath = await invoke("export_diagnostic_report", { path: null });
    if (outPath && fbEl) {
      fbEl.textContent = `已导出脱敏诊断报告：${outPath}`;
      fbEl.dataset.tone = "ok";
    }
    await refreshStorageAndHistory();
  } catch (err) {
    if (fbEl) {
      fbEl.textContent = `导出失败：${err}`;
      fbEl.dataset.tone = "error";
    }
  }
});

document.getElementById("btn-copy-diag-summary")?.addEventListener("click", async () => {
  const fbEl = document.getElementById("about-diag-feedback");
  if (!lastDiagSnapshot) {
    await refreshAboutDiagnostics();
  }
  const text = JSON.stringify(lastDiagSnapshot || {}, null, 2);
  try {
    await navigator.clipboard.writeText(text);
    if (fbEl) {
      fbEl.textContent = "已复制运行环境诊断摘要（不含密钥与任务明细）";
      fbEl.dataset.tone = "ok";
    }
  } catch (err) {
    if (fbEl) {
      fbEl.textContent = `复制失败：${err}`;
      fbEl.dataset.tone = "error";
    }
  }
});

document.getElementById("btn-replay-onboarding")?.addEventListener("click", async () => {
  const fbEl = document.getElementById("about-diag-feedback");
  try {
    await emitEvent("capsule://replay-onboarding", {});
    if (fbEl) {
      fbEl.textContent = "已在主胶囊窗口打开首次上手引导卡片";
      fbEl.dataset.tone = "ok";
    }
  } catch (err) {
    if (fbEl) {
      fbEl.textContent = `唤醒引导失败：${err}`;
      fbEl.dataset.tone = "error";
    }
  }
});

document.getElementById("btn-about-open-ext")?.addEventListener("click", () => {
  activateTab("v2");
  const card = document.getElementById("btn-open-ext-dir");
  if (card) {
    card.scrollIntoView({ behavior: "smooth", block: "center" });
    card.click();
  }
});

async function init() {
  const initialTab = new URLSearchParams(window.location.search).get("tab");
  if (initialTab) {
    activateTab(initialTab);
  }
  try {
    const [cfg, skin] = await Promise.all([
      invoke("get_config"),
      invoke("get_active_skin"),
    ]);
    applySkinPayload(skin);
    populateForm(cfg);
    await Promise.all([refreshParseStats(), refreshHotkeyStatus(), refreshAboutDiagnostics()]);
  } catch (err) {
    setFooterStatus(`初始化设置页面失败：${err}`, "error");
  }

  await listen("capsule://settings-select-tab", (event) => {
    if (event.payload) {
      activateTab(String(event.payload));
    }
  });

  await listen("capsule://config-changed", (event) => {
    if (!isDirty && event.payload) {
      populateForm(event.payload);
    } else if (event.payload) {
      savedConfig = event.payload;
    }
  });

  await listen("capsule://skin-changed", (event) => {
    applySkinPayload(event.payload);
    refreshSkins();
  });

  await listen("capsule://skins-updated", () => {
    refreshSkins();
  });

  await listen("capsule://tasks-updated", () => {
    refreshTasks();
    if (activeTab === "calendar") {
      calCtrl?.refreshCalendarMonth();
    }
    refreshParseStats();
    refreshV2Status();
  });

  await listen("capsule://history-updated", () => {
    refreshStorageAndHistory();
  });

  window.addEventListener("focus", () => {
    refreshParseStats();
  });
}

init();
