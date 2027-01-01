/**
 * A message's pictures, full size (the old chat's lightbox, on the kit's MediaViewer): the message's raster pictures
 * in order (`viewableImages`: the old lightbox's list, narrowed to the types the opener shows), the one showing fetched whole through the file cache (the old
 * lightbox's `useAuthenticatedFile`), and Download for it. Escape, Close and a press beside the picture close it;
 * focus returns to the picture that opened it. A picture of an encrypted message is opened here, never by an address.
 */
import { useEffect, useState, type JSX } from 'react';
import { shownAttachments } from '../../../../data/chat/messageRowModel';
import { MediaViewer } from '../../../../kit';
import { isLargeFile, useAttachmentBusy, viewableImages, type AttachmentOpener } from '../../../../data/chat/useAttachmentOpener';
import { useAuthenticatedFile } from '../../../../hooks/useAuthenticatedFile';
import { useVideoUrl } from '../../../../hooks/useVideoUrl';
import { useSealedFile } from '../../../../data/chat/useSealedFile';
import { isSealedFileId, keepFiles } from '../../../../e2ee/chat/files';
import { ensureFileReachable } from '../../../../utils/fileDownload';
import { downloadBlob } from '../../../../utils/format';
import { saveFile, usesShareSheet } from '../../../../utils/saveFile';
import { fetchWithSession } from '../../../../utils/authenticatedFetch';
import { getApiUrl } from '../../../../config/env';
import { showNotice } from '../../../../contexts/noticeChannel';
import { logger } from '../../../../utils/logger';
import type { Message } from '../../../../types/message.type';

export interface ViewerRequest {
  message: Message;
  /** The picture pressed. */
  fileId: string;
}

interface ViewerProps {
  request: ViewerRequest | null;
  /** The chat's opener: Download when the picture could not be loaded here (it fetches again and reports a failure). */
  opener: AttachmentOpener;
  onDone: () => void;
}

export function MessageMediaViewer({ request, opener, onDone }: ViewerProps): JSX.Element | null {
  if (request === null) return null;
  return <ViewerFor key={`${request.message.id}:${request.fileId}`} request={request} opener={opener} onDone={onDone} />;
}

/** An app on an iPhone's Home Screen: the share sheet, with the picture fetched again (from the browser's cache). */
async function share(fileId: string, filename: string): Promise<void> {
  try {
    const outcome = await saveFile(`file:${fileId}`, filename, async () => {
      const response = await fetchWithSession(getApiUrl(`/file/${fileId}`));
      if (!response.ok) throw new Error(`Failed to fetch file: ${response.status}`);
      return response.blob();
    });
    if (outcome === 'tap-again') showNotice('The picture is ready. Press Download again to save it.', 'info');
  } catch {
    showNotice('Failed to save the picture', 'error');
  }
}

function ViewerFor({ request, opener, onDone }: ViewerProps & { request: ViewerRequest }): JSX.Element {
  const images = viewableImages(shownAttachments(request.message));
  // Before the load below, which needs the ref
  const { id: messageId, sealedFiles } = request.message;
  useEffect(() => {
    if (sealedFiles) keepFiles(messageId, sealedFiles);
  }, [messageId, sealedFiles]);
  const [index, setIndex] = useState(() => Math.max(0, images.findIndex((f) => f.id === request.fileId)));
  const [open, setOpen] = useState(true);
  const current = images[index];
  // Done once the viewer has closed (the overlay stack has handed focus back first).
  useEffect(() => {
    if (!open) onDone();
  }, [open, onDone]);
  // A large picture is drawn from its own address, not copied into memory first: asked for by one byte before that,
  // as the element could neither renew an expired session nor wait.
  const sealed = !!current && isSealedFileId(current.id);
  const large = !sealed && !!current && isLargeFile(current.size);
  const largeId = large ? current.id : null;
  const [asked, setAsked] = useState<{ id: string; there: boolean } | null>(null);
  useEffect(() => {
    if (largeId === null) return;
    let live = true;
    ensureFileReachable(largeId).then(
      () => live && setAsked({ id: largeId, there: true }),
      (cause: unknown) => {
        logger.warn('[chat] could not show a picture', cause);
        if (live) setAsked({ id: largeId, there: false });
      },
    );
    return () => {
      live = false;
      setAsked(null);
    };
  }, [largeId]);
  const answer = largeId !== null && asked?.id === largeId ? asked : null;
  const address = useVideoUrl(answer?.there ? largeId : null);
  const busy = useAttachmentBusy(opener, current?.id ?? '');
  const { blobUrl, error } = useAuthenticatedFile(large || sealed ? null : (current?.id ?? null), { fetchBlob: true, fetchMetadata: false });
  const opened = useSealedFile(sealed ? current.id : null, 'file', true, { press: true });
  // Only bytes that are a picture are drawn
  const sealedSrc = opened.status === 'ready' && opened.type.startsWith('image/') ? opened.url : undefined;
  const sealedFailed = opened.status === 'failed' || (opened.status === 'ready' && sealedSrc === undefined);
  const items = images.map((file, i) => ({
    name: file.filename,
    ...(i === index
      ? sealed
        ? { src: sealedSrc, failed: sealedFailed }
        : { src: address ?? blobUrl ?? undefined, failed: !!error || answer?.there === false }
      : {}),
  }));
  return (
    <MediaViewer
      open={open}
      onClose={() => setOpen(false)}
      items={items}
      index={index}
      onIndexChange={setIndex}
      // Download is there from the start (no reflow), busy until the picture is in.
      onDownload={() => {
        if (!current) return;
        if (sealed) opener.download({ id: current.id, name: current.filename, mimeType: current.mimeType ?? '' });
        else if (blobUrl && usesShareSheet()) void share(current.id, current.filename);
        else if (blobUrl) downloadBlob(blobUrl, current.filename);
        else if (large || error) opener.download({ id: current.id, name: current.filename, mimeType: current.mimeType ?? '' });
      }}
      downloading={busy || (sealed ? sealedSrc === undefined && !sealedFailed : !large && !blobUrl && !error)}
    />
  );
}
