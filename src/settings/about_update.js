// 关于与诊断 + GitHub 一键检查更新面板模块（版本号由后端单一数据源动态注入）
import { escapeHtml } from "../shared/format.js";

export function createAboutAndUpdateController({
  invoke,
  emitEvent,
  activateTab,
  refreshStorageAndHistory,
  openUrlSafe,
}) {
  const verEl = document.getElementById("about-version-pill");
  const sumEl = document.getElementById("about-diag-summary");
  const fbEl = document.getElementById("about-diag-feedback");
  const btnRefreshEl = document.getElementById("btn-refresh-diagnostics");
  const btnExportEl = document.getElementById("btn-export-diagnostics");
  const btnCopyEl = document.getElementById("btn-copy-diag-summary");
  const btnReplayEl = document.getElementById("btn-replay-onboarding");
  const btnOpenExtEl = document.getElementById("btn-about-open-ext");
  const btnCheckUpdateEl = document.getElementById("btn-check-update");
  const updateBoxEl = document.getElementById("about-update-box");

  const checkBtn = document.getElementById("btn-reminder-check");
  const checkPanel = document.getElementById("reminder-checks");
  checkBtn.addEventListener("click", async () => {
    checkPanel.hidden = false;
    checkPanel.textContent = "正在自检…";
    checkBtn.disabled = true;
    try {
      const results = await invoke("run_reminder_checks");
      checkPanel.replaceChildren(...results.map(item => {
        const row = document.createElement("div");
        row.textContent = [item.name, item.status, item.detail].join(" · ");
        return row;
      }));
    } catch (err) {
      checkPanel.textContent = String(err);
    } finally {
      checkBtn.disabled = false;
    }
  });

  let lastDiagSnapshot = null;

  function setFeedback(text, tone = "") {
    if (!fbEl) return;
    fbEl.textContent = text;
    if (tone) fbEl.dataset.tone = tone;
    else delete fbEl.dataset.tone;
  }

  async function refreshAboutDiagnostics() {
    if (!sumEl) return;
    try {
      const diag = await invoke("get_app_diagnostics");
      lastDiagSnapshot = diag;
      const versionStr = diag?.version ? `v${diag.version}` : "v--";
      if (verEl) {
        verEl.textContent = versionStr;
      }
      const hkText = diag?.hotkey?.warning
        ? `${diag.hotkey.active || "未激活"}（⚠ ${diag.hotkey.warning}）`
        : `${diag?.hotkey?.active || diag?.hotkey?.configured || "Alt+Shift+Space"}（正常）`;
      const ocrText = diag?.ocr?.available
        ? `就绪 (${diag.ocr.preferred_language || "zh-Hans-CN"})`
        : "未检测到中文 OCR 语言包";
      const extVer = diag?.companion_extension?.version || "0.2.4";
      sumEl.innerHTML = [
        `<div><b>版本与系统：</b>${escapeHtml(versionStr)} · ${escapeHtml(diag?.os || "windows")} (${escapeHtml(diag?.arch || "x64")})</div>`,
        `<div><b>全局热键：</b>${escapeHtml(hkText)}</div>`,
        `<div><b>离线 OCR：</b>${escapeHtml(ocrText)}</div>`,
        `<div><b>任务概况：</b>总计 ${diag?.task_total ?? 0} 条（启用 ${diag?.task_active ?? 0} / 待确认 ${diag?.task_pending ?? 0}）</div>`,
        `<div><b>感知开关：</b>无感识屏 ${diag?.sensors?.screen_enabled ? "开启" : "关闭"} · 剪贴板识图 ${diag?.sensors?.clipboard_enabled ? "开启" : "关闭"} · 开机自启 ${diag?.sensors?.autostart ? "开启" : "关闭"}</div>`,
        `<div><b>伴侣扩展：</b>v${escapeHtml(extVer)} · 数据目录 <code>${escapeHtml(diag?.data_dir || "")}</code></div>`,
      ].join("");
    } catch (err) {
      sumEl.textContent = `读取诊断信息失败：${err}`;
    }
  }

  function renderUpdateResult(res) {
    if (!updateBoxEl) return;
    updateBoxEl.hidden = false;
    updateBoxEl.innerHTML = "";

    const head = document.createElement("div");
    head.className = "update-box-head";
    const badge = document.createElement("span");
    badge.className = res.has_update ? "update-pill is-new" : "update-pill is-latest";
    badge.textContent = res.has_update
      ? `发现新版本 v${res.latest_version}`
      : `已是最新版本 v${res.current_version}`;
    const title = document.createElement("span");
    title.className = "update-box-title";
    title.textContent = res.release_name || `v${res.latest_version}`;
    head.append(badge, title);
    updateBoxEl.appendChild(head);

    if (res.notes) {
      const notes = document.createElement("pre");
      notes.className = "update-box-notes";
      notes.textContent = res.notes;
      updateBoxEl.appendChild(notes);
    }

    const actions = document.createElement("div");
    actions.className = "inline-actions";
    if (res.installer_url) {
      const btnDl = document.createElement("button");
      btnDl.type = "button";
      btnDl.className = "btn-primary btn-xs";
      btnDl.textContent = `下载安装包 (v${res.latest_version})`;
      btnDl.addEventListener("click", () => openUrlSafe?.(res.installer_url));
      actions.appendChild(btnDl);
    }
    if (res.portable_url) {
      const btnZip = document.createElement("button");
      btnZip.type = "button";
      btnZip.className = "btn-secondary btn-xs";
      btnZip.textContent = "下载免安装便携版 (.zip)";
      btnZip.addEventListener("click", () => openUrlSafe?.(res.portable_url));
      actions.appendChild(btnZip);
    }
    if (res.html_url) {
      const btnPage = document.createElement("button");
      btnPage.type = "button";
      btnPage.className = "btn-ghost btn-xs";
      btnPage.textContent = "打开 GitHub Release 页面";
      btnPage.addEventListener("click", () => openUrlSafe?.(res.html_url));
      actions.appendChild(btnPage);
    }
    updateBoxEl.appendChild(actions);
  }

  async function checkForUpdate() {
    if (!btnCheckUpdateEl) return;
    btnCheckUpdateEl.disabled = true;
    const oldText = btnCheckUpdateEl.textContent;
    btnCheckUpdateEl.textContent = "正在检查...";
    setFeedback("正在连接 GitHub Releases 检查最新版本...");
    try {
      const res = await invoke("check_github_update");
      renderUpdateResult(res);
      setFeedback(
        res.has_update
          ? `发现新版本 v${res.latest_version}（当前 v${res.current_version}），可直接下载覆盖安装`
          : `当前 v${res.current_version} 已是最新正式版`,
        "ok",
      );
    } catch (err) {
      setFeedback(`${err}`, "error");
    } finally {
      btnCheckUpdateEl.disabled = false;
      btnCheckUpdateEl.textContent = oldText;
    }
  }

  btnRefreshEl?.addEventListener("click", refreshAboutDiagnostics);
  btnCheckUpdateEl?.addEventListener("click", checkForUpdate);

  btnExportEl?.addEventListener("click", async () => {
    setFeedback("");
    try {
      const outPath = await invoke("export_diagnostic_report", { path: null });
      if (outPath) {
        setFeedback(`已导出脱敏诊断报告：${outPath}`, "ok");
      }
      await refreshStorageAndHistory?.();
    } catch (err) {
      setFeedback(`导出失败：${err}`, "error");
    }
  });

  btnCopyEl?.addEventListener("click", async () => {
    if (!lastDiagSnapshot) {
      await refreshAboutDiagnostics();
    }
    const text = JSON.stringify(lastDiagSnapshot || {}, null, 2);
    try {
      await navigator.clipboard.writeText(text);
      setFeedback("已复制运行环境诊断摘要（不含密钥与任务明细）", "ok");
    } catch (err) {
      setFeedback(`复制失败：${err}`, "error");
    }
  });

  btnReplayEl?.addEventListener("click", async () => {
    try {
      await emitEvent("capsule://replay-onboarding", {});
      setFeedback("已在主胶囊窗口打开首次上手引导卡片", "ok");
    } catch (err) {
      setFeedback(`唤醒引导失败：${err}`, "error");
    }
  });

  btnOpenExtEl?.addEventListener("click", () => {
    activateTab?.("v2");
    const card = document.getElementById("btn-open-ext-dir");
    if (card) {
      card.scrollIntoView({ behavior: "smooth", block: "center" });
      card.click();
    }
  });

  return {
    refreshAboutDiagnostics,
    checkForUpdate,
  };
}
