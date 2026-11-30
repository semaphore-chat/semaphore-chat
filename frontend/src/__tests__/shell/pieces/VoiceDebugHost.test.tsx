/**
 * The Lounge's voice debug host: Ctrl+Shift+D (key `D`) toggles the debug sheet's store, the lazily loaded sheet
 * follows it, and once the host is unmounted the shortcut is gone and the store is closed.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen } from '@testing-library/react';
import { closeVoiceDebugSheet, isVoiceDebugSheetOpen } from '../../../data/voiceDebugSheet';
import { VoiceDebugHost } from '../../../shell/lounge/pieces/call/VoiceDebugHost';

vi.mock('../../../shell/lounge/screens/room/RoomDebugSheet', () => ({
  RoomDebugSheet: () => <div>Debug sheet</div>,
}));

beforeEach(() => {
  closeVoiceDebugSheet();
});
afterEach(() => {
  closeVoiceDebugSheet();
});

describe('VoiceDebugHost', () => {
  it('toggles the sheet with Ctrl+Shift+D and forgets the shortcut after unmount', async () => {
    const { unmount } = render(<VoiceDebugHost inCall />);
    expect(isVoiceDebugSheetOpen()).toBe(false);

    fireEvent.keyDown(window, { key: 'D', ctrlKey: true, shiftKey: true });
    expect(isVoiceDebugSheetOpen()).toBe(true);
    await screen.findByText('Debug sheet');

    fireEvent.keyDown(window, { key: 'D', ctrlKey: true, shiftKey: true });
    expect(isVoiceDebugSheetOpen()).toBe(false);

    fireEvent.keyDown(window, { key: 'D', ctrlKey: true, shiftKey: true });
    expect(isVoiceDebugSheetOpen()).toBe(true);

    unmount();
    expect(isVoiceDebugSheetOpen()).toBe(false);

    fireEvent.keyDown(window, { key: 'D', ctrlKey: true, shiftKey: true });
    expect(isVoiceDebugSheetOpen()).toBe(false);
  });
});
