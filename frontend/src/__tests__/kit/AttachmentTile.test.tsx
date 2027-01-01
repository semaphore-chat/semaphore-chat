import { describe, expect, it, vi } from 'vitest';
import { act, fireEvent, screen } from '@testing-library/react';
import { AttachmentTile, MessageRow } from '../../kit';
import { IMAGE_FALLBACK, IMAGE_MAX, imageBox } from '../../kit/chat/attachmentBox';
import { renderWithKit } from '../test-utils/renderWithKit';

describe('imageBox', () => {
  it('keeps a small image at its own size', () => {
    expect(imageBox(200, 100)).toEqual({ width: 200, height: 100 });
  });
  it('shrinks a wide or tall image to fit, keeping its shape', () => {
    expect(imageBox(1600, 900)).toEqual({ width: 320, height: 180 });
    expect(imageBox(600, 1200)).toEqual({ width: 120, height: 240 });
    const { width, height } = imageBox(5000, 5000);
    expect(width).toBeLessThanOrEqual(IMAGE_MAX.width);
    expect(height).toBeLessThanOrEqual(IMAGE_MAX.height);
  });
  it('never draws a side under 48 px or over the maximum: extreme shapes get a usable box', () => {
    expect(imageBox(4000, 10)).toEqual({ width: 320, height: 48 });
    expect(imageBox(10, 4000)).toEqual({ width: 48, height: 240 });
    expect(imageBox(10000, 1)).toEqual({ width: 320, height: 48 });
    expect(imageBox(20, 20)).toEqual({ width: 48, height: 48 });
  });

  it('uses the fallback box when the size is unknown or nonsense', () => {
    expect(imageBox(null, null)).toEqual(IMAGE_FALLBACK);
    expect(imageBox(0, 100)).toEqual(IMAGE_FALLBACK);
    expect(imageBox(Number.NaN, 100)).toEqual(IMAGE_FALLBACK);
  });
});

describe('AttachmentTile', () => {
  it.each(['image', 'video', 'audio', 'file'] as const)('says its note instead of the %s, and presses through', (kind) => {
    const onOpen = vi.fn();
    const { rerender } = renderWithKit(
      <AttachmentTile kind={kind} name="a.png" width={300} height={200} note="Couldn't load this file." action="Try again" onOpen={onOpen} />,
    );
    const button = screen.getByRole('button', { name: "a.png, Couldn't load this file., Try again" });
    button.focus();
    fireEvent.click(button);
    expect(onOpen).toHaveBeenCalledTimes(1);
    // Busy: the same element, so focus stays, and presses are ignored
    rerender(<AttachmentTile kind={kind} name="a.png" width={300} height={200} note="Loading… 4%" busy onOpen={onOpen} />);
    expect(screen.getByRole('button')).toBe(button);
    expect(button).toHaveFocus();
    expect(button).toHaveAttribute('aria-disabled', 'true');
    fireEvent.click(button);
    expect(onOpen).toHaveBeenCalledTimes(1);
  });

  it.each(['image', 'video', 'audio', 'file'] as const)('keeps focus on the %s when a note comes and goes', (kind) => {
    const tile = <AttachmentTile kind={kind} name="a.png" width={300} height={200} onOpen={() => undefined} />;
    const { rerender } = renderWithKit(tile);
    const button = screen.getByRole('button');
    button.focus();
    rerender(<AttachmentTile kind={kind} name="a.png" width={300} height={200} note="Loading… 4%" busy onOpen={() => undefined} />);
    expect(button).toHaveFocus();
    rerender(tile);
    expect(button).toHaveFocus();
  });

  it('with a note and nothing to press it is no button', () => {
    renderWithKit(<AttachmentTile kind="image" name="a.png" note="This file is no longer available." />);
    expect(screen.queryByRole('button')).toBeNull();
    expect(screen.getByRole('group', { name: 'a.png, This file is no longer available.' })).toBeInTheDocument();
  });

  it('an image is a button that opens it, its box sized before the picture arrives', () => {
    const onOpen = vi.fn();
    renderWithKit(<AttachmentTile kind="image" name="sunset.png" width={1600} height={900} onOpen={onOpen} />);
    const button = screen.getByRole('button', { name: 'Open image sunset.png' });
    expect(button.querySelector('img')).toBeNull();
    fireEvent.click(button);
    expect(onOpen).toHaveBeenCalledTimes(1);
  });

  it('draws the picture lazily once it is known, and the name when it cannot be drawn', () => {
    const { rerender } = renderWithKit(<AttachmentTile kind="image" name="a.png" src="blob:x" width={10} height={10} onOpen={() => undefined} />);
    const img = screen.getByRole('button').querySelector('img')!;
    expect(img).toHaveAttribute('loading', 'lazy');
    expect(img).toHaveAttribute('alt', '');
    fireEvent.error(img);
    rerender(<AttachmentTile kind="image" name="a.png" src="blob:x" width={10} height={10} onOpen={() => undefined} />);
    expect(screen.getByText('a.png')).toBeInTheDocument();
  });

  it('a file is a download button named with its size; busy ignores presses', () => {
    const onOpen = vi.fn();
    const { rerender } = renderWithKit(<AttachmentTile kind="file" name="notes.txt" detail="2.1 KB" onOpen={onOpen} />);
    fireEvent.click(screen.getByRole('button', { name: 'Download notes.txt, 2.1 KB' }));
    expect(onOpen).toHaveBeenCalledTimes(1);
    rerender(<AttachmentTile kind="file" name="notes.txt" detail="2.1 KB" onOpen={onOpen} busy />);
    const button = screen.getByRole('button', { name: 'Download notes.txt, 2.1 KB' });
    expect(button).toHaveAttribute('aria-busy', 'true');
    fireEvent.click(button);
    expect(onOpen).toHaveBeenCalledTimes(1);
  });

  it('is out of the Tab order in a row Tab skips', () => {
    renderWithKit(
      <MessageRow
        author="aiko"
        time="8:19 PM"
        focus={{ tabStop: false }}
        attachments={<AttachmentTile kind="file" name="n.txt" onOpen={() => undefined} />}
      />,
    );
    expect(screen.getByRole('button', { name: 'Download n.txt' })).toHaveAttribute('tabindex', '-1');
  });
});

