// 官方在线皮肤广场控制器（拉取 catalog.json / Release 清单，支持缩略图预览、一键安装/升级与应用）

export function createSkinMarketController({
  invoke,
  onSkinInstalled,
  onSkinActivated,
  setFooterStatus,
}) {
  const gridEl = document.getElementById("skin-catalog-grid");
  const statusEl = document.getElementById("skin-catalog-status");
  const btnRefreshEl = document.getElementById("btn-refresh-skin-catalog");
  let loadedOnce = false;
  let loading = false;
  let lastEntries = [];

  function setStatus(text, tone = "") {
    if (!statusEl) return;
    statusEl.textContent = text;
    if (tone) statusEl.dataset.tone = tone;
    else delete statusEl.dataset.tone;
  }

  function renderEntries(entries) {
    if (!gridEl) return;
    gridEl.innerHTML = "";
    if (!entries.length) {
      const empty = document.createElement("div");
      empty.className = "empty-hint";
      empty.textContent = "暂未获取到在线皮肤条目，点击「刷新广场」重试或直接粘贴 .zip 链接安装。";
      gridEl.appendChild(empty);
      return;
    }

    for (const item of entries) {
      const card = document.createElement("div");
      card.className = "skin-market-card";
      card.dataset.catalogSkinId = item.id;

      const thumbWrap = document.createElement("div");
      thumbWrap.className = "skin-market-thumb";
      if (item.preview_url) {
        const img = document.createElement("img");
        img.src = item.preview_url;
        img.alt = item.name;
        img.loading = "lazy";
        img.addEventListener("error", () => {
          img.remove();
          const ph = document.createElement("span");
          ph.className = "skin-market-placeholder";
          ph.textContent = item.has_rig ? "✨" : "🐾";
          thumbWrap.appendChild(ph);
        });
        thumbWrap.appendChild(img);
      } else {
        const ph = document.createElement("span");
        ph.className = "skin-market-placeholder";
        ph.textContent = item.has_rig ? "✨" : "🐾";
        thumbWrap.appendChild(ph);
      }

      const body = document.createElement("div");
      body.className = "skin-market-body";

      const head = document.createElement("div");
      head.className = "skin-market-head";
      const title = document.createElement("span");
      title.className = "skin-market-title";
      title.textContent = item.name;
      const ver = document.createElement("span");
      ver.className = "value-pill";
      ver.textContent = `v${item.version}`;
      head.append(title, ver);

      const tagsRow = document.createElement("div");
      tagsRow.className = "skin-market-tags";
      const tags = Array.isArray(item.tags) && item.tags.length > 0
        ? item.tags
        : [item.has_rig ? "15层骨骼" : item.idle_mode === "pet" ? "单图桌宠" : "主题皮肤"];
      for (const t of tags.slice(0, 3)) {
        const badge = document.createElement("span");
        badge.className = "skin-tag-chip";
        badge.textContent = t;
        tagsRow.appendChild(badge);
      }
      if (item.installed) {
        const instBadge = document.createElement("span");
        instBadge.className = item.has_update ? "skin-tag-chip is-update" : "skin-tag-chip is-installed";
        instBadge.textContent = item.has_update
          ? `可更新 (${item.installed_version || ""})`
          : "已安装";
        tagsRow.appendChild(instBadge);
      }

      const desc = document.createElement("p");
      desc.className = "skin-market-desc";
      desc.textContent = item.description || "外部桌宠/主题皮肤包";

      const actions = document.createElement("div");
      actions.className = "skin-market-actions";
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = item.installed && !item.has_update ? "btn-secondary btn-xs" : "btn-primary btn-xs";
      btn.textContent = item.has_update
        ? `更新到 v${item.version}`
        : item.installed
          ? "立即应用"
          : "一键安装";

      btn.addEventListener("click", async () => {
        btn.disabled = true;
        const oldText = btn.textContent;
        try {
          if (item.installed && !item.has_update) {
            btn.textContent = "切换中...";
            const payload = await invoke("set_active_skin", { skinId: item.id });
            onSkinActivated?.(payload);
            setFooterStatus?.(`已切换皮肤「${item.name}」`, "ok");
            return;
          }
          btn.textContent = "下载安装中...";
          setStatus(`正在从官方仓库下载并安装「${item.name}」...`);
          const summary = await invoke("install_skin_from_url", {
            url: item.download_url,
            activate: true,
          });
          setStatus(`已安装并启用「${summary?.name || item.name}」`, "ok");
          setFooterStatus?.(`已安装并启用皮肤「${summary?.name || item.name}」`, "ok");
          await onSkinInstalled?.();
          await refreshCatalog(true);
        } catch (err) {
          setStatus(`安装失败：${err}`, "error");
          setFooterStatus?.(`安装皮肤失败：${err}`, "error");
        } finally {
          btn.disabled = false;
          btn.textContent = oldText;
        }
      });

      actions.appendChild(btn);
      body.append(head, tagsRow, desc, actions);
      card.append(thumbWrap, body);
      gridEl.appendChild(card);
    }
  }

  async function refreshCatalog(force = false) {
    if (!gridEl || loading) return;
    if (loadedOnce && !force && lastEntries.length > 0) {
      renderEntries(lastEntries);
      return;
    }
    loading = true;
    if (btnRefreshEl) btnRefreshEl.disabled = true;
    setStatus("正在从官方皮肤仓库拉取最新清单...");
    try {
      const entries = await invoke("fetch_skin_catalog", { catalogUrl: null });
      lastEntries = Array.isArray(entries) ? entries : [];
      loadedOnce = true;
      renderEntries(lastEntries);
      setStatus(
        lastEntries.length > 0
          ? `已加载 ${lastEntries.length} 款官方皮肤，支持缩略图预览与一键安装`
          : "当前清单暂无可用皮肤",
        lastEntries.length > 0 ? "ok" : "",
      );
    } catch (err) {
      setStatus(`${err}`, "error");
      if (!lastEntries.length) renderEntries([]);
    } finally {
      loading = false;
      if (btnRefreshEl) btnRefreshEl.disabled = false;
    }
  }

  btnRefreshEl?.addEventListener("click", () => refreshCatalog(true));

  return {
    refreshCatalog,
    ensureLoaded: () => refreshCatalog(false),
  };
}
