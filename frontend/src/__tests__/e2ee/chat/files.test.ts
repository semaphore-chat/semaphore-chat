// @vitest-environment node
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { CHUNK_LEN } from '../../../e2ee/crypto/file';
import {
  clearFiles,
  fileState,
  fileUrl,
  forgetFiles,
  holdFile,
  MAX_CACHED_FILES,
  MAX_THUMB_BYTES,
  openFile,
  refOf,
  rememberFiles,
  sealedFileId,
  subscribeFiles,
} from '../../../e2ee/chat/files';
import { saveFile } from '../../../utils/saveFile';
import { jpeg, png, storedFile, text, webp, type Stored } from './fileBytes';

const served = vi.hoisted(() => ({ fetch: vi.fn<(url: string) => Promise<Response>>() }));
vi.mock('../../../utils/authenticatedFetch', () => ({ fetchWithSession: served.fetch }));

const files = new Map<string, Stored['stored']>();
let created: ReturnType<typeof vi.spyOn>;
let revoked: ReturnType<typeof vi.spyOn>;

beforeEach(() => {
  clearFiles();
  files.clear();
  served.fetch.mockReset().mockImplementation(async (url) => {
    const stored = files.get(url.split('/').pop()!);
    return stored ? new Response(stored) : new Response(null, { status: 404 });
  });
  let n = 0;
  created = vi.spyOn(URL, 'createObjectURL').mockImplementation(() => `blob:${(n += 1)}`);
  revoked = vi.spyOn(URL, 'revokeObjectURL').mockImplementation(() => undefined);
});
afterEach(() => vi.restoreAllMocks());

/** Puts the files on the server and in a message; their ids in the app. */
function message(id: string, ...stored: Stored[]): string[] {
  for (const one of stored) files.set(one.ref.id, one.stored);
  return rememberFiles(id, stored.map((one) => one.ref)).map((file) => file.id);
}

const bytesOf = async (blob: Blob) => new Uint8Array(await blob.arrayBuffer());
const failure = (why: string) => expect.objectContaining({ why });

describe('opening a file', () => {
  it('gives its bytes over several chunks, typed by them, and keeps one copy', async () => {
    const content = new Uint8Array(CHUNK_LEN * 2 + 7);
    content.set(png(10, 10));
    content[content.length - 1] = 9;
    const [id] = message('m', await storedFile(content));
    const progress: number[] = [];
    subscribeFiles(() => {
      const state = fileState(id, 'file');
      if (state.status === 'loading') progress.push(state.progress);
    });
    const [blob, again] = await Promise.all([openFile(id, 'file'), openFile(id, 'file')]);
    expect(blob).toBe(again);
    expect(blob.type).toBe('image/png');
    expect(await bytesOf(blob)).toEqual(content);
    expect(progress[progress.length - 1]).toBe(1);
    expect(served.fetch).toHaveBeenCalledTimes(1);
    expect(fileState(id, 'file')).toEqual({ status: 'ready', url: 'blob:1', type: 'image/png' });
  });

  it('opens an empty file', async () => {
    const [id] = message('m', await storedFile(new Uint8Array(0)));
    expect((await openFile(id, 'file')).size).toBe(0);
  });

  it.each([
    ['another hash', (one: Stored) => ({ ...one, ref: { ...one.ref, hash: one.ref.key } })],
    ['another size', (one: Stored) => ({ ...one, ref: { ...one.ref, size: one.ref.size - 1 } })],
    ['a changed chunk', (one: Stored) => ({ ...one, stored: one.stored.map((byte, i) => (i === 20 ? byte ^ 1 : byte)) })],
    ['a short answer', (one: Stored) => ({ ...one, stored: one.stored.slice(0, -1) })],
    ['a long answer', (one: Stored) => ({ ...one, stored: new Uint8Array([...one.stored, 0]) })],
    ['a size too large to count', (one: Stored) => ({ ...one, ref: { ...one.ref, size: 2 ** 60 } })],
  ])('gives nothing of a file with %s', async (_name, change) => {
    const [id] = message('m', change(await storedFile(text('the whole of it'))) as Stored);
    await expect(openFile(id, 'file')).rejects.toEqual(failure('damaged'));
    expect(fileState(id, 'file')).toEqual({ status: 'failed', why: 'damaged' });
    expect(created).not.toHaveBeenCalled();
  });

  it('stops reading an answer that goes on past the file', async () => {
    const one = await storedFile(text('small'));
    const [id] = message('m', one);
    let pulled = 0;
    const cancel = vi.fn();
    served.fetch.mockResolvedValue(
      new Response(
        new ReadableStream({
          pull: (controller) => {
            // The whole file, and then much more
            controller.enqueue(pulled === 0 ? one.stored : new Uint8Array(1024));
            pulled += 1;
            if (pulled === 1000) controller.close();
          },
          cancel,
        }),
      ),
    );
    await expect(openFile(id, 'file')).rejects.toEqual(failure('damaged'));
    expect(pulled).toBeLessThan(4);
    expect(cancel).toHaveBeenCalled();
  });

  it('tells a file that is gone from one that could not be fetched, and tries again when asked', async () => {
    const one = await storedFile(png(1, 1));
    const [id] = message('m', one);
    served.fetch.mockResolvedValueOnce(new Response(null, { status: 404 }));
    await expect(openFile(id, 'file')).rejects.toEqual(failure('missing'));
    served.fetch.mockResolvedValueOnce(new Response(null, { status: 500 }));
    await expect(openFile(id, 'file')).rejects.toEqual(failure('network'));
    served.fetch.mockRejectedValueOnce(new TypeError('offline'));
    await expect(openFile(id, 'file')).rejects.toEqual(failure('network'));
    expect((await openFile(id, 'file')).type).toBe('image/png');
  });

  it.each([
    ['a page called a picture', text('<html><script>'), 'image/png'],
    ['a picture of too many pixels', png(60_000, 60_000), 'image/png'],
    ['a picture whose size cannot be read', png(5, 5).subarray(0, 12), 'image/png'],
  ])('types %s as bytes to save', async (_name, content, mime) => {
    const [id] = message('m', await storedFile(content, { mime }));
    expect((await openFile(id, 'file')).type).toBe('application/octet-stream');
  });
});

