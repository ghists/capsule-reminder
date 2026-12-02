// 皮肤头像插槽、主题 CSS 注入、音效播放与皮肤选择器

export function createSkinMediaController({
  elements,
  invoke,
  convertFileSrc,
  getCurrentState,
  getCurrentConfig,
  setSubview,
  showExpandStatus,
  focusInput,
}) {
  const { avatarSlotEl, skinAudioEl, skinStyleEl, skinListEl } = elements;
  let currentSkin = null;

  function renderSkinAvatar(state) {
    const assets = currentSkin?.assets;
    if (!assets) {
      avatarSlotEl.hidden = true;
      avatarSlotEl.innerHTML = "";
      return;
    }

    let path = "";
    if (state === "alert") {
      path = assets.avatar_alert || assets.avatar_idle || "";
    } else if (state === "suggest") {
      path = assets.avatar_suggest || "";
    } else if (state === "expand") {
      path = assets.avatar_idle || "";
    }

    if (!path) {
      avatarSlotEl.hidden = true;
      avatarSlotEl.innerHTML = "";
      return;
    }

    const src = convertFileSrc(path);
    let img = avatarSlotEl.querySelector("img");
    if (!img) {
      img = document.createElement("img");
      img.alt = "皮肤插槽";
      avatarSlotEl.appendChild(img);
    }
    if (img.src !== src) {
      img.src = src;
    }
    avatarSlotEl.hidden = false;
  }

  function applySkinPayload(payload) {
    currentSkin = payload;
    skinStyleEl.textContent = payload?.theme_css || "";
    const rootStyle = document.documentElement.style;
    if (payload?.manifest?.layout?.edge_width) {
      rootStyle.setProperty("--edge-width", payload.manifest.layout.edge_width);
    }
    if (payload?.manifest?.layout?.capsule_radius) {
      rootStyle.setProperty("--capsule-radius", payload.manifest.layout.capsule_radius);
    }
    renderSkinAvatar(getCurrentState());
  }

  function playCueSound(kind) {
    const path =
      kind === "alert" || kind === "alert_urgent"
        ? currentSkin?.assets?.sound_notify
        : kind === "suggest"
          ? currentSkin?.assets?.sound_suggest
          : currentSkin?.assets?.sound_launch;

    if (path && kind !== "alert_urgent") {
      skinAudioEl.src = convertFileSrc(path);
      skinAudioEl.currentTime = 0;
      skinAudioEl.play().catch((err) => console.warn("播放皮肤音效失败", err));
      return;
    }

    if (kind !== "alert" && kind !== "alert_urgent") return;

    try {
      const AudioCtx = window.AudioContext || window.webkitAudioContext;
      if (!AudioCtx) return;
      const ctx = new AudioCtx();
      const playChime = (startAt, f1, f2, peak) => {
        const osc = ctx.createOscillator();
        const gain = ctx.createGain();
        osc.type = "sine";
        osc.frequency.setValueAtTime(f1, startAt);
        osc.frequency.exponentialRampToValueAtTime(f2, startAt + 0.14);
        gain.gain.setValueAtTime(peak, startAt);
        gain.gain.exponentialRampToValueAtTime(0.001, startAt + 0.32);
        osc.connect(gain);
        gain.connect(ctx.destination);
        osc.start(startAt);
        osc.stop(startAt + 0.34);
      };

      const t0 = ctx.currentTime;
      if (kind === "alert_urgent") {
        playChime(t0, 740, 988, 0.11);
        playChime(t0 + 0.24, 784, 1046, 0.11);
        setTimeout(() => ctx.close().catch(() => {}), 850);
      } else {
        playChime(t0, 660, 880, 0.08);
        setTimeout(() => ctx.close().catch(() => {}), 500);
      }
    } catch {
      // 忽略音频环境受限错误
    }
  }

  async function switchSkinById(skinId) {
    try {
      const payload = await invoke("set_active_skin", { skinId });
      applySkinPayload(payload);
      if (payload.degraded) {
        showExpandStatus(payload.message || "皮肤损坏，已降级为默认皮肤", "error");
      } else {
        showExpandStatus(`已切换皮肤：${payload.manifest.name}`, "accent");
      }
    } catch (err) {
      showExpandStatus(`切换皮肤失败：${err}`, "error");
    }
  }

  async function openSkinView() {
    try {
      const skins = await invoke("list_skins");
      const activeId =
        currentSkin?.manifest?.id || getCurrentConfig()?.ui?.active_skin || "default";
      skinListEl.innerHTML = "";

      for (const s of skins) {
        const li = document.createElement("li");
        li.className = "skin-item";
        const row = document.createElement("div");
        row.className = "task-row";

        const info = document.createElement("span");
        info.className = "task-title";
        info.textContent = `${s.name} (${s.id})`;

        const btn = document.createElement("button");
        btn.type = "button";
        btn.className = s.id === activeId ? "btn-primary" : "btn-mini";
        btn.textContent = s.id === activeId ? "当前使用" : "应用";
        btn.disabled = s.id === activeId;
        btn.addEventListener("click", async () => {
          await switchSkinById(s.id);
          await openSkinView();
        });

        row.append(info, btn);
        li.appendChild(row);
        skinListEl.appendChild(li);
      }
      setSubview("skin");
    } catch (err) {
      showExpandStatus(`扫描皮肤失败：${err}`, "error");
    }
  }

  document.getElementById("btn-back-from-skin").addEventListener("click", () => {
    setSubview("upcoming");
    showExpandStatus("");
    focusInput();
  });

  return {
    getCurrentSkin: () => currentSkin,
    renderSkinAvatar,
    applySkinPayload,
    playCueSound,
    openSkinView,
    switchSkinById,
  };
}
