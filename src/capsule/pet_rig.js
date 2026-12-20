// 兼容 KuroCat layers.json 协议的 15 层 2D 骨骼活体桌宠渲染引擎（含立体 65% 机械键盘、小白鼠与 4 款桌面互动小游戏）
// 特性：眼神跟随全局鼠标、自然眨眼、摸头弯弯笑眼/腮红/飘爱心、尾巴/呆毛/侧马尾/耳坠物理摆动、
//       立体 65% 机械键盘实时亮灯、小白鼠位移与左右键高亮、左右小猫爪精准拍键与握鼠标、久置打盹、
//       喂猫条/逗猫激光/桌面钓鱼/接小鱼干互动小游戏、头顶小皇冠装扮、零方框发光
import { createPetGameController } from "./pet_games.js";

const KB_TOTAL_ROWS = 5;
const KB_TOTAL_UNITS = 16;

// 66 键 65% 布局，索引 0..65 与后端 pet_input.rs KEY_SLOT_TABLE 严格一一对应
const KEYBOARD_65_KEYS = [
  // Row 0 (slots 0..14)
  { id: "esc", label: "Esc", row: 0, u: 0, w: 1, side: "left", accent: "orange" },
  { id: "1", label: "1", row: 0, u: 1, w: 1, side: "left" },
  { id: "2", label: "2", row: 0, u: 2, w: 1, side: "left" },
  { id: "3", label: "3", row: 0, u: 3, w: 1, side: "left" },
  { id: "4", label: "4", row: 0, u: 4, w: 1, side: "left" },
  { id: "5", label: "5", row: 0, u: 5, w: 1, side: "left" },
  { id: "6", label: "6", row: 0, u: 6, w: 1, side: "right" },
  { id: "7", label: "7", row: 0, u: 7, w: 1, side: "right" },
  { id: "8", label: "8", row: 0, u: 8, w: 1, side: "right" },
  { id: "9", label: "9", row: 0, u: 9, w: 1, side: "right" },
  { id: "0", label: "0", row: 0, u: 10, w: 1, side: "right" },
  { id: "-", label: "-", row: 0, u: 11, w: 1, side: "right" },
  { id: "=", label: "=", row: 0, u: 12, w: 1, side: "right" },
  { id: "bksp", label: "⌫", row: 0, u: 13, w: 2, side: "right", accent: "mod" },
  { id: "del", label: "Del", row: 0, u: 15, w: 1, side: "right", accent: "mod" },
  // Row 1 (slots 15..29)
  { id: "tab", label: "Tab", row: 1, u: 0, w: 1.5, side: "left", accent: "mod" },
  { id: "q", label: "Q", row: 1, u: 1.5, w: 1, side: "left" },
  { id: "w", label: "W", row: 1, u: 2.5, w: 1, side: "left" },
  { id: "e", label: "E", row: 1, u: 3.5, w: 1, side: "left" },
  { id: "r", label: "R", row: 1, u: 4.5, w: 1, side: "left" },
  { id: "t", label: "T", row: 1, u: 5.5, w: 1, side: "left" },
  { id: "y", label: "Y", row: 1, u: 6.5, w: 1, side: "right" },
  { id: "u", label: "U", row: 1, u: 7.5, w: 1, side: "right" },
  { id: "i", label: "I", row: 1, u: 8.5, w: 1, side: "right" },
  { id: "o", label: "O", row: 1, u: 9.5, w: 1, side: "right" },
  { id: "p", label: "P", row: 1, u: 10.5, w: 1, side: "right" },
  { id: "[", label: "[", row: 1, u: 11.5, w: 1, side: "right" },
  { id: "]", label: "]", row: 1, u: 12.5, w: 1, side: "right" },
  { id: "\\", label: "\\", row: 1, u: 13.5, w: 1.5, side: "right", accent: "mod" },
  { id: "pgup", label: "Up", row: 1, u: 15, w: 1, side: "right", accent: "mod" },
  // Row 2 (slots 30..43)
  { id: "caps", label: "Cap", row: 2, u: 0, w: 1.75, side: "left", accent: "mod" },
  { id: "a", label: "A", row: 2, u: 1.75, w: 1, side: "left" },
  { id: "s", label: "S", row: 2, u: 2.75, w: 1, side: "left" },
  { id: "d", label: "D", row: 2, u: 3.75, w: 1, side: "left" },
  { id: "f", label: "F", row: 2, u: 4.75, w: 1, side: "left" },
  { id: "g", label: "G", row: 2, u: 5.75, w: 1, side: "left" },
  { id: "h", label: "H", row: 2, u: 6.75, w: 1, side: "right" },
  { id: "j", label: "J", row: 2, u: 7.75, w: 1, side: "right" },
  { id: "k", label: "K", row: 2, u: 8.75, w: 1, side: "right" },
  { id: "l", label: "L", row: 2, u: 9.75, w: 1, side: "right" },
  { id: ";", label: ";", row: 2, u: 10.75, w: 1, side: "right" },
  { id: "'", label: "'", row: 2, u: 11.75, w: 1, side: "right" },
  { id: "enter", label: "↵", row: 2, u: 12.75, w: 2.25, side: "right", accent: "orange" },
  { id: "pgdn", label: "Dn", row: 2, u: 15, w: 1, side: "right", accent: "mod" },
  // Row 3 (slots 44..56)
  { id: "lshift", label: "⇧", row: 3, u: 0, w: 2.25, side: "left", accent: "mod" },
  { id: "z", label: "Z", row: 3, u: 2.25, w: 1, side: "left" },
  { id: "x", label: "X", row: 3, u: 3.25, w: 1, side: "left" },
  { id: "c", label: "C", row: 3, u: 4.25, w: 1, side: "left" },
  { id: "v", label: "V", row: 3, u: 5.25, w: 1, side: "left" },
  { id: "b", label: "B", row: 3, u: 6.25, w: 1, side: "left" },
  { id: "n", label: "N", row: 3, u: 7.25, w: 1, side: "right" },
  { id: "m", label: "M", row: 3, u: 8.25, w: 1, side: "right" },
  { id: ",", label: ",", row: 3, u: 9.25, w: 1, side: "right" },
  { id: ".", label: ".", row: 3, u: 10.25, w: 1, side: "right" },
  { id: "/", label: "/", row: 3, u: 11.25, w: 1, side: "right" },
  { id: "rshift", label: "⇧", row: 3, u: 12.25, w: 1.75, side: "right", accent: "mod" },
  { id: "up", label: "↑", row: 3, u: 14, w: 1, side: "right", accent: "mod" },
  // Row 4 (slots 57..65)
  { id: "lctrl", label: "Ctrl", row: 4, u: 0, w: 1.25, side: "left", accent: "mod" },
  { id: "win", label: "❖", row: 4, u: 1.25, w: 1.25, side: "left", accent: "mod" },
  { id: "lalt", label: "Alt", row: 4, u: 2.5, w: 1.25, side: "left", accent: "mod" },
  { id: "space", label: "", row: 4, u: 3.75, w: 6.25, side: "left" },
  { id: "ralt", label: "Alt", row: 4, u: 10, w: 1.25, side: "right", accent: "mod" },
  { id: "rctrl", label: "Fn", row: 4, u: 11.25, w: 1.75, side: "right", accent: "mod" },
  { id: "left", label: "←", row: 4, u: 13, w: 1, side: "right", accent: "mod" },
  { id: "down", label: "↓", row: 4, u: 14, w: 1, side: "right", accent: "mod" },
  { id: "right", label: "→", row: 4, u: 15, w: 1, side: "right", accent: "mod" },
];

// 与 KuroCat 65% 布局一致的逻辑舞台坐标系（420 x 408）
const STAGE_W = 420;
const STAGE_H = 408;
const CAT_CENTER_X = 210;
const CAT_BASE_Y = 302;
const CAT_HEIGHT = 226;
const KB_CENTER_X = 236;
const KB_CENTER_Y = 344;
const KB_WIDTH = 264;
const KB_HEIGHT = 76;
const KB_TILT_RAD = (3.4 * Math.PI) / 180;
const MOUSE_BASE_X = 64;
const MOUSE_BASE_Y = 326;

function roundRectPath(ctx, x, y, w, h, r) {
  const rr = Math.min(r, w * 0.5, h * 0.5);
  ctx.beginPath();
  ctx.moveTo(x + rr, y);
  ctx.lineTo(x + w - rr, y);
  ctx.quadraticCurveTo(x + w, y, x + w, y + rr);
  ctx.lineTo(x + w, y + h - rr);
  ctx.quadraticCurveTo(x + w, y + h, x + w - rr, y + h);
  ctx.lineTo(x + rr, y + h);
  ctx.quadraticCurveTo(x, y + h, x, y + h - rr);
  ctx.lineTo(x, y + rr);
  ctx.quadraticCurveTo(x, y, x + rr, y);
  ctx.closePath();
}

function trapezoidPath(ctx, topHalfW, botHalfW, topY, botY, r) {
  const rad = Math.max(1, r);
  ctx.beginPath();
  ctx.moveTo(-topHalfW + rad, topY);
  ctx.lineTo(topHalfW - rad, topY);
  ctx.quadraticCurveTo(topHalfW, topY, topHalfW + (botHalfW - topHalfW) * 0.08, topY + rad);
  ctx.lineTo(botHalfW - (botHalfW - topHalfW) * 0.06, botY - rad);
  ctx.quadraticCurveTo(botHalfW, botY, botHalfW - rad, botY);
  ctx.lineTo(-botHalfW + rad, botY);
  ctx.quadraticCurveTo(-botHalfW, botY, -botHalfW + (botHalfW - topHalfW) * 0.06, botY - rad);
  ctx.lineTo(-topHalfW - (botHalfW - topHalfW) * 0.08, topY + rad);
  ctx.quadraticCurveTo(-topHalfW, topY, -topHalfW + rad, topY);
  ctx.closePath();
}

function deskWidthScale(localY) {
  return 0.94 + ((localY + KB_HEIGHT * 0.5) / KB_HEIGHT) * 0.09;
}

