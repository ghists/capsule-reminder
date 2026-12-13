// 胶囊自动设提醒 5 秒无焦点 Undo Toast 与展开态浮动撤销条控制器

import { formatLocalHm, formatLocalTime, stripLeadSuffix } from "../shared/format.js";
import { fillProvenanceDrawer } from "../shared/provenance.js";

export function createToastController({
  elements,
  invoke,
  getCurrentState,
  isPointerInside,
  enterState,
  refreshTasks,
  refreshMissedDigest,
  syncWindowHeight,
  showExpandStatus,
  openStandaloneSettings,
  openProvenanceUrl,
}) {
  const {
    viewToastEl,
    toastBadgeEl,
    toastTitleEl,
    toastSubEl,
    btnToastUndoEl,
    btnToastOpenDigestEl,
    btnToastDismissDigestEl,
    btnToastProvEl,
    btnToastCalendarEl,
    btnToastCloseEl,
    toastProvDrawerEl,
    toastProgressBarEl,
    floatingUndoBannerEl,
  } = elements;

  let activeToastPayload = null;
  let activeCustomUndo = null;
  let activeAfkDigest = null;
  let toastAutoHideTimer = null;
  let floatingUndoTimer = null;

  function clearToastTimers() {
    if (toastAutoHideTimer) {
      clearTimeout(toastAutoHideTimer);
      toastAutoHideTimer = null;
    }
  }

  function clearActivePayload() {
    activeToastPayload = null;
    activeCustomUndo = null;
    activeAfkDigest = null;
  }

  function restartToastProgress() {
    if (toastProgressBarEl) {
      toastProgressBarEl.classList.remove("is-running", "is-paused");
      void toastProgressBarEl.offsetWidth;
      toastProgressBarEl.classList.add("is-running");
    }
  }

  function renderAutoToast(payload) {
    activeCustomUndo = null;
    activeAfkDigest = null;
    activeToastPayload = payload;
    const task = payload?.task;
    const extras = Array.isArray(payload?.extra_tasks) ? payload.extra_tasks : [];
    if (!task || !viewToastEl) return;

    const isMultiQuota =
      extras.length > 0 &&
      Boolean(task.quota_brand_key) &&
      extras.every((e) => Boolean(e?.quota_brand_key));
    const isDualGroup =
      extras.length === 1 && Boolean(task.group_id) && extras[0]?.group_id === task.group_id;
    const isMultiSchedule = extras.length > 0 && !isMultiQuota && !isDualGroup;

    toastBadgeEl.textContent = isMultiQuota
      ? `${extras.length + 1} 个额度池已同步`
      : isMultiSchedule
        ? `已设 ${extras.length + 1} 条提醒`
        : isDualGroup
          ? "双提醒已就绪"
          : payload?.updated_existing
            ? "已更新提醒"
            : "已设提醒";
    toastTitleEl.textContent =
      isMultiQuota || isMultiSchedule
        ? `${task.title} 等 ${extras.length + 1} 项`
        : isDualGroup
          ? stripLeadSuffix(task.title)
          : task.title;
    if (isMultiQuota || isMultiSchedule) {
      toastSubEl.textContent = `最近将于 ${formatLocalTime(task.schedule?.run_at)} 触发 · 可撤销`;
    } else if (isDualGroup) {
      toastSubEl.textContent = `提前 ${formatLocalHm(task.schedule?.run_at)} + 准点 ${formatLocalHm(extras[0].schedule?.run_at)} · 可撤销`;
    } else {
      toastSubEl.textContent = `将于 ${formatLocalTime(task.schedule?.run_at)} 触发 · 5秒后收起`;
    }
    if (toastProvDrawerEl) {
      toastProvDrawerEl.hidden = true;
      fillProvenanceDrawer(toastProvDrawerEl, task, { onOpenUrl: openProvenanceUrl });
    }
    if (btnToastUndoEl) btnToastUndoEl.hidden = false;
    if (btnToastOpenDigestEl) btnToastOpenDigestEl.hidden = true;
    if (btnToastDismissDigestEl) btnToastDismissDigestEl.hidden = true;
    if (btnToastProvEl) {
      btnToastProvEl.hidden = false;
      btnToastProvEl.textContent = "溯源 ▾";
    }
    if (btnToastCalendarEl) {
      btnToastCalendarEl.hidden = false;
    }
    restartToastProgress();
  }

  function renderActionUndoToast({ badge, title, sub, onUndo }) {
    activeToastPayload = null;
    activeAfkDigest = null;
    activeCustomUndo = typeof onUndo === "function" ? onUndo : null;
    if (!viewToastEl) return;
    toastBadgeEl.textContent = badge || "已调整";
    toastTitleEl.textContent = title || "";
    toastSubEl.textContent = sub || "5秒后自动收起";
    if (toastProvDrawerEl) toastProvDrawerEl.hidden = true;
    if (btnToastUndoEl) btnToastUndoEl.hidden = false;
    if (btnToastOpenDigestEl) btnToastOpenDigestEl.hidden = true;
    if (btnToastDismissDigestEl) btnToastDismissDigestEl.hidden = true;
    if (btnToastProvEl) btnToastProvEl.hidden = true;
    if (btnToastCalendarEl) btnToastCalendarEl.hidden = true;
    restartToastProgress();
  }

  function renderAfkReturnDigestToast({ items = [], away_mins = 5 } = {}) {
    activeToastPayload = null;
    activeCustomUndo = null;
    activeAfkDigest = { items, away_mins };
    if (!viewToastEl) return;
    toastBadgeEl.textContent = "欢迎回来";
    toastTitleEl.textContent = `离开约 ${away_mins} 分钟 · ${items.length} 条未读提醒`;
    const previewTitles = items
      .slice(0, 2)
      .map((it) => it.title)
      .filter(Boolean)
      .join("、");
    toastSubEl.textContent = previewTitles
      ? `补报摘要：${previewTitles}${items.length > 2 ? " 等" : ""}`
      : "离座期间有暂存或错过的提醒待处理";
    if (toastProvDrawerEl) toastProvDrawerEl.hidden = true;
    if (btnToastUndoEl) btnToastUndoEl.hidden = true;
    if (btnToastOpenDigestEl) btnToastOpenDigestEl.hidden = false;
    if (btnToastDismissDigestEl) btnToastDismissDigestEl.hidden = false;
    if (btnToastProvEl) btnToastProvEl.hidden = true;
    if (btnToastCalendarEl) btnToastCalendarEl.hidden = true;
    restartToastProgress();
  }

  function showFloatingActionUndoBanner({ title, onUndo }) {
    if (!floatingUndoBannerEl) return;
    floatingUndoBannerEl.innerHTML = "";
    floatingUndoBannerEl.hidden = false;

    const row = document.createElement("div");
    row.className = "floating-undo-row";

    const titleEl = document.createElement("span");
    titleEl.className = "floating-undo-title";
    titleEl.textContent = title || "已执行操作";

    const btns = document.createElement("div");
    btns.className = "task-controls";

    const undoBtn = document.createElement("button");
    undoBtn.type = "button";
    undoBtn.className = "btn-toast-undo";
    undoBtn.textContent = "撤销";
    undoBtn.addEventListener("click", async () => {
      if (floatingUndoTimer) {
        clearTimeout(floatingUndoTimer);
        floatingUndoTimer = null;
      }
      try {
        if (typeof onUndo === "function") await onUndo();
        floatingUndoBannerEl.hidden = true;
        await refreshTasks();
        showExpandStatus("已撤销刚才的操作", "info");
      } catch (err) {
        showExpandStatus(String(err), "error");
      }
    });

    const closeBtn = document.createElement("button");
    closeBtn.type = "button";
    closeBtn.className = "btn-toast-close";
    closeBtn.textContent = "×";
    closeBtn.addEventListener("click", () => {
      floatingUndoBannerEl.hidden = true;
      syncWindowHeight();
    });

    btns.append(undoBtn, closeBtn);
    row.append(titleEl, btns);
    floatingUndoBannerEl.append(row);
    syncWindowHeight();

    if (floatingUndoTimer) clearTimeout(floatingUndoTimer);
    floatingUndoTimer = setTimeout(() => {
      floatingUndoTimer = null;
      floatingUndoBannerEl.hidden = true;
      syncWindowHeight();
    }, 5000);
  }

  function scheduleToastAutoHide(delayMs = 5000) {
    clearToastTimers();
    if (getCurrentState() !== "toast") return;
    toastAutoHideTimer = setTimeout(() => {
      toastAutoHideTimer = null;
      if (getCurrentState() === "toast" && !isPointerInside()) {
        enterState("idle");
      }
    }, delayMs);
  }

  function pauseProgressOnHover() {
    clearToastTimers();
    toastProgressBarEl?.classList.add("is-paused");
  }

  function resumeProgressOnLeave() {
    toastProgressBarEl?.classList.remove("is-paused");
    scheduleToastAutoHide(3000);
  }

  function showFloatingUndoBanner(payload) {
    if (!floatingUndoBannerEl || !payload?.task) return;
    const task = payload.task;
    const extras = Array.isArray(payload.extra_tasks) ? payload.extra_tasks : [];
    const isMultiQuota =
      extras.length > 0 &&
      Boolean(task.quota_brand_key) &&
      extras.every((e) => Boolean(e?.quota_brand_key));
    const isDualGroup =
      extras.length === 1 && Boolean(task.group_id) && extras[0]?.group_id === task.group_id;
    const isMultiSchedule = extras.length > 0 && !isMultiQuota && !isDualGroup;
    floatingUndoBannerEl.innerHTML = "";
    floatingUndoBannerEl.hidden = false;

    const row = document.createElement("div");
    row.className = "floating-undo-row";

    const titleEl = document.createElement("span");
    titleEl.className = "floating-undo-title";
    titleEl.textContent = isMultiQuota
      ? `已同步 ${extras.length + 1} 个额度池：${task.title}（${formatLocalHm(task.schedule?.run_at)}）`
      : isMultiSchedule
        ? `已设 ${extras.length + 1} 条提醒：${task.title} 等（${formatLocalHm(task.schedule?.run_at)}）`
        : isDualGroup
          ? `双提醒：${stripLeadSuffix(task.title)}（${formatLocalHm(task.schedule?.run_at)} / ${formatLocalHm(extras[0].schedule?.run_at)}）`
          : `${payload?.updated_existing ? "已更新提醒" : "已设提醒"}：${task.title}（${formatLocalHm(task.schedule?.run_at)}）`;

    const btns = document.createElement("div");
    btns.className = "task-controls";

    const drawer = document.createElement("div");
    drawer.className = "provenance-drawer";
    drawer.hidden = true;
    fillProvenanceDrawer(drawer, task, { onOpenUrl: openProvenanceUrl });

    const undoBtn = document.createElement("button");
    undoBtn.type = "button";
    undoBtn.className = "btn-toast-undo";
    undoBtn.textContent = "撤销";
    undoBtn.addEventListener("click", async () => {
      if (floatingUndoTimer) {
        clearTimeout(floatingUndoTimer);
        floatingUndoTimer = null;
      }
      try {
        await invoke("undo_auto_reminder", { id: task.id });
        if (isMultiQuota || isMultiSchedule) {
          for (const ex of extras) {
            if (ex?.id) {
              await invoke("undo_auto_reminder", { id: ex.id }).catch(() => {});
            }
          }
        }
        floatingUndoBannerEl.hidden = true;
        await refreshTasks();
        showExpandStatus("已撤销自动设提醒并加入防误报保护", "info");
      } catch (err) {
        showExpandStatus(String(err), "error");
      }
    });

    const provBtn = document.createElement("button");
    provBtn.type = "button";
    provBtn.className = "btn-card-action";
    provBtn.textContent = "溯源";
    provBtn.addEventListener("click", () => {
      drawer.hidden = !drawer.hidden;
      provBtn.textContent = drawer.hidden ? "溯源" : "收起";
      syncWindowHeight();
    });

    const closeBtn = document.createElement("button");
    closeBtn.type = "button";
    closeBtn.className = "btn-toast-close";
    closeBtn.textContent = "×";
    closeBtn.addEventListener("click", () => {
      floatingUndoBannerEl.hidden = true;
      syncWindowHeight();
    });

    btns.append(undoBtn, provBtn, closeBtn);
    row.append(titleEl, btns);
    floatingUndoBannerEl.append(row, drawer);
    syncWindowHeight();

    if (floatingUndoTimer) clearTimeout(floatingUndoTimer);
    floatingUndoTimer = setTimeout(() => {
      floatingUndoTimer = null;
      if (drawer.hidden) {
        floatingUndoBannerEl.hidden = true;
        syncWindowHeight();
      }
    }, 5000);
  }

  btnToastCloseEl?.addEventListener("click", () => {
    enterState("idle");
  });

  btnToastCalendarEl?.addEventListener("click", () => {
    openStandaloneSettings("calendar");
    enterState("idle");
  });

  btnToastProvEl?.addEventListener("click", () => {
    if (!toastProvDrawerEl) return;
    toastProvDrawerEl.hidden = !toastProvDrawerEl.hidden;
    btnToastProvEl.textContent = toastProvDrawerEl.hidden ? "溯源 ▾" : "溯源 ▴";
    if (!toastProvDrawerEl.hidden) {
      pauseProgressOnHover();
    }
    syncWindowHeight();
  });

  btnToastUndoEl?.addEventListener("click", async () => {
    if (typeof activeCustomUndo === "function") {
      const fn = activeCustomUndo;
      activeCustomUndo = null;
      try {
        await fn();
        await refreshTasks();
        enterState("idle");
      } catch (err) {
        console.error("撤销快捷反馈失败", err);
      }
      return;
    }
    const targetTask = activeToastPayload?.task;
    const extras = Array.isArray(activeToastPayload?.extra_tasks)
      ? activeToastPayload.extra_tasks
      : [];
    const isMultiQuota =
      extras.length > 0 &&
      Boolean(targetTask?.quota_brand_key) &&
      extras.every((e) => Boolean(e?.quota_brand_key));
    const isDualGroup =
      extras.length === 1 &&
      Boolean(targetTask?.group_id) &&
      extras[0]?.group_id === targetTask.group_id;
    const isMultiSchedule = extras.length > 0 && !isMultiQuota && !isDualGroup;
    if (!targetTask) {
      enterState("idle");
      return;
    }
    try {
      await invoke("undo_auto_reminder", { id: targetTask.id });
      if (isMultiQuota || isMultiSchedule) {
        for (const ex of extras) {
          if (ex?.id) {
            await invoke("undo_auto_reminder", { id: ex.id }).catch(() => {});
          }
        }
      }
      activeToastPayload = null;
      await refreshTasks();
      enterState("idle");
    } catch (err) {
      console.error("撤销自动提醒失败", err);
    }
  });

  btnToastOpenDigestEl?.addEventListener("click", async () => {
    clearToastTimers();
    activeAfkDigest = null;
    await refreshMissedDigest?.();
    await enterState("expand", { subview: "upcoming", focusInput: true });
  });

  btnToastDismissDigestEl?.addEventListener("click", async () => {
    activeAfkDigest = null;
    try {
      await invoke("dismiss_missed_digest", { taskId: null });
      await refreshMissedDigest?.();
    } catch (err) {
      console.error("清空未读补报失败", err);
    }
    enterState("idle");
  });

  return {
    renderAutoToast,
    renderActionUndoToast,
    renderAfkReturnDigestToast,
    scheduleToastAutoHide,
    clearToastTimers,
    clearActivePayload,
    pauseProgressOnHover,
    resumeProgressOnLeave,
    showFloatingUndoBanner,
    showFloatingActionUndoBanner,
  };
}