describe('AttachmentTile audio recovery', () => {
  const player = (props: { onPlayError?: () => Promise<boolean>; onLoadError?: () => void }) => {
    renderWithKit(<AttachmentTile kind="audio" name="song.ogg" src="/api/file/f-a" onOpen={() => undefined} {...props} />);
    const audio = document.querySelector('audio')!;
    let at = 0;
    Object.defineProperty(audio, 'currentTime', { get: () => at, set: (v: number) => void (at = v), configurable: true });
    Object.defineProperty(audio, 'paused', { get: () => false, configurable: true });
    // A reload starts the element over, as a browser does.
    audio.load = vi.fn(() => void (at = 0));
    return audio;
  };
  const settle = () => act(async () => undefined);

  it('reloads a failed player at the same position, and again once it has played on', async () => {
    const renew = vi.fn(async () => true);
    const gaveUp = vi.fn();
    const audio = player({ onPlayError: renew, onLoadError: gaveUp });
    audio.currentTime = 42;
    fireEvent.error(audio);
    await settle();
    expect(audio.load).toHaveBeenCalledTimes(1);
    fireEvent.loadedMetadata(audio);
    expect(audio.currentTime).toBe(42);
    audio.currentTime = 50;
    fireEvent.timeUpdate(audio);
    fireEvent.error(audio);
    await settle();
    expect(audio.load).toHaveBeenCalledTimes(2);
    fireEvent.loadedMetadata(audio);
    expect(audio.currentTime).toBe(50);
    expect(gaveUp).not.toHaveBeenCalled();
  });

  it('gives up on a second failure with nothing played in between', async () => {
    const renew = vi.fn(async () => true);
    const gaveUp = vi.fn();
    const audio = player({ onPlayError: renew, onLoadError: gaveUp });
    fireEvent.error(audio);
    await settle();
    fireEvent.error(audio);
    await settle();
    expect(renew).toHaveBeenCalledTimes(1);
    expect(gaveUp).toHaveBeenCalledTimes(1);
  });

  it('gives up when the file cannot be read', async () => {
    const gaveUp = vi.fn();
    const audio = player({ onPlayError: async () => false, onLoadError: gaveUp });
    fireEvent.error(audio);
    await settle();
    expect(audio.load).not.toHaveBeenCalled();
    expect(gaveUp).toHaveBeenCalledTimes(1);
  });
});
