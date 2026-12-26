// 倒计时与循环番茄钟视图控制器（滚轮逐段调时、内联编辑、专注统计）

import { formatCountdown } from "../shared/format.js";

export function parseDirectTimeInput(raw) {
  const text = String(raw || "").trim();
  if (!text) return null;

  let m = text.match(/^(\d+):(\d{1,2}):(\d{1,2})$/);
  if (m) {
    const secs = Number(m[1]) * 3600 + Number(m[2]) * 60 + Number(m[3]);
    return secs >= 1 && secs <= 359999 ? secs : null;
  }

  m = text.match(/^(\d+):(\d{1,2})$/);
  if (m) {
    const secs = Number(m[1]) * 60 + Number(m[2]);
    return secs >= 1 && secs <= 359999 ? secs : null;
  }

  if (/^\d+(?:\.\d+)?$/.test(text)) {
    const secs = Math.round(Number(text) * 60);
    return secs >= 1 && secs <= 359999 ? secs : null;
  }

  m = text.match(
    /^(?:(\d+)\s*(?:h|hr|小时))?\s*(?:(\d+)\s*(?:m|min|分|分钟))?\s*(?:(\d+)\s*(?:s|sec|秒))?$/i,
  );
  if (m && (m[1] || m[2] || m[3])) {
    const secs =
      (Number(m[1]) || 0) * 3600 + (Number(m[2]) || 0) * 60 + (Number(m[3]) || 0);
    return secs >= 1 && secs <= 359999 ? secs : null;
  }

  return null;
}

export function parseTimerSlashArgs(rawArgs) {
  const trimmed = rawArgs.trim();
  if (!trimmed) return null;

  const firstSpace = trimmed.search(/\s/);
  const head = firstSpace === -1 ? trimmed : trimmed.slice(0, firstSpace);
  const tail = firstSpace === -1 ? "" : trimmed.slice(firstSpace + 1).trim();

  const m = head.match(/^(\d+)(s|sec|秒|m|min|分|分钟|h|hr|小时)?$/i);
  if (!m) return null;
  const num = Number(m[1]);
  if (!Number.isFinite(num) || num <= 0) return null;
  const unit = (m[2] || "m").toLowerCase();

  let secs = num * 60;
  if (unit === "s" || unit === "sec" || unit === "秒") {
    secs = num;
  } else if (unit === "h" || unit === "hr" || unit === "小时") {
    secs = num * 3600;
  }

  const title = tail || `${head} 倒计时`;
  return { durationSecs: secs, title };
}

export function getLiveCountdownRemaining(cd) {
  if (cd.status === "running" && cd.end_at) {
    const diff = Math.ceil((new Date(cd.end_at).getTime() - Date.now()) / 1000);
    return Math.max(0, diff);
  }
  return Math.max(0, cd.remaining_secs ?? 0);
}

function pad2(n) {
  return String(Math.max(0, Math.floor(n))).padStart(2, "0");
}

function triggerSegmentRoll(segEl, dir) {
  if (!segEl) return;
  segEl.classList.remove("roll-up", "roll-down");
  void segEl.offsetWidth;
  segEl.classList.add(dir > 0 ? "roll-up" : "roll-down");
}

