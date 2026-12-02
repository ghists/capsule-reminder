// 胶囊内任务列表、待确认队列、Watch 盯梢列表与解析预览卡片渲染

import {
  categoryDisplayLabel,
  formatCountdown,
  formatIntervalLabel,
  formatLocalHm,
  formatLocalTime,
  getEffectiveRunAt,
  groupDualTasks,
  holidayModeLabel,
  priorityDisplayLabel,
  sourceDisplayLabel,
} from "../shared/format.js";

export function describeAction(action) {
  if (!action) return "";
  if (action.type === "notify") return `提醒：${action.message}`;
  if (action.type === "open") return `打开：${action.target}`;
  if (action.type === "launch") {
    const args = Array.isArray(action.args) && action.args.length ? ` ${action.args.join(" ")}` : "";
    return `拉起：${action.target}${args}`;
  }
  return action.type;
}

export function formatPendingSummary(task) {
  const st = task.schedule?.type;
  if (st === "once" && task.schedule?.run_at) {
    return `定点 ${formatLocalTime(task.schedule.run_at)}`;
  }
  if (st === "cron" && task.schedule?.expr) {
    return `循环 ${task.schedule.expr}`;
  }
  if (st === "interval") {
    return formatIntervalLabel(task.schedule);
  }
  return task.suggest_reason || task.condition?.rule || "条件变化提醒";
}

export function formatParseSource(source) {
  if (source === "local") return "本地极速解析 · 0 Token";
  if (source === "cache") return "缓存命中 · 0 Token";
  if (source === "image_ocr") return "图片离线识别 · 0 Token";
  return "AI 编译";
}

