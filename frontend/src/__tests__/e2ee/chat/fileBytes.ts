/** The first bytes of files, and a file as it is stored: encrypted, with the ref a message names it by. */
import { e2ee } from '@semaphore-chat/shared';
import { encryptFile } from '../../../e2ee/crypto/file';

export const text = (value: string) => new TextEncoder().encode(value);

const be = (value: number, bytes: number) => Array.from({ length: bytes }, (_, i) => (value >>> (8 * (bytes - 1 - i))) & 0xff);
const le = (value: number, bytes: number) => be(value, bytes).reverse();

export const png = (width: number, height: number) =>
  new Uint8Array([0x89, ...text('PNG\r\n'), 0x1a, 0x0a, ...be(13, 4), ...text('IHDR'), ...be(width, 4), ...be(height, 4), 8, 6, 0, 0, 0]);

export const jpeg = (width: number, height: number) =>
  new Uint8Array([0xff, 0xd8, 0xff, 0xe0, ...be(4, 2), 0, 0, 0xff, 0xc0, ...be(11, 2), 8, ...be(height, 2), ...be(width, 2), 1, 1, 0x11, 0]);

export const webp = (width: number, height: number) =>
  new Uint8Array([...text('RIFF'), ...le(30, 4), ...text('WEBPVP8X'), ...le(10, 4), 0, 0, 0, 0, ...le(width - 1, 3), ...le(height - 1, 3)]);

export const gif = (screen: [number, number], frame: [number, number]) =>
  new Uint8Array([...text('GIF89a'), ...le(screen[0], 2), ...le(screen[1], 2), 0, 0, 0, 0x2c, 0, 0, 0, 0, ...le(frame[0], 2), ...le(frame[1], 2), 0]);

export interface Stored {
  readonly ref: e2ee.MessageFileRef;
  readonly stored: Uint8Array<ArrayBuffer>;
}

export async function storedFile(
  content: Uint8Array,
  more: Partial<e2ee.MessageFileRef> = {},
): Promise<Stored> {
  const made = await encryptFile(content);
  if (!made.ok) throw new Error(made.error);
  return {
    ref: {
      id: crypto.randomUUID(),
      key: e2ee.bytesToBase64Url(made.value.key),
      hash: e2ee.bytesToBase64Url(made.value.hash),
      name: 'file.png',
      mime: 'image/png',
      size: content.length,
      ...more,
    },
    stored: made.value.stored as Uint8Array<ArrayBuffer>,
  };
}
