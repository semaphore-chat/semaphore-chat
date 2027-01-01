/**
 * A file of an encrypted message. A thumbnail, and a picture up to `MAX_ORIGINAL_PREVIEW_BYTES` without one, loads
 * by itself while its row is near the screen; anything else only when pressed, and audio and video play only after a
 * press since the row appeared. It is shown in place only if its bytes are what was claimed (`e2ee/chat/fileTypes`);
 * else it is saved. The box stays the same while it loads or fails.
 */
import { useEffect, useState, type JSX, type RefObject } from 'react';
import { AttachmentTile, type AttachmentTileProps } from '../../../../kit';
import { MAX_ORIGINAL_PREVIEW_BYTES } from '../../../../constants/messages';
import * as words from '../../../../data/chat/encryptionWords';
import type { AttachmentView } from '../../../../data/chat/messageRowModel';
import { useAttachmentBusy, type AttachmentOpener } from '../../../../data/chat/useAttachmentOpener';
import { useSealedFile } from '../../../../data/chat/useSealedFile';
import { keepFiles, type SealedFileFailure } from '../../../../e2ee/chat/files';
import { claimedKind } from '../../../../e2ee/chat/fileTypes';
import type { Message } from '../../../../types/message.type';

const FAILURES: Record<SealedFileFailure, string> = {
  damaged: words.FILE_DAMAGED,
  missing: words.FILE_GONE,
  network: words.FILE_NOT_LOADED,
};

/** How far beyond the screen a row counts as near it. */
const NEAR = '400px 0px';

/** Whether the row is on or near the screen. Always where that can't be asked. */
function useNearScreen(row: RefObject<HTMLElement | null>): boolean {
  const [near, setNear] = useState(() => typeof IntersectionObserver === 'undefined');
  useEffect(() => {
    if (typeof IntersectionObserver === 'undefined' || !row.current) return;
    const observer = new IntersectionObserver(
      (entries) => setNear(entries[entries.length - 1].isIntersecting),
      // `scrollMargin` reaches beyond the list's own scroller where the browser has it
      { rootMargin: NEAR, scrollMargin: NEAR } as IntersectionObserverInit,
    );
    observer.observe(row.current);
    return () => observer.disconnect();
  }, [row]);
  return near;
}

interface SealedAttachmentProps {
  file: AttachmentView;
  /** The row's message, for the refs it holds. */
  message?: Pick<Message, 'id' | 'sealedFiles'>;
  row: RefObject<HTMLElement | null>;
  opener: AttachmentOpener;
  /** A device with a mouse: it says "Click". */
  pointerFirst: boolean;
  /** Opens the full-size viewer at this picture. */
  onView: () => void;
}

export function SealedAttachment({ file, message, row, opener, pointerFirst, onView }: SealedAttachmentProps): JSX.Element {
  const messageId = message?.id;
  const refs = message?.sealedFiles;
  // Before the loads below, which need the ref
  useEffect(() => {
    if (messageId !== undefined && refs) keepFiles(messageId, refs);
  }, [messageId, refs]);
  const kind = claimedKind(file.mimeType);
  const boxed = kind === 'image' || kind === 'video';
  const large = file.size > MAX_ORIGINAL_PREVIEW_BYTES;
  const near = useNearScreen(row);
  const thumb = useSealedFile(file.id, 'thumb', boxed && near && file.hasThumbnail);
  const still = thumb.status === 'ready' ? thumb.url : undefined;
  // Stays once it failed: a retry of the thumbnail does not call off the whole file
  const [lost, setLost] = useState(false);
  if (thumb.status === 'failed' && !lost) setLost(true);
  const noThumb = !file.hasThumbnail || lost;
  const [asked, setAsked] = useState(false);
  const [again, setAgain] = useState(0);
  const full = useSealedFile(file.id, 'file', asked || (kind === 'image' && near && noThumb && !large), {
    press: asked,
    again,
  });
  const busy = useAttachmentBusy(opener, file.id);

  const base = { name: file.name, detail: file.detail, width: file.width, height: file.height };
  const save = () => opener.download({ id: file.id, name: file.name, mimeType: file.mimeType, size: file.size });
  const load = () => setAsked(true);
  const press = pointerFirst ? words.CLICK_TO_LOAD : words.TAP_TO_LOAD;
  /** The tile with words in place of what it would show, in the same box. */
  const say = (note: string, more: Partial<AttachmentTileProps> = {}) => (
    <AttachmentTile {...base} kind={kind} note={note} {...more} />
  );
  const sized = boxed ? `${file.name} · ${file.detail}` : file.detail;

  // The thumbnail stands for the picture; the viewer opens the whole file
  if (kind === 'image' && still !== undefined) return <AttachmentTile {...base} kind="image" src={still} onOpen={onView} />;

  if (full.status === 'loading') {
    return say(`${words.LOADING} ${Math.floor(full.progress * 100)}%`, { busy: true, onOpen: load });
  }
  if (full.status === 'failed') {
    const retry = () => {
      // A file tile saves what it loads
      if (kind === 'file') return save();
      setAsked(true);
      setAgain((count) => count + 1);
    };
    return say(FAILURES[full.why], full.why === 'missing' ? {} : { action: words.TRY_AGAIN, onOpen: retry });
  }
  if (full.status === 'ready' && kind !== 'file') {
    if (!full.type.startsWith(`${kind}/`)) {
      // Not what it was called: only to be saved. A box keeps its size.
      return boxed
        ? say(file.name, { action: words.SAVE, onOpen: save, busy })
        : <AttachmentTile {...base} kind="file" onOpen={save} busy={busy} />;
    }
    if (kind === 'image') return <AttachmentTile {...base} kind="image" src={full.url} onOpen={onView} />;
    // Without a press since the row appeared, the Play tile below: a player starts by itself
    if (asked) return <AttachmentTile {...base} kind={kind} src={full.url} poster={still} onOpen={load} />;
  }

  // Not asked for yet, or a file already here
  const waiting = large && full.status === 'idle';
  if (kind === 'file') {
    return waiting
      ? say(file.detail, { action: words.SAVE, onOpen: save, busy })
      : <AttachmentTile {...base} kind="file" onOpen={save} busy={busy} />;
  }
  if (waiting && (kind === 'audio' || (noThumb && still === undefined))) return say(sized, { action: press, onOpen: load });
  if (kind === 'image') return <AttachmentTile {...base} kind="image" onOpen={onView} />;
  return <AttachmentTile {...base} kind={kind} poster={still} onOpen={load} />;
}
