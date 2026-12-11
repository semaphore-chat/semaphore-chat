import { BadRequestException } from '@nestjs/common';
import {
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
