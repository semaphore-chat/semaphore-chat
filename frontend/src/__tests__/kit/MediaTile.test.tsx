import { afterEach, beforeEach, describe, expect, it, vi, type MockInstance } from 'vitest';
import { fireEvent, screen } from '@testing-library/react';
import { Button } from '../../kit';
import { MediaTile } from '../../kit';
import { tokens } from '../../theme/generated/tokens';
import { renderWithKit } from '../test-utils/renderWithKit';

let consoleError: MockInstance;
beforeEach(() => {
  consoleError = vi.spyOn(console, 'error');
});
afterEach(() => {
  expect(consoleError).not.toHaveBeenCalled();
  consoleError.mockRestore();
});

/** What a callback ref was last called with (the first argument; React may pass more). */
const lastArg = (mock: ReturnType<typeof vi.fn>) => mock.mock.calls[mock.mock.calls.length - 1]?.[0];

describe('MediaTile (K3)', () => {
  it('shows the sound being played, and says it in the name', () => {
    renderWithKit(<MediaTile kind="avatar" label="pri" sound={{ emoji: null, name: 'Airhorn' }} />);
    expect(screen.getByRole('group', { name: 'pri, playing Airhorn' })).toBeInTheDocument();
    expect(screen.getByTestId('media-tile-sound')).toHaveTextContent('🔊 Airhorn');
  });

  it('shows the label, as a group named by it', () => {
    renderWithKit(<MediaTile kind="camera" label="pri" />);
    expect(screen.getByRole('group', { name: 'pri' })).toBeInTheDocument();
    expect(screen.getByText('pri')).toBeInTheDocument();
  });

  it('an avatar tile shows a kit Avatar with the initials; the others do not', () => {
    const avatar = renderWithKit(<MediaTile kind="avatar" label="dropbear" />);
    expect(screen.getAllByText('DR').length).toBeGreaterThan(0);
    avatar.unmount();
    renderWithKit(<MediaTile kind="screen" label="dropbear's screen" />);
    expect(screen.queryByText('DR')).toBeNull();
  });

  it('hands the video element to the callback ref: muted, inline, aria-hidden', () => {
    const videoRef = vi.fn();
    const { container } = renderWithKit(<MediaTile kind="screen" label="aiko's screen" videoRef={videoRef} />);
    const video = container.querySelector('video');
    expect(videoRef).toHaveBeenCalledTimes(1);
    expect(lastArg(videoRef)).toBe(video);
    expect(video?.muted).toBe(true);
    expect(video).toHaveAttribute('playsinline');
    expect(video).toHaveAttribute('aria-hidden', 'true');
  });

  it('when the video element is replaced the callback gets null, then the new element', () => {
    const videoRef = vi.fn();
    const tree = (kind: 'camera' | 'avatar') => <MediaTile kind={kind} label="pri" videoRef={videoRef} />;
    const { rerender, container } = renderWithKit(tree('camera'));
    const first = container.querySelector('video');
    expect(lastArg(videoRef)).toBe(first);
    rerender(tree('avatar'));
    expect(lastArg(videoRef)).toBeNull();
    rerender(tree('camera'));
    const second = container.querySelector('video');
    expect(second).not.toBeNull();
    expect(second).not.toBe(first);
    expect(videoRef.mock.calls.map(([element]) => (element === null ? null : 'el'))).toEqual(['el', null, 'el']);
    expect(lastArg(videoRef)).toBe(second);
  });

  it('a new callback is told as well: the old one gets null, the new one the same element', () => {
    const one = vi.fn();
    const two = vi.fn();
    const { rerender, container } = renderWithKit(<MediaTile kind="camera" label="pri" videoRef={one} />);
    const video = container.querySelector('video');
    rerender(<MediaTile kind="camera" label="pri" videoRef={two} />);
    expect(lastArg(one)).toBeNull();
    expect(lastArg(two)).toBe(video);
  });

  it('without a callback, or for an avatar tile, there is no video element', () => {
    const none = renderWithKit(<MediaTile kind="camera" label="pri" />);
    expect(none.container.querySelector('video')).toBeNull();
    none.unmount();
    const videoRef = vi.fn();
    const avatar = renderWithKit(<MediaTile kind="avatar" label="pri" videoRef={videoRef} />);
    expect(avatar.container.querySelector('video')).toBeNull();
    expect(videoRef).not.toHaveBeenCalled();
  });

  it('a screen is shown whole (contain), a camera fills the box (cover)', () => {
    const screenTile = renderWithKit(<MediaTile kind="screen" label="s" videoRef={() => undefined} />);
    expect(getComputedStyle(screenTile.container.querySelector('video') as HTMLElement).objectFit).toBe('contain');
    screenTile.unmount();
    const camera = renderWithKit(<MediaTile kind="camera" label="c" videoRef={() => undefined} />);
    expect(getComputedStyle(camera.container.querySelector('video') as HTMLElement).objectFit).toBe('cover');
  });

  it('over video the label is a chip at the corner; without video it is centred', () => {
    const withVideo = renderWithKit(<MediaTile kind="camera" label="pri" videoRef={() => undefined} />);
    expect(getComputedStyle(screen.getByText('pri')).position).toBe('absolute');
    withVideo.unmount();
    renderWithKit(<MediaTile kind="camera" label="pri" />);
    expect(getComputedStyle(screen.getByText('pri')).position).not.toBe('absolute');
  });

  it('a blank label reads "Unknown user", and the caption is hidden from the tree (the group has the name)', () => {
    renderWithKit(<MediaTile kind="camera" label=" " videoRef={() => undefined} />);
    expect(screen.getByRole('group', { name: 'Unknown user' })).toBeInTheDocument();
    const named = renderWithKit(<MediaTile kind="camera" label="pri" videoRef={() => undefined} />);
    expect(named.getByText('pri')).toHaveAttribute('aria-hidden', 'true');
  });

  it('an avatar tile draws one avatar per size step; the container queries pick one (jsdom shows all)', () => {
    const { container } = renderWithKit(<MediaTile kind="avatar" label="dropbear" />);
    expect(container.querySelectorAll('[aria-hidden="true"]').length).toBeGreaterThanOrEqual(3);
    expect(screen.getAllByText('DR')).toHaveLength(3);
  });

  it('steps down in a small tile: the container query rules are there, with widths from tokens', () => {
    const { container } = renderWithKit(<MediaTile kind="avatar" label="dropbear" />);
    const css = Array.from(document.querySelectorAll('style'))
      .map((style) => style.textContent ?? '')
      .join('');
    // 16:9 tile that fits xl avatar + padding + gap + a meta line.
    const need = Math.ceil(((2 * tokens.space.md + tokens.avatar.xl + tokens.space.sm + tokens.text.meta.line) * 16) / 9);
    expect(css).toContain(`@container (max-width: ${need - 1}px)`);
    expect(container.firstElementChild && getComputedStyle(container.firstElementChild).containerType).toBe('inline-size');
  });

  it('speaking is in the name as well as the ring', () => {
    const quiet = renderWithKit(<MediaTile kind="camera" label="pri" />);
    expect(quiet.container.querySelector('[data-kit-speaking]')).toBeNull();
    quiet.unmount();
    const { container } = renderWithKit(<MediaTile kind="camera" label="pri" speaking />);
    expect(screen.getByRole('group', { name: 'pri, speaking' })).toBeInTheDocument();
    expect(container.querySelector('[data-kit-speaking]')).not.toBeNull();
  });

  it('is 16:9 with the card radius from tokens', () => {
    renderWithKit(<MediaTile kind="avatar" label="pri" />);
    const style = getComputedStyle(screen.getByRole('group', { name: 'pri' }));
    expect(style.aspectRatio.replace(/\s/g, '')).toBe('16/9');
    expect(style.borderRadius).toBe(`${tokens.radius.card}px`);
  });

  it('an action renders over the tile and is clickable; the tile stays a group', async () => {
    const onClick = vi.fn();
    const { user } = renderWithKit(
      <MediaTile kind="screen" label="dropbear's screen" action={<Button onClick={onClick}>Watch dropbear's screen</Button>} />,
    );
    expect(screen.getByRole('group', { name: "dropbear's screen" })).toBeInTheDocument();
    // The centre is the button's: the label is the corner chip.
    expect(getComputedStyle(screen.getByText("dropbear's screen")).position).toBe('absolute');
    await user.click(screen.getByRole('button', { name: "Watch dropbear's screen" }));
    expect(onClick).toHaveBeenCalledTimes(1);
  });

  it('onPress makes the whole tile a button named by pressLabel', async () => {
    const onPress = vi.fn();
    const { user } = renderWithKit(<MediaTile kind="camera" label="pri" onPress={onPress} pressLabel="Show pri on stage" />);
    expect(screen.queryByRole('group')).toBeNull();
    const button = screen.getByRole('button', { name: 'Show pri on stage' });
    await user.click(button);
    expect(onPress).toHaveBeenCalledTimes(1);
    button.focus();
    await user.keyboard('{Enter}');
    expect(onPress).toHaveBeenCalledTimes(2);
  });

  it('a pressable tile that is speaking says so in its name', () => {
    renderWithKit(<MediaTile kind="camera" label="pri" speaking onPress={() => undefined} pressLabel="Show pri on stage" />);
    expect(screen.getByRole('button', { name: 'Show pri on stage, speaking' })).toBeInTheDocument();
  });

  it('action and onPress are mutually exclusive (a type error)', () => {
    const compiles = () => (
      <>
        {/* @ts-expect-error a button cannot hold a button */}
        <MediaTile kind="camera" label="x" action={<Button>a</Button>} onPress={() => undefined} pressLabel="p" />
        {/* @ts-expect-error onPress needs pressLabel */}
        <MediaTile kind="camera" label="x" onPress={() => undefined} />
      </>
    );
    expect(typeof compiles).toBe('function');
  });

  it('status marks have accessible labels', () => {
    renderWithKit(<MediaTile kind="avatar" label="pri" status={['deafened', 'muted']} />);
    expect(screen.getByRole('img', { name: 'Deafened' })).toBeInTheDocument();
    expect(screen.getByRole('img', { name: 'Server muted' })).toBeInTheDocument();
  });

  it('without status there are no marks', () => {
    renderWithKit(<MediaTile kind="avatar" label="pri" />);
    expect(screen.queryByRole('img', { name: 'Deafened' })).toBeNull();
  });

  it('an avatar tile shows the picture when given avatarSrc', () => {
    const { container } = renderWithKit(<MediaTile kind="avatar" label="pri" avatarSrc="https://example.test/pri.png" />);
    expect(container.querySelector('img')?.getAttribute('src')).toBe('https://example.test/pri.png');
  });

  it('mirrored flips the video horizontally; otherwise it is untouched', () => {
    const mirrored = renderWithKit(<MediaTile kind="camera" label="me" videoRef={() => undefined} mirrored />);
    expect(getComputedStyle(mirrored.container.querySelector('video') as HTMLElement).transform).toBe('scaleX(-1)');
    mirrored.unmount();
    const plain = renderWithKit(<MediaTile kind="camera" label="me" videoRef={() => undefined} />);
    expect(getComputedStyle(plain.container.querySelector('video') as HTMLElement).transform).not.toBe('scaleX(-1)');
  });

  it('every video stays muted, mirrored, pressable or not', () => {
    const { container } = renderWithKit(
      <MediaTile kind="camera" label="me" videoRef={() => undefined} mirrored onPress={() => undefined} pressLabel="Show me" />,
    );
    expect(container.querySelector('video')?.muted).toBe(true);
  });

  it('a pressable tile says its status marks in its name (a button hides its children)', () => {
    renderWithKit(<MediaTile kind="avatar" label="pri" status={['deafened']} onPress={() => {}} pressLabel="Show pri on stage" />);
    expect(screen.getByRole('button', { name: 'Show pri on stage, deafened' })).toBeInTheDocument();
  });

  it('an avatar tile draws no action (no room over the avatar and its label)', () => {
    renderWithKit(<MediaTile kind="avatar" label="pri" action={<button type="button">Ring</button>} />);
    expect(screen.queryByRole('button', { name: 'Ring' })).toBeNull();
  });

  it('onOpenActions gets the viewport point of a right-click, with the browser menu held back', () => {
    const onOpenActions = vi.fn();
    renderWithKit(<MediaTile kind="camera" label="pri" onOpenActions={onOpenActions} />);
    const stopped = fireEvent.contextMenu(screen.getByRole('group', { name: 'pri' }), { clientX: 120, clientY: 90 });
    expect(stopped).toBe(false);
    expect(onOpenActions).toHaveBeenCalledWith({ x: 120, y: 90 });
  });

  it.each([
    ['the menu key (button -1)', { button: -1, clientX: 50, clientY: 60 }],
    ['a contextmenu at 0,0', { clientX: 0, clientY: 0 }],
  ])('onOpenActions from the keyboard opens at the tile, not the event point: %s', (_case, init) => {
    const onOpenActions = vi.fn();
    renderWithKit(<MediaTile kind="camera" label="pri" onOpenActions={onOpenActions} />);
    const tile = screen.getByRole('group', { name: 'pri' });
    vi.spyOn(tile, 'getBoundingClientRect').mockReturnValue({
      x: 10,
      y: 100,
      left: 10,
      top: 100,
      right: 210,
      bottom: 220,
      width: 200,
      height: 120,
      toJSON: () => ({}),
    } as DOMRect);
    fireEvent.contextMenu(tile, init);
    expect(onOpenActions).toHaveBeenCalledWith({ x: 10, y: 220 });
  });

  it('onOpenActions also works on a pressable tile, which stays one button named by pressLabel', () => {
    const onOpenActions = vi.fn();
    renderWithKit(
      <MediaTile kind="camera" label="pri" pressLabel="Show pri on stage" onPress={() => undefined} onOpenActions={onOpenActions} />,
    );
    const tile = screen.getByRole('button', { name: 'Show pri on stage' });
    expect(tile.querySelectorAll('button')).toHaveLength(0);
    fireEvent.contextMenu(tile, { clientX: 5, clientY: 6 });
    expect(onOpenActions).toHaveBeenCalledWith({ x: 5, y: 6 });
  });

  it('without onOpenActions the browser menu is left alone', () => {
    renderWithKit(<MediaTile kind="camera" label="pri" />);
    const notStopped = fireEvent.contextMenu(screen.getByRole('group', { name: 'pri' }), { clientX: 1, clientY: 2 });
    expect(notStopped).toBe(true);
  });
});
