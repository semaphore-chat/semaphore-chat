import { isUUID } from 'class-validator';
import { clipPostNonce } from './clip-upload.service';

describe('clipPostNonce', () => {
  it('is a UUID, the same for one clip and place', () => {
    const nonce = clipPostNonce('clip-1', 'channel-1');

    expect(isUUID(nonce)).toBe(true);
    expect(clipPostNonce('clip-1', 'channel-1')).toBe(nonce);
  });

  it('differs by clip and by place', () => {
    const nonce = clipPostNonce('clip-1', 'channel-1');

    expect(clipPostNonce('clip-2', 'channel-1')).not.toBe(nonce);
    expect(clipPostNonce('clip-1', 'channel-2')).not.toBe(nonce);
  });
});
