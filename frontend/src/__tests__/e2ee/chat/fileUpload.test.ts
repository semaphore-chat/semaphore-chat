/** The thumbnail of a file that goes encrypted, and the places that uploads wait for. */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { makeThumb, SMALL_PICTURE_BYTES, THUMB_TIMEOUT_MS, uploadSealed } from '../../../e2ee/chat/fileUpload';
import { MAX_THUMB_BYTES } from '../../../e2ee/chat/files';
import { UploadAbortedError } from '../../../utils/uploadFileWithProgress';

const upload = vi.hoisted(() => vi.fn());
vi.mock('../../../utils/uploadFileWithProgress', async (o) => ({
  ...(await o<Record<string, unknown>>()),
  uploadFileWithProgress: upload,
}));

let size = { width: 1600, height: 900 };
/** What the canvas can write. */
let writes: string[] = ['image/webp', 'image/jpeg'];
let thumbBytes = 10;
let decodes = true;
const drawn: { width: number; height: number; white: boolean }[] = [];

beforeEach(() => {
  size = { width: 1600, height: 900 };
  writes = ['image/webp', 'image/jpeg'];
  thumbBytes = 10;
  decodes = true;
  drawn.length = 0;
  upload.mockReset().mockImplementation(async () => ({ id: crypto.randomUUID() }));
  vi.stubGlobal(
    'Image',
    class {
      src = '';
      get naturalWidth() {
        return size.width;
      }
      get naturalHeight() {
        return size.height;
      }
      decode() {
        return decodes ? Promise.resolve() : Promise.reject(new Error('no'));
      }
    },
  );
  URL.createObjectURL = vi.fn(() => 'blob:1');
  URL.revokeObjectURL = vi.fn();
  vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockImplementation(function (this: HTMLCanvasElement) {
    const seen = { width: this.width, height: this.height, white: false };
    drawn.push(seen);
    return { drawImage: () => {}, fillRect: () => (seen.white = true) } as unknown as CanvasRenderingContext2D;
  } as never);
  // A type the canvas can't write comes back as PNG
  vi.spyOn(HTMLCanvasElement.prototype, 'toBlob').mockImplementation((done, type) =>
    done(new Blob([new Uint8Array(thumbBytes)], { type: writes.includes(type!) ? type : 'image/png' })),
  );
});
afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  vi.useRealTimers();
});

const picture = (bytes = SMALL_PICTURE_BYTES) => new File([new Uint8Array(bytes)], 'a.png', { type: 'image/png' });

describe('a thumbnail', () => {
  it('is WebP with its longest side at 640', async () => {
    expect(await makeThumb(picture())).toMatchObject({ width: 1600, height: 900, thumb: { width: 640, height: 360 } });
    expect(drawn).toEqual([{ width: 640, height: 360, white: false }]);
  });

  it('is JPEG on white where WebP can’t be written', async () => {
    writes = ['image/jpeg'];
    expect((await makeThumb(picture()))?.thumb?.blob.type).toBe('image/jpeg');
    expect(drawn[0].white).toBe(true);
  });

  it('is left out for a picture that is small on both counts', async () => {
    size = { width: 640, height: 400 };
    expect(await makeThumb(picture(SMALL_PICTURE_BYTES - 1))).toEqual({ width: 640, height: 400, thumb: null });
    expect((await makeThumb(picture(SMALL_PICTURE_BYTES)))?.thumb).not.toBeNull();
  });

  it('is left out where it would be too large, and nothing is made of another file', async () => {
    thumbBytes = MAX_THUMB_BYTES + 1;
    expect((await makeThumb(picture()))?.thumb).toBeNull();
    for (const type of ['application/pdf', 'image/svg+xml', 'audio/wav']) {
      expect(await makeThumb(new File(['x'], 'x', { type }))).toBeNull();
    }
  });

  it('does not hold up a picture that can’t be drawn, or a video that never loads', async () => {
    decodes = false;
    expect(await makeThumb(picture())).toBeNull();
    vi.useFakeTimers();
    vi.spyOn(HTMLMediaElement.prototype, 'load').mockImplementation(() => {});
    const video = makeThumb(new File(['x'], 'a.mp4', { type: 'video/mp4' }));
    await vi.advanceTimersByTimeAsync(THUMB_TIMEOUT_MS);
    expect(await video).toBeNull();
  });
});

const options = (signal = new AbortController().signal) => ({ onState: () => {}, onProgress: () => {}, signal });

describe('uploading a file', () => {
  it('uploads the thumbnail encrypted too, and names both with their own keys', async () => {
    const { ref, thumb } = await uploadSealed(picture(), options());
    expect(upload).toHaveBeenCalledTimes(2);
    for (const [stored, how] of upload.mock.calls) {
      expect(how.resourceType).toBe('ENCRYPTED_ATTACHMENT');
      expect(stored.name).toBe('file');
    }
    // Salt, the bytes and one tag
    expect(upload.mock.calls[0][0].size).toBe(16 + thumbBytes + 16);
    expect(ref).toMatchObject({ name: 'a.png', width: 1600, height: 900, thumb: { size: thumbBytes } });
    expect(ref.thumb!.key).not.toBe(ref.key);
    expect(thumb?.size).toBe(thumbBytes);
  });

  it('gives up its turn where it is canceled while it waits', async () => {
    const held: (() => void)[] = [];
    upload.mockImplementation(() => new Promise((resolve) => held.push(() => resolve({ id: crypto.randomUUID() }))));
    const plain = () => new File(['x'], 'x.bin');
    const first = uploadSealed(plain(), options());
    const second = uploadSealed(plain(), options());
    const abort = new AbortController();
    const third = uploadSealed(plain(), options(abort.signal));
    const fourth = uploadSealed(plain(), options());
    abort.abort();
    await expect(third).rejects.toBeInstanceOf(UploadAbortedError);
    await vi.waitFor(() => expect(held).toHaveLength(2));
    held[0]();
    held[1]();
    await vi.waitFor(() => expect(held).toHaveLength(3));
    held[2]();
    await Promise.all([first, second, fourth]);
  });
});
