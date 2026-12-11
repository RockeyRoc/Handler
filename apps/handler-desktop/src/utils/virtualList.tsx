import React, { useEffect, useMemo, useRef, useState } from "react";

interface UseVirtualListOptions {
  count: number;
  estimateSize: number;
  overscan?: number;
}

export interface VirtualRange {
  startIndex: number;
  endIndex: number;
  paddingTop: number;
  paddingBottom: number;
  totalHeight: number;
}

export function useVirtualList(
  containerRef: React.RefObject<HTMLElement | null>,
  { count, estimateSize, overscan = 6 }: UseVirtualListOptions
): VirtualRange {
  const [scrollTop, setScrollTop] = useState(0);
  const [viewportHeight, setViewportHeight] = useState(540);

  useEffect(() => {
    const el = containerRef.current;
    if (!el) return;

    const updateSize = () => {
      setViewportHeight(el.clientHeight || 540);
    };
    const onScroll = () => {
      setScrollTop(el.scrollTop);
    };

    updateSize();
    setScrollTop(el.scrollTop);

    el.addEventListener("scroll", onScroll, { passive: true });
    let ro: ResizeObserver | undefined;
    if (typeof ResizeObserver !== "undefined") {
      ro = new ResizeObserver(updateSize);
      ro.observe(el);
    }
    return () => {
      el.removeEventListener("scroll", onScroll);
      ro?.disconnect();
    };
  }, [containerRef]);

  return useMemo(() => {
    if (count <= 0) {
      return {
        startIndex: 0,
        endIndex: -1,
        paddingTop: 0,
        paddingBottom: 0,
        totalHeight: 0,
      };
    }
    const rowH = Math.max(20, estimateSize);
    const totalHeight = count * rowH;
    const rawStart = Math.floor(scrollTop / rowH) - overscan;
    const startIndex = Math.max(0, rawStart);
    const visibleCount = Math.ceil(viewportHeight / rowH) + overscan * 2;
    const endIndex = Math.min(count - 1, startIndex + visibleCount);
    const paddingTop = startIndex * rowH;
    const paddingBottom = Math.max(0, totalHeight - (endIndex + 1) * rowH);
    return {
      startIndex,
      endIndex,
      paddingTop,
      paddingBottom,
      totalHeight,
    };
  }, [count, estimateSize, overscan, scrollTop, viewportHeight]);
}

interface VirtualListProps<T> {
  items: readonly T[];
  estimateSize: number;
  overscan?: number;
  className?: string;
  maxHeightClassName?: string;
  getKey?: (item: T, index: number) => string | number;
  renderItem: (item: T, index: number) => React.ReactNode;
  emptyState?: React.ReactNode;
  followBottom?: boolean;
}

export function VirtualList<T>({
  items,
  estimateSize,
  overscan = 6,
  className = "",
  maxHeightClassName = "h-[460px]",
  getKey,
  renderItem,
  emptyState,
  followBottom = false,
}: VirtualListProps<T>) {
  const containerRef = useRef<HTMLDivElement | null>(null);
  const range = useVirtualList(containerRef, {
    count: items.length,
    estimateSize,
    overscan,
  });

  useEffect(() => {
    if (!followBottom) return;
    const el = containerRef.current;
    if (!el) return;
    el.scrollTop = el.scrollHeight;
  }, [followBottom, items.length]);

  if (items.length === 0 && emptyState) {
    return <>{emptyState}</>;
  }

  const visible: React.ReactNode[] = [];
  for (let i = range.startIndex; i <= range.endIndex; i += 1) {
    const item = items[i];
    if (item === undefined) continue;
    const key = getKey ? getKey(item, i) : i;
    visible.push(
      <React.Fragment key={key}>{renderItem(item, i)}</React.Fragment>
    );
  }

  return (
    <div
      ref={containerRef}
      className={`overflow-y-auto overflow-x-hidden will-change-transform ${maxHeightClassName} ${className}`}
    >
      <div
        style={{
          paddingTop: `${range.paddingTop}px`,
          paddingBottom: `${range.paddingBottom}px`,
        }}
      >
        {visible}
      </div>
    </div>
  );
}
