/** What the rows of an encrypted chat say: marks, unsent reasons, quotes, and the limit. */
import { describe, expect, it } from 'vitest';
import { placeLines, removedMarks, unsentFor } from '../../../data/chat/encryptionModel';
import { toQuoteView } from '../../../data/chat/messageRowModel';
import * as words from '../../../data/chat/encryptionWords';
import * as deviceWords from '../../../data/e2eeDeviceWords';
import { fitsEncrypted } from '../../../e2ee/chat/outbox';
import { toDmConversation, toInboxMention } from '../../../data/inbox';
import type { RecordLine } from '../../../e2ee/device';
import { e2eeChatView } from '../../../stories/fixtures/e2ee';
import type { Message } from '../../../types/message.type';

const row = (id: string, at: number, more: object = {}) =>
  ({ id, authorId: 'them', sentAt: new Date(at).toISOString(), spans: [], attachments: [], ...more }) as unknown as Message;

const line = (on: boolean, at: number): RecordLine =>
  ({ number: on ? 1 : 2, kind: on ? 'on' : 'off', by: 'me', at: new Date(at).toISOString(), after: null }) as unknown as RecordLine;

describe('"Not encrypted"', () => {
  it('marks a readable message sent while the chat was encrypted, and no sealed or unsent one', () => {
    const rows = [
      row('before', 1000),
      row('plain', 3000),
      row('sealed', 4000, { sealedState: { state: 'open' } }),
      row('unsent', 5000, { sendStatus: 'failed' }),
      row('after', 9000),
    ];
    const placed = placeLines(rows, [line(true, 2000), line(false, 8000)], { hasOlder: false, reachesPresent: true });
    expect([...placed.unencrypted]).toEqual(['plain']);
  });
});

describe('"Sent from a removed device"', () => {
  it('marks the rows the test picks', () => {
    const rows = [row('a', 1), row('b', 2)];
    expect([...removedMarks(rows, (one) => one.id === 'b')]).toEqual(['b']);
  });
});

describe('why a message is unsent', () => {
  const at = { me: 'me', name: 'Anna', view: e2eeChatView(), removing: 'Firefox', phase: 'listed', why: null } as const;

  it.each([
    [{ why: 'started_over', user: 'them' }, words.startedOverUnsent('Anna'), ['send']],
    [{ why: 'checking', user: 'them' }, words.checkingUnsent('Anna'), ['retry']],
    [{ why: 'server_lost', user: 'them' }, words.serverLostUnsent('Anna'), ['retry']],
    [{ why: 'removing' }, words.removingUnsent('Firefox'), ['retry']],
    [{ why: 'no_record' }, words.NO_RECORD_UNSENT, ['retry', 'turn_on']],
    [{ why: 'no_list', user: 'them' }, words.noListUnsent('Anna'), ['retry']],
    [{ why: 'no_list', user: 'me' }, words.noListUnsent(null), ['retry']],
    [{ why: 'waiting' }, words.COULD_NOT_SEND, ['retry']],
  ] as const)('%o', (blocked, text, actions) => {
    const said = unsentFor(blocked as never, at);
    expect(said!.actions).toEqual(actions);
    expect(said!.text).toBe(text);
  });

  it('says to say yes only where the device waits for one', () => {
    const said = unsentFor({ why: 'waiting' } as never, { ...at, phase: 'waiting' })!;
    expect(said).toMatchObject({ text: words.WAITING_UNSENT, actions: ['start_over', 'retry'] });
  });

  it.each([
    [{ why: 'removed' }, 'stopped', 'removed', deviceWords.REMOVED],
    [{ why: 'stopped' }, 'stopped', 'removed', deviceWords.REMOVED],
    [{ why: 'stopped' }, 'stopped', 'forked', deviceWords.DISAGREE],
    [{ why: 'stopped' }, 'stopped', 'started_over', words.STARTED_OVER_ELSEWHERE],
    [{ why: 'stopped' }, 'listed', null, words.COULD_NOT_SEND],
  ] as const)('names why the device stopped: %o %s %s', (blocked, phase, why, text) => {
    expect(unsentFor(blocked as never, { ...at, phase, why })!.text).toBe(text);
  });

  it('keeps the count of restarts the row was drawn with for "Send"', () => {
    const said = unsentFor({ why: 'started_over', user: 'them', count: 2 } as never, at)!;
    expect(said).toMatchObject({ user: 'them', count: 2 });
  });

  it('is only waiting while encryption is being turned on, with nothing but Delete', () => {
    const view = e2eeChatView({ turning: 'on' });
    expect(unsentFor({ why: 'turning_on' }, { ...at, view })).toEqual({ text: words.WAITING_FOR_ON, actions: [], quiet: true });
  });

  it('names no device that has no name', () => {
    expect(unsentFor({ why: 'removing' }, { ...at, removing: null })!.text).toBe('Not sent. A device is still being removed.');
  });

  it('offers the server’s devices only where there are some to take', () => {
    const offer = { user: 'them', head: null, claims: [], claims_over: true, offered: null };
    expect(unsentFor({ why: 'server_lost', user: 'them' } as never, at)!.actions).toEqual(['retry']);
    const view = e2eeChatView({ offers: [offer] as never });
    expect(unsentFor({ why: 'server_lost', user: 'them' } as never, { ...at, view })!.actions).toContain('use_devices');
  });
});

