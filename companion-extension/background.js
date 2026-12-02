// 伴侣扩展 MV3 Service Worker：统一代发本机 HTTP 请求并处理随机 Token 平滑迁移
importScripts("defaults.js");

function getDefaults() {
  return Object.assign(
    {
      port: 17321,
      token: "",
      dwellMs: 650,
      extraKeywords: "",
    },
    globalThis.__CAPSULE_DEFAULTS__ || {}
  );
}

async function resolveAndMigrateConfig() {
  const DEFAULTS = getDefaults();
  if (!chrome?.storage?.local) {
    return {
      port: Number(DEFAULTS.port) || 17321,
      token: String(DEFAULTS.token || "").trim(),
      dwellMs: Number(DEFAULTS.dwellMs) || 650,
      extraKeywords: String(DEFAULTS.extraKeywords || "").trim(),
    };
  }

  return new Promise((resolve) => {
    chrome.storage.local.get(
      {
        port: DEFAULTS.port,
        token: "",
        dwellMs: DEFAULTS.dwellMs,
        extraKeywords: DEFAULTS.extraKeywords,
        _syncedDefaultToken: "",
      },
      (stored) => {
        const defToken = String(DEFAULTS.token || "").trim();
        const curToken = String(stored?.token || "").trim();
        const syncedPrev = String(stored?._syncedDefaultToken || "").trim();

        let finalToken = curToken;
        const updates = {};

        // 当桌面端启用或轮换了默认随机 Token，且本地仍是空值或上一次自动同步的默认 Token 时自动迁移
        if (
          defToken &&
          (!curToken || (syncedPrev && curToken === syncedPrev && syncedPrev !== defToken))
        ) {
          finalToken = defToken;
          updates.token = defToken;
          updates._syncedDefaultToken = defToken;
        } else if (defToken && curToken === defToken && syncedPrev !== defToken) {
          updates._syncedDefaultToken = defToken;
        }

        if (Object.keys(updates).length > 0) {
          try {
            chrome.storage.local.set(updates, () => void chrome.runtime?.lastError);
          } catch {
            // 忽略存储写入异常
          }
        }

        const rawPort = Number(stored?.port || DEFAULTS.port);
        const port =
          Number.isFinite(rawPort) && rawPort >= 1024 && rawPort <= 65535
            ? Math.trunc(rawPort)
            : 17321;
        const rawDwell = Number(stored?.dwellMs || DEFAULTS.dwellMs);
        const dwellMs = Number.isFinite(rawDwell)
          ? Math.max(250, Math.min(60000, Math.trunc(rawDwell)))
          : 650;

        resolve({
          port,
          token: finalToken,
          dwellMs,
          extraKeywords: String(stored?.extraKeywords ?? DEFAULTS.extraKeywords ?? "").trim(),
        });
      }
    );
  });
}

chrome.runtime.onInstalled?.addListener(() => {
  resolveAndMigrateConfig().catch(() => {});
});

chrome.runtime.onStartup?.addListener(() => {
  resolveAndMigrateConfig().catch(() => {});
});

chrome.runtime.onMessage.addListener((msg, _sender, sendResponse) => {
  if (!msg || typeof msg !== "object") return false;

  if (msg.type === "CAPSULE_GET_CONFIG") {
    resolveAndMigrateConfig()
      .then((cfg) => sendResponse({ ok: true, config: cfg }))
      .catch(() => sendResponse({ ok: false, config: getDefaults() }));
    return true;
  }

  if (msg.type === "CAPSULE_API_FETCH") {
    const path = String(msg.path || "");
    if (!path.startsWith("/api/v1/")) {
      sendResponse({ ok: false, status: 400, data: null, error: "invalid api path" });
      return false;
    }

    (async () => {
      const cfg = await resolveAndMigrateConfig();
      const method = String(msg.method || "GET").toUpperCase();
      const headers = {};
      if (method !== "GET" && method !== "HEAD") {
        headers["Content-Type"] = "application/json";
      }
      if (cfg.token) {
        headers["X-Capsule-Token"] = cfg.token;
      }
      const fetchOpts = { method, headers };
      if (msg.body !== undefined && msg.body !== null && method !== "GET") {
        fetchOpts.body = typeof msg.body === "string" ? msg.body : JSON.stringify(msg.body);
      }

      const resp = await fetch(`http://127.0.0.1:${cfg.port}${path}`, fetchOpts);
      const data = await resp.json().catch(() => null);
      sendResponse({ ok: resp.ok, status: resp.status, data });
    })().catch(() => {
      sendResponse({ ok: false, status: 0, data: null, error: "desktop_unreachable" });
    });
    return true;
  }

  return false;
});
