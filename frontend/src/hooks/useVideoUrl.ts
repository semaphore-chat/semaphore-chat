import { getApiUrl } from '../config/env';

/**
 * A file's own URL, for what streams it (video, audio, a large picture): a plain URL, as the browser sends the httpOnly
 * access_token cookie automatically for same-origin requests.
 */
export function useVideoUrl(fileId: string | null): string | null {
  return fileId ? getApiUrl(`/file/${fileId}`) : null;
}
