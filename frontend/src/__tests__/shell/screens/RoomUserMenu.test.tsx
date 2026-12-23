/**
 * The voice user menu's arrangement (`RoomUserMenuView`): another person, yourself, a moderator, someone sharing
 * with audio, a deafened person, and each control's action. Also the focused share's small volume panel.
 */
import type { ComponentProps } from 'react';
import { describe, expect, it, vi } from 'vitest';
import { fireEvent, screen } from '@testing-library/react';
import { RoomShareVolumeView, RoomUserMenuView } from '../../../shell/lounge/screens/room/RoomUserMenu';
import { renderWithKit } from '../../test-utils/renderWithKit';

const noop = () => undefined;

function volume(percent = 100, muted = false) {
  return { percent, muted, setPercent: vi.fn(), toggleMuted: vi.fn() };
}

function renderMenu(overrides: Partial<ComponentProps<typeof RoomUserMenuView>> = {}) {
  return renderWithKit(
    <RoomUserMenuView
      name="dropbear"
      isLocal={false}
      serverMuted={false}
      canServerMute={false}
      volume={volume()}
      onViewProfile={noop}
      onToggleServerMute={noop}
      onRemove={noop}
      {...overrides}
    />,
  );
}

describe('RoomUserMenuView', () => {
  it('offers "Remove from call" to a moderator, never on yourself', async () => {
    const onRemove = vi.fn();
    const { user } = renderMenu({ canRemove: true, onRemove });
    await user.click(screen.getByRole('button', { name: 'Remove from call' }));
    expect(onRemove).toHaveBeenCalledTimes(1);
  });

  it('has no "Remove from call" for yourself', () => {
    renderMenu({ canRemove: true, isLocal: true, volume: undefined });
    expect(screen.queryByRole('button', { name: 'Remove from call' })).toBeNull();
  });

  it('another person: their name, mute for me, user volume and View profile; no stream or server action', () => {
    renderMenu();
    expect(screen.getByText('dropbear')).toBeInTheDocument();
    expect(screen.getByRole('checkbox', { name: 'Mute for me' })).not.toBeChecked();
    expect(screen.getByRole('slider', { name: 'User volume' })).toBeInTheDocument();
    expect(screen.queryByRole('slider', { name: 'Stream volume' })).toBeNull();
    expect(screen.getByRole('button', { name: 'View profile' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Server mute' })).toBeNull();
  });

  it('yourself: only View profile', () => {
    renderMenu({ name: 'you', isLocal: true, canServerMute: true, volume: undefined });
    expect(screen.getByRole('button', { name: 'View profile' })).toBeInTheDocument();
    expect(screen.queryByRole('checkbox')).toBeNull();
    expect(screen.queryByRole('slider')).toBeNull();
    expect(screen.queryByRole('button', { name: 'Server mute' })).toBeNull();
  });

  it('a moderator sees Server mute; a muted person sees Server unmute', () => {
    const { rerender } = renderMenu({ canServerMute: true });
    expect(screen.getByRole('button', { name: 'Server mute' })).toBeInTheDocument();
    rerender(
      <RoomUserMenuView
        name="dropbear"
        isLocal={false}
        serverMuted
        canServerMute
        volume={volume()}
        onViewProfile={noop}
        onToggleServerMute={noop}
      />,
    );
    expect(screen.getByRole('button', { name: 'Server unmute' })).toBeInTheDocument();
  });

  it('someone sharing with audio gets Stream volume too', () => {
    renderMenu({ stream: volume(80) });
    expect(screen.getByRole('slider', { name: 'Stream volume' })).toHaveAttribute('aria-valuenow', '80');
  });

  it('says a failed server mute under the server action', () => {
    renderMenu({ canServerMute: true, serverMuteFailed: true });
    expect(screen.getByRole('alert')).toHaveTextContent("Couldn't mute dropbear");
  });

  it('says nothing when the server mute worked', () => {
    renderMenu({ canServerMute: true });
    expect(screen.queryByRole('alert')).toBeNull();
  });

  it('a deafened person keeps every option and is marked deafened', () => {
    renderMenu({ deafened: true });
    expect(screen.getByLabelText('Deafened')).toBeInTheDocument();
    expect(screen.getByRole('slider', { name: 'User volume' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'View profile' })).toBeInTheDocument();
  });

  it('drives the volume, mute, profile and server mute actions', async () => {
    const vol = volume();
    const onViewProfile = vi.fn();
    const onToggleServerMute = vi.fn();
    const { user } = renderMenu({ volume: vol, canServerMute: true, onViewProfile, onToggleServerMute });

    await user.click(screen.getByRole('checkbox', { name: 'Mute for me' }));
    expect(vol.toggleMuted).toHaveBeenCalledTimes(1);

    fireEvent.change(screen.getByRole('slider', { name: 'User volume' }), { target: { value: '40' } });
    expect(vol.setPercent).toHaveBeenCalledWith(40);

    await user.click(screen.getByRole('button', { name: 'View profile' }));
    expect(onViewProfile).toHaveBeenCalledTimes(1);

    await user.click(screen.getByRole('button', { name: 'Server mute' }));
    expect(onToggleServerMute).toHaveBeenCalledTimes(1);
  });

  it('marks a checked "Mute for me" for a muted person', () => {
    renderMenu({ volume: volume(0, true) });
    expect(screen.getByRole('checkbox', { name: 'Mute for me' })).toBeChecked();
  });
});

describe('RoomShareVolumeView', () => {
  it('has mute and the stream volume', async () => {
    const onSetPercent = vi.fn();
    const onToggleMuted = vi.fn();
    const { user } = renderWithKit(
      <RoomShareVolumeView percent={70} muted={false} onSetPercent={onSetPercent} onToggleMuted={onToggleMuted} />,
    );
    expect(screen.getByRole('slider', { name: 'Stream volume' })).toHaveAttribute('aria-valuenow', '70');
    await user.click(screen.getByRole('checkbox', { name: 'Mute for me' }));
    expect(onToggleMuted).toHaveBeenCalledTimes(1);
    fireEvent.change(screen.getByRole('slider', { name: 'Stream volume' }), { target: { value: '25' } });
    expect(onSetPercent).toHaveBeenCalledWith(25);
  });
});
