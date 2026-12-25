import { SecretBox } from './secret-box';

describe('SecretBox', () => {
  const box = new SecretBox('a-jwt-secret');

  it('gives back what was sealed, without keeping it readable', () => {
    const sealed = box.seal('provider secret ü');

    expect(sealed).not.toContain('provider');
    expect(sealed).not.toContain(Buffer.from('provider').toString('base64url'));
    expect(box.open(sealed)).toBe('provider secret ü');
  });

  it('seals the same text differently each time', () => {
    expect(box.seal('x')).not.toBe(box.seal('x'));
  });

  it('cannot open a box made under another JWT_SECRET', () => {
    expect(new SecretBox('another').open(box.seal('s'))).toBeNull();
  });

  it('refuses a changed, shortened or unknown box', () => {
    const [version, iv, data, tag] = box.seal('secret').split('.');
    const flipped = Buffer.from(data, 'base64url');
    flipped[0] ^= 1;

    for (const broken of [
      [version, iv, flipped.toString('base64url'), tag],
      [version, iv, data, tag.slice(0, 6)],
      ['v2', iv, data, tag],
      [version, iv, data],
      [version, iv, data, tag, 'more'],
      ['not a box'],
    ]) {
      expect(box.open(broken.join('.'))).toBeNull();
    }
  });
});
