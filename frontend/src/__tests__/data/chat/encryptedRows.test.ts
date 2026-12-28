/** What the rows of an encrypted chat say: marks, unsent reasons, quotes, and the limit. */
import { describe, expect, it } from 'vitest';
import { placeLines, removedMarks, unsentFor } from '../../../data/chat/encryptionModel';
import { toQuoteView } from '../../../data/chat/messageRowModel';
import * as words from '../../../data/chat/encryptionWords';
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
  const at = { me: 'me', name: 'Anna', view: e2eeChatView(), removing: 'Firefox' };

  it.each([
    [{ why: 'started_over', user: 'them' }, words.startedOverUnsent('Anna'), ['send']],
    [{ why: 'checking', user: 'them' }, words.checkingUnsent('Anna'), ['retry']],
    [{ why: 'server_lost', user: 'them' }, words.serverLostUnsent('Anna'), ['retry']],
    [{ why: 'removing' }, words.removingUnsent('Firefox'), ['retry']],
    [{ why: 'no_record' }, words.NO_RECORD_UNSENT, ['retry', 'turn_on']],
    [{ why: 'no_list', user: 'them' }, words.noListUnsent('Anna'), ['retry']],
    [{ why: 'no_list', user: 'me' }, words.noListUnsent(null), ['retry']],
    [{ why: 'waiting' }, words.WAITING_UNSENT, ['start_over', 'retry']],
  ] as const)('%o', (blocked, text, actions) => {
    const said = unsentFor(blocked as never, at);
    expect(said!.actions).toEqual(actions);
    expect(said!.text).toBe(text);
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

  it('gives a sealed message’s notification the app’s words', () => {
    const notification = { id: 'n', type: 'USER_MENTION', message: { id: 'm', spans: stand } } as never;
    expect(toInboxMention(notification).preview).toBe('Encrypted message');
  });
});
