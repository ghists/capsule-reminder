// 休眠错过提醒与离座未读驻留补报箱渲染与交互控制器
import { formatLocalTime } from "../shared/format.js";

export function createMissedDigestController({
  boxEl,
  countEl,
  listEl,
  dismissAllBtnEl,
  invoke,
  onStatus,
  onSyncHeight,
  onUpdateDot,
  onOpenUrl,
}) {
  let items = [];

  async function refresh() {
    try {
      const next = await invoke("list_missed_digest");
      items = Array.isArray(next) ? next : [];
      render();
      onUpdateDot?.(items.length > 0);
    } catch (err) {
      onStatus("补报箱读取失败：" + err, "error");
    }
    return items;
  }

  function hasUnread() {
    return items.length > 0;
  }

  function render() {
    if (!boxEl || !listEl || !countEl) return;
    boxEl.hidden = items.length === 0;
    countEl.textContent = `${items.length} 条`;
    listEl.innerHTML = "";
    if (items.length === 0) {
      onSyncHeight?.();
      return;
    }

    for (const item of items.slice(0, 5)) {
      const li = document.createElement("li");
      li.className = "task-item is-missed";

      const row = document.createElement("div");
      row.className = "task-row";

      const title = document.createElement("span");
      title.className = "task-title";
      title.textContent = item.title || "错过提醒";

      const tag = document.createElement("span");
      tag.className = "missed-reason-tag";
      const reasonMap = {
        unconfirmed: "上次未确认",
        startup_overflow: "启动补报",
        delivery_failed: "投递失败",
        game_deferred: "游戏延后",
        afk_unread: "离座未读",
        quiet_hours_deferred: "免打扰延后",
        fullscreen_deferred: "全屏延后",
        missed_sleep: "休眠错过",
      };
      tag.textContent = reasonMap[item.reason_kind] || "休眠错过";

      row.append(title, tag);

      const footer = document.createElement("div");
      footer.className = "task-card-footer";

      const meta = document.createElement("div");
      meta.className = "task-meta";
      meta.textContent = `原定 ${formatLocalTime(item.due_at)}`;

      const actions = document.createElement("div");
      actions.className = "task-card-actions";

      const runBtn = document.createElement("button");
      runBtn.type = "button";
      runBtn.className = "btn-card-action btn-card-missed-run";
      runBtn.textContent = "补提醒";
      runBtn.addEventListener("click", async () => {
        try {
          await invoke("run_missed_digest_now", { taskId: item.task_id });
          await refresh();
        } catch (err) {
          onStatus?.(String(err), "error");
        }
      });

      const snoozeBtn = document.createElement("button");
      snoozeBtn.type = "button";
      snoozeBtn.className = "btn-card-action btn-card-missed-snooze";
      snoozeBtn.textContent = "+15分";
      snoozeBtn.addEventListener("click", async () => {
        try {
          await invoke("snooze_missed_digest", { taskId: item.task_id, minutes: 15 });
          await refresh();
          onStatus?.(`已推迟「${item.title}」15 分钟`, "accent");
        } catch (err) {
          onStatus?.(String(err), "error");
        }
      });

      const dismissBtn = document.createElement("button");
      dismissBtn.type = "button";
      dismissBtn.className = "btn-card-action btn-card-missed-dismiss";
      dismissBtn.textContent = "已知";
      dismissBtn.addEventListener("click", async () => {
        try {
          await invoke("dismiss_missed_digest", { taskId: item.task_id });
          await refresh();
        } catch (err) {
          onStatus?.(String(err), "error");
        }
      });

      actions.append(runBtn, snoozeBtn);
      const srcTarget = String(item.source_url || "").trim();
      if (/^(https?:\/\/|wemeet:\/\/)/i.test(srcTarget) || /\.exe$/i.test(srcTarget)) {
        const openBtn = document.createElement("button");
        openBtn.type = "button";
        openBtn.className = "btn-card-action btn-card-missed-open";
        openBtn.textContent = /^wemeet:\/\//i.test(srcTarget)
          ? "入会"
          : /\.exe$/i.test(srcTarget)
            ? "唤醒"
            : "打开";
        openBtn.title = srcTarget;
        openBtn.addEventListener("click", () => {
          onOpenUrl?.(srcTarget);
        });
        actions.appendChild(openBtn);
      }
      actions.appendChild(dismissBtn);
      footer.append(meta, actions);
      li.append(row, footer);
      listEl.appendChild(li);
    }

    onSyncHeight?.();
  }

  dismissAllBtnEl?.addEventListener("click", async () => {
    try {
      await invoke("dismiss_missed_digest", { taskId: null });
      await refresh();
      onStatus?.("已清空错过与未读提醒", "info");
    } catch (err) {
      onStatus?.(String(err), "error");
    }
  });

  return {
    refresh,
    hasUnread,
  };
}
