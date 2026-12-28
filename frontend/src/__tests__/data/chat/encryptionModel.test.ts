import { describe, expect, it } from 'vitest';
import { boxFor, detailsFor, encryptedChat, placeLines } from '../../../data/chat/encryptionModel';
import type { ChatView, RecordLine } from '../../../e2ee/device';
import { e2eeChatView, e2eeSnapshot } from '../../../stories/fixtures/e2ee';
import type { Message } from '../../../types/message.type';

const two = { isGroup: false, others: 1 };
const asked = { user: 'them', device: 'd', record: { number: 2, hash: 'h' } };

const box = (view: ChatView | null, more: object = {}, kind = two) =>
  boxFor({ need: 'engine', snapshot: e2eeSnapshot(more), view, kind }).kind;

describe('what stands above or instead of the box', () => {
  it.each([
    ['nothing in a readable chat', e2eeChatView(), {}, 'none'],
    ['nothing in an encrypted chat', e2eeChatView({ mode: 'encrypted' }), {}, 'none'],
    ['nothing while turning on', e2eeChatView({ turning: 'on', finishing: true }), {}, 'none'],
    ['the question after the other side turned it off', e2eeChatView({ mode: 'asked', asked }), {}, 'asked'],
    ['finishing setup', e2eeChatView({ finishing: true }), {}, 'finishing'],
    ['finishing setup of a chat never heard of', null, { finishingUnknown: true }, 'finishing'],
    ['waiting for a yes', e2eeChatView({ mode: 'encrypted' }), { phase: 'waiting' }, 'waiting'],
    ['stopped', e2eeChatView({ mode: 'encrypted' }), { phase: 'stopped', why: 'forked' }, 'stopped'],
    ['stopped also where a question was', e2eeChatView({ mode: 'asked', asked }), { phase: 'stopped', why: 'removed' }, 'stopped'],
    ['a newer version', e2eeChatView({ mode: 'encrypted', tooNew: true }), {}, 'too_new'],
  ] as const)('%s', (_name, view, more, expected) => {
    expect(box(view, more)).toBe(expected);
  });

  it('keeps a readable chat open while this device is stopped', () => {
    expect(box(e2eeChatView(), { phase: 'stopped', why: 'forked' })).toBe('none');
  });

  it('is nothing where no engine is needed, or the chat is not known yet', () => {
    const view = e2eeChatView({ mode: 'asked', asked });
    expect(boxFor({ need: 'none', snapshot: e2eeSnapshot(), view, kind: two }).kind).toBe('none');
    expect(boxFor({ need: 'unknown', snapshot: e2eeSnapshot(), view, kind: two }).kind).toBe('none');
    expect(boxFor({ need: 'engine', snapshot: e2eeSnapshot(), view, kind: null }).kind).toBe('none');
  });

  it('follows the gate for a group', () => {
    const unsure = { finishingUnknown: true };
    expect(box(null, unsure, { isGroup: true, others: 1 })).toBe('finishing');
    // A group this device knows as encrypted says so on an unconfirmed browser
    const known = e2eeChatView({ mode: 'encrypted' });
    expect(box(known, { phase: 'waiting' }, { isGroup: true, others: 3 })).toBe('waiting');
    // Two or more others: the send goes past the gate
    expect(box(null, unsure, { isGroup: true, others: 3 })).toBe('none');
  });

  it.each([
    ['finishing_setup', 'unreadable', 'finishing'],
    ['no_keys', 'unreadable', 'no_keys'],
    ['no_keys', 'too_new', 'too_new'],
    ['too_old', 'no_web_locks', 'too_old'],
  ] as const)('without an engine: %s (%s)', (blocked, why, expected) => {
    const snapshot = e2eeSnapshot({ phase: why === 'no_web_locks' ? 'stopped' : 'unreadable', why });
    const input = { need: 'engine', snapshot, view: null, kind: two } as const;
    expect(boxFor({ ...input, withoutEngine: { blocked } }).kind).toBe(expected);
    // Not yet answered, or the person chose: the box as ever
    expect(boxFor(input).kind).toBe('none');
    expect(boxFor({ ...input, withoutEngine: { leave: {} as never } }).kind).toBe('none');
  });
});

const details = (view: ChatView | null, more: object = {}, settingOn = true, kind = two) =>
  detailsFor({ settingOn, need: 'engine', snapshot: e2eeSnapshot(more), view, kind, chat: 'c' });
