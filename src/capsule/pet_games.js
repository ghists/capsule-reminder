// 桌宠桌面互动小游戏引擎（零外部图片/音频素材，纯 Canvas 2D 矢量绘制 + WebAudio 柔和合成音效）
// 包含 4 款可直接在桌宠画布畅玩的轻量互动小游戏：
// 1. 喂猫条（treat）：4 种口味猫条，鼠标凑近嘴边舔舔吃光涨亲密度
// 2. 逗猫激光点（laser）：红点带尾迹游走，小猫疯狂追视并出爪猛扑刷连击
// 3. 桌面小钓鱼（fishing）：小鱼塘抛竿、等咬钩、节奏收线条、钓图鉴与传说黄金皇冠
// 4. 接小鱼干（whack）：20 秒 3x2 泡泡海浪打鱼挑战，猫爪同步拍鱼刷高分

const STORAGE_KEY = "capsule_pet_games_v1";

export const TREAT_FLAVORS = {
  tuna: {
    id: "tuna",
    name: "金枪鱼",
    icon: "🐟",
    tubeMain: "#c94c57",
    tubeDark: "#8f2c36",
    stripe: "#e3be78",
    puree: "#e3ba98",
    pureeHi: "#f7e3d0",
  },
  chicken: {
    id: "chicken",
    name: "鲜鸡肉",
    icon: "🍗",
    tubeMain: "#cf883b",
    tubeDark: "#96581c",
    stripe: "#ecd298",
    puree: "#ecd4b0",
    pureeHi: "#fff5e1",
  },
  salmon: {
    id: "salmon",
    name: "三文鱼",
    icon: "🍣",
    tubeMain: "#d8776e",
    tubeDark: "#9c4840",
    stripe: "#e5c690",
    puree: "#ebbca0",
    pureeHi: "#fce8da",
  },
  lobster: {
    id: "lobster",
    name: "鲜龙虾",
    icon: "🦞",
    tubeMain: "#de3c2c",
    tubeDark: "#961e14",
    stripe: "#f5c84c",
    puree: "#f5be9a",
    pureeHi: "#ffecdb",
  },
};

export const AFFINITY_LEVELS = [
  { level: 1, min: 0, title: "初次见面" },
  { level: 2, min: 40, title: "熟络伙伴" },
  { level: 3, min: 110, title: "贴心小猫" },
  { level: 4, min: 220, title: "灵魂拍档" },
  { level: 5, min: 380, title: "满级挚爱" },
];

const FISH_LOOT_TABLE = [
  { id: "crucian", name: "小鲫鱼", icon: "🐟", snacks: 1, affinity: 6, color: "#60a5fa", rarity: "常见", weight: 52 },
  { id: "salmon", name: "肥美三文鱼", icon: "🍣", snacks: 2, affinity: 10, color: "#fb7185", rarity: "稀有", weight: 28 },
  { id: "lobster", name: "波士顿龙虾", icon: "🦞", snacks: 4, affinity: 16, color: "#f97316", rarity: "史诗", weight: 12 },
  { id: "crown", name: "黄金小鱼皇冠", icon: "👑", snacks: 8, affinity: 28, color: "#facc15", rarity: "传说", weight: 8 },
];

export const GAME_LABELS = {
  treat: "喂猫条",
  laser: "逗猫激光",
  fishing: "桌面钓鱼",
  whack: "接小鱼干",
};

const WHACK_HOLES = [
  { x: 112, y: 314 },
  { x: 210, y: 306 },
  { x: 308, y: 314 },
  { x: 124, y: 368 },
  { x: 210, y: 364 },
  { x: 296, y: 368 },
];

function defaultProgress() {
  return {
    affinity: 0,
    treatsFed: 0,
    fishSnacks: 3,
    laserBestCombo: 0,
    fishCaught: 0,
    fishDex: { crucian: 0, salmon: 0, lobster: 0, crown: 0 },
    whackBestScore: 0,
    crownUnlocked: false,
    wearCrown: false,
    lastFlavor: "tuna",
  };
}

let syncInvokeFn = null;
let diskSaveTimer = null;

export function normalizePetGameProgress(parsed) {
  const base = defaultProgress();
  if (!parsed || typeof parsed !== "object") return base;
  return {
    affinity: Math.max(0, Math.floor(Number(parsed.affinity) || 0)),
    treatsFed: Math.max(0, Math.floor(Number(parsed.treatsFed) || 0)),
    fishSnacks: Math.max(0, Math.floor(Number(parsed.fishSnacks) ?? 3)),
    laserBestCombo: Math.max(0, Math.floor(Number(parsed.laserBestCombo) || 0)),
    fishCaught: Math.max(0, Math.floor(Number(parsed.fishCaught) || 0)),
    fishDex: {
      crucian: Math.max(0, Math.floor(Number(parsed.fishDex?.crucian) || 0)),
      salmon: Math.max(0, Math.floor(Number(parsed.fishDex?.salmon) || 0)),
      lobster: Math.max(0, Math.floor(Number(parsed.fishDex?.lobster) || 0)),
      crown: Math.max(0, Math.floor(Number(parsed.fishDex?.crown) || 0)),
    },
    whackBestScore: Math.max(0, Math.floor(Number(parsed.whackBestScore) || 0)),
    crownUnlocked: Boolean(parsed.crownUnlocked),
    wearCrown: Boolean(parsed.wearCrown && parsed.crownUnlocked),
    lastFlavor: TREAT_FLAVORS[parsed.lastFlavor] ? parsed.lastFlavor : "tuna",
  };
}

function hasMeaningfulProgress(p) {
  return (
    p.affinity > 0 ||
    p.treatsFed > 0 ||
    p.fishCaught > 0 ||
    p.laserBestCombo > 0 ||
    p.whackBestScore > 0 ||
    p.crownUnlocked ||
    p.fishSnacks !== 3
  );
}

export function setPetGameProgressSyncInvoke(invokeFn) {
  syncInvokeFn = typeof invokeFn === "function" ? invokeFn : null;
}

export function loadPetGameProgress() {
  try {
    const raw = localStorage.getItem(STORAGE_KEY);
    if (!raw) return defaultProgress();
    return normalizePetGameProgress(JSON.parse(raw));
  } catch {
    return defaultProgress();
  }
}

