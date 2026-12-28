/* eslint-disable react-refresh/only-export-components */
import React, { createContext, useContext, useRef, useCallback, useEffect, useMemo } from "react";
import { getApiUrl } from "../config/env";
import { getAccessToken } from "../utils/tokenService";
import { fetchWithSession } from "../utils/authenticatedFetch";
import { logger } from "../utils/logger";
import { fileUrl, holdFile, isSealedFileId, openFile, type FilePart } from "../e2ee/chat/files";

// Maximum number of cached blob URLs to prevent memory leaks
const MAX_CACHE_SIZE = 100;

/** A cache key of a file of an encrypted message (`sealed:…`, `thumb:sealed:…`): its copies are kept elsewhere. */
function sealedKey(cacheKey: string): [string, FilePart] | null {
  const thumb = cacheKey.startsWith("thumb:");
  const id = thumb ? cacheKey.slice("thumb:".length) : cacheKey;
  return isSealedFileId(id) ? [id, thumb ? "thumb" : "file"] : null;
}

async function openSealed(id: string, part: FilePart): Promise<string> {
  await openFile(id, part);
  const url = fileUrl(id, part);
  if (!url) throw new Error("The file is no longer held");
  return url;
}

interface CacheEntry {
  blobUrl: string;
  lastAccessed: number;
}

interface FileCacheContextType {
  getBlob: (fileId: string) => string | null;
  setBlob: (fileId: string, blobUrl: string) => void;
  hasBlob: (fileId: string) => boolean;
  fetchBlob: (fileId: string) => Promise<string>;
  fetchThumbnail: (fileId: string) => Promise<string>;
  /**
   * Says this entry (a file id, or `thumb:<id>`) is on screen: its blob URL is not revoked until every holder has
   * called the returned release. Held entries do not count against the cache's size limit being met.
   */
  hold: (cacheKey: string) => () => void;
}

const FileCacheContext = createContext<FileCacheContextType | null>(null);

export const useFileCache = () => {
  const context = useContext(FileCacheContext);
  if (!context) {
    throw new Error("useFileCache must be used within FileCacheProvider");
  }
  return context;
};

// Keep old name for backward compatibility
export const useAvatarCache = useFileCache;

interface FileCacheProviderProps {
  children: React.ReactNode;
  maxCacheSize?: number;
}

