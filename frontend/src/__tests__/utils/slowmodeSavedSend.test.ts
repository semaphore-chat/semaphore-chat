/**
 * A send whose answer was lost but whose message is found saved under its nonce counts as delivered, for slow
 * mode, from when it was sent.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, renderHook } from '@testing-library/react';
import { clearSlowmode, useSlowmodeWait } from '../../data/slowmode';
import { messagesQueryKeyFor, reconcileAfterSend } from '../../utils/optimisticSend';
import { VoiceSessionType } from '../../contexts/VoiceContext';
import { createMessage, createTestQueryClient } from '../test-utils';

const sentAt = '2026-01-01T00:00:00.000Z';
const queryKey = messagesQueryKeyFor(VoiceSessionType.Channel, 'ch-1');

function loseTheAnswer(cached: ReturnType<typeof createMessage>[]) {
  const queryClient = createTestQueryClient();
  queryClient.setQueryData(queryKey, { pages: [{ messages: cached }], pageParams: [''] });
  const optimistic = createMessage({ id: 'optimistic-1', channelId: 'ch-1', clientNonce: 'n-1', sentAt });
  reconcileAfterSend(queryClient, queryKey, 'optimistic-1', optimistic, { success: false, error: new Error('lost') });
  return renderHook(() => useSlowmodeWait('ch-1', 30)).result.current;
}

describe('slow mode after a lost answer', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date('2026-01-01T00:00:10.000Z'));
    clearSlowmode();
  });
  afterEach(() => {
    cleanup();
    vi.useRealTimers();
    clearSlowmode();
  });

  it('counts a message found saved under the nonce from when it was sent', () => {
    const saved = createMessage({ id: 'm-1', channelId: 'ch-1', clientNonce: 'n-1', sentAt });
    expect(loseTheAnswer([saved])).toBe('Slow mode: you can send again in 20 s');
  });

  it('starts no wait when nothing was saved', () => {
    expect(loseTheAnswer([])).toBeNull();
  });
});