export function savePetGameProgress(progress, { skipDiskSync = false } = {}) {
  const clean = normalizePetGameProgress(progress);
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(clean));
  } catch {
    // 忽略受限环境写入异常
  }
  if (!skipDiskSync && syncInvokeFn) {
    if (diskSaveTimer) clearTimeout(diskSaveTimer);
    diskSaveTimer = setTimeout(() => {
      diskSaveTimer = null;
      syncInvokeFn("save_pet_game_progress", { progress: clean }).catch(() => {});
    }, 180);
  }
}

// 启动时优先从后端 pet_progress.json 加载；若后端尚无存档但本地有旧 localStorage 进度，自动一次性迁移落盘
export async function hydratePetGameProgress(invokeFn) {
  if (typeof invokeFn === "function") {
    syncInvokeFn = invokeFn;
  }
  const localProg = loadPetGameProgress();
  if (!syncInvokeFn) return localProg;
  try {
    const diskRaw = await syncInvokeFn("get_pet_game_progress");
    if (diskRaw && typeof diskRaw === "object") {
      const normalized = normalizePetGameProgress(diskRaw);
      savePetGameProgress(normalized, { skipDiskSync: true });
      return normalized;
    }
    if (hasMeaningfulProgress(localProg)) {
      await syncInvokeFn("save_pet_game_progress", { progress: localProg }).catch(() => {});
    }
  } catch {
    // 后端未就绪时保留本地缓存
  }
  return localProg;
}

export function getAffinityInfo(affinity = 0) {
  const pts = Math.max(0, Math.floor(Number(affinity) || 0));
  let cur = AFFINITY_LEVELS[0];
  let next = AFFINITY_LEVELS[1] || null;
  for (let i = 0; i < AFFINITY_LEVELS.length; i++) {
    if (pts >= AFFINITY_LEVELS[i].min) {
      cur = AFFINITY_LEVELS[i];
      next = AFFINITY_LEVELS[i + 1] || null;
    }
  }
  const span = next ? Math.max(1, next.min - cur.min) : 1;
  const pct = next ? Math.min(100, Math.round(((pts - cur.min) / span) * 100)) : 100;
  return { level: cur.level, title: cur.title, points: pts, nextMin: next ? next.min : null, pct };
}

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

// 轻量 WebAudio 治愈音效（按需懒初始化，零音频资源文件）
function createMiniAudio() {
  let ctx = null;
  function getCtx() {
    if (ctx) {
      if (ctx.state === "suspended") ctx.resume().catch(() => {});
      return ctx;
    }
    const AC = window.AudioContext || window.webkitAudioContext;
    if (!AC) return null;
    try {
      ctx = new AC();
      return ctx;
    } catch {
      return null;
    }
  }

  function tone(freq1, freq2, dur = 0.12, vol = 0.055, type = "sine", delay = 0) {
    const ac = getCtx();
    if (!ac) return;
    try {
      const t0 = ac.currentTime + delay;
      const osc = ac.createOscillator();
      const gain = ac.createGain();
      osc.type = type;
      osc.frequency.setValueAtTime(freq1, t0);
      if (freq2 !== freq1) {
        osc.frequency.exponentialRampToValueAtTime(Math.max(40, freq2), t0 + dur);
      }
      gain.gain.setValueAtTime(0.0001, t0);
      gain.gain.linearRampToValueAtTime(vol, t0 + 0.014);
      gain.gain.exponentialRampToValueAtTime(0.0001, t0 + dur);
      osc.connect(gain);
      gain.connect(ac.destination);
      osc.start(t0);
      osc.stop(t0 + dur + 0.02);
    } catch {
      // 静默忽略音频限制
    }
  }

  return {
    lick() {
      tone(520, 690, 0.075, 0.035, "sine");
    },
    pounce() {
      tone(340, 620, 0.09, 0.045, "triangle");
    },
    catchHit() {
      tone(660, 990, 0.11, 0.055, "sine");
      tone(990, 1320, 0.12, 0.04, "sine", 0.06);
    },
    bite() {
      tone(780, 1180, 0.09, 0.055, "triangle");
      tone(1040, 1460, 0.11, 0.05, "triangle", 0.09);
    },
    miss() {
      tone(300, 180, 0.14, 0.045, "sawtooth");
    },
    celebrate() {
      tone(587, 587, 0.09, 0.05, "sine", 0);
      tone(784, 784, 0.09, 0.05, "sine", 0.08);
      tone(1046, 1174, 0.18, 0.06, "sine", 0.16);
    },
  };
}

