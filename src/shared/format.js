// 前台胶囊与设置中心共用的时间/文本格式化与任务分组纯函数

export function formatCountdown(isoString) {
  if (!isoString) return "待调度";
  const diffMs = new Date(isoString).getTime() - Date.now();
  if (Number.isNaN(diffMs)) return "";
  if (diffMs <= 0) return "即将执行";
  const totalSec = Math.floor(diffMs / 1000);
  const days = Math.floor(totalSec / 86400);
  const hours = Math.floor((totalSec % 86400) / 3600);
  const mins = Math.floor((totalSec % 3600) / 60);
  const secs = totalSec % 60;
  if (days > 0) return `${days}天${hours}小时后`;
  if (hours > 0) return `${hours}小时${mins}分后`;
  if (mins > 0) return `${mins}分${secs}秒后`;
  return `${secs}秒后`;
}

export function formatTimerClock(totalSecs) {
  const safe = Math.max(0, Math.floor(totalSecs));
  const hrs = Math.floor(safe / 3600);
  const mins = Math.floor((safe % 3600) / 60);
  const secs = safe % 60;
  const pad = (n) => String(n).padStart(2, "0");
  if (hrs > 0) return `${hrs}:${pad(mins)}:${pad(secs)}`;
  return `${pad(mins)}:${pad(secs)}`;
}

export function formatLocalTime(isoString) {
  if (!isoString) return "未排期";
  const d = new Date(isoString);
  if (Number.isNaN(d.getTime())) return isoString;
  return d.toLocaleString("zh-CN", {
    month: "2-digit",
    day: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
    hour12: false,
  });
}

