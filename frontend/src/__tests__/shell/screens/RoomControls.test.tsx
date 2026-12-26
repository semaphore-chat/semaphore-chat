/**
 * The voice room's controls row (`RoomControlsView`): mic, Deafen, camera, Share, the soundboard, voice settings and
 * Leave on a wider layout; on a phone five 48 px controls (mic, Deafen, camera, More, Leave) with Share, the
 * soundboard and voice settings in the More Sheet, whose rows close it and open their feature.
 */
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';

const layout = vi.hoisted(() => ({ range: 'wide' as 'phone' | 'compact' | 'wide' }));
vi.mock('../../../kit', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../../../kit')>()),
  useWidthRange: () => layout.range,
}));

import {
  RoomControlsView,
  type RoomMoreAction,
  type RoomSoundboardControl,
  type RoomVoiceSettingsControl,
} from '../../../shell/lounge/screens/room/RoomControls';
import { fakeCallBarModel } from '../../../stories/fixtures/callBarFixtures';
import { renderWithKit } from '../../test-utils/renderWithKit';

const noop = () => undefined;

function setup(extra: {
  share?: boolean;
  soundboard?: boolean;
  settings?: boolean;
  more?: RoomMoreAction[];
} = {}) {
  const share = extra.share === false ? undefined : { on: false, toggle: vi.fn() };
  const openSoundboard = vi.fn<(anchor: HTMLElement | null) => void>();
  const soundboard: RoomSoundboardControl | undefined =
    extra.soundboard === false ? undefined : { open: false, onOpen: openSoundboard };
  const openSettings = vi.fn<(anchor: HTMLElement) => void>();
  const voiceSettings: RoomVoiceSettingsControl | undefined =
    extra.settings === false ? undefined : { open: false, onOpen: openSettings };
  const more =
    extra.more ??
    [
      ...(share
        ? [{ id: 'share', label: 'Share your screen', icon: 'ScreenShare' as const, onSelect: share.toggle, immediate: true }]
        : []),
      ...(soundboard ? [{ id: 'soundboard', label: 'Soundboard', icon: 'Music' as const, onSelect: () => openSoundboard(null) }] : []),
      ...(voiceSettings
        ? [{ id: 'voice-settings', label: 'Voice settings', icon: 'Settings' as const, onSelect: () => openSettings(document.body) }]
        : []),
    ];
  const result = renderWithKit(
    <RoomControlsView
      model={fakeCallBarModel()}
      camera={{ on: false, toggle: noop }}
      share={share}
      soundboard={soundboard}
      voiceSettings={voiceSettings}
      more={more}
    />,
  );
  return { ...result, share, soundboard, openSoundboard, voiceSettings, openSettings };
}

beforeEach(() => {
  layout.range = 'wide';
});

describe('RoomControlsView on a wider layout', () => {
  it('is mic, Deafen, camera, Share, Soundboard, Voice settings and Leave, in that order', () => {
    setup();
    const controls = screen.getByTestId('lounge-room-controls');
    expect(within(controls).getAllByRole('button').map((button) => button.getAttribute('aria-label'))).toEqual([
      'Mute',
      'Deafen',
      'Turn camera on',
      'Share your screen',
      'Open soundboard',
      'Voice settings',
      'Leave call',
    ]);
  });

  it('opens voice settings anchored to the cog', async () => {
    const { user, openSettings } = setup();
    const button = screen.getByRole('button', { name: 'Voice settings' });
    await user.click(button);
    expect(openSettings).toHaveBeenCalledWith(button);
  });

  it('leaves voice settings out when the room has none', () => {
    setup({ settings: false });
    expect(screen.queryByRole('button', { name: 'Voice settings' })).toBeNull();
  });

  it('opens the soundboard anchored to its button', async () => {
    const { user, openSoundboard } = setup();
    const button = screen.getByRole('button', { name: 'Open soundboard' });
    await user.click(button);
    expect(openSoundboard).toHaveBeenCalledWith(button);
  });

  it('leaves the soundboard out when the call has none', () => {
    setup({ soundboard: false });
    expect(screen.queryByRole('button', { name: 'Open soundboard' })).toBeNull();
  });
});

