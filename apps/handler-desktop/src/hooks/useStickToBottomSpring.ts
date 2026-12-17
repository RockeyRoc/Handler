import { useCallback, useEffect, useRef, useState } from "react";

interface StickToBottomOptions {
  /** Threshold distance (px) from bottom where auto-follow engages. Default: 70px (ClawsGO). */
  bottomThresholdPx?: number;
  /** Spring damping ratio. Default: 0.7 */
  damping?: number;
  /** Spring stiffness coefficient. Default: 0.05 */
  stiffness?: number;
  /** Spring virtual mass. Default: 1.25 */
  mass?: number;
  /** Content version/length signal triggering smooth spring chase when pinned. */
  dependencyKey: unknown;
}

/**
 * ClawsGO-parity RAF spring auto-follow hook with instant user escape lock.
 * Interrupts immediately on upward wheel, scrollbar drag, or active text selection.
 */
export function useStickToBottomSpring<T extends HTMLElement>({
  bottomThresholdPx = 70,
  damping = 0.7,
  stiffness = 0.05,
  mass = 1.25,
  dependencyKey,
}: StickToBottomOptions) {
  const containerRef = useRef<T>(null);
  const [isSticky, setIsSticky] = useState(true);
  const stickyRef = useRef(true);
  const velocityRef = useRef(0);
  const rafRef = useRef<number | null>(null);
  const programmaticTargetRef = useRef<number | null>(null);
  const lastScrollTopRef = useRef(0);
  const userEscapedUntilRef = useRef(0);
  const touchStartYRef = useRef<number | null>(null);

  const stopSpring = useCallback(() => {
    if (rafRef.current !== null) {
      cancelAnimationFrame(rafRef.current);
      rafRef.current = null;
    }
    velocityRef.current = 0;
    programmaticTargetRef.current = null;
  }, []);

  const disengage = useCallback(() => {
    userEscapedUntilRef.current = Date.now() + 500;
    if (stickyRef.current) {
      stickyRef.current = false;
      setIsSticky(false);
    }
    stopSpring();
  }, [stopSpring]);

  const animateToBottom = useCallback(() => {
    if (!stickyRef.current || Date.now() < userEscapedUntilRef.current) {
      return;
    }
    stopSpring();
    const step = () => {
      const el = containerRef.current;
      if (!el || !stickyRef.current || Date.now() < userEscapedUntilRef.current) {
        rafRef.current = null;
        programmaticTargetRef.current = null;
        return;
      }
      const target = Math.max(0, el.scrollHeight - el.clientHeight);
      const diff = target - el.scrollTop;
      if (Math.abs(diff) <= 0.75 && Math.abs(velocityRef.current) <= 0.5) {
        programmaticTargetRef.current = target;
        el.scrollTop = target;
        lastScrollTopRef.current = el.scrollTop;
        rafRef.current = null;
        velocityRef.current = 0;
        return;
      }
      const force = diff * stiffness;
      const accel = force / mass;
      velocityRef.current = (velocityRef.current + accel) * damping;
      const nextTop = Math.min(target, el.scrollTop + velocityRef.current + diff * 0.14);
      programmaticTargetRef.current = nextTop;
      el.scrollTop = nextTop;
      lastScrollTopRef.current = el.scrollTop;
      rafRef.current = requestAnimationFrame(step);
    };
    rafRef.current = requestAnimationFrame(step);
  }, [damping, mass, stiffness, stopSpring]);

  const scrollToBottom = useCallback(() => {
    userEscapedUntilRef.current = 0;
    stickyRef.current = true;
    setIsSticky(true);
    animateToBottom();
  }, [animateToBottom]);

  useEffect(() => {
    const el = containerRef.current;
    if (!el) return;
    lastScrollTopRef.current = el.scrollTop;

    const onWheel = (e: WheelEvent) => {
      if (e.deltaY < 0) {
        disengage();
      }
    };

    const onTouchStart = (e: TouchEvent) => {
      touchStartYRef.current = e.touches[0]?.clientY ?? null;
    };

    const onTouchMove = (e: TouchEvent) => {
      const curY = e.touches[0]?.clientY;
      if (touchStartYRef.current !== null && curY !== undefined && curY > touchStartYRef.current + 4) {
        disengage();
      }
    };

    const onPointerDown = (e: PointerEvent) => {
      const rect = el.getBoundingClientRect();
      // Scrollbar track click or drag near right edge -> release lock immediately
      if (e.clientX >= rect.right - 24) {
        disengage();
      }
    };

    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "PageUp" || e.key === "ArrowUp" || e.key === "Home") {
        disengage();
      }
    };

    const onScroll = () => {
      const currentTop = el.scrollTop;
      const prevTop = lastScrollTopRef.current;
      lastScrollTopRef.current = currentTop;

      // Any upward scroll movement ALWAYS belongs to the user — disengage immediately even mid-RAF
      if (currentTop < prevTop - 2) {
        disengage();
        return;
      }

      if (
        programmaticTargetRef.current !== null &&
        Math.abs(currentTop - programmaticTargetRef.current) <= 2
      ) {
        programmaticTargetRef.current = null;
        return;
      }
      programmaticTargetRef.current = null;

      const dist = el.scrollHeight - el.clientHeight - currentTop;
      if (dist > bottomThresholdPx) {
        disengage();
      } else if (
        !stickyRef.current &&
        dist <= 12 &&
        currentTop > prevTop &&
        Date.now() >= userEscapedUntilRef.current
      ) {
        const sel = window.getSelection()?.toString() ?? "";
        if (!sel) {
          stickyRef.current = true;
          setIsSticky(true);
        }
      }
    };

    el.addEventListener("wheel", onWheel, { passive: true });
    el.addEventListener("touchstart", onTouchStart, { passive: true });
    el.addEventListener("touchmove", onTouchMove, { passive: true });
    el.addEventListener("pointerdown", onPointerDown, { passive: true });
    el.addEventListener("keydown", onKeyDown, { passive: true });
    el.addEventListener("scroll", onScroll, { passive: true });
    return () => {
      el.removeEventListener("wheel", onWheel);
      el.removeEventListener("touchstart", onTouchStart);
      el.removeEventListener("touchmove", onTouchMove);
      el.removeEventListener("pointerdown", onPointerDown);
      el.removeEventListener("keydown", onKeyDown);
      el.removeEventListener("scroll", onScroll);
      stopSpring();
    };
  }, [bottomThresholdPx, disengage, stopSpring]);

  useEffect(() => {
    const sel = window.getSelection()?.toString() ?? "";
    if (sel.length > 0) {
      disengage();
      return;
    }
    if (stickyRef.current && Date.now() >= userEscapedUntilRef.current) {
      animateToBottom();
    }
  }, [dependencyKey, animateToBottom, disengage]);

  return {
    scrollRef: containerRef,
    isSticky,
    scrollToBottom,
  };
}
