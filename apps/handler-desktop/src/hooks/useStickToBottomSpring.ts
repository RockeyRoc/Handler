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
  const programmaticRef = useRef(false);

  const stopSpring = useCallback(() => {
    if (rafRef.current !== null) {
      cancelAnimationFrame(rafRef.current);
      rafRef.current = null;
    }
    velocityRef.current = 0;
  }, []);

  const disengage = useCallback(() => {
    if (stickyRef.current) {
      stickyRef.current = false;
      setIsSticky(false);
    }
    stopSpring();
  }, [stopSpring]);

  const animateToBottom = useCallback(() => {
    stopSpring();
    const step = () => {
      const el = containerRef.current;
      if (!el || !stickyRef.current) {
        rafRef.current = null;
        return;
      }
      const target = Math.max(0, el.scrollHeight - el.clientHeight);
      const diff = target - el.scrollTop;
      if (Math.abs(diff) <= 0.75 && Math.abs(velocityRef.current) <= 0.5) {
        programmaticRef.current = true;
        el.scrollTop = target;
        rafRef.current = null;
        velocityRef.current = 0;
        return;
      }
      const force = diff * stiffness;
      const accel = force / mass;
      velocityRef.current = (velocityRef.current + accel) * damping;
      programmaticRef.current = true;
      el.scrollTop = Math.min(target, el.scrollTop + velocityRef.current + diff * 0.14);
      rafRef.current = requestAnimationFrame(step);
    };
    rafRef.current = requestAnimationFrame(step);
  }, [damping, mass, stiffness, stopSpring]);

  const scrollToBottom = useCallback(() => {
    stickyRef.current = true;
    setIsSticky(true);
    animateToBottom();
  }, [animateToBottom]);

  useEffect(() => {
    const el = containerRef.current;
    if (!el) return;

    const onWheel = (e: WheelEvent) => {
      if (e.deltaY < 0) {
        disengage();
      }
    };

    const onPointerDown = (e: PointerEvent) => {
      const rect = el.getBoundingClientRect();
      // Scrollbar track click or drag near right edge -> release lock immediately
      if (e.clientX >= rect.right - 16) {
        disengage();
      }
    };

    const onScroll = () => {
      if (programmaticRef.current) {
        programmaticRef.current = false;
        return;
      }
      const dist = el.scrollHeight - el.clientHeight - el.scrollTop;
      if (dist > bottomThresholdPx) {
        disengage();
      } else if (!stickyRef.current && dist <= bottomThresholdPx * 0.6) {
        const sel = window.getSelection()?.toString() ?? "";
        if (!sel) {
          stickyRef.current = true;
          setIsSticky(true);
        }
      }
    };

    el.addEventListener("wheel", onWheel, { passive: true });
    el.addEventListener("pointerdown", onPointerDown, { passive: true });
    el.addEventListener("scroll", onScroll, { passive: true });
    return () => {
      el.removeEventListener("wheel", onWheel);
      el.removeEventListener("pointerdown", onPointerDown);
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
    if (stickyRef.current) {
      animateToBottom();
    }
  }, [dependencyKey, animateToBottom, disengage]);

  return {
    scrollRef: containerRef,
    isSticky,
    scrollToBottom,
  };
}
