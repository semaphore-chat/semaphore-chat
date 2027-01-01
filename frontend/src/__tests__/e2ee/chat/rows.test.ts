import { describe, expect, it } from 'vitest';
import types from '../../../api-client/types.gen.ts?raw';
import { applyOpened, FIELD_SOURCE, mergeRow, SEALED_STAND_IN, unopened } from '../../../e2ee/chat/rows';
import type { Message, SealedState } from '../../../types/message.type';
import { createMessage } from '../../test-utils';

const words = (text: string) => [{ type: 'PLAINTEXT' as never, text }];
const DM = { channelId: null, directMessageGroupId: 'd' };
const is = (state: SealedState['state'], revision = 0): SealedState => ({
  state,
  keyRef: 'k',
  revision,
  // Only an opened row names the device
  device: state === 'open' ? 'device' : null,
});
const row = (state: SealedState['state'], revision = 0, text = `r${revision}`): Message =>
  createMessage({
    ...DM,
    id: 'm',
    spans: state === 'open' ? words(text) : [],
    sealed: `bytes${revision}`,
    revision,
    sealedState: is(state, revision),
  });

describe('one row over another', () => {
  it('leaves readable rows alone', () => {
    const next = createMessage();
    expect(mergeRow(createMessage({ id: next.id }), next)).toBe(next);
    expect(mergeRow(undefined, next)).toBe(next);
  });

  it('never lets a lower revision replace a higher one', () => {
    for (const lower of ['open', 'waiting', 'damaged'] as const) {
      const merged = mergeRow(row('open', 2), row(lower, 1));
      expect(merged).toMatchObject({ spans: words('r2'), revision: 2, sealed: 'bytes2' });
    }
  });

  it('keeps an opened row when the same one arrives not open', () => {
    expect(mergeRow(row('open', 1), row('waiting', 1)).spans).toEqual(words('r1'));
  });

  it('keeps the old text until a newer revision is open', () => {
    const merged = mergeRow(row('open', 1), row('waiting', 2));
    expect(merged).toMatchObject({ spans: words('r1'), revision: 1 });
    expect(merged.pendingSealed).toMatchObject({ sealed: 'bytes2', revision: 2 });
    // The same revision read again meanwhile does not forget it
    expect(mergeRow(merged, row('open', 1)).pendingSealed).toEqual(merged.pendingSealed);
    const patched = applyOpened(merged, row('open', 2));
    expect(patched).toMatchObject({ spans: words('r2'), revision: 2 });
    expect(patched.pendingSealed).toBeUndefined();
  });

  it('takes a newer revision that is open, damaged or too new', () => {
    for (const state of ['open', 'damaged', 'too_new'] as const) {
      expect(mergeRow(row('open', 1), row(state, 2)).sealedState?.state).toBe(state);
    }
  });

  it('does not believe a readable answer about an encrypted message', () => {
    const readable = createMessage({ ...DM, id: 'm', spans: words('from the server') });
    expect(mergeRow(row('open', 1), readable).spans).toEqual(words('r1'));
    const removed = createMessage({ ...DM, id: 'm', spans: [], deletedAt: 'now' });
    expect(mergeRow(row('open', 1), removed).spans).toEqual([]);
  });

  it('empties an answer that was not opened of the stand-in', () => {
    const wire = createMessage({ ...DM, id: 'm', spans: words(SEALED_STAND_IN), sealed: 'bytes1', revision: 1 });
    expect(mergeRow(undefined, wire)).toMatchObject({ spans: [], sealedState: { state: 'waiting' } });
    expect(mergeRow(row('open', 1), wire).spans).toEqual(words('r1'));
    expect(unopened(wire).spans).toEqual([]);
  });

  it('keeps my own unsent text when its echo is not open yet', () => {
    const mine = createMessage({ ...DM, id: 'pending-1', spans: words('typed'), sendStatus: 'pending' });
    expect(mergeRow(mine, row('waiting')).spans).toEqual(words('typed'));
    expect(mergeRow(mine, row('open')).spans).toEqual(words('r0'));
  });
});

describe('the files of an opened row', () => {
  const files = [{ id: 'f', key: 'k', hash: 'h', name: 'a', mime: 'b', size: 1 }];
  const attachments = [{ id: 'sealed:m:f' }] as unknown as Message['attachments'];
  const withFiles = (revision = 0) => ({ ...row('open', revision), sealedFiles: files, attachments });

  it('stay when the server answers without them', () => {
    for (const next of [row('waiting'), { ...row('open'), sealed: undefined, sealedState: undefined }]) {
      expect(mergeRow(withFiles(), next)).toMatchObject({ sealedFiles: files, attachments });
    }
  });

  it('follow a newer revision, and arrive with a late opening', () => {
    const newer = { ...row('open', 1), sealedFiles: [], attachments: [] };
    expect(mergeRow(withFiles(), newer)).toMatchObject({ sealedFiles: [], attachments: [] });
    expect(applyOpened(row('waiting'), withFiles())).toMatchObject({ sealedFiles: files, attachments });
  });

  it('are gone from a removed message', () => {
    const removed = mergeRow(withFiles(), { ...row('waiting'), deletedAt: new Date().toISOString() });
    expect(removed).toMatchObject({ attachments: [], sealedFiles: undefined });
  });
});

