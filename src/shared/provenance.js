// 全链路溯源抽屉共享渲染模块

import { formatLocalTime, sourceDisplayLabel } from "./format.js";

/**
 * 将净化后的来源链接压缩为紧凑易读的展示文本（省略协议与前导 www，过长截断，悬停看全址）
 */
export function formatDisplayUrl(rawUrl) {
  const s = String(rawUrl || "").trim();
  if (!s) return "";
  const compact = s.replace(/^https?:\/\/(?:www\.)?/i, "");
  return compact.length > 64 ? `${compact.slice(0, 58)}...` : compact;
}

export function isExecutablePath(raw) {
  return /\.exe$/i.test(String(raw || "").trim());
}

export function formatExeName(raw) {
  const s = String(raw || "").trim();
  const base = s.split(/[\\/]/).pop() || s;
  return base.replace(/\.exe$/i, "") || base;
}

/**
 * 填充胶囊或 Alert 弹窗使用的轻量溯源抽屉
 */
export function fillProvenanceDrawer(drawerEl, taskOrOptions, extra = {}) {
  if (!drawerEl) return false;
  drawerEl.innerHTML = "";

  const isTaskShape =
    taskOrOptions &&
    (Object.prototype.hasOwnProperty.call(taskOrOptions, "actions") ||
      Object.prototype.hasOwnProperty.call(taskOrOptions, "provenance") ||
      Object.prototype.hasOwnProperty.call(taskOrOptions, "source"));
  const prov = (isTaskShape ? taskOrOptions?.provenance : extra.provenance || taskOrOptions) || {};
  const sourceVal = isTaskShape ? taskOrOptions?.source : extra.source;
  const openActUrl = isTaskShape
    ? (taskOrOptions?.actions || []).find(
        (a) => a.type === "open" && /^https?:\/\//i.test(String(a.target || ""))
      )?.target
    : null;
  const openActExe = isTaskShape
    ? (taskOrOptions?.actions || []).find(
        (a) => a.type === "open" && isExecutablePath(a.target)
      )?.target
    : null;
  const condTargetUrl =
    isTaskShape && /^https?:\/\//i.test(taskOrOptions?.condition?.target || "")
      ? taskOrOptions.condition.target
      : null;

  const fallbackReason = extra.fallbackReason ?? (isTaskShape ? taskOrOptions?.suggest_reason : null);
  const url = prov.source_url || extra.sourceUrl || condTargetUrl || openActUrl || openActExe;

  const rows = [
    ["来源", prov.source_label || (sourceVal ? sourceDisplayLabel(sourceVal) : null)],
    ["捕获", prov.captured_at ? formatLocalTime(prov.captured_at) : null],
    ["窗口", prov.app_or_window],
    ["原文", prov.matched_snippet],
    ["依据", prov.rule_reason || fallbackReason],
  ];

  let renderedRows = 0;
  for (const [k, v] of rows) {
    if (!v) continue;
    const row = document.createElement("div");
    row.className = "provenance-row";
    const keyEl = document.createElement("span");
    keyEl.className = "provenance-key";
    keyEl.textContent = k;
    const valEl = document.createElement("span");
    valEl.className = "provenance-val";
    valEl.textContent = String(v);
    row.append(keyEl, valEl);
    drawerEl.appendChild(row);
    renderedRows += 1;
  }

  if (url && (/^https?:\/\//i.test(url) || isExecutablePath(url))) {
    const isExe = isExecutablePath(url);
    const row = document.createElement("div");
    row.className = "provenance-row";
    const keyEl = document.createElement("span");
    keyEl.className = "provenance-key";
    keyEl.textContent = isExe ? "应用" : "链接";
    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = "btn-link prov-url-btn";
    btn.title = url;
    btn.textContent = isExe ? `唤醒 ${formatExeName(url)}` : formatDisplayUrl(url);
    btn.addEventListener("click", (ev) => {
      ev.stopPropagation();
      extra.onOpenUrl?.(url);
    });
    row.append(keyEl, btn);
    drawerEl.appendChild(row);
    renderedRows += 1;
  }

  return renderedRows > 0;
}

/**
 * 在胶囊卡片上生成可折叠「溯源 / 收起」按钮与抽屉节点
 */
export function createCapsuleProvenanceControl(task, { onToggle, onOpenUrl } = {}) {
  const drawer = document.createElement("div");
  drawer.className = "provenance-drawer";
  drawer.hidden = true;
  fillProvenanceDrawer(drawer, task, { onOpenUrl });

  const btn = document.createElement("button");
  btn.type = "button";
  btn.className = "btn-card-action provenance-toggle";
  btn.textContent = "溯源";
  btn.addEventListener("click", (ev) => {
    ev.stopPropagation();
    drawer.hidden = !drawer.hidden;
    btn.textContent = drawer.hidden ? "溯源" : "收起";
    onToggle?.();
  });
  return { btn, drawer };
}

/**
 * 构建设置页 / 日历时间线共用的详细溯源抽屉
 */
export function buildSettingsProvenanceDrawer(
  provData,
  fallbackReason,
  taskSource,
  fallbackUrl,
  { onOpenUrl } = {}
) {
  const drawer = document.createElement("div");
  drawer.className = "task-prov-drawer";
  drawer.hidden = true;
  const prov = provData || {};
  const rows = [
    ["来源渠道", prov.source_label || sourceDisplayLabel(taskSource, "系统创建")],
    ["捕获时间", prov.captured_at ? formatLocalTime(prov.captured_at) : null],
    ["所在窗口", prov.app_or_window],
    ["命中原文", prov.matched_snippet],
    ["触发依据", prov.rule_reason || fallbackReason],
  ];
  for (const [k, v] of rows) {
    if (!v) continue;
    const row = document.createElement("div");
    row.className = "prov-row";
    const keyEl = document.createElement("span");
    keyEl.className = "prov-key";
    keyEl.textContent = k;
    const valEl = document.createElement("span");
    valEl.className = "prov-val";
    valEl.textContent = String(v);
    row.append(keyEl, valEl);
    drawer.appendChild(row);
  }
  const url = prov.source_url || fallbackUrl;
  if (url && (/^https?:\/\//i.test(url) || isExecutablePath(url))) {
    const isExe = isExecutablePath(url);
    const row = document.createElement("div");
    row.className = "prov-row";
    const keyEl = document.createElement("span");
    keyEl.className = "prov-key";
    keyEl.textContent = isExe ? "来源应用" : "来源链接";
    const linkBtn = document.createElement("button");
    linkBtn.type = "button";
    linkBtn.className = "prov-link-btn";
    linkBtn.title = url;
    linkBtn.textContent = isExe ? `唤醒 ${formatExeName(url)}` : formatDisplayUrl(url);
    linkBtn.addEventListener("click", () => {
      onOpenUrl?.(url);
    });
    row.append(keyEl, linkBtn);
    drawer.appendChild(row);
  }
  return drawer;
}