export function createPetGameController({ onStateChange = null } = {}) {
  const sfx = createMiniAudio();
  let progress = loadPetGameProgress();
  let activeGame = null; // null | "treat" | "laser" | "fishing" | "whack"
  let ptrX = 210;
  let ptrY = 230;
  let ptrInside = false;

  // 通用漂浮得分/气泡粒子
  const popups = [];
  const sparks = [];

  // 1. 喂猫条状态
  const treat = {
    flavor: progress.lastFlavor || "tuna",
    amount: 1.0,
    licking: false,
    lickCooldown: 0,
    afterglowTimer: 0,
    sessionFed: 0,
  };

  // 2. 逗猫激光点状态
  const laser = {
    x: 210,
    y: 256,
    tx: 210,
    ty: 256,
    trail: [],
    combo: 0,
    pounceCooldown: 0.25,
    flashTimer: 0,
  };

  // 3. 桌面小钓鱼状态
  const fishing = {
    phase: "waiting", // "waiting" | "bite" | "reeling" | "result"
    phaseTimer: 1.9,
    bobberPhase: 0,
    cursor: 0.5,
    cursorDir: 1,
    cursorSpeed: 1.35,
    sweetStart: 0.36,
    sweetEnd: 0.64,
    lastCatch: null,
    lastSuccess: false,
    ripples: [],
  };

  // 4. 接小鱼干（20s 打地鼠挑战）状态
  const whack = {
    phase: "playing", // "playing" | "done"
    timeLeft: 20.0,
    score: 0,
    combo: 0,
    spawnTimer: 0.25,
    isNewRecord: false,
    earnedSnacks: 0,
    slots: WHACK_HOLES.map(() => ({ kind: null, pop: 0, ttl: 0, maxTtl: 1.15, hitFlash: 0 })),
  };

  function emitChange() {
    savePetGameProgress(progress);
    onStateChange?.(getSnapshot());
  }

  function addAffinity(delta) {
    if (delta <= 0) return;
    const prevLv = getAffinityInfo(progress.affinity).level;
    progress.affinity += delta;
    const nextInfo = getAffinityInfo(progress.affinity);
    if (nextInfo.level >= 4 && !progress.crownUnlocked) {
      progress.crownUnlocked = true;
      progress.wearCrown = true;
      pushPopup(210, 128, "👑 解锁迷你皇冠!", "#facc15");
    } else if (nextInfo.level > prevLv) {
      pushPopup(210, 128, `✨ 升至 Lv.${nextInfo.level} ${nextInfo.title}`, "#f9a8d4");
    }
  }

  function pushPopup(x, y, text, color = "#ffffff") {
    if (popups.length >= 10) popups.shift();
    popups.push({ x, y, text, color, life: 1.0, vy: -42 });
  }

  function spawnSparks(x, y, color = "#fde047", count = 8) {
    for (let i = 0; i < count; i++) {
      if (sparks.length >= 36) sparks.shift();
      const ang = (Math.PI * 2 * i) / count + Math.random() * 0.4;
      const spd = 45 + Math.random() * 75;
      sparks.push({
        x,
        y,
        vx: Math.cos(ang) * spd,
        vy: Math.sin(ang) * spd - 20,
        size: 3 + Math.random() * 3,
        color,
        life: 0.75 + Math.random() * 0.25,
      });
    }
  }

  function rollFishLoot() {
    const totalW = FISH_LOOT_TABLE.reduce((acc, it) => acc + it.weight, 0);
    let r = Math.random() * totalW;
    for (const item of FISH_LOOT_TABLE) {
      r -= item.weight;
      if (r <= 0) return item;
    }
    return FISH_LOOT_TABLE[0];
  }

  function resetFishingCast() {
    fishing.phase = "waiting";
    fishing.phaseTimer = 1.3 + Math.random() * 1.8;
    fishing.cursor = 0.15 + Math.random() * 0.7;
    fishing.cursorDir = Math.random() > 0.5 ? 1 : -1;
    fishing.cursorSpeed = 1.28 + Math.random() * 0.42;
    const width = 0.24 + Math.random() * 0.08;
    fishing.sweetStart = 0.22 + Math.random() * (0.56 - width);
    fishing.sweetEnd = fishing.sweetStart + width;
    fishing.lastCatch = null;
  }

  function resetWhackRound() {
    whack.phase = "playing";
    whack.timeLeft = 20.0;
    whack.score = 0;
    whack.combo = 0;
    whack.spawnTimer = 0.2;
    whack.isNewRecord = false;
    whack.earnedSnacks = 0;
    for (const s of whack.slots) {
      s.kind = null;
      s.pop = 0;
      s.ttl = 0;
      s.hitFlash = 0;
    }
  }

  function start(gameId, opts = {}) {
    if (!GAME_LABELS[gameId]) return false;
    activeGame = gameId;
    popups.length = 0;
    sparks.length = 0;

    if (gameId === "treat") {
      if (opts.flavor && TREAT_FLAVORS[opts.flavor]) {
        treat.flavor = opts.flavor;
        progress.lastFlavor = opts.flavor;
      }
      treat.amount = 1.0;
      treat.licking = false;
      treat.lickCooldown = 0;
      treat.afterglowTimer = 0;
      ptrX = 285;
      ptrY = 248;
      pushPopup(210, 62, `${TREAT_FLAVORS[treat.flavor].icon} 移到嘴边喂猫条~`, "#fde68a");
    } else if (gameId === "laser") {
      laser.x = 210;
      laser.y = 266;
      laser.tx = 210;
      laser.ty = 266;
      laser.trail.length = 0;
      laser.combo = 0;
      laser.pounceCooldown = 0.35;
      laser.flashTimer = 0;
      pushPopup(210, 62, "🔴 晃动鼠标逗小猫扑红点!", "#fca5a5");
    } else if (gameId === "fishing") {
      fishing.ripples.length = 0;
      resetFishingCast();
      pushPopup(210, 62, "🎣 等浮漂下沉后点击拉竿!", "#93c5fd");
    } else if (gameId === "whack") {
      resetWhackRound();
      pushPopup(210, 62, "⚡ 20秒点击小鱼干，避开臭靴子!", "#fde047");
    }

    sfx.pounce();
    emitChange();
    return true;
  }

  function stop() {
    if (!activeGame) return false;
    activeGame = null;
    popups.length = 0;
    sparks.length = 0;
    emitChange();
    return true;
  }

  function setTreatFlavor(flavor) {
    if (!TREAT_FLAVORS[flavor]) return false;
    treat.flavor = flavor;
    progress.lastFlavor = flavor;
    if (activeGame === "treat") {
      treat.amount = 1.0;
      treat.afterglowTimer = 0;
      pushPopup(210, 152, `${TREAT_FLAVORS[flavor].icon} 换上${TREAT_FLAVORS[flavor].name}猫条`, "#fde68a");
    }
    emitChange();
    return true;
  }

  function feedQuickSnack() {
    if (progress.fishSnacks <= 0) {
      return { ok: false, reason: "小鱼干不足，先去钓鱼或玩接小鱼干赚几条吧~" };
    }
    progress.fishSnacks -= 1;
    progress.treatsFed += 1;
    addAffinity(12);
    pushPopup(210, 142, "🐟 美味小鱼干! 亲密度 +12", "#f9a8d4");
    spawnSparks(210, 210, "#f472b6", 10);
    sfx.celebrate();
    emitChange();
    return { ok: true };
  }

  function toggleCrown() {
    if (!progress.crownUnlocked) return false;
    progress.wearCrown = !progress.wearCrown;
    sfx.pounce();
    emitChange();
    return true;
  }

  function handlePointerMove(stageX, stageY) {
    ptrX = Math.max(16, Math.min(404, stageX));
    ptrY = Math.max(16, Math.min(392, stageY));
    ptrInside = true;
    if (activeGame === "laser") {
      laser.tx = ptrX;
      laser.ty = Math.max(168, Math.min(378, ptrY));
    }
  }

  function handlePointerLeave() {
    ptrInside = false;
  }

  function handleClick(stageX, stageY, rigHooks = null) {
    if (!activeGame) return false;
    handlePointerMove(stageX, stageY);

    if (activeGame === "treat") {
      // 单击也可手动挤一口加速喂食
      if (treat.afterglowTimer <= 0 && treat.amount > 0) {
        treat.amount = Math.max(0, treat.amount - 0.22);
        treat.licking = true;
        sfx.lick();
        rigHooks?.onHappy?.(0.75);
        rigHooks?.onPawTarget?.(stageX < 210 ? "left" : "right", 198, 250, true);
        if (treat.amount <= 0.001) {
          finishOneTreat(rigHooks);
        }
      }
      return true;
    }

    if (activeGame === "laser") {
      laser.tx = ptrX;
      laser.ty = Math.max(168, Math.min(378, ptrY));
      triggerLaserPounce(rigHooks, true);
      return true;
    }

    if (activeGame === "fishing") {
      return triggerFishingAction(rigHooks);
    }

    if (activeGame === "whack") {
      if (whack.phase === "done") {
        resetWhackRound();
        sfx.pounce();
        emitChange();
        return true;
      }
      // 命中检测（宽容半径 44px，手感爽快）
      let bestIdx = -1;
      let bestDist = 46;
      for (let i = 0; i < WHACK_HOLES.length; i++) {
        const slot = whack.slots[i];
        if (!slot.kind || slot.pop < 0.22) continue;
        const h = WHACK_HOLES[i];
        const d = Math.hypot(stageX - h.x, stageY - (h.y - slot.pop * 14));
        if (d < bestDist) {
          bestDist = d;
          bestIdx = i;
        }
      }
      const side = stageX < 210 ? "left" : "right";
      rigHooks?.onPawTarget?.(side, stageX, stageY, true);
      if (bestIdx >= 0) {
        const slot = whack.slots[bestIdx];
        const h = WHACK_HOLES[bestIdx];
        const kind = slot.kind;
        slot.kind = null;
        slot.pop = 0;
        slot.hitFlash = 1.0;
        if (kind === "boot") {
          whack.score = Math.max(0, whack.score - 10);
          whack.combo = 0;
          sfx.miss();
          pushPopup(h.x, h.y - 24, "🥾 -10 断连!", "#f87171");
          spawnSparks(h.x, h.y - 12, "#f87171", 6);
        } else {
          whack.combo += 1;
          const pts = kind === "gold" ? 30 : 10;
          const bonus = whack.combo >= 4 ? 5 : 0;
          whack.score += pts + bonus;
          sfx.catchHit();
          rigHooks?.onHappy?.(0.68);
          pushPopup(
            h.x,
            h.y - 26,
            kind === "gold" ? `✨ +${pts + bonus}` : `🐟 +${pts + bonus}`,
            kind === "gold" ? "#facc15" : "#67e8f9",
          );
          spawnSparks(h.x, h.y - 14, kind === "gold" ? "#facc15" : "#38bdf8", 9);
        }
      } else {
        sfx.pounce();
      }
      return true;
    }

    return true;
  }

  function handleKeyAction(key, rigHooks = null) {
    if (!activeGame) return false;
    if (key === "Escape") {
      stop();
      return true;
    }
    if ((key === " " || key === "Enter") && activeGame === "fishing") {
      return triggerFishingAction(rigHooks);
    }
    return false;
  }

  function finishOneTreat(rigHooks) {
    treat.amount = 0;
    treat.licking = false;
    treat.afterglowTimer = 1.5;
    treat.sessionFed += 1;
    progress.treatsFed += 1;
    addAffinity(15);
    sfx.celebrate();
    rigHooks?.onHappy?.(1.0);
    spawnSparks(210, 210, "#f472b6", 14);
    pushPopup(210, 146, "💖 吃光啦! 亲密度 +15", "#f9a8d4");
    emitChange();
  }

  function triggerLaserPounce(rigHooks, forced = false) {
    const side = laser.x < 210 ? "left" : "right";
    rigHooks?.onPawTarget?.(side, laser.x, Math.max(210, laser.y), true);
    const distToTarget = Math.hypot(laser.x - laser.tx, laser.y - laser.ty);
    const caught = forced || distToTarget < 34;
    if (caught) {
      laser.combo += 1;
      laser.flashTimer = 0.25;
      if (laser.combo > progress.laserBestCombo) {
        progress.laserBestCombo = laser.combo;
      }
      addAffinity(3);
      sfx.catchHit();
      rigHooks?.onHappy?.(0.62);
      spawnSparks(laser.x, laser.y, "#fde047", 10);
      pushPopup(laser.x, laser.y - 22, `⭐ 扑中 x${laser.combo}!`, "#fde047");
      // 红点受惊跳开一段距离，方便继续逗猫
      laser.tx = 72 + Math.random() * 276;
      laser.ty = 235 + Math.random() * 130;
      emitChange();
    } else {
      sfx.pounce();
    }
    laser.pounceCooldown = 0.42 + Math.random() * 0.28;
  }

  function triggerFishingAction(rigHooks) {
    if (fishing.phase === "waiting") {
      pushPopup(210, 294, "还没咬钩，再耐心等等~", "#cbd5e1");
      return true;
    }
    if (fishing.phase === "bite") {
      fishing.phase = "reeling";
      fishing.phaseTimer = 4.2;
      sfx.pounce();
      rigHooks?.onPawTarget?.("right", 268, 292, true);
      return true;
    }
    if (fishing.phase === "reeling") {
      const hit = fishing.cursor >= fishing.sweetStart && fishing.cursor <= fishing.sweetEnd;
      if (hit) {
        const loot = rollFishLoot();
        fishing.lastCatch = loot;
        fishing.lastSuccess = true;
        fishing.phase = "result";
        fishing.phaseTimer = 1.9;
        progress.fishCaught += 1;
        progress.fishSnacks += loot.snacks;
        progress.fishDex[loot.id] = (progress.fishDex[loot.id] || 0) + 1;
        if (loot.id === "crown" && !progress.crownUnlocked) {
          progress.crownUnlocked = true;
          progress.wearCrown = true;
        }
        addAffinity(loot.affinity);
        sfx.celebrate();
        rigHooks?.onHappy?.(0.95);
        rigHooks?.onPawTarget?.("right", 242, 260, true);
        spawnSparks(210, 310, loot.color, 14);
        pushPopup(210, 250, `${loot.icon} ${loot.name}! +${loot.snacks}鱼干`, loot.color);
        emitChange();
      } else {
        fishing.lastCatch = null;
        fishing.lastSuccess = false;
        fishing.phase = "result";
        fishing.phaseTimer = 1.25;
        sfx.miss();
        pushPopup(210, 270, "💦 差一点就拉上来了!", "#f87171");
      }
      return true;
    }
    if (fishing.phase === "result") {
      resetFishingCast();
      return true;
    }
    return true;
  }

  function update(dt, now, rigHooks = null) {
    // 粒子与飘字通用更新
    for (let i = popups.length - 1; i >= 0; i--) {
      const p = popups[i];
      p.y += p.vy * dt;
      p.vy *= Math.pow(0.32, dt);
      p.life -= dt * 0.78;
      if (p.life <= 0) popups.splice(i, 1);
    }
    for (let i = sparks.length - 1; i >= 0; i--) {
      const s = sparks[i];
      s.x += s.vx * dt;
      s.y += s.vy * dt;
      s.vy += 120 * dt;
      s.life -= dt * 1.35;
      if (s.life <= 0) sparks.splice(i, 1);
    }

    if (!activeGame) return null;

    let gazeOverride = null;
    let hideDesk = false;

    if (activeGame === "treat") {
      const mouthX = 210;
      const mouthY = 224;
      const dx = ptrX - mouthX;
      const dy = ptrY - mouthY;
      const dist = Math.hypot(dx, dy);
      gazeOverride = {
        lookX: Math.max(-1, Math.min(1, dx / 115)),
        lookY: Math.max(-1, Math.min(1, dy / 115)),
        headTilt: Math.max(-0.18, Math.min(0.18, dx / 720)),
      };

      if (treat.afterglowTimer > 0) {
        treat.afterglowTimer -= dt;
        rigHooks?.onHappy?.(0.85);
        if (treat.afterglowTimer <= 0) {
          treat.amount = 1.0;
          pushPopup(210, 152, `${TREAT_FLAVORS[treat.flavor].icon} 再来一根!`, "#fde68a");
        }
      } else {
        const nearMouth = ptrInside && dist < 76;
        treat.licking = nearMouth;
        if (nearMouth) {
          treat.amount = Math.max(0, treat.amount - dt * 0.34);
          treat.lickCooldown -= dt;
          rigHooks?.onHappy?.(0.74);
          rigHooks?.onPawTarget?.("left", 174, 260, false);
          rigHooks?.onPawTarget?.("right", 246, 260, false);
          if (treat.lickCooldown <= 0) {
            treat.lickCooldown = 0.24;
            sfx.lick();
            spawnSparks(mouthX + (Math.random() - 0.5) * 24, mouthY + 4, "#fbcfe8", 3);
          }
          if (treat.amount <= 0.001) {
            finishOneTreat(rigHooks);
          }
        }
      }
    } else if (activeGame === "laser") {
      hideDesk = true;
      // 鼠标不移时激光点轻微调皮自游走
      if (!ptrInside) {
        laser.tx = 210 + Math.sin(now * 0.0022) * 124;
        laser.ty = 304 + Math.cos(now * 0.0031) * 52;
      }
      laser.x += (laser.tx - laser.x) * Math.min(1, dt * 14);
      laser.y += (laser.ty - laser.y) * Math.min(1, dt * 14);
      laser.trail.push({ x: laser.x, y: laser.y });
      if (laser.trail.length > 10) laser.trail.shift();
      laser.flashTimer = Math.max(0, laser.flashTimer - dt);

      gazeOverride = {
        lookX: Math.max(-1, Math.min(1, (laser.x - 210) / 110)),
        lookY: Math.max(-1, Math.min(1, (laser.y - 210) / 110)),
        headTilt: Math.max(-0.2, Math.min(0.2, (laser.x - 210) / 620)),
      };

      laser.pounceCooldown -= dt;
      if (laser.pounceCooldown <= 0 && laser.y >= 200) {
        triggerLaserPounce(rigHooks, false);
      }
    } else if (activeGame === "fishing") {
      hideDesk = true;
      fishing.bobberPhase += dt * (fishing.phase === "bite" ? 16 : 3.4);
      gazeOverride = {
        lookX: fishing.phase === "reeling" ? (fishing.cursor - 0.5) * 1.4 : 0.12,
        lookY: 0.72,
        headTilt: fishing.phase === "bite" ? -0.14 : 0.05,
      };
      rigHooks?.onPawTarget?.("right", 248, 266, false);

      // 水波涟漪动画
      for (let i = fishing.ripples.length - 1; i >= 0; i--) {
        const rp = fishing.ripples[i];
        rp.r += dt * 36;
        rp.alpha -= dt * 0.9;
        if (rp.alpha <= 0) fishing.ripples.splice(i, 1);
      }
      if (Math.random() < dt * (fishing.phase === "bite" ? 7 : 1.4) && fishing.ripples.length < 5) {
        fishing.ripples.push({ x: 210 + (Math.random() - 0.5) * 18, y: 344, r: 6, alpha: 0.75 });
      }

      if (fishing.phase === "waiting") {
        fishing.phaseTimer -= dt;
        if (fishing.phaseTimer <= 0) {
          fishing.phase = "bite";
          fishing.phaseTimer = 2.6;
          sfx.bite();
          pushPopup(210, 290, "❗ 上钩啦! 点我拉竿", "#fde047");
        }
      } else if (fishing.phase === "bite") {
        fishing.phaseTimer -= dt;
        if (fishing.phaseTimer <= 0) {
          fishing.phase = "result";
          fishing.lastSuccess = false;
          fishing.lastCatch = null;
          fishing.phaseTimer = 1.2;
          sfx.miss();
          pushPopup(210, 278, "🐟 鱼跑掉啦...", "#94a3b8");
        }
      } else if (fishing.phase === "reeling") {
        fishing.cursor += fishing.cursorDir * fishing.cursorSpeed * dt;
        if (fishing.cursor >= 1) {
          fishing.cursor = 1;
          fishing.cursorDir = -1;
        } else if (fishing.cursor <= 0) {
          fishing.cursor = 0;
          fishing.cursorDir = 1;
        }
        fishing.phaseTimer -= dt;
        if (fishing.phaseTimer <= 0) {
          fishing.phase = "result";
          fishing.lastSuccess = false;
          fishing.lastCatch = null;
          fishing.phaseTimer = 1.1;
          sfx.miss();
        }
      } else if (fishing.phase === "result") {
        fishing.phaseTimer -= dt;
        if (fishing.phaseTimer <= 0) {
          resetFishingCast();
        }
      }
    } else if (activeGame === "whack") {
      hideDesk = true;
      gazeOverride = {
        lookX: Math.max(-1, Math.min(1, (ptrX - 210) / 130)),
        lookY: 0.65,
        headTilt: Math.max(-0.15, Math.min(0.15, (ptrX - 210) / 760)),
      };
      if (whack.phase === "playing") {
        whack.timeLeft = Math.max(0, whack.timeLeft - dt);
        whack.spawnTimer -= dt;
        if (whack.spawnTimer <= 0) {
          const emptyIdxs = [];
          for (let i = 0; i < whack.slots.length; i++) {
            if (!whack.slots[i].kind) emptyIdxs.push(i);
          }
          if (emptyIdxs.length > 0) {
            const pick = emptyIdxs[Math.floor(Math.random() * emptyIdxs.length)];
            const roll = Math.random();
            const kind = roll < 0.18 ? "gold" : roll < 0.36 ? "boot" : "fish";
            const ttl = kind === "gold" ? 1.05 : 1.38;
            whack.slots[pick] = { kind, pop: 0.05, ttl, maxTtl: ttl, hitFlash: 0 };
          }
          whack.spawnTimer = 0.42 + Math.random() * 0.34;
        }
        for (const s of whack.slots) {
          if (s.hitFlash > 0) s.hitFlash = Math.max(0, s.hitFlash - dt * 4);
          if (!s.kind) continue;
          s.ttl -= dt;
          if (s.ttl <= 0) {
            s.kind = null;
            s.pop = 0;
          } else {
            const age = s.maxTtl - s.ttl;
            const targetPop = age < 0.16 ? age / 0.16 : s.ttl < 0.18 ? s.ttl / 0.18 : 1;
            s.pop = Math.max(0, Math.min(1, targetPop));
          }
        }
        if (whack.timeLeft <= 0) {
          whack.phase = "done";
          const snacks = Math.max(1, Math.floor(whack.score / 25));
          whack.earnedSnacks = snacks;
          whack.isNewRecord = whack.score > progress.whackBestScore;
          if (whack.isNewRecord) {
            progress.whackBestScore = whack.score;
          }
          progress.fishSnacks += snacks;
          addAffinity(Math.min(24, Math.max(6, Math.floor(whack.score / 12))));
          sfx.celebrate();
          rigHooks?.onHappy?.(1.0);
          spawnSparks(210, 260, "#fde047", 16);
          emitChange();
        }
      }
    }

    return { gazeOverride, hideDesk };
  }

  // 绘制猫咪头顶佩戴的迷你金色小皇冠（在 rig 1024 headGroup 坐标系内调用）
  function drawHeadCrown(ctx, headPivot) {
    if (!progress.wearCrown || !progress.crownUnlocked) return;
    ctx.save();
    ctx.translate(headPivot.x, headPivot.y - 318);
    ctx.rotate(-0.08);
    const s = 1.08;
    ctx.scale(s, s);

    // 皇冠金底
    const grad = ctx.createLinearGradient(-56, -42, 56, 26);
    grad.addColorStop(0, "#fef08a");
    grad.addColorStop(0.5, "#facc15");
    grad.addColorStop(1, "#d97706");
    ctx.fillStyle = grad;
    ctx.strokeStyle = "#5c3b1e";
    ctx.lineWidth = 7;
    ctx.lineJoin = "round";
    ctx.beginPath();
    ctx.moveTo(-54, 24);
    ctx.lineTo(-64, -30);
    ctx.lineTo(-26, -4);
    ctx.lineTo(0, -46);
    ctx.lineTo(26, -4);
    ctx.lineTo(64, -30);
    ctx.lineTo(54, 24);
    ctx.closePath();
    ctx.fill();
    ctx.stroke();

    // 底座缎带与三颗宝石
    ctx.fillStyle = "#fb7185";
    ctx.beginPath();
    ctx.arc(0, 6, 9, 0, Math.PI * 2);
    ctx.fill();
    ctx.fillStyle = "#38bdf8";
    ctx.beginPath();
    ctx.arc(-30, 8, 6.5, 0, Math.PI * 2);
    ctx.arc(30, 8, 6.5, 0, Math.PI * 2);
    ctx.fill();

    // 尖端小金珠
    ctx.fillStyle = "#fef9c3";
    for (const [bx, by] of [
      [-64, -34],
      [0, -50],
      [64, -34],
    ]) {
      ctx.beginPath();
      ctx.arc(bx, by, 7, 0, Math.PI * 2);
      ctx.fill();
      ctx.stroke();
    }
    ctx.restore();
  }

  // 绘制背景道具层（位于猫咪之前，如小鱼塘底座与打地鼠波浪洞口）
  function drawBackLayer(ctx) {
    if (activeGame === "fishing") {
      // 半透明湛蓝椭圆小鱼塘
      ctx.save();
      const pondGrad = ctx.createRadialGradient(210, 344, 18, 210, 348, 152);
      pondGrad.addColorStop(0, "rgba(56, 189, 248, 0.88)");
      pondGrad.addColorStop(0.65, "rgba(14, 116, 144, 0.84)");
      pondGrad.addColorStop(1, "rgba(15, 23, 42, 0.72)");
      ctx.fillStyle = pondGrad;
      ctx.strokeStyle = "rgba(186, 230, 253, 0.78)";
      ctx.lineWidth = 3.2;
      ctx.beginPath();
      ctx.ellipse(210, 346, 150, 44, 0, 0, Math.PI * 2);
      ctx.fill();
      ctx.stroke();

      // 水波涟漪
      for (const rp of fishing.ripples) {
        ctx.strokeStyle = `rgba(224, 242, 254, ${Math.max(0, rp.alpha).toFixed(3)})`;
        ctx.lineWidth = 1.8;
        ctx.beginPath();
        ctx.ellipse(rp.x, rp.y, rp.r * 1.45, rp.r * 0.45, 0, 0, Math.PI * 2);
        ctx.stroke();
      }
      ctx.restore();
    } else if (activeGame === "whack") {
      // 3x2 迷你圆润海浪洞口底座
      ctx.save();
      roundRectPath(ctx, 56, 282, 308, 116, 22);
      ctx.fillStyle = "rgba(15, 23, 42, 0.72)";
      ctx.strokeStyle = "rgba(148, 163, 184, 0.45)";
      ctx.lineWidth = 2;
      ctx.fill();
      ctx.stroke();
      for (let i = 0; i < WHACK_HOLES.length; i++) {
        const h = WHACK_HOLES[i];
        const s = whack.slots[i];
        ctx.fillStyle = s.hitFlash > 0 ? "rgba(250, 204, 21, 0.45)" : "rgba(30, 41, 59, 0.92)";
        ctx.strokeStyle = "rgba(125, 211, 252, 0.42)";
        ctx.lineWidth = 1.8;
        ctx.beginPath();
        ctx.ellipse(h.x, h.y + 8, 34, 12, 0, 0, Math.PI * 2);
        ctx.fill();
        ctx.stroke();
      }
      ctx.restore();
    }
  }

  // 绘制前景互动层（位于猫咪之上，如猫条、激光红点、钓竿与收线节奏条、冒出的小鱼、得分飘字）
  function drawFrontLayer(ctx) {
    if (activeGame === "treat" && treat.amount > 0) {
      const spec = TREAT_FLAVORS[treat.flavor] || TREAT_FLAVORS.tuna;
      ctx.save();
      ctx.translate(ptrX, ptrY);
      const angle = ptrX >= 210 ? -0.45 : 0.45;
      ctx.rotate(angle);
      if (ptrX < 210) ctx.scale(-1, 1);

      const remainW = 54 * Math.max(0.28, treat.amount);
      // 挤出的软糯肉泥
      ctx.fillStyle = spec.puree;
      ctx.strokeStyle = "#543f46";
      ctx.lineWidth = 1.6;
      ctx.beginPath();
      ctx.ellipse(-remainW * 0.5 - 8, 0, 11 * Math.max(0.45, treat.amount), 6.5, 0, 0, Math.PI * 2);
      ctx.fill();
      ctx.stroke();
      ctx.fillStyle = spec.pureeHi;
      ctx.beginPath();
      ctx.ellipse(-remainW * 0.5 - 10, -2, 4.5, 2.2, 0, 0, Math.PI * 2);
      ctx.fill();

      // 猫条立体管身
      const g = ctx.createLinearGradient(0, -11, 0, 11);
      g.addColorStop(0, spec.tubeMain);
      g.addColorStop(1, spec.tubeDark);
      ctx.fillStyle = g;
      roundRectPath(ctx, -remainW * 0.5, -10.5, remainW + 26, 21, 5);
      ctx.fill();
      ctx.stroke();

      // 香槟金条纹
      ctx.fillStyle = spec.stripe;
      ctx.fillRect(-remainW * 0.5 + 8, -9.5, 5, 19);
      ctx.fillRect(-remainW * 0.5 + 16, -9.5, 2.5, 19);

      // 剩余进度微条
      ctx.fillStyle = "rgba(255,255,255,0.75)";
      ctx.font = "700 10px 'Segoe UI', sans-serif";
      ctx.textAlign = "center";
      ctx.textBaseline = "middle";
      ctx.fillText(spec.name, 14, 0.5);
      ctx.restore();
    } else if (activeGame === "laser") {
      ctx.save();
      // 柔和激光尾迹
      for (let i = 0; i < laser.trail.length; i++) {
        const pt = laser.trail[i];
        const frac = (i + 1) / laser.trail.length;
        ctx.fillStyle = `rgba(248, 113, 113, ${(frac * 0.42).toFixed(3)})`;
        ctx.beginPath();
        ctx.arc(pt.x, pt.y, 3 + frac * 5.5, 0, Math.PI * 2);
        ctx.fill();
      }
      // 激光外光晕与核心亮点
      const glowR = laser.flashTimer > 0 ? 22 : 15;
      const g = ctx.createRadialGradient(laser.x, laser.y, 1, laser.x, laser.y, glowR);
      g.addColorStop(0, "rgba(255, 255, 255, 0.98)");
      g.addColorStop(0.28, "rgba(239, 68, 68, 0.95)");
      g.addColorStop(1, "rgba(239, 68, 68, 0)");
      ctx.fillStyle = g;
      ctx.beginPath();
      ctx.arc(laser.x, laser.y, glowR, 0, Math.PI * 2);
      ctx.fill();

      // 底部紧凑连击条
      if (laser.combo > 0) {
        roundRectPath(ctx, 142, 368, 136, 26, 13);
        ctx.fillStyle = "rgba(15, 23, 42, 0.78)";
        ctx.strokeStyle = "rgba(248, 113, 113, 0.65)";
        ctx.lineWidth = 1.5;
        ctx.fill();
        ctx.stroke();
        ctx.fillStyle = "#fde047";
        ctx.font = "700 12px 'Segoe UI', sans-serif";
        ctx.textAlign = "center";
        ctx.textBaseline = "middle";
        ctx.fillText(`🔴 连扑 ${laser.combo} · 纪录 ${progress.laserBestCombo}`, 210, 381);
      }
      ctx.restore();
    } else if (activeGame === "fishing") {
      ctx.save();
      // 小鱼竿与弯曲鱼线（握柄自然贴合右小猫爪）
      const tipX = 212;
      const tipY = 232 + Math.sin(fishing.bobberPhase * 0.7) * (fishing.phase === "bite" ? 5 : 1.5);
      ctx.strokeStyle = "#b45309";
      ctx.lineWidth = 4.0;
      ctx.lineCap = "round";
      ctx.beginPath();
      ctx.moveTo(256, 272);
      ctx.quadraticCurveTo(238, 242, tipX, tipY);
      ctx.stroke();

      const bobY =
        344 +
        (fishing.phase === "bite"
          ? Math.abs(Math.sin(fishing.bobberPhase)) * 10
          : Math.sin(fishing.bobberPhase) * 2.5);
      ctx.strokeStyle = "rgba(241, 245, 249, 0.85)";
      ctx.lineWidth = 1.4;
      ctx.beginPath();
      ctx.moveTo(tipX, tipY);
      ctx.lineTo(210, bobY - 7);
      ctx.stroke();

      // 红白浮漂
      ctx.fillStyle = "#ef4444";
      ctx.beginPath();
      ctx.arc(210, bobY - 4, 6.5, Math.PI, 0);
      ctx.fill();
      ctx.fillStyle = "#f8fafc";
      ctx.beginPath();
      ctx.arc(210, bobY - 4, 6.5, 0, Math.PI);
      ctx.fill();
      ctx.strokeStyle = "#334155";
      ctx.lineWidth = 1.4;
      ctx.beginPath();
      ctx.arc(210, bobY - 4, 6.5, 0, Math.PI * 2);
      ctx.stroke();

      // 咬钩叹号气泡
      if (fishing.phase === "bite") {
        roundRectPath(ctx, 186, 294, 48, 26, 13);
        ctx.fillStyle = "#ef4444";
        ctx.fill();
        ctx.fillStyle = "#ffffff";
        ctx.font = "800 13px 'Segoe UI', sans-serif";
        ctx.textAlign = "center";
        ctx.textBaseline = "middle";
        ctx.fillText("❗拉竿", 210, 307);
      }

      // 收线节奏甜区条
      if (fishing.phase === "reeling") {
        const bx = 94;
        const by = 368;
        const bw = 232;
        const bh = 20;
        roundRectPath(ctx, bx, by, bw, bh, 10);
        ctx.fillStyle = "rgba(15, 23, 42, 0.88)";
        ctx.strokeStyle = "rgba(148, 163, 184, 0.72)";
        ctx.lineWidth = 1.8;
        ctx.fill();
        ctx.stroke();

        // 甜区高亮带
        const sx = bx + 4 + (bw - 8) * fishing.sweetStart;
        const sw = (bw - 8) * (fishing.sweetEnd - fishing.sweetStart);
        roundRectPath(ctx, sx, by + 3, sw, bh - 6, 7);
        ctx.fillStyle = "#22c55e";
        ctx.fill();

        // 游标指针
        const cx = bx + 6 + (bw - 12) * fishing.cursor;
        ctx.fillStyle = "#fef08a";
        ctx.strokeStyle = "#78350f";
        ctx.lineWidth = 2;
        ctx.beginPath();
        ctx.arc(cx, by + bh * 0.5, 8.5, 0, Math.PI * 2);
        ctx.fill();
        ctx.stroke();
      }
      ctx.restore();
    } else if (activeGame === "whack") {
      ctx.save();
      for (let i = 0; i < WHACK_HOLES.length; i++) {
        const s = whack.slots[i];
        if (!s.kind || s.pop <= 0.02) continue;
        const h = WHACK_HOLES[i];
        const py = h.y + 4 - s.pop * 20;
        ctx.save();
        ctx.translate(h.x, py);
        ctx.scale(0.65 + s.pop * 0.35, 0.65 + s.pop * 0.35);

        ctx.fillStyle =
          s.kind === "gold"
            ? "rgba(250, 204, 21, 0.28)"
            : s.kind === "boot"
              ? "rgba(248, 113, 113, 0.24)"
              : "rgba(56, 189, 248, 0.24)";
        ctx.strokeStyle =
          s.kind === "gold" ? "#facc15" : s.kind === "boot" ? "#f87171" : "#38bdf8";
        ctx.lineWidth = 2;
        ctx.beginPath();
        ctx.arc(0, 0, 21, 0, Math.PI * 2);
        ctx.fill();
        ctx.stroke();

        ctx.font = "22px 'Segoe UI Emoji', 'Apple Color Emoji', sans-serif";
        ctx.textAlign = "center";
        ctx.textBaseline = "middle";
        ctx.fillText(s.kind === "gold" ? "✨" : s.kind === "boot" ? "🥾" : "🐟", 0, 1);
        ctx.restore();
      }

      // 顶部透明计分板
      roundRectPath(ctx, 84, 256, 252, 24, 12);
      ctx.fillStyle = "rgba(15, 23, 42, 0.84)";
      ctx.strokeStyle = "rgba(125, 211, 252, 0.5)";
      ctx.lineWidth = 1.4;
      ctx.fill();
      ctx.stroke();
      ctx.fillStyle = "#f8fafc";
      ctx.font = "700 11.5px 'Segoe UI', sans-serif";
      ctx.textAlign = "center";
      ctx.textBaseline = "middle";
      if (whack.phase === "playing") {
        ctx.fillText(
          `⏱ ${whack.timeLeft.toFixed(1)}s  ·  得分 ${whack.score}  ·  连击 x${whack.combo}`,
          210,
          268,
        );
      } else {
        ctx.fillStyle = "#fde047";
        ctx.fillText(
          `🏆 结算 ${whack.score}分${whack.isNewRecord ? " 新纪录!" : ""} (+${whack.earnedSnacks}鱼干 · 点击再玩)`,
          210,
          268,
        );
      }
      ctx.restore();
    }

    // 星星火花粒子
    for (const s of sparks) {
      ctx.save();
      ctx.globalAlpha = Math.max(0, Math.min(1, s.life));
      ctx.fillStyle = s.color;
      ctx.beginPath();
      ctx.arc(s.x, s.y, s.size, 0, Math.PI * 2);
      ctx.fill();
      ctx.restore();
    }

    // 漂浮得分/提示气泡
    for (const p of popups) {
      ctx.save();
      ctx.globalAlpha = Math.max(0, Math.min(1, p.life * 1.3));
      ctx.font = "700 13px 'Segoe UI', 'PingFang SC', sans-serif";
      ctx.textAlign = "center";
      ctx.textBaseline = "middle";
      ctx.lineWidth = 3.5;
      ctx.strokeStyle = "rgba(15, 23, 42, 0.88)";
      ctx.strokeText(p.text, p.x, p.y);
      ctx.fillStyle = p.color;
      ctx.fillText(p.text, p.x, p.y);
      ctx.restore();
    }
  }

  function getSnapshot() {
    const aff = getAffinityInfo(progress.affinity);
    return {
      activeGame,
      activeLabel: activeGame ? GAME_LABELS[activeGame] || "" : "",
      treatFlavor: treat.flavor,
      treatAmount: Number(treat.amount.toFixed(2)),
      laserCombo: laser.combo,
      fishingPhase: fishing.phase,
      whackScore: whack.score,
      whackPhase: whack.phase,
      whackTimeLeft: Number(whack.timeLeft.toFixed(1)),
      affinity: aff,
      progress: {
        ...progress,
        fishDex: { ...progress.fishDex },
      },
    };
  }

  function replaceProgress(raw) {
    const next = normalizePetGameProgress(raw);
    progress = next;
    treat.flavor = next.lastFlavor || "tuna";
    savePetGameProgress(next, { skipDiskSync: true });
    onStateChange?.(getSnapshot());
    return getSnapshot();
  }

  return {
    start,
    stop,
    isActive: () => activeGame !== null,
    getActiveGame: () => activeGame,
    setTreatFlavor,
    feedQuickSnack,
    toggleCrown,
    replaceProgress,
    handlePointerMove,
    handlePointerLeave,
    handleClick,
    handleKeyAction,
    update,
    drawHeadCrown,
    drawBackLayer,
    drawFrontLayer,
    getSnapshot,
  };
}
