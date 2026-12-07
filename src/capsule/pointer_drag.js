// 自由拖动：贴边模式吸附左右边缘；常驻悬浮窗模式可拖放任意位置记忆坐标

export function setupPointerDrag({
  capsuleEl,
  invoke,
  getCurrentState,
  isClickThrough,
  isPointerInside,
  clearTimers,
  isDragging,
  setDragging,
  setSuppressClickUntil,
  onConfigUpdated,
  scheduleLeaveCollapse,
  onDragStart,
  onDragEnd,
  isPetGameActive = null,
  isPetHitAt = null,
}) {
  let active = false;
  let started = false;
  let pointerId = null;
  let captureEl = null;
  let startX = 0;
  let startY = 0;
  let rafPending = false;
  let moveInFlight = false;

  document.addEventListener("pointerdown", (e) => {
    if (e.button !== 0 || isClickThrough()) return;

    const target = e.target;
    if (!(target instanceof Element)) return;

    if (getCurrentState() === "idle") {
      if (isPetGameActive?.() || target.closest("#pet-game-hud")) return;
      if (!target.closest("#edge-pill, #pet-dock, #capsule")) return;
      if (
        capsuleEl.dataset.idleMode === "pet" &&
        typeof isPetHitAt === "function" &&
        !isPetHitAt(e.clientX, e.clientY)
      ) {
        return;
      }
    } else {
      const onHandle = Boolean(target.closest("#drag-handle"));
      if (!onHandle) {
        const onPanel = Boolean(target.closest("#capsule-panel"));
        const onInteractive = Boolean(
          target.closest(
            "input, textarea, select, button, a, label, .scrollable, .upcoming-scroll, #cd-display, #cd-title",
          ),
        );
        if (!onPanel || onInteractive) return;
      }
    }

    active = true;
    started = false;
    pointerId = e.pointerId;
    captureEl = target;
    startX = e.clientX;
    startY = e.clientY;
  });

  document.addEventListener("pointermove", (e) => {
    if (!active || e.pointerId !== pointerId) return;

    if (!started) {
      if (Math.hypot(e.clientX - startX, e.clientY - startY) < 4) {
        return;
      }
      started = true;
      setDragging(true);
      capsuleEl.dataset.dragging = "true";
      onDragStart?.();
      clearTimers();
      try {
        captureEl?.setPointerCapture(pointerId);
      } catch {
        // 忽略无法捕获指针的场景
      }
      invoke("begin_capsule_drag").catch((err) => console.error("开始拖动失败", err));
    }

    if (rafPending || moveInFlight) return;
    rafPending = true;
    requestAnimationFrame(async () => {
      rafPending = false;
      if (!isDragging()) return;
      moveInFlight = true;
      try {
        await invoke("update_capsule_drag");
      } catch (err) {
        console.error("更新拖动位置失败", err);
      } finally {
        moveInFlight = false;
      }
    });
  });

  async function finishDrag(e) {
    if (!active || e.pointerId !== pointerId) return;
    const wasDragging = started;
    active = false;
    started = false;
    pointerId = null;

    if (!wasDragging) return;

    setSuppressClickUntil(Date.now() + 260);
    setDragging(false);
    delete capsuleEl.dataset.dragging;
    onDragEnd?.();
    try {
      captureEl?.releasePointerCapture(e.pointerId);
    } catch {
      // 忽略释放失败
    }
    captureEl = null;

    try {
      const updated = await invoke("end_capsule_drag");
      if (updated) {
        onConfigUpdated(updated);
      }
    } catch (err) {
      console.error("结束拖动失败", err);
    }

    if (getCurrentState() === "expand" && !isPointerInside()) {
      scheduleLeaveCollapse();
    }
  }

  document.addEventListener("pointerup", finishDrag);
  document.addEventListener("pointercancel", finishDrag);
}
