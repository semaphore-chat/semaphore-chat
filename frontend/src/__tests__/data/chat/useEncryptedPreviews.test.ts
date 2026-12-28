/** The inbox's last messages of encrypted chats: which get the icon, and the words this tab could open. */
import { renderHook, waitFor, act } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { DmGroupResponseDto } from '../../../api-client/types.gen';
import { useEncryptedPreviews } from '../../../data/chat/useEncryptedPreviews';

const state = vi.hoisted(() => ({
  opened: new Map<string, { sealed: string; spans: unknown[] }>(),
  late: null as (() => void) | null,
  view: { chats: {} as Record<string, unknown>, saves: 0 },
  open: vi.fn(),
}));

vi.mock('../../../e2ee/chat/opener', () => ({
  openMessages: state.open,
  subscribeOpenedLate: (listener: () => void) => {
    state.late = listener;
    return () => {};
  },
}));
vi.mock('../../../e2ee/chat/openedStore', () => ({ openedOf: (id: string) => state.opened.get(id) }));
vi.mock('../../../data/e2eeDevices', () => ({ useE2eeView: () => state.view }));

const spans = [{ type: 'PLAINTEXT', text: 'porridge' }];
const group = (id: string, last: object | null) => ({ id, lastMessage: last }) as unknown as DmGroupResponseDto;
const sealed = group('g1', { id: 'm1', authorId: 'them', sealed: 'box', revision: 0, sentAt: '2026-01-01T00:00:00Z' });
const plain = group('g2', { id: 'm2', authorId: 'them', sentAt: '2026-01-01T00:00:00Z' });

beforeEach(() => {
  state.opened.clear();
  state.view = { chats: {}, saves: 0 };
  state.open.mockReset();
  state.open.mockImplementation(async () => {
    state.opened.set('m1', { sealed: 'box', spans });
    return [{ sealedState: { state: 'open' } }];
  });
});

describe('useEncryptedPreviews', () => {
  it('opens the sealed last message and gives its words; a readable one is left alone', async () => {
    const groups = [sealed, plain];
    const { result } = renderHook(() => useEncryptedPreviews(groups));
    await waitFor(() => expect(result.current(sealed)).toEqual({ encrypted: true, spans }));
    expect(result.current(plain)).toEqual({ encrypted: false, spans: null });
    expect(state.open).toHaveBeenCalledTimes(1);
    expect(state.open).toHaveBeenCalledWith('g1', [expect.objectContaining({ id: 'm1', sealed: 'box' })]);
  });

  it('gives no words while it cannot be opened, and takes them when they arrive late', async () => {
    state.open.mockResolvedValue([{ sealedState: { state: 'waiting' } }]);
    const groups = [sealed];
    const { result } = renderHook(() => useEncryptedPreviews(groups));
    await waitFor(() => expect(state.open).toHaveBeenCalled());
    const before = result.current;
    expect(before(sealed)).toEqual({ encrypted: true, spans: null });
    state.opened.set('m1', { sealed: 'box', spans });
    act(() => state.late!());
    expect(result.current).not.toBe(before);
    expect(result.current(sealed).spans).toEqual(spans);
  });

  it('gives no words that were opened from an earlier text of the message', () => {
    state.open.mockResolvedValue([]);
    state.opened.set('m1', { sealed: 'earlier', spans });
    const { result } = renderHook(() => useEncryptedPreviews([sealed]));
    expect(result.current(sealed).spans).toBeNull();
  });

  it('goes by what the chat is now, where this device knows it', () => {
    state.view = { chats: { g2: { mode: 'encrypted', turning: null } }, saves: 0 };
    const { result } = renderHook(() => useEncryptedPreviews([plain]));
    expect(result.current(plain).encrypted).toBe(true);
  });
});
