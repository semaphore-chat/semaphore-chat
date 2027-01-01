/**
 * Opening a message's file from the chat. Only a raster picture of a known type opens (in the chat's viewer,
 * `viewableImages`, or a new tab); every other file, whatever its name says, is downloaded and never shown as a page.
 * The decision is made from the type the server reported for the file. A download is the browser's own, by the
 * file's address (`utils/fileDownload`), so its size does not matter; a small picture is fetched with the reader's
 * token (the shared file cache) and the tab gets a copy of the bytes labelled with exactly that type.
 *
 * A file of an encrypted message (`sealed:…`) has no address: it is never shown in a tab, only in the chat or saved
 * from its decrypted copy.
 *
 * The opener is one stable object for the whole list (it goes into the rows' shared context): which files are on
 * their way is read per file through `useAttachmentBusy`, so one download re-renders only its own tile.
 */
import { useEffect, useRef, useState, useSyncExternalStore } from 'react';
import { useFileCache } from '../../contexts/AvatarCacheContext';
import { getApiUrl } from '../../config/env';
import { MAX_ORIGINAL_PREVIEW_BYTES } from '../../constants/messages';
import { showNotice } from '../../contexts/noticeChannel';
import { isSealedFileId, openFile, refOf } from '../../e2ee/chat/files';
import { ensureFileReachable, saveFile } from '../../utils/fileDownload';
import { logger } from '../../utils/logger';
import { dropSharedFile, saveFile as saveBytes } from '../../utils/saveFile';
import { TAP_SAVE_AGAIN } from './encryptionWords';
import { viewerImages } from './messageRowModel';

/** The picture types a tab may show (raster only, as the old chat draws BMP too). Anything else (SVG, HTML, PDF, unknown) is downloaded. */
export const VIEWABLE_IMAGE_TYPES: readonly string[] = ['image/png', 'image/jpeg', 'image/gif', 'image/webp', 'image/avif', 'image/bmp'];

/** What pressing a file does, from the type the server reported: show it in a tab, or download it. */
export function attachmentAction(mimeType: string | null | undefined): 'open' | 'download' {
  const type = (mimeType ?? '').split(';')[0].trim().toLowerCase();
  return VIEWABLE_IMAGE_TYPES.includes(type) ? 'open' : 'download';
}

/**
 * The pictures a viewer may draw: `viewerImages` narrowed to the raster types the attachment opener
 * allows on screen (`VIEWABLE_IMAGE_TYPES`). Any other picture type is downloaded, never drawn as a whole file. The
 * chat's tile opens the viewer only for a file in this list, so tile and viewer agree.
 */
export function viewableImages<T extends { mimeType?: string | null; fileType?: string | null }>(
  attachments: readonly T[] | null | undefined,
): T[] {
  // A picture by both counts (the server's kind, which draws the tile, and the type): tile and viewer agree.
  return viewerImages(attachments).filter((a) => attachmentAction(a.mimeType) === 'open' && (a.fileType == null || a.fileType === 'IMAGE'));
}

export interface AttachmentFile {
  id: string;
  name: string;
  /** The type the server reported for the file. */
  mimeType: string;
  /** In bytes, when known. A picture too large to hold in memory is shown from its address. */
  size?: number | null;
}

/** Whether a picture is too large to be copied into memory (it is drawn from its address instead). */
export function isLargeFile(size: number | null | undefined): boolean {
  return (size ?? 0) > MAX_ORIGINAL_PREVIEW_BYTES;
}

/** How long a typed copy shown in a tab is kept at most before its address is revoked (the tab keeps its page). */
export const TYPED_URL_LIFETIME_MS = 60_000;

export interface AttachmentOpener {
  open(file: AttachmentFile): void;
  /** Downloads the file, whatever its type. */
  download(file: AttachmentFile): void;
  /** Whether the file's open or download is on its way. */
  isBusy(id: string): boolean;
  subscribe(listener: () => void): () => void;
}

/** Whether `id`'s open or download is on its way; re-renders only when that file's state changes. */
export function useAttachmentBusy(opener: AttachmentOpener, id: string): boolean {
  return useSyncExternalStore(
    opener.subscribe,
    () => opener.isBusy(id),
    () => false,
  );
}

