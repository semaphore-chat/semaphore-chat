import { afterEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, screen } from '@testing-library/react';
import { MediaTile } from '../../kit';
import { renderWithKit } from '../test-utils/renderWithKit';

const video = () => document.querySelector('video') as HTMLVideoElement & { webkitEnterFullscreen?: () => void };
const press = () => fireEvent.click(screen.getByRole('button', { name: 'Full screen' }));
afterEach(() => {
  Reflect.deleteProperty(HTMLElement.prototype, 'requestFullscreen');
});

describe('MediaTile full screen', () => {
  it('has no button unless asked for one', () => {
    renderWithKit(<MediaTile kind="screen" label="Ana" videoRef={() => {}} />);
    expect(screen.queryByRole('button', { name: 'Full screen' })).toBeNull();
  });

  it('puts the video element full screen', () => {
    const request = vi.fn(() => Promise.resolve());
    Object.defineProperty(HTMLElement.prototype, 'requestFullscreen', { configurable: true, value: request });
    const attach = vi.fn();
    renderWithKit(<MediaTile kind="screen" label="Ana" videoRef={attach} fullScreen />);
    expect(attach).toHaveBeenCalledWith(video());
    press();
    expect(request.mock.contexts[0]).toBe(video());
  });

  it('plays on after leaving full screen where elements have one', async () => {
    Object.defineProperty(HTMLElement.prototype, 'requestFullscreen', { configurable: true, value: () => Promise.resolve() });
    renderWithKit(<MediaTile kind="screen" label="Ana" videoRef={() => {}} fullScreen />);
    const play = vi.fn(() => Promise.resolve());
    Object.assign(video(), { play });
    press();
    const full = (element: Element | null) => {
      Object.defineProperty(document, 'fullscreenElement', { configurable: true, value: element });
      document.dispatchEvent(new Event('fullscreenchange'));
    };
    full(video());
    expect(play).not.toHaveBeenCalled();
    full(null);
    full(null);
    expect(play).toHaveBeenCalledTimes(1);
    Reflect.deleteProperty(document, 'fullscreenElement');
  });

  it("uses the video's own player where elements have no full screen, and plays on after it closes", () => {
    renderWithKit(<MediaTile kind="screen" label="Ana" videoRef={() => {}} fullScreen />);
    const enter = vi.fn();
    const play = vi.fn(() => Promise.resolve());
    Object.assign(video(), { webkitEnterFullscreen: enter, play });
    press();
    expect(enter).toHaveBeenCalledTimes(1);
    video().dispatchEvent(new Event('webkitendfullscreen'));
    expect(play).toHaveBeenCalledTimes(1);
  });
});
