import { useEffect, useState } from 'react';
import { useFileCache } from '../contexts/AvatarCacheContext';

/**
 * A video's still: its thumbnail only, as the old `VideoPreview` (the file cache's `fetchThumbnail`, no fallback to
 * the whole file): a missing still leaves the quiet fill and never pulls the video before Play.
 */
export function useVideoPoster(fileId: string, hasThumbnail: boolean | undefined): string | undefined {
  const fileCache = useFileCache();
  const [poster, setPoster] = useState<string | undefined>(undefined);
  useEffect(() => {
    if (!hasThumbnail) return;
    let cancelled = false;
    const release = fileCache.hold(`thumb:${fileId}`);
    fileCache
      .fetchThumbnail(fileId)
      .then((url) => {
        if (!cancelled) setPoster(url);
      })
      .catch(() => undefined);
    return () => {
      cancelled = true;
      release();
    };
  }, [fileId, hasThumbnail, fileCache]);
  return poster;
}