export function toDatetimeLocalValue(isoString) {
  if (!isoString) return "";
  const d = new Date(isoString);
  if (Number.isNaN(d.getTime())) return "";
  const pad = (n) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}T${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

export function defaultLocalDatetimeValue(offsetMinutes = 10) {
  const d = new Date(Date.now() + offsetMinutes * 60_000);
  const pad = (n) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}T${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

export function formatLocalIsoWithOffset(localDate) {
  const pad = (n) => String(n).padStart(2, "0");
  const offsetMin = -localDate.getTimezoneOffset();
  const sign = offsetMin >= 0 ? "+" : "-";
  const absMin = Math.abs(offsetMin);
  const oh = pad(Math.floor(absMin / 60));
  const om = pad(absMin % 60);
  return `${localDate.getFullYear()}-${pad(localDate.getMonth() + 1)}-${pad(localDate.getDate())}T${pad(localDate.getHours())}:${pad(localDate.getMinutes())}:00${sign}${oh}:${om}`;
}

export function stripLeadSuffix(title) {
  const s = String(title || "").trim();
  const cleaned = s.replace(/\s*[（(]提前\s*\d+\s*分钟[）)]\s*$/, "").trim();
  return cleaned || s;
}

export function formatLocalHm(isoString) {
  if (!isoString) return "";
  const d = new Date(isoString);
  if (Number.isNaN(d.getTime())) return "";
  const pad = (n) => String(n).padStart(2, "0");
  return `${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

export function defaultFutureHm(offsetMins = 30) {
  const d = new Date(Date.now() + offsetMins * 60_000);
  const mins = Math.ceil(d.getMinutes() / 5) * 5;
  d.setMinutes(mins, 0, 0);
  const pad = (n) => String(n).padStart(2, "0");
  return `${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

export function buildRunAtIsoFromDayHm(dayMode, hhmm) {
  const m = String(hhmm || "").trim().match(/^(\d{1,2}):(\d{2})$/);
  if (!m) return null;
  const hh = Number(m[1]);
  const mm = Number(m[2]);
  if (hh < 0 || hh > 23 || mm < 0 || mm > 59) return null;
  const target = new Date();
  if (dayMode === "tomorrow") {
    target.setDate(target.getDate() + 1);
  }
  target.setHours(hh, mm, 0, 0);
  return formatLocalIsoWithOffset(target);
}

export function sourceDisplayLabel(src, fallback = "无感感知") {
  const map = {
    passive_harness: "外部 AI 助手",
    passive_clipboard: "剪贴板哨兵",
    passive_browser: "浏览器伴侣",
    passive_screen: "屏幕无感识图",
    passive_api: "外部接入",
    manual: "手动任务",
  };
  return map[src] || fallback;
}

export function holidayModeLabel(mode) {
  if (mode === "cn_workday") return "仅中国法定工作日";
  if (mode === "cn_skip_holiday") return "跳过法定节假日";
  return "";
}

export function categoryDisplayLabel(cat) {
  const map = {
    ai_quota: "AI 额度",
    meeting_todo: "会议待办",
    fuzzy_todo: "模糊待办",
    promo_event: "活动抢购",
    recurring_checkin: "周期打卡",
    product_watch: "盯梢关注",
  };
  return map[cat] || "";
}

export function inferTaskCategoryClient(task) {
  if (!task) return "promo_event";
  if (categoryDisplayLabel(task.category)) return task.category;
  if (task.needs_time_clarification) return "fuzzy_todo";
  if (task.quota_brand_key) return "ai_quota";
  const st = task.schedule?.type;
  if (st === "watch") return "product_watch";
  if (st === "cron" || st === "interval") return "recurring_checkin";
  const hay = `${task.title || ""} ${task.suggest_reason || ""}`;
  if (
    task.companion_run_at ||
    /(?:会议|开会|评审|面试|复盘|答辩|汇报|出差|航班|火车|高铁|体检|预约|挂号|截止|交稿)/.test(
      hay,
    )
  ) {
    return "meeting_todo";
  }
  return "promo_event";
}

export function escapeHtml(str) {
  return String(str || "")
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;");
}

export function getEffectiveRunAt(task) {
  return task?.state?.snooze_until || task?.state?.next_run_at || null;
}

export function groupDualTasks(list, { onlyActive = false } = {}) {
  const groups = [];
  const byGid = new Map();
  for (const t of list) {
    const gid = t?.group_id;
    const canGroup = Boolean(gid) && (!onlyActive || (t.status || "active") === "active");
    if (canGroup && byGid.has(gid)) {
      byGid.get(gid).items.push(t);
    } else if (canGroup) {
      const entry = { gid, items: [t] };
      byGid.set(gid, entry);
      groups.push(entry);
    } else {
      groups.push({ gid: null, items: [t] });
    }
  }
  return groups.map((g) => {
    const sorted = [...g.items].sort((a, b) => {
      const ta = new Date(getEffectiveRunAt(a) || a?.schedule?.run_at || 0).getTime();
      const tb = new Date(getEffectiveRunAt(b) || b?.schedule?.run_at || 0).getTime();
      return ta - tb;
    });
    const primary = sorted[0];
    const companion = sorted.length > 1 ? sorted[sorted.length - 1] : null;
    return {
      primary,
      companion,
      items: sorted,
      displayTitle: companion ? stripLeadSuffix(primary.title) : primary.title,
    };
  });
}

export function formatIntervalLabel(schedule) {
  if (!schedule) return "间隔循环";
  let dayPrefix = "";
  if (schedule.holiday_mode === "cn_workday") {
    dayPrefix = "法定工作日 ";
  } else if (schedule.holiday_mode === "cn_skip_holiday") {
    dayPrefix = "非节假日 ";
  } else if (schedule.expr === "1-5") {
    dayPrefix = "工作日 ";
  } else if (schedule.expr === "6,0" || schedule.expr === "0,6") {
    dayPrefix = "周末 ";
  }
  const win =
    schedule.active_start_hhmm && schedule.active_end_hhmm
      ? `${schedule.active_start_hhmm}~${schedule.active_end_hhmm} `
      : "";
  const mins = Math.max(1, Number(schedule.interval_minutes) || 60);
  let cadence;
  if (mins % 10080 === 0) {
    cadence = `每${mins / 10080}周`;
  } else if (mins % 1440 === 0) {
    cadence = `每${mins / 1440}天`;
  } else if (mins % 60 === 0) {
    cadence = `每${mins / 60}小时`;
  } else {
    cadence = `每${mins}分钟`;
  }
  const afkTag = schedule.skip_when_afk ? " · 离座跳过" : "";
  return `${dayPrefix}${win}${cadence}${afkTag}`;
}

export function priorityDisplayLabel(priority) {
  if (priority === "urgent") return "强提醒";
  if (priority === "low") return "轻提醒";
  if (priority === "normal") return "标准";
  return "";
}
