// 任务编辑与模糊时间澄清表单控制器

import {
  buildRunAtIsoFromDayHm,
  defaultFutureHm,
  formatLocalIsoWithOffset,
  formatLocalTime,
  toDatetimeLocalValue,
} from "../shared/format.js";

export function createTaskFormsController({
  elements,
  invoke,
  refreshTasks,
  refreshCountdownState,
  syncWindowHeight,
  showExpandStatus,
  setSubview,
  renderAllTasks,
  renderWatchTasks,
  renderInboxTasks,
  focusInput,
}) {
  const {
    editTaskFormEl,
    editTaskTitleEl,
    editTaskTypeEl,
    editTaskPriorityEl,
    editWrapOnceEl,
    editWrapCronEl,
    editWrapIntervalEl,
    editWrapWatchEl,
    editIntervalMinsEl,
    editIntervalStartEl,
    editIntervalEndEl,
    editIntervalAfkEl,
    editWatchProbeEl,
    editWatchIntervalEl,
    editWatchTargetEl,
    editWatchRuleEl,
    editTaskRunAtEl,
    editTaskCronEl,
    editTaskHolidayModeEl,
    editTaskMissedEl,
    editTaskNotifyEl,
    editTaskOpenEl,
    editTaskLaunchEl,
    editTaskArgsEl,
    clarifyTitleEl,
    clarifyHintEl,
    clarifyModeTabsEl,
    clarifyPaneCountdownEl,
    clarifyMinChipsEl,
    clarifyCustomMinsEl,
    clarifyStartCdEl,
    clarifyPaneTimeEl,
    clarifyDayChipsEl,
    clarifyAtTimeEl,
    btnConfirmClarifyEl,
  } = elements;

  let editingTaskOrigin = null;
  let editReturnSubview = "upcoming";
  let activeClarifyDraft = null;
  let clarifyMode = "countdown";
  let clarifyDay = "today";

  function openEditTaskView(task, returnTo = "upcoming") {
    editingTaskOrigin = structuredClone(task);
    editReturnSubview = returnTo;
    showExpandStatus("");

    editTaskTitleEl.value = task.title || "";
    const stRaw = task.schedule?.type;
    const schedType =
      stRaw === "watch" || stRaw === "cron" || stRaw === "interval" ? stRaw : "once";
    editTaskTypeEl.value = schedType;
    if (editTaskPriorityEl) editTaskPriorityEl.value = task.priority || "";
    editWrapOnceEl.hidden = schedType !== "once";
    editWrapCronEl.hidden = schedType !== "cron";
    if (editWrapIntervalEl) editWrapIntervalEl.hidden = schedType !== "interval";
    editWrapWatchEl.hidden = schedType !== "watch";

    editTaskRunAtEl.value =
      toDatetimeLocalValue(task.schedule?.run_at) ||
      toDatetimeLocalValue(new Date(Date.now() + 600_000).toISOString());
    editTaskCronEl.value = task.schedule?.expr || "0 9 * * *";
    if (editTaskHolidayModeEl) {
      editTaskHolidayModeEl.value = task.schedule?.holiday_mode || "none";
    }
    if (editIntervalMinsEl) editIntervalMinsEl.value = String(task.schedule?.interval_minutes || 60);
    if (editIntervalStartEl) editIntervalStartEl.value = task.schedule?.active_start_hhmm || "";
    if (editIntervalEndEl) editIntervalEndEl.value = task.schedule?.active_end_hhmm || "";
    if (editIntervalAfkEl) editIntervalAfkEl.checked = Boolean(task.schedule?.skip_when_afk);
    editTaskMissedEl.value = task.schedule?.missed_policy || "catch_up_once";

    editWatchProbeEl.value = task.condition?.probe_type || "url_fetch";
    editWatchIntervalEl.value = String(task.schedule?.check_interval_hours || 12);
    editWatchTargetEl.value = task.condition?.target || "";
    editWatchRuleEl.value = task.condition?.rule || "";

    const notifyAct = (task.actions || []).find((a) => a.type === "notify");
    const openAct = (task.actions || []).find((a) => a.type === "open");
    const launchAct = (task.actions || []).find((a) => a.type === "launch");

    editTaskNotifyEl.value = notifyAct?.message || "";
    editTaskOpenEl.value = openAct?.target || "";
    editTaskLaunchEl.value = launchAct?.target || "";
    editTaskArgsEl.value = Array.isArray(launchAct?.args) ? launchAct.args.join(" ") : "";

    setSubview("edit");
    requestAnimationFrame(() => editTaskTitleEl.focus());
  }

  function closeEditView() {
    editingTaskOrigin = null;
    if (editReturnSubview === "list") {
      renderAllTasks();
    }
    setSubview(editReturnSubview || "upcoming");
    showExpandStatus("");
  }

  function setClarifyMode(mode) {
    clarifyMode = mode === "at_time" ? "at_time" : "countdown";
    if (clarifyModeTabsEl) {
      for (const b of clarifyModeTabsEl.querySelectorAll("[data-mode]")) {
        b.classList.toggle("is-selected", b.dataset.mode === clarifyMode);
      }
    }
    if (clarifyPaneCountdownEl) clarifyPaneCountdownEl.hidden = clarifyMode !== "countdown";
    if (clarifyPaneTimeEl) clarifyPaneTimeEl.hidden = clarifyMode !== "at_time";
    syncWindowHeight();
  }

  function openClarifySubview(previewTask, rawInput, persistedId = null) {
    activeClarifyDraft = {
      id: persistedId,
      task: previewTask || {},
      rawInput: rawInput || "",
    };
    clarifyTitleEl.value = previewTask?.title || rawInput || "";
    clarifyHintEl.textContent =
      previewTask?.provenance?.rule_reason ||
      "未指定具体钟点，请选择按倒计时提醒或指定具体几点";
    clarifyCustomMinsEl.value = "15";
    if (clarifyMinChipsEl) {
      for (const c of clarifyMinChipsEl.querySelectorAll("[data-mins]")) {
        c.classList.toggle("is-selected", c.dataset.mins === "15");
      }
    }
    clarifyDay = "today";
    if (clarifyDayChipsEl) {
      for (const c of clarifyDayChipsEl.querySelectorAll("[data-day]")) {
        c.classList.toggle("is-selected", c.dataset.day === "today");
      }
    }
    clarifyAtTimeEl.value = defaultFutureHm(30);
    setClarifyMode("countdown");
    showExpandStatus("");
    setSubview("clarify");
    requestAnimationFrame(() => clarifyCustomMinsEl.focus());
  }

  async function submitClarifyForm() {
    const title = clarifyTitleEl?.value?.trim() || "";
    if (!title) {
      showExpandStatus("提醒内容不能为空", "error");
      return;
    }
    const args = {
      id: activeClarifyDraft?.id || null,
      title,
      mode: clarifyMode,
      minutes:
        clarifyMode === "countdown"
          ? Math.max(1, Number(clarifyCustomMinsEl?.value || 15))
          : null,
      runAt:
        clarifyMode === "at_time"
          ? buildRunAtIsoFromDayHm(clarifyDay, clarifyAtTimeEl?.value)
          : null,
      startCountdown: clarifyMode === "countdown" && Boolean(clarifyStartCdEl?.checked),
      source: activeClarifyDraft?.task?.source || "manual",
      provenance: activeClarifyDraft?.task?.provenance || null,
    };
    if (clarifyMode === "at_time" && !args.runAt) {
      showExpandStatus("请选择具体时间点（HH:MM）", "error");
      return;
    }
    try {
      const saved = await invoke("resolve_fuzzy_reminder", args);
      activeClarifyDraft = null;
      await refreshTasks();
      if (args.startCountdown) {
        await refreshCountdownState();
      }
      setSubview("upcoming");
      showExpandStatus(
        `已创建提醒「${saved.title}」(${formatLocalTime(saved.schedule?.run_at)})`,
        "accent",
      );
      focusInput();
    } catch (err) {
      showExpandStatus(String(err), "error");
    }
  }

  editTaskTypeEl.addEventListener("change", () => {
    const t = editTaskTypeEl.value;
    editWrapOnceEl.hidden = t !== "once";
    editWrapCronEl.hidden = t !== "cron";
    if (editWrapIntervalEl) editWrapIntervalEl.hidden = t !== "interval";
    editWrapWatchEl.hidden = t !== "watch";
    syncWindowHeight();
  });

  document.getElementById("btn-cancel-edit").addEventListener("click", closeEditView);
  document.getElementById("btn-edit-cancel-btn").addEventListener("click", closeEditView);

  editTaskFormEl.addEventListener("submit", async (e) => {
    e.preventDefault();
    if (!editingTaskOrigin) return;

    const title = editTaskTitleEl.value.trim();
    if (!title) {
      showExpandStatus("任务标题不能为空", "error");
      return;
    }

    const actions = [];
    const notifyText = editTaskNotifyEl.value.trim();
    const openText = editTaskOpenEl.value.trim();
    const launchText = editTaskLaunchEl.value.trim();
    const launchArgsRaw = editTaskArgsEl.value.trim();

    if (notifyText) {
      actions.push({ type: "notify", message: notifyText, sound: true });
    }
    if (openText) {
      actions.push({ type: "open", target: openText });
    }
    if (launchText) {
      const args = launchArgsRaw ? launchArgsRaw.split(/\s+/).filter(Boolean) : [];
      actions.push({ type: "launch", target: launchText, args, cwd: null, detached: true });
    }

    if (actions.length === 0) {
      showExpandStatus("请至少保留一种动作（提醒、打开或拉起命令）", "error");
      return;
    }

    const schedType = editTaskTypeEl.value;
    const missedPolicy = editTaskMissedEl.value;
    let schedule;
    let nextCondition = editingTaskOrigin.condition || null;

    if (schedType === "watch") {
      const watchTarget = editWatchTargetEl.value.trim();
      const watchRule = editWatchRuleEl.value.trim();
      const intervalH = Math.min(168, Math.max(1, Number(editWatchIntervalEl.value) || 12));
      if (!watchTarget || !watchRule) {
        showExpandStatus("条件监听需要填写监控目标与触发规则", "error");
        return;
      }
      schedule = {
        type: "watch",
        expr: null,
        run_at: null,
        timezone: editingTaskOrigin.schedule?.timezone || "local",
        missed_policy: missedPolicy,
        check_interval_hours: intervalH,
        expires_at: editingTaskOrigin.schedule?.expires_at || null,
        cooldown_hours: editingTaskOrigin.schedule?.cooldown_hours || 24,
      };
      nextCondition = {
        ...(editingTaskOrigin.condition || {}),
        probe_type: editWatchProbeEl.value || "url_fetch",
        target: watchTarget,
        rule: watchRule,
      };
    } else if (schedType === "cron") {
      schedule = {
        type: "cron",
        expr: editTaskCronEl.value.trim(),
        run_at: null,
        timezone: editingTaskOrigin.schedule?.timezone || "local",
        missed_policy: missedPolicy,
        holiday_mode: editTaskHolidayModeEl?.value || "none",
        monthly_last_day: Boolean(editingTaskOrigin.schedule?.monthly_last_day),
      };
      nextCondition = null;
    } else if (schedType === "interval") {
      const mins = Math.min(43200, Math.max(1, Math.round(Number(editIntervalMinsEl?.value) || 60)));
      const sHhmm = editIntervalStartEl?.value?.trim() || null;
      const eHhmm = editIntervalEndEl?.value?.trim() || null;
      schedule = {
        type: "interval",
        expr: editingTaskOrigin.schedule?.expr || null,
        run_at: editingTaskOrigin.schedule?.run_at || null,
        timezone: editingTaskOrigin.schedule?.timezone || "local",
        missed_policy: missedPolicy,
        holiday_mode: editingTaskOrigin.schedule?.holiday_mode || "none",
        interval_minutes: mins,
        active_start_hhmm: sHhmm,
        active_end_hhmm: eHhmm,
        skip_when_afk: Boolean(editIntervalAfkEl?.checked),
      };
      nextCondition = null;
    } else {
      const dtVal = editTaskRunAtEl.value;
      if (!dtVal) {
        showExpandStatus("请选择单次触发时间", "error");
        return;
      }
      const d = new Date(dtVal);
      if (Number.isNaN(d.getTime())) {
        showExpandStatus("触发时间格式无效", "error");
        return;
      }
      schedule = {
        type: "once",
        expr: null,
        run_at: formatLocalIsoWithOffset(d),
        timezone: "local",
        missed_policy: missedPolicy,
      };
      nextCondition = null;
    }

    const priorityVal = editTaskPriorityEl?.value || "";
    const nextTask = {
      ...editingTaskOrigin,
      title,
      priority: priorityVal || null,
      enabled: editingTaskOrigin.enabled || !editingTaskOrigin.state?.paused,
      status:
        editingTaskOrigin.status === "pending_confirm"
          ? "active"
          : editingTaskOrigin.status || "active",
      schedule,
      condition: nextCondition,
      actions,
      state: {
        ...(editingTaskOrigin.state || {}),
        paused: false,
        snooze_until: null,
      },
    };

    try {
      const saved =
        editingTaskOrigin.status === "pending_confirm"
          ? await invoke("confirm_suggestion", {
              id: editingTaskOrigin.id,
              patched: nextTask,
            })
          : await invoke("save_task", { task: nextTask });
      editingTaskOrigin = null;
      await refreshTasks();
      if (editReturnSubview === "list") {
        renderAllTasks();
      } else if (editReturnSubview === "watch") {
        renderWatchTasks();
      } else if (editReturnSubview === "inbox") {
        renderInboxTasks();
      }
      setSubview(editReturnSubview || "upcoming");
      showExpandStatus(`已更新任务「${saved.title}」`, "accent");
    } catch (err) {
      showExpandStatus(`修改失败：${err}`, "error");
    }
  });

  document.getElementById("btn-cancel-clarify")?.addEventListener("click", () => {
    activeClarifyDraft = null;
    setSubview("upcoming");
    showExpandStatus("");
    focusInput();
  });

  document.getElementById("btn-discard-clarify")?.addEventListener("click", () => {
    activeClarifyDraft = null;
    setSubview("upcoming");
    showExpandStatus("");
    focusInput();
  });

  btnConfirmClarifyEl?.addEventListener("click", submitClarifyForm);

  clarifyModeTabsEl?.addEventListener("click", (e) => {
    const btn = e.target.closest("[data-mode]");
    if (!btn) return;
    setClarifyMode(btn.dataset.mode);
  });

  clarifyMinChipsEl?.addEventListener("click", (e) => {
    const chip = e.target.closest("[data-mins]");
    if (!chip) return;
    const mins = Number(chip.dataset.mins || 15);
    clarifyCustomMinsEl.value = String(mins);
    for (const c of clarifyMinChipsEl.querySelectorAll("[data-mins]")) {
      c.classList.toggle("is-selected", c === chip);
    }
  });

  clarifyDayChipsEl?.addEventListener("click", (e) => {
    const chip = e.target.closest("[data-day]");
    if (!chip) return;
    clarifyDay = chip.dataset.day === "tomorrow" ? "tomorrow" : "today";
    for (const c of clarifyDayChipsEl.querySelectorAll("[data-day]")) {
      c.classList.toggle("is-selected", c === chip);
    }
  });

  return {
    openEditTaskView,
    closeEditView,
    openClarifySubview,
    submitClarifyForm,
    clearDrafts: () => {
      editingTaskOrigin = null;
      activeClarifyDraft = null;
    },
    getEditReturnSubview: () => editReturnSubview,
  };
}
