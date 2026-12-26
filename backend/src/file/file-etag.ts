/**
 * The strong validators of the stored files, so a browser can continue a download that was paused or cut
 * (`If-Range`) and a client can notice a changed file (`If-None-Match`).
 */

/**
 * A file's bytes never change under its id: an upload always makes a new record. The size is named too, so that a
 * record ever pointed at other bytes of another length is another file.
 */
export function fileEtag(file: { id: string; size: number }): string {
  return `"${file.id}-${file.size}"`;
}

/** A thumbnail is generated once for a file that has none. */
export function thumbnailEtag(file: { id: string }): string {
  return `"${file.id}-thumbnail"`;
}

/** Whether an `If-None-Match` header names `etag` (weak comparison, RFC 9110 13.1.2). */
export function ifNoneMatches(
  header: string | undefined,
  etag: string,
): boolean {
  if (header === undefined) return false;
  if (header.trim() === '*') return true;
  return header
    .split(',')
    .some((tag) => tag.trim().replace(/^W\//, '') === etag);
}