describe('the quote of an encrypted message', () => {
  const replyTo = { id: 'q', authorId: null, sealed: true } as unknown as NonNullable<Message['replyTo']>;

  it('has the words of the loaded, opened original', () => {
    const original = row('q', 1, { sealedState: { state: 'open' }, spans: [{ type: 'PLAINTEXT', text: 'lunch?' }] });
    expect(toQuoteView(replyTo, original)).toMatchObject({ line: 'lunch?', authorId: 'them' });
  });

  it('names a quoted message that is only files "Attachment"', () => {
    const original = row('q', 1, { sealedState: { state: 'open' }, spans: [], attachments: [{ id: 'f' }] });
    expect(toQuoteView(replyTo, original)!.line).toBe(words.ATTACHMENT);
  });

  it.each([['not loaded', undefined], ['not open', row('q', 1, { sealedState: { state: 'waiting' } })]])(
    'says "Encrypted message" for one that is %s',
    (_name, original) => {
      expect(toQuoteView(replyTo, original)!.line).toBe(words.ENCRYPTED_MESSAGE);
    },
  );
});

describe('the limit of an encrypted message', () => {
  const span = (length: number) => [{ type: 'PLAINTEXT', text: 'a'.repeat(length) }] as never;
  it('is one rule for the field and the send', () => {
    expect(fitsEncrypted(span(100), null)).toBe(true);
    expect(fitsEncrypted(span(200_000), null)).toBe(false);
  });

  it('counts the entries of the files that will be named', () => {
    // Bytes that are no text, so that the byte limit is the one that binds
    const filled = (length: number) => [{ type: 'PLAINTEXT', text: 'x', communityId: 'a'.repeat(length) }] as never;
    // The most that fits alone
    let fits = 0;
    for (let over = 200_000; over - fits > 1; ) {
      const middle = Math.floor((fits + over) / 2);
      if (fitsEncrypted(filled(middle), null)) fits = middle;
      else over = middle;
    }
    const files = Array.from({ length: 10 }, (_, i) => new File(['x'], `${'n'.repeat(200)}${i}.png`, { type: 'image/png' }));
    expect(fitsEncrypted(filled(fits), null, [])).toBe(true);
    expect(fitsEncrypted(filled(fits), null, files)).toBe(false);
    expect(fitsEncrypted(span(100), null, files)).toBe(true);
    expect(fitsEncrypted([], null, files.slice(0, 1))).toBe(true);
  });
});

describe('the inbox', () => {
  const stand = [{ type: 'PLAINTEXT', text: words.SEALED_NOTIFICATION_TEXT }];
  const group = {
    id: 'g',
    isGroup: false,
    name: null,
    members: [],
    lastMessage: { id: 'l', authorId: 'them', sentAt: '2026-12-01T10:00:00Z', spans: stand, sealed: 'AA', revision: 0 },
  } as never;
  const context = { me: 'me', unread: () => 0, presence: () => null as never, callDmGroupId: null };

  it.each([
    [null, 'Encrypted message'],
    [[{ type: 'PLAINTEXT', text: 'lunch?' }], 'lunch?'],
  ])('shows the words of an encrypted chat only where opened (%#)', (spans, preview) => {
    const shown = toDmConversation(group, { ...context, encryption: () => ({ encrypted: true, spans: spans as never }) });
    expect(shown).toMatchObject({ preview, encrypted: true });
  });

  it('says an attachment was sent where the opened message has no text', () => {
    const shown = toDmConversation(group, {
      ...context,
      encryption: () => ({ encrypted: true, spans: [], files: true }),
    });
    expect(shown.preview).toBe(words.SENT_AN_ATTACHMENT);
  });

  it('gives a sealed message’s notification the app’s words', () => {
    const notification = { id: 'n', type: 'USER_MENTION', directMessageGroupId: 'g', message: { id: 'm', spans: stand } } as never;
    expect(toInboxMention(notification).preview).toBe('Encrypted message');
  });

  it('leaves those words alone in a channel, where somebody wrote them', () => {
    const notification = { id: 'n', type: 'USER_MENTION', channelId: 'c', message: { id: 'm', spans: stand } } as never;
    expect(toInboxMention(notification).preview).toBe(words.SEALED_NOTIFICATION_TEXT);
  });
});
