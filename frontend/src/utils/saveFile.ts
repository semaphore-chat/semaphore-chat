/**
 * Saving a file to the device. In an app on an iPhone's Home Screen a download link does nothing or covers the app
 * with no way back, so the share sheet is used there ("Save to Files", "Save Video"). Everywhere else it is a link.
 */
import { downloadBlob } from './format';
import { stripBidi } from './bidi';

/** `navigator.standalone` exists only on iPhone and iPad, and is true only for an app on the Home Screen. */
export function usesShareSheet(): boolean {
  return (
    (navigator as Navigator & { standalone?: boolean }).standalone === true && typeof navigator.canShare === 'function'
  );
}

/** A file fetched for a share the browser refused, kept so that the next tap can share it at once. */
let waiting: { key: string; file: File } | null = null;

/** Drops the file kept for a second tap: the one under `key`, or any. */
export function dropSharedFile(key?: string): void {
  if (key === undefined || waiting?.key === key) waiting = null;
}

/** How long a download link's address stays good after the press. */
const RELEASE_AFTER_MS = 60_000;

function byLink(blob: Blob, filename: string): void {
  const url = URL.createObjectURL(blob);
  downloadBlob(url, filename);
  // Not at once: the browser may still be reading it.
  setTimeout(() => URL.revokeObjectURL(url), RELEASE_AFTER_MS);
}

/**
 * Saves the file `getBlob` returns. `'tap-again'`: the share sheet only opens straight from a tap, and fetching
 * took too long; the file is kept, and the same call on the next tap opens the sheet.
 */
export async function saveFile(
  key: string,
  filename: string | ((blob: Blob) => string),
  getBlob: () => Promise<Blob>,
): Promise<'done' | 'tap-again'> {
  const nameFor = (blob: Blob) => (typeof filename === 'string' ? filename : filename(blob));
  if (!usesShareSheet()) {
    const blob = await getBlob();
    byLink(blob, nameFor(blob));
    return 'done';
  }
  let file = waiting?.key === key ? waiting.file : null;
  if (file === null) {
    const blob = await getBlob();
    file = new File([blob], stripBidi(nameFor(blob)), { type: blob.type || 'application/octet-stream' });
  }
  waiting = null;
  if (!navigator.canShare({ files: [file] })) {
    byLink(file, file.name);
    return 'done';
  }
  try {
    await navigator.share({ files: [file] });
  } catch (error) {
    const name = (error as { name?: string } | null)?.name;
    // They closed the sheet; or it is still open from the tap before.
    if (name === 'AbortError' || name === 'InvalidStateError') return 'done';
    if (name !== 'NotAllowedError') throw error;
    waiting = { key, file };
    return 'tap-again';
  }
  return 'done';
}
