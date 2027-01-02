(() => {
  if (window.top !== window || window.__soundscapeSmoothScrollReady) return;
  window.__soundscapeSmoothScrollReady = true;

  const SHORTEST_MS = 140;
  const LONGEST_MS = 240;
  const RAMP_START_PX = 120;
  const RAMP_END_PX = 480;
  const IMPULSE_LAUNCH = 2.4;
  const MOST_CATCH_UP_MS = 17;
  const PAGE_LINES = 40;
  const TRACKPAD_MIN_WHEEL_RATIO = 20;

  if (typeof window.__soundscapeSmoothScroll === "undefined") {
    window.__soundscapeSmoothScroll = true;
  }

  const durationMs = (distance) => {
    const share = Math.min(
      1,
      Math.max(0, (Math.abs(distance) - RAMP_START_PX) / (RAMP_END_PX - RAMP_START_PX)),
    );
    return LONGEST_MS - share * (LONGEST_MS - SHORTEST_MS);
  };

  class AxisGlide {
    constructor() {
      this.start = null;
      this.last = 0;
      this.duration = 0;
      this.total = 0;
      this.lead = 0;
      this.done = 0;
      this.carry = 0;
    }

    active() {
      return this.start !== null;
    }

    reset() {
      this.start = null;
      this.last = 0;
      this.duration = 0;
      this.total = 0;
      this.lead = 0;
      this.done = 0;
      this.carry = 0;
    }

    progress(now) {
      if (this.start === null) return 1;
      return Math.min(1, Math.max(0, (now - this.start) / this.duration));
    }

    travelled(u) {
      const ease = u * u * (3 - 2 * u);
      const launch = u * (1 - u) * (1 - u);
      return this.total * ease + this.lead * launch;
    }

    speed(u) {
      const ease = 6 * u * (1 - u);
      const launch = (1 - u) * (1 - 3 * u);
      return (this.total * ease + this.lead * launch) / this.duration;
    }

    add(delta, now) {
      const from = this.start === null ? now : Math.max(this.last, now - MOST_CATCH_UP_MS);
      let left = 0;
      let speed = 0;
      if (this.start !== null) {
        const remaining = this.total - this.done;
        if (remaining * delta >= 0) {
          left = remaining;
          speed = this.speed(this.progress(this.last));
        }
      }
      const total = left + delta;
      const duration = durationMs(total);
      const impulse = total * IMPULSE_LAUNCH;
      const carried = speed * total > 0 ? speed * duration : 0;
      const rawLead = Math.abs(carried) > Math.abs(impulse) ? carried : impulse;
      const most = 3 * Math.abs(total);
      const lead = Math.min(most, Math.max(-most, rawLead));
      this.start = from;
      this.last = from;
      this.duration = duration;
      this.total = total;
      this.lead = lead;
      this.done = 0;
    }

    tick(now) {
      if (this.start === null) return 0;
      this.last = Math.max(this.last, now);
      const u = this.progress(now);
      const at = u >= 1 ? this.total : this.travelled(u);
      const moved = at - this.done;
      this.done = at;
      if (u >= 1) {
        this.start = null;
        this.duration = 0;
        this.total = 0;
        this.lead = 0;
        this.done = 0;
      }
      return moved;
    }
  }

  const states = new WeakMap();
  const activeTargets = new Set();
  let rafId = 0;

  const stopAll = () => {
    for (const target of activeTargets) {
      const state = states.get(target);
      if (state) {
        state.x.reset();
        state.y.reset();
      }
    }
    activeTargets.clear();
    if (rafId) {
      cancelAnimationFrame(rafId);
      rafId = 0;
    }
  };

  window.__soundscapeSetSmoothScroll = (enabled) => {
    window.__soundscapeSmoothScroll = Boolean(enabled);
    if (!window.__soundscapeSmoothScroll) {
      stopAll();
    }
  };

  const scrollingRoot = () => document.scrollingElement || document.documentElement;

  const hasRoom = (el, dx, dy) => {
    const canY =
      dy !== 0 &&
      (dy > 0 ? el.scrollTop + el.clientHeight < el.scrollHeight - 1 : el.scrollTop > 0);
    const canX =
      dx !== 0 &&
      (dx > 0 ? el.scrollLeft + el.clientWidth < el.scrollWidth - 1 : el.scrollLeft > 0);
    return canY || canX;
  };

  const isScrollableOverflow = (value) =>
    value === "auto" || value === "scroll" || value === "overlay";

  const findScrollTarget = (startNode, dx, dy) => {
    const root = scrollingRoot();
    let current = startNode instanceof Element ? startNode : startNode?.parentElement || null;
    while (current && current !== document.body && current !== document.documentElement) {
      const style = getComputedStyle(current);
      const scrollY = dy !== 0 && isScrollableOverflow(style.overflowY);
      const scrollX = dx !== 0 && isScrollableOverflow(style.overflowX);
      const canY =
        scrollY &&
        (dy > 0 ? current.scrollTop + current.clientHeight < current.scrollHeight - 1 : current.scrollTop > 0);
      const canX =
        scrollX &&
        (dx > 0 ? current.scrollLeft + current.clientWidth < current.scrollWidth - 1 : current.scrollLeft > 0);
      if (canY || canX) return current;
      if (
        (scrollY && style.overscrollBehaviorY && style.overscrollBehaviorY !== "auto") ||
        (scrollX && style.overscrollBehaviorX && style.overscrollBehaviorX !== "auto")
      ) {
        return null;
      }
      const parent = current.parentElement;
      if (parent) {
        current = parent;
      } else {
        const rootNode = current.getRootNode?.();
        current = rootNode instanceof ShadowRoot ? rootNode.host : null;
      }
    }
    if (!root) return null;
    const rootStyle = getComputedStyle(root);
    const bodyStyle = document.body ? getComputedStyle(document.body) : null;
    const yBlocked =
      rootStyle.overflowY === "hidden" ||
      (bodyStyle && bodyStyle.overflowY === "hidden" && rootStyle.overflowY === "visible");
    const xBlocked =
      rootStyle.overflowX === "hidden" ||
      (bodyStyle && bodyStyle.overflowX === "hidden" && rootStyle.overflowX === "visible");
    const effectiveDx = xBlocked ? 0 : dx;
    const effectiveDy = yBlocked ? 0 : dy;
    return hasRoom(root, effectiveDx, effectiveDy) ? root : null;
  };

  const stepAxis = (glide, now) => {
    if (!glide.active() && glide.carry === 0) return 0;
    const delta = glide.tick(now) + glide.carry;
    if (!glide.active()) {
      glide.carry = 0;
      return Math.round(delta);
    }
    const whole = Math.trunc(delta);
    glide.carry = delta - whole;
    return whole;
  };

  const frame = (now) => {
    rafId = 0;
    const root = scrollingRoot();
    for (const target of Array.from(activeTargets)) {
      if (!target.isConnected) {
        activeTargets.delete(target);
        states.delete(target);
        continue;
      }
      const state = states.get(target);
      if (!state) {
        activeTargets.delete(target);
        continue;
      }
      let stepX = stepAxis(state.x, now);
      let stepY = stepAxis(state.y, now);
      if (stepX !== 0 || stepY !== 0) {
        const beforeX = target.scrollLeft;
        const beforeY = target.scrollTop;
        if (stepX !== 0) {
          const maxX = Math.max(0, target.scrollWidth - target.clientWidth);
          if ((stepX < 0 && beforeX <= 0) || (stepX > 0 && beforeX >= maxX - 0.5)) {
            state.x.reset();
            stepX = 0;
          }
        }
        if (stepY !== 0) {
          const maxY = Math.max(0, target.scrollHeight - target.clientHeight);
          if ((stepY < 0 && beforeY <= 0) || (stepY > 0 && beforeY >= maxY - 0.5)) {
            state.y.reset();
            stepY = 0;
          }
        }
        if (stepX !== 0 || stepY !== 0) {
          if (target === root) {
            window.scrollBy({ left: stepX, top: stepY, behavior: "instant" });
          } else {
            if (stepX !== 0) target.scrollLeft += stepX;
            if (stepY !== 0) target.scrollTop += stepY;
          }
        }
      }
      if (!state.x.active() && !state.y.active() && state.x.carry === 0 && state.y.carry === 0) {
        activeTargets.delete(target);
      }
    }
    if (activeTargets.size > 0) {
      rafId = requestAnimationFrame(frame);
    }
  };

  window.addEventListener(
    "wheel",
    (event) => {
      if (!window.__soundscapeSmoothScroll || event.defaultPrevented) return;
      if (event.ctrlKey || event.metaKey || event.altKey) return;
      if (
        event.target instanceof Element &&
        event.target.closest('input[type="range"], select, [data-no-smooth-scroll]')
      ) {
        return;
      }

      let dx = event.deltaX;
      let dy = event.deltaY;
      if (event.deltaMode === 1) {
        dx *= PAGE_LINES;
        dy *= PAGE_LINES;
      } else if (event.deltaMode === 2) {
        dx *= window.innerWidth * 0.85;
        dy *= window.innerHeight * 0.85;
      }
      if (event.shiftKey && dy !== 0 && dx === 0) {
        dx = dy;
        dy = 0;
      }
      if (dx === 0 && dy === 0) return;
      if (Math.abs(dx) < Math.abs(dy)) dx = 0;
      else dy = 0;

      const now = performance.now();
      const wheelRatio =
        (Math.abs(event.wheelDeltaX) + Math.abs(event.wheelDeltaY)) /
        (Math.abs(event.deltaX) + Math.abs(event.deltaY));
      if (wheelRatio > TRACKPAD_MIN_WHEEL_RATIO) {
        stopAll();
        return;
      }

      const target = findScrollTarget(event.target, dx, dy);
      if (!target) return;

      event.preventDefault();
      let state = states.get(target);
      if (!state) {
        state = { x: new AxisGlide(), y: new AxisGlide() };
        states.set(target, state);
      }
      if (dx !== 0) state.x.add(dx, now);
      if (dy !== 0) state.y.add(dy, now);
      activeTargets.add(target);
      if (!rafId) {
        rafId = requestAnimationFrame(frame);
      }
    },
    { passive: false, capture: false },
  );

  window.addEventListener("pointerdown", stopAll, { passive: true, capture: true });
  document.addEventListener("visibilitychange", () => {
    if (document.hidden) stopAll();
  });
  const navKeys = new Set([
    "ArrowUp",
    "ArrowDown",
    "PageUp",
    "PageDown",
    "Home",
    "End",
    " ",
  ]);
  window.addEventListener(
    "keydown",
    (event) => {
      if (!navKeys.has(event.key)) return;
      const target = event.target;
      if (
        target instanceof HTMLElement &&
        (target.tagName === "INPUT" ||
          target.tagName === "TEXTAREA" ||
          target.isContentEditable)
      ) {
        return;
      }
      stopAll();
    },
    { passive: true, capture: true },
  );
})();
