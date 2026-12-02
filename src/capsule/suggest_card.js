// 轻建议浮卡视图控制器（无感建议展示、模糊时间澄清、提前量调节与溯源抽屉）

import {
  buildRunAtIsoFromDayHm,
  categoryDisplayLabel,
  defaultFutureHm,
  formatLocalHm,
  formatLocalTime,
  inferTaskCategoryClient,
  sourceDisplayLabel,
} from "../shared/format.js";
import { fillProvenanceDrawer } from "../shared/provenance.js";

export function createSuggestCardController({
  elements,
  invoke,
  getCurrentState,
  getCurrentConfig,
  isPointerInside,
  isFloatingMode,
  isCountdownMode,
  enterState,
  refreshTasks,
  syncWindowHeight,
  showExpandStatus,
  openEditTaskView,
  openProvenanceUrl,
  onShowActionUndo,
}) {
  const {
    suggestCategoryBadgeEl,
    suggestSourceBadgeEl,
    suggestTitleEl,
    suggestReasonEl,
    suggestRuleSummaryEl,
    btnSuggestConfirmEl,
    btnSuggestEditEl,
    btnSuggestDismissEl,
    btnSuggestMuteSourceEl,
    btnSuggestDisableCategoryEl,
    suggestLeadRowEl,
    suggestFuzzyPickerEl,
    suggestFuzzyModeChipsEl,
    suggestFuzzyMinRowEl,
    suggestFuzzyMinsEl,
    suggestFuzzyTimeRowEl,
    suggestFuzzyTimeEl,
    btnSuggestProvToggleEl,
    suggestProvDrawerEl,
  } = elements;

  let activeSuggestTask = null;
  let suggestAutoHideTimer = null;
  let suggestShownAt = 0;
  let suggestFuzzyMode = "countdown";
  let suggestFuzzyDay = "today";

  function clearAutoHideTimer() {
    if (suggestAutoHideTimer) {
      clearTimeout(suggestAutoHideTimer);
      suggestAutoHideTimer = null;
    }
  }

  function scheduleSuggestAutoHide() {
    clearAutoHideTimer();
    if (getCurrentState() !== "suggest") return;
    const hideMs = Math.max(2000, getCurrentConfig()?.fatigue?.suggest_auto_hide_ms ?? 6000);
    suggestAutoHideTimer = setTimeout(() => {
      suggestAutoHideTimer = null;
      const editingFuzzy =
        suggestFuzzyPickerEl &&
        !suggestFuzzyPickerEl.hidden &&
        suggestFuzzyPickerEl.contains(document.activeElement);
      if (getCurrentState() === "suggest" && !isPointerInside() && !editingFuzzy) {
        refreshTasks();
        enterState("idle");
      }
    }, hideMs);
  }

  function renderSuggestCard(task, reason) {
    activeSuggestTask = task;
    const schedType = task?.schedule?.type || "watch";
    const interval = task?.schedule?.check_interval_hours || 12;
    const ruleText = task?.condition?.rule || "条件满足即提醒";
    const hasOpenUrl = (task?.actions || []).some((a) => a.type === "open" && a.target);
    const needsClarify = Boolean(task?.needs_time_clarification);
    const cat = inferTaskCategoryClient(task);
    const catLabel = categoryDisplayLabel(cat);

    if (suggestCategoryBadgeEl) {
      suggestCategoryBadgeEl.textContent = catLabel;
      suggestCategoryBadgeEl.hidden = !catLabel;
    }
    if (btnSuggestDisableCategoryEl) {
      btnSuggestDisableCategoryEl.hidden = cat === "meeting_todo";
    }
    suggestSourceBadgeEl.textContent = sourceDisplayLabel(task?.source);
    suggestTitleEl.textContent = task?.title || "发现可关注事项";
    suggestReasonEl.textContent =
      reason || task?.suggest_reason || "发现你可能想持续跟进的事项";

    if (suggestProvDrawerEl) {
      suggestProvDrawerEl.hidden = true;
      fillProvenanceDrawer(suggestProvDrawerEl, task, { onOpenUrl: openProvenanceUrl });
    }
    if (btnSuggestProvToggleEl) {
      btnSuggestProvToggleEl.textContent = "溯源 ▾";
    }

    if (suggestLeadRowEl) {
      const hasLead =
        !needsClarify &&
        schedType === "once" &&
        Boolean(task?.companion_run_at) &&
        Boolean(task?.schedule?.run_at);
      suggestLeadRowEl.hidden = !hasLead;
      if (hasLead) {
        const curLead = Math.round(
          (new Date(task.companion_run_at).getTime() -
            new Date(task.schedule.run_at).getTime()) /
            60_000,
        );
        for (const chip of suggestLeadRowEl.querySelectorAll("[data-lead]")) {
          chip.classList.toggle("is-selected", Number(chip.dataset.lead) === curLead);
        }
      }
    }

    if (suggestFuzzyPickerEl) {
      suggestFuzzyPickerEl.hidden = !needsClarify;
      if (needsClarify) {
        suggestFuzzyMode = "countdown";
        suggestFuzzyDay = "today";
        if (suggestFuzzyMinsEl) suggestFuzzyMinsEl.value = "15";
        if (suggestFuzzyTimeEl) suggestFuzzyTimeEl.value = defaultFutureHm(30);
        if (suggestFuzzyMinRowEl) {
          suggestFuzzyMinRowEl.hidden = false;
          for (const c of suggestFuzzyMinRowEl.querySelectorAll("[data-mins]")) {
            c.classList.toggle("is-selected", c.dataset.mins === "15");
          }
        }
        if (suggestFuzzyTimeRowEl) suggestFuzzyTimeRowEl.hidden = true;
        if (suggestFuzzyModeChipsEl) {
          for (const c of suggestFuzzyModeChipsEl.querySelectorAll("[data-mode]")) {
            c.classList.toggle("is-selected", c.dataset.mode === "countdown");
          }
        }
      }
    }

    if (needsClarify) {
      suggestRuleSummaryEl.textContent = "时间未明确：请选择倒计时或指定具体几点";
      btnSuggestConfirmEl.textContent = "按选定时间提醒";
    } else if (schedType === "once") {
      const dualTxt = task?.companion_run_at
        ? ` + 准点 ${formatLocalHm(task.companion_run_at)}`
        : "";
      suggestRuleSummaryEl.textContent = `定点提醒：${formatLocalTime(task?.schedule?.run_at)}${dualTxt}${hasOpenUrl ? " · 到点直达原网页" : ""}`;
      btnSuggestConfirmEl.textContent = "设提醒";
    } else if (schedType === "cron") {
      suggestRuleSummaryEl.textContent = `循环提醒：${task?.schedule?.expr || ""}${hasOpenUrl ? " · 直达原网页" : ""}`;
      btnSuggestConfirmEl.textContent = "设提醒";
    } else {
      suggestRuleSummaryEl.textContent = `每 ${interval}h 静默盯：${ruleText}`;
      btnSuggestConfirmEl.textContent = "盯一下";
    }
  }

  suggestLeadRowEl?.addEventListener("click", async (e) => {
    const chip = e.target.closest("[data-lead]");
    if (!chip || !activeSuggestTask) return;
    const leadMinutes = Number(chip.dataset.lead || 15);
    try {
      const updated = await invoke("adjust_task_lead_minutes", {
        id: activeSuggestTask.id,
        leadMinutes,
      });
      renderSuggestCard(updated, updated.suggest_reason);
      await refreshTasks();
      syncWindowHeight();
    } catch (err) {
      console.error("调整提前分钟数失败", err);
    }
  });

  suggestFuzzyModeChipsEl?.addEventListener("click", (e) => {
    const chip = e.target.closest("[data-mode]");
    if (!chip) return;
    suggestFuzzyMode = chip.dataset.mode === "at_time" ? "at_time" : "countdown";
    for (const c of suggestFuzzyModeChipsEl.querySelectorAll("[data-mode]")) {
      c.classList.toggle("is-selected", c.dataset.mode === suggestFuzzyMode);
    }
    if (suggestFuzzyMinRowEl) suggestFuzzyMinRowEl.hidden = suggestFuzzyMode !== "countdown";
    if (suggestFuzzyTimeRowEl) suggestFuzzyTimeRowEl.hidden = suggestFuzzyMode !== "at_time";
    syncWindowHeight();
  });

  suggestFuzzyMinRowEl?.addEventListener("click", (e) => {
    const chip = e.target.closest("[data-mins]");
    if (!chip) return;
    const mins = Number(chip.dataset.mins || 15);
    if (suggestFuzzyMinsEl) suggestFuzzyMinsEl.value = String(mins);
    for (const c of suggestFuzzyMinRowEl.querySelectorAll("[data-mins]")) {
      c.classList.toggle("is-selected", c === chip);
    }
  });

  suggestFuzzyTimeRowEl?.addEventListener("click", (e) => {
    const chip = e.target.closest("[data-day]");
    if (!chip) return;
    suggestFuzzyDay = chip.dataset.day === "tomorrow" ? "tomorrow" : "today";
    for (const c of suggestFuzzyTimeRowEl.querySelectorAll("[data-day]")) {
      c.classList.toggle("is-selected", c === chip);
    }
  });

  btnSuggestProvToggleEl?.addEventListener("click", () => {
    if (!suggestProvDrawerEl) return;
    suggestProvDrawerEl.hidden = !suggestProvDrawerEl.hidden;
    btnSuggestProvToggleEl.textContent = suggestProvDrawerEl.hidden ? "溯源 ▾" : "溯源 ▴";
    syncWindowHeight();
  });

  btnSuggestConfirmEl.addEventListener("click", async () => {
    const targetTask = activeSuggestTask;
    if (!targetTask) {
      enterState("idle");
      return;
    }
    try {
      const isWatch = targetTask.schedule?.type === "watch";
      if (targetTask.needs_time_clarification) {
        const runAtVal =
          suggestFuzzyMode === "at_time"
            ? buildRunAtIsoFromDayHm(suggestFuzzyDay, suggestFuzzyTimeEl?.value)
            : null;
        if (suggestFuzzyMode === "at_time" && !runAtVal) {
          return;
        }
        await invoke("resolve_fuzzy_reminder", {
          id: targetTask.id,
          title: targetTask.title,
          mode: suggestFuzzyMode,
          minutes:
            suggestFuzzyMode === "countdown"
              ? Math.max(1, Number(suggestFuzzyMinsEl?.value || 15))
              : null,
          runAt: runAtVal,
          startCountdown: false,
          source: targetTask.source || "manual",
          provenance: targetTask.provenance || null,
        });
      } else {
        await invoke("confirm_suggestion", { id: targetTask.id, patched: null });
      }
      activeSuggestTask = null;
      await refreshTasks();
      if (isFloatingMode()) {
        await enterState(isCountdownMode() ? "countdown" : "expand", { focusInput: false });
        showExpandStatus(
          isWatch
            ? `已开启条件盯梢「${targetTask.title}」`
            : `已创建提醒「${targetTask.title}」`,
          "accent",
        );
      } else {
        enterState("idle");
      }
    } catch (err) {
      console.error("确认建议失败", err);
    }
  });

  btnSuggestEditEl.addEventListener("click", async () => {
    const targetTask = activeSuggestTask;
    if (!targetTask) {
      enterState("idle");
      return;
    }
    activeSuggestTask = null;
    const retView = targetTask.schedule?.type === "watch" ? "watch" : "upcoming";
    await enterState("expand", { subview: "inbox", focusInput: false });
    openEditTaskView(targetTask, retView);
  });

  btnSuggestDismissEl.addEventListener("click", async () => {
    const targetTask = activeSuggestTask;
    activeSuggestTask = null;
    if (targetTask) {
      try {
        await invoke("dismiss_suggestion", { id: targetTask.id });
      } catch (err) {
        console.error("忽略建议失败", err);
      }
    }
    await refreshTasks();
    enterState("idle");
  });

  btnSuggestMuteSourceEl?.addEventListener("click", async () => {
    const targetTask = activeSuggestTask;
    if (!targetTask) {
      enterState("idle");
      return;
    }
    activeSuggestTask = null;
    try {
      const bucket = await invoke("mute_task_source", { id: targetTask.id });
      await refreshTasks();
      const undoInfo = {
        badge: "已静默来源",
        title: "不再提醒此来源",
        sub: `${bucket} · 5秒内可撤销`,
        onUndo: async () => {
          await invoke("unmute_source", { sourceBucket: bucket });
        },
      };
      if (typeof onShowActionUndo === "function") {
        await onShowActionUndo(undoInfo);
      } else {
        enterState("idle");
      }
    } catch (err) {
      console.error("静默来源失败", err);
      await refreshTasks();
      enterState("idle");
    }
  });

  btnSuggestDisableCategoryEl?.addEventListener("click", async () => {
    const targetTask = activeSuggestTask;
    if (!targetTask) {
      enterState("idle");
      return;
    }
    const cat = inferTaskCategoryClient(targetTask);
    if (cat === "meeting_todo") return;
    const prevPolicy = getCurrentConfig()?.sensors?.scene_policies?.[cat] || "suggest";
    const label = categoryDisplayLabel(cat) || cat;
    activeSuggestTask = null;
    try {
      await invoke("set_category_policy", {
        category: cat,
        policy: "off",
        dismissTaskId: targetTask.id,
      });
      await refreshTasks();
      const undoInfo = {
        badge: "已关闭场景",
        title: `已关闭「${label}」场景`,
        sub: "可在设置页随时重新开启 · 5秒内可撤销",
        onUndo: async () => {
          await invoke("set_category_policy", {
            category: cat,
            policy: prevPolicy,
            dismissTaskId: null,
          });
        },
      };
      if (typeof onShowActionUndo === "function") {
        await onShowActionUndo(undoInfo);
      } else {
        enterState("idle");
      }
    } catch (err) {
      console.error("关闭场景失败", err);
      await refreshTasks();
      enterState("idle");
    }
  });

  return {
    renderSuggestCard,
    scheduleSuggestAutoHide,
    clearAutoHideTimer,
    markShown: () => {
      suggestShownAt = Date.now();
    },
    getShownAt: () => suggestShownAt,
    getActiveTask: () => activeSuggestTask,
    clearActiveTask: () => {
      activeSuggestTask = null;
    },
  };
}
