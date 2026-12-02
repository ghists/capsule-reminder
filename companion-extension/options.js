// 伴侣扩展设置页脚本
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

  const portEl = document.getElementById("opt-port");
  const tokenEl = document.getElementById("opt-token");
  const dwellEl = document.getElementById("opt-dwell");
  const keywordsEl = document.getElementById("opt-keywords");
  const statusEl = document.getElementById("opt-status");
  const btnSave = document.getElementById("btn-save");
  const btnTest = document.getElementById("btn-test");

  function setStatus(text, tone = "") {
    if (!statusEl) return;
    statusEl.textContent = text;
    statusEl.className = tone ? `status ${tone}` : "status";
  }

  function readFormValues() {
    const rawPort = Number(portEl?.value || DEFAULTS.port);
    const port =
      Number.isFinite(rawPort) && rawPort >= 1024 && rawPort <= 65535
        ? Math.trunc(rawPort)
        : DEFAULTS.port;
    const rawDwell = Number(dwellEl?.value || DEFAULTS.dwellMs);
    const dwellMs = Number.isFinite(rawDwell)
      ? Math.max(250, Math.min(60000, Math.trunc(rawDwell)))
      : DEFAULTS.dwellMs;
    const token = String(tokenEl?.value || "").trim();
    const extraKeywords = String(keywordsEl?.value || "").trim();
    return { port, token, dwellMs, extraKeywords };
  }

  function loadOptions() {
    if (!chrome?.storage?.local) return;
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

        if (portEl) portEl.value = String(cfg.port || DEFAULTS.port);
        if (tokenEl) tokenEl.value = resolvedToken;
        if (dwellEl) dwellEl.value = String(cfg.dwellMs || DEFAULTS.dwellMs);
        if (keywordsEl) keywordsEl.value = String(cfg.extraKeywords || "");
      }
    );
  }

  btnSave?.addEventListener("click", () => {
    const next = readFormValues();
    if (portEl) portEl.value = String(next.port);
    if (dwellEl) dwellEl.value = String(next.dwellMs);
    const defToken = String(DEFAULTS.token || "").trim();
    const toStore = Object.assign({}, next, {
      _syncedDefaultToken: next.token && next.token === defToken ? defToken : "__manual__",
    });
    chrome.storage.local.set(toStore, () => {
      setStatus("设置已保存到本地扩展存储", "ok");
    });
  });

  btnTest?.addEventListener("click", async () => {
    const cfg = readFormValues();
    setStatus("正在连接桌面端胶囊...");
    const headers = {};
    if (cfg.token) {
      headers["X-Capsule-Token"] = cfg.token;
    }
    try {
      const resp = await fetch(`http://127.0.0.1:${cfg.port}/api/v1/health`, {
        method: "GET",
        headers,
      });
      if (!resp.ok) {
        setStatus(
          resp.status === 401
            ? "鉴权失败 (401)：请核对 X-Capsule-Token 是否与桌面端一致"
            : `连接返回状态码 HTTP ${resp.status}`,
          "err"
        );
        return;
      }
      const data = await resp.json();
      setStatus(
        `连接成功 (v${data.version || "0.2.0"}) · 待确认 ${data.pending_suggestions || 0} 条 · 监听 ${data.active_watches || 0} 条`,
        "ok"
      );
    } catch {
      setStatus(
        `未能连接到 127.0.0.1:${cfg.port}，请确认 Capsule Reminder 已启动且启用本地 HTTP 服务`,
        "err"
      );
    }
  });

  loadOptions();
})();
