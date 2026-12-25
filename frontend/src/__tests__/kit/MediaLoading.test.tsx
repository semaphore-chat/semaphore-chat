import { describe, expect, it, vi, afterEach } from 'vitest';
import { act, screen } from '@testing-library/react';
import { AttachmentTile, MediaLoading } from '../../kit';
import { renderWithKit } from '../test-utils/renderWithKit';

describe('MediaLoading', () => {
  it('is a polite status named by its words, with them shown', () => {
    renderWithKit(<MediaLoading words="Loading preview" />);
    const status = screen.getByRole('status', { name: 'Loading preview' });
    expect(status).toHaveAttribute('aria-live', 'polite');
    expect(status).toHaveTextContent('Loading preview');
  });

  it('compact keeps the name and drops the words', () => {
    renderWithKit(<MediaLoading words="Loading" compact />);
    expect(screen.getByRole('status', { name: 'Loading' })).toHaveTextContent('');
  });

  it('silent is not a status', () => {
    renderWithKit(<MediaLoading words="Loading" silent />);
    expect(screen.queryByRole('status')).not.toBeInTheDocument();
  });
});

describe('a video attachment waiting for its picture', () => {
  afterEach(() => vi.useRealTimers());

  const open = () => {
    const view = renderWithKit(<AttachmentTile kind="video" name="clip.mp4" src="/api/file/1" onOpen={() => undefined} />);
    const video = screen.getByLabelText('clip.mp4') as HTMLVideoElement;
    const fire = (type: string) => act(() => void video.dispatchEvent(new Event(type)));
    /** What jsdom cannot do: whether it plays, and how much of it is there. */
    const set = (paused: boolean, readyState: number) => {
      Object.defineProperty(video, 'paused', { value: paused, configurable: true });
      Object.defineProperty(video, 'readyState', { value: readyState, configurable: true });
    };
    return { ...view, fire, set };
  };
  const loading = () => screen.queryByRole('status', { name: 'Loading' });
  const pass = (ms: number) => act(() => void vi.advanceTimersByTime(ms));

  it.each(['loadeddata', 'canplay', 'playing', 'seeked', 'error'])('shows loading until %s', (type) => {
    const { fire } = open();
    expect(loading()).toBeInTheDocument();
    fire(type);
    expect(loading()).not.toBeInTheDocument();
  });

  it.each([
    ['waiting', 'playing'],
    ['waiting', 'canplay'],
    ['seeking', 'seeked'],
  ])('shows again on a long %s only, until %s', (from, until) => {
    vi.useFakeTimers();
    const { fire } = open();
    fire('loadeddata');
    fire(from);
    pass(100);
    expect(loading()).not.toBeInTheDocument();
    fire(until);
    pass(1_000);
    expect(loading()).not.toBeInTheDocument();
    fire(from);
    pass(200);
    expect(loading()).toBeInTheDocument();
    fire(until);
    expect(loading()).not.toBeInTheDocument();
  });

  it.each(['loadedmetadata', 'suspend'])('goes when a paused video is held back after %s', (type) => {
    vi.useFakeTimers();
    const { fire, set } = open();
    set(true, 1);
    fire(type);
    pass(4_000);
    expect(loading()).toBeInTheDocument();
    pass(1_500);
    expect(loading()).not.toBeInTheDocument();
    // Pressed: it shows again while the data comes.
    set(false, 1);
    fire('waiting');
    pass(200);
    expect(loading()).toBeInTheDocument();
  });

  it('stays while bytes are still arriving, and a stall notice does not hold it up', () => {
    vi.useFakeTimers();
    const { fire, set } = open();
    set(true, 1);
    fire('loadedmetadata');
    for (let i = 0; i < 4; i += 1) {
      pass(3_000);
      fire('progress');
    }
    expect(loading()).toBeInTheDocument();
    // iOS can report a stall over a video it is holding back.
    fire('stalled');
    pass(5_500);
    expect(loading()).not.toBeInTheDocument();
  });

  it('stays over a video that is playing toward its first frame', () => {
    vi.useFakeTimers();
    const { fire, set } = open();
    set(false, 1);
    fire('loadedmetadata');
    pass(20_000);
    expect(loading()).toBeInTheDocument();
  });

  it('shows nothing over a video at rest', () => {
    renderWithKit(<AttachmentTile kind="video" name="clip.mp4" poster="/p.png" onOpen={() => undefined} />);
    expect(screen.queryByRole('status')).not.toBeInTheDocument();
  });
});