export const FileCacheProvider: React.FC<FileCacheProviderProps> = ({
  children,
  maxCacheSize = MAX_CACHE_SIZE,
}) => {
  // Use ref to store cache so it doesn't trigger re-renders
  // Now stores CacheEntry with lastAccessed timestamp for LRU eviction
  const cacheRef = useRef<Map<string, CacheEntry>>(new Map());
  // Track in-flight requests to prevent duplicate fetches (race condition fix)
  const pendingRef = useRef<Map<string, Promise<string>>>(new Map());
  // How many mounted elements show each entry (see `hold`)
  const holdersRef = useRef<Map<string, number>>(new Map());

  const hold = useCallback((cacheKey: string) => {
    const sealed = sealedKey(cacheKey);
    if (sealed) return holdFile(...sealed);
    const holders = holdersRef.current;
    holders.set(cacheKey, (holders.get(cacheKey) ?? 0) + 1);
    let released = false;
    return () => {
      if (released) return;
      released = true;
      const left = (holders.get(cacheKey) ?? 1) - 1;
      if (left > 0) holders.set(cacheKey, left);
      else holders.delete(cacheKey);
    };
  }, []);

  /**
   * Evict least recently used entries when cache exceeds max size.
   * Revokes blob URLs to free memory. Never one on screen, nor `added`,
   * whose URL the caller is about to use.
   */
  const evictIfNeeded = useCallback((added: string) => {
    const cache = cacheRef.current;
    if (cache.size <= maxCacheSize) return;

    // Convert to array and sort by lastAccessed (oldest first)
    const entries = Array.from(cache.entries())
      .filter(([key]) => key !== added && !holdersRef.current.has(key))
      .sort(([, a], [, b]) => a.lastAccessed - b.lastAccessed);

    // Evict oldest entries until we're at 80% capacity
    const targetSize = Math.floor(maxCacheSize * 0.8);
    const entriesToRemove = entries.slice(0, cache.size - targetSize);

    for (const [fileId, entry] of entriesToRemove) {
      URL.revokeObjectURL(entry.blobUrl);
      cache.delete(fileId);
    }

    if (entriesToRemove.length > 0) {
      logger.debug(
        'FileCache',
        `Evicted ${entriesToRemove.length} entries, cache size: ${cache.size}`
      );
    }
  }, [maxCacheSize]);

  const getBlob = useCallback((fileId: string): string | null => {
    const sealed = sealedKey(fileId);
    if (sealed) return fileUrl(...sealed);
    const entry = cacheRef.current.get(fileId);
    if (entry) {
      // Update lastAccessed time on access (LRU behavior)
      entry.lastAccessed = Date.now();
      return entry.blobUrl;
    }
    return null;
  }, []);

  const setBlob = useCallback((fileId: string, blobUrl: string) => {
    if (sealedKey(fileId)) return;
    cacheRef.current.set(fileId, {
      blobUrl,
      lastAccessed: Date.now(),
    });
    evictIfNeeded(fileId);
  }, [evictIfNeeded]);

  const hasBlob = useCallback((fileId: string): boolean => {
    const sealed = sealedKey(fileId);
    if (sealed) return fileUrl(...sealed) !== null;
    return cacheRef.current.has(fileId);
  }, []);

  /**
   * Fetch an authenticated file by URL, with cache + in-flight deduplication.
   * Used by both fetchBlob and fetchThumbnail.
   */
  const fetchWithCache = useCallback(async (cacheKey: string, url: string): Promise<string> => {
    // 1. Return cached blob URL if exists
    const cached = cacheRef.current.get(cacheKey);
    if (cached) {
      cached.lastAccessed = Date.now();
      return cached.blobUrl;
    }

    // 2. Return in-flight promise if already fetching (prevents duplicate fetches)
    const pending = pendingRef.current.get(cacheKey);
    if (pending) {
      return pending;
    }

    // 3. Start new fetch and track it
    const fetchPromise = (async () => {
      try {
        if (!getAccessToken()) {
          throw new Error("No authentication token found");
        }

        const response = await fetchWithSession(url);

        if (!response.ok) {
          throw new Error(`Failed to fetch file: ${response.status}`);
        }

        const blob = await response.blob();
        const blobUrl = URL.createObjectURL(blob);

        cacheRef.current.set(cacheKey, {
          blobUrl,
          lastAccessed: Date.now(),
        });

        pendingRef.current.delete(cacheKey);
        evictIfNeeded(cacheKey);
        return blobUrl;
      } catch (error) {
        pendingRef.current.delete(cacheKey);
        throw error;
      }
    })();

    pendingRef.current.set(cacheKey, fetchPromise);
    return fetchPromise;
  }, [evictIfNeeded]);

  const fetchBlob = useCallback(
    (fileId: string) =>
      isSealedFileId(fileId) ? openSealed(fileId, "file") : fetchWithCache(fileId, getApiUrl(`/file/${fileId}`)),
    [fetchWithCache],
  );

  const fetchThumbnail = useCallback(
    (fileId: string) =>
      isSealedFileId(fileId)
        ? openSealed(fileId, "thumb")
        : fetchWithCache(`thumb:${fileId}`, getApiUrl(`/file/${fileId}/thumbnail`)),
    [fetchWithCache],
  );

  // Cleanup: Revoke all blob URLs when provider unmounts
  useEffect(() => {
    // Capture ref values for cleanup
    const cache = cacheRef.current;
    const pending = pendingRef.current;

    return () => {
      cache.forEach((entry) => {
        URL.revokeObjectURL(entry.blobUrl);
      });
      cache.clear();
      pending.clear();
    };
  }, []);

  // Stable identity: every useAuthenticatedFile effect depends on it, so a
  // new object per provider render would restart every file fetch effect.
  const value = useMemo<FileCacheContextType>(
    () => ({ getBlob, setBlob, hasBlob, fetchBlob, fetchThumbnail, hold }),
    [getBlob, setBlob, hasBlob, fetchBlob, fetchThumbnail, hold],
  );

  return (
    <FileCacheContext.Provider value={value}>
      {children}
    </FileCacheContext.Provider>
  );
};

// Keep old name for backward compatibility
export const AvatarCacheProvider = FileCacheProvider;