const failedOn = (why: string) => ({ tells: [{ id: 1, what: { type: 'could_not_turn_on', chat: 'c', why } }] });

describe('the row in the details', () => {
  it('offers to turn on, or says why not', () => {
    expect(details(null)).toEqual({ state: 'off' });
    expect(details(null, { phase: 'waiting' })).toEqual({ state: 'not_ready', who: 'me' });
    expect(details(null, failedOn('E2EE_PEOPLE_NOT_READY'))).toEqual({ state: 'not_ready', who: 'them' });
    expect(details(null, failedOn('E2EE_CHANGES_FULL'))).toEqual({ state: 'failed_on', reason: 'often' });
    expect(details(null, failedOn('429'))).toEqual({ state: 'failed_on', reason: 'often' });
    expect(details(null, failedOn('400'))).toEqual({ state: 'failed_on', reason: 'other' });
  });

  it('shows on and turning', () => {
    expect(details(e2eeChatView({ mode: 'encrypted' }))).toEqual({ state: 'on', canTurnOff: true, offFailed: false });
    expect(details(e2eeChatView({ mode: 'asked', asked }))).toEqual({ state: 'asked', asked, canChoose: true });
    expect(details(e2eeChatView({ turning: 'on' }))).toEqual({ state: 'turning', to: 'on' });
  });

  it('is not there for a group, or with the setting off unless the chat is encrypted', () => {
    expect(details(null, {}, true, { isGroup: true, others: 1 })).toBeNull();
    expect(details(null, {}, false)).toBeNull();
    expect(details(e2eeChatView({ mode: 'encrypted' }), {}, false)).toMatchObject({ state: 'on' });
  });
});

describe('encryptedChat', () => {
  it('counts turning on', () => {
    expect(encryptedChat(null)).toBe(false);
    expect(encryptedChat(e2eeChatView())).toBe(false);
    expect(encryptedChat(e2eeChatView({ turning: 'on' }))).toBe(true);
    expect(encryptedChat(e2eeChatView({ mode: 'asked', asked }))).toBe(true);
  });
});

const row = (id: string, minute: number, sealed = false) =>
  ({ id, sentAt: `2026-01-01T00:${String(minute).padStart(2, '0')}:00.000Z`, ...(sealed ? { sealed: 'x' } : {}) }) as Message;
const line = (number: number, at: number | null, kind: RecordLine['kind'] = 'on'): RecordLine => ({
  number,
  kind,
  user: 'me',
  device: 'd',
  at: at === null ? null : `2026-01-01T00:${String(at).padStart(2, '0')}:00.000Z`,
});

describe('where the lines go', () => {
  const rows = [row('a', 1), row('b', 3, true), row('c', 5, true)];
  const all = { hasOlder: false, reachesPresent: true };
  const where = (lines: RecordLine[], opts = all, list: Message[] = rows) => {
    const placed = placeLines(list, lines, opts);
    return {
      before: [...placed.before].map(([id, on]) => [id, on.map((l) => l.number)]),
      after: placed.after.map((l) => l.number),
    };
  };

  it('stands between the rows the time says, or under the newest', () => {
    expect(where([line(1, 2), line(2, 9, 'off')])).toEqual({ before: [['b', [1]]], after: [2] });
    expect(where([line(1, 0)], all, [])).toEqual({ before: [], after: [1] });
  });

  it('keeps record order, and stands above the first sealed row without a time or with one going back', () => {
    expect(where([line(1, null)])).toEqual({ before: [['b', [1]]], after: [] });
    expect(where([line(1, 4), line(2, 1, 'off')])).toEqual({ before: [['c', [1, 2]]], after: [] });
  });

  it('leaves out what belongs to a page not loaded', () => {
    expect(where([line(1, 0)], { hasOlder: true, reachesPresent: true })).toEqual({ before: [], after: [] });
    expect(where([line(1, 9)], { hasOlder: false, reachesPresent: false })).toEqual({ before: [], after: [] });
  });

  it('marks the days above the first "on"', () => {
    expect([...placeLines(rows, [line(1, 4)], all).readableDays]).toEqual(['a', 'b']);
    expect([...placeLines(rows, [line(1, 4, 'off')], all).readableDays]).toEqual([]);
  });
});
