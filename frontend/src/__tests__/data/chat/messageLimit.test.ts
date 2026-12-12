import { describe, expect, it } from 'vitest';
import { MAX_MESSAGE_LENGTH } from '@semaphore-chat/shared';
import { draftLength, messageLimitFrom, tooLongText } from '../../../data/chat/messageLimit';

const text = (length: number, char = 'a') => [{ type: 'PLAINTEXT', text: char.repeat(length) }];

describe('messageLimit', () => {
  it('takes the server limit, else the shared default', () => {
    expect(messageLimitFrom(2000)).toBe(2000);
    expect(messageLimitFrom(undefined)).toBe(MAX_MESSAGE_LENGTH);
    expect(messageLimitFrom(null)).toBe(MAX_MESSAGE_LENGTH);
    expect(messageLimitFrom(0)).toBe(MAX_MESSAGE_LENGTH);
    expect(messageLimitFrom(Number.NaN)).toBe(MAX_MESSAGE_LENGTH);
  });

  it('hides the counter until the last tenth of the limit', () => {
    expect(draftLength(text(3599), 4000)).toEqual({ remaining: 401, counter: undefined, over: false });
    expect(draftLength(text(3600), 4000)).toEqual({ remaining: 400, counter: 400, over: false });
    expect(draftLength(text(4000), 4000)).toEqual({ remaining: 0, counter: 0, over: false });
  });

  it('is over past the limit, with the negative count', () => {
    expect(draftLength(text(4027), 4000)).toEqual({ remaining: -27, counter: -27, over: true });
  });

  it('counts as the server does: code points over the spans, a mention by its text', () => {
    // An emoji outside the BMP is one character, not two UTF-16 units.
    expect(draftLength(text(10, '😀'), 10).remaining).toBe(0);
    expect(draftLength([{ type: 'USER_MENTION', text: '@aiko', userId: 'u1' }, { type: 'PLAINTEXT', text: ' hi' }], 100).remaining).toBe(92);
    // A channel mention counts as "#unknown-channel".
    expect(draftLength([{ type: 'CHANNEL_MENTION', channelId: 'c1' }], 100).remaining).toBe(84);
  });

  it('says how far over', () => {
    expect(tooLongText(-1)).toBe('Your message is 1 character too long');
    expect(tooLongText(-27)).toBe('Your message is 27 characters too long');
  });
});
