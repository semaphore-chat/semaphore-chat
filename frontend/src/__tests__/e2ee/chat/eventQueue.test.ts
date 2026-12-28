import { describe, expect, it, vi } from 'vitest';
import { clearDmOrder, inDmOrder } from '../../../e2ee/chat/eventQueue';

describe('the order of a DM’s events', () => {
  it('goes on after an event that failed', async () => {
    const after = vi.fn();
    const failed = inDmOrder('a', () => Promise.reject(new Error('x')));
    const next = inDmOrder('a', after);
    await Promise.allSettled([failed, next]);
    expect(after).toHaveBeenCalled();
    const later = vi.fn();
    inDmOrder('a', later);
    expect(later).toHaveBeenCalled();
  });

  it('carries out nothing that still waited at sign-out', async () => {
    let go!: () => void;
    const after = vi.fn();
    void inDmOrder('b', () => new Promise<void>((resolve) => (go = resolve)));
    const waiting = inDmOrder('b', after);
    clearDmOrder();
    go();
    await waiting;
    expect(after).not.toHaveBeenCalled();
  });
});
