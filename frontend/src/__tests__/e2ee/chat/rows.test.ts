import { describe, expect, it } from 'vitest';
import { applyOpened, mergeRow, SEALED_STAND_IN, unopened } from '../../../e2ee/chat/rows';
import type { Message, SealedState } from '../../../types/message.type';
import { createMessage } from '../../test-utils';

const words = (text: string) => [{ type: 'PLAINTEXT' as never, text }];
const is = (state: SealedState['state'], revision = 0): SealedState => ({
  state,
  keyRef: 'k',
  revision,
  device: null,
  removedDevice: false,
});
const row = (state: SealedState['state'], revision = 0, text = `r${revision}`): Message =>
  createMessage({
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
    expect(merged.pendingSealed).toEqual({ sealed: 'bytes2', revision: 2 });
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
    const readable = createMessage({ id: 'm', spans: words('from the server') });
    expect(mergeRow(row('open', 1), readable).spans).toEqual(words('r1'));
    const removed = createMessage({ id: 'm', spans: [], deletedAt: 'now' });
    expect(mergeRow(row('open', 1), removed).spans).toEqual([]);
  });

  it('empties an answer that was not opened of the stand-in', () => {
    const wire = createMessage({ id: 'm', spans: words(SEALED_STAND_IN), sealed: 'bytes1', revision: 1 });
    expect(mergeRow(undefined, wire)).toMatchObject({ spans: [], sealedState: { state: 'waiting' } });
    expect(mergeRow(row('open', 1), wire).spans).toEqual(words('r1'));
    expect(unopened(wire).spans).toEqual([]);
  });

  it('keeps my own unsent text when its echo is not open yet', () => {
    const mine = createMessage({ id: 'pending-1', spans: words('typed'), sendStatus: 'pending' });
    expect(mergeRow(mine, row('waiting')).spans).toEqual(words('typed'));
    expect(mergeRow(mine, row('open')).spans).toEqual(words('r0'));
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
