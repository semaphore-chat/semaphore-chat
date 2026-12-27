import { encryptedAttachmentMaxBytes } from './encrypted-upload.utils';

describe('encryptedAttachmentMaxBytes', () => {
  const MiB = 1024 * 1024;

  it('adds the salt and a tag for each started MiB', () => {
    expect(encryptedAttachmentMaxBytes(MiB)).toBe(MiB + 16 + 16);
    expect(encryptedAttachmentMaxBytes(MiB + 1)).toBe(MiB + 1 + 16 + 32);
    expect(encryptedAttachmentMaxBytes(2 * MiB)).toBe(2 * MiB + 16 + 32);
    expect(encryptedAttachmentMaxBytes(1)).toBe(1 + 16 + 16);
  });
});