export function createTaskViewsController({
  elements,
  invoke,
  getCachedTasks,
  refreshTasks,
  syncWindowHeight,
  showExpandStatus,
  openEditTaskView,
  onConfirmSuggestion,
  onDismissSuggestion,
  onToggleTask,
  onDeleteTask,
  onShiftTaskTime,
  onSkipTaskOccurrence,
  onFocusTask,
  createCardProvenanceControl,
  setSubview,
  onPreviewRendered,
}) {
  const {
    upcomingPendingBoxEl,
    upcomingPendingCountEl,
    upcomingPendingListEl,
    upcomingCountEl,
    upcomingListEl,
    previewCardEl,
    btnConfirmPreviewEl,
    allTasksListEl,
    listSearchInputEl,
    inboxListEl,
    watchListEl,
  } = elements;

  function renderUpcomingTasks() {
    const cachedTasks = getCachedTasks();
    const pending = cachedTasks.filter((t) => t.status === "pending_confirm");
    if (upcomingPendingBoxEl && upcomingPendingListEl && upcomingPendingCountEl) {
      upcomingPendingBoxEl.hidden = pending.length === 0;
      upcomingPendingCountEl.textContent = `${pending.length} 条`;
      upcomingPendingListEl.innerHTML = "";

      for (const task of pending.slice(0, 5)) {
        const isWatch = task.schedule?.type === "watch";
        const li = document.createElement("li");
        li.className = "task-item is-pending";

        const row = document.createElement("div");
        row.className = "task-row";

        const title = document.createElement("span");
        title.className = "task-title";
        title.textContent = task.title;

        const catText = categoryDisplayLabel(task.category);
        if (catText) {
          const catTag = document.createElement("span");
          catTag.className = "category-tag";
          catTag.textContent = catText;
          row.append(title, catTag);
        } else {
          row.append(title);
        }

        const srcTag = document.createElement("span");
        srcTag.className = "pending-source-tag";
        srcTag.textContent = sourceDisplayLabel(task.source);
        row.append(srcTag);

        const footer = document.createElement("div");
        footer.className = "task-card-footer";

        const meta = document.createElement("div");
        meta.className = "task-meta";
        meta.textContent = formatPendingSummary(task);

        const actions = document.createElement("div");
        actions.className = "task-card-actions";

        const confirmBtn = document.createElement("button");
        confirmBtn.type = "button";
        confirmBtn.className = "btn-card-action btn-card-confirm";
        confirmBtn.textContent = isWatch ? "盯一下" : "设提醒";
        confirmBtn.addEventListener("click", () => onConfirmSuggestion(task));

        const editBtn = document.createElement("button");
        editBtn.type = "button";
        editBtn.className = "btn-card-action btn-card-edit";
        editBtn.textContent = "修改";
        editBtn.addEventListener("click", () => openEditTaskView(task, "upcoming"));

        const dismissBtn = document.createElement("button");
        dismissBtn.type = "button";
        dismissBtn.className = "btn-card-action is-danger";
        dismissBtn.textContent = "算了";
        dismissBtn.addEventListener("click", () => onDismissSuggestion(task));

        const prov = createCardProvenanceControl(task);
        actions.append(confirmBtn, editBtn, prov.btn, dismissBtn);
        footer.append(meta, actions);
        li.append(row, footer, prov.drawer);
        upcomingPendingListEl.appendChild(li);
      }
    }

    const activeOrPausedAll = cachedTasks
      .filter(
        (t) =>
          (t.status || "active") === "active" &&
          t.schedule?.type !== "watch" &&
          ((t.enabled && getEffectiveRunAt(t)) || t.state?.paused || t.state?.snooze_until),
      )
      .sort((a, b) => {
        const ta = getEffectiveRunAt(a) ? new Date(getEffectiveRunAt(a)).getTime() : Infinity;
        const tb = getEffectiveRunAt(b) ? new Date(getEffectiveRunAt(b)).getTime() : Infinity;
        return ta - tb;
      });

    const groupedUpcoming = groupDualTasks(activeOrPausedAll).slice(0, 5);
    upcomingCountEl.textContent = `${groupedUpcoming.length} 条`;
    upcomingListEl.innerHTML = "";

    if (groupedUpcoming.length === 0) {
      const li = document.createElement("li");
      li.className = "empty-hint";
      li.textContent =
        pending.length > 0
          ? "上方有待确认建议，点击「设提醒」即可启用排期；或直接输入新建。"
          : "暂无待执行任务，在上方输入自然语言即可创建。";
      upcomingListEl.appendChild(li);
      syncWindowHeight();
      return;
    }

    for (const grp of groupedUpcoming) {
      const task = grp.primary;
      const companion = grp.companion;
      const runAt = getEffectiveRunAt(task);
      const isPaused = !task.enabled && Boolean(task.state?.paused);

      const li = document.createElement("li");
      li.className = isPaused ? "task-item is-paused" : "task-item";

      const row = document.createElement("div");
      row.className = "task-row";

      const title = document.createElement("span");
      title.className = "task-title";
      title.textContent = grp.displayTitle;

      const cd = document.createElement("span");
      cd.className = "task-countdown";
      if (isPaused) {
        cd.textContent = "已暂停";
      } else if (runAt) {
        cd.dataset.runAt = runAt;
        cd.textContent = formatCountdown(runAt);
      } else {
        cd.textContent = "待调度";
      }

      const upCat = categoryDisplayLabel(task.category);
      if (upCat) {
        const catTag = document.createElement("span");
        catTag.className = "category-tag";
        catTag.textContent = upCat;
        row.append(title, catTag, cd);
      } else {
        row.append(title, cd);
      }

      const footer = document.createElement("div");
      footer.className = "task-card-footer";

      const meta = document.createElement("div");
      meta.className = "task-meta";
      const hSuffix =
        task.schedule?.type === "cron" && holidayModeLabel(task.schedule?.holiday_mode)
          ? `(${holidayModeLabel(task.schedule.holiday_mode)})`
          : "";
      const modeLabel = task.state?.snooze_until
        ? "延后提醒"
        : task.schedule?.type === "interval"
          ? formatIntervalLabel(task.schedule)
          : task.schedule?.type === "cron"
            ? `Cron ${task.schedule.expr}${hSuffix ? ` · ${hSuffix}` : ""}`
            : companion
              ? "双提醒"
              : "单次";
      const prioTag = priorityDisplayLabel(task.priority);
      const prioSuffix = prioTag ? ` · ${prioTag}` : "";
      meta.textContent = companion
        ? `双提醒 · 提前 ${formatLocalHm(runAt)} / 准点 ${formatLocalHm(getEffectiveRunAt(companion) || companion.schedule?.run_at)}${prioSuffix}`
        : runAt
          ? `${modeLabel} · ${formatLocalTime(runAt)}${prioSuffix}`
          : `${modeLabel} · 待重设时间${prioSuffix}`;

      const actions = document.createElement("div");
      actions.className = "task-card-actions";

      const focusBtn = document.createElement("button");
      focusBtn.type = "button";
      focusBtn.className = "btn-card-action btn-card-focus";
      focusBtn.title = "绑定此任务启动 25 分钟循环番茄钟";
      focusBtn.textContent = "专注";
      focusBtn.addEventListener("click", () => onFocusTask(task));

      const shift15Btn = document.createElement("button");
      shift15Btn.type = "button";
      shift15Btn.className = "btn-card-action btn-card-shift";
      shift15Btn.title = "快速向后调整 15 分钟";
      shift15Btn.textContent = "+15m";
      shift15Btn.addEventListener("click", () => onShiftTaskTime(task, 15));

      const shift60Btn = document.createElement("button");
      shift60Btn.type = "button";
      shift60Btn.className = "btn-card-action btn-card-shift";
      shift60Btn.title = "快速向后调整 1 小时";
      shift60Btn.textContent = "+1h";
      shift60Btn.addEventListener("click", () => onShiftTaskTime(task, 60));

      const editBtn = document.createElement("button");
      editBtn.type = "button";
      editBtn.className = "btn-card-action btn-card-edit";
      editBtn.textContent = "修改";
      editBtn.addEventListener("click", () => openEditTaskView(task, "upcoming"));

      const toggleBtn = document.createElement("button");
      toggleBtn.type = "button";
      toggleBtn.className = "btn-card-action btn-card-toggle";
      toggleBtn.textContent = task.enabled ? "暂停" : "恢复";
      toggleBtn.addEventListener("click", () => onToggleTask(task));

      const delBtn = document.createElement("button");
      delBtn.type = "button";
      delBtn.className = "btn-card-action is-danger btn-card-delete";
      delBtn.textContent = "删除";
      delBtn.addEventListener("click", () => onDeleteTask(task));

      const prov = createCardProvenanceControl(task);
      actions.append(focusBtn, shift15Btn, shift60Btn);
      if (
        task.enabled &&
        (task.schedule?.type === "cron" || task.schedule?.type === "interval")
      ) {
        const skipBtn = document.createElement("button");
        skipBtn.type = "button";
        skipBtn.className = "btn-card-action btn-card-skip";
        skipBtn.title = "今日已完成，仅跳过本轮排期并推进到下次，不暂停后续周期";
        skipBtn.textContent = "跳过本次";
        skipBtn.addEventListener("click", () => onSkipTaskOccurrence?.(task));
        actions.append(skipBtn);
      }
      actions.append(editBtn, toggleBtn, prov.btn, delBtn);
      footer.append(meta, actions);
      if (companion) {
        const pills = document.createElement("div");
        pills.className = "dual-time-pills";
        const p1 = document.createElement("span");
        p1.className = "dual-pill";
        p1.textContent = `提前 ${formatLocalHm(runAt)}`;
        const p2 = document.createElement("span");
        p2.className = "dual-pill";
        p2.textContent = `准点 ${formatLocalHm(getEffectiveRunAt(companion) || companion.schedule?.run_at)}`;
        pills.append(p1, p2);
        li.append(row, pills, footer, prov.drawer);
      } else {
        li.append(row, footer, prov.drawer);
      }
      upcomingListEl.appendChild(li);
    }
    syncWindowHeight();
  }

  function updateUpcomingCountdowns() {
    for (const el of upcomingListEl.querySelectorAll(".task-countdown")) {
      const runAt = el.dataset.runAt;
      if (runAt) {
        el.textContent = formatCountdown(runAt);
      }
    }
  }

  function renderAllTasks() {
    const cachedTasks = getCachedTasks();
    allTasksListEl.innerHTML = "";
    const kw = listSearchInputEl ? listSearchInputEl.value.trim().toLowerCase() : "";
    const visibleTasks = kw
      ? cachedTasks.filter((t) => {
          const hay = [
            t.title,
            t.condition?.target,
            t.condition?.rule,
            t.provenance?.source_url,
            t.suggest_reason,
          ]
            .filter(Boolean)
            .join("\n")
            .toLowerCase();
          return hay.includes(kw);
        })
      : cachedTasks;

    if (visibleTasks.length === 0) {
      const li = document.createElement("li");
      li.className = "empty-hint";
      li.textContent = kw ? `未找到匹配「${kw}」的任务。` : "当前没有任何任务记录。";
      allTasksListEl.appendChild(li);
      syncWindowHeight();
      return;
    }

    for (const task of visibleTasks) {
      const li = document.createElement("li");
      li.className = task.enabled ? "task-item" : "task-item is-disabled";

      const row = document.createElement("div");
      row.className = "task-row";

      const title = document.createElement("span");
      title.className = "task-title";
      title.textContent = task.title;

      // 待确认建议提供一键设提醒/盯一下；其余任务保留第一个 .btn-mini 为暂停/恢复切换按钮
      const controls = document.createElement("div");
      controls.className = "task-controls";

      if (task.status === "pending_confirm") {
        const isWatch = task.schedule?.type === "watch";
        const confirmBtn = document.createElement("button");
        confirmBtn.type = "button";
        confirmBtn.className = "btn-mini";
        confirmBtn.textContent = isWatch ? "盯一下" : "设提醒";
        confirmBtn.addEventListener("click", () => onConfirmSuggestion(task, renderAllTasks));

        const editBtn = document.createElement("button");
        editBtn.type = "button";
        editBtn.className = "btn-mini-edit";
        editBtn.textContent = "修改";
        editBtn.addEventListener("click", () => openEditTaskView(task, "list"));

        const delBtn = document.createElement("button");
        delBtn.type = "button";
        delBtn.className = "btn-danger-mini";
        delBtn.textContent = "删除";
        delBtn.addEventListener("click", () => onDeleteTask(task));

        controls.append(confirmBtn, editBtn, delBtn);
      } else {
        const toggleBtn = document.createElement("button");
        toggleBtn.type = "button";
        toggleBtn.className = "btn-mini";
        toggleBtn.textContent = task.enabled ? "暂停" : "恢复";
        toggleBtn.addEventListener("click", () => onToggleTask(task));

        const editBtn = document.createElement("button");
        editBtn.type = "button";
        editBtn.className = "btn-mini-edit";
        editBtn.textContent = "修改";
        editBtn.addEventListener("click", () => openEditTaskView(task, "list"));

        const delBtn = document.createElement("button");
        delBtn.type = "button";
        delBtn.className = "btn-danger-mini";
        delBtn.textContent = "删除";
        delBtn.addEventListener("click", () => onDeleteTask(task));

        controls.append(toggleBtn);
        if (
          (task.status || "active") === "active" &&
          task.enabled &&
          (task.schedule?.type === "cron" || task.schedule?.type === "interval")
        ) {
          const skipBtn = document.createElement("button");
          skipBtn.type = "button";
          skipBtn.className = "btn-mini-edit btn-card-skip";
          skipBtn.title = "今日已完成，跳过本次并推进到下次";
          skipBtn.textContent = "跳过本次";
          skipBtn.addEventListener("click", () => onSkipTaskOccurrence?.(task));
          controls.append(skipBtn);
        }
        controls.append(editBtn, delBtn);
      }
      row.append(title);
      const listCat = categoryDisplayLabel(task.category);
      if (listCat) {
        const catTag = document.createElement("span");
        catTag.className = "category-tag";
        catTag.textContent = listCat;
        row.append(catTag);
      }
      row.append(controls);

      const meta = document.createElement("div");
      meta.className = "task-meta";
      const sched =
        task.schedule?.type === "watch"
          ? `条件监听 每${task.schedule?.check_interval_hours || 12}h`
          : task.schedule?.type === "interval"
            ? formatIntervalLabel(task.schedule)
            : task.schedule?.type === "cron"
              ? `Cron ${task.schedule.expr}`
              : `单次 ${formatLocalTime(task.schedule?.run_at)}`;
      const statusMap = {
        pending_confirm: "待确认建议",
        triggered: "已达标触发",
        expired: "已过期",
        dismissed: "已忽略",
      };
      const nextText =
        task.status && task.status !== "active"
          ? statusMap[task.status] || task.status
          : task.enabled
            ? `下次 ${formatLocalTime(getEffectiveRunAt(task))}`
            : task.state?.paused
              ? "已暂停"
              : "已停用";
      meta.textContent = `${sched} · ${nextText}`;

      const prov = createCardProvenanceControl(task);
      controls.append(prov.btn);
      li.append(row, meta, prov.drawer);
      allTasksListEl.appendChild(li);
    }
    syncWindowHeight();
  }

  function renderInboxTasks() {
    const cachedTasks = getCachedTasks();
    inboxListEl.innerHTML = "";
    const items = cachedTasks.filter((t) => t.status === "pending_confirm");
    if (items.length === 0) {
      const li = document.createElement("li");
      li.className = "empty-hint";
      li.textContent = "暂无待确认的无感建议。";
      inboxListEl.appendChild(li);
      syncWindowHeight();
      return;
    }

    for (const task of items) {
      const li = document.createElement("li");
      li.className = "task-item";

      const row = document.createElement("div");
      row.className = "task-row";

      const title = document.createElement("span");
      title.className = "task-title";
      title.textContent = task.title;

      const controls = document.createElement("div");
      controls.className = "task-controls";

      const confirmBtn = document.createElement("button");
      confirmBtn.type = "button";
      confirmBtn.className = "btn-mini";
      const isWatch = task.schedule?.type === "watch";
      confirmBtn.textContent = isWatch ? "盯一下" : "设提醒";
      confirmBtn.addEventListener("click", () => onConfirmSuggestion(task, renderInboxTasks));

      const editBtn = document.createElement("button");
      editBtn.type = "button";
      editBtn.className = "btn-mini-edit";
      editBtn.textContent = "改一下";
      editBtn.addEventListener("click", () => openEditTaskView(task, "inbox"));

      const dismissBtn = document.createElement("button");
      dismissBtn.type = "button";
      dismissBtn.className = "btn-danger-mini";
      dismissBtn.textContent = "算了";
      dismissBtn.addEventListener("click", () => onDismissSuggestion(task, renderInboxTasks));

      controls.append(confirmBtn, editBtn, dismissBtn);
      row.append(title);
      const listCat = categoryDisplayLabel(task.category);
      if (listCat) {
        const catTag = document.createElement("span");
        catTag.className = "category-tag";
        catTag.textContent = listCat;
        row.append(catTag);
      }
      row.append(controls);

      const meta = document.createElement("div");
      meta.className = "task-meta";
      const typeSummary =
        task.schedule?.type === "once"
          ? `定点 ${formatLocalTime(task.schedule?.run_at)}`
          : task.schedule?.type === "cron"
            ? `循环 ${task.schedule?.expr || ""}`
            : "";
      const reasonText = task.suggest_reason || task.condition?.rule || "条件变化提醒";
      meta.textContent = typeSummary ? `${typeSummary} · ${reasonText}` : reasonText;

      const prov = createCardProvenanceControl(task);
      controls.append(prov.btn);
      li.append(row, meta, prov.drawer);
      inboxListEl.appendChild(li);
    }
    syncWindowHeight();
  }

  function renderWatchTasks() {
    const cachedTasks = getCachedTasks();
    watchListEl.innerHTML = "";
    const items = cachedTasks.filter(
      (t) =>
        t.schedule?.type === "watch" &&
        (t.status === "active" || t.status === "triggered" || !t.status),
    );
    if (items.length === 0) {
      const li = document.createElement("li");
      li.className = "empty-hint";
      li.textContent = "暂无运行中的条件监控，可通过无感建议或接口推送创建。";
      watchListEl.appendChild(li);
      syncWindowHeight();
      return;
    }

    for (const task of items) {
      const li = document.createElement("li");
      li.className = task.status === "triggered" ? "task-item is-disabled" : "task-item";

      const row = document.createElement("div");
      row.className = "task-row";

      const title = document.createElement("span");
      title.className = "task-title";
      title.textContent = task.title;

      const controls = document.createElement("div");
      controls.className = "task-controls";

      const runBtn = document.createElement("button");
      runBtn.type = "button";
      runBtn.className = "btn-mini";
      runBtn.textContent = "立即检查";
      runBtn.addEventListener("click", async () => {
        runBtn.disabled = true;
        runBtn.textContent = "检查中...";
        try {
          const res = await invoke("run_watch_now", { id: task.id });
          await refreshTasks();
          renderWatchTasks();
          showExpandStatus(
            res.skipped_unchanged
              ? `「${task.title}」内容无变化（0 Token 跳过）`
              : `「${task.title}」：${res.summary}`,
            res.matched ? "accent" : "info",
          );
        } catch (err) {
          showExpandStatus(`检查失败：${err}`, "error");
        } finally {
          runBtn.disabled = false;
          runBtn.textContent = "立即检查";
        }
      });

      const editBtn = document.createElement("button");
      editBtn.type = "button";
      editBtn.className = "btn-mini-edit";
      editBtn.textContent = "修改";
      editBtn.addEventListener("click", () => openEditTaskView(task, "watch"));

      const delBtn = document.createElement("button");
      delBtn.type = "button";
      delBtn.className = "btn-danger-mini";
      delBtn.textContent = "删除";
      delBtn.addEventListener("click", () => onDeleteTask(task));

      controls.append(runBtn, editBtn, delBtn);
      row.append(title);
      const listCat = categoryDisplayLabel(task.category);
      if (listCat) {
        const catTag = document.createElement("span");
        catTag.className = "category-tag";
        catTag.textContent = listCat;
        row.append(catTag);
      }
      row.append(controls);

      const summary = document.createElement("div");
      summary.className = "watch-summary";
      const probeType = task.condition?.probe_type || "url_fetch";
      const probeLabel =
        probeType === "agent_search"
          ? "[全网检索]"
          : probeType === "shell"
            ? "[脚本探针]"
            : "[网页巡检]";
      const failCnt = Number(task.condition?.consecutive_failures || 0);
      const checkedAt = task.condition?.last_checked_at
        ? `${formatLocalTime(task.condition.last_checked_at)} 检查`
        : "待首次检查";
      if (failCnt > 0) {
        const errText =
          task.condition?.last_error || task.condition?.last_summary || "访问受阻";
        summary.textContent = `${probeLabel} ⚠ 探测受阻(${failCnt}次${failCnt >= 3 ? "·已降频" : ""})：${errText}`;
      } else {
        const lastSum = task.condition?.last_summary || task.condition?.rule || "等待巡检";
        summary.textContent = `${probeLabel} ${checkedAt}：${lastSum}`;
      }

      li.append(row, summary);
      watchListEl.appendChild(li);
    }
    syncWindowHeight();
  }

  function renderPreview(preview) {
    onPreviewRendered(preview);
    previewCardEl.innerHTML = "";

    const extras = Array.isArray(preview.extra_tasks) ? preview.extra_tasks : [];
    const batchTasks = extras.length > 0 ? [preview.task, ...extras] : [];

    const topRow = document.createElement("div");
    topRow.className = "preview-top-row";

    const titleEl = document.createElement("div");
    titleEl.className = "task-title";
    titleEl.textContent =
      batchTasks.length > 1
        ? `识别到 ${batchTasks.length} 条提醒事项`
        : preview.task.title;

    const badgeEl = document.createElement("span");
    const isFree =
      preview.source === "local" ||
      preview.source === "cache" ||
      preview.source === "image_ocr";
    badgeEl.className = isFree ? "source-badge is-free" : "source-badge";
    badgeEl.textContent = formatParseSource(preview.source);

    topRow.append(titleEl, badgeEl);

    const summaryEl = document.createElement("div");
    summaryEl.className = "task-meta";
    summaryEl.textContent = preview.summary;

    if (batchTasks.length > 1) {
      const batchUl = document.createElement("ul");
      batchUl.className = "preview-batch-list";
      const updateBatchBtn = () => {
        const checked = batchUl.querySelectorAll("input[data-batch-idx]:checked").length;
        btnConfirmPreviewEl.disabled = checked === 0;
        btnConfirmPreviewEl.textContent =
          checked > 0 ? `确认保存 (${checked} 条) (Enter)` : "请至少勾选 1 条";
      };

      batchTasks.forEach((t, idx) => {
        const li = document.createElement("li");
        const label = document.createElement("label");
        label.className = "preview-batch-item";

        const cb = document.createElement("input");
        cb.type = "checkbox";
        cb.checked = true;
        cb.dataset.batchIdx = String(idx);
        cb.addEventListener("change", updateBatchBtn);

        const body = document.createElement("div");
        body.className = "preview-batch-body";

        const bt = document.createElement("div");
        bt.className = "preview-batch-title";
        bt.textContent = t.title;

        const bm = document.createElement("div");
        bm.className = "preview-batch-meta";
        const timeStr = t.schedule?.run_at
          ? formatLocalTime(t.schedule.run_at)
          : formatPendingSummary(t);
        const openAct = (t.actions || []).find((a) => a.type === "open");
        bm.textContent = openAct ? `${timeStr} · 含直达动作` : timeStr;

        body.append(bt, bm);
        label.append(cb, body);
        li.append(label);
        batchUl.appendChild(li);
      });

      btnConfirmPreviewEl.disabled = false;
      btnConfirmPreviewEl.textContent = `确认保存 (${batchTasks.length} 条) (Enter)`;
      previewCardEl.append(topRow, summaryEl, batchUl);
    } else {
      btnConfirmPreviewEl.disabled = false;
      btnConfirmPreviewEl.textContent = "确认保存 (Enter)";

      const actionsEl = document.createElement("div");
      actionsEl.className = "task-meta";
      actionsEl.textContent = preview.task.actions.map(describeAction).join(" | ");

      const runsHeader = document.createElement("div");
      runsHeader.className = "task-meta";
      runsHeader.textContent = "未来触发时间：";

      const runsUl = document.createElement("ol");
      runsUl.className = "preview-runs";
      for (const iso of preview.next_runs || []) {
        const li = document.createElement("li");
        li.textContent = formatLocalTime(iso);
        runsUl.appendChild(li);
      }

      previewCardEl.append(topRow, summaryEl, actionsEl, runsHeader, runsUl);
    }
    setSubview("preview");
    requestAnimationFrame(() => {
      btnConfirmPreviewEl.focus();
    });
  }

  return {
    renderUpcomingTasks,
    updateUpcomingCountdowns,
    renderAllTasks,
    renderInboxTasks,
    renderWatchTasks,
    renderPreview,
  };
}
