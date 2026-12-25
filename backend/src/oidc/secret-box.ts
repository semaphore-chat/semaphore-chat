import {
  createCipheriv,
  createDecipheriv,
  hkdfSync,
  randomBytes,
} from 'crypto';

/**
 * AES-256-GCM for the one secret kept in the database that the server must be
 * able to read back: the provider's client secret. The key comes from
 * `JWT_SECRET`, so a database backup alone doesn't give it away. Changing
 * `JWT_SECRET` makes stored boxes unreadable; the owner types the secret again.
 */
const VERSION = 'v1';
const IV_BYTES = 12;
const TAG_BYTES = 16;

export class SecretBox {
  private readonly key: Buffer;

  constructor(secret: string) {
    if (!secret) throw new Error('SecretBox needs a secret');
    this.key = Buffer.from(
      hkdfSync('sha256', secret, '', 'semaphore-chat/oidc-client-secret', 32),
    );
  }

  seal(plain: string): string {
    const iv = randomBytes(IV_BYTES);
    const cipher = createCipheriv('aes-256-gcm', this.key, iv);
    const data = Buffer.concat([cipher.update(plain, 'utf8'), cipher.final()]);
    return [VERSION, iv, data, cipher.getAuthTag()]
      .map((part) =>
        typeof part === 'string' ? part : part.toString('base64url'),
      )
      .join('.');
  }

  /** The plain text, or null when this key can't read the box. */
  open(box: string): string | null {
    const [version, iv, data, tag, ...rest] = box.split('.');
    if (version !== VERSION || !iv || data === undefined || !tag) return null;
    if (rest.length > 0) return null;
    try {
      const tagBytes = Buffer.from(tag, 'base64url');
      // A shorter tag would be accepted and is far easier to forge
      if (tagBytes.length !== TAG_BYTES) return null;
      const decipher = createDecipheriv(
        'aes-256-gcm',
        this.key,
        Buffer.from(iv, 'base64url'),
      );
      decipher.setAuthTag(tagBytes);
      return Buffer.concat([
        decipher.update(Buffer.from(data, 'base64url')),
        decipher.final(),
      ]).toString('utf8');
    } catch {
      return null;
    }
  }
}
