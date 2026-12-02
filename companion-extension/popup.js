// 伴侣扩展工具栏 Popup 快捷控制面板（MV3，纯原生 JS）
(() => {
  const DEFAULTS = Object.assign(
    {
      port: 17321,
      token: "",
      dwellMs: 650,
      extraKeywords: "",
    },
    globalThis.__CAPSULE_DEFAULTS__ || {}
  );

  const connDotEl = document.getElementById("conn-dot");
  const connTextEl = document.getElementById("conn-text");
  const nlInputEl = document.getElementById("popup-nl-input");
  const nlFeedbackEl = document.getElementById("nl-feedback");
  const curTitleEl = document.getElementById("cur-page-title");
  const curUrlEl = document.getElementById("cur-page-url");
  const watchRuleEl = document.getElementById("popup-watch-rule");
  const priceWrapEl = document.getElementById("price-input-wrap");
  const priceInputEl = document.getElementById("popup-price-input");
  const watchFeedbackEl = document.getElementById("watch-feedback");
  const taskListEl = document.getElementById("popup-task-list");
  const btnWatchPageEl = document.getElementById("btn-watch-page");

  let runtimeCfg = { ...DEFAULTS };
  let activeTab = null;
  let activePreset = "stock";

  function loadConfig() {
    return new Promise((resolve) => {
      if (chrome?.storage?.local) {
        chrome.storage.local.get(
          Object.assign({}, DEFAULTS, { _syncedDefaultToken: "" }),
          (cfg) => {
            const defToken = String(DEFAULTS.token || "").trim();
            const curToken = String(cfg.token || "").trim();
            const syncedPrev = String(cfg._syncedDefaultToken || "").trim();
            let resolvedToken = curToken;

            if (
              defToken &&
              (!curToken || (syncedPrev && curToken === syncedPrev && syncedPrev !== defToken))
            ) {
              resolvedToken = defToken;
              chrome.storage.local.set(
                { token: defToken, _syncedDefaultToken: defToken },
                () => void chrome.runtime?.lastError
              );
            }

            runtimeCfg = {
              port: Number(cfg.port) || DEFAULTS.port,
              token: resolvedToken,
            };
            resolve(runtimeCfg);
          }
        );
      } else {
        resolve(runtimeCfg);
      }
    });
  }

  function apiHeaders() {
    const h = { "Content-Type": "application/json" };
    if (runtimeCfg.token) {
      h["X-Capsule-Token"] = runtimeCfg.token;
    }
    return h;
  }

  async function apiFetch(path, options = {}) {
    const resp = await fetch(`http://127.0.0.1:${runtimeCfg.port}${path}`, {
      ...options,
      headers: Object.assign(apiHeaders(), options.headers || {}),
    });
    const data = await resp.json().catch(() => null);
    return { ok: resp.ok, status: resp.status, data };
  }

  function setFeedback(el, text, tone = "") {
    if (!el) return;
    el.textContent = text;
    el.className = tone ? `feedback ${tone}` : "feedback";
  }

  function applyPresetRule(preset) {
    activePreset = preset;
    for (const btn of document.querySelectorAll("#watch-preset-chips .chip")) {
      btn.classList.toggle("active", btn.dataset.preset === preset);
    }
    if (priceWrapEl) {
      priceWrapEl.hidden = preset !== "price";
    }
    if (preset === "stock") {
      watchRuleEl.value = "有货、现货或正式开售时提醒";
    } else if (preset === "diff") {
      watchRuleEl.value = "页面内容发生更新变化时提醒";
    } else if (preset === "price") {
      const targetPrice = Math.max(1, Number(priceInputEl?.value) || 4299);
      watchRuleEl.value = `价格 <= ¥${targetPrice} 时提醒`;
    }
  }

  async function refreshConnectionAndTasks() {
    try {
      const [hRes, tRes] = await Promise.all([
        apiFetch("/api/v1/health"),
        apiFetch("/api/v1/tasks"),
      ]);
      if (!hRes.ok) {
        connDotEl.className = "dot err";
        connTextEl.textContent =
          hRes.status === 401 ? "Token 校验失败" : `HTTP ${hRes.status}`;
        return;
      }
      connDotEl.className = "dot ok";
      const d = hRes.data || {};
      connTextEl.textContent = `在线 · 监听 ${d.active_watches || 0}`;

      renderTaskList(tRes.data?.tasks || []);
    } catch {
      connDotEl.className = "dot err";
      connTextEl.textContent = `未连接 (${runtimeCfg.port})`;
      renderTaskList([]);
    }
  }

  function formatShortTime(iso) {
    if (!iso) return "";
    const d = new Date(iso);
    if (Number.isNaN(d.getTime())) return "";
    return `${String(d.getMonth() + 1).padStart(2, "0")}/${String(d.getDate()).padStart(2, "0")} ${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
  }

  function renderTaskList(items) {
    taskListEl.innerHTML = "";
    if (!items.length) {
      const li = document.createElement("li");
      li.className = "task-sub";
      li.textContent = "暂无待触发或监听中的任务";
      taskListEl.appendChild(li);
      return;
    }

    for (const t of items.slice(0, 6)) {
      const li = document.createElement("li");
      li.className = "task-item";

      const head = document.createElement("div");
      head.className = "task-head";
      const name = document.createElement("span");
      name.className = "task-name";
      name.textContent = t.title || "未命名任务";
      const tag = document.createElement("span");
      tag.className = "task-tag";
      if (t.status === "pending_confirm") {
        tag.textContent = "待确认";
      } else if (t.schedule_type === "watch") {
        tag.textContent = "盯梢中";
      } else if (t.schedule_type === "cron") {
        tag.textContent = "循环";
      } else {
        tag.textContent = formatShortTime(t.snooze_until || t.next_run_at) || "定时";
      }
      head.append(name, tag);

      const sub = document.createElement("div");
      sub.className = "task-sub";
      if (t.schedule_type === "watch") {
        sub.textContent = t.last_summary || t.rule || t.target || "";
      } else {
        sub.textContent = t.next_run_at
          ? `下次：${formatShortTime(t.snooze_until || t.next_run_at)}`
          : "已排期";
      }
      li.append(head, sub);
      taskListEl.appendChild(li);
    }
  }

  async function loadCurrentTab() {
    if (!chrome?.tabs?.query) return;
    return new Promise((resolve) => {
      chrome.tabs.query({ active: true, currentWindow: true }, (tabs) => {
        const tab = tabs?.[0] || null;
        activeTab = tab;
        const url = String(tab?.url || "");
        const isHttp = url.startsWith("http://") || url.startsWith("https://");
        curTitleEl.textContent = tab?.title || "当前标签页";
        curUrlEl.textContent = isHttp ? url : "非 http(s) 网页，不支持监控该标签页";
        if (btnWatchPageEl) {
          btnWatchPageEl.disabled = !isHttp;
        }
        resolve(tab);
      });
    });
  }

  document.getElementById("btn-wake")?.addEventListener("click", async () => {
    try {
      await apiFetch("/api/v1/wake", { method: "POST" });
      window.close();
    } catch {
      setFeedback(nlFeedbackEl, "未检测到桌面端运行", "err");
    }
  });

  document.getElementById("btn-options")?.addEventListener("click", () => {
    if (chrome?.runtime?.openOptionsPage) {
      chrome.runtime.openOptionsPage();
    }
  });

  document.getElementById("btn-refresh-tasks")?.addEventListener("click", refreshConnectionAndTasks);

  for (const btn of document.querySelectorAll("#watch-preset-chips .chip")) {
    btn.addEventListener("click", () => applyPresetRule(btn.dataset.preset));
  }

  priceInputEl?.addEventListener("input", () => {
    if (activePreset === "price") {
      const targetPrice = Math.max(1, Number(priceInputEl.value) || 4299);
      watchRuleEl.value = `价格 <= ¥${targetPrice} 时提醒`;
    }
  });

  async function submitQuickNl() {
    const input = String(nlInputEl.value || "").trim();
    if (input.length < 2) {
      setFeedback(nlFeedbackEl, "请输入至少 2 个字的提醒描述", "err");
      return;
    }
    setFeedback(nlFeedbackEl, "正在提交并解析...");
    try {
      const url = String(activeTab?.url || "");
      const isHttp = url.startsWith("http://") || url.startsWith("https://");
      const res = await apiFetch("/api/v1/quick_nl", {
        method: "POST",
        body: JSON.stringify({
          input,
          source_url: isHttp ? url : null,
          page_title: activeTab?.title || null,
        }),
      });
      if (!res.ok || !res.data?.ok) {
        setFeedback(nlFeedbackEl, res.data?.error || `创建失败 (HTTP ${res.status})`, "err");
        return;
      }
      nlInputEl.value = "";
      setFeedback(nlFeedbackEl, `已设提醒「${res.data.task?.title || input}」`, "ok");
      await refreshConnectionAndTasks();
    } catch {
      setFeedback(nlFeedbackEl, "无法连接桌面端 Capsule Reminder", "err");
    }
  }

  document.getElementById("btn-nl-submit")?.addEventListener("click", submitQuickNl);
  nlInputEl?.addEventListener("keydown", (e) => {
    if (e.key === "Enter" && !e.isComposing) {
      e.preventDefault();
      submitQuickNl();
    }
  });

  btnWatchPageEl?.addEventListener("click", async () => {
    const url = String(activeTab?.url || "");
    if (!url.startsWith("http://") && !url.startsWith("https://")) {
      setFeedback(watchFeedbackEl, "仅支持监控 http/https 网页", "err");
      return;
    }
    const rule = String(watchRuleEl.value || "").trim();
    if (!rule) {
      setFeedback(watchFeedbackEl, "请填写触发规则", "err");
      return;
    }
    const cleanTitle = String(activeTab?.title || "网页监控").slice(0, 32);
    setFeedback(watchFeedbackEl, "正在创建监控并采集初始快照...");
    try {
      const res = await apiFetch("/api/v1/suggest", {
        method: "POST",
        body: JSON.stringify({
          source: "passive_browser",
          mode: "structured",
          auto_activate: true,
          url,
          page_title: activeTab?.title || "",
          reason: `扩展快捷盯梢：${rule}`,
          task: {
            title: `盯梢：${cleanTitle}`,
            schedule: { type: "watch", check_interval_hours: 6 },
            condition: {
              probe_type: "url_fetch",
              target: url,
              rule,
            },
            actions: [
              { type: "notify", message: `「${cleanTitle}」${rule}已满足`, sound: true },
              { type: "open", target: url },
            ],
          },
        }),
      });
      if (!res.ok || !res.data?.accepted) {
        const reason = res.data?.reason === "duplicate_task"
          ? "该网页已在监控列表中"
          : res.data?.error || res.data?.reason || "创建失败";
        setFeedback(watchFeedbackEl, reason, "err");
        return;
      }

      // 通知当前标签页 content.js 立即回传已渲染 DOM 完成首检
      if (activeTab?.id && chrome?.tabs?.sendMessage) {
        chrome.tabs.sendMessage(
          activeTab.id,
          { type: "CAPSULE_FORCE_REPORT_DOM", watchedUrl: url },
          () => {
            void chrome.runtime?.lastError;
          }
        );
      }

      setFeedback(watchFeedbackEl, "已激活网页监控并同步伴侣探针！", "ok");
      await refreshConnectionAndTasks();
    } catch {
      setFeedback(watchFeedbackEl, "连接桌面端失败，请确认程序正在运行", "err");
    }
  });

  async function init() {
    await loadConfig();
    await Promise.all([loadCurrentTab(), refreshConnectionAndTasks()]);
  }

  init();
})();