export function useAttachmentOpener(onError?: (message: string) => void): AttachmentOpener {
  const cache = useFileCache();
  const cacheRef = useRef(cache);
  cacheRef.current = cache;
  const onErrorRef = useRef(onError);
  onErrorRef.current = onError;

  const [{ opener, dispose }] = useState(() => {
    const busy = new Set<string>();
    // The typed copies shown in tabs, each revoked after a bounded delay (the tab has long loaded it by then; a load
    // event cannot be watched, the navigation replaces the tab's window) or when the screen goes away, so opening
    // many pictures does not keep their bytes alive.
    const typedUrls = new Map<string, ReturnType<typeof setTimeout>>();
    const revoke = (url: string) => {
      const timer = typedUrls.get(url);
      if (timer === undefined) return;
      clearTimeout(timer);
      typedUrls.delete(url);
      URL.revokeObjectURL(url);
    };
    const listeners = new Set<() => void>();
    const notify = () => listeners.forEach((listener) => listener());
    const setBusy = (id: string, on: boolean) => {
      if (on) busy.add(id);
      else busy.delete(id);
      notify();
    };
    /** Marks the file busy while `work` runs; a failure closes `tab` and is reported. */
    const run = (id: string, failure: string, tab: Window | null, work: () => Promise<void>) => {
      setBusy(id, true);
      void (async () => {
        try {
          await work();
        } catch (error: unknown) {
          tab?.close();
          logger.warn('[chat] could not open a file', error);
          onErrorRef.current?.(failure);
        } finally {
          setBusy(id, false);
        }
      })();
    };
    // Saves waiting for their file: given up when the screen goes away
    const saves = new Set<AbortController>();
    const saveSealed = async (id: string, name: string) => {
      const abort = new AbortController();
      saves.add(abort);
      let outcome;
      try {
        outcome = await saveBytes(id, name, () => openFile(id, 'file', { signal: abort.signal, press: true }));
      } catch (error) {
        if (abort.signal.aborted) return;
        throw error;
      } finally {
        saves.delete(abort);
      }
      if (outcome !== 'tap-again') return;
      // Forgotten while the share sheet was asked for: nothing is kept for a next tap
      if (refOf(id)) showNotice(TAP_SAVE_AGAIN, 'info');
      else dropSharedFile(id);
    };
    const download = ({ id, name }: AttachmentFile) => {
      // A second press while the first is on its way would download it twice.
      if (busy.has(id)) return;
      run(id, `Couldn't download ${name}`, null, () => (isSealedFileId(id) ? saveSealed(id, name) : saveFile(id, name)));
    };
    const opener: AttachmentOpener = {
      isBusy: (id) => busy.has(id),
      subscribe: (listener) => {
        listeners.add(listener);
        return () => listeners.delete(listener);
      },
      download,
      open: (file) => {
        const { id, name, mimeType, size } = file;
        if (isSealedFileId(id) || attachmentAction(mimeType) === 'download') return download(file);
        // A tab opened after an await is a blocked pop-up: open it inside the press, point it at the file later.
        const tab = window.open('', '_blank');
        // Cut the tab's way back to the app at once, before any wait: whatever the tab shows never gets an opener.
        if (tab !== null) tab.opener = null;
        // Without a tab the picture is downloaded.
        if (tab === null) return download(file);
        const fileCache = cacheRef.current;
        run(id, `Couldn't open ${name}`, tab, async () => {
          if (isLargeFile(size)) {
            // The server serves it with its stored type (the one reported), `nosniff` and a sandbox policy.
            await ensureFileReachable(id);
            tab.location.href = getApiUrl(`/file/${id}`);
            return;
          }
          const url = fileCache.getBlob(id) ?? (await fileCache.fetchBlob(id));
          // A copy labelled with exactly the reported (allow-listed) type, whatever the response said.
          const bytes = await (await fetch(url)).blob();
          const typed = URL.createObjectURL(new Blob([bytes], { type: mimeType.split(';')[0].trim().toLowerCase() }));
          typedUrls.set(
            typed,
            setTimeout(() => revoke(typed), TYPED_URL_LIFETIME_MS),
          );
          tab.location.href = typed;
        });
      },
    };
    const dispose = () => {
      [...typedUrls.keys()].forEach(revoke);
      saves.forEach((save) => save.abort());
    };
    return { opener, dispose };
  });
  useEffect(() => dispose, [dispose]);

  // The same object on every render.
  return opener;
}
