// 胶囊提醒多条队列、强提醒未确认复响与快捷键交互控制器

export function createAlertQueueController({
  elements,
  invoke,
  getCurrentState,
  enterState,
  syncWindowHeight,
  fillProvenanceDrawer,
  openProvenanceUrlSafe,
  getCountdownCtrl,
  getSkinMediaCtrl,
  refreshTasks,
}) {
  const {
    dotEl,
    queueBadgeEl,
    priorityBadgeEl,
    titleEl,
    messageEl,
    launchLogEl,
    provToggleEl,
    provDrawerEl,
    btnDismissEl,
    btnDismissAllEl,
    btnOpenTargetEl,
    btnFollowupEl,
    btnCancelCompanionEl,
    btnSnoozeEl,
    snoozePresetsEl,
    customSnoozeInputEl,
    customSnoozeBtnEl,
    snoozeAtInputEl,
    snoozeAtBtnEl,
  } = elements;

  let queue = [];
  let nagTimer = null;
  let nagRepeatsDone = 0;

  function stopNagTimer() {
    if (nagTimer) {
      clearInterval(nagTimer);
      nagTimer = null;
    }
    nagRepeatsDone = 0;
  }

  function startNagTimerIfNeeded(item) {
    stopNagTimer();
    const secs = Number(item?.nag_repeat_secs || 0);
    const maxRep = Number(item?.nag_max_repeats || 0);
    if (!item || item.priority !== "urgent" || secs <= 0 || maxRep <= 0) {
      return;
    }
    const targetId = item.task_id;
    nagTimer = setInterval(() => {
      if (queue[0]?.task_id !== targetId || getCurrentState() !== "alert") {
        stopNagTimer();
        return;
      }
      if (nagRepeatsDone >= maxRep) {
        stopNagTimer();
        return;
      }
      nagRepeatsDone += 1;
      if (item.sound !== false) {
        getSkinMediaCtrl()?.playCueSound("alert_urgent");
      }
    }, Math.max(5, secs) * 1000);
  }

  function syncQueueChrome() {
    const count = queue.length;
    if (queueBadgeEl) {
      queueBadgeEl.hidden = count <= 1;
      queueBadgeEl.textContent = count > 1 ? `1/${count}` : "";
    }
    if (btnDismissAllEl) {
      btnDismissAllEl.hidden = count <= 1;
    }
  }

  async function renderCurrent(playCue = true) {
    if (queue.length === 0) {
      stopNagTimer();
      syncQueueChrome();
      await enterState("idle");
      return;
    }

    const cur = queue[0];
    const isCountdown = cur.task_id === "__countdown__";
    const priority = cur.priority || "normal";

    dotEl?.classList.toggle("is-urgent", priority === "urgent");
    if (priorityBadgeEl) {
      if (priority === "urgent") {
        priorityBadgeEl.hidden = false;
        priorityBadgeEl.textContent = "强提醒";
        priorityBadgeEl.className = "alert-priority-badge is-urgent";
      } else if (priority === "low") {
        priorityBadgeEl.hidden = false;
        priorityBadgeEl.textContent = "轻提醒";
        priorityBadgeEl.className = "alert-priority-badge is-low";
      } else {
        priorityBadgeEl.hidden = true;
      }
    }

    syncQueueChrome();
    btnSnoozeEl.textContent = isCountdown ? "再计时 5 分钟" : "延后 10 分钟";
    if (snoozePresetsEl) {
      snoozePresetsEl.hidden = isCountdown;
    }
    if (customSnoozeInputEl) {
      customSnoozeInputEl.value = "";
    }
    if (snoozeAtInputEl) {
      snoozeAtInputEl.value = "";
    }
    if (btnFollowupEl) {
      btnFollowupEl.hidden = true;
      btnFollowupEl.disabled = false;
      btnFollowupEl.textContent = "15分后复查";
    }

    titleEl.textContent = cur.title || "任务提醒";
    messageEl.textContent = cur.message || "";
    launchLogEl.innerHTML = "";
    launchLogEl.hidden = true;

    if (btnOpenTargetEl) {
      if (cur.primary_open_target) {
        btnOpenTargetEl.hidden = false;
        btnOpenTargetEl.disabled = false;
        btnOpenTargetEl.textContent = cur.primary_open_label || "打开目标";
      } else {
        btnOpenTargetEl.hidden = true;
      }
    }

    if (btnCancelCompanionEl) {
      btnCancelCompanionEl.hidden = !cur.has_companion_pending || isCountdown;
      btnCancelCompanionEl.disabled = false;
      btnCancelCompanionEl.textContent = "取消准点";
    }

    if (provDrawerEl && provToggleEl) {
      provDrawerEl.hidden = true;
      provToggleEl.textContent = "溯源 ▾";
      const hasProv = fillProvenanceDrawer(provDrawerEl, cur.provenance, {
        sourceUrl: cur.source_url,
        onOpenUrl: openProvenanceUrlSafe,
      });
      provToggleEl.hidden = !hasProv;
    }

    await enterState("alert");
    if (playCue && cur.sound !== false) {
      getSkinMediaCtrl()?.playCueSound(priority === "urgent" ? "alert_urgent" : "alert");
    }
    startNagTimerIfNeeded(cur);
  }

  async function enqueue(payload) {
    const normalized = {
      ...(payload || {}),
      task_id: payload?.task_id || `__anon_${Date.now()}`,
    };
    const existingIdx = queue.findIndex((it) => it.task_id === normalized.task_id);
    if (existingIdx >= 0) {
      queue[existingIdx] = normalized;
      if (existingIdx === 0 || getCurrentState() !== "alert") {
        await renderCurrent(true);
      } else {
        syncQueueChrome();
      }
      return;
    }

    queue.push(normalized);
    if (queue.length === 1 || getCurrentState() !== "alert") {
      await renderCurrent(true);
    } else {
      syncQueueChrome();
      if (normalized.sound !== false) {
        getSkinMediaCtrl()?.playCueSound(
          normalized.priority === "urgent" ? "alert_urgent" : "alert",
        );
      }
      syncWindowHeight();
    }
  }

  async function dismissCurrent() {
    stopNagTimer();
    const cur = queue.shift();
    if (cur?.task_id && cur.task_id !== "__countdown__" && !cur.task_id.startsWith("__anon_")) {
      invoke("dismiss_missed_digest", { taskId: cur.task_id }).catch(() => {});
    }
    await renderCurrent(true);
  }

  async function dismissAll() {
    stopNagTimer();
    const removed = queue.splice(0, queue.length);
    for (const item of removed) {
      if (item?.task_id && item.task_id !== "__countdown__" && !item.task_id.startsWith("__anon_")) {
        invoke("dismiss_missed_digest", { taskId: item.task_id }).catch(() => {});
      }
    }
    syncQueueChrome();
    await enterState("idle");
  }

  async function snoozeCurrentMinutes(mins) {
    const cur = queue[0];
    if (!cur) return;
    stopNagTimer();
    if (cur.task_id === "__countdown__") {
      try {
        const nextCd = await invoke("start_countdown", {
          title: `再延后 ${mins} 分钟`,
          durationSecs: mins * 60,
        });
        getCountdownCtrl()?.setState(nextCd);
      } catch (err) {
        console.error("重启倒计时失败", err);
      }
    } else if (cur.task_id && !cur.task_id.startsWith("__anon_")) {
      try {
        await invoke("snooze_task", { id: cur.task_id, minutes: mins });
      } catch (err) {
        console.error("延后提醒失败", err);
      }
      invoke("dismiss_missed_digest", { taskId: cur.task_id }).catch(() => {});
    }
    queue.shift();
    await renderCurrent(true);
  }

  async function snoozeCurrentPreset(preset) {
    const cur = queue[0];
    if (!cur || cur.task_id === "__countdown__") return;
    stopNagTimer();
    if (cur.task_id && !cur.task_id.startsWith("__anon_")) {
      try {
        await invoke("snooze_task_preset", { id: cur.task_id, preset });
      } catch (err) {
        console.error("快速延后提醒失败", err);
      }
      invoke("dismiss_missed_digest", { taskId: cur.task_id }).catch(() => {});
    }
    queue.shift();
    await renderCurrent(true);
  }

  async function openCurrentTarget() {
    const cur = queue[0];
    if (!cur?.primary_open_target || !btnOpenTargetEl) return;
    btnOpenTargetEl.disabled = true;
    const origText = btnOpenTargetEl.textContent;
    btnOpenTargetEl.textContent = "打开中...";
    try {
      const info = await invoke("execute_open_target", {
        target: cur.primary_open_target,
        title: cur.title || null,
      });
      const li = document.createElement("li");
      li.className = "launch-item";
      li.textContent = info || `已打开：${cur.primary_open_target}`;
      launchLogEl.appendChild(li);
      launchLogEl.hidden = false;
      if (btnFollowupEl && cur.task_id !== "__countdown__") {
        btnFollowupEl.hidden = false;
      }
      syncWindowHeight();
      getSkinMediaCtrl()?.playCueSound("launch");
    } catch (err) {
      const li = document.createElement("li");
      li.className = "launch-item is-error";
      li.textContent = String(err);
      launchLogEl.appendChild(li);
      launchLogEl.hidden = false;
      syncWindowHeight();
    } finally {
      btnOpenTargetEl.disabled = false;
      btnOpenTargetEl.textContent = origText;
    }
  }

  async function cancelCompanion() {
    const cur = queue[0];
    if (!cur?.task_id || !btnCancelCompanionEl) return;
    btnCancelCompanionEl.disabled = true;
    try {
      await invoke("cancel_companion_reminder", { taskId: cur.task_id });
      cur.has_companion_pending = false;
      btnCancelCompanionEl.hidden = true;
      const li = document.createElement("li");
      li.className = "launch-item";
      li.textContent = "已取消同组准点伴生提醒";
      launchLogEl.appendChild(li);
      launchLogEl.hidden = false;
      await refreshTasks?.();
      syncWindowHeight();
    } catch (err) {
      btnCancelCompanionEl.disabled = false;
      const li = document.createElement("li");
      li.className = "launch-item is-error";
      li.textContent = String(err);
      launchLogEl.appendChild(li);
      launchLogEl.hidden = false;
      syncWindowHeight();
    }
  }

  function appendLaunchLog(payload) {
    const cur = queue[0];
    if (getCurrentState() !== "alert" || !cur || cur.task_id !== payload?.task_id) {
      return false;
    }
    const li = document.createElement("li");
    li.className = payload.ok ? "launch-item" : "launch-item is-error";
    li.textContent = payload.message || payload.target || "";
    launchLogEl.appendChild(li);
    launchLogEl.hidden = false;
    syncWindowHeight();
    if (payload.ok) {
      getSkinMediaCtrl()?.playCueSound("launch");
    }
    return true;
  }

  async function createFollowupAndDismiss() {
    const cur = queue[0];
    if (!cur || !btnFollowupEl || cur.task_id === "__countdown__") return;
    btnFollowupEl.disabled = true;
    btnFollowupEl.textContent = "创建中...";
    try {
      const tid = cur.task_id && !cur.task_id.startsWith("__anon_") ? cur.task_id : null;
      await invoke("create_followup_reminder", {
        taskId: tid,
        title: cur.title || "待办",
        minutes: 15,
      });
      await refreshTasks?.();
      await dismissCurrent();
    } catch (err) {
      btnFollowupEl.disabled = false;
      btnFollowupEl.textContent = "15分后复查";
      const li = document.createElement("li");
      li.className = "launch-item is-error";
      li.textContent = String(err);
      launchLogEl.appendChild(li);
      launchLogEl.hidden = false;
      syncWindowHeight();
    }
  }

  // 事件绑定
  btnDismissEl?.addEventListener("click", () => {
    dismissCurrent();
  });
  btnDismissAllEl?.addEventListener("click", () => {
    dismissAll();
  });
  btnSnoozeEl?.addEventListener("click", () => {
    const cur = queue[0];
    snoozeCurrentMinutes(cur?.task_id === "__countdown__" ? 5 : 10);
  });
  btnOpenTargetEl?.addEventListener("click", () => {
    openCurrentTarget();
  });
  btnFollowupEl?.addEventListener("click", () => {
    createFollowupAndDismiss();
  });
  btnCancelCompanionEl?.addEventListener("click", () => {
    cancelCompanion();
  });
  provToggleEl?.addEventListener("click", () => {
    if (!provDrawerEl) return;
    provDrawerEl.hidden = !provDrawerEl.hidden;
    provToggleEl.textContent = provDrawerEl.hidden ? "溯源 ▾" : "溯源 ▴";
    syncWindowHeight();
  });
  snoozePresetsEl?.addEventListener("click", (e) => {
    const chip = e.target.closest(".alert-snooze-chip");
    const preset = chip?.dataset.preset;
    if (preset) {
      snoozeCurrentPreset(preset);
    }
  });
  customSnoozeBtnEl?.addEventListener("click", () => {
    const mins = Math.max(1, Math.min(1440, Math.round(Number(customSnoozeInputEl?.value) || 0)));
    if (mins > 0) {
      snoozeCurrentMinutes(mins);
    }
  });
  customSnoozeInputEl?.addEventListener("keydown", (e) => {
    if (e.key === "Enter") {
      e.preventDefault();
      customSnoozeBtnEl?.click();
    }
  });
  snoozeAtBtnEl?.addEventListener("click", () => {
    const val = String(snoozeAtInputEl?.value || "").trim();
    if (/^\d{2}:\d{2}$/.test(val)) {
      snoozeCurrentPreset(`at:${val}`);
    }
  });
  snoozeAtInputEl?.addEventListener("keydown", (e) => {
    if (e.key === "Enter") {
      e.preventDefault();
      snoozeAtBtnEl?.click();
    }
  });

  window.addEventListener("keydown", (e) => {
    if (getCurrentState() !== "alert" || queue.length === 0) return;
    const active = document.activeElement;
    const isTyping =
      active &&
      (active.tagName === "INPUT" || active.tagName === "TEXTAREA" || active.tagName === "SELECT");
    if (isTyping) {
      if (e.key === "Escape") {
        e.preventDefault();
        dismissCurrent();
      }
      return;
    }
    if (e.key === "Enter" || e.key === "Escape") {
      e.preventDefault();
      dismissCurrent();
    } else if (e.key === "s" || e.key === "S") {
      e.preventDefault();
      if (snoozePresetsEl && queue[0]?.task_id !== "__countdown__") {
        snoozePresetsEl.hidden = false;
        customSnoozeInputEl?.focus();
        syncWindowHeight();
      }
    } else if (e.key === "o" || e.key === "O") {
      if (btnOpenTargetEl && !btnOpenTargetEl.hidden) {
        e.preventDefault();
        openCurrentTarget();
      }
    }
  });

  return {
    enqueue,
    dismissCurrent,
    dismissAll,
    appendLaunchLog,
    getActiveTaskId: () => queue[0]?.task_id || null,
    getQueueLength: () => queue.length,
  };
}
