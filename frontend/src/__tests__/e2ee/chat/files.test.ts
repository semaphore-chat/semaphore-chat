// @vitest-environment node
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { CHUNK_LEN } from '../../../e2ee/crypto/file';
import {
  clearFiles,
  fileState,
  hurryFile,
  keepFiles,
  MAX_CACHED_BYTES,
  MAX_REFS,
  STALL_MS,
  fileUrl,
  forgetFiles,
  holdFile,
  MAX_CACHED_FILES,
  MAX_THUMB_BYTES,
  openFile,
  refOf,
  rememberFiles,
  keepSent,
  sealedFileId,
  subscribeFiles,
} from '../../../e2ee/chat/files';
import { saveFile } from '../../../utils/saveFile';
import { jpeg, png, storedFile, text, webp, type Stored } from './fileBytes';

const served = vi.hoisted(() => ({ fetch: vi.fn<(url: string, init?: RequestInit) => Promise<Response>>() }));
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
  it('types my own sent copy by its bytes and the ref, never by what the picked file claims', async () => {
    const one = await storedFile(png(1, 1), { mime: 'image/png' });
    const [id] = rememberFiles('m', [one.ref]).map((file) => file.id);
    await keepSent(id, 'file', new File(['<script></script>'], 'x.png', { type: 'text/html' }));
    expect(fileState(id, 'file')).toMatchObject({ status: 'ready', type: 'application/octet-stream' });
  });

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

  it.each([
    ['its type', (ref: NonNullable<ReturnType<typeof refOf>>) => ({ ...ref, mime: 'application/zip' }), true],
    ['its thumbnail', (ref: NonNullable<ReturnType<typeof refOf>>) => ({ ...ref, thumb: { id: 't', key: ref.key, hash: ref.hash, size: 1 } }), true],
    ['only its name', (ref: NonNullable<ReturnType<typeof refOf>>) => ({ ...ref, name: 'another.png' }), false],
  ])('opens a file anew after an edit that changed %s', async (_what, change, anew) => {
    const [id] = message('m', await storedFile(png(1, 1)));
    await openFile(id, 'file');
    rememberFiles('m', [change(refOf(id)!)]);
    expect(fileUrl(id, 'file')).toBe(anew ? null : 'blob:1');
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

/** Every request stays open until the test answers it. */
function heldServer() {
  const asked: { id: string; signal: AbortSignal; answer: () => void }[] = [];
  served.fetch.mockImplementation((url, init) => {
    const id = url.split('/').pop()!;
    return new Promise((resolve) => asked.push({ id, signal: init!.signal!, answer: () => resolve(new Response(files.get(id))) }));
  });
  return asked;
}

const tick = () => new Promise((done) => setTimeout(done, 5));
const many = async (count: number) => Promise.all(Array.from({ length: count }, () => storedFile(png(1, 1))));
const stubPointer = (coarse: boolean) =>
  vi.stubGlobal('window', { matchMedia: (query: string) => ({ matches: coarse && query.includes('pointer: coarse') }) });

describe('how many load at once', () => {
  afterEach(() => vi.unstubAllGlobals());

  it.each([
    [false, 3],
    [true, 1],
  ])('on a touch device (%s): %i, the rest in the order asked', async (coarse, most) => {
    stubPointer(coarse);
    const stored = await many(5);
    const ids = message('m', ...stored);
    const asked = heldServer();
    const opening = ids.map((id) => openFile(id, 'file'));
    expect(asked).toHaveLength(most);
    for (let n = 0; n < 5; n++) {
      asked[n].answer();
      await opening[n];
      await tick();
    }
    expect(asked.map((one) => one.id)).toEqual(stored.map((one) => one.ref.id));
  });

  it('puts a pressed one ahead of those that load by themselves, after earlier presses', async () => {
    stubPointer(true);
    const stored = await many(5);
    const ids = message('m', ...stored);
    const asked = heldServer();
    const opening = ids.slice(0, 3).map((id) => openFile(id, 'file'));
    opening.push(openFile(ids[3], 'file', { press: true }), openFile(ids[4], 'file'));
    hurryFile(ids[4], 'file');
    for (let n = 0; n < 5; n++) {
      asked[n].answer();
      await tick();
    }
    await Promise.all(opening);
    expect(asked.map((one) => one.id)).toEqual([0, 3, 4, 1, 2].map((n) => stored[n].ref.id));
  });
});

describe('a load nobody waits for', () => {
  afterEach(() => vi.unstubAllGlobals());

  it('is canceled when the last one gives up, and never starts if it was still waiting', async () => {
    stubPointer(true);
    const ids = message('m', ...(await many(3)));
    const asked = heldServer();
    const [one, two, waiting] = [new AbortController(), new AbortController(), new AbortController()];
    const first = openFile(ids[0], 'file', { signal: one.signal });
    const second = openFile(ids[0], 'file', { signal: two.signal });
    const queued = openFile(ids[1], 'file', { signal: waiting.signal });
    const next = openFile(ids[2], 'file');
    waiting.abort();
    await expect(queued).rejects.toBeDefined();
    expect(fileState(ids[1], 'file')).toEqual({ status: 'idle' });
    one.abort();
    await expect(first).rejects.toBeDefined();
    expect(asked[0].signal.aborted).toBe(false);
    two.abort();
    await expect(second).rejects.toBeDefined();
    expect(asked[0].signal.aborted).toBe(true);
    expect(fileState(ids[0], 'file')).toEqual({ status: 'idle' });
    await tick();
    // The place is free for the one behind, and the one given up on was never asked for
    expect(asked).toHaveLength(2);
    asked[1].answer();
    await next;
  });

  it('goes on while someone who cannot give up waits', async () => {
    const [id] = message('m', ...(await many(1)));
    const asked = heldServer();
    const abort = new AbortController();
    const kept = openFile(id, 'file');
    const left = openFile(id, 'file', { signal: abort.signal });
    abort.abort();
    await expect(left).rejects.toBeDefined();
    asked[0].answer();
    await expect(kept).resolves.toBeInstanceOf(Blob);
  });
});

describe('an answer that stops', () => {
  afterEach(() => vi.useRealTimers());

  it('fails as a network failure after a while without bytes, however long it took before', async () => {
    const one = await storedFile(new Uint8Array(CHUNK_LEN * 2));
    const [id] = message('m', one);
    const realTimeout = setTimeout;
    // One entry each time the app waits for more: only then does the clock go on
    const waits: ((bytes: Uint8Array) => void)[] = [];
    served.fetch.mockResolvedValueOnce(
      new Response(
        new ReadableStream<Uint8Array>(
          {
            pull: (controller) =>
              new Promise<void>((given) => {
                waits.push((bytes) => {
                  controller.enqueue(bytes);
                  given();
                });
              }),
          },
          { highWaterMark: 0 },
        ),
      ),
    );
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
    const opening = openFile(id, 'file');
    const ended = expect(opening).rejects.toEqual(failure('network'));
    const waiting = async (count: number) => {
      while (waits.length < count) await new Promise((done) => realTimeout(done, 0));
      await new Promise((done) => realTimeout(done, 0));
    };
    for (let n = 0; n < 4; n++) {
      await waiting(n + 1);
      await vi.advanceTimersByTimeAsync(STALL_MS - 1000);
      waits[n](one.stored.slice(n * 100, (n + 1) * 100));
    }
    await waiting(5);
    await vi.advanceTimersByTimeAsync(STALL_MS - 1000);
    expect(fileState(id, 'file').status).toBe('loading');
    await vi.advanceTimersByTimeAsync(1000);
    await ended;
    expect(fileState(id, 'file')).toEqual({ status: 'failed', why: 'network' });
  });

  it('fails the same when no answer comes at all', async () => {
    const [id] = message('m', ...(await many(1)));
    const asked = heldServer();
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
    const ended = expect(openFile(id, 'file')).rejects.toEqual(failure('network'));
    await vi.advanceTimersByTimeAsync(STALL_MS);
    await ended;
    expect(asked[0].signal.aborted).toBe(true);
  });
});

describe('the budget in bytes', () => {
  /** Small files that count as large ones. */
  const countAs = (bytes: number) => vi.spyOn(Blob.prototype, 'size', 'get').mockReturnValue(bytes);

  it('applies when a file is released, and not before', async () => {
    const big = await storedFile(text('a large file'), { mime: 'application/zip' });
    const [first, second] = message('m', big, { ...big, ref: { ...big.ref, id: 'again' } });
    files.set('again', big.stored);
    countAs(MAX_CACHED_BYTES * 0.6);
    const releases = [holdFile(first, 'file'), holdFile(second, 'file')];
    await openFile(first, 'file');
    await openFile(second, 'file');
    releases[0]();
    await tick();
    // One released file is within the budget
    expect(fileUrl(first, 'file')).not.toBeNull();
    releases[1]();
    await tick();
    expect(fileUrl(first, 'file') && fileUrl(second, 'file')).toBeNull();
    expect(revoked).toHaveBeenCalledTimes(1);
  });

  it('does not keep a file past the budget by itself that nobody holds', async () => {
    const [id] = message('m', await storedFile(text('a large file'), { mime: 'application/zip' }));
    countAs(MAX_CACHED_BYTES + 1);
    await expect(openFile(id, 'file')).resolves.toBeInstanceOf(Blob);
    await tick();
    expect(fileUrl(id, 'file')).toBeNull();
    expect(revoked).toHaveBeenCalledTimes(1);
  });

  it('keeps a file whose holder is replaced at once', async () => {
    const [id] = message('m', await storedFile(text('a large file'), { mime: 'application/zip' }));
    countAs(MAX_CACHED_BYTES + 1);
    const release = holdFile(id, 'file');
    await openFile(id, 'file');
    release();
    holdFile(id, 'file');
    await tick();
    expect(fileUrl(id, 'file')).not.toBeNull();
  });
});

describe('the refs kept', () => {
  const fill = (ref: Stored['ref']) =>
    rememberFiles('other', Array.from({ length: MAX_REFS }, (_, n) => ({ ...ref, id: String(n) })));

  it('are limited, the oldest out, never one of a file on screen', async () => {
    const one = await storedFile(png(1, 1));
    const [old] = message('a', one);
    const [held] = message('b', one);
    const release = holdFile(held, 'thumb');
    fill(one.ref);
    expect(refOf(old)).toBeUndefined();
    expect(refOf(held)).toEqual(one.ref);
    release();
  });

  it('are put back by a row that holds them, and a missing one leaves no failure behind', async () => {
    const one = await storedFile(png(1, 1));
    const [id] = message('m', one);
    fill(one.ref);
    await expect(openFile(id, 'file')).rejects.toEqual(failure('missing'));
    expect(fileState(id, 'file')).toEqual({ status: 'idle' });
    keepFiles('m', [one.ref]);
    await expect(openFile(id, 'file')).resolves.toBeInstanceOf(Blob);
    forgetFiles('m');
    expect(refOf(id)).toBeUndefined();
  });
});
