// 极简浏览器伴侣内容脚本（Manifest V3，零后台常驻进程，支持高信号与切回标签 250ms 极速感知）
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
  const DEDUP_TTL_MS = 10 * 60 * 1000;
  const FOLLOW_UP_WINDOW_MS = 8000;
  const FAST_URL_RE =
    /\/(usage|limits|quota|billing|plan_information)\b|aistudio\.google\.com|item\.jd\.com|detail\.tmall\.com|item\.taobao\.com|bilibili\.com\/video\//i;
  const USAGE_URL_RE =
    /\/(usage|limits|quota|plan_information)\b|aistudio\.google\.com/i;
  const PRIVATE_AI_CHAT_URL_RE =
    /(?:gemini\.google\.com\/app|chatgpt\.com\/c\/|chat\.openai\.com\/c\/|claude\.ai\/chat\/|chat\.deepseek\.com\/a\/chat\/|kimi\.moonshot\.cn\/chat\/|tongyi\.aliyun\.com\/qianwen\/|grok\.com|perplexity\.ai|poe\.com|doubao\.com\/chat|yuanbao\.tencent\.com)/i;
  const LOW_SIGNAL_URL_RE =
    /(?:baidu\.com\/s|google\.com(?:\.hk)?\/search|bing\.com\/search|duckduckgo\.com|sogou\.com\/web|so\.com\/s|search\.bilibili\.com|s\.taobao\.com|search\.jd\.com|list\.jd\.com|cart\.jd\.com|order\.jd\.com|trade\.taobao\.com|cart\.taobao\.com|github\.com\/|gitlab\.com\/|stackoverflow\.com\/|notion\.so\/|docs\.qq\.com\/|yuque\.com\/|csdn\.net\/|juejin\.cn\/|cnblogs\.com\/|feishu\.cn\/(?:docx|wiki)|t\.bilibili\.com|space\.bilibili\.com|zhihu\.com\/(?:hot|follow)|weibo\.com\/hot|xiaohongshu\.com\/explore)/i;
  const HAS_QUOTA_HINT_RE =
    /额度|配额|用量|限额|次数|已用完|视频生成|生图|重置|刷新|恢复|quota|usage\s+limit|limit\s+reached|resets?\s+(?:in|at)/i;
  const AI_CONSOLE_HOST_RE =
    /(?:gemini\.google\.com|aistudio\.google\.com|chatgpt\.com|chat\.openai\.com|claude\.ai|chat\.deepseek\.com|kimi\.moonshot\.cn|kimi\.ai|tongyi\.aliyun\.com)/i;
  const FAST_TITLE_RE = /用量|限额|配额|额度|usage|quota|limits/i;
  const HAS_QUOTA_TIME_RE = /\d{1,2}\s*[:：]\s*\d{2}|\d+\s*(?:小时|分钟|h|hr|min)/i;

  const INTENT_RE =
    /暂未上市|敬请期待|即将发售|即将上市|即将开售|即将发布|开启预售|开启预约|预售开启|到货通知|降价提醒|等降价|补货通知|全球首发|新品发布|抢票|开票|放票|二开|回流票|放票通知|挂号放号|查分|出成绩|公布成绩|中签公布|报名截止|缴费截止|截稿|限时抢购|超级秒杀|限时秒杀|活动预告|福利夜|每日签到|天天签到|打卡领|前瞻直播|前瞻特别节目|直播预告|维护结束|开服时间|公测开启|开售时间|发售日|额度刷新|额度重置|配额刷新|配额重置|用量刷新|刷新额度|用量限额|当前用量|每周限额|小时限额|日限额|周限额|月限额|免费额度|免费次数|对话额度|生图次数|视频生成次数|图片生成次数|图像生成次数|体力恢复|冷却时间|已用完|额度不足|配额已满|达到限制|重置时间|刷新时间|恢复时间|使用上限|腾讯会议|飞书会议|钉钉会议|reset\s+time|current\s+usage|weekly\s+limit|daily\s+limit|token\s+limit|credit\s+reset|limit\s+reached|resets?\s+in\s+\d+|resets?\s+at\s+\d+|quota\s+reset|usage\s+limit|coming soon|pre-order|preorder|notify me|out of stock|restock|waitlist|maintenance\s+ends?/i;

  const COMMERCE_HOSTS = [
    "item.jd.com",
    "jd.com",
    "item.taobao.com",
    "detail.tmall.com",
    "mi.com",
    "vmall.com",
    "apple.com",
    "store.steampowered.com",
    "pinduoduo.com",
    "suning.com",
    "amazon.cn",
    "amazon.com",
  ];

  // key: `${url}#${hash}` -> lastSentMs
  const sentContentKeys = new Map();
  let runtimeCfg = { ...DEFAULTS };
  let activeTimer = null;
  let followUpObserver = null;
  let followUpDebounce = null;
  let followUpStopTimer = null;
  let followUpRetries = 0;
  let lastObservedRoute = "";
  let lastExtPingMs = 0;
  let watchedUrls = [];
  const reportedWatchKeys = new Map();

  function normalizeObservedRoute(rawUrl) {
    try {
      const parsed = new URL(rawUrl);
      return `${parsed.origin}${parsed.pathname}`;
    } catch {
      return String(rawUrl || "");
    }
  }

  function fastHash(text) {
    let h = 2166136261;
    for (let i = 0; i < text.length; i++) {
      h ^= text.charCodeAt(i);
      h = Math.imul(h, 16777619);
    }
    return (h >>> 0).toString(16);
  }

  function loadStoredConfig() {
    return new Promise((resolve) => {
      try {
        if (typeof chrome !== "undefined" && chrome.storage?.local) {
          chrome.storage.local.get(
            Object.assign({}, DEFAULTS, { _syncedDefaultToken: "" }),
            (cfg) => {
              try {
                const raw = cfg || DEFAULTS;
                const parsedDwell = Number(raw.dwellMs);
                const defToken = String(DEFAULTS.token || "").trim();
                const curToken = String(raw.token || "").trim();
                const syncedPrev = String(raw._syncedDefaultToken || "").trim();
                let resolvedToken = curToken;
                if (
                  defToken &&
                  (!curToken || (syncedPrev && curToken === syncedPrev && syncedPrev !== defToken))
                ) {
                  resolvedToken = defToken;
                }
                runtimeCfg = {
                  port:
                    Number.isFinite(Number(raw.port)) &&
                    Number(raw.port) >= 1024 &&
                    Number(raw.port) <= 65535
                      ? Math.trunc(Number(raw.port))
                      : DEFAULTS.port,
                  token: resolvedToken,
                  dwellMs: Number.isFinite(parsedDwell)
                    ? Math.max(250, Math.min(60000, Math.trunc(parsedDwell)))
                    : DEFAULTS.dwellMs,
                  extraKeywords: String(raw.extraKeywords || "").trim(),
                };
              } catch {
                // 扩展重载或配置读取异常时静默保留默认连接参数
              }
              resolve(runtimeCfg);
            }
          );
        } else {
          resolve(runtimeCfg);
        }
      } catch {
        resolve(runtimeCfg);
      }
    });
  }

  function proxyFetchToBackground(path, method, bodyObj) {
    return new Promise((resolve) => {
      try {
        if (typeof chrome === "undefined" || !chrome.runtime?.sendMessage) {
          resolve({ ok: false, status: 0, data: null });
          return;
        }
        chrome.runtime.sendMessage(
          { type: "CAPSULE_API_FETCH", path, method, body: bodyObj },
          (resp) => {
            if (chrome.runtime?.lastError || !resp) {
              resolve({ ok: false, status: 0, data: null });
              return;
            }
            resolve(resp);
          }
        );
      } catch {
        resolve({ ok: false, status: 0, data: null });
      }
    });
  }

  function computeEffectiveDwellMs(pageUrl, title, fromVisibility = false) {
    // 兼容旧版 8000ms 与 1800ms 缓存值平滑迁移到 650ms
    const normalDwell =
      runtimeCfg.dwellMs === 8000 || runtimeCfg.dwellMs === 1800
        ? 650
        : runtimeCfg.dwellMs;
    if (fromVisibility || FAST_URL_RE.test(pageUrl) || FAST_TITLE_RE.test(title)) {
      return Math.min(normalDwell, 250);
    }
    return normalDwell;
  }

  function matchesIntent(fullText) {
    if (INTENT_RE.test(fullText)) return true;
    const rawExtra = String(runtimeCfg.extraKeywords || "").trim();
    if (!rawExtra) return false;
    const lower = fullText.toLowerCase();
    return rawExtra
      .split(/[,，\n]/)
      .map((s) => s.trim().toLowerCase())
      .some((kw) => kw.length >= 2 && lower.includes(kw));
  }

  function extractCommerceLinks(pageUrl) {
    const picked = [];
    try {
      const pageHost = new URL(pageUrl).hostname.toLowerCase();
      const anchors = document.querySelectorAll("a[href]");
      for (const a of anchors) {
        const href = String(a.href || "").trim();
        if (!href.startsWith("http://") && !href.startsWith("https://")) continue;
        let host = "";
        try {
          host = new URL(href).hostname.toLowerCase();
        } catch {
          continue;
        }
        if (host === pageHost) continue;
        const isCommerce = COMMERCE_HOSTS.some(
          (domain) => host === domain || host.endsWith(`.${domain}`)
        );
        if (isCommerce && !picked.includes(href)) {
          picked.push(href);
          if (picked.length >= 2) break;
        }
      }
    } catch {
      // 忽略异常链接节点
    }
    return picked;
  }

  function pruneSentKeys(nowMs) {
    for (const [k, ts] of sentContentKeys.entries()) {
      if (nowMs - ts > DEDUP_TTL_MS) {
        sentContentKeys.delete(k);
      }
    }
  }

  function disconnectFollowUpObserver() {
    if (followUpObserver !== null) {
      followUpObserver.disconnect();
      followUpObserver = null;
    }
    if (followUpDebounce !== null) {
      clearTimeout(followUpDebounce);
      followUpDebounce = null;
    }
    if (followUpStopTimer !== null) {
      clearTimeout(followUpStopTimer);
      followUpStopTimer = null;
    }
  }

  function clearFollowUp() {
    disconnectFollowUpObserver();
    followUpRetries = 0;
  }

  function clearScheduled() {
    if (activeTimer !== null) {
      clearTimeout(activeTimer);
      activeTimer = null;
    }
    clearFollowUp();
  }

  function normalizeUrlForWatchMatch(raw) {
    try {
      const u = new URL(raw);
      return `${u.hostname.replace(/^www\./i, "").toLowerCase()}${u.pathname.replace(/\/+$/, "") || "/"}`;
    } catch {
      return "";
    }
  }

  function isCurrentPageWatched(curUrl) {
    const curNorm = normalizeUrlForWatchMatch(curUrl);
    if (!curNorm || watchedUrls.length === 0) return false;
    return watchedUrls.some((w) => normalizeUrlForWatchMatch(w) === curNorm);
  }

  async function reportDomIfWatched(curUrl, title, snippet, force = false) {
    if (!force && !isCurrentPageWatched(curUrl)) return;
    if (!snippet || snippet.length < 4) return;

    const repKey = `${curUrl}#${fastHash(snippet)}`;
    const nowMs = Date.now();
    if (!force && reportedWatchKeys.get(repKey) && nowMs - reportedWatchKeys.get(repKey) < 60_000) {
      return;
    }
    reportedWatchKeys.set(repKey, nowMs);

    try {
      await proxyFetchToBackground("/api/v1/watch/report_dom", "POST", {
        url: curUrl,
        page_title: title,
        text: snippet,
      });
    } catch {
      // 忽略本机断连异常
    }
  }

  function pingDesktopIfNeeded(minIntervalMs = 20000) {
    if (document.hidden && minIntervalMs > 0) return;
    const nowMs = Date.now();
    if (minIntervalMs > 0 && nowMs - lastExtPingMs < minIntervalMs) return;
    lastExtPingMs = nowMs;
    proxyFetchToBackground("/api/v1/ext/ping", "POST", {
      fast: true,
      page_title: String(document.title || "").trim(),
      url: String(location.href || ""),
    })
      .then((res) => (res?.ok ? res.data : null))
      .then((data) => {
        if (Array.isArray(data?.watched_urls)) {
          watchedUrls = data.watched_urls;
          const curUrl = String(location.href || "");
          if (isCurrentPageWatched(curUrl)) {
            const title = String(document.title || "").trim();
            const snippet = extractCleanPageText(curUrl);
            reportDomIfWatched(curUrl, title, snippet, false);
          }
        }
      })
      .catch(() => {});
  }

  function extractStructuredBodySnippet(rawText) {
    const cleanLines = String(rawText || "")
      .split(/\r?\n+/)
      .map((line) => line.replace(/[ \t\f\v]+/g, " ").trim())
      .filter((line) => line.length >= 2);
    return cleanLines.join("\n").slice(0, 3500);
  }

  function extractCleanPageText(curUrl) {
    try {
      const urlStr = String(curUrl || location.href || "");
      const parsed = new URL(urlStr);
      const host = parsed.hostname.toLowerCase();
      const path = parsed.pathname.toLowerCase();

      if (host.includes("bilibili.com") && (path.startsWith("/video/") || path.startsWith("/bangumi/play/"))) {
        const nodes = document.querySelectorAll(
          "h1.video-title, .video-info-title-inner, .video-desc-container, #v_desc, .desc-info-text, .video-tag-container, .tag-panel, .video-pod__header"
        );
        const parts = [];
        for (const el of nodes) {
          if (
            el.closest(
              "#commentapp, bili-comments, .recommend-list-v1, .rec-list, .right-container, #biliMainHeader"
            )
          ) {
            continue;
          }
          const t = String(el.innerText || "").trim();
          if (t && !parts.includes(t)) {
            parts.push(t);
          }
        }
        const cleaned = extractStructuredBodySnippet(parts.join("\n"));
        if (cleaned.length >= 8) {
          return cleaned;
        }
      }

      if (host.includes("youtube.com") && path.startsWith("/watch")) {
        const nodes = document.querySelectorAll(
          "#title h1, ytd-watch-metadata #description-inline-expander, #snippet-text"
        );
        const parts = [];
        for (const el of nodes) {
          const t = String(el.innerText || "").trim();
          if (t && !parts.includes(t)) {
            parts.push(t);
          }
        }
        const cleaned = extractStructuredBodySnippet(parts.join("\n"));
        if (cleaned.length >= 8) {
          return cleaned;
        }
      }

      if (
        host === "live.bilibili.com" ||
        host.endsWith(".douyu.com") ||
        host === "douyu.com" ||
        host.endsWith(".huya.com") ||
        host === "huya.com" ||
        host.endsWith("twitch.tv")
      ) {
        const nodes = document.querySelectorAll(
          ".live-title, .room-title, .room-info-down-row, .anchor-info-panel, .announcement-wrapper, .live-announcement, h1, h2"
        );
        const parts = [];
        for (const el of nodes) {
          if (
            el.closest(
              "#chat-items, .chat-history-panel, .chat-history-list, #aside-area-vm, .danmaku-item, .chat-input-ctnr"
            )
          ) {
            continue;
          }
          const t = String(el.innerText || "").trim();
          if (t && !parts.includes(t)) {
            parts.push(t);
          }
        }
        return extractStructuredBodySnippet(parts.join("\n"));
      }

      if (AI_CONSOLE_HOST_RE.test(host)) {
        const mainEl = document.querySelector('main, [role="main"]');
        const mainText = extractStructuredBodySnippet(mainEl?.innerText || "");
        if (mainText.length >= 16) {
          return mainText;
        }
      }
    } catch {
      // 回退到整页提取
    }
    return extractStructuredBodySnippet(document.body?.innerText || "");
  }

  function armFollowUpObserver(scanStartedAtMs) {
    disconnectFollowUpObserver();
    const remainMs = FOLLOW_UP_WINDOW_MS - (Date.now() - scanStartedAtMs);
    if (remainMs <= 200 || followUpRetries >= 3 || !document.body || document.hidden) {
      return;
    }
    followUpObserver = new MutationObserver(() => {
      if (document.hidden) return;
      if (followUpDebounce !== null) {
        clearTimeout(followUpDebounce);
      }
      followUpDebounce = setTimeout(() => {
        followUpDebounce = null;
        tryScanAndReport({ allowFollowUp: true, scanStartedAtMs });
      }, 150);
    });
    followUpObserver.observe(document.body, {
      childList: true,
      subtree: true,
      characterData: true,
    });
    followUpStopTimer = setTimeout(() => {
      clearFollowUp();
    }, remainMs);
  }

  async function tryScanAndReport({ allowFollowUp, scanStartedAtMs }) {
    const curUrl = String(location.href || "");
    if (document.hidden) return;
    if (!curUrl.startsWith("http://") && !curUrl.startsWith("https://")) return;

    const title = String(document.title || "").trim();
    const snippet = extractCleanPageText(curUrl);
    const fullText = `${title}\n${snippet}`;
    const isUsagePage = USAGE_URL_RE.test(curUrl) || FAST_TITLE_RE.test(title);

    if (isCurrentPageWatched(curUrl)) {
      reportDomIfWatched(curUrl, title, snippet, false);
    }

    if (PRIVATE_AI_CHAT_URL_RE.test(curUrl) && !isUsagePage && !HAS_QUOTA_HINT_RE.test(fullText)) {
      clearFollowUp();
      return;
    }

    if (!isUsagePage && LOW_SIGNAL_URL_RE.test(curUrl)) {
      clearFollowUp();
      return;
    }

    // 若用量页尚在骨架屏加载阶段，先监听 DOM 异步卡片上屏后再立即补抓
    if (isUsagePage && !HAS_QUOTA_TIME_RE.test(snippet)) {
      if (allowFollowUp && Date.now() - scanStartedAtMs < FOLLOW_UP_WINDOW_MS) {
        armFollowUpObserver(scanStartedAtMs);
      }
      return;
    }

    if (!matchesIntent(fullText)) {
      if (isUsagePage && allowFollowUp && Date.now() - scanStartedAtMs < FOLLOW_UP_WINDOW_MS) {
        armFollowUpObserver(scanStartedAtMs);
      } else {
        clearFollowUp();
      }
      return;
    }

    const dedupKey = `${curUrl}#${fastHash(snippet)}`;
    const nowMs = Date.now();
    pruneSentKeys(nowMs);
    const prevTs = sentContentKeys.get(dedupKey);
    if (prevTs && nowMs - prevTs < DEDUP_TTL_MS) {
      clearFollowUp();
      return;
    }
    sentContentKeys.set(dedupKey, nowMs);

    const commerceLinks = extractCommerceLinks(curUrl);
    const finalRawText =
      commerceLinks.length > 0
        ? `${snippet}\n商品直达链接: ${commerceLinks.join(" ")}`
        : snippet;

    try {
      const resp = await proxyFetchToBackground("/api/v1/suggest", "POST", {
        source: "passive_browser",
        mode: "raw",
        url: curUrl,
        page_title: title,
        raw_text: finalRawText,
      });
      const data = resp?.data || null;
      if (data && data.accepted === true) {
        clearFollowUp();
        return;
      }
      if (
        data &&
        data.accepted === false &&
        data.reason === "low_intent" &&
        allowFollowUp &&
        followUpRetries < 3 &&
        Date.now() - scanStartedAtMs < FOLLOW_UP_WINDOW_MS
      ) {
        followUpRetries += 1;
        armFollowUpObserver(scanStartedAtMs);
        return;
      }
      clearFollowUp();
    } catch {
      // 本机胶囊未运行或处于勿扰冷却时直接静默忽略
      clearFollowUp();
    }
  }

  async function scheduleScan(fromVisibility = false, routeChanged = false) {
    clearScheduled();
    const pageUrl = String(location.href || "");
    lastObservedRoute = normalizeObservedRoute(pageUrl);
    if (!pageUrl.startsWith("http://") && !pageUrl.startsWith("https://")) {
      return;
    }
    if (document.hidden) return;

    await loadStoredConfig();
    if (document.hidden) return;
    pingDesktopIfNeeded(fromVisibility || routeChanged ? 2500 : 20000);

    const scanStartedAtMs = Date.now();
    const delayMs = computeEffectiveDwellMs(
      pageUrl,
      String(document.title || ""),
      fromVisibility
    );
    activeTimer = setTimeout(() => {
      activeTimer = null;
      tryScanAndReport({ allowFollowUp: true, scanStartedAtMs });
    }, delayMs);
  }

  try {
    if (typeof chrome !== "undefined" && chrome.storage?.onChanged) {
      chrome.storage.onChanged.addListener(() => {
        loadStoredConfig().catch(() => {});
      });
    }

    if (typeof chrome !== "undefined" && chrome.runtime?.onMessage) {
      chrome.runtime.onMessage.addListener((msg, _sender, sendResponse) => {
        if (msg?.type === "CAPSULE_FORCE_REPORT_DOM") {
          const curUrl = String(location.href || "");
          const title = String(document.title || "").trim();
          const snippet = extractCleanPageText(curUrl);
          if (msg.watchedUrl && !watchedUrls.includes(msg.watchedUrl)) {
            watchedUrls.push(msg.watchedUrl);
          }
          reportDomIfWatched(curUrl, title, snippet, true).finally(() => {
            sendResponse({ ok: true });
          });
          return true;
        }
        return false;
      });
    }
  } catch {
    // 扩展热重载后旧标签页仍允许定时器继续通过 fetch 直报本机回环服务
  }

  scheduleScan(false, false);

  // 适配单页应用路由切换与切回标签页瞬时触发（如 Gemini /usage、B 站动态活动页切换）
  window.addEventListener("popstate", () => scheduleScan(false, true));
  window.addEventListener("hashchange", () => scheduleScan(false, true));
  document.addEventListener("visibilitychange", () => {
    if (document.hidden) {
      clearScheduled();
    } else {
      scheduleScan(true, false);
    }
  });
  const urlWatchTimer = setInterval(() => {
    const curRoute = normalizeObservedRoute(location.href);
    if (curRoute !== lastObservedRoute) {
      scheduleScan(false, true);
    }
  }, 400);

  window.addEventListener(
    "pagehide",
    () => {
      clearScheduled();
      clearInterval(urlWatchTimer);
    },
    { once: true }
  );
})();