describe('a thumbnail', () => {
  async function withThumb(content: Uint8Array, claimedSize?: number) {
    const full = await storedFile(png(100, 100));
    const thumb = await storedFile(content);
    files.set(thumb.ref.id, thumb.stored);
    const { id, key, hash, size } = thumb.ref;
    return message('m', { ...full, ref: { ...full.ref, thumb: { id, key, hash, size: claimedSize ?? size } } })[0];
  }

  it.each([
    ['image/jpeg', jpeg(10, 10)],
    ['image/webp', webp(10, 10)],
  ])('may be %s', async (type, content) => {
    expect((await openFile(await withThumb(content), 'thumb')).type).toBe(type);
  });

  it.each([
    ['another type', png(10, 10)],
    ['no picture', text('<svg/>')],
    ['too many pixels', jpeg(60_000, 60_000)],
  ])('of %s counts as none', async (_name, content) => {
    await expect(openFile(await withThumb(content), 'thumb')).rejects.toEqual(failure('missing'));
    expect(created).not.toHaveBeenCalled();
  });

  it('over the limit is not fetched', async () => {
    const id = await withThumb(jpeg(1, 1), MAX_THUMB_BYTES + 1);
    await expect(openFile(id, 'thumb')).rejects.toEqual(failure('missing'));
    expect(served.fetch).not.toHaveBeenCalled();
  });
});

describe('what is kept', () => {
  it('drops the oldest past the budget, never a held one', async () => {
    const one = await storedFile(png(1, 1));
    files.set(one.ref.id, one.stored);
    const ids = rememberFiles(
      'm',
      Array.from({ length: MAX_CACHED_FILES + 3 }, (_, n) => ({ ...one.ref, id: String(n) })),
    ).map((file) => file.id);
    served.fetch.mockImplementation(async () => new Response(one.stored));
    const release = holdFile(ids[0], 'file');
    for (const id of ids) await openFile(id, 'file');
    expect(fileUrl(ids[0], 'file')).toBe('blob:1');
    expect(fileUrl(ids[1], 'file')).toBeNull();
    expect(fileUrl(ids[2], 'file')).toBeNull();
    expect(fileUrl(ids[3], 'file')).not.toBeNull();
    expect(revoked.mock.calls).toEqual([['blob:2'], ['blob:3']]);
    release();
  });

  it.each([
    ['sign-out', () => clearFiles()],
    ['the message being deleted', () => forgetFiles('m')],
    ['an edit that removed the file', () => void rememberFiles('m', [])],
  ])('keeps nothing of a decrypt that ends after %s', async (_name, end) => {
    const one = await storedFile(png(1, 1));
    const [id] = message('m', one);
    let answer!: (response: Response) => void;
    served.fetch.mockReturnValue(new Promise((resolve) => (answer = resolve)));
    const opening = openFile(id, 'file');
    end();
    // The answer comes all the same
    answer(new Response(one.stored));
    await expect(opening).rejects.toEqual(failure('missing'));
    expect(created).not.toHaveBeenCalled();
    expect(fileUrl(id, 'file')).toBeNull();
    expect(fileState(id, 'file')).toEqual({ status: 'idle' });
    expect(refOf(id)).toBeUndefined();
  });

  it('revokes what it holds of a message that is deleted, and of a file an edit removed', async () => {
    const [first, second] = message('m', await storedFile(png(1, 1)), await storedFile(png(2, 2)));
    await openFile(first, 'file');
    await openFile(second, 'file');
    rememberFiles('m', [refOf(second)!]);
    expect(revoked.mock.calls).toEqual([['blob:1']]);
    expect(fileUrl(second, 'file')).toBe('blob:2');
    forgetFiles('m');
    expect(revoked.mock.calls).toEqual([['blob:1'], ['blob:2']]);
  });

  it('lets go of the file waiting for a second tap', async () => {
    const share = vi.fn(async () => {
      throw Object.assign(new Error(), { name: 'NotAllowedError' });
    });
    vi.stubGlobal('navigator', { standalone: true, canShare: () => true, share });
    const getBlob = vi.fn(async () => new Blob(['x']));
    expect(await saveFile('k', 'a', getBlob)).toBe('tap-again');
    clearFiles();
    await saveFile('k', 'a', getBlob);
    expect(getBlob).toHaveBeenCalledTimes(2);
    vi.unstubAllGlobals();
  });
});

describe('what a row is given', () => {
  it('is one entry per file, under an id of the app, with a safe name', async () => {
    const { ref } = await storedFile(png(1, 1), { name: 'a/b/\u202Egnp.exe', width: 40, height: 30 });
    const empty = { ...ref, id: 'other', name: '', mime: 'Application/PDF; x', width: 9 };
    expect(rememberFiles('m', [ref, ref, empty])).toEqual([
      expect.objectContaining({ id: sealedFileId('m', ref.id), filename: 'gnp.exe', fileType: 'IMAGE', width: 40, height: 30 }),
      expect.objectContaining({ filename: 'File', mimeType: 'application/pdf', fileType: 'OTHER', width: null }),
    ]);
  });
});
