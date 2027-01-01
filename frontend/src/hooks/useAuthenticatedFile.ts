import { useState, useEffect } from "react";
import { useFileCache } from "../contexts/AvatarCacheContext";
import { isSealedFileId } from "../e2ee/chat/files";
import { getAccessToken } from "../utils/tokenService";
import { fetchWithSession } from "../utils/authenticatedFetch";
import { getApiUrl } from "../config/env";
import { MAX_ORIGINAL_PREVIEW_BYTES } from "../constants/messages";
import type { FileMetadata } from "../types/message.type";

interface FileState {
  /** Which request this state belongs to (see `requestKeyOf`). */
  key: string | null;
  blobUrl: string | null;
  metadata: FileMetadata | null;
  isLoadingBlob: boolean;
  isLoadingMetadata: boolean;
  error: Error | null;
}

const requestKeyOf = (
  fileId: string | null | undefined,
  fetchBlob: boolean,
  fetchMetadata: boolean,
  fetchThumbnail: boolean,
): string | null =>
  fileId
    ? `${fileId}|${fetchBlob ? 1 : 0}|${fetchMetadata ? 1 : 0}|${fetchThumbnail ? 1 : 0}`
    : null;

/**
 * Hook to fetch file metadata and/or blob URL with authentication
 * Uses global cache to prevent duplicate fetches for the same fileId
 * @param fileId - The file ID to fetch
 * @param options - Optional configuration
 * @returns Object with blobUrl, metadata, loading states, and errors
 *
 * With `fetchThumbnail`, `blobUrl` is the thumbnail instead of the
 * original: images show a bounded preview while the full file is fetched
 * only when it is actually opened (the lightbox). If the thumbnail request
 * fails, the hook falls back to the original, so a missing or broken
 * thumbnail never leaves a blank attachment. Only an original whose
 * `originalSize` is known and at most `MAX_ORIGINAL_PREVIEW_BYTES` stands in;
 * otherwise `error` is set and the caller shows a file tile.
 *
 * The starting state for a file id (loading, or an already-cached blob) is
 * derived during render, not set from the effect: the effect only ever
 * updates state after an `await`. Setting state synchronously inside the
 * effect meant every avatar that got its file id during a burst of
 * store-driven (Sync-lane) commits — e.g. 60 `useUser` queries resolving
 * together on a long member list — left a Default-lane update pending after
 * each commit, and React threw "Maximum update depth exceeded" once more
 * than 50 commits in a row did that.
 */
export const useAuthenticatedFile = (
  requested: string | null | undefined,
  options?: {
    fetchBlob?: boolean; // Default: true
    fetchMetadata?: boolean; // Default: false
    fetchThumbnail?: boolean; // Default: false; supersedes fetchBlob, with original fallback
    originalSize?: number; // Bytes; needed for the original to stand in for a thumbnail
  }
) => {
  // A file of an encrypted message is not one to fetch by an id: here it is no file
  const fileId = requested && isSealedFileId(requested) ? null : requested;
  const {
    fetchBlob = true,
    fetchMetadata = false,
    fetchThumbnail = false,
    originalSize,
  } = options || {};
  const originalFits = originalSize !== undefined && originalSize <= MAX_ORIGINAL_PREVIEW_BYTES;
  const fileCache = useFileCache();
  const key = requestKeyOf(fileId, fetchBlob, fetchMetadata, fetchThumbnail);

  const startState = (): FileState => {
    // A thumbnail already in the cache (stored under `thumb:<id>`) renders at
    // once, like a cached original does.
    const cachedUrl = !fileId
      ? null
      : fetchThumbnail
        ? fileCache.getBlob(`thumb:${fileId}`)
        : fetchBlob
          ? fileCache.getBlob(fileId)
          : null;
    return {
      key,
      blobUrl: cachedUrl,
      metadata: null,
      isLoadingBlob: !!fileId && (fetchBlob || fetchThumbnail) && !cachedUrl,
      isLoadingMetadata: !!fileId && fetchMetadata,
      error: null,
    };
  };

  const [storedState, setState] = useState<FileState>(startState);

  // New request: reset during render ("adjusting state when a prop
  // changes"). React re-renders this component immediately, before
  // committing, so this schedules no separate update.
  let state = storedState;
  if (storedState.key !== key) {
    state = startState();
    setState(state);
  }

  useEffect(() => {
    if (!fileId) return;

    let isCancelled = false;
    // Only apply an update while this request is still the current one.
    const update = (patch: Partial<FileState>) => {
      if (isCancelled) return;
      setState(prev => {
        if (prev.key !== key) return prev;
        const changed = (Object.keys(patch) as (keyof FileState)[]).some(k => prev[k] !== patch[k]);
        return changed ? { ...prev, ...patch } : prev;
      });
    };

    // Held while this component shows it, so the cache does not revoke the URL under it.
    const releases: Array<() => void> = [];
    if (fetchThumbnail) releases.push(fileCache.hold(`thumb:${fileId}`));
    else if (fetchBlob) releases.push(fileCache.hold(fileId));

    const fetchData = async () => {
      try {
        if (fetchThumbnail) {
          const url = await fileCache.fetchThumbnail(fileId).catch(async (thumbnailError: unknown) => {
            if (!originalFits) throw thumbnailError;
            // The original stands in: hold that one too (unless this request is already over).
            if (!isCancelled) releases.push(fileCache.hold(fileId));
            return fileCache.getBlob(fileId) ?? (await fileCache.fetchBlob(fileId));
          });
          update({ blobUrl: url, isLoadingBlob: false });
        } else if (fetchBlob) {
          // Fetch blob using centralized fetchBlob (handles caching and deduplication)
          const url = fileCache.getBlob(fileId) ?? (await fileCache.fetchBlob(fileId));
          update({ blobUrl: url, isLoadingBlob: false });
        }

        // Fetch metadata if requested
        if (fetchMetadata) {
          if (!getAccessToken()) {
            throw new Error("No authentication token found");
          }

          const metadataResponse = await fetchWithSession(getApiUrl(`/file/${fileId}/metadata`));

          if (!metadataResponse.ok) {
            throw new Error(`Failed to fetch metadata: ${metadataResponse.status}`);
          }

          const metadataData = await metadataResponse.json();
          update({ metadata: metadataData, isLoadingMetadata: false });
        }
      } catch (err) {
        const error = err instanceof Error ? err : new Error("Failed to fetch file");
        update({ blobUrl: null, metadata: null, isLoadingBlob: false, isLoadingMetadata: false, error });
      }
    };

    fetchData();

    return () => {
      isCancelled = true;
      releases.forEach((release) => release());
    };
  }, [key, fileId, fetchBlob, fetchMetadata, fetchThumbnail, originalFits, fileCache]);

  return {
    blobUrl: state.blobUrl,
    metadata: state.metadata,
    isLoading: state.isLoadingBlob || state.isLoadingMetadata,
    isLoadingBlob: state.isLoadingBlob,
    isLoadingMetadata: state.isLoadingMetadata,
    error: state.error,
  };
};

// Backward compatibility alias - delegates to useAuthenticatedFile with cache
export const useAuthenticatedImage = (fileId: string | null | undefined) => {
  return useAuthenticatedFile(fileId, { fetchBlob: true, fetchMetadata: false });
};
