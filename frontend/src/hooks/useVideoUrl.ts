import { getApiUrl } from '../config/env';

interface VideoUrlResult {
  url: string | null;
  isLoading: boolean;
  refresh: () => void;
}

/**
 * Hook that provides an authenticated video URL: a plain URL, as the browser
 * sends the httpOnly access_token cookie automatically for same-origin requests.
 */
export function useVideoUrl(fileId: string | null): VideoUrlResult {
  return {
    url: fileId ? getApiUrl(`/file/${fileId}`) : null,
    isLoading: false,
    refresh: () => {},
  };
}
