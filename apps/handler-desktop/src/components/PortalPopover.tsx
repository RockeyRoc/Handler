import React, { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";

interface PortalPopoverProps {
  open: boolean;
  anchorRef: React.RefObject<HTMLElement | null>;
  onClose: () => void;
  placement?:
    | "auto"
    | "top-start"
    | "top-end"
    | "bottom-start"
    | "bottom-end"
    | "right-start";
  offset?: number;
  className?: string;
  onResolvedDirection?: (dir: "up" | "down") => void;
  children: React.ReactNode;
}

/**
 * Viewport-aware Portal popover rendered into `document.body` so menus
 * are never clipped by ancestor `overflow-hidden` or window boundaries.
 */
export const PortalPopover: React.FC<PortalPopoverProps> = ({
  open,
  anchorRef,
  onClose,
  placement = "top-start",
  offset = 8,
  className = "",
  onResolvedDirection,
  children,
}) => {
  const panelRef = useRef<HTMLDivElement>(null);
  const [coords, setCoords] = useState<{
    top: number;
    left: number;
    maxHeight: number;
    ready: boolean;
  }>({ top: 0, left: 0, maxHeight: 520, ready: false });

  const updatePosition = useCallback(() => {
    const anchor = anchorRef.current;
    if (!anchor) return;
    const rect = anchor.getBoundingClientRect();
    const panelEl = panelRef.current;
    const panelW = panelEl?.offsetWidth || 260;
    const panelH = panelEl?.offsetHeight || 220;
    const vw = window.innerWidth;
    const vh = window.innerHeight;
    const margin = 12;

    let left = rect.left;
    let top = rect.bottom + offset;
    let resolvedDir: "up" | "down" = "down";

    if (placement === "auto") {
      const spaceAbove = rect.top - margin - offset;
      const spaceBelow = vh - rect.bottom - margin - offset;
      const neededH = Math.max(panelH, 240);
      const openUp = spaceBelow < neededH && spaceAbove > spaceBelow;
      if (openUp) {
        resolvedDir = "up";
        top = rect.top - panelH - offset;
      } else {
        resolvedDir = "down";
        top = rect.bottom + offset;
      }
    } else if (placement === "top-start" || placement === "top-end") {
      resolvedDir = "up";
      if (placement === "top-end") {
        left = rect.right - panelW;
      }
      top = rect.top - panelH - offset;
      if (top < margin) {
        const spaceBelow = vh - rect.bottom - margin - offset;
        const spaceAbove = rect.top - margin - offset;
        if (spaceBelow > spaceAbove) {
          top = rect.bottom + offset;
          resolvedDir = "down";
        } else {
          top = margin;
        }
      }
    } else if (placement === "bottom-end") {
      left = rect.right - panelW;
      top = rect.bottom + offset;
    } else if (placement === "right-start") {
      left = rect.right + offset;
      top = rect.top;
    } else {
      top = rect.bottom + offset;
    }

    if (left + panelW > vw - margin) {
      left = Math.max(margin, vw - panelW - margin);
    }
    if (left < margin) {
      left = margin;
    }
    if (top + panelH > vh - margin && placement !== "top-start" && placement !== "top-end" && placement !== "auto") {
      const flipped = rect.top - panelH - offset;
      if (flipped >= margin) {
        top = flipped;
        resolvedDir = "up";
      } else {
        top = Math.max(margin, vh - panelH - margin);
      }
    }
    if (top + panelH > vh - margin) {
      top = Math.max(margin, vh - panelH - margin);
    }
    if (top < margin) {
      top = margin;
    }

    const maxH = Math.max(180, Math.min(560, Math.floor(vh * 0.72), vh - top - margin));
    const rTop = Math.round(top);
    const rLeft = Math.round(left);
    onResolvedDirection?.(resolvedDir);
    setCoords((prev) =>
      prev.ready && prev.top === rTop && prev.left === rLeft && prev.maxHeight === maxH
        ? prev
        : { top: rTop, left: rLeft, maxHeight: maxH, ready: true },
    );
  }, [anchorRef, placement, offset, onResolvedDirection]);

  useLayoutEffect(() => {
    if (!open || !anchorRef.current) {
      setCoords((prev) => (prev.ready ? { ...prev, ready: false } : prev));
      return;
    }

    updatePosition();
    const ro =
      typeof ResizeObserver !== "undefined" && panelRef.current
        ? new ResizeObserver(() => updatePosition())
        : null;
    if (ro && panelRef.current) {
      ro.observe(panelRef.current);
    }
    window.addEventListener("resize", updatePosition);
    window.addEventListener("scroll", updatePosition, true);
    return () => {
      ro?.disconnect();
      window.removeEventListener("resize", updatePosition);
      window.removeEventListener("scroll", updatePosition, true);
    };
  }, [open, anchorRef, updatePosition]);

  useEffect(() => {
    if (!open) return;
    const onMouseDown = (e: MouseEvent) => {
      const target = e.target as Node;
      if (
        panelRef.current?.contains(target) ||
        anchorRef.current?.contains(target)
      ) {
        return;
      }
      onClose();
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        onClose();
      }
    };
    document.addEventListener("mousedown", onMouseDown);
    document.addEventListener("keydown", onKeyDown);
    return () => {
      document.removeEventListener("mousedown", onMouseDown);
      document.removeEventListener("keydown", onKeyDown);
    };
  }, [open, anchorRef, onClose]);

  if (!open) return null;

  return createPortal(
    <div
      ref={panelRef}
      style={{
        position: "fixed",
        top: coords.top,
        left: coords.left,
        maxHeight: coords.maxHeight,
        zIndex: 320,
        visibility: coords.ready ? "visible" : "hidden",
      }}
      className={`${coords.ready ? "animate-popover-in" : ""} ${className}`}
    >
      {children}
    </div>,
    document.body,
  );
};
