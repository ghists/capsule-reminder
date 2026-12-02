// 设置页日历与日程工作台（含法定节假日/调休角标、行内模糊时间澄清与 .ics 导入导出）

import {
  buildRunAtIsoFromDayHm,
  defaultFutureHm,
  formatLocalIsoWithOffset,
  sourceDisplayLabel,
  stripLeadSuffix,
} from "../shared/format.js";
import { buildSettingsProvenanceDrawer } from "../shared/provenance.js";

export function createCalendarController({
  elements,
  invoke,
  setFooterStatus,
  onTasksMutated,
  onEditTaskInSystem,
  openProvenanceUrl,
}) {
  const {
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
  } = elements;

  const initNow = new Date();
  let calYear = initNow.getFullYear();
  let calMonth = initNow.getMonth() + 1;
  let calSelectedDate = `${initNow.getFullYear()}-${String(initNow.getMonth() + 1).padStart(2, "0")}-${String(initNow.getDate()).padStart(2, "0")}`;
  let calOccurrences = [];
  let calDayBadges = {};

  function getFilteredCalendarOccurrences() {
    const filterVal = calFilterTypeEl?.value || "all";
    return calOccurrences.filter((occ) => {
      if (filterVal === "all") return true;
      if (filterVal === "pending_confirm") {
        return occ.status === "pending_confirm" || occ.needs_time_clarification;
      }
      return occ.schedule_type === filterVal && occ.status !== "pending_confirm";
    });
  }

  function formatCalDateHeading(isoDate) {
    const m = String(isoDate || "").match(/^(\d{4})-(\d{2})-(\d{2})$/);
    if (!m) return isoDate || "当前日期";
    const d = new Date(Number(m[1]), Number(m[2]) - 1, Number(m[3]));
    const weekdays = ["周日", "周一", "周二", "周三", "周四", "周五", "周六"];
    const badge = calDayBadges[isoDate];
    const badgeNote = badge ? ` · ${badge.name} (${badge.label})` : "";
    return `${Number(m[1])}年${Number(m[2])}月${Number(m[3])}日 · ${weekdays[d.getDay()]}${badgeNote}`;
  }

  function renderCalendarGrid() {
    if (!calGridEl || !calMonthLabelEl) return;
    calMonthLabelEl.textContent = `${calYear} 年 ${calMonth} 月`;
    calGridEl.innerHTML = "";

    const filtered = getFilteredCalendarOccurrences();
    const byDate = new Map();
    for (const occ of filtered) {
      if (!byDate.has(occ.date)) byDate.set(occ.date, []);
      byDate.get(occ.date).push(occ);
    }

    const nowD = new Date();
    const todayStr = `${nowD.getFullYear()}-${String(nowD.getMonth() + 1).padStart(2, "0")}-${String(nowD.getDate()).padStart(2, "0")}`;

    const firstDay = new Date(calYear, calMonth - 1, 1);
    const startOffset = (firstDay.getDay() + 6) % 7; // 周一为每周第1天
    const daysInMonth = new Date(calYear, calMonth, 0).getDate();
    const totalCells = Math.ceil((startOffset + daysInMonth) / 7) * 7;

    const pad = (n) => String(n).padStart(2, "0");
    const baseStart = new Date(calYear, calMonth - 1, 1 - startOffset);

    for (let i = 0; i < totalCells; i++) {
      const cellDate = new Date(baseStart.getFullYear(), baseStart.getMonth(), baseStart.getDate() + i);
      const cellY = cellDate.getFullYear();
      const cellM = cellDate.getMonth() + 1;
      const cellD = cellDate.getDate();
      const dateKey = `${cellY}-${pad(cellM)}-${pad(cellD)}`;
      const isOtherMonth = cellY !== calYear || cellM !== calMonth;
      const items = byDate.get(dateKey) || [];
      const dayBadge = calDayBadges[dateKey] || null;

      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "cal-cell";
      btn.dataset.date = dateKey;
      if (isOtherMonth) btn.classList.add("is-other-month");
      if (dateKey === todayStr) btn.classList.add("is-today");
      if (dateKey === calSelectedDate) btn.classList.add("is-selected");
      if (dayBadge?.kind === "holiday") btn.classList.add("is-cn-holiday");
      if (dayBadge?.kind === "workday") btn.classList.add("is-cn-workday");

      const head = document.createElement("div");
      head.className = "cal-cell-head";

      const dayTop = document.createElement("div");
      dayTop.className = "cal-day-top";

      const numEl = document.createElement("span");
      numEl.className = "cal-day-num";
      numEl.textContent = String(cellD);
      dayTop.appendChild(numEl);

      if (dayBadge) {
        const holTag = document.createElement("span");
        holTag.className =
          dayBadge.kind === "workday"
            ? "cal-holiday-tag is-work"
            : "cal-holiday-tag is-off";
        holTag.textContent = dayBadge.label;
        holTag.title = dayBadge.name;
        dayTop.appendChild(holTag);
      }

      head.appendChild(dayTop);

      if (items.length > 0) {
        const badgeEl = document.createElement("span");
        badgeEl.className = "cal-day-badge";
        badgeEl.textContent = String(items.length);
        head.appendChild(badgeEl);
      }

      const evBox = document.createElement("div");
      evBox.className = "cal-cell-events";
      for (const occ of items.slice(0, 3)) {
        const pill = document.createElement("div");
        pill.className = "cal-event-pill";
        if (occ.status === "pending_confirm" || occ.needs_time_clarification) {
          pill.classList.add("is-pending");
        } else if (occ.schedule_type === "watch") {
          pill.classList.add("is-watch");
        }
        pill.textContent = `${occ.time_label} ${stripLeadSuffix(occ.title)}`;
        evBox.appendChild(pill);
      }
      if (items.length > 3) {
        const more = document.createElement("div");
        more.className = "cal-timeline-sub";
        more.textContent = `+${items.length - 3} 项`;
        evBox.appendChild(more);
      }

      btn.append(head, evBox);
      btn.addEventListener("click", async () => {
        calSelectedDate = dateKey;
        if (isOtherMonth) {
          calYear = cellY;
          calMonth = cellM;
          await refreshCalendarMonth();
        } else {
          renderCalendarGrid();
          renderSelectedDayPanel();
        }
      });
      calGridEl.appendChild(btn);
    }
  }

  function buildInlineClarifyBox(occ) {
    const box = document.createElement("div");
    box.className = "cal-inline-clarify";

    let mode = "countdown";
    let day = "today";

    const modeRow = document.createElement("div");
    modeRow.className = "cal-clarify-row";

    const modeCdBtn = document.createElement("button");
    modeCdBtn.type = "button";
    modeCdBtn.className = "btn-chip is-active";
    modeCdBtn.dataset.clarifyMode = "countdown";
    modeCdBtn.textContent = "倒计时后";

    const modeTimeBtn = document.createElement("button");
    modeTimeBtn.type = "button";
    modeTimeBtn.className = "btn-chip";
    modeTimeBtn.dataset.clarifyMode = "at_time";
    modeTimeBtn.textContent = "指定时间";

    modeRow.append(modeCdBtn, modeTimeBtn);

    const cdRow = document.createElement("div");
    cdRow.className = "cal-clarify-row";
    const minsInput = document.createElement("input");
    minsInput.type = "number";
    minsInput.min = "1";
    minsInput.max = "1440";
    minsInput.value = "15";
    minsInput.className = "cal-clarify-num";

    const presetChips = [10, 15, 30, 60].map((m) => {
      const chip = document.createElement("button");
      chip.type = "button";
      chip.className = m === 15 ? "btn-chip is-active" : "btn-chip";
      chip.dataset.clarifyMins = String(m);
      chip.textContent = m === 60 ? "1小时" : `${m}分`;
      chip.addEventListener("click", () => {
        minsInput.value = String(m);
        for (const c of presetChips) c.classList.toggle("is-active", c === chip);
      });
      return chip;
    });
    cdRow.append(...presetChips, minsInput);

    const timeRow = document.createElement("div");
    timeRow.className = "cal-clarify-row";
    timeRow.hidden = true;
    const dayTodayBtn = document.createElement("button");
    dayTodayBtn.type = "button";
    dayTodayBtn.className = "btn-chip is-active";
    dayTodayBtn.textContent = "今天";
    const dayTmrBtn = document.createElement("button");
    dayTmrBtn.type = "button";
    dayTmrBtn.className = "btn-chip";
    dayTmrBtn.textContent = "明天";
    dayTodayBtn.addEventListener("click", () => {
      day = "today";
      dayTodayBtn.classList.add("is-active");
      dayTmrBtn.classList.remove("is-active");
    });
    dayTmrBtn.addEventListener("click", () => {
      day = "tomorrow";
      dayTmrBtn.classList.add("is-active");
      dayTodayBtn.classList.remove("is-active");
    });

    const timeInput = document.createElement("input");
    timeInput.type = "time";
    timeInput.className = "cal-clarify-time";
    timeInput.value = defaultFutureHm(30);
    timeRow.append(dayTodayBtn, dayTmrBtn, timeInput);

    modeCdBtn.addEventListener("click", () => {
      mode = "countdown";
      modeCdBtn.classList.add("is-active");
      modeTimeBtn.classList.remove("is-active");
      cdRow.hidden = false;
      timeRow.hidden = true;
    });
    modeTimeBtn.addEventListener("click", () => {
      mode = "at_time";
      modeTimeBtn.classList.add("is-active");
      modeCdBtn.classList.remove("is-active");
      cdRow.hidden = true;
      timeRow.hidden = false;
    });

    const submitRow = document.createElement("div");
    submitRow.className = "cal-clarify-row";
    const applyBtn = document.createElement("button");
    applyBtn.type = "button";
    applyBtn.className = "btn-primary btn-xs";
    applyBtn.textContent = "确认设提醒";
    applyBtn.addEventListener("click", async () => {
      const minutes =
        mode === "countdown" ? Math.max(1, Number(minsInput.value || 15)) : null;
      const runAt =
        mode === "at_time" ? buildRunAtIsoFromDayHm(day, timeInput.value) : null;
      if (mode === "at_time" && !runAt) {
        setFooterStatus("请选择有效的 HH:MM 时刻", "error");
        return;
      }
      applyBtn.disabled = true;
      try {
        await invoke("resolve_fuzzy_reminder", {
          id: occ.task_id,
          title: occ.title,
          mode,
          minutes,
          runAt,
          startCountdown: false,
          source: occ.source || "manual",
          provenance: occ.provenance || null,
        });
        await refreshCalendarMonth();
        await onTasksMutated?.();
        setFooterStatus(`已明确「${occ.title}」的具体提醒时间`, "ok");
      } catch (err) {
        setFooterStatus(String(err), "error");
      } finally {
        applyBtn.disabled = false;
      }
    });
    submitRow.appendChild(applyBtn);

    box.append(modeRow, cdRow, timeRow, submitRow);
    return box;
  }

  function renderSelectedDayPanel() {
    if (!calDayListEl || !calSelectedDateLabelEl || !calDayCountEl) return;
    calSelectedDateLabelEl.textContent = formatCalDateHeading(calSelectedDate);

    const dayItems = getFilteredCalendarOccurrences().filter((occ) => occ.date === calSelectedDate);
    calDayCountEl.textContent = `${dayItems.length} 项`;
    calDayListEl.innerHTML = "";

    if (dayItems.length === 0) {
      const li = document.createElement("li");
      li.className = "field-hint";
      li.textContent = "该日暂无匹配日程，可在下方直接创建属于这一天的定时提醒。";
      calDayListEl.appendChild(li);
      return;
    }

    for (const occ of dayItems) {
      const li = document.createElement("li");
      li.className = "cal-timeline-item";

      const row = document.createElement("div");
      row.className = "cal-timeline-row";

      const timeEl = document.createElement("span");
      timeEl.className = "cal-timeline-time";
      timeEl.textContent = occ.time_label;

      const mainEl = document.createElement("div");
      mainEl.className = "cal-timeline-main";
      const titleEl = document.createElement("div");
      titleEl.className = "cal-timeline-title";
      titleEl.textContent = occ.title;
      const subEl = document.createElement("div");
      subEl.className = "cal-timeline-sub";
      const typeTag =
        occ.schedule_type === "cron"
          ? "循环"
          : occ.schedule_type === "interval"
            ? "间隔循环"
            : occ.schedule_type === "watch"
              ? "条件监控"
              : occ.is_companion
                ? "准点正提醒"
                : "单次";
      const stateTag = occ.needs_time_clarification
        ? "待明确具体时间"
        : occ.status === "pending_confirm"
          ? "待确认建议"
          : occ.enabled
            ? "已启用"
            : "已暂停";
      subEl.textContent = `${typeTag} · ${stateTag} · ${sourceDisplayLabel(occ.source, "系统创建")}`;
      mainEl.append(titleEl, subEl);

      const ops = document.createElement("div");
      ops.className = "task-manage-ops";

      const drawer = buildSettingsProvenanceDrawer(
        occ.provenance,
        "",
        occ.source,
        null,
        { onOpenUrl: openProvenanceUrl }
      );
      const provBtn = document.createElement("button");
      provBtn.type = "button";
      provBtn.className = "btn-ghost";
      provBtn.textContent = "溯源";
      provBtn.addEventListener("click", () => {
        drawer.hidden = !drawer.hidden;
        provBtn.textContent = drawer.hidden ? "溯源" : "收起";
      });
      ops.appendChild(provBtn);

      const clarifyBox = occ.needs_time_clarification ? buildInlineClarifyBox(occ) : null;
      if (clarifyBox) {
        const clarifyToggleBtn = document.createElement("button");
        clarifyToggleBtn.type = "button";
        clarifyToggleBtn.className = "btn-secondary btn-compact cal-clarify-toggle";
        clarifyToggleBtn.textContent = "收起设时";
        clarifyToggleBtn.addEventListener("click", () => {
          clarifyBox.hidden = !clarifyBox.hidden;
          clarifyToggleBtn.textContent = clarifyBox.hidden ? "明确时间" : "收起设时";
        });
        ops.appendChild(clarifyToggleBtn);
      } else if (occ.status === "pending_confirm") {
        const confirmBtn = document.createElement("button");
        confirmBtn.type = "button";
        confirmBtn.className = "btn-secondary btn-compact";
        confirmBtn.textContent = occ.schedule_type === "watch" ? "盯一下" : "设提醒";
        confirmBtn.addEventListener("click", async () => {
          try {
            await invoke("confirm_suggestion", { id: occ.task_id, patched: null });
            await refreshCalendarMonth();
            await onTasksMutated?.();
            setFooterStatus(`已启用「${occ.title}」`, "ok");
          } catch (err) {
            setFooterStatus(String(err), "error");
          }
        });
        ops.appendChild(confirmBtn);
      }

      const editJumpBtn = document.createElement("button");
      editJumpBtn.type = "button";
      editJumpBtn.className = "btn-ghost";
      editJumpBtn.textContent = "编辑";
      editJumpBtn.addEventListener("click", async () => {
        try {
          const all = await invoke("list_tasks");
          const found = all.find((t) => t.id === occ.task_id);
          if (found) {
            onEditTaskInSystem?.(found);
          }
        } catch (err) {
          setFooterStatus(String(err), "error");
        }
      });

      const delBtn = document.createElement("button");
      delBtn.type = "button";
      delBtn.className = "btn-danger-mini";
      delBtn.textContent = "删除";
      delBtn.addEventListener("click", async () => {
        try {
          await invoke("delete_task", { id: occ.task_id });
          await refreshCalendarMonth();
          await onTasksMutated?.();
          setFooterStatus(`已删除「${occ.title}」`, "info");
        } catch (err) {
          setFooterStatus(String(err), "error");
        }
      });

      ops.append(editJumpBtn, delBtn);
      row.append(timeEl, mainEl, ops);
      li.appendChild(row);
      if (clarifyBox) li.appendChild(clarifyBox);
      li.appendChild(drawer);
      calDayListEl.appendChild(li);
    }
  }

  async function refreshCalendarMonth() {
    try {
      const view = await invoke("list_calendar_month", { year: calYear, month: calMonth });
      calOccurrences = Array.isArray(view?.occurrences) ? view.occurrences : [];
      calDayBadges = view?.day_badges && typeof view.day_badges === "object" ? view.day_badges : {};
      renderCalendarGrid();
      renderSelectedDayPanel();
    } catch (err) {
      setFooterStatus(`加载日历日程失败：${err}`, "error");
    }
  }

  btnCalPrevEl?.addEventListener("click", () => {
    calMonth -= 1;
    if (calMonth < 1) {
      calMonth = 12;
      calYear -= 1;
    }
    calSelectedDate = `${calYear}-${String(calMonth).padStart(2, "0")}-01`;
    refreshCalendarMonth();
  });

  btnCalNextEl?.addEventListener("click", () => {
    calMonth += 1;
    if (calMonth > 12) {
      calMonth = 1;
      calYear += 1;
    }
    calSelectedDate = `${calYear}-${String(calMonth).padStart(2, "0")}-01`;
    refreshCalendarMonth();
  });

  btnCalTodayEl?.addEventListener("click", () => {
    const n = new Date();
    calYear = n.getFullYear();
    calMonth = n.getMonth() + 1;
    calSelectedDate = `${calYear}-${String(calMonth).padStart(2, "0")}-${String(n.getDate()).padStart(2, "0")}`;
    refreshCalendarMonth();
  });

  calFilterTypeEl?.addEventListener("change", () => {
    renderCalendarGrid();
    renderSelectedDayPanel();
  });

  btnCalImportIcsEl?.addEventListener("click", async () => {
    try {
      const res = await invoke("import_calendar_ics", {});
      if ((res?.imported || 0) === 0 && (res?.skipped || 0) === 0) {
        return;
      }
      await refreshCalendarMonth();
      await onTasksMutated?.();
      setFooterStatus(
        `已从 .ics 导入 ${res.imported || 0} 条日程（跳过 ${res.skipped || 0} 条过期或重复事件）`,
        "ok"
      );
    } catch (err) {
      setFooterStatus(`导入 .ics 失败：${err}`, "error");
    }
  });

  btnCalExportIcsEl?.addEventListener("click", async () => {
    try {
      const savedPath = await invoke("export_calendar_ics", {});
      if (savedPath) {
        setFooterStatus(`已导出日历到 ${savedPath}`, "ok");
      }
    } catch (err) {
      setFooterStatus(`导出 .ics 失败：${err}`, "error");
    }
  });

  calQuickAddFormEl?.addEventListener("submit", async (e) => {
    e.preventDefault();
    if (!calAddFeedbackEl) return;
    calAddFeedbackEl.textContent = "";
    const title = calAddTitleEl?.value?.trim() || "";
    const hm = calAddTimeEl?.value?.trim() || "";
    if (!title || !hm) {
      calAddFeedbackEl.textContent = "请填写标题和具体时间";
      calAddFeedbackEl.dataset.tone = "error";
      return;
    }
    const mDate = calSelectedDate.match(/^(\d{4})-(\d{2})-(\d{2})$/);
    const mTime = hm.match(/^(\d{2}):(\d{2})$/);
    if (!mDate || !mTime) {
      calAddFeedbackEl.textContent = "日期或时间格式无效";
      calAddFeedbackEl.dataset.tone = "error";
      return;
    }
    const targetDt = new Date(
      Number(mDate[1]),
      Number(mDate[2]) - 1,
      Number(mDate[3]),
      Number(mTime[1]),
      Number(mTime[2]),
      0,
      0
    );
    if (targetDt.getTime() <= Date.now()) {
      calAddFeedbackEl.textContent = "所选日期时间已过去，请选择未来时刻";
      calAddFeedbackEl.dataset.tone = "error";
      return;
    }
    const notifyMsg = calAddNotifyEl?.value?.trim() || title;
    const nowIso = formatLocalIsoWithOffset(new Date());
    const payload = {
      id: "",
      title,
      enabled: true,
      schedule: {
        type: "once",
        expr: null,
        run_at: formatLocalIsoWithOffset(targetDt),
        timezone: "local",
        missed_policy: "skip",
      },
      actions: [{ type: "notify", message: notifyMsg, sound: true }],
      provenance: {
        captured_at: nowIso,
        source_label: "日历工作台手动创建",
        app_or_window: null,
        source_url: null,
        matched_snippet: `${calSelectedDate} ${hm} ${title}`,
        rule_reason: "在日历与日程视图按选中日期快捷创建",
      },
      state: {
        created_at: null,
        last_run_at: null,
        next_run_at: null,
        snooze_until: null,
        paused: false,
      },
    };
    try {
      const saved = await invoke("save_task", { task: payload });
      calAddTitleEl.value = "";
      if (calAddNotifyEl) calAddNotifyEl.value = "";
      calAddFeedbackEl.textContent = `已添加到 ${calSelectedDate}：「${saved.title}」`;
      calAddFeedbackEl.dataset.tone = "ok";
      await refreshCalendarMonth();
      await onTasksMutated?.();
    } catch (err) {
      calAddFeedbackEl.textContent = String(err);
      calAddFeedbackEl.dataset.tone = "error";
    }
  });

  return {
    refreshCalendarMonth,
    renderCalendarGrid,
    renderSelectedDayPanel,
  };
}