describe('RoomControlsView on a phone', () => {
  beforeEach(() => {
    layout.range = 'phone';
  });

  it('is Mic, Deafen, camera, More and Leave, five 48 px controls', () => {
    setup();
    const controls = screen.getByTestId('lounge-room-controls');
    const buttons = within(controls).getAllByRole('button');
    expect(buttons.map((button) => button.getAttribute('aria-label'))).toEqual([
      'Mute',
      'Deafen',
      'Turn camera on',
      'More',
      'Leave call',
    ]);
    for (const button of buttons) expect(button).toHaveStyle({ height: '48px' });
    // Share, the soundboard and voice settings are in More, not in the row.
    expect(screen.queryByRole('button', { name: /Share your screen|Open soundboard|Voice settings/ })).toBeNull();
  });

  it('More lists the actions that do not fit; a row closes it and opens its feature', async () => {
    const { user, openSoundboard } = setup();
    await user.click(screen.getByRole('button', { name: 'More' }));
    const sheet = await screen.findByRole('dialog', { name: 'More' });
    // Its row says what a share can upload, before it is started.
    expect(
      within(sheet).getByRole('button', { name: /^Share your screen.*usually uses about 11 Mbps of your upload\./ }),
    ).toBeInTheDocument();
    expect(within(sheet).getByRole('button', { name: 'Voice settings' })).toBeInTheDocument();
    const soundboard = within(sheet).getByRole('button', { name: 'Soundboard' });
    await user.click(soundboard);
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'More' })).toBeNull());
    expect(openSoundboard).toHaveBeenCalledTimes(1);
    expect(openSoundboard).toHaveBeenCalledWith(null);
  });

  it('the More row for voice settings closes More first', async () => {
    const { user, openSettings } = setup();
    await user.click(screen.getByRole('button', { name: 'More' }));
    await user.click(await screen.findByRole('button', { name: 'Voice settings' }));
    expect(screen.getByRole('dialog', { name: 'More' })).toBeInTheDocument();
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'More' })).toBeNull());
    await waitFor(() => expect(openSettings).toHaveBeenCalledTimes(1));
  });

  it('the More row runs its action once the Sheet has closed', async () => {
    const run = vi.fn();
    const { user } = setup({ more: [{ id: 'soundboard', label: 'Soundboard', icon: 'Music', onSelect: run }] });
    await user.click(screen.getByRole('button', { name: 'More' }));
    await user.click(await screen.findByRole('button', { name: 'Soundboard' }));
    // The action waits for the Sheet's exit: two Sheets must not be open at once.
    expect(screen.getByRole('dialog', { name: 'More' })).toBeInTheDocument();
    expect(run).not.toHaveBeenCalled();
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'More' })).toBeNull());
    await waitFor(() => expect(run).toHaveBeenCalledTimes(1));
  });

  it('the More row for sharing runs at once, within the press (the browser picker needs it)', () => {
    const { share } = setup();
    fireEvent.click(screen.getByRole('button', { name: 'More' }));
    fireEvent.click(screen.getByRole('button', { name: /^Share your screen/ }));
    expect(share!.toggle).toHaveBeenCalledTimes(1);
  });

  it('drops a chosen row when the width leaves phone before the Sheet exits', async () => {
    const run = vi.fn();
    const props = {
      model: fakeCallBarModel(),
      more: [{ id: 'soundboard', label: 'Soundboard', icon: 'Music' as const, onSelect: run }],
    };
    const { user, rerender } = renderWithKit(<RoomControlsView {...props} />);
    await user.click(screen.getByRole('button', { name: 'More' }));
    await user.click(await screen.findByRole('button', { name: 'Soundboard' }));

    // Off phone the Sheet unmounts mid-exit, so its onExited never runs; back on phone, a plain close must not
    // fire the row chosen before the width changed.
    layout.range = 'wide';
    rerender(<RoomControlsView {...props} />);
    layout.range = 'phone';
    rerender(<RoomControlsView {...props} />);

    await user.click(screen.getByRole('button', { name: 'More' }));
    await screen.findByRole('dialog', { name: 'More' });
    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'More' })).toBeNull());
    expect(run).not.toHaveBeenCalled();
  });

  it('starts with More open when a story asks it to', async () => {
    renderWithKit(
      <RoomControlsView
        model={fakeCallBarModel()}
        more={[{ id: 'settings', label: 'Room settings', icon: 'Settings', onSelect: noop }]}
        moreOpen
      />,
    );
    expect(await screen.findByRole('dialog', { name: 'More' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Room settings' })).toBeInTheDocument();
  });
});

describe('RoomControlsView: the mic a reconnect left off', () => {
  it('shows the notice beside the controls, with Dismiss', () => {
    const dismissMicNotice = vi.fn();
    renderWithKit(
      <RoomControlsView
        model={fakeCallBarModel({ micNotice: 'Your microphone turned off.', actions: { dismissMicNotice } })}
        voiceSettings={{ open: false, onOpen: vi.fn() }}
      />,
    );
    expect(screen.getByRole('alert').textContent).toContain('Your microphone turned off.');
    fireEvent.click(screen.getByRole('button', { name: 'Dismiss' }));
    expect(dismissMicNotice).toHaveBeenCalled();
  });
});

describe('RoomControlsView while reconnecting', () => {
  const reconnecting = () => fakeCallBarModel({ phase: 'reconnecting', reconnectAttempt: 1 });

  it('camera and share are unavailable, say why, and a press asks them to say so', async () => {
    const camera = { on: false, toggle: vi.fn() };
    const share = { on: false, toggle: vi.fn() };
    const { user } = renderWithKit(<RoomControlsView model={reconnecting()} camera={camera} share={share} />);
    for (const name of ['Turn camera on', 'Share your screen']) {
      const button = screen.getByRole('button', { name });
      expect(button).toHaveAttribute('aria-disabled', 'true');
      expect(button).toHaveAccessibleDescription('Unavailable while reconnecting');
      await user.click(button);
    }
    // The voice layer answers each with its notice (toggleCameraUnified, toggleScreenShareUnified)
    expect(camera.toggle).toHaveBeenCalledTimes(1);
    expect(share.toggle).toHaveBeenCalledTimes(1);
  });

  it('on a phone the More row for sharing is off and says why', () => {
    layout.range = 'phone';
    renderWithKit(
      <RoomControlsView
        model={reconnecting()}
        share={{ on: false, toggle: noop }}
        more={[{ id: 'share', label: 'Share your screen', icon: 'ScreenShare', onSelect: noop }]}
        moreOpen
      />,
    );
    expect(screen.getByRole('button', { name: /share your screen/i })).toBeDisabled();
    expect(screen.getByText('Unavailable while reconnecting')).toBeInTheDocument();
  });
});

describe('RoomControlsView: Capture replay', () => {
  it('is offered only while a capture control is given, and opens it', () => {
    layout.range = 'wide';
    const open = vi.fn();
    renderWithKit(<RoomControlsView model={fakeCallBarModel()} />);
    expect(screen.queryByRole('button', { name: 'Capture replay' })).not.toBeInTheDocument();
    renderWithKit(<RoomControlsView model={fakeCallBarModel()} capture={{ open: false, onOpen: open }} />);
    fireEvent.click(screen.getByRole('button', { name: 'Capture replay' }));
    expect(open).toHaveBeenCalled();
  });
});
