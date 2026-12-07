// 皮肤头像插槽、外挂桌宠（单图精灵 + KuroCat 兼容 15 层骨骼动画）、主题 CSS 注入与音效播放
import { createPetRigEngine } from "./pet_rig.js";

export function createSkinMediaController({
  elements,
  invoke,
  convertFileSrc,
  getCurrentState,
  getCurrentConfig,
  setSubview,
  showExpandStatus,
  focusInput,
  onPetGameStateChange = null,
}) {
  const {
    capsuleEl,
    petDockEl,
    petRigCanvasEl,
    petSpriteEl,
    petGameHudEl,
    petGameHudLabelEl,
    avatarSlotEl,
    skinAudioEl,
    skinStyleEl,
    skinListEl,
  } = elements;

  function syncGameHudUi(snap) {
    const active = Boolean(snap?.activeGame);
    if (capsuleEl) {
      capsuleEl.dataset.petGame = active ? String(snap.activeGame) : "";
    }
    if (petGameHudEl) {
      petGameHudEl.hidden = !active;
    }
    if (petGameHudLabelEl && active) {
      petGameHudLabelEl.textContent = snap.activeLabel || "互动中";
    }
  }

  let currentSkin = null;
  let currentPetPose = "idle";
  let spritePeekPreview = "none";
  let rigVisualPeek = "none";
  let gameHidden = false;

  const petRigEngine = petRigCanvasEl
    ? createPetRigEngine({
        canvasEl: petRigCanvasEl,
        convertFileSrc,
        onAutoPeekChange: (active) =>
          invoke("set_pet_auto_peek", { active: Boolean(active) }).catch(() => "none"),
        onVisualPeekChange: (edge) => {
          rigVisualPeek = edge === "left" || edge === "right" ? edge : "none";
          syncPetPeekAttr();
        },
        onGameStateChange: (snap) => {
          syncGameHudUi(snap);
          onPetGameStateChange?.(snap);
        },
      })
    : null;

  function syncPetPeekAttr() {
    if (!capsuleEl) return;
    const uiCfg = getCurrentConfig()?.ui || {};
    const layout = currentSkin?.manifest?.layout || {};
    if (isRigMode()) {
      const effective =
        spritePeekPreview !== "none"
          ? spritePeekPreview
          : petRigEngine?.hasRig?.()
            ? rigVisualPeek
            : uiCfg.pet_peek_edge === "left" || uiCfg.pet_peek_edge === "right"
              ? uiCfg.pet_peek_edge
              : "none";
      capsuleEl.dataset.petPeek = effective;
      const baseDesk =
        typeof layout.pet_show_desk === "boolean"
          ? layout.pet_show_desk
          : Boolean(currentSkin?.assets?.pet_rig?.showPaws && currentSkin?.assets?.pet_rig?.paws);
      capsuleEl.dataset.petDesk = baseDesk && uiCfg.pet_show_desk !== false ? "true" : "false";
      return;
    }
    const effective =
      spritePeekPreview !== "none"
        ? spritePeekPreview
        : uiCfg.pet_peek_edge === "left" || uiCfg.pet_peek_edge === "right"
          ? uiCfg.pet_peek_edge
          : "none";
    capsuleEl.dataset.petPeek = effective;
    capsuleEl.dataset.petDesk = "false";
  }

  function isRigMode() {
    return Boolean(
      currentSkin?.manifest?.layout?.idle_mode === "pet" &&
        currentSkin?.assets?.pet_rig?.layers?.length > 0,
    );
  }

  function isPetMode() {
    return Boolean(
      currentSkin?.manifest?.layout?.idle_mode === "pet" &&
        (isRigMode() || currentSkin?.assets?.pet_idle),
    );
  }

  function getPetTrigger() {
    return currentSkin?.manifest?.layout?.pet_trigger === "hover" ? "hover" : "click";
  }

  function syncPetRigVisibility() {
    if (!petRigEngine) return;
    const floating = Boolean(getCurrentConfig()?.ui?.floating_mode);
    const resizing = capsuleEl?.dataset?.petResizing === "true";
    const showRig = isRigMode() && getCurrentState() === "idle" && !floating && !resizing && !gameHidden;
    petRigEngine.setVisible(showRig);
  }

  function setGameHidden(hidden) {
    const next = Boolean(hidden);
    if (next === gameHidden) return;
    gameHidden = next;
    syncPetRigVisibility();
  }

  function renderPetSprite(poseOverride = null) {
    if (!capsuleEl || !petDockEl || !petSpriteEl) return;

    if (!isPetMode()) {
      capsuleEl.dataset.idleMode = "pill";
      capsuleEl.dataset.petKind = "none";
      capsuleEl.dataset.petPose = "idle";
      capsuleEl.dataset.petPeek = "none";
      capsuleEl.dataset.petDesk = "false";
      rigVisualPeek = "none";
      petDockEl.hidden = true;
      petSpriteEl.hidden = true;
      petSpriteEl.removeAttribute("src");
      if (petRigCanvasEl) petRigCanvasEl.hidden = true;
      petRigEngine?.clearRig();
      return;
    }

    const layout = currentSkin?.manifest?.layout || {};
    const assets = currentSkin?.assets || {};
    const pose = poseOverride || currentPetPose || "idle";
    currentPetPose = pose;

    capsuleEl.dataset.idleMode = "pet";
    capsuleEl.dataset.petFlip = layout.pet_flip_on_left === false ? "false" : "true";
    capsuleEl.dataset.petPose = pose;
    petDockEl.removeAttribute("title");

    if (isRigMode() && petRigCanvasEl && petRigEngine) {
      const uiCfg = getCurrentConfig()?.ui || {};
      capsuleEl.dataset.petKind = "rig";
      petSpriteEl.hidden = true;
      petSpriteEl.removeAttribute("src");
      petRigCanvasEl.hidden = false;
      petDockEl.hidden = false;
      petRigEngine.loadRig(assets.pet_rig, {
        ...layout,
        userShowDesk: uiCfg.pet_show_desk !== false,
        showKeyBubbles: uiCfg.pet_key_bubbles !== false,
        autoPeekSecs: Number.isFinite(Number(uiCfg.pet_auto_peek_secs))
          ? Number(uiCfg.pet_auto_peek_secs)
          : 30,
        manualPeekEdge: uiCfg.pet_peek_edge || "none",
        dockEdge: uiCfg.dock_edge === "left" ? "left" : "right",
      });
      rigVisualPeek = petRigEngine.getStats()?.peekEdge || "none";
      syncPetPeekAttr();
      syncPetRigVisibility();
      return;
    }

    capsuleEl.dataset.petKind = "sprite";
    if (petRigCanvasEl) petRigCanvasEl.hidden = true;
    petRigEngine?.clearRig();

    let path = assets.pet_idle || "";
    if (pose === "drag") {
      path = assets.pet_drag || assets.pet_hover || assets.pet_idle || "";
    } else if (pose === "hover") {
      path = assets.pet_hover || assets.pet_idle || "";
    } else if (pose === "alert") {
      path = assets.pet_alert || assets.pet_hover || assets.pet_idle || "";
    } else if (pose === "suggest") {
      path = assets.pet_suggest || assets.pet_hover || assets.pet_idle || "";
    }

    if (!path) {
      petDockEl.hidden = true;
      petSpriteEl.hidden = true;
      return;
    }

    const src = convertFileSrc(path);
    if (petSpriteEl.src !== src) {
      petSpriteEl.src = src;
    }
    petSpriteEl.hidden = false;
    petDockEl.hidden = false;
    syncPetPeekAttr();
  }

  function setPetPose(pose = "idle") {
    currentPetPose = pose;
    if (isRigMode()) {
      capsuleEl.dataset.petPose = pose;
      if (pose === "alert" || pose === "suggest") {
        petRigEngine?.triggerHappyBurst(0.9);
      }
      return;
    }
    renderPetSprite(pose);
  }

  function onPetHover(inside) {
    if (isRigMode()) {
      petRigEngine?.onPointerHover(inside);
    }
    setPetPose(inside ? "hover" : "idle");
  }

  function onPetPointerMove(normX, normY, moveDistPx) {
    if (isRigMode()) {
      petRigEngine?.onPointerPet(normX, normY, moveDistPx);
    }
  }

  function setPetDragging(dragging) {
    if (isRigMode()) {
      petRigEngine?.setDragging(dragging);
    }
    if (dragging) {
      setPetPose("drag");
    }
  }

  function onPetInputPulse(pulse) {
    if (isRigMode()) {
      petRigEngine?.onInputPulse(pulse);
    }
  }

  function syncPetRuntimeConfig() {
    const uiCfg = getCurrentConfig()?.ui || {};
    petRigEngine?.setRuntimeOptions({
      showDesk: uiCfg.pet_show_desk !== false,
      showKeyBubbles: uiCfg.pet_key_bubbles !== false,
      autoPeekSecs: Number.isFinite(Number(uiCfg.pet_auto_peek_secs))
        ? Number(uiCfg.pet_auto_peek_secs)
        : 30,
      manualPeekEdge: uiCfg.pet_peek_edge || "none",
      dockEdge: uiCfg.dock_edge === "left" ? "left" : "right",
    });
    syncPetPeekAttr();
    syncPetRigVisibility();
  }

  function setPetPeekPreview(edge) {
    const norm = edge === "left" || edge === "right" ? edge : "none";
    spritePeekPreview = norm;
    petRigEngine?.setPeekPreview?.(norm);
    syncPetPeekAttr();
  }

  function triggerPetEmote(emote) {
    if (isRigMode()) {
      petRigEngine?.triggerEmote(emote);
    } else if (emote === "happy") {
      setPetPose("hover");
    } else {
      setPetPose("idle");
    }
  }

  function getPetRigStats() {
    return petRigEngine?.getStats() || null;
  }

  function handlePetGameCommand(payload) {
    if (!isRigMode() || !petRigEngine) return null;
    const snap = petRigEngine.handleGameCommand(payload);
    syncGameHudUi(snap);
    return snap;
  }

  function isPetGameActive() {
    return Boolean(isRigMode() && petRigEngine?.isGameActive?.());
  }

  function onPetGameClick(normX, normY) {
    return Boolean(isRigMode() && petRigEngine?.onGameClick?.(normX, normY));
  }

  function onPetGameKey(key) {
    return Boolean(isRigMode() && petRigEngine?.onGameKey?.(key));
  }

  function getPetGameSnapshot() {
    return petRigEngine?.getGameSnapshot?.() || null;
  }

  function renderSkinAvatar(state) {
    syncPetRigVisibility();
    const assets = currentSkin?.assets;
    if (!assets) {
      avatarSlotEl.hidden = true;
      avatarSlotEl.innerHTML = "";
      return;
    }

    let path = "";
    if (state === "alert") {
      path = assets.avatar_alert || assets.pet_alert || assets.avatar_idle || "";
    } else if (state === "suggest") {
      path = assets.avatar_suggest || assets.pet_suggest || "";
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
    currentPetPose = "idle";
    skinStyleEl.textContent = payload?.theme_css || "";
    const rootStyle = document.documentElement.style;
    if (payload?.manifest?.layout?.edge_width) {
      rootStyle.setProperty("--edge-width", payload.manifest.layout.edge_width);
    }
    if (payload?.manifest?.layout?.capsule_radius) {
      rootStyle.setProperty("--capsule-radius", payload.manifest.layout.capsule_radius);
    }
    renderPetSprite("idle");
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
        const tag = s.has_rig ? " [骨骼桌宠]" : s.idle_mode === "pet" ? " [桌宠]" : "";
        info.textContent = `${s.name}${tag} (${s.id})`;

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
    isPetMode,
    isRigMode,
    getPetTrigger,
    setPetPose,
    onPetHover,
    onPetPointerMove,
    setPetDragging,
    onPetInputPulse,
    syncPetRigVisibility,
    syncPetRuntimeConfig,
    setGameHidden,
    setPetPeekPreview,
    triggerPetEmote,
    getPetRigStats,
    handlePetGameCommand,
    isPetGameActive,
    onPetGameClick,
    onPetGameKey,
    getPetGameSnapshot,
    renderPetSprite,
    renderSkinAvatar,
    applySkinPayload,
    playCueSound,
    openSkinView,
    switchSkinById,
  };
}
