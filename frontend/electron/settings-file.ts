/** Writes `userData/settings.json` (see main.ts) without ever leaving it half-written. */
import * as fs from 'fs';

/** In `u` mode a surrogate pair is one code point, so this matches lone halves only. */
const LONE_SURROGATE = /\p{Surrogate}/gu;

/**
 * The value with every lone surrogate, in keys too, replaced by U+FFFD.
 * `JSON.stringify` would escape one as it is, and the native app's JSON parser
 * then rejects the whole file.
 */
function wellFormed(value: unknown): unknown {
  if (typeof value === 'string') return value.replace(LONE_SURROGATE, '\uFFFD');
  if (Array.isArray(value)) return value.map(wellFormed);
  if (!value || typeof value !== 'object') return value;
  return Object.fromEntries(
    Object.entries(value).map(([key, entry]) => [wellFormed(key), wellFormed(entry)]),
  );
}

/**
 * Writes a temporary file next to `file` and renames it over it, unless the
 * content is the same already. Never throws: on a failure the old file stays,
 * the temporary one is removed and `onError` gets the error.
 */
export function writeSettingsFile(
  file: string,
  settings: object,
  onError: (error: unknown) => void,
): void {
  const temporary = `${file}.${process.pid}.tmp`;
  try {
    const content = JSON.stringify(wellFormed(settings), null, 2);
    try {
      if (fs.readFileSync(file, 'utf-8') === content) return;
    } catch {
      // Missing or unreadable: write it.
    }
    // Flushed before the rename, so a power cut can't leave an empty file.
    fs.writeFileSync(temporary, content, { flush: true });
    fs.renameSync(temporary, file);
  } catch (error) {
    try {
      fs.rmSync(temporary, { force: true });
    } catch {
      // Nothing more to do: the old file is still there.
    }
    onError(error);
  }
}