export function createPetRigEngine({
  canvasEl,
  convertFileSrc,
  onAutoPeekChange = null,
  onVisualPeekChange = null,
  onGameStateChange = null,
}) {
  const ctx = canvasEl ? canvasEl.getContext("2d", { willReadFrequently: true }) : null;
  const gameCtrl = createPetGameController({
    onStateChange: (snap) => {
      syncVisualPeekEdge();
      onGameStateChange?.(snap);
    },
  });
  let lastStageCssW = 248;
  let lastStageCssH = 242;

  let rig = null;
  let rigSig = "";
  let layers = [];
  let bounds = { x: 0, y: 0, w: 1024, h: 1024 };
  let headPivot = { x: 512, y: 595 };
  let eyesMeta = null;
  let pawsMeta = null;
  let showPaws = false;
  let showDesk = false;
  let baseShowDesk = false;
  let showKeyBubbles = true;
  let forceSleepUntil = 0;

  let visible = false;
  let hasDrawnFrame = false;
  let hitTestTainted = false;
  let rafId = null;
  let lastFrameMs = 0;
  let lastDrawMs = 0;
  let elapsed = 0;
  const MAX_RIG_TEX_DIM = 512;

  // 静态键盘离屏缓存（单次烘焙机壳与 66 枚未按压键帽，运行时 0 额外 CPU 开销）
  let kbCacheCanvas = null;
  let kbCacheKey = "";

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
  let lastKeyTapAt = performance.now();
  let lastPetMoveAt = 0;
  let lastTapAt = 0;
  let lastHeartAt = 0;

  // KuroCat 风格贴边躲猫猫状态（手动拖入边框 + 长时间不打字自动缩进边框）
  let manualPeekEdge = "none"; // "none" | "left" | "right"
  let peekPreviewEdge = "none"; // 拖动推进边框实时预览
  let autoPeekActive = false;
  let autoPeekSecs = 30;
  let dockEdge = "right";
  let peekVisualEdge = "right";
  let peekAmount = 0;
  let peekHover = 0;
  let lastReportedVisualPeek = "none";

  function computeVisualPeekEdge() {
    if (!layers.length || gameCtrl.isActive()) return "none";
    if (peekPreviewEdge !== "none") return peekPreviewEdge;
    if (manualPeekEdge !== "none") return manualPeekEdge;
    if (autoPeekActive) return peekVisualEdge;
    return "none";
  }

  function syncVisualPeekEdge() {
    const next = computeVisualPeekEdge();
    if (next === lastReportedVisualPeek) return;
    lastReportedVisualPeek = next;
    onVisualPeekChange?.(next);
  }

  // 65% 键盘按压状态与小白鼠联动状态
  const keyPress = new Float32Array(KEYBOARD_65_KEYS.length);
  const keyHeld = new Uint8Array(KEYBOARD_65_KEYS.length);
  let kbBounce = 0;

  let mouseTargetOx = 0;
  let mouseTargetOy = 0;
  let mouseOx = 0;
  let mouseOy = 0;
  let mouseLeftDown = false;
  let mouseRightDown = false;
  let mouseMiddleDown = false;
  let mouseLeftPress = 0;
  let mouseRightPress = 0;
  let mouseMiddlePress = 0;
  let lastMouseActiveAt = -10000;

  // 自然眨眼与猫耳微抖
  let isBlinking = false;
  let blinkProgress = 0;
  let nextBlinkAt = performance.now() + 2600 + Math.random() * 2600;
  let earTwitchL = 0;
  let earTwitchR = 0;
  let nextEarTwitchAt = performance.now() + 3400 + Math.random() * 4800;

  // 左右小猫爪状态（坐标系：启用键鼠时为 420x408 舞台坐标，否则为 1024 rig 坐标）
  const leftPaw = {
    active: 0,
    impact: 0,
    lastAt: -10000,
    mode: "idle", // "idle" | "mouse" | "key"
    tx: MOUSE_BASE_X,
    ty: MOUSE_BASE_Y + 4,
    x: CAT_CENTER_X - 24,
    y: CAT_BASE_Y,
  };
  const rightPaw = {
    active: 0,
    impact: 0,
    lastAt: -10000,
    mode: "idle",
    tx: KB_CENTER_X + 20,
    ty: KB_CENTER_Y,
    x: CAT_CENTER_X + 24,
    y: CAT_BASE_Y,
  };

  const hearts = [];
  const zzzParticles = [];
  const bubbles = [];
  const mouseBadges = [];
  let lastZzzAt = 0;

  function getKeyRectInKbLocal(key) {
    const padX = 7;
    const padY = 6;
    const innerW = KB_WIDTH - padX * 2;
    const innerH = KB_HEIGHT - padY * 2;
    const rowH = innerH / KB_TOTAL_ROWS;
    const unitW = innerW / KB_TOTAL_UNITS;
    const gap = 0.9;

    // 面向猫咪视角（Space 在最靠近猫的顶排，Esc 在底排）
    const screenRowTop = KB_TOTAL_ROWS - (key.row + 1);
    const screenUStart = KB_TOTAL_UNITS - (key.u + key.w);
    const rowCenterFrac = (screenRowTop + 0.5) / KB_TOTAL_ROWS;
    const depthScale = 0.94 + rowCenterFrac * 0.09;

    const rawX = -innerW * 0.5 + screenUStart * unitW + gap * 0.5;
    const rawW = key.w * unitW - gap;
    return {
      x: rawX * depthScale,
      y: -innerH * 0.5 + screenRowTop * rowH + gap * 0.5,
      w: rawW * depthScale,
      h: rowH - gap - 0.8,
    };
  }

  function getKeyStageCenter(slotIdx) {
    const key = KEYBOARD_65_KEYS[slotIdx];
    if (!key) return { x: KB_CENTER_X, y: KB_CENTER_Y };
    const r = getKeyRectInKbLocal(key);
    const lx = r.x + r.w * 0.5;
    const ly = r.y + r.h * 0.5;
    const c = Math.cos(KB_TILT_RAD);
    const s = Math.sin(KB_TILT_RAD);
    return {
      x: KB_CENTER_X + lx * c - ly * s,
      y: KB_CENTER_Y + lx * s + ly * c,
    };
  }

  function loadRig(rigData, layoutOpts = null) {
    if (!rigData || !Array.isArray(rigData.layers) || rigData.layers.length === 0) {
      clearRig();
      return false;
    }

    const wantDesk =
      typeof layoutOpts?.pet_show_desk === "boolean"
        ? layoutOpts.pet_show_desk
        : Boolean(rigData.showPaws && rigData.paws);
    const sig = `${wantDesk ? 1 : 0}:${rigData.layers.length}:${rigData.layers.map((l) => `${l.name}:${l.resolved_path}`).join("|")}`;
    if (sig === rigSig && layers.length > 0) {
      syncVisualPeekEdge();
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
    baseShowDesk = wantDesk;
    showDesk =
      typeof layoutOpts?.userShowDesk === "boolean"
        ? baseShowDesk && layoutOpts.userShowDesk
        : baseShowDesk;
    if (typeof layoutOpts?.showKeyBubbles === "boolean") {
      showKeyBubbles = layoutOpts.showKeyBubbles;
    }
    if (typeof layoutOpts?.autoPeekSecs === "number" && Number.isFinite(layoutOpts.autoPeekSecs)) {
      autoPeekSecs = Math.max(0, Math.min(600, Math.round(layoutOpts.autoPeekSecs)));
    }
    if (layoutOpts?.dockEdge === "left" || layoutOpts?.dockEdge === "right") {
      dockEdge = layoutOpts.dockEdge;
    }
    if (layoutOpts?.manualPeekEdge === "left" || layoutOpts?.manualPeekEdge === "right") {
      manualPeekEdge = layoutOpts.manualPeekEdge;
      peekVisualEdge = manualPeekEdge;
    } else if (layoutOpts?.manualPeekEdge === "none") {
      manualPeekEdge = "none";
    }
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
      const layerObj = {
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
        img: null,
        ready: false,
      };
      const img = new Image();
      img.crossOrigin = "anonymous";
      img.decoding = "async";
      let retriedNoCors = false;
      img.onerror = () => {
        if (!retriedNoCors && img.crossOrigin) {
          retriedNoCors = true;
          img.crossOrigin = null;
          img.src = convertFileSrc(l.resolved_path);
        }
      };
      img.onload = () => {
        const nw = img.naturalWidth || 0;
        const nh = img.naturalHeight || 0;
        if (nw <= 0 || nh <= 0) return;
        // 超过 512px 的高分原图一次性缩放到适配显存尺寸，节省约 75% 解码位图与 GPU 纹理内存
        if (nw > MAX_RIG_TEX_DIM || nh > MAX_RIG_TEX_DIM) {
          const ratio = Math.min(MAX_RIG_TEX_DIM / nw, MAX_RIG_TEX_DIM / nh);
          const tw = Math.max(1, Math.round(nw * ratio));
          const th = Math.max(1, Math.round(nh * ratio));
          const off = document.createElement("canvas");
          off.width = tw;
          off.height = th;
          const octx = off.getContext("2d");
          if (octx) {
            octx.imageSmoothingEnabled = true;
            octx.imageSmoothingQuality = "high";
            octx.drawImage(img, 0, 0, tw, th);
            layerObj.img = off;
            layerObj.ready = true;
            img.onload = null;
            img.src = "";
            return;
          }
        }
        layerObj.img = img;
        layerObj.ready = true;
      };
      img.src = convertFileSrc(l.resolved_path);
      layers.push(layerObj);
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

    if (showDesk) {
      leftPaw.x = MOUSE_BASE_X + 6;
      leftPaw.y = MOUSE_BASE_Y + 4;
      rightPaw.x = KB_CENTER_X + 20;
      rightPaw.y = KB_CENTER_Y - 12;
    } else if (pawsMeta) {
      leftPaw.x = pawsMeta.leftShoulder.x - 18;
      leftPaw.y = pawsMeta.leftShoulder.y + 92;
      rightPaw.x = pawsMeta.rightShoulder.x + 18;
      rightPaw.y = pawsMeta.rightShoulder.y + 92;
    }

    lastActivityAt = performance.now();
    lastKeyTapAt = lastActivityAt;
    autoPeekActive = false;
    peekPreviewEdge = "none";
    peekAmount = manualPeekEdge !== "none" ? 1 : 0;
    syncVisualPeekEdge();
    if (visible) ensureRunning();
    return layers.length > 0;
  }

  function clearRig() {
    stop();
    hasDrawnFrame = false;
    hitTestTainted = false;
    rig = null;
    rigSig = "";
    layers = [];
    eyesMeta = null;
    pawsMeta = null;
    showPaws = false;
    showDesk = false;
    baseShowDesk = false;
    keyPress.fill(0);
    keyHeld.fill(0);
    hearts.length = 0;
    zzzParticles.length = 0;
    bubbles.length = 0;
    mouseBadges.length = 0;
    syncVisualPeekEdge();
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

  function normToStage(normX, normY) {
    const cssW = Math.max(1, lastStageCssW);
    const cssH = Math.max(1, lastStageCssH);
    const uniformScale = Math.min((cssW * 0.94) / STAGE_W, (cssH * 0.94) / STAGE_H);
    const offsetX = (cssW - STAGE_W * uniformScale) * 0.5;
    const offsetY = (cssH - STAGE_H * uniformScale) * 0.5;
    const px = normX * cssW;
    const py = normY * cssH;
    return {
      x: (px - offsetX) / Math.max(0.001, uniformScale),
      y: (py - offsetY) / Math.max(0.001, uniformScale),
    };
  }

  const rigGameHooks = {
    onHappy: (boost = 0.72) => {
      lastActivityAt = performance.now();
      sleepAmount = 0;
      petEnergy = Math.max(petEnergy, boost);
      earTwitchL = Math.max(earTwitchL, 0.75);
      earTwitchR = Math.max(earTwitchR, 0.75);
      if (boost >= 0.88) spawnHeart(headPivot.x, bounds.y + 72);
    },
    onPawTarget: (side, stageX, stageY, hit = true) => {
      const now = performance.now();
      lastActivityAt = now;
      const paw = side === "left" ? leftPaw : rightPaw;
      paw.mode = "key";
      paw.tx = stageX;
      paw.ty = stageY;
      paw.lastAt = now;
      if (hit) paw.impact = 1.0;
    },
  };

  function setVisible(nextVisible) {
    visible = Boolean(nextVisible);
    if (visible && layers.length > 0) {
      const now = performance.now();
      lastFrameMs = now;
      lastActivityAt = now;
      lastKeyTapAt = now;
      ensureRunning();
    } else {
      isHovering = false;
      isDragging = false;
      petEnergy = 0;
      squintAmount = 0;
      if (gameCtrl.isActive()) {
        gameCtrl.stop();
      }
      if (autoPeekActive) {
        autoPeekActive = false;
        peekAmount = manualPeekEdge !== "none" ? 1 : 0;
      }
      syncVisualPeekEdge();
      stop();
    }
  }

  function exitAutoPeekIfNeeded() {
    if (!autoPeekActive) return;
    autoPeekActive = false;
    earTwitchL = Math.max(earTwitchL, 0.72);
    earTwitchR = Math.max(earTwitchR, 0.72);
    syncVisualPeekEdge();
    if (typeof onAutoPeekChange === "function") {
      Promise.resolve(onAutoPeekChange(false)).catch(() => {});
    }
  }

  function setDragging(dragging) {
    isDragging = Boolean(dragging);
    if (isDragging) {
      const now = performance.now();
      lastActivityAt = now;
      lastKeyTapAt = now;
      exitAutoPeekIfNeeded();
      sleepAmount = 0;
      earTwitchL = Math.max(earTwitchL, 0.7);
      earTwitchR = Math.max(earTwitchR, 0.7);
    }
  }

  function setPeekPreview(edge) {
    const next = edge === "left" || edge === "right" ? edge : "none";
    if (next !== peekPreviewEdge) {
      peekPreviewEdge = next;
      if (next !== "none") {
        peekVisualEdge = next;
        earTwitchL = Math.max(earTwitchL, 0.75);
        earTwitchR = Math.max(earTwitchR, 0.75);
      }
      lastActivityAt = performance.now();
      syncVisualPeekEdge();
    }
  }

  function onPointerHover(inside) {
    const next = Boolean(inside);
    if (next === isHovering) return;
    isHovering = next;
    if (isHovering) {
      lastActivityAt = performance.now();
      if (!gameCtrl.isActive()) {
        earTwitchL = Math.max(earTwitchL, 0.45);
      }
    } else {
      gameCtrl.handlePointerLeave();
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

  function fallbackGeometricHitTest(normX, normY) {
    if (peekAmount > 0.35) {
      const isLeft = peekVisualEdge === "left";
      const cx = isLeft ? 0.14 : 0.86;
      const cy = 0.50;
      const dx = (normX - cx) / 0.24;
      const dy = (normY - cy) / 0.27;
      return dx * dx + dy * dy <= 1.0;
    }
    // 坐姿猫头身椭圆 + 下方键鼠区（仅在极罕见 Canvas 跨域污染时作为精确几何兜底）
    const catDx = (normX - 0.50) / 0.26;
    const catDy = (normY - 0.46) / 0.28;
    if (catDx * catDx + catDy * catDy <= 1.0) return true;
    if (showDesk && normX >= 0.10 && normX <= 0.88 && normY >= 0.70 && normY <= 0.94) return true;
    return false;
  }

  function hitTest(normX, normY) {
    if (!layers.length || !ctx || !canvasEl || canvasEl.hidden) return false;
    if (gameCtrl.isActive()) return true;
    if (!Number.isFinite(normX) || !Number.isFinite(normY)) return false;
    if (normX < 0 || normX > 1 || normY < 0 || normY > 1) return false;
    const cw = canvasEl.width | 0;
    const ch = canvasEl.height | 0;
    if (cw <= 0 || ch <= 0) return false;
    // 贴图图层仍在首次异步解码或首帧尚未绘制时暂放行，避免加载瞬间无法点击
    if (!hasDrawnFrame || !layers.some((l) => l.ready && texReady(l.img))) return true;
    if (hitTestTainted) {
      return fallbackGeometricHitTest(normX, normY);
    }
    const px = Math.max(0, Math.min(cw - 1, Math.round(normX * (cw - 1))));
    const py = Math.max(0, Math.min(ch - 1, Math.round(normY * (ch - 1))));
    const dpr = Math.max(1, Math.min(3, window.devicePixelRatio || 1));
    // 紧贴像素轮廓并保留 3px 舒适边缘，既防误触空白区又保证点猫耳/发丝跟手
    const radius = Math.max(2, Math.round(3 * dpr));
    const x0 = Math.max(0, px - radius);
    const y0 = Math.max(0, py - radius);
    const w = Math.min(cw - x0, radius * 2 + 1);
    const h = Math.min(ch - y0, radius * 2 + 1);
    try {
      const data = ctx.getImageData(x0, y0, w, h).data;
      for (let i = 3; i < data.length; i += 4) {
        if (data[i] >= 24) return true;
      }
      return false;
    } catch {
      hitTestTainted = true;
      return fallbackGeometricHitTest(normX, normY);
    }
  }

  function onPointerPet(normX, normY, moveDistPx) {
    const now = performance.now();
    lastActivityAt = now;
    if (gameCtrl.isActive()) {
      lastPetMoveAt = now;
      const pt = normToStage(normX, normY);
      gameCtrl.handlePointerMove(pt.x, pt.y);
      return;
    }
    // 只有真正落在不透明贴图实体上才响应抚摸，彻底杜绝划过透明空白区触发虚假笑眼
    if (!hitTest(normX, normY)) {
      return;
    }
    targetLookX = Math.max(-1, Math.min(1, (normX - 0.5) * 1.9));
    targetLookY = Math.max(-1, Math.min(1, (normY - 0.42) * 1.7));

    // 头部抚摸热区（探头态整个探出部分皆为头部可摸；坐姿带键鼠时上方 62%，纯立绘上方 68%）
    const headCutoff = showDesk ? 0.62 : 0.68;
    const inHeadZone = peekAmount > 0.35 || normY <= headCutoff;
    if (moveDistPx >= 1.5) {
      lastPetMoveAt = now;
    }
    if (inHeadZone && moveDistPx >= 1.5) {
      const gain = Math.min(0.16, moveDistPx * 0.011);
      petEnergy = Math.min(1.0, petEnergy + gain);
      targetHeadTilt = Math.max(-0.14, Math.min(0.14, (normX - 0.5) * 0.28));
      if (petEnergy > 0.45 && now - lastHeartAt > 420) {
        lastHeartAt = now;
        spawnHeart(headPivot.x + (normX - 0.5) * 160, bounds.y + 72);
      }
    }
  }

  function onGameClick(normX, normY) {
    if (!gameCtrl.isActive()) return false;
    const pt = normToStage(normX, normY);
    return gameCtrl.handleClick(pt.x, pt.y, rigGameHooks);
  }

  function onGameKey(key) {
    if (!gameCtrl.isActive()) return false;
    return gameCtrl.handleKeyAction(key, rigGameHooks);
  }

  function handleGameCommand(payload = {}) {
    const cmd = String(payload?.cmd || "").toLowerCase();
    const now = performance.now();
    lastActivityAt = now;
    lastKeyTapAt = now;
    forceSleepUntil = 0;
    sleepAmount = 0;

    if (cmd === "start") {
      exitAutoPeekIfNeeded();
      const ok = gameCtrl.start(String(payload.game || ""), { flavor: payload.flavor });
      if (ok) ensureRunning();
      return gameCtrl.getSnapshot();
    }
    if (cmd === "stop") {
      gameCtrl.stop();
      return gameCtrl.getSnapshot();
    }
    if (cmd === "set_flavor") {
      gameCtrl.setTreatFlavor(String(payload.flavor || "tuna"));
      return gameCtrl.getSnapshot();
    }
    if (cmd === "feed_snack") {
      const res = gameCtrl.feedQuickSnack();
      if (res.ok) {
        exitAutoPeekIfNeeded();
        triggerHappyBurst(0.95);
      }
      return { ...gameCtrl.getSnapshot(), snackResult: res };
    }
    if (cmd === "toggle_crown") {
      gameCtrl.toggleCrown();
      return gameCtrl.getSnapshot();
    }
    return gameCtrl.getSnapshot();
  }

  function nudgeAttention() {
    earTwitchL = Math.max(earTwitchL, 0.92);
    earTwitchR = Math.max(earTwitchR, 0.85);
    lastActivityAt = performance.now();
  }

  function replaceGameProgress(raw) {
    return gameCtrl.replaceProgress(raw);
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

  function setRuntimeOptions(opts = {}) {
    if (typeof opts.showKeyBubbles === "boolean") {
      showKeyBubbles = opts.showKeyBubbles;
      if (!showKeyBubbles) {
        bubbles.length = 0;
        mouseBadges.length = 0;
      }
    }
    if (typeof opts.showDesk === "boolean") {
      showDesk = baseShowDesk && opts.showDesk;
    }
    if (typeof opts.dockEdge === "string") {
      dockEdge = opts.dockEdge === "left" ? "left" : "right";
      if (manualPeekEdge === "none" && peekPreviewEdge === "none" && !autoPeekActive) {
        peekVisualEdge = dockEdge;
      }
    }
    if (typeof opts.autoPeekSecs === "number" && Number.isFinite(opts.autoPeekSecs)) {
      autoPeekSecs = Math.max(0, Math.min(600, Math.round(opts.autoPeekSecs)));
      if (autoPeekSecs === 0) {
        exitAutoPeekIfNeeded();
      }
    }
    if (typeof opts.manualPeekEdge === "string") {
      const nextManual =
        opts.manualPeekEdge === "left" || opts.manualPeekEdge === "right"
          ? opts.manualPeekEdge
          : "none";
      if (nextManual !== manualPeekEdge) {
        manualPeekEdge = nextManual;
        peekPreviewEdge = "none";
        if (nextManual !== "none") {
          peekVisualEdge = nextManual;
          autoPeekActive = false;
          sleepAmount = 0;
          bubbles.length = 0;
          mouseBadges.length = 0;
          earTwitchL = Math.max(earTwitchL, 0.85);
          earTwitchR = Math.max(earTwitchR, 0.85);
        } else {
          lastKeyTapAt = performance.now();
          exitAutoPeekIfNeeded();
        }
      }
    }
    syncVisualPeekEdge();
  }

  function triggerEmote(emote) {
    const now = performance.now();
    if (emote === "sleep") {
      forceSleepUntil = now + 45000;
      petEnergy = 0;
      sleepAmount = Math.max(sleepAmount, 0.55);
      lastZzzAt = 0;
    } else if (emote === "wake") {
      forceSleepUntil = 0;
      lastActivityAt = now;
      lastKeyTapAt = now;
      exitAutoPeekIfNeeded();
      sleepAmount = 0;
      earTwitchL = 0.9;
      earTwitchR = 0.9;
    } else {
      forceSleepUntil = 0;
      lastKeyTapAt = now;
      exitAutoPeekIfNeeded();
      triggerHappyBurst(0.95);
    }
  }

  function spawnKeyBubble(slotIdx, now, overrideLabel = null) {
    if (!showKeyBubbles) return;
    const key = KEYBOARD_65_KEYS[slotIdx];
    if (!key) return;
    const pt = showDesk
      ? getKeyStageCenter(slotIdx)
      : { x: STAGE_W * 0.5 + (Math.random() - 0.5) * 140, y: STAGE_H * 0.68 };
    const hasOverride = typeof overrideLabel === "string";
    const isSpace = hasOverride ? overrideLabel === "" && key.id === "space" : key.id === "space";
    const label = isSpace
      ? ""
      : hasOverride
        ? overrideLabel
        : key.id === "enter"
          ? "Enter"
          : key.id === "bksp"
            ? "Bksp"
            : key.label;
    bubbles.push({
      x: Math.max(36, Math.min(STAGE_W - 36, pt.x + (Math.random() - 0.5) * 16)),
      y: pt.y - 14,
      vx: (Math.random() - 0.5) * 26,
      vy: -68 - Math.random() * 24,
      rot: (Math.random() - 0.5) * 0.16,
      label,
      isSpace,
      createdAt: now,
      lifetime: 860,
    });
    if (bubbles.length > 8) {
      bubbles.shift();
    }
  }

  function spawnMouseBadge(label, color, now) {
    if (!showKeyBubbles) return;
    const bx = showDesk ? MOUSE_BASE_X + mouseOx : 84;
    const by = showDesk ? MOUSE_BASE_Y + mouseOy - 28 : STAGE_H * 0.66;
    mouseBadges.push({
      x: Math.max(26, Math.min(STAGE_W - 26, bx)),
      y: by,
      label,
      color,
      createdAt: now,
      lifetime: 760,
    });
    if (mouseBadges.length > 4) {
      mouseBadges.shift();
    }
  }

  function drawKeyBubbles(now) {
    if (!showKeyBubbles || bubbles.length === 0) return;
    for (const b of bubbles) {
      const age = now - b.createdAt;
      const t = Math.min(1, age / b.lifetime);
      let scale = 1;
      if (t < 0.11) {
        scale = 0.62 + Math.sin((t / 0.11) * Math.PI * 0.65) * 0.44;
      } else if (t > 0.76) {
        scale = 1 - ((t - 0.76) / 0.24) * 0.1;
      }
      const alpha = t < 0.72 ? 1 : Math.max(0, 1 - (t - 0.72) / 0.28);

      ctx.save();
      ctx.globalAlpha = alpha;
      ctx.translate(b.x, b.y);
      ctx.rotate(b.rot);
      ctx.scale(scale, scale);

      ctx.font = '700 12px "Segoe UI", system-ui, sans-serif';
      const textW = ctx.measureText(b.label).width;
      const boxW = b.isSpace ? 42 : Math.max(24, textW + 13);
      const boxH = 24;
      const bx = -boxW * 0.5;
      const by = -boxH * 0.5;

      // 立体键帽底部投影与侧壁（参考 KuroCat 经典 3D 键帽气泡风格）
      ctx.fillStyle = "rgba(18, 20, 26, 0.18)";
      roundRectPath(ctx, bx, by + 3.4, boxW, boxH, 5.5);
      ctx.fill();

      ctx.fillStyle = "#c8cac6";
      roundRectPath(ctx, bx, by + 2.2, boxW, boxH, 5.5);
      ctx.fill();

      ctx.fillStyle = "#ffffff";
      ctx.strokeStyle = "rgba(38, 40, 46, 0.42)";
      ctx.lineWidth = 1.05;
      roundRectPath(ctx, bx, by, boxW, boxH - 1.3, 5.5);
      ctx.fill();
      ctx.stroke();

      if (b.isSpace) {
        ctx.strokeStyle = "#222429";
        ctx.lineWidth = 1.55;
        ctx.lineCap = "round";
        ctx.lineJoin = "round";
        ctx.beginPath();
        ctx.moveTo(-9, -1);
        ctx.lineTo(-9, 2.0);
        ctx.lineTo(9, 2.0);
        ctx.lineTo(9, -1);
        ctx.stroke();
      } else {
        ctx.fillStyle = "#1e2025";
        ctx.textAlign = "center";
        ctx.textBaseline = "middle";
        ctx.fillText(b.label, 0, -0.5);
      }
      ctx.restore();
    }
  }

  function drawMouseBadges(now) {
    if (!showKeyBubbles || mouseBadges.length === 0) return;
    for (let i = 0; i < mouseBadges.length; i++) {
      const b = mouseBadges[i];
      const t = Math.min(1, (now - b.createdAt) / b.lifetime);
      let scale = 1;
      if (t < 0.14) {
        scale = 0.65 + Math.sin((t / 0.14) * Math.PI * 0.65) * 0.42;
      } else if (t > 0.72) {
        scale = 1 - ((t - 0.72) / 0.28) * 0.12;
      }
      const alpha = t < 0.68 ? 1 : Math.max(0, 1 - (t - 0.68) / 0.32);
      const liftY = t * 18 + (mouseBadges.length - 1 - i) * 19;

      ctx.save();
      ctx.globalAlpha = alpha;
      ctx.translate(b.x, b.y - liftY);
      ctx.scale(scale, scale);

      const boxW = 34;
      const boxH = 19;
      const bx = -boxW * 0.5;
      const by = -boxH * 0.5;

      ctx.fillStyle = "#22242a";
      roundRectPath(ctx, bx, by + 1.6, boxW, boxH, 5);
      ctx.fill();

      ctx.fillStyle = b.color;
      ctx.strokeStyle = "rgba(20, 22, 28, 0.45)";
      ctx.lineWidth = 1.0;
      roundRectPath(ctx, bx, by, boxW, boxH - 1.0, 5);
      ctx.fill();
      ctx.stroke();

      ctx.font = '800 9.5px "Segoe UI", system-ui, sans-serif';
      ctx.fillStyle = b.label === "RMB" || b.label === "MB4" || b.label === "MB5" ? "#ffffff" : "#14161a";
      ctx.textAlign = "center";
      ctx.textBaseline = "middle";
      ctx.fillText(b.label, 0, -0.3);
      ctx.restore();
    }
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

    if (Number.isFinite(pulse.mouse_nx) && Number.isFinite(pulse.mouse_ny)) {
      mouseTargetOx = (pulse.mouse_nx - 0.5) * 26;
      mouseTargetOy = (pulse.mouse_ny - 0.5) * 18;
    }

    const prevL = mouseLeftDown;
    const prevR = mouseRightDown;
    const prevM = mouseMiddleDown;
    mouseLeftDown = Boolean(pulse.mouse_left);
    mouseRightDown = Boolean(pulse.mouse_right);
    mouseMiddleDown = Boolean(pulse.mouse_middle);

    const accent = getAccentColor();
    const canSpawnMouseBadge = peekAmount < 0.35 && manualPeekEdge === "none";
    const mouseTaps = Array.isArray(pulse.mouse_taps) ? pulse.mouse_taps : null;
    if (mouseTaps && mouseTaps.length > 0) {
      for (const btn of mouseTaps) {
        if (btn === "LMB") {
          if (canSpawnMouseBadge) spawnMouseBadge("LMB", accent, now);
          mouseLeftPress = Math.max(mouseLeftPress, 0.95);
        } else if (btn === "RMB") {
          if (canSpawnMouseBadge) spawnMouseBadge("RMB", "#fb7185", now);
          mouseRightPress = Math.max(mouseRightPress, 0.95);
        } else if (btn === "MMB") {
          if (canSpawnMouseBadge) spawnMouseBadge("MMB", "#fbbf24", now);
          mouseMiddlePress = Math.max(mouseMiddlePress, 0.95);
        } else if (btn === "MB4") {
          if (canSpawnMouseBadge) spawnMouseBadge("MB4", "#60a5fa", now);
        } else if (btn === "MB5") {
          if (canSpawnMouseBadge) spawnMouseBadge("MB5", "#a78bfa", now);
        }
      }
    } else if (canSpawnMouseBadge) {
      if (mouseLeftDown && !prevL) spawnMouseBadge("LMB", accent, now);
      if (mouseRightDown && !prevR) spawnMouseBadge("RMB", "#fb7185", now);
      if (mouseMiddleDown && !prevM) spawnMouseBadge("MMB", "#fbbf24", now);
    }

    const mouseActive = Boolean(
      pulse.mouse_moved ||
        pulse.mouse_tap ||
        pulse.mouse_down ||
        mouseLeftDown ||
        mouseRightDown ||
        mouseMiddleDown,
    );
    if (mouseActive) {
      forceSleepUntil = 0;
      lastMouseActiveAt = now;
      lastActivityAt = now;
    }

    // 同步当前按住的 65% 键盘键帽槽位
    keyHeld.fill(0);
    if (Array.isArray(pulse.active_slots)) {
      for (const s of pulse.active_slots) {
        if (s >= 0 && s < keyHeld.length) {
          keyHeld[s] = 1;
        }
      }
    }

    const tappedSlots = Array.isArray(pulse.tapped_slots) ? pulse.tapped_slots : [];
    const tappedLabels = Array.isArray(pulse.tapped_labels) ? pulse.tapped_labels : null;
    const hadKeyTap = tappedSlots.length > 0 || Boolean(pulse.left_tap || pulse.right_tap);
    if (hadKeyTap) {
      lastKeyTapAt = now;
      // 闲置自动缩边时，一旦重新打字立即弹回桌面敲键盘；若是用户手动拖入边框藏匿，仅轻抖耳朵不打扰
      if (autoPeekActive) {
        exitAutoPeekIfNeeded();
      } else if (manualPeekEdge !== "none") {
        earTwitchL = Math.max(earTwitchL, 0.52);
        earTwitchR = Math.max(earTwitchR, 0.52);
      }
    }
    if (peekAmount < 0.35 && manualPeekEdge === "none") {
      for (let i = 0; i < tappedSlots.length; i++) {
        const s = tappedSlots[i];
        const overrideLabel = tappedLabels && i < tappedLabels.length ? tappedLabels[i] : null;
        spawnKeyBubble(s, now, overrideLabel);
      }
    }
    if (hadKeyTap || pulse.mouse_tap) {
      forceSleepUntil = 0;
      lastActivityAt = now;
      lastTapAt = now;
    }

    if (hadKeyTap) {
      kbBounce = Math.min(1.0, kbBounce + 0.65);
    }

    if (showDesk && pawsMeta) {
      // 按键帽在画布上的实际左右屏幕坐标分配给屏幕左爪 / 屏幕右爪（面向猫咪视角，杜绝双爪交叉）
      let hitLeftPt = null;
      let hitRightPt = null;
      for (const s of tappedSlots) {
        if (!KEYBOARD_65_KEYS[s]) continue;
        keyPress[s] = 1.0;
        const pt = getKeyStageCenter(s);
        if (pt.x < CAT_CENTER_X) hitLeftPt = pt;
        else hitRightPt = pt;
      }

      if (hitLeftPt) {
        leftPaw.mode = "key";
        leftPaw.lastAt = now;
        leftPaw.impact = 1.0;
        leftPaw.tx = hitLeftPt.x;
        leftPaw.ty = hitLeftPt.y;
        if (Math.random() < 0.2) earTwitchL = Math.max(earTwitchL, 0.55);
      } else if (pulse.right_tap && tappedSlots.length === 0) {
        const pt = getKeyStageCenter(37); // 屏幕左侧区
        leftPaw.mode = "key";
        leftPaw.lastAt = now;
        leftPaw.impact = 1.0;
        leftPaw.tx = pt.x + (Math.random() - 0.5) * 26;
        leftPaw.ty = pt.y + (Math.random() - 0.5) * 12;
      }

      if (hitRightPt) {
        rightPaw.mode = "key";
        rightPaw.lastAt = now;
        rightPaw.impact = 1.0;
        rightPaw.tx = hitRightPt.x;
        rightPaw.ty = hitRightPt.y;
        if (Math.random() < 0.2) earTwitchR = Math.max(earTwitchR, 0.55);
      } else if (pulse.left_tap && tappedSlots.length === 0) {
        const pt = getKeyStageCenter(17); // 屏幕右侧区
        rightPaw.mode = "key";
        rightPaw.lastAt = now;
        rightPaw.impact = 1.0;
        rightPaw.tx = pt.x + (Math.random() - 0.5) * 26;
        rightPaw.ty = pt.y + (Math.random() - 0.5) * 12;
      }

      // 鼠标移动/点击时，若屏幕左爪刚没在敲键盘，则左爪自然搭上小白鼠并随鼠标滑动与按压
      const leftRecentlyTyped = leftPaw.mode === "key" && now - leftPaw.lastAt < 260;
      if (!leftRecentlyTyped && (mouseActive || (mouseLeftDown && !prevL) || (mouseRightDown && !prevR))) {
        leftPaw.mode = "mouse";
        leftPaw.lastAt = now;
        if (pulse.mouse_tap) {
          leftPaw.impact = 0.85;
        }
      }
    } else if (pawsMeta) {
      if (pulse.left_tap) {
        leftPaw.lastAt = now;
        leftPaw.impact = 1.0;
        leftPaw.tx = pawsMeta.leftShoulder.x - 54 + (Math.random() - 0.5) * 58;
        leftPaw.ty = pawsMeta.leftShoulder.y + 116 + (Math.random() - 0.5) * 26;
      }
      if (pulse.right_tap || pulse.mouse_tap) {
        rightPaw.lastAt = now;
        rightPaw.impact = 1.0;
        rightPaw.tx = pawsMeta.rightShoulder.x + 54 + (Math.random() - 0.5) * 58;
        rightPaw.ty = pawsMeta.rightShoulder.y + 116 + (Math.random() - 0.5) * 26;
      }
    }
  }

  function resizeCanvasIfNeeded() {
    if (!canvasEl || !ctx) return null;
    const rect = canvasEl.getBoundingClientRect();
    const cssW = Math.max(1, Math.round(rect.width));
    const cssH = Math.max(1, Math.round(rect.height));
    const dpr = Math.min(2.0, Math.max(1, window.devicePixelRatio || 1));
    const physW = Math.round(cssW * dpr);
    const physH = Math.round(cssH * dpr);
    if (canvasEl.width !== physW || canvasEl.height !== physH) {
      canvasEl.width = physW;
      canvasEl.height = physH;
    }
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    return { cssW, cssH };
  }

  function getAccentColor() {
    const raw = getComputedStyle(document.documentElement).getPropertyValue("--accent-color").trim();
    return raw || "#f497b6";
  }

  function drawSingleKeycap(targetCtx, key, press, accentTop) {
    const r = getKeyRectInKbLocal(key);
    const x = r.x;
    const y = r.y + press * 2.0;
    const w = r.w;
    const h = r.h;

    let topColor = "#f8f8f5";
    let sideColor = "#d0d2cc";
    if (press > 0.14) {
      topColor = accentTop;
      sideColor = "#b55d7c";
    } else if (key.accent === "orange") {
      topColor = "#f4a524";
      sideColor = "#c27a10";
    } else if (key.accent === "mod") {
      topColor = "#efefeb";
      sideColor = "#c7c9c3";
    }

    if (press > 0.01) {
      targetCtx.fillStyle = "#d4d6d1";
      targetCtx.fillRect(x - 0.4, r.y - 0.4, w + 0.8, h + 3.6);
    }

    targetCtx.fillStyle = sideColor;
    roundRectPath(targetCtx, x, y + 1.4, w, h, 1.8);
    targetCtx.fill();

    targetCtx.fillStyle = topColor;
    roundRectPath(targetCtx, x, y, w, h - 0.9, 1.8);
    targetCtx.fill();

    if (key.label) {
      const len = key.label.length;
      const fontSize = len >= 3 ? 5.3 : len === 2 ? 6.2 : 7.4;
      targetCtx.save();
      targetCtx.translate(x + w * 0.5, y + (h - 0.9) * 0.5);
      // 面向猫咪倒置键帽字符（与 KuroCat 经典视角一致）
      targetCtx.rotate(Math.PI);
      targetCtx.font = `700 ${fontSize}px "Segoe UI", system-ui, sans-serif`;
      targetCtx.fillStyle =
        press > 0.14 ? "#14161a" : key.accent === "orange" ? "#ffffff" : "#2c2f36";
      targetCtx.textAlign = "center";
      targetCtx.textBaseline = "middle";
      targetCtx.fillText(key.label, 0, 0);
      targetCtx.restore();
    }
  }

  function ensureKeyboardCache(scaleHint) {
    const topHalfW = (KB_WIDTH * deskWidthScale(-KB_HEIGHT * 0.5)) * 0.5;
    const botHalfW = (KB_WIDTH * deskWidthScale(KB_HEIGHT * 0.5)) * 0.5;
    const halfH = KB_HEIGHT * 0.5;
    const cacheScale = Math.min(2.5, Math.max(1.5, Math.ceil(scaleHint * 2) / 2));
    const padMargin = 16;
    const cacheLogW = Math.ceil(botHalfW * 2 + padMargin * 2);
    const cacheLogH = Math.ceil(KB_HEIGHT + padMargin * 2);
    const nextKey = `${cacheScale}|${cacheLogW}|${cacheLogH}`;

    if (!kbCacheCanvas || kbCacheKey !== nextKey) {
      if (!kbCacheCanvas) kbCacheCanvas = document.createElement("canvas");
      kbCacheCanvas.width = Math.round(cacheLogW * cacheScale);
      kbCacheCanvas.height = Math.round(cacheLogH * cacheScale);
      const cg = kbCacheCanvas.getContext("2d");
      if (cg) {
        cg.clearRect(0, 0, kbCacheCanvas.width, kbCacheCanvas.height);
        cg.save();
        cg.scale(cacheScale, cacheScale);
        cg.translate(cacheLogW * 0.5, cacheLogH * 0.5);

        // 立体底托阴影
        cg.save();
        cg.fillStyle = "rgba(18, 20, 26, 0.34)";
        trapezoidPath(cg, topHalfW, botHalfW, -halfH + 4.5, halfH + 7.2, 6.5);
        cg.fill();
        cg.restore();

        // 铝制机壳底边 + 主框
        cg.fillStyle = "#191a1e";
        trapezoidPath(cg, topHalfW, botHalfW, -halfH + 2.8, halfH + 4.8, 6.5);
        cg.fill();

        cg.fillStyle = "#24262c";
        cg.strokeStyle = "#3a3d46";
        cg.lineWidth = 1.2;
        trapezoidPath(cg, topHalfW, botHalfW, -halfH, halfH, 6.5);
        cg.fill();
        cg.stroke();

        // 浅灰定位内衬板
        cg.fillStyle = "#d4d6d1";
        trapezoidPath(cg, topHalfW - 5, botHalfW - 5, -halfH + 4, halfH - 4, 3.5);
        cg.fill();

        for (const key of KEYBOARD_65_KEYS) {
          drawSingleKeycap(cg, key, 0, "#f497b6");
        }
        cg.restore();
        kbCacheKey = nextKey;
      }
    }
    return { cacheLogW, cacheLogH };
  }

  function drawKeyboard(scaleHint, accentColor) {
    const { cacheLogW, cacheLogH } = ensureKeyboardCache(scaleHint);
    ctx.save();
    ctx.translate(KB_CENTER_X, KB_CENTER_Y + kbBounce * 1.4);
    ctx.rotate(KB_TILT_RAD);

    if (kbCacheCanvas) {
      ctx.drawImage(kbCacheCanvas, -cacheLogW * 0.5, -cacheLogH * 0.5, cacheLogW, cacheLogH);
    }
    for (let i = 0; i < KEYBOARD_65_KEYS.length; i++) {
      if (keyPress[i] > 0.02) {
        drawSingleKeycap(ctx, KEYBOARD_65_KEYS[i], keyPress[i], accentColor);
      }
    }
    ctx.restore();
  }

  function drawMiniMouse(accentColor) {
    const mx = MOUSE_BASE_X + mouseOx;
    const my = MOUSE_BASE_Y + mouseOy;
    const rx = 18.5;
    const ry = 23.0;
    const lPress = mouseLeftPress;
    const rPress = mouseRightPress;
    const mPress = mouseMiddlePress;

    ctx.save();
    ctx.translate(mx, my);
    ctx.rotate(-0.06);

    // 底部柔和 3D 底座阴影
    ctx.fillStyle = "rgba(20, 22, 28, 0.24)";
    ctx.beginPath();
    ctx.ellipse(0, 4.4, rx, ry, 0, 0, Math.PI * 2);
    ctx.fill();

    ctx.fillStyle = "#c8cac4";
    ctx.beginPath();
    ctx.ellipse(0, 1.8, rx, ry, 0, 0, Math.PI * 2);
    ctx.fill();

    const palmGrad = ctx.createLinearGradient(0, -ry, 0, 2);
    palmGrad.addColorStop(0.0, "#ecece7");
    palmGrad.addColorStop(1.0, "#f5f5f1");
    ctx.fillStyle = palmGrad;
    ctx.beginPath();
    ctx.ellipse(0, 0, rx, ry, 0, 0, Math.PI * 2);
    ctx.fill();

    // 裁剪内部绘左右独立按键板（面向猫咪：掌托在上方靠近猫，L=+X 内侧，R=-X 外侧）
    ctx.save();
    ctx.beginPath();
    ctx.ellipse(0, 0, rx - 0.5, ry - 0.5, 0, 0, Math.PI * 2);
    ctx.clip();

    // 左键板 (+X)
    ctx.beginPath();
    ctx.moveTo(0, 0.5);
    ctx.quadraticCurveTo(rx * 0.52, 0.4, rx + 2, -0.8);
    ctx.lineTo(rx + 2, ry + 2);
    ctx.lineTo(0, ry + 2);
    ctx.closePath();
    ctx.fillStyle = lPress > 0.08 ? accentColor : "#fafaf7";
    ctx.fill();

    // 右键板 (-X)
    ctx.beginPath();
    ctx.moveTo(-rx - 2, -0.8);
    ctx.quadraticCurveTo(-rx * 0.52, 0.4, 0, 0.5);
    ctx.lineTo(0, ry + 2);
    ctx.lineTo(-rx - 2, ry + 2);
    ctx.closePath();
    ctx.fillStyle = rPress > 0.08 ? "#fb7185" : "#fafaf7";
    ctx.fill();

    // 掌托接缝与左右分界线
    ctx.strokeStyle = "rgba(42, 45, 52, 0.56)";
    ctx.lineWidth = 1.25;
    ctx.beginPath();
    ctx.moveTo(-rx - 2, -0.8);
    ctx.quadraticCurveTo(0, 1.8, rx + 2, -0.8);
    ctx.stroke();

    ctx.strokeStyle = "rgba(42, 45, 52, 0.66)";
    ctx.lineWidth = 1.3;
    ctx.beginPath();
    ctx.moveTo(0, 0.6);
    ctx.lineTo(0, ry + 1);
    ctx.stroke();

    // 滚轮槽与中键滚轮
    ctx.fillStyle = "#2d2f36";
    roundRectPath(ctx, -2.5, 4.2, 5.0, 9.4, 2.5);
    ctx.fill();

    ctx.fillStyle = mPress > 0.12 ? "#fbbf24" : "#6b6f78";
    roundRectPath(ctx, -1.7, 5.0 + mPress * 0.8, 3.4, 7.6, 1.7);
    ctx.fill();

    ctx.font = '800 7.4px "Segoe UI", system-ui, sans-serif';
    ctx.textAlign = "center";
    ctx.textBaseline = "middle";
    ctx.fillStyle = lPress > 0.12 ? "#14161a" : "rgba(72, 76, 86, 0.56)";
    ctx.fillText("L", 7.4, 14.0 + lPress * 0.9);
    ctx.fillStyle = rPress > 0.12 ? "#ffffff" : "rgba(72, 76, 86, 0.56)";
    ctx.fillText("R", -7.4, 14.0 + rPress * 0.9);

    ctx.restore();

    ctx.strokeStyle = "#2b2d34";
    ctx.lineWidth = 1.5;
    ctx.beginPath();
    ctx.ellipse(0, 0, rx, ry, 0, 0, Math.PI * 2);
    ctx.stroke();

    ctx.restore();
  }

  function drawRigDynamicPaw(tx, ty, shoulder, impact, activeAlpha, isLeft, breath) {
    if (activeAlpha <= 0.02 || !pawsMeta) return;
    const sx = shoulder.x;
    const sy = shoulder.y - breath * 1.1;
    const dx = tx - sx;
    const dy = ty - sy;
    const dist = Math.hypot(dx, dy);
    if (dist < 10) return;

    const ang = Math.atan2(dy, dx);
    const bend = Math.min(36, dist * 0.14) * (isLeft ? -1 : 1);
    const nx = -Math.sin(ang);
    const ny = Math.cos(ang);
    const mx = (sx + tx) * 0.5 + nx * bend * 0.55;
    const my = (sy + ty) * 0.5 + ny * bend * 0.55;

    const rStart = 31;
    const rMid = 27;
    const rEnd = 33 * (1 + impact * 0.13);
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

  // KuroCat 风格扒边框双小爪：侧身躲在左/右屏幕边框时，两只带肉垫的小猫爪牢牢扒住屏幕垂直边缘
  function drawEdgePeekPaws(edgeX, midY, isLeft, peekP, breath) {
    const alpha = Math.max(0, Math.min(1, (peekP - 0.25) / 0.55));
    if (alpha <= 0.01) return;
    const fill = pawsMeta?.fill || "#fdf6ee";
    const outline = pawsMeta?.outline || "#543f46";
    const padColor = pawsMeta?.pad || "#f9b2c4";
    const dir = isLeft ? 1 : -1;
    const offsets = [-54, 46];

    ctx.save();
    ctx.globalAlpha = alpha;
    for (let i = 0; i < offsets.length; i++) {
      const py = midY + offsets[i] + (i === 0 ? -breath * 1.6 : breath * 1.6);
      const px = edgeX + dir * (13 + peekHover * 5);
      ctx.save();
      ctx.translate(px, py);
      ctx.rotate(dir * (i === 0 ? -0.14 : 0.14));

      // 柔软肉球爪轮廓
      ctx.fillStyle = fill;
      ctx.strokeStyle = outline;
      ctx.lineWidth = 2.6;
      ctx.beginPath();
      ctx.ellipse(0, 0, 16, 11.5, 0, 0, Math.PI * 2);
      ctx.fill();
      ctx.stroke();

      // 粉嫩小肉垫
      ctx.fillStyle = padColor;
      ctx.beginPath();
      ctx.ellipse(dir * 3.5, 0.5, 5.2, 4.2, 0, 0, Math.PI * 2);
      ctx.fill();

      // 小爪趾缝
      ctx.strokeStyle = outline;
      ctx.lineWidth = 1.8;
      ctx.lineCap = "round";
      ctx.beginPath();
      ctx.moveTo(dir * 10, -4.2);
      ctx.lineTo(dir * 14.5, -5.2);
      ctx.moveTo(dir * 10, 4.2);
      ctx.lineTo(dir * 14.5, 5.2);
      ctx.stroke();
      ctx.restore();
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

  function texReady(src) {
    return Boolean(src && ((src.naturalWidth > 0) || (src.width > 0 && src.height > 0)));
  }

  function drawRotated(img, x, y, w, h, px, py, angle, sx = 1, sy = 1, ox = 0, oy = 0) {
    if (!texReady(img)) return;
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

    const gameActive = gameCtrl.isActive();

    // 闲置不打字自动缩进边框检测（参考 KuroCat；互动小游戏期间或主动摸头时暂缓）
    const activePettingHoldMs = Math.min(2500, Math.max(400, autoPeekSecs * 800));
    const activelyInteractingWithPet = isHovering && now - lastPetMoveAt < activePettingHoldMs;
    if (
      !gameActive &&
      autoPeekSecs > 0 &&
      manualPeekEdge === "none" &&
      peekPreviewEdge === "none" &&
      !isDragging &&
      !activelyInteractingWithPet &&
      !autoPeekActive &&
      now - lastKeyTapAt >= autoPeekSecs * 1000
    ) {
      autoPeekActive = true;
      peekVisualEdge = dockEdge;
      bubbles.length = 0;
      mouseBadges.length = 0;
      syncVisualPeekEdge();
      if (typeof onAutoPeekChange === "function") {
        Promise.resolve(onAutoPeekChange(true))
          .then((resolvedEdge) => {
            if (autoPeekActive && (resolvedEdge === "left" || resolvedEdge === "right")) {
              peekVisualEdge = resolvedEdge;
              syncVisualPeekEdge();
            }
          })
          .catch(() => {});
      }
    }

    syncVisualPeekEdge();

    const wantPeek = !gameActive && (peekPreviewEdge !== "none" || manualPeekEdge !== "none" || autoPeekActive) ? 1 : 0;
    const peekAnimating = Math.abs(wantPeek - peekAmount) > 0.004 || Math.abs((isHovering && wantPeek ? 1 : 0) - peekHover) > 0.01;

    // 自适应帧率节流：活跃互动与小游戏满 60 FPS，静置呼吸降为 24 FPS，打盹态降为 12 FPS
    const isInteractive =
      gameActive ||
      isHovering ||
      isDragging ||
      peekAnimating ||
      now - lastActivityAt < 2400 ||
      bubbles.length > 0 ||
      mouseBadges.length > 0 ||
      hearts.length > 0 ||
      leftPaw.active > 0.03 ||
      rightPaw.active > 0.03 ||
      petEnergy > 0.05 ||
      kbBounce > 0.02 ||
      isBlinking;
    if (!isInteractive) {
      const minIntervalMs = sleepAmount > 0.85 ? 83 : 42;
      if (now - lastDrawMs < minIntervalMs) {
        rafId = requestAnimationFrame(tick);
        return;
      }
    }
    lastDrawMs = now;

    const dt = Math.min(0.08, Math.max(0.001, (now - lastFrameMs) / 1000));
    lastFrameMs = now;
    elapsed += dt;

    const gameFrame = gameCtrl.update(dt, now, rigGameHooks);
    if (gameFrame?.gazeOverride) {
      targetLookX = gameFrame.gazeOverride.lookX;
      targetLookY = gameFrame.gazeOverride.lookY;
      targetHeadTilt = gameFrame.gazeOverride.headTilt;
    }

    peekAmount += (wantPeek - peekAmount) * Math.min(1, dt * (wantPeek ? 7.5 : 10.5));
    const targetPeekHover = wantPeek > 0 && isHovering && !isDragging ? 1 : 0;
    peekHover += (targetPeekHover - peekHover) * Math.min(1, dt * 11.0);

    // 1. 视线、歪头、摸头与打盹平滑插值
    const idleSecs = (now - lastActivityAt) / 1000;
    const forcedSleep = forceSleepUntil > now;
    const targetSleep =
      gameActive || wantPeek > 0 ? 0 : forcedSleep || (!isHovering && !isDragging && idleSecs > 75) ? 1 : 0;
    sleepAmount += (targetSleep - sleepAmount) * Math.min(1, dt * (targetSleep > 0 ? (forcedSleep ? 3.2 : 0.8) : 6.0));

    if (!isHovering) {
      petEnergy = Math.max(0, petEnergy - dt * 0.58);
      targetHeadTilt *= Math.pow(0.08, dt);
    } else {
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

    // 2. 自然眨眼与猫耳微抖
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

    if (now >= nextEarTwitchAt && sleepAmount < 0.4) {
      if (Math.random() > 0.5) earTwitchL = 0.85;
      else earTwitchR = 0.85;
      nextEarTwitchAt = now + 3800 + Math.random() * 5400;
    }
    earTwitchL = Math.max(0, earTwitchL - dt * 3.2);
    earTwitchR = Math.max(0, earTwitchR - dt * 3.2);

    // 3. 键盘键帽按压回弹 + 鼠标平滑滑动与按键反馈
    kbBounce = Math.max(0, kbBounce - dt * 6.5);
    for (let i = 0; i < keyPress.length; i++) {
      if (keyHeld[i]) {
        keyPress[i] = Math.min(1.0, keyPress[i] + dt * 22);
      } else if (keyPress[i] > 0) {
        keyPress[i] = Math.max(0, keyPress[i] - dt * 9.5);
      }
    }
    mouseOx += (mouseTargetOx - mouseOx) * Math.min(1, dt * 12);
    mouseOy += (mouseTargetOy - mouseOy) * Math.min(1, dt * 12);
    mouseLeftPress += ((mouseLeftDown ? 1 : 0) - mouseLeftPress) * Math.min(1, dt * 22);
    mouseRightPress += ((mouseRightDown ? 1 : 0) - mouseRightPress) * Math.min(1, dt * 22);
    mouseMiddlePress += ((mouseMiddleDown ? 1 : 0) - mouseMiddlePress) * Math.min(1, dt * 22);

    // 4. 左右小猫爪目标更新（左爪实时追踪鼠标或屏幕左半区键，右爪追踪屏幕右半区键；长按保持落爪）
    let heldLeftKey = false;
    let heldRightKey = false;
    if (showDesk) {
      for (let i = 0; i < keyHeld.length; i++) {
        if (!keyHeld[i]) continue;
        const pt = getKeyStageCenter(i);
        if (pt.x < CAT_CENTER_X) heldLeftKey = true;
        else heldRightKey = true;
      }
    }
    if (showDesk && leftPaw.mode === "mouse") {
      leftPaw.tx = MOUSE_BASE_X + mouseOx + (mouseLeftDown ? 5.5 : mouseRightDown ? -5.5 : 1.5);
      leftPaw.ty = MOUSE_BASE_Y + mouseOy + 2 + (mouseLeftDown || mouseRightDown ? 3.5 : 0);
    }
    const leftHoldWindow = leftPaw.mode === "mouse" ? 1400 : 320;
    const wantLeftActive =
      showPaws &&
      !isDragging &&
      (now - leftPaw.lastAt < leftHoldWindow || mouseLeftDown || mouseRightDown || heldLeftKey)
        ? 1
        : 0;
    leftPaw.active += (wantLeftActive - leftPaw.active) * Math.min(1, dt * (wantLeftActive ? 22 : 8));
    leftPaw.impact = Math.max(0, leftPaw.impact - dt * 7.5);
    leftPaw.x += (leftPaw.tx - leftPaw.x) * Math.min(1, dt * 28);
    leftPaw.y += (leftPaw.ty - leftPaw.y) * Math.min(1, dt * 28);

    const wantRightActive =
      showPaws && !isDragging && (now - rightPaw.lastAt < 320 || heldRightKey) ? 1 : 0;
    rightPaw.active += (wantRightActive - rightPaw.active) * Math.min(1, dt * (wantRightActive ? 22 : 8));
    rightPaw.impact = Math.max(0, rightPaw.impact - dt * 7.5);
    rightPaw.x += (rightPaw.tx - rightPaw.x) * Math.min(1, dt * 28);
    rightPaw.y += (rightPaw.ty - rightPaw.y) * Math.min(1, dt * 28);

    // 5. 粒子更新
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
    for (let i = bubbles.length - 1; i >= 0; i--) {
      const b = bubbles[i];
      b.x += b.vx * dt;
      b.y += b.vy * dt;
      b.vy *= Math.pow(0.28, dt);
      if (now - b.createdAt >= b.lifetime) bubbles.splice(i, 1);
    }
    for (let i = mouseBadges.length - 1; i >= 0; i--) {
      if (now - mouseBadges[i].createdAt >= mouseBadges[i].lifetime) mouseBadges.splice(i, 1);
    }

    // 6. 开始渲染到纯透明 Canvas
    const dims = resizeCanvasIfNeeded();
    if (!dims) {
      rafId = requestAnimationFrame(tick);
      return;
    }
    const { cssW, cssH } = dims;
    lastStageCssW = cssW;
    lastStageCssH = cssH;
    // 防御极端瞬态窗口变形（如展开/收回切换中），跳过脏尺寸帧避免画面突然拉大再缩小
    if (cssW < 24 || cssH < 24 || cssH / cssW > 1.55) {
      rafId = requestAnimationFrame(tick);
      return;
    }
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

    const peekP = Math.max(0, Math.min(1, peekAmount));
    let k;
    let targetW;
    let targetH;
    let centerX;
    let baseY;
    let stageLeftEdge = 0;
    let stageRightEdge = cssW;
    let stageMidY = cssH * 0.5;

    const useStageSpace = showDesk || gameActive;
    if (useStageSpace) {
      // 完整 KuroCat 420x408 舞台视口：先绘桌面键鼠或小游戏背景（鱼塘/洞口），再叠放 15 层骨骼猫
      const uniformScale = Math.min((cssW * 0.94) / STAGE_W, (cssH * 0.94) / STAGE_H);
      const offsetX = (cssW - STAGE_W * uniformScale) * 0.5;
      const offsetY = (cssH - STAGE_H * uniformScale) * 0.5;
      ctx.translate(offsetX, offsetY);
      ctx.scale(uniformScale, uniformScale);

      const safeS = Math.max(0.001, uniformScale);
      stageLeftEdge = -offsetX / safeS;
      stageRightEdge = (cssW - offsetX) / safeS;
      stageMidY = (cssH * 0.5 - offsetY) / safeS;

      const accent = getAccentColor();
      // Layer 1：桌面小白鼠与 65% 立体机械键盘（小游戏接管桌面或缩进边框时自动隐藏）
      if (showDesk && !gameFrame?.hideDesk && peekP < 0.72) {
        ctx.save();
        const dragAlpha = isDragging ? 0.25 : 1;
        const peekAlpha = Math.max(0, 1 - peekP * 1.45);
        ctx.globalAlpha = dragAlpha * peekAlpha;
        if (peekP > 0.01) {
          ctx.translate(0, peekP * 58);
        }
        drawMiniMouse(accent);
        drawKeyboard(uniformScale * (window.devicePixelRatio || 1), accent);
        ctx.restore();
      }
      if (gameActive) {
        gameCtrl.drawBackLayer(ctx);
      }

      k = CAT_HEIGHT / bounds.h;
      targetW = bounds.w * k;
      targetH = CAT_HEIGHT;
      centerX = CAT_CENTER_X;
      baseY = CAT_BASE_Y;
    } else {
      const padRatio = 0.84;
      k = Math.min((cssW * padRatio) / bounds.w, (cssH * padRatio) / bounds.h);
      targetW = bounds.w * k;
      targetH = bounds.h * k;
      centerX = cssW * 0.5;
      baseY = cssH * 0.5 + targetH * 0.48;
      stageLeftEdge = 0;
      stageRightEdge = cssW;
      stageMidY = cssH * 0.5;
    }

    // 舞台坐标 -> rig 1024 坐标转换，使小猫爪精确落到对应按键、小白鼠或小游戏互动目标上方
    const toRigX = (sx) => (sx - centerX) / (k * squashX) + bounds.x + bounds.w * 0.5;
    const toRigY = (sy) => (sy - baseY) / (k * squashY) + bounds.y + bounds.h - bodyShiftY;
    const leftRigTx = useStageSpace ? toRigX(leftPaw.x) : leftPaw.x;
    const leftRigTy = useStageSpace ? toRigY(leftPaw.y) : leftPaw.y;
    const rightRigTx = useStageSpace ? toRigX(rightPaw.x) : rightPaw.x;
    const rightRigTy = useStageSpace ? toRigY(rightPaw.y) : rightPaw.y;
    const pawPeekFade = Math.max(0, 1 - peekP * 2.8);

    // Layer 2：15 层骨骼猫咪与从蝴蝶结下方伸出的小猫爪（贴边缩进时平滑旋转 66° 贴墙探头！）
    ctx.save();
    if (peekP > 0.004) {
      const pivotX = centerX;
      const pivotY = baseY - targetH * 0.64;
      const edgeInset = showDesk ? 58 : Math.min(cssW, cssH) * 0.16;
      const extraPop = peekHover * (showDesk ? 18 : 12);
      const isLeft = peekVisualEdge === "left";
      const goalTx = (isLeft ? stageLeftEdge + edgeInset + extraPop : stageRightEdge - edgeInset - extraPop) - pivotX;
      const goalTy = (stageMidY - 4) - pivotY;
      const goalRot = isLeft ? 1.15 : -1.15;
      ctx.translate(pivotX + goalTx * peekP, pivotY + goalTy * peekP);
      ctx.rotate(goalRot * peekP);
      ctx.translate(-pivotX, -pivotY);
    }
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
        if (idleAlpha > 0.02 && texReady(L.img)) {
          ctx.save();
          ctx.globalAlpha *= idleAlpha;
          ctx.drawImage(L.img, L.x, L.y - breath * 1.1, L.w, L.h);
          ctx.restore();
        }
      } else if (role === "arm_r") {
        const idleAlpha = 1 - rightPaw.active;
        if (idleAlpha > 0.02 && texReady(L.img)) {
          ctx.save();
          ctx.globalAlpha *= idleAlpha;
          ctx.drawImage(L.img, L.x, L.y - breath * 1.1, L.w, L.h);
          ctx.restore();
        }
      } else if (role === "bowtie") {
        if (!dynamicPawsDrawn && showPaws && pawsMeta && pawPeekFade > 0.02) {
          dynamicPawsDrawn = true;
          drawRigDynamicPaw(leftRigTx, leftRigTy, pawsMeta.leftShoulder, leftPaw.impact, leftPaw.active * pawPeekFade, true, breath);
          drawRigDynamicPaw(rightRigTx, rightRigTy, pawsMeta.rightShoulder, rightPaw.impact, rightPaw.active * pawPeekFade, false, breath);
        }
        const bowPop = 1 + hit * 0.045 + breath * 0.014;
        const bowY = -breath * 2.0 + hit * 3.0;
        drawRotated(L.img, L.x, L.y, L.w, L.h, L.pivotX, L.pivotY, typingTilt * 0.6, bowPop, bowPop, 0, bowY);
      } else if (role === "body") {
        if (texReady(L.img)) {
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
        if (texReady(L.img)) {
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
      } else if (texReady(L.img)) {
        const p = L.parallax;
        const dx = faceTurnX * p * 18;
        const dy = -breath * (L.headGroup ? 1.0 : 0.4) - hit * 2.6 * p;
        ctx.drawImage(L.img, L.x + dx, L.y + dy, L.w, L.h);
      }
      ctx.restore();
    }

    // 兜底：若某个骨骼皮肤没有 bowtie 图层，仍在身体之后补画动态猫爪
    if (!dynamicPawsDrawn && showPaws && pawsMeta && pawPeekFade > 0.02) {
      drawRigDynamicPaw(leftRigTx, leftRigTy, pawsMeta.leftShoulder, leftPaw.impact, leftPaw.active * pawPeekFade, true, breath);
      drawRigDynamicPaw(rightRigTx, rightRigTy, pawsMeta.rightShoulder, rightPaw.impact, rightPaw.active * pawPeekFade, false, breath);
    }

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

    // 若已解锁并开启佩戴，在头部坐标系内绘制跟随歪头/呼吸的迷你金色皇冠
    ctx.save();
    ctx.translate(hp.x + headShiftX, hp.y + headShiftY);
    ctx.rotate(headAngle);
    ctx.translate(-hp.x, -hp.y);
    gameCtrl.drawHeadCrown(ctx, hp);
    ctx.restore();

    for (const p of hearts) {
      drawHeartShape(p.x, p.y, p.size, p.color, Math.min(1, p.life * 1.4));
    }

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

    ctx.restore(); // end rig space

    // Layer 2.5：贴边藏匿时在屏幕垂直边框绘制扒住边缘的双小猫爪
    if (peekP > 0.25) {
      const isLeft = peekVisualEdge === "left";
      const edgeX = isLeft ? stageLeftEdge : stageRightEdge;
      drawEdgePeekPaws(edgeX, stageMidY, isLeft, peekP, breath);
    }

    // Layer 2.6：桌面互动小游戏前景道具层（猫条 / 激光点 / 鱼竿与收线条 / 冒出的小鱼与得分飘字）
    if (gameActive) {
      gameCtrl.drawFrontLayer(ctx);
    }

    // Layer 3：打字立体键帽气泡与鼠标点击角标（始终绘制在最上层，贴边藏匿或游玩小游戏时自动隐去）
    if (showKeyBubbles && !isDragging && !gameActive && peekP < 0.35 && (bubbles.length > 0 || mouseBadges.length > 0)) {
      if (!useStageSpace) {
        const uniformScale = Math.min((cssW * 0.94) / STAGE_W, (cssH * 0.94) / STAGE_H);
        const offsetX = (cssW - STAGE_W * uniformScale) * 0.5;
        const offsetY = (cssH - STAGE_H * uniformScale) * 0.5;
        ctx.save();
        ctx.translate(offsetX, offsetY);
        ctx.scale(uniformScale, uniformScale);
        drawKeyBubbles(now);
        drawMouseBadges(now);
        ctx.restore();
      } else {
        drawKeyBubbles(now);
        drawMouseBadges(now);
      }
    }

    ctx.restore(); // end viewport space
    hasDrawnFrame = true;
    rafId = requestAnimationFrame(tick);
  }

  return {
    loadRig,
    clearRig,
    hasRig,
    setVisible,
    setDragging,
    setPeekPreview,
    setRuntimeOptions,
    triggerEmote,
    onPointerHover,
    onPointerPet,
    hitTest,
    onInputPulse,
    triggerHappyBurst,
    nudgeAttention,
    replaceGameProgress,
    handleGameCommand,
    onGameClick,
    onGameKey,
    isGameActive: () => gameCtrl.isActive(),
    getGameSnapshot: () => gameCtrl.getSnapshot(),
    getStats: () => ({
      totalLayers: layers.length,
      loadedLayers: layers.filter((l) => l.ready && texReady(l.img)).length,
      isRunning: rafId !== null,
      hasDesk: showDesk,
      showKeyBubbles,
      bubbleCount: bubbles.length,
      bubbleLabels: bubbles.map((b) => (b.isSpace ? "Space" : b.label)),
      mouseBadgeCount: mouseBadges.length,
      mouseBadgeLabels: mouseBadges.map((b) => b.label),
      petEnergy,
      lastTapAt,
      leftPawActive: leftPaw.active,
      rightPawActive: rightPaw.active,
      peekAmount,
      peekEdge:
        peekPreviewEdge !== "none"
          ? peekPreviewEdge
          : manualPeekEdge !== "none"
            ? manualPeekEdge
            : autoPeekActive
              ? peekVisualEdge
              : "none",
      autoPeekActive,
      manualPeekEdge,
      autoPeekSecs,
      isHovering,
      hitTestTainted,
      activeGame: gameCtrl.getActiveGame(),
      gameSnapshot: gameCtrl.getSnapshot(),
    }),
  };
}
