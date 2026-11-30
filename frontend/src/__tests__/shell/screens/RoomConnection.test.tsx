/**
 * The stage's connection panel: "Open debug panel" closes the overlay and opens the call's debug sheet (the same
 * store Ctrl+Shift+D toggles).
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { screen, waitFor } from '@testing-library/react';

const conn = vi.hoisted(() => ({
  info: { bars: 2 as const, label: 'Good', tone: 'positive' as const },
  stats: { pingMs: 42, route: 'Direct' as const },
}));

vi.mock('../../../data/connectionQuality', () => ({
  useConnectionQuality: () => conn.info,
  useConnectionStats: () => conn.stats,
}));
vi.mock('../../../kit', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../../../kit')>()),
  useWidthRange: () => 'wide',
}));
vi.mock('../../../data/touchFirst', () => ({ useTouchFirst: () => false }));

import { RoomConnection } from '../../../shell/lounge/screens/room/RoomConnection';
import { closeVoiceDebugSheet, isVoiceDebugSheetOpen } from '../../../data/voiceDebugSheet';
import { renderWithKit } from '../../test-utils/renderWithKit';

beforeEach(() => {
  closeVoiceDebugSheet();
});
afterEach(() => {
  closeVoiceDebugSheet();
});

describe('RoomConnection', () => {
  it('opens the debug sheet and closes the connection overlay', async () => {
    const { user } = renderWithKit(<RoomConnection />);

    await user.click(screen.getByRole('button', { name: 'Connection: Good' }));
    expect(screen.getByRole('dialog', { name: 'Connection' })).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: 'Open debug panel' }));

    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Connection' })).toBeNull());
    expect(isVoiceDebugSheetOpen()).toBe(true);
  });
});
