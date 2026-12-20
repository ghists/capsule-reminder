// 皮肤头像插槽、外挂桌宠（单图精灵 + KuroCat 兼容 15 层骨骼动画）、主题 CSS 注入与音效播放
import { createPetRigEngine } from "./pet_rig.js";
import { hydratePetGameProgress, setPetGameProgressSyncInvoke } from "./pet_games.js";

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
    petInboxBadgeEl,
    petSoonBubbleEl,
    petGameHudEl,
    petGameHudLabelEl,
    avatarSlotEl,
    skinAudioEl,
    skinStyleEl,
    skinListEl,
  } = elements;

  setPetGameProgressSyncInvoke(invoke);

  let currentSkin = null;
  let currentPetPose = "idle";
  let spritePeekPreview = "none";
  let rigVisualPeek = "none";
  let gameHidden = false;
  let powerPaused = false;
  let petDragging = false;
  let petHoverActive = false;
  let lastSentPassthrough = null;
  let lastHitOver = false;
  let peekRecheckTimer = null;
  let soonBubbleTimer = null;
  const lastCursorWin = { inWin: false, nx: -1, ny: -1 };

  // 单图精灵 64x64 离屏透明通道掩码（仅图片切换时烘焙一次，零运行时 Canvas 开销）
  const SPRITE_MASK_DIM = 64;
  let spriteMaskSrc = "";
  let spriteAlphaMask = null;

  function bakeSpriteAlphaMask() {
    if (!petSpriteEl || !petSpriteEl.complete || !petSpriteEl.naturalWidth || !petSpriteEl.naturalHeight) {
      return;
    }
    if (spriteMaskSrc === petSpriteEl.src && spriteAlphaMask) return;
    try {
      const off = document.createElement("canvas");
      off.width = SPRITE_MASK_DIM;
      off.height = SPRITE_MASK_DIM;
      const octx = off.getContext("2d", { willReadFrequently: true });
      if (!octx) return;
      const pad = 2; // 对应 .pet-dock 的 6px padding 比例
      const avail = SPRITE_MASK_DIM - pad * 2;
      const nw = petSpriteEl.naturalWidth;
      const nh = petSpriteEl.naturalHeight;
      const scale = Math.min(avail / nw, avail / nh);
      const dw = nw * scale;
      const dh = nh * scale;
      const dx = (SPRITE_MASK_DIM - dw) * 0.5;
      const dy = (SPRITE_MASK_DIM - dh) * 0.5;
      octx.clearRect(0, 0, SPRITE_MASK_DIM, SPRITE_MASK_DIM);
      octx.drawImage(petSpriteEl, dx, dy, dw, dh);
      const pixels = octx.getImageData(0, 0, SPRITE_MASK_DIM, SPRITE_MASK_DIM).data;
      const mask = new Uint8Array(SPRITE_MASK_DIM * SPRITE_MASK_DIM);
      for (let i = 0; i < mask.length; i++) {
        mask[i] = pixels[i * 4 + 3];
      }
      spriteAlphaMask = mask;
      spriteMaskSrc = petSpriteEl.src;
    } catch {
      spriteAlphaMask = null;
      spriteMaskSrc = "";
    }
  }

  petSpriteEl?.addEventListener("load", () => {
    bakeSpriteAlphaMask();
    syncPetPassthrough();
  });

  function hitTestSprite(normX, normY) {
    if (!petSpriteEl || petSpriteEl.hidden) return false;
    if (!Number.isFinite(normX) || !Number.isFinite(normY)) return false;
    if (normX < 0 || normX > 1 || normY < 0 || normY > 1) return false;
    if (!spriteAlphaMask) {
      bakeSpriteAlphaMask();
      if (!spriteAlphaMask) return true;
    }
    const peek = capsuleEl?.dataset?.petPeek || "none";
    const flipped =
      capsuleEl?.dataset?.edge === "left" && capsuleEl?.dataset?.petFlip !== "false";
    const flipX = flipped ? -1 : 1;
    let dx = normX - 0.5;
    let dy = normY - 0.5;

    if (peek === "right") {
      const tx = lastHitOver ? 0.30 : 0.42;
      const rad = ((lastHitOver ? 18 : 24) * Math.PI) / 180; // CSS 为 -24deg/-18deg，逆旋转取正
      dx -= tx;
      const c = Math.cos(rad);
      const s = Math.sin(rad);
      const rx = dx * c - dy * s;
      const ry = dx * s + dy * c;
      dx = rx;
      dy = ry;
    } else if (peek === "left") {
      const tx = lastHitOver ? -0.30 : -0.42;
      const rad = (-(lastHitOver ? 18 : 24) * Math.PI) / 180; // CSS 为 +24deg/+18deg，逆旋转取负
      dx *= flipX;
      dx -= tx;
      const c = Math.cos(rad);
      const s = Math.sin(rad);
      const rx = dx * c - dy * s;
      const ry = dx * s + dy * c;
      dx = rx;
      dy = ry;
    } else {
      dx *= flipX;
    }

    const ux = dx + 0.5;
    const uy = dy + 0.5;
    if (ux < 0 || ux > 1 || uy < 0 || uy > 1) return false;
    const cx = Math.max(0, Math.min(SPRITE_MASK_DIM - 1, Math.round(ux * (SPRITE_MASK_DIM - 1))));
    const cy = Math.max(0, Math.min(SPRITE_MASK_DIM - 1, Math.round(uy * (SPRITE_MASK_DIM - 1))));
    for (let oy = -1; oy <= 1; oy++) {
      const py = cy + oy;
      if (py < 0 || py >= SPRITE_MASK_DIM) continue;
      for (let ox = -1; ox <= 1; ox++) {
        const px = cx + ox;
        if (px < 0 || px >= SPRITE_MASK_DIM) continue;
        if (spriteAlphaMask[py * SPRITE_MASK_DIM + px] >= 24) return true;
      }
    }
    return false;
  }

  function isPointInElementNorm(el, normX, normY, padPx = 3) {
    if (!el || el.hidden || !petDockEl) return false;
    const dockRect = petDockEl.getBoundingClientRect();
    if (dockRect.width <= 0 || dockRect.height <= 0) return false;
    const r = el.getBoundingClientRect();
    if (r.width <= 0 || r.height <= 0) return false;
    const px = dockRect.left + normX * dockRect.width;
    const py = dockRect.top + normY * dockRect.height;
    return px >= r.left - padPx && px <= r.right + padPx && py >= r.top - padPx && py <= r.bottom + padPx;
  }

  function hitTestPet(normX, normY) {
    if (!isPetMode()) return false;
    if (isPetGameActive()) return true;
    if (!Number.isFinite(normX) || !Number.isFinite(normY)) return false;
    if (normX < 0 || normX > 1 || normY < 0 || normY > 1) return false;
    if (isPointInElementNorm(petGameHudEl, normX, normY, 3)) return true;
    if (isPointInElementNorm(petSoonBubbleEl, normX, normY, 4)) return true;
    if (isPointInElementNorm(petInboxBadgeEl, normX, normY, 4)) return true;
    if (isRigMode()) {
      return Boolean(petRigEngine?.hitTest?.(normX, normY));
    }
    return hitTestSprite(normX, normY);
  }

  function hitTestPetClient(clientX, clientY) {
    if (!petDockEl || !isPetMode()) return false;
    const rect = petDockEl.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0) return false;
    const nx = (clientX - rect.left) / rect.width;
    const ny = (clientY - rect.top) / rect.height;
    return hitTestPet(nx, ny);
  }

  function pushPetPassthrough(enabled) {
    const next = Boolean(enabled);
    if (next === lastSentPassthrough) return;
    lastSentPassthrough = next;
    invoke("set_pet_passthrough", { enabled: next }).catch(() => {});
  }

  function syncPetPassthrough() {
    const floating = Boolean(getCurrentConfig()?.ui?.floating_mode);
    const resizing = capsuleEl?.dataset?.petResizing === "true";
    const eligible =
      isPetMode() && getCurrentState() === "idle" && !floating && !resizing && !gameHidden;
    if (!eligible) {
      lastSentPassthrough = null;
      if (lastHitOver) {
        lastHitOver = false;
        onPetHover(false);
      }
      return;
    }

    if (petDragging || isPetGameActive()) {
      pushPetPassthrough(false);
      return;
    }

    if (!lastCursorWin.inWin) {
      if (lastHitOver) {
        lastHitOver = false;
        onPetHover(false);
      }
      pushPetPassthrough(true);
      return;
    }

    const hit = hitTestPet(lastCursorWin.nx, lastCursorWin.ny);
    if (hit !== lastHitOver) {
      lastHitOver = hit;
      onPetHover(hit);
    }
    pushPetPassthrough(!hit);
  }

  function schedulePeekPassthroughRecheck() {
    if (peekRecheckTimer) clearTimeout(peekRecheckTimer);
    peekRecheckTimer = setTimeout(() => {
      peekRecheckTimer = null;
      syncPetPassthrough();
    }, 340);
  }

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
    syncPetPassthrough();
  }

  const petRigEngine = petRigCanvasEl
    ? createPetRigEngine({
        canvasEl: petRigCanvasEl,
        convertFileSrc,
        onAutoPeekChange: (active) =>
          invoke("set_pet_auto_peek", { active: Boolean(active) }).catch(() => "none"),
        onVisualPeekChange: (edge) => {
          rigVisualPeek = edge === "left" || edge === "right" ? edge : "none";
          syncPetPeekAttr();
          schedulePeekPassthroughRecheck();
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

  function hideSoonBubble() {
    if (soonBubbleTimer) {
      clearTimeout(soonBubbleTimer);
      soonBubbleTimer = null;
    }
    if (petSoonBubbleEl) {
      petSoonBubbleEl.hidden = true;
      petSoonBubbleEl.classList.remove("is-urgent");
      const textEl = petSoonBubbleEl.querySelector(".pet-soon-text") || petSoonBubbleEl;
      textEl.textContent = "";
    }
    syncPetPassthrough();
  }

  function showSoonBubble(text, urgent = false, durationMs = 8000) {
    if (!petSoonBubbleEl || !isPetMode() || getCurrentState() !== "idle" || isPetGameActive() || gameHidden || powerPaused) {
      return false;
    }
    const label = String(text || "").trim();
    if (!label) return false;
    if (soonBubbleTimer) clearTimeout(soonBubbleTimer);
    const textEl = petSoonBubbleEl.querySelector(".pet-soon-text") || petSoonBubbleEl;
    textEl.textContent = label;
    petSoonBubbleEl.classList.toggle("is-urgent", Boolean(urgent));
    petSoonBubbleEl.hidden = false;
    petRigEngine?.nudgeAttention?.();
    syncPetPassthrough();
    soonBubbleTimer = setTimeout(() => {
      soonBubbleTimer = null;
      hideSoonBubble();
    }, Math.max(2000, durationMs));
    return true;
  }

  async function syncPetGameProgressFromDisk() {
    const hydrated = await hydratePetGameProgress(invoke);
    if (petRigEngine) {
      const snap = petRigEngine.replaceGameProgress(hydrated);
      onPetGameStateChange?.(snap);
    }
    return hydrated;
  }

  function applyExternalPetGameProgress(raw) {
    if (!raw || typeof raw !== "object") return;
    if (petRigEngine) {
      const snap = petRigEngine.replaceGameProgress(raw);
      onPetGameStateChange?.(snap);
    }
  }

  function syncPetRigVisibility() {
    if (petRigEngine) {
      const floating = Boolean(getCurrentConfig()?.ui?.floating_mode);
      const resizing = capsuleEl?.dataset?.petResizing === "true";
      const showRig =
        isRigMode() && getCurrentState() === "idle" && !floating && !resizing && !gameHidden && !powerPaused;
      petRigEngine.setVisible(showRig);
    }
    if (getCurrentState() !== "idle" || gameHidden || powerPaused) {
      hideSoonBubble();
    }
    syncPetPassthrough();
  }

  function setPowerPaused(paused) {
    const next = Boolean(paused);
    if (next === powerPaused) return;
    powerPaused = next;
    syncPetRigVisibility();
  }

  function setGameHidden(hidden) {
    const next = Boolean(hidden);
    const changed = next !== gameHidden;
    gameHidden = next;
    // 退出隐藏态时无条件复查一次画布与穿透，确保 D3D 设备/分辨率恢复后的延时自愈总能唤醒首帧绘制
    if (changed || !next) {
      syncPetRigVisibility();
    }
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
      spriteMaskSrc = "";
      spriteAlphaMask = null;
      petSpriteEl.src = src;
    } else if (petSpriteEl.complete) {
      bakeSpriteAlphaMask();
    }
    petSpriteEl.hidden = false;
    petDockEl.hidden = false;
    syncPetPeekAttr();
    syncPetPassthrough();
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
    const next = Boolean(inside);
    if (next === petHoverActive) return;
    petHoverActive = next;
    if (isRigMode()) {
      petRigEngine?.onPointerHover(next);
    }
    setPetPose(next ? "hover" : "idle");
  }

  function onPetPointerMove(normX, normY, moveDistPx) {
    if (isRigMode()) {
      petRigEngine?.onPointerPet(normX, normY, moveDistPx);
    }
  }

  function setPetDragging(dragging) {
    petDragging = Boolean(dragging);
    if (isRigMode()) {
      petRigEngine?.setDragging(petDragging);
    }
    if (petDragging) {
      setPetPose("drag");
    }
    syncPetPassthrough();
  }

  function onPetInputPulse(pulse) {
    if (isRigMode()) {
      petRigEngine?.onInputPulse(pulse);
    }
    if (pulse && typeof pulse.cursor_in_win === "boolean") {
      lastCursorWin.inWin = pulse.cursor_in_win;
      lastCursorWin.nx = Number.isFinite(pulse.win_nx) ? pulse.win_nx : -1;
      lastCursorWin.ny = Number.isFinite(pulse.win_ny) ? pulse.win_ny : -1;
      syncPetPassthrough();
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
    const base = petRigEngine?.getStats() || null;
    if (!base) return null;
    return {
      ...base,
      passthrough: lastSentPassthrough,
    };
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
    hitTestPet,
    hitTestPetClient,
    setPetDragging,
    onPetInputPulse,
    syncPetRigVisibility,
    syncPetRuntimeConfig,
    syncPetPassthrough,
    setGameHidden,
    setPowerPaused,
    showSoonBubble,
    hideSoonBubble,
    syncPetGameProgressFromDisk,
    applyExternalPetGameProgress,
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
