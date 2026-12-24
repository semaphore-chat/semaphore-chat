/**
 * Serving a preview snapshot's virtual MP4 (replay-virtual-mp4.ts): the head
 * file, then the layout's runs of the chunks, a range at a time. Only what a
 * slow reader takes is read from disk, and a reader that leaves stops it.
 */
import { NotFoundException } from '@nestjs/common';
import type { Request, Response } from 'express';
import { promises as fs } from 'fs';
import type { FileHandle } from 'fs/promises';
import * as path from 'path';
import { Readable } from 'stream';
import { pipeline } from 'stream/promises';
import { STORED_FILE_CSP } from '@/file/file-disposition';
import { SNAPSHOT_PREVIEW } from './replay-media';
import type { Extent } from './replay-virtual-mp4';

export interface PreviewFile {
  snapshotId: string;
  /** The snapshot's directory: nothing outside it is read */
  dir: string;
  /** Length of the virtual file; absent when the snapshot has none */
  size?: number;
  contentType: string;
}

/** Bytes to send: given, or a run of a file */
export type Part = Buffer | { file: string; from: number; length: number };

const READ_BYTES = 64 * 1024;

/**
 * The one range a Range header asks of `size` bytes; 'unsatisfiable', or null
 * for none to honour (no header, several ranges, or not a byte range).
 */
export function parseRange(
  header: string | undefined,
  size: number,
): { start: number; end: number } | 'unsatisfiable' | null {
  const match = /^bytes=\s*(\d*)-(\d*)\s*$/.exec(header ?? '');
  if (!match || (!match[1] && !match[2])) return null;
  const [, first, last] = match;
  if (!first) {
    const length = Math.min(Number(last), size);
    return length > 0
      ? { start: size - length, end: size - 1 }
      : 'unsatisfiable';
  }
  const start = Number(first);
  const end = last ? Number(last) : Infinity;
  if (end < start) return null;
  if (start >= size) return 'unsatisfiable';
  return { start, end: Math.min(end, size - 1) };
}

/** A name in the snapshot's directory, and nothing that leads out of it */
function inside(dir: string, name: string): string {
  if (path.basename(name) !== name || name === '..' || name === '.' || !name) {
    throw new Error(`bad file name in a preview layout`);
  }
  return path.join(dir, name);
}

/** What makes up bytes `start`..`end` (inclusive) of the virtual file. */
export function previewParts(
  dir: string,
  layout: Extent[],
  size: number,
  start: number,
  end: number,
): Part[] {
  const parts: Part[] = [];
  const headLength = layout[0]?.at ?? size;
  if (start < headLength) {
    parts.push({
      file: path.join(dir, SNAPSHOT_PREVIEW.head),
      from: start,
      length: Math.min(end + 1, headLength) - start,
    });
  }
  // The first extent that ends after `start`
  let low = 0;
  let high = layout.length;
  while (low < high) {
    const middle = (low + high) >> 1;
    if (layout[middle].at + layout[middle].length > start) high = middle;
    else low = middle + 1;
  }
  for (let i = low; i < layout.length && layout[i].at <= end; i++) {
    const extent = layout[i];
    const skip = Math.max(0, start - extent.at);
    const length = Math.min(extent.length, end + 1 - extent.at) - skip;
    parts.push(
      'bytes' in extent
        ? Buffer.from(extent.bytes, 'base64').subarray(skip, skip + length)
        : {
            file: inside(dir, extent.file),
            from: extent.from + skip,
            length,
          },
    );
  }
  return parts;
}

/** The parts' bytes; `opened` is the handle of one, opened already. */
async function* read(
  parts: Part[],
  opened?: { part: Part; handle: FileHandle },
): AsyncGenerator<Buffer> {
  for (const part of parts) {
    if (Buffer.isBuffer(part)) {
      yield part;
      continue;
    }
    const own = part !== opened?.part;
    const handle = own ? await fs.open(part.file, 'r') : opened.handle;
    try {
      for (let done = 0; done < part.length;) {
        const buffer = Buffer.allocUnsafe(
          Math.min(READ_BYTES, part.length - done),
        );
        const { bytesRead } = await handle.read(
          buffer,
          0,
          buffer.length,
          part.from + done,
        );
        if (bytesRead === 0) throw new Error(`${part.file} is cut short`);
        done += bytesRead;
        yield buffer.subarray(0, bytesRead);
      }
    } finally {
      if (own) await handle.close();
    }
  }
}

function expired() {
  return new NotFoundException(
    'This replay preview has expired. Open the preview again.',
  );
}

/**
 * Answer a GET or HEAD of a preview. Rejects with nothing sent (404 when its
 * files are gone), or after closing the connection.
 */
export async function sendPreview(
  req: Request,
  res: Response,
  { snapshotId, dir, size, contentType }: PreviewFile,
): Promise<void> {
  if (size === undefined) throw expired();
  const etag = `"${snapshotId}"`;
  const head = req.method === 'HEAD';
  const ifRange = req.headers['if-range'];
  // Ranges are for GET; another file than If-Range names gets all of this one
  const range =
    head || (ifRange !== undefined && ifRange !== etag)
      ? null
      : parseRange(req.headers.range, size);
  const { start, end } =
    range && range !== 'unsatisfiable' ? range : { start: 0, end: size - 1 };

  let parts: Part[] = [];
  let opened: { part: Part; handle: FileHandle } | undefined;
  try {
    try {
      const layout = JSON.parse(
        await fs.readFile(path.join(dir, SNAPSHOT_PREVIEW.layout), 'utf8'),
      ) as Extent[];
      if (range !== 'unsatisfiable') {
        parts = previewParts(dir, layout, size, start, end);
      }
      // Before the headers, so that a missing file is still a clean 404
      const part = parts.find((p) => !Buffer.isBuffer(p));
      if (part && !Buffer.isBuffer(part)) {
        opened = { part, handle: await fs.open(part.file, 'r') };
      }
    } catch (error) {
      if ((error as NodeJS.ErrnoException).code === 'ENOENT') throw expired();
      throw error;
    }

    res.setHeader('Content-Type', contentType);
    res.setHeader('X-Content-Type-Options', 'nosniff');
    res.setHeader('Content-Security-Policy', STORED_FILE_CSP);
    res.setHeader('Cache-Control', 'private, max-age=3600'); // immutable while it exists
    res.setHeader('Accept-Ranges', 'bytes');
    res.setHeader('ETag', etag);
    if (range === 'unsatisfiable') {
      res.status(416).setHeader('Content-Range', `bytes */${size}`);
      res.end();
      return;
    }
    res.setHeader('Content-Length', end - start + 1);
    if (range) {
      res.status(206);
      res.setHeader('Content-Range', `bytes ${start}-${end}/${size}`);
    } else {
      res.status(200);
    }
    if (head) {
      res.end();
      return;
    }
    await pipeline(
      Readable.from(read(parts, opened), {
        objectMode: false,
        highWaterMark: READ_BYTES,
      }),
      res,
    );
  } finally {
    await opened?.handle.close();
  }
}
