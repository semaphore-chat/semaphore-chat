import { getApiUrl } from '../config/env';
import { isSealedFileId } from '../e2ee/chat/files';

/**
 * A file's own URL, for what streams it (video, audio, a large picture): a plain URL, as the browser sends the httpOnly
 * access_token cookie automatically for same-origin requests.
 */
export function useVideoUrl(fileId: string | null): string | null {
  // A file of an encrypted message has no address: it is opened here (e2ee/chat/files)
  return fileId && !isSealedFileId(fileId) ? getApiUrl(`/file/${fileId}`) : null;
}