export function createCountdownController({
  elements,
  invoke,
  getCachedTasks,
  getCurrentState,
  isClickThrough,
  getSuppressClickUntil,
  showCdHint,
  syncWindowHeight,
}) {
  const {
    cdTitleEl,
    cdTitleInputEl,
    cdStatusBadgeEl,
    cdDisplayEl,
    cdSegHEl,
    cdSegMEl,
    cdSegSEl,
    cdSepHEl,
    cdValHEl,
    cdValMEl,
    cdValSEl,
    cdInlineInputEl,
    cdProgressFillEl,
    btnCdPrimaryEl,
    btnCdAdd1El,
    btnCdResetEl,
    btnCdCustomToggleEl,
    cdCustomFormEl,
    cdCustomTitleEl,
    cdCustomMinEl,
    cdCustomSecEl,
    cdNextTaskBarEl,
    btnCdPomoCycleEl,
    cdFocusStatsEl,
    presetBtns,
  } = elements;

  const picker = document.getElementById("cd-picker");
  picker.addEventListener("change", async () => {
    try {
      countdownState = await invoke("select_countdown", {id: picker.value});
      collapseInlineEditors();
      renderCountdownView();
    } catch (err) {
      picker.value = countdownState.id;
      showCdHint(String(err), "error");
    }
  });

  let countdownState = {
    title: "专注倒计时",
    total_secs: 1500,
    remaining_secs: 1500,
    status: "idle",
    end_at: null,
    pomodoro_enabled: false,
    pomodoro_phase: "none",
    focus_secs: 1500,
    break_secs: 300,
    completed_pomodoros: 0,
  };
  let focusStats = {
    today_pomodoros: 0,
    today_focus_minutes: 0,
    total_focus_sessions: 0,
  };

  let pendingWheelDelta = 0;
  let pendingWheelTimer = null;
  let optimisticDisplaySecs = null;
  let committingInlineTime = false;
  let committingTitleEdit = false;

  function renderCountdownDigits(totalSecs) {
    const clamped = Math.max(0, Math.min(359999, Math.round(totalSecs)));
    const h = Math.floor(clamped / 3600);
    const m = Math.floor((clamped % 3600) / 60);
    const s = clamped % 60;

    cdSegHEl.hidden = h <= 0;
    cdSepHEl.hidden = h <= 0;
    cdValHEl.textContent = h > 0 ? pad2(h) : "";
    cdSepHEl.textContent = h > 0 ? ":" : "";
    cdValMEl.textContent = pad2(m);
    cdValSEl.textContent = pad2(s);
  }

  function renderCountdownNextTask() {
    const tasks = getCachedTasks() || [];
    const nextTask = tasks
      .filter((t) => (t.enabled || t.state?.snooze_until) && getEffectiveRunAtLocal(t))
      .sort((a, b) => new Date(getEffectiveRunAtLocal(a)) - new Date(getEffectiveRunAtLocal(b)))[0];

    if (!nextTask) {
      cdNextTaskBarEl.hidden = true;
      cdNextTaskBarEl.textContent = "";
      return;
    }
    cdNextTaskBarEl.hidden = false;
    cdNextTaskBarEl.textContent = `下一任务：${nextTask.title} · ${formatCountdown(getEffectiveRunAtLocal(nextTask))}`;
  }

  function getEffectiveRunAtLocal(task) {
    return task?.state?.snooze_until || task?.schedule?.run_at || null;
  }

  function renderCountdownView() {
    const cd = countdownState || {};
    const rem =
      optimisticDisplaySecs !== null ? optimisticDisplaySecs : getLiveCountdownRemaining(cd);
    const total = Math.max(1, cd.total_secs || 1500);
    const pct = Math.min(100, Math.max(0, (rem / total) * 100));

    if (cdTitleInputEl.hidden) {
      cdTitleEl.textContent = cd.title || "专注倒计时";
    }
    if (cdInlineInputEl.hidden) {
      renderCountdownDigits(rem);
    }
    cdProgressFillEl.style.width = `${pct.toFixed(1)}%`;

    const statusMap = {
      idle: "待机",
      running: "计时中",
      paused: "已暂停",
      finished: "已结束",
    };
    if (cdStatusBadgeEl) {
      if (cd.pomodoro_enabled && cd.status === "running") {
        cdStatusBadgeEl.textContent =
          cd.pomodoro_phase === "short_break"
            ? `休息中 · 第${cd.completed_pomodoros || 1}轮`
            : `专注中 · 第${(cd.completed_pomodoros || 0) + 1}轮`;
      } else {
        cdStatusBadgeEl.textContent = statusMap[cd.status] || "待机";
      }
      cdStatusBadgeEl.classList.toggle("is-error", cd.status === "finished");
    }

    if (btnCdPomoCycleEl) {
      const pomoOn = Boolean(cd.pomodoro_enabled);
      btnCdPomoCycleEl.classList.toggle("is-selected", pomoOn);
      btnCdPomoCycleEl.textContent = pomoOn
        ? cd.pomodoro_phase === "short_break"
          ? "循环番茄：短休中"
          : "循环番茄：开"
        : "循环番茄：关";
    }
    if (cdFocusStatsEl) {
      cdFocusStatsEl.textContent = `今日 ${focusStats.today_pomodoros ?? 0} 番茄 · ${focusStats.today_focus_minutes ?? 0}分`;
    }

    if (cd.status === "running") {
      btnCdPrimaryEl.textContent = "暂停";
    } else if (cd.status === "paused") {
      btnCdPrimaryEl.textContent = "继续";
    } else if (cd.status === "finished") {
      btnCdPrimaryEl.textContent = "再来一次";
    } else {
      btnCdPrimaryEl.textContent = "开始";
    }

    renderCountdownNextTask();
  }

  async function refreshFocusStats() {
    try {
      const st = await invoke("get_focus_stats");
      if (st) {
        focusStats = st;
        if (cdFocusStatsEl) {
          cdFocusStatsEl.textContent = `今日 ${st.today_pomodoros ?? 0} 番茄 · ${st.today_focus_minutes ?? 0}分`;
        }
      }
    } catch {
      // 忽略统计加载异常
    }
  }

  async function refreshCountdownState() {
    try {
      const entries = await invoke("list_countdowns");
      countdownState = entries[0];
      const names = {idle:"待机",running:"运行",paused:"暂停",finished:"结束"};
      picker.replaceChildren(...entries.map((t,i) =>
        new Option((i+1) + " · " + t.title + "（" + names[t.status] + "）", t.id)));
      picker.value = countdownState.id;
      picker.hidden = entries.length <= 1;
      if (getCurrentState() === "countdown") {
        renderCountdownView();
      }
    } catch (err) {
      showCdHint("计时器读取失败：" + err, "error");
    }
  }

  function collapseInlineEditors() {
    if (!cdInlineInputEl.hidden) {
      cdInlineInputEl.hidden = true;
      cdDisplayEl.hidden = false;
    }
    if (!cdTitleInputEl.hidden) {
      cdTitleInputEl.hidden = true;
      cdTitleEl.hidden = false;
    }
  }

  function isEditingInline() {
    return !cdInlineInputEl.hidden || !cdTitleInputEl.hidden;
  }

  btnCdPrimaryEl.addEventListener("click", async () => {
    showCdHint("");
    try {
      if (countdownState.status === "running") {
        countdownState = await invoke("pause_countdown", {id: countdownState.id});
      } else if (countdownState.status === "paused") {
        countdownState = await invoke("resume_countdown", {id: countdownState.id});
      } else if (countdownState.pomodoro_enabled) {
        const focusSecs = countdownState.focus_secs > 0 ? countdownState.focus_secs : 1500;
        const breakSecs = countdownState.break_secs > 0 ? countdownState.break_secs : 300;
        countdownState = await invoke("start_task_pomodoro", {
          taskId: countdownState.linked_task_id || null,
          title: countdownState.title || "番茄专注",
          focusSecs,
          breakSecs,
        });
      } else {
        const secs = countdownState.total_secs > 0 ? countdownState.total_secs : 1500;
        countdownState = await invoke("start_countdown", {
          title: countdownState.title || "专注倒计时",
          durationSecs: secs,
        });
      }
      renderCountdownView();
    } catch (err) {
      showCdHint(String(err), "error");
    }
  });

  btnCdPomoCycleEl?.addEventListener("click", async () => {
    showCdHint("");
    try {
      const nextEnabled = !Boolean(countdownState.pomodoro_enabled);
      countdownState = await invoke("set_pomodoro_cycle", { id: countdownState.id, enabled: nextEnabled });
      renderCountdownView();
      showCdHint(
        nextEnabled ? "已开启循环番茄（专注结束后自动进入短休）" : "已关闭循环番茄模式",
        "accent",
      );
    } catch (err) {
      showCdHint(String(err), "error");
    }
  });

  btnCdAdd1El.addEventListener("click", async () => {
    showCdHint("");
    try {
      countdownState = await invoke("add_countdown_seconds", { id: countdownState.id, deltaSecs: 60 });
      renderCountdownView();
    } catch (err) {
      showCdHint(String(err), "error");
    }
  });

  btnCdResetEl.addEventListener("click", async () => {
    showCdHint("");
    try {
      countdownState = await invoke("reset_countdown", {id: countdownState.id});
      renderCountdownView();
    } catch (err) {
      showCdHint(String(err), "error");
    }
  });

  for (const presetBtn of presetBtns) {
    presetBtn.addEventListener("click", async () => {
      showCdHint("");
      const secs = Number(presetBtn.dataset.secs) || 300;
      const title = presetBtn.dataset.label || "专注倒计时";
      try {
        countdownState = await invoke("start_countdown", { title, durationSecs: secs });
        cdCustomFormEl.hidden = true;
        renderCountdownView();
        syncWindowHeight();
      } catch (err) {
        showCdHint(String(err), "error");
      }
    });
  }

  btnCdCustomToggleEl.addEventListener("click", () => {
    cdCustomFormEl.hidden = !cdCustomFormEl.hidden;
    syncWindowHeight();
    if (!cdCustomFormEl.hidden) {
      cdCustomMinEl.focus();
    }
  });

  cdCustomFormEl.addEventListener("submit", async (e) => {
    e.preventDefault();
    showCdHint("");
    const mins = Math.max(0, Number(cdCustomMinEl.value) || 0);
    const secs = Math.max(0, Number(cdCustomSecEl.value) || 0);
    const total = mins * 60 + secs;
    if (total <= 0) {
      showCdHint("请填写至少 1 秒倒计时时长", "error");
      return;
    }
    const title =
      cdCustomTitleEl.value.trim() ||
      `${mins > 0 ? `${mins}分` : ""}${secs > 0 ? `${secs}秒` : ""}倒计时`;
    try {
      countdownState = await invoke("start_countdown", { title, durationSecs: total });
      cdCustomFormEl.hidden = true;
      renderCountdownView();
      syncWindowHeight();
    } catch (err) {
      showCdHint(String(err), "error");
    }
  });

  const SEGMENT_STEPS = { h: 3600, m: 60, s: 1 };

  for (const segEl of [cdSegHEl, cdSegMEl, cdSegSEl]) {
    segEl.addEventListener(
      "wheel",
      (e) => {
        if (isClickThrough() || !cdInlineInputEl.hidden) return;
        e.preventDefault();
        e.stopPropagation();

        const unit = segEl.dataset.unit;
        const baseStep = SEGMENT_STEPS[unit] || 60;
        const step = unit === "s" && e.shiftKey ? 10 : baseStep;
        const dir = e.deltaY < 0 ? 1 : -1;

        const currentBase =
          optimisticDisplaySecs !== null
            ? optimisticDisplaySecs
            : getLiveCountdownRemaining(countdownState);
        const nextSecs = Math.min(359999, Math.max(1, currentBase + step * dir));
        const actualDelta = nextSecs - currentBase;

        optimisticDisplaySecs = nextSecs;
        pendingWheelDelta += actualDelta;
        renderCountdownDigits(nextSecs);
        triggerSegmentRoll(segEl, dir);

        if (pendingWheelTimer) {
          clearTimeout(pendingWheelTimer);
        }
        pendingWheelTimer = setTimeout(async () => {
          const delta = pendingWheelDelta;
          const targetSecs = optimisticDisplaySecs;
          pendingWheelDelta = 0;
          pendingWheelTimer = null;

          try {
            if (countdownState.status === "running" || countdownState.status === "paused") {
              countdownState = await invoke("add_countdown_seconds", { id: countdownState.id, deltaSecs: delta });
            } else if (targetSecs !== null) {
              countdownState = await invoke("set_countdown_time", { id: countdownState.id,
                title: null,
                durationSecs: targetSecs,
              });
            }
          } catch (err) {
            showCdHint(String(err), "error");
          } finally {
            optimisticDisplaySecs = null;
            renderCountdownView();
          }
        }, 90);
      },
      { passive: false },
    );
  }

  function closeInlineTimeInput() {
    cdInlineInputEl.hidden = true;
    cdDisplayEl.hidden = false;
    renderCountdownView();
  }

  async function commitInlineTimeInput(saveIfChanged = true) {
    if (committingInlineTime || cdInlineInputEl.hidden) return;
    committingInlineTime = true;
    try {
      const raw = cdInlineInputEl.value.trim();
      const initial = cdInlineInputEl.dataset.initial || "";
      if (!saveIfChanged || raw === initial) {
        closeInlineTimeInput();
        return;
      }

      const secs = parseDirectTimeInput(raw);
      if (!secs) {
        showCdHint("格式无效，支持 25:00、1:30:00、15s、2m30s 或分钟数", "error");
        cdInlineInputEl.focus();
        cdInlineInputEl.select();
        return;
      }

      showCdHint("");
      closeInlineTimeInput();
      countdownState = await invoke("set_countdown_time", { id: countdownState.id,
        title: null,
        durationSecs: secs,
      });
      renderCountdownView();
    } catch (err) {
      showCdHint(String(err), "error");
    } finally {
      committingInlineTime = false;
    }
  }

  cdDisplayEl.addEventListener("click", () => {
    if (isClickThrough() || Date.now() < getSuppressClickUntil()) return;
    showCdHint("");
    const currentText = cdDisplayEl.textContent || "25:00";
    cdInlineInputEl.value = currentText;
    cdInlineInputEl.dataset.initial = currentText;
    cdDisplayEl.hidden = true;
    cdInlineInputEl.hidden = false;
    cdInlineInputEl.focus();
    cdInlineInputEl.select();
  });

  cdInlineInputEl.addEventListener("keydown", (e) => {
    e.stopPropagation();
    if (e.key === "Enter" && !e.isComposing) {
      e.preventDefault();
      commitInlineTimeInput(true);
    } else if (e.key === "Escape") {
      e.preventDefault();
      showCdHint("");
      committingInlineTime = true;
      closeInlineTimeInput();
      setTimeout(() => {
        committingInlineTime = false;
      }, 0);
    }
  });

  cdInlineInputEl.addEventListener("blur", () => {
    commitInlineTimeInput(true);
  });

  function closeTitleEditInput() {
    cdTitleInputEl.hidden = true;
    cdTitleEl.hidden = false;
    renderCountdownView();
  }

  async function commitTitleEditInput(saveIfChanged = true) {
    if (committingTitleEdit || cdTitleInputEl.hidden) return;
    committingTitleEdit = true;
    try {
      const nextTitle = cdTitleInputEl.value.trim();
      const initial = cdTitleInputEl.dataset.initial || "";
      if (!saveIfChanged || !nextTitle || nextTitle === initial) {
        closeTitleEditInput();
        return;
      }
      closeTitleEditInput();
      countdownState = await invoke("set_countdown_title", { id: countdownState.id, title: nextTitle });
      renderCountdownView();
    } catch (err) {
      showCdHint(String(err), "error");
    } finally {
      committingTitleEdit = false;
    }
  }

  cdTitleEl.addEventListener("click", () => {
    if (isClickThrough() || Date.now() < getSuppressClickUntil()) return;
    const currentTitle = countdownState.title || "专注倒计时";
    cdTitleInputEl.value = currentTitle;
    cdTitleInputEl.dataset.initial = currentTitle;
    cdTitleEl.hidden = true;
    cdTitleInputEl.hidden = false;
    cdTitleInputEl.focus();
    cdTitleInputEl.select();
  });

  cdTitleInputEl.addEventListener("keydown", (e) => {
    e.stopPropagation();
    if (e.key === "Enter" && !e.isComposing) {
      e.preventDefault();
      commitTitleEditInput(true);
    } else if (e.key === "Escape") {
      e.preventDefault();
      committingTitleEdit = true;
      closeTitleEditInput();
      setTimeout(() => {
        committingTitleEdit = false;
      }, 0);
    }
  });

  cdTitleInputEl.addEventListener("blur", () => {
    commitTitleEditInput(true);
  });

  return {
    getState: () => countdownState,
    setState: (next) => {
      if (next) countdownState = next;
    },
    refreshFocusStats,
    refreshCountdownState,
    renderCountdownView,
    renderCountdownNextTask,
    collapseInlineEditors,
    isEditingInline,
  };
}