describe('an opened row and the server', () => {
  it('has a source for every field of MessageDto', () => {
    const dto = types.split('export type MessageDto = {')[1].split('\n};')[0];
    const fields = [...dto.matchAll(/^ {4}(\w+)\??:/gm)].map((match) => match[1]);
    expect(fields.sort()).toEqual(Object.keys(FIELD_SOURCE).sort());
  });

  /** A row where the server says something else in every field. */
  const other = (over: Partial<Message> = {}) =>
    ({
      ...Object.fromEntries(Object.keys(FIELD_SOURCE).map((field) => [field, `other ${field}`])),
      spans: words('other'),
      attachments: ['other'],
      replyTo: { id: 'other', authorId: 'x', spans: words('other'), sentAt: '', deletedAt: null },
      deletedAt: null,
      revision: 1,
      ...over,
    }) as unknown as Message;

  it('takes from a later row of the server only what is the server’s', () => {
    const old = row('open', 1);
    for (const next of [other({ sealed: undefined }), other({ sealed: 'bytes1', sealedState: is('damaged', 1) })]) {
      const merged = mergeRow(old, next);
      for (const [field, source] of Object.entries(FIELD_SOURCE)) {
        const name = field as keyof Message;
        // Sealed reaction sets have tests of their own (reactionsOpening.test.ts)
        if (source === 'sets') continue;
        expect([field, merged[name]]).toEqual([field, source === 'server' ? next[name] : old[name]]);
      }
    }
  });

  it('keeps its author and chat, but lets the author become nobody', () => {
    const old = row('open', 1);
    expect(mergeRow(old, { ...row('waiting', 1), authorId: 'x' }).authorId).toBe(old.authorId);
    expect(mergeRow(old, { ...row('open', 2), authorId: 'x' })).toMatchObject({ authorId: old.authorId, revision: 1 });
    expect(mergeRow(old, { ...row('waiting', 1), authorId: null }).authorId).toBeNull();
    // Also after a later revision could not be read
    const damaged = mergeRow(old, row('damaged', 2));
    expect(mergeRow(damaged, { ...row('open', 3), authorId: 'x' })).toMatchObject({ authorId: old.authorId, revision: 2 });
    const late = { ...row('waiting', 1), authorId: 'x' };
    expect(applyOpened(late, row('open', 1))).toBe(late);
  });

  it('stays removed', () => {
    const removed = mergeRow(row('open', 1), createMessage({ ...DM, id: 'm', spans: [], deletedAt: 'now' }));
    const back = createMessage({ ...DM, id: 'm', spans: words('back') });
    expect(mergeRow(removed, back)).toBe(removed);
    const wire = createMessage({ ...DM, id: 'm', spans: words(SEALED_STAND_IN), deletedAt: 'now' });
    const never = unopened(wire);
    expect(mergeRow(never, back)).toBe(never);
  });

  it('is damaged if the server puts it in a channel', () => {
    const wire = createMessage({ spans: words(SEALED_STAND_IN), sealed: 'b', channelId: 'c', directMessageGroupId: 'd' });
    const marked = unopened(wire);
    expect(marked).toMatchObject({ channelId: null, spans: [], sealedState: { state: 'damaged' } });
    expect(unopened(marked)).toBe(marked);
  });

  it('keeps my sent text after the answer, while its echo is not open', () => {
    const sent = createMessage({ ...DM, id: 'm', spans: words('typed'), clientId: 'pending-1' });
    const merged = mergeRow(sent, row('waiting'));
    expect(merged.spans).toEqual(words('typed'));
    expect(mergeRow(merged, row('waiting')).spans).toEqual(words('typed'));
    expect(mergeRow(merged, row('open')).spans).toEqual(words('r0'));
  });
});

describe('a row opened late', () => {
  it('is applied only to the bytes and revision that wait, and not to a removed row', () => {
    const opened = row('open', 1);
    expect(applyOpened(row('waiting', 1), opened).spans).toEqual(words('r1'));
    for (const other of [
      row('waiting', 2),
      { ...row('waiting', 1), sealed: 'others' },
      { ...row('waiting', 1), id: 'n' },
      { ...row('waiting', 1), deletedAt: 'now' },
      row('open', 1, 'newer words'),
    ]) {
      expect(applyOpened(other, opened)).toBe(other);
    }
    const waiting = row('waiting', 1);
    expect(applyOpened(waiting, row('waiting', 1))).toBe(waiting);
  });
});
