import { BadRequestException } from '@nestjs/common';
import {
  CHANNEL_MENTION_TEXT,
  ErrorCode,
  MAX_MESSAGE_LENGTH,
  messageText,
  messageTextLength,
} from '@semaphore-chat/shared';
import {
  assertMessageLength,
  MESSAGE_TOO_LONG_MESSAGE,
} from './message-length.utils';

const plain = (text: string) => [{ type: 'PLAINTEXT' as const, text }];

describe('message length', () => {
  describe('messageTextLength', () => {
    it('counts ASCII text one per character', () => {
      expect(messageTextLength(plain('hello'))).toBe(5);
    });

    it('counts an emoji outside the BMP as one code point', () => {
      // '😀' is a surrogate pair: two UTF-16 units, one code point.
      expect(messageTextLength(plain('😀'))).toBe(1);
      expect(messageTextLength(plain('a😀b'))).toBe(3);
    });

    it('counts mentions by their display text', () => {
      const spans = [
        { type: 'PLAINTEXT', text: 'hi ' },
        {
          type: 'USER_MENTION',
          userId: '4f5f6a9d-1a1b-4c1d-8e1f-2a3b4c5d6e7f',
          text: '@bob',
        },
        { type: 'PLAINTEXT', text: '!' },
      ];
      expect(messageText(spans)).toBe('hi @bob!');
      expect(messageTextLength(spans)).toBe(8);
    });

    it('uses the mention id when a hand-crafted span has no display text', () => {
      expect(
        messageText([
          { type: 'USER_MENTION', userId: '1234' },
          { type: 'SPECIAL_MENTION', specialKind: 'here' },
        ]),
      ).toBe('@1234@here');
    });

    it('counts a special mention by its kind, not its stored text', () => {
      // Clients draw `@here`; the sender's span text (`@here` normally, any
      // string in a hand-crafted payload) is not the mention.
      expect(
        messageText([
          { type: 'SPECIAL_MENTION', text: 'x', specialKind: 'here' },
        ]),
      ).toBe('@here');
    });

    it('counts a channel mention as the 16 characters readers draw', () => {
      expect(messageText([{ type: 'CHANNEL_MENTION', channelId: 'c' }])).toBe(
        CHANNEL_MENTION_TEXT,
      );
      expect(Array.from(CHANNEL_MENTION_TEXT)).toHaveLength(16);
    });
  });

  describe('assertMessageLength', () => {
    it('accepts text of exactly the maximum length', () => {
      expect(() =>
        assertMessageLength(plain('a'.repeat(MAX_MESSAGE_LENGTH))),
      ).not.toThrow();
    });

    it('refuses one character over the maximum', () => {
      let caught: unknown;
      try {
        assertMessageLength(plain('a'.repeat(MAX_MESSAGE_LENGTH + 1)));
      } catch (error) {
        caught = error;
      }
      expect(caught).toBeInstanceOf(BadRequestException);
      const error = caught as BadRequestException;
      expect(error.getResponse()).toMatchObject({
        message: MESSAGE_TOO_LONG_MESSAGE,
        errorCode: ErrorCode.MESSAGE_TOO_LONG,
      });
      expect(MESSAGE_TOO_LONG_MESSAGE).toBe(
        `Message is too long (max ${MAX_MESSAGE_LENGTH} characters)`,
      );
    });

    it('counts a hand-made special mention by its whole kind', () => {
      // No valid kind is long, but a span that skipped validation must not
      // count as 1 while readers draw all of it.
      expect(() =>
        assertMessageLength([
          {
            type: 'SPECIAL_MENTION',
            specialKind: 'a'.repeat(MAX_MESSAGE_LENGTH + 1),
          },
        ]),
      ).toThrow(BadRequestException);
    });

    it('counts a special mention text that a client draws in its place', () => {
      // The native app draws a non-empty span text for a special mention.
      expect(() =>
        assertMessageLength([
          {
            type: 'SPECIAL_MENTION',
            text: 'a'.repeat(MAX_MESSAGE_LENGTH + 1),
            specialKind: 'here',
          },
        ]),
      ).toThrow(BadRequestException);
    });

    it('counts 4000 emoji as the maximum, not 8000', () => {
      expect(() =>
        assertMessageLength(plain('😀'.repeat(MAX_MESSAGE_LENGTH))),
      ).not.toThrow();
      expect(() =>
        assertMessageLength(plain('😀'.repeat(MAX_MESSAGE_LENGTH + 1))),
      ).toThrow(BadRequestException);
    });
  });
});
