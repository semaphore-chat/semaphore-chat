/**
 * The voice room's controls row (`RoomControlsView`): mic, Deafen, camera, Share, the soundboard and Leave on a
 * wider layout; on a phone five 48 px controls (mic, Deafen, camera, More, Leave) with Share and the soundboard in
 * the More Sheet, whose rows close it and open their feature.
 */
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { screen, waitFor, within } from '@testing-library/react';

const layout = vi.hoisted(() => ({ range: 'wide' as 'phone' | 'compact' | 'wide' }));
vi.mock('../../../kit', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../../../kit')>()),
  useWidthRange: () => layout.range,
}));

import { RoomControlsView, type RoomMoreAction, type RoomSoundboardControl } from '../../../shell/lounge/screens/room/RoomControls';
import { fakeCallBarModel } from '../../../stories/fixtures/callBarFixtures';
import { renderWithKit } from '../../test-utils/renderWithKit';

const noop = () => undefined;

function setup(extra: {
  share?: boolean;
  soundboard?: boolean;
  more?: RoomMoreAction[];
} = {}) {
  const share = extra.share === false ? undefined : { on: false, toggle: vi.fn() };
  const openSoundboard = vi.fn<(anchor: HTMLElement | null) => void>();
  const soundboard: RoomSoundboardControl | undefined =
    extra.soundboard === false ? undefined : { open: false, onOpen: openSoundboard };
  const more =
    extra.more ??
    [
      ...(share ? [{ id: 'share', label: 'Share your screen', icon: 'ScreenShare' as const, onSelect: share.toggle }] : []),
      ...(soundboard ? [{ id: 'soundboard', label: 'Soundboard', icon: 'Music' as const, onSelect: () => openSoundboard(null) }] : []),
    ];
  const result = renderWithKit(
    <RoomControlsView
      model={fakeCallBarModel()}
      camera={{ on: false, toggle: noop }}
      share={share}
      soundboard={soundboard}
      more={more}
    />,
  );
  return { ...result, share, soundboard, openSoundboard };
}

beforeEach(() => {
  layout.range = 'wide';
});

describe('RoomControlsView on a wider layout', () => {
  it('is mic, Deafen, camera, Share, Soundboard and Leave, in that order', () => {
    setup();
    const controls = screen.getByTestId('lounge-room-controls');
    expect(within(controls).getAllByRole('button').map((button) => button.getAttribute('aria-label'))).toEqual([
      'Mute',
      'Deafen',
      'Turn camera on',
      'Share your screen',
      'Open soundboard',
      'Leave call',
    ]);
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
    // Share and the soundboard are in More, not in the row.
    expect(screen.queryByRole('button', { name: /Share your screen|Open soundboard/ })).toBeNull();
  });

  it('More lists the actions that do not fit; a row closes it and opens its feature', async () => {
    const { user, openSoundboard } = setup();
    await user.click(screen.getByRole('button', { name: 'More' }));
    const sheet = await screen.findByRole('dialog', { name: 'More' });
    expect(within(sheet).getByRole('button', { name: 'Share your screen' })).toBeInTheDocument();
    const soundboard = within(sheet).getByRole('button', { name: 'Soundboard' });
    await user.click(soundboard);
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'More' })).toBeNull());
    expect(openSoundboard).toHaveBeenCalledTimes(1);
    expect(openSoundboard).toHaveBeenCalledWith(null);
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
