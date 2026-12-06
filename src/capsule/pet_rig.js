// 兼容 KuroCat layers.json 协议的 15 层 2D 骨骼活体桌宠渲染引擎
// 特性：眼神跟随全局鼠标、自然眨眼、摸头弯弯笑眼/腮红/飘爱心、尾巴/呆毛/侧马尾/耳坠物理摆动、打字/点鼠标小猫爪联动、久置打盹、零方框发光

export function createPetRigEngine({ canvasEl, convertFileSrc }) {
  const ctx = canvasEl ? canvasEl.getContext("2d") : null;

  let rig = null;
  let rigSig = "";
  let layers = [];
  let bounds = { x: 0, y: 0, w: 1024, h: 1024 };
  let headPivot = { x: 512, y: 595 };
  let eyesMeta = null;
  let pawsMeta = null;
  let showPaws = false;

  let visible = false;
  let rafId = null;
  let lastFrameMs = 0;
  let elapsed = 0;

  // 互动与动画状态
  let targetLookX = 0;
  let targetLookY = 0;
  let lookX = 0;
  let lookY = 0;
  let faceTurnX = 0;
  let headTilt = 0;
  let targetHeadTilt = 0;

  let isHovering = false;
  let isDragging = false;
  let petEnergy = 0;
  let squintAmount = 0;
  let sleepAmount = 0;
  let lastActivityAt = performance.now();
  let lastTapAt = 0;
  let lastHeartAt = 0;

  // 自然眨眼与猫耳微抖
  let isBlinking = false;
  let blinkProgress = 0;
  let nextBlinkAt = performance.now() + 2600 + Math.random() * 2600;
  let earTwitchL = 0;
  let earTwitchR = 0;
  let nextEarTwitchAt = performance.now() + 3400 + Math.random() * 4800;

  // 左右动态小猫爪状态（敲键盘/点鼠标时从蝴蝶结下方自然伸出拍动，静止后平滑隐退）
  const leftPaw = {
    active: 0,
    impact: 0,
    lastAt: -10000,
    tx: 430,
    ty: 875,
    x: 430,
    y: 840,
  };
  const rightPaw = {
    active: 0,
    impact: 0,
    lastAt: -10000,
    tx: 595,
    ty: 875,
    x: 595,
    y: 840,
  };

  // 画布内漂浮爱心与打盹 Zzz 粒子（绝不超出透明画布边界被方框裁切）
  const hearts = [];
  const zzzParticles = [];
  let lastZzzAt = 0;

  function loadRig(rigData) {
    if (!rigData || !Array.isArray(rigData.layers) || rigData.layers.length === 0) {
      clearRig();
      return false;
    }

    const sig = `${rigData.layers.length}:${rigData.layers.map((l) => `${l.name}:${l.resolved_path}`).join("|")}`;
    if (sig === rigSig && layers.length > 0) {
      return true;
    }

    rig = rigData;
    rigSig = sig;
    layers = [];
    const cw = rigData.canvas?.w || 1024;
    const ch = rigData.canvas?.h || 1024;
    headPivot = rigData.headPivot || { x: cw * 0.5, y: ch * 0.58 };
    eyesMeta = rigData.eyes
      ? {
          left: rigData.eyes.left,
          right: rigData.eyes.right,
          color: rigData.eyes.color || "#4c3840",
        }
      : null;
    showPaws = Boolean(rigData.showPaws && rigData.paws);
    pawsMeta = rigData.paws
      ? {
          leftShoulder: rigData.paws.leftShoulder,
          rightShoulder: rigData.paws.rightShoulder,
          fill: rigData.paws.fill || "#fdf6ee",
          outline: rigData.paws.outline || "#543f46",
          pad: rigData.paws.pad || "#f9b2c4",
        }
      : null;

    let minX = Infinity;
    let minY = Infinity;
    let maxX = -Infinity;
    let maxY = -Infinity;

    const sorted = [...rigData.layers].sort((a, b) => (a.z ?? 0) - (b.z ?? 0));
    for (const l of sorted) {
      if (!l.resolved_path) continue;
      const img = new Image();
      img.decoding = "async";
      img.src = convertFileSrc(l.resolved_path);
      layers.push({
        name: l.name || "",
        x: Number(l.x) || 0,
        y: Number(l.y) || 0,
        w: Number(l.w) || 0,
        h: Number(l.h) || 0,
        parallax: Number.isFinite(l.parallax) ? l.parallax : 0.5,
        role: l.role || "",
        headGroup: Boolean(l.headGroup),
        pivotX: Number.isFinite(l.pivotX) ? l.pivotX : (Number(l.x) || 0) + (Number(l.w) || 0) * 0.5,
        pivotY: Number.isFinite(l.pivotY) ? l.pivotY : (Number(l.y) || 0) + (Number(l.h) || 0) * 0.5,
        img,
      });
      minX = Math.min(minX, l.x);
      minY = Math.min(minY, l.y);
      maxX = Math.max(maxX, l.x + l.w);
      maxY = Math.max(maxY, l.y + l.h);
    }

    if (!Number.isFinite(minX)) {
      bounds = { x: 0, y: 0, w: cw, h: ch };
    } else {
      bounds = { x: minX, y: minY, w: Math.max(1, maxX - minX), h: Math.max(1, maxY - minY) };
    }

    if (pawsMeta) {
      leftPaw.x = pawsMeta.leftShoulder.x - 18;
      leftPaw.y = pawsMeta.leftShoulder.y + 92;
      rightPaw.x = pawsMeta.rightShoulder.x + 18;
      rightPaw.y = pawsMeta.rightShoulder.y + 92;
    }

    lastActivityAt = performance.now();
    if (visible) ensureRunning();
    return layers.length > 0;
  }

  function clearRig() {
    stop();
    rig = null;
    rigSig = "";
    layers = [];
    eyesMeta = null;
    pawsMeta = null;
    showPaws = false;
    hearts.length = 0;
    zzzParticles.length = 0;
    if (ctx && canvasEl) {
      ctx.clearRect(0, 0, canvasEl.width, canvasEl.height);
    }
  }

  function hasRig() {
    return layers.length > 0;
  }

  function stop() {
    if (rafId !== null) {
      cancelAnimationFrame(rafId);
      rafId = null;
    }
  }

  function ensureRunning() {
    if (!visible || !layers.length || !ctx || !canvasEl) return;
    if (rafId !== null) return;
    lastFrameMs = performance.now();
    rafId = requestAnimationFrame(tick);
  }

  function setVisible(nextVisible) {
    visible = Boolean(nextVisible);
    if (visible && layers.length > 0) {
      lastActivityAt = performance.now();
      ensureRunning();
    } else {
      stop();
    }
  }

  function setDragging(dragging) {
    isDragging = Boolean(dragging);
    if (isDragging) {
      lastActivityAt = performance.now();
      sleepAmount = 0;
      earTwitchL = Math.max(earTwitchL, 0.7);
      earTwitchR = Math.max(earTwitchR, 0.7);
    }
  }

  function onPointerHover(inside) {
    isHovering = Boolean(inside);
    if (isHovering) {
      lastActivityAt = performance.now();
      petEnergy = Math.max(petEnergy, 0.28);
      earTwitchL = Math.max(earTwitchL, 0.45);
    }
  }

  function spawnHeart(rigX, rigY) {
    if (hearts.length >= 6) return;
    hearts.push({
      x: rigX + (Math.random() - 0.5) * 90,
      y: rigY,
      vx: (Math.random() - 0.5) * 32,
      vy: -88 - Math.random() * 44,
      size: 22 + Math.random() * 14,
      life: 1.0,
      color: Math.random() > 0.35 ? "#ff8fb1" : "#f472b6",
    });
  }

  function onPointerPet(normX, normY, moveDistPx) {
    const now = performance.now();
    lastActivityAt = now;
    // 在画布内轻抚时顺畅引导视线与歪头
    targetLookX = Math.max(-1, Math.min(1, (normX - 0.5) * 1.9));
    targetLookY = Math.max(-1, Math.min(1, (normY - 0.48) * 1.7));

    // 在头部/脸颊区域来回抚摸，激发开心笑眼、脸红与冒爱心
    if (normY <= 0.68 && moveDistPx >= 1.5) {
      const gain = Math.min(0.16, moveDistPx * 0.011);
      petEnergy = Math.min(1.0, petEnergy + gain);
      targetHeadTilt = Math.max(-0.14, Math.min(0.14, (normX - 0.5) * 0.28));
      if (petEnergy > 0.45 && now - lastHeartAt > 420) {
        lastHeartAt = now;
        spawnHeart(headPivot.x + (normX - 0.5) * 160, bounds.y + 72);
      }
    }
  }

  function triggerHappyBurst(durationBoost = 0.85) {
    const now = performance.now();
    lastActivityAt = now;
    sleepAmount = 0;
    petEnergy = Math.max(petEnergy, durationBoost);
    earTwitchL = 1.0;
    earTwitchR = 0.85;
    spawnHeart(headPivot.x, bounds.y + 70);
  }

  function onInputPulse(pulse) {
    if (!pulse || !visible) return;
    const now = performance.now();
    if (Number.isFinite(pulse.look_x)) {
      targetLookX = Math.max(-1, Math.min(1, pulse.look_x));
    }
    if (Number.isFinite(pulse.look_y)) {
      targetLookY = Math.max(-1, Math.min(1, pulse.look_y));
    }

    const hadAction = Boolean(pulse.left_tap || pulse.right_tap || pulse.mouse_tap);
    if (hadAction) {
      lastActivityAt = now;
      lastTapAt = now;
    }

    if (pulse.left_tap && pawsMeta) {
      leftPaw.lastAt = now;
      leftPaw.impact = 1.0;
      leftPaw.tx = pawsMeta.leftShoulder.x - 54 + (Math.random() - 0.5) * 58;
      leftPaw.ty = pawsMeta.leftShoulder.y + 116 + (Math.random() - 0.5) * 26;
      if (Math.random() < 0.22) earTwitchL = Math.max(earTwitchL, 0.55);
    }

    if ((pulse.right_tap || pulse.mouse_tap) && pawsMeta) {
      rightPaw.lastAt = now;
      rightPaw.impact = 1.0;
      rightPaw.tx = pawsMeta.rightShoulder.x + 54 + (Math.random() - 0.5) * 58;
      rightPaw.ty = pawsMeta.rightShoulder.y + 116 + (Math.random() - 0.5) * 26;
      if (Math.random() < 0.22) earTwitchR = Math.max(earTwitchR, 0.55);
    }
  }

  function resizeCanvasIfNeeded() {
    if (!canvasEl || !ctx) return null;
    const rect = canvasEl.getBoundingClientRect();
    const cssW = Math.max(1, Math.round(rect.width));
    const cssH = Math.max(1, Math.round(rect.height));
    const dpr = Math.min(2.5, Math.max(1, window.devicePixelRatio || 1));
    const physW = Math.round(cssW * dpr);
    const physH = Math.round(cssH * dpr);
    if (canvasEl.width !== physW || canvasEl.height !== physH) {
      canvasEl.width = physW;
      canvasEl.height = physH;
    }
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    return { cssW, cssH };
  }

  function drawRigDynamicPaw(paw, shoulder, activeAlpha, isLeft, breath) {
    if (activeAlpha <= 0.02 || !pawsMeta) return;
    const sx = shoulder.x;
    const sy = shoulder.y - breath * 1.1;
    const tx = paw.x;
    const ty = paw.y;
    const dx = tx - sx;
    const dy = ty - sy;
    const dist = Math.hypot(dx, dy);
    if (dist < 10) return;

    const ang = Math.atan2(dy, dx);
    const bend = Math.min(34, dist * 0.14) * (isLeft ? -1 : 1);
    const nx = -Math.sin(ang);
    const ny = Math.cos(ang);
    const mx = (sx + tx) * 0.5 + nx * bend * 0.55;
    const my = (sy + ty) * 0.5 + ny * bend * 0.55;

    const rStart = 30;
    const rMid = 26;
    const rEnd = 32 * (1 + paw.impact * 0.13);
    const ux = Math.cos(ang);
    const uy = Math.sin(ang);

    ctx.save();
    ctx.globalAlpha *= activeAlpha;
    ctx.fillStyle = pawsMeta.fill;
    ctx.strokeStyle = pawsMeta.outline;
    ctx.lineWidth = 8.5;
    ctx.lineCap = "round";
    ctx.lineJoin = "round";

    const sLx = sx + nx * rStart;
    const sLy = sy + ny * rStart;
    const sRx = sx - nx * rStart;
    const sRy = sy - ny * rStart;
    const mLx = mx + nx * rMid;
    const mLy = my + ny * rMid;
    const mRx = mx - nx * rMid;
    const mRy = my - ny * rMid;
    const eLx = tx + nx * rEnd;
    const eLy = ty + ny * rEnd;
    const eRx = tx - nx * rEnd;
    const eRy = ty - ny * rEnd;

    ctx.beginPath();
    ctx.moveTo(sLx, sLy);
    ctx.quadraticCurveTo(mLx, mLy, eLx, eLy);
    ctx.arc(tx, ty, rEnd, ang + Math.PI / 2, ang - Math.PI / 2, true);
    ctx.quadraticCurveTo(mRx, mRy, sRx, sRy);
    ctx.closePath();
    ctx.fill();

    ctx.beginPath();
    ctx.moveTo(sLx, sLy);
    ctx.quadraticCurveTo(mLx, mLy, eLx, eLy);
    ctx.arc(tx, ty, rEnd, ang + Math.PI / 2, ang - Math.PI / 2, true);
    ctx.quadraticCurveTo(mRx, mRy, sRx, sRy);
    ctx.stroke();

    // 爪尖小肉垫指缝短线
    ctx.lineWidth = 5.5;
    for (const side of [-0.38, 0.38]) {
      const fx = tx + nx * (rEnd * side) + ux * (rEnd * 0.45);
      const fy = ty + ny * (rEnd * side) + uy * (rEnd * 0.45);
      const bx = tx + nx * (rEnd * side * 0.92) + ux * (rEnd * 0.96);
      const by = ty + ny * (rEnd * side * 0.92) + uy * (rEnd * 0.96);
      ctx.beginPath();
      ctx.moveTo(fx, fy);
      ctx.lineTo(bx, by);
      ctx.stroke();
    }
    ctx.restore();
  }

  function drawHeartShape(cx, cy, size, color, alpha) {
    ctx.save();
    ctx.globalAlpha = Math.max(0, Math.min(1, alpha));
    ctx.translate(cx, cy);
    const s = size / 16;
    ctx.scale(s, s);
    ctx.beginPath();
    ctx.moveTo(0, 5);
    ctx.bezierCurveTo(-10, -4, -14, -13, -6, -15);
    ctx.bezierCurveTo(-2, -16, 0, -12, 0, -10);
    ctx.bezierCurveTo(0, -12, 2, -16, 6, -15);
    ctx.bezierCurveTo(14, -13, 10, -4, 0, 5);
    ctx.closePath();
    ctx.fillStyle = color;
    ctx.fill();
    ctx.strokeStyle = "#543f46";
    ctx.lineWidth = 1.9;
    ctx.stroke();
    ctx.restore();
  }

  function drawRotated(img, x, y, w, h, px, py, angle, sx = 1, sy = 1, ox = 0, oy = 0) {
    if (!img.naturalWidth) return;
    ctx.save();
    ctx.translate(px + ox, py + oy);
    if (angle !== 0) ctx.rotate(angle);
    if (sx !== 1 || sy !== 1) ctx.scale(sx, sy);
    ctx.drawImage(img, x - px, y - py, w, h);
    ctx.restore();
  }

  function tick(now) {
    rafId = null;
    if (!visible || !layers.length || !ctx || !canvasEl) return;

    const dt = Math.min(0.05, Math.max(0.001, (now - lastFrameMs) / 1000));
    lastFrameMs = now;
    elapsed += dt;

    // 1. 视线、歪头、摸头与打盹状态平滑插值
    const idleSecs = (now - lastActivityAt) / 1000;
    const targetSleep = !isHovering && !isDragging && idleSecs > 75 ? 1 : 0;
    sleepAmount += (targetSleep - sleepAmount) * Math.min(1, dt * (targetSleep > 0 ? 0.8 : 6.0));

    if (!isHovering) {
      petEnergy = Math.max(0, petEnergy - dt * 0.58);
      targetHeadTilt *= Math.pow(0.08, dt);
    } else {
      // 悬停即维持轻微笑意，轻抚头部会进一步升温到开心弯弯眼
      petEnergy = Math.max(0.22, petEnergy - dt * 0.14);
    }

    const targetSquint = isDragging ? 0 : Math.min(1, Math.max(0, (petEnergy - 0.18) / 0.52));
    squintAmount += (targetSquint - squintAmount) * Math.min(1, dt * 8.5);

    const effLookX = sleepAmount > 0.4 ? 0 : targetLookX;
    const effLookY = sleepAmount > 0.4 ? 0.35 : targetLookY;
    lookX += (effLookX - lookX) * Math.min(1, dt * 9.5);
    lookY += (effLookY - lookY) * Math.min(1, dt * 9.5);
    faceTurnX += (effLookX * 0.65 - faceTurnX) * Math.min(1, dt * 5.2);

    const dragTilt = isDragging ? Math.sin(elapsed * 8.5) * 0.11 : 0;
    headTilt += (targetHeadTilt + dragTilt - headTilt) * Math.min(1, dt * 8.5);

    // 2. 自然眨眼
    if (!isBlinking && now >= nextBlinkAt && sleepAmount < 0.4 && squintAmount < 0.35) {
      isBlinking = true;
      blinkProgress = 0;
    }
    if (isBlinking) {
      blinkProgress += dt * 11.5;
      if (blinkProgress >= 2.0) {
        isBlinking = false;
        blinkProgress = 0;
        nextBlinkAt = now + 2800 + Math.random() * 3400;
      }
    }

    // 3. 偶发可爱猫耳抖动
    if (now >= nextEarTwitchAt && sleepAmount < 0.4) {
      if (Math.random() > 0.5) earTwitchL = 0.85;
      else earTwitchR = 0.85;
      nextEarTwitchAt = now + 3800 + Math.random() * 5400;
    }
    earTwitchL = Math.max(0, earTwitchL - dt * 3.2);
    earTwitchR = Math.max(0, earTwitchR - dt * 3.2);

    // 4. 打字/点击小猫爪平滑收放
    for (const paw of [leftPaw, rightPaw]) {
      const wantActive = showPaws && now - paw.lastAt < 280 ? 1 : 0;
      paw.active += (wantActive - paw.active) * Math.min(1, dt * (wantActive ? 22 : 9));
      paw.impact = Math.max(0, paw.impact - dt * 7.5);
      paw.x += (paw.tx - paw.x) * Math.min(1, dt * 26);
      paw.y += (paw.ty - paw.y) * Math.min(1, dt * 26);
    }

    // 5. 粒子更新（爱心 & 打盹 Zzz）
    for (let i = hearts.length - 1; i >= 0; i--) {
      const p = hearts[i];
      p.x += p.vx * dt;
      p.y += p.vy * dt;
      p.life -= dt * 0.95;
      if (p.life <= 0) hearts.splice(i, 1);
    }
    if (sleepAmount > 0.65 && now - lastZzzAt > 1650 && zzzParticles.length < 3) {
      lastZzzAt = now;
      zzzParticles.push({
        x: bounds.x + bounds.w * 0.78,
        y: bounds.y + bounds.h * 0.24,
        life: 1.0,
      });
    }
    for (let i = zzzParticles.length - 1; i >= 0; i--) {
      const z = zzzParticles[i];
      z.x += 18 * dt;
      z.y -= 48 * dt;
      z.life -= dt * 0.45;
      if (z.life <= 0) zzzParticles.splice(i, 1);
    }

    // 6. 渲染分层骨骼到纯透明 Canvas（四边预留充足留白，杜绝任何矩形裁切感）
    const dims = resizeCanvasIfNeeded();
    if (!dims) {
      rafId = requestAnimationFrame(tick);
      return;
    }
    const { cssW, cssH } = dims;
    ctx.clearRect(0, 0, cssW, cssH);

    const t = elapsed;
    const breathFreq = sleepAmount > 0.5 ? 1.55 : 2.35;
    const breath = Math.sin(t * breathFreq) * 0.5 + 0.5;
    const hitL = leftPaw.impact;
    const hitR = rightPaw.impact;
    const hit = Math.max(hitL, hitR);
    const sleep = sleepAmount;
    const squint = squintAmount;
    const blinkVal = isBlinking ? Math.max(0, 1 - Math.abs(blinkProgress - 1)) : 0;

    const isHappyEyes = squint > 0.32 && sleep < 0.45;
    const isSleepEyes = sleep > 0.45;
    const eyeOpenScale = isHappyEyes || isSleepEyes ? 0 : Math.max(0, 1 - blinkVal * 1.15);
    const drawVectorClosedEyes = (eyeOpenScale < 0.18 || isHappyEyes || isSleepEyes) && eyesMeta !== null;

    // 计算缩放，留出约 14% 四周透明呼吸与动画余量（绝不贴边裁切）
    const padRatio = 0.84;
    const k = Math.min((cssW * padRatio) / bounds.w, (cssH * padRatio) / bounds.h);
    const targetW = bounds.w * k;
    const targetH = bounds.h * k;
    const centerX = cssW * 0.5;
    const baseY = cssH * 0.5 + targetH * 0.48;

    const squashY = 1 - hit * 0.042 - sleep * 0.032 + (isDragging ? 0.025 : 0);
    const squashX = 1 + hit * 0.028 + sleep * 0.018 - (isDragging ? 0.018 : 0);
    const bodyShiftY = sleep * 14 + hit * 3.5;

    const typingTilt = (hitR - hitL) * 0.055;
    const idleTilt = Math.sin(t * 1.1) * 0.022 * (1 - sleep * 0.7);
    const headAngle = Math.max(-0.22, Math.min(0.22, headTilt + typingTilt + idleTilt));
    const headShiftX = faceTurnX * 14;
    const headShiftY = -breath * 4.5 * (1 - sleep * 0.35) + sleep * 12 + hit * 5.2;

    const activity = Math.min(
      1,
      hit * 1.4 + squint * 0.85 + leftPaw.active * 0.35 + rightPaw.active * 0.35 + (isDragging ? 0.6 : 0),
    );
    const tailAngle =
      (Math.sin(t * (2.6 + activity * 3.4)) * (0.13 + activity * 0.12) + Math.sin(t * 1.15) * 0.05) *
        (1 - sleep * 0.72) +
      sleep * 0.14;

    const earMood = squint * 0.12 + sleep * 0.16 + hit * 0.04;
    const earAngleL = -earMood - earTwitchL * Math.sin(t * 36) * 0.16 - Math.sin(t * 1.6) * 0.02 * (1 - sleep);
    const earAngleR = earMood + earTwitchR * Math.sin(t * 36 + 1.1) * 0.16 + Math.sin(t * 1.6 + 0.7) * 0.02 * (1 - sleep);

    const ahogeAngle =
      Math.sin(t * (2.9 + activity * 2.5)) * (0.09 + activity * 0.09) * (1 - sleep * 0.65) -
      faceTurnX * 0.08 -
      hit * 0.12;
    const ponytailAngle =
      Math.sin(t * 2.1 - 0.6) * (0.065 + activity * 0.065) * (1 - sleep * 0.6) +
      faceTurnX * 0.07 +
      hit * 0.06;
    const earwearAngle =
      Math.sin(t * 2.7 - 0.9) * (0.09 + activity * 0.09) * (1 - sleep * 0.75) -
      headAngle * 0.65 +
      faceTurnX * 0.06;

    ctx.save();
    ctx.translate(centerX, baseY);
    ctx.scale(squashX, squashY);
    ctx.translate(-targetW * 0.5, -targetH);
    ctx.scale(k, k);
    ctx.translate(-bounds.x, -bounds.y + bodyShiftY);

    let dynamicPawsDrawn = false;
    const hp = headPivot;

    for (const L of layers) {
      const role = L.role;
      const isEyeLayer =
        role === "pupil_l" || role === "pupil_r" || role === "lash_l" || role === "lash_r";
      if (isEyeLayer && drawVectorClosedEyes) continue;

      ctx.save();
      if (L.headGroup) {
        ctx.translate(hp.x + headShiftX, hp.y + headShiftY);
        ctx.rotate(headAngle);
        ctx.translate(-hp.x, -hp.y);
      }

      if (role === "tail") {
        drawRotated(L.img, L.x, L.y, L.w, L.h, L.pivotX, L.pivotY, tailAngle);
      } else if (role === "ear_l") {
        drawRotated(L.img, L.x, L.y, L.w, L.h, L.pivotX, L.pivotY, earAngleL);
      } else if (role === "ear_r") {
        drawRotated(L.img, L.x, L.y, L.w, L.h, L.pivotX, L.pivotY, earAngleR);
      } else if (role === "ponytail") {
        drawRotated(L.img, L.x, L.y, L.w, L.h, L.pivotX, L.pivotY, ponytailAngle);
      } else if (role === "ahoge") {
        drawRotated(L.img, L.x, L.y, L.w, L.h, L.pivotX, L.pivotY, ahogeAngle);
      } else if (role === "earwear") {
        drawRotated(L.img, L.x, L.y, L.w, L.h, L.pivotX, L.pivotY, earwearAngle);
      } else if (role === "arm_l") {
        const idleAlpha = 1 - leftPaw.active;
        if (idleAlpha > 0.02 && L.img.naturalWidth) {
          ctx.save();
          ctx.globalAlpha *= idleAlpha;
          ctx.drawImage(L.img, L.x, L.y - breath * 1.1, L.w, L.h);
          ctx.restore();
        }
      } else if (role === "arm_r") {
        const idleAlpha = 1 - rightPaw.active;
        if (idleAlpha > 0.02 && L.img.naturalWidth) {
          ctx.save();
          ctx.globalAlpha *= idleAlpha;
          ctx.drawImage(L.img, L.x, L.y - breath * 1.1, L.w, L.h);
          ctx.restore();
        }
      } else if (role === "bowtie") {
        if (!dynamicPawsDrawn && showPaws && pawsMeta) {
          dynamicPawsDrawn = true;
          drawRigDynamicPaw(leftPaw, pawsMeta.leftShoulder, leftPaw.active, true, breath);
          drawRigDynamicPaw(rightPaw, pawsMeta.rightShoulder, rightPaw.active, false, breath);
        }
        const bowPop = 1 + hit * 0.045 + breath * 0.014;
        const bowY = -breath * 2.0 + hit * 3.0;
        drawRotated(L.img, L.x, L.y, L.w, L.h, L.pivotX, L.pivotY, typingTilt * 0.6, bowPop, bowPop, 0, bowY);
      } else if (role === "body") {
        if (L.img.naturalWidth) {
          ctx.drawImage(L.img, L.x, L.y - breath * 1.1, L.w, L.h);
        }
      } else if (role === "pupil_l" || role === "pupil_r") {
        const gx = lookX * 9.5;
        const gy = lookY * 6.0;
        drawRotated(L.img, L.x, L.y, L.w, L.h, L.pivotX, L.pivotY, 0, 1, eyeOpenScale, gx, gy);
      } else if (role === "lash_l" || role === "lash_r") {
        const gx = lookX * 2.5;
        const gy = lookY * 1.5;
        drawRotated(L.img, L.x, L.y, L.w, L.h, L.pivotX, L.pivotY, 0, 1, Math.max(0.2, eyeOpenScale), gx, gy);
      } else if (role === "head") {
        if (L.img.naturalWidth) {
          ctx.drawImage(L.img, L.x, L.y, L.w, L.h);
        }
        if (squint > 0.14) {
          ctx.save();
          ctx.fillStyle = `rgba(255, 165, 185, ${(squint * 0.30).toFixed(3)})`;
          ctx.beginPath();
          ctx.ellipse(372, 565, 36, 18, 0, 0, Math.PI * 2);
          ctx.ellipse(658, 565, 36, 18, 0, 0, Math.PI * 2);
          ctx.fill();
          ctx.restore();
        }
      } else if (L.img.naturalWidth) {
        const p = L.parallax;
        const dx = faceTurnX * p * 18;
        const dy = -breath * (L.headGroup ? 1.0 : 0.4) - hit * 2.6 * p;
        ctx.drawImage(L.img, L.x + dx, L.y + dy, L.w, L.h);
      }
      ctx.restore();
    }

    // 矢量弯弯笑眼 / 自然眨眼 / 打盹弯月眼
    if (drawVectorClosedEyes && eyesMeta) {
      ctx.save();
      ctx.translate(hp.x + headShiftX, hp.y + headShiftY);
      ctx.rotate(headAngle);
      ctx.translate(-hp.x, -hp.y);
      ctx.strokeStyle = eyesMeta.color;
      ctx.lineWidth = 8.5;
      ctx.lineCap = "round";
      ctx.lineJoin = "round";

      const drawEyeArc = (eye) => {
        const w = eye.rx * 0.86;
        ctx.beginPath();
        if (isHappyEyes) {
          ctx.moveTo(eye.cx - w, eye.cy + 8);
          ctx.quadraticCurveTo(eye.cx, eye.cy - 22, eye.cx + w, eye.cy + 8);
        } else {
          ctx.moveTo(eye.cx - w, eye.cy - 2);
          ctx.quadraticCurveTo(eye.cx, eye.cy + 18, eye.cx + w, eye.cy - 2);
        }
        ctx.stroke();
      };
      drawEyeArc(eyesMeta.left);
      drawEyeArc(eyesMeta.right);
      ctx.restore();
    }

    // 摸头飘浮小爱心（绘制在画布内部，绝无矩形截断）
    for (const p of hearts) {
      drawHeartShape(p.x, p.y, p.size, p.color, Math.min(1, p.life * 1.4));
    }

    // 打盹轻柔 Zzz
    if (zzzParticles.length > 0) {
      ctx.save();
      ctx.font = "bold 46px 'Segoe UI', sans-serif";
      ctx.textAlign = "center";
      for (const z of zzzParticles) {
        ctx.globalAlpha = Math.max(0, Math.min(0.85, z.life));
        ctx.fillStyle = "#c4b5fd";
        ctx.strokeStyle = "#4c3840";
        ctx.lineWidth = 5;
        ctx.strokeText("z", z.x, z.y);
        ctx.fillText("z", z.x, z.y);
      }
      ctx.restore();
    }

    ctx.restore();
    rafId = requestAnimationFrame(tick);
  }

  return {
    loadRig,
    clearRig,
    hasRig,
    setVisible,
    setDragging,
    onPointerHover,
    onPointerPet,
    onInputPulse,
    triggerHappyBurst,
    getStats: () => ({
      totalLayers: layers.length,
      loadedLayers: layers.filter((l) => l.img.complete && l.img.naturalWidth > 0).length,
      isRunning: rafId !== null,
      petEnergy,
      lastTapAt,
    }),
  };
}
