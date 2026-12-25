import { describe, expect, it, vi, afterEach, beforeEach } from 'vitest';
import { act, screen } from '@testing-library/react';
import { AttachmentTile, MediaLoading } from '../../kit';
import { MediaStatus, SAY_AGAIN_MS, SAY_FIRST_MS } from '../../kit/display/MediaLoading';
import { renderWithKit } from '../test-utils/renderWithKit';

const view = () => screen.queryByTestId('media-loading');
const pass = (ms: number) => act(() => void vi.advanceTimersByTime(ms));

describe('MediaLoading', () => {
  it('shows its words over the box and is not itself a status', () => {
    renderWithKit(<MediaLoading words="Loading preview" />);
    expect(view()).toHaveTextContent('Loading preview');
    expect(screen.queryByRole('status')).not.toBeInTheDocument();
  });

  it('compact drops the words', () => {
    renderWithKit(<MediaLoading words="Loading" compact />);
    expect(view()).toHaveTextContent('');
  });
});

describe('MediaStatus', () => {
  afterEach(() => vi.useRealTimers());

  it('is one region, empty when mounted, told each wait; a short repeat wait is not said', () => {
    vi.useFakeTimers();
    const { rerender } = renderWithKit(<MediaStatus words="Loading" />);
    const status = screen.getByRole('status');
    expect(status).toHaveAttribute('aria-live', 'polite');
    expect(status).toHaveTextContent('');
    pass(SAY_FIRST_MS);
    expect(status).toHaveTextContent('Loading');
    rerender(<MediaStatus words="Still loading" />);
    pass(0);
    expect(status).toHaveTextContent('Still loading');
    rerender(<MediaStatus />);
    pass(0);
    expect(status).toHaveTextContent('');
    rerender(<MediaStatus words="Loading" />);
    pass(SAY_AGAIN_MS - 100);
    expect(status).toHaveTextContent('');
    rerender(<MediaStatus />);
    pass(SAY_AGAIN_MS);
    expect(status).toHaveTextContent('');
    rerender(<MediaStatus words="Loading" />);
    pass(SAY_AGAIN_MS);
    expect(status).toHaveTextContent('Loading');
    expect(screen.getByRole('status')).toBe(status);
  });
});

describe('a video attachment waiting for its picture', () => {
  let refuse: (error: Error) => void;
  let play: ReturnType<typeof vi.fn>;
  beforeEach(() => {
    vi.useFakeTimers();
    // As a browser does it: `paused` is false as soon as play() is called; a refusal pauses it again.
    play = vi.fn(function (this: HTMLVideoElement) {
      let paused = false;
      Object.defineProperty(this, 'paused', { get: () => paused, set: (v: boolean) => (paused = v), configurable: true });
      return new Promise<void>((_, reject) => {
        refuse = (error) => {
          paused = true;
          reject(error);
        };
      });
    });
    vi.spyOn(HTMLMediaElement.prototype, 'play').mockImplementation(play as unknown as () => Promise<void>);
  });
  afterEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  const open = (size: { width?: number; height?: number } = {}) => {
    const rendered = renderWithKit(<AttachmentTile kind="video" name="clip.mp4" src="/api/file/1" onOpen={() => undefined} {...size} />);
    const video = screen.getByLabelText('clip.mp4') as HTMLVideoElement;
    const fire = (type: string) => act(() => void video.dispatchEvent(new Event(type)));
    /** What jsdom cannot do: whether it plays, and how much of it is there. */
    const set = (paused: boolean, readyState: number) => {
      Object.defineProperty(video, 'paused', { value: paused, configurable: true });
      Object.defineProperty(video, 'readyState', { value: readyState, configurable: true });
    };
    return { ...rendered, video, fire, set };
  };

  it('plays it, under the view with no controls', () => {
    const { video } = open();
    expect(play).toHaveBeenCalled();
    expect(view()).toBeInTheDocument();
    expect(video).not.toHaveAttribute('controls');
  });

  it.each(['loadeddata', 'canplay', 'playing', 'seeked', 'error'])('shows loading until %s, then the controls', (type) => {
    const { fire, video } = open();
    fire(type);
    expect(view()).not.toBeInTheDocument();
    expect(video).toHaveAttribute('controls');
  });

  it.each([
    ['waiting', 'playing'],
    ['waiting', 'canplay'],
    ['seeking', 'seeked'],
  ])('shows again on a long %s only, until %s, and keeps the controls', (from, until) => {
    const { fire, video } = open();
    fire('loadeddata');
    fire(from);
    pass(100);
    expect(view()).not.toBeInTheDocument();
    fire(until);
    pass(1_000);
    expect(view()).not.toBeInTheDocument();
    fire(from);
    pass(200);
    expect(view()).toBeInTheDocument();
    expect(video).toHaveAttribute('controls');
    fire(until);
    expect(view()).not.toBeInTheDocument();
  });

  it('stays through a quiet spell in a slow load: a video told to play is not held back', () => {
    const { fire, video } = open();
    fire('loadedmetadata');
    fire('progress');
    pass(8_000);
    expect(view()).toBeInTheDocument();
    expect(video).not.toHaveAttribute('controls');
  });

  it('a refused play() ends the wait at once and shows the controls', async () => {
    const { video } = open();
    await act(async () => refuse(new DOMException('no gesture', 'NotAllowedError')));
    expect(view()).not.toBeInTheDocument();
    expect(video).toHaveAttribute('controls');
  });

  it('an interrupted play() does not', async () => {
    const { video } = open();
    await act(async () => refuse(new DOMException('new source', 'AbortError')));
    expect(view()).toBeInTheDocument();
    expect(video).not.toHaveAttribute('controls');
  });

  it.each(['loadedmetadata', 'suspend'])('goes when a browser leaves it paused after %s', (type) => {
    const { fire, set, video } = open();
    set(true, 1);
    fire(type);
    pass(4_000);
    expect(view()).toBeInTheDocument();
    pass(1_500);
    expect(view()).not.toBeInTheDocument();
    expect(video).toHaveAttribute('controls');
  });

  it('shows the controls under the view after 10 s without a byte', () => {
    const { video, fire } = open();
    pass(9_000);
    fire('progress');
    pass(9_000);
    expect(video).not.toHaveAttribute('controls');
    pass(1_500);
    expect(video).toHaveAttribute('controls');
    expect(view()).toBeInTheDocument();
  });

  it('a stall that was waited out while paused does not stop the next one showing', () => {
    const { fire, set } = open();
    set(true, 1);
    fire('waiting');
    pass(200);
    fire('suspend');
    pass(6_000);
    expect(view()).not.toBeInTheDocument();
    fire('waiting');
    pass(200);
    expect(view()).toBeInTheDocument();
  });

  it('has room for the words until the controls take their part of a low box', () => {
    const { fire } = open({ width: 400, height: 130 });
    expect(view()).toHaveTextContent('Loading');
    fire('loadeddata');
    fire('waiting');
    pass(200);
    expect(view()).toHaveTextContent('');
  });

  it('says the wait in one region that was there before it', () => {
    const { fire } = open();
    const status = screen.getByRole('status');
    pass(SAY_FIRST_MS);
    expect(status).toHaveTextContent('Loading');
    fire('loadeddata');
    pass(0);
    expect(status).toHaveTextContent('');
  });

  it('shows nothing over a video at rest', () => {
    renderWithKit(<AttachmentTile kind="video" name="clip.mp4" poster="/p.png" onOpen={() => undefined} />);
    expect(screen.queryByRole('status')).not.toBeInTheDocument();
    expect(view()).not.toBeInTheDocument();
  });
});
