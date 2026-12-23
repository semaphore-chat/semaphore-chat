/**
 * Who is offered Capture replay (`RoomControls`): only while your screen share is being recorded, as a button or, on
 * a phone, a row of More. The dialog stays when the share stops, and a dialog that could not load leaves the call's
 * controls in place.
 */
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { screen, within } from '@testing-library/react';

const m = vi.hoisted(() => ({ range: 'wide' as 'phone' | 'wide', model: null as unknown, broken: false }));

vi.mock('../../../kit', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../../../kit')>()),
  useWidthRange: () => m.range,
}));
vi.mock('../../../hooks/useVoiceConnection', () => ({
  useVoiceConnection: () => ({ state: {}, actions: { toggleVideo: vi.fn(), toggleScreenShare: vi.fn() } }),
}));
vi.mock('../../../data/callBar', () => ({ useCallBarModel: () => m.model }));
vi.mock('../../../data/touchFirst', () => ({ useTouchFirst: () => false }));
vi.mock('../../../hooks/useLocalMediaState', () => ({
  useLocalMediaState: () => ({ isCameraEnabled: false, isScreenShareEnabled: false, isMicrophoneEnabled: true }),
}));
vi.mock('../../../hooks/useVoicePublishPermissions', () => ({
  useVoicePublishPermissions: () => ({ canVideo: true, canShare: true, canSpeak: true }),
}));
// The dialog itself is CaptureDialog.test's; one that could not load reads as one that throws.
vi.mock('../../../shell/lounge/pieces/replay/CaptureDialog', () => ({
  default: ({ open }: { open: boolean }) => {
    if (m.broken) throw new Error('Failed to fetch dynamically imported module');
    return open ? <div role="dialog" aria-label="Capture Replay" /> : null;
  },
}));

import { RoomControls } from '../../../shell/lounge/screens/room/RoomControls';
import { ReplayBufferContext } from '../../../contexts/replayBufferActive';
import { DM_PLACE, fakeCallBarModel } from '../../../stories/fixtures/callBarFixtures';
import { renderWithKit } from '../../test-utils/renderWithKit';

const tree = (recording: boolean) => (
  <ReplayBufferContext.Provider value={{ isReplayBufferActive: recording }}>
    <RoomControls />
  </ReplayBufferContext.Provider>
);

beforeEach(() => {
  m.range = 'wide';
  m.broken = false;
  m.model = fakeCallBarModel({ place: DM_PLACE });
});

const button = () => screen.queryByRole('button', { name: 'Capture replay' });

describe('Capture replay in the call controls', () => {
  it('is offered only while your share is recorded', () => {
    const view = renderWithKit(tree(false));
    expect(button()).toBeNull();
    view.rerender(tree(true));
    expect(button()).toBeInTheDocument();
    view.rerender(tree(false));
    expect(button()).toBeNull();
  });

  it('opens the dialog, which stays when the share stops', async () => {
    const view = renderWithKit(tree(true));
    await view.user.click(button()!);
    expect(await screen.findByRole('dialog', { name: 'Capture Replay' })).toBeInTheDocument();
    view.rerender(tree(false));
    expect(screen.getByRole('dialog', { name: 'Capture Replay' })).toBeInTheDocument();
  });

  it('is a row of More on a phone', async () => {
    m.range = 'phone';
    const { user } = renderWithKit(tree(true));
    expect(button()).toBeNull();
    await user.click(screen.getByRole('button', { name: 'More' }));
    const more = await screen.findByRole('dialog', { name: 'More' });
    await user.click(within(more).getByText('Capture replay'));
    expect(await screen.findByRole('dialog', { name: 'Capture Replay' })).toBeInTheDocument();
  });

  it('keeps the call controls when the dialog could not load, and offers a retry', async () => {
    m.broken = true;
    const { user } = renderWithKit(tree(true));
    await user.click(button()!);
    expect(await screen.findByText("Couldn't load replay capture.")).toBeInTheDocument();
    m.broken = false;
    await user.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByRole('dialog', { name: 'Capture Replay' })).toBeInTheDocument();
    expect(screen.queryByText("Couldn't load replay capture.")).toBeNull();
  });
});
