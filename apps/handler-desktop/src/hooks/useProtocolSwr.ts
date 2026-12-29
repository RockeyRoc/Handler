import { useCallback, useEffect, useRef, useState } from "react";

/**
 * UI-1 Zero-Flicker SWR Single-Source Cache Hook.
 *
 * Switching between Hosts / Agents / Arsenal / KB / Projects immediately renders cached
 * protocol data and revalidates in the background — eliminating full-screen black flashes.
 */
const swrStore = new Map<string, { data: unknown; updatedAt: number }>();

export interface SwrResult<T> {
  data: T | undefined;
  isLoading: boolean;
  isRevalidating: boolean;
  error: string | null;
  refresh: () => Promise<void>;
}

export function useProtocolSwr<T>(
  key: string | null,
  fetcher: () => Promise<T>,
  fallbackData?: T,
): SwrResult<T> {
  const cached = key ? (swrStore.get(key)?.data as T | undefined) : undefined;
  const [data, setData] = useState<T | undefined>(cached ?? fallbackData);
  const [isRevalidating, setIsRevalidating] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const fetcherRef = useRef(fetcher);
  fetcherRef.current = fetcher;

  const refresh = useCallback(async () => {
    if (!key) return;
    setIsRevalidating(true);
    setError(null);
    try {
      const fresh = await fetcherRef.current();
      swrStore.set(key, { data: fresh, updatedAt: Date.now() });
      setData(fresh);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setIsRevalidating(false);
    }
  }, [key]);

  useEffect(() => {
    if (!key) return;
    const hit = swrStore.get(key);
    if (hit !== undefined) {
      setData(hit.data as T);
    }
    void refresh();
  }, [key, refresh]);

  return {
    data,
    isLoading: data === undefined && isRevalidating,
    isRevalidating,
    error,
    refresh,
  };
}

/**
 * Display-layer relative path formatter (`design-v0-9-0.md` §7.1.4):
 * Converts workspace root prefixes into `./` for quiet UI presentation while keeping full path on hover.
 */
export function relativizeWorkspacePath(fullPath: string, workspaceRoot?: string | null): string {
  if (!fullPath) return "";
  const normFull = fullPath.replace(/\\/g, "/");
  if (!workspaceRoot) return normFull;
  const normRoot = workspaceRoot.replace(/\\/g, "/").replace(/\/+$/, "");
  if (normRoot && normFull.toLowerCase().startsWith(`${normRoot.toLowerCase()}/`)) {
    return `./${normFull.slice(normRoot.length + 1)}`;
  }
  return normFull;
}

/**
 * Optional display-only Demo Mask (`design-v0-9-0.md` §7.5):
 * Masks local usernames, drive paths, and hostnames solely in the UI render layer without mutating data.
 */
export function applyDemoMask(raw: string, enabled: boolean): string {
  if (!enabled || !raw) return raw;
  return raw
    .replace(/[A-Za-z]:\\Users\\[^\\/\s]+/g, "C:\\Users\\<user>")
    .replace(/\/home\/[^/\s]+/g, "/home/<user>")
    .replace(/\/Users\/[^/\s]+/g, "/Users/<user>")
    .replace(/\b(?:\d{1,3}\.){3}\d{1,3}\b/g, "10.0.x.x");
}
