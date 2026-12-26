/** The shell's trim: its states, and that the range keeps a second between its ends. */
import { describe, it, expect, vi, afterEach } from 'vitest';
import { act, fireEvent, screen, waitFor } from '@testing-library/react';
import { delay, http, HttpResponse } from 'msw';
import { server } from '../../../msw/server';
import { ReplayTrim } from '../../../../shell/lounge/pieces/replay/ReplayTrim';
import { API, renderInKit, setHandle } from './replaySetup';

vi.mock('../../../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});

function serve(active: boolean, durationSeconds = 120) {
  server.use(
    http.get(`${API}/livekit/replay/session-info`, () => HttpResponse.json({ hasActiveSession: active })),
    http.post(`${API}/livekit/replay/preview/snapshot`, () =>
      HttpResponse.json({ snapshotId: 'snap-1', durationSeconds, bufferStartTime: new Date(0).toISOString() }),
    ),
  );
}

describe('ReplayTrim', () => {
  it('says there is no replay without a session', async () => {
    serve(false);
    renderInKit(<ReplayTrim onRangeChange={vi.fn()} />);
    expect(await screen.findByText(/No replay yet/)).toBeInTheDocument();
  });

  it('says it is warming up while the buffer has no time in it', async () => {
    serve(true, 0);
    renderInKit(<ReplayTrim onRangeChange={vi.fn()} />);
    expect(await screen.findByText(/Getting your replay ready/)).toBeInTheDocument();
  });

  it('starts on the last minute and keeps the ends a second apart', async () => {
    serve(true);
    const onRangeChange = vi.fn();
    const onSnapshotChange = vi.fn();
    renderInKit(<ReplayTrim onRangeChange={onRangeChange} onSnapshotChange={onSnapshotChange} />);
    const start = await screen.findByRole('slider', { name: 'Trim start time' });
    const end = screen.getByRole('slider', { name: 'Trim end time' });
    expect(onSnapshotChange).toHaveBeenCalledWith('snap-1');
    expect(onRangeChange).toHaveBeenLastCalledWith(60, 120);

    setHandle(start, 120);
    await waitFor(() => expect(onRangeChange).toHaveBeenLastCalledWith(119, 120));
    setHandle(end, 0);
    await waitFor(() => expect(onRangeChange).toHaveBeenLastCalledWith(119, 120));
    setHandle(start, 0);
    setHandle(end, 0);
    await waitFor(() => expect(onRangeChange).toHaveBeenLastCalledWith(0, 1));
  });
});

/** jsdom has no layout: the track is 120 px from x = 0, one px a second of a 120 s buffer. */
function measureTrack() {
  vi.spyOn(screen.getByTestId('trim-track'), 'getBoundingClientRect').mockReturnValue(new DOMRect(0, 0, 120, 80));
}
const pointer = (type: 'pointerDown' | 'pointerMove' | 'pointerUp', clientX: number, pointerType = 'mouse') =>
  fireEvent[type](screen.getByTestId('trim-press-area'), { clientX, pointerId: 1, button: 0, pointerType });

describe('ReplayTrim timeline', () => {
  async function openTimeline() {
    serve(true);
    const onRangeChange = vi.fn();
    renderInKit(<ReplayTrim onRangeChange={onRangeChange} />);
    const start = await screen.findByRole('slider', { name: 'Trim start time' });
    const end = screen.getByRole('slider', { name: 'Trim end time' });
    measureTrack();
    return { onRangeChange, start, end };
  }

  it('shows the times, the ruler and the hint, with the handles read as times', async () => {
    const { start, end } = await openTimeline();
    expect(screen.getByText('Start: 1:00')).toBeInTheDocument();
    expect(screen.getByText('Duration: 1:00')).toBeInTheDocument();
    expect(screen.getByText('End: 2:00')).toBeInTheDocument();
    expect(screen.getByText(/Drag the green and red handles.*Buffer: 2:00 total/)).toBeInTheDocument();
    expect(screen.getByText('0:30')).toBeInTheDocument();
    expect(start).toHaveAttribute('aria-valuetext', '1:00');
    expect(start).toHaveAttribute('aria-valuemax', '119');
    expect(end).toHaveAttribute('aria-valuemin', '61');
    expect(end).toHaveAttribute('aria-valuemax', '120');
  });

  it('drags a handle from where it was grabbed, and stops it a second from the other', async () => {
    const { onRangeChange } = await openTimeline();
    // 5 px left of the start handle: no jump on the press
    pointer('pointerDown', 55);
    expect(onRangeChange).toHaveBeenCalledTimes(1);
    pointer('pointerMove', 25);
    expect(onRangeChange).toHaveBeenLastCalledWith(30, 120);
    pointer('pointerMove', 500);
    expect(onRangeChange).toHaveBeenLastCalledWith(119, 120);
    pointer('pointerMove', -500);
    expect(onRangeChange).toHaveBeenLastCalledWith(0, 120);
    pointer('pointerUp', -500);
    pointer('pointerMove', 80);
    expect(onRangeChange).toHaveBeenLastCalledWith(0, 120);
  });

  it('gives a finger a wider reach than a mouse', async () => {
    const { onRangeChange } = await openTimeline();
    pointer('pointerDown', 40, 'mouse');
    pointer('pointerMove', 10, 'mouse');
    expect(onRangeChange).toHaveBeenCalledTimes(1);
    pointer('pointerUp', 10, 'mouse');
    pointer('pointerDown', 40, 'touch');
    pointer('pointerMove', 30, 'touch');
    expect(onRangeChange).toHaveBeenLastCalledWith(50, 120);
  });

  it('seeks the preview on a press away from the handles', async () => {
    const { onRangeChange } = await openTimeline();
    Object.defineProperty(video(), 'readyState', { value: 4, configurable: true });
    pointer('pointerDown', 20);
    expect(video().currentTime).toBe(20);
    expect(onRangeChange).toHaveBeenCalledTimes(1);
  });

  it('moves the nearer handle there when there is no picture to seek', async () => {
    server.use(http.get('*/livekit/replay/preview/snapshot/:id', () => new HttpResponse(null, { status: 404 })));
    const { onRangeChange } = await openTimeline();
    fire('error');
    await screen.findByRole('button', { name: 'Retry' });
    measureTrack();
    pointer('pointerDown', 20);
    expect(onRangeChange).toHaveBeenLastCalledWith(20, 120);
  });

  it('moves with the arrows, by ten with Shift or Page, and to its limit with Home and End', async () => {
    const { onRangeChange, start, end } = await openTimeline();
    const press = (handle: HTMLElement, key: string, shiftKey = false) => fireEvent.keyDown(handle, { key, shiftKey });
    press(start, 'ArrowRight');
    expect(onRangeChange).toHaveBeenLastCalledWith(61, 120);
    press(start, 'ArrowDown', true);
    expect(onRangeChange).toHaveBeenLastCalledWith(51, 120);
    press(start, 'PageUp');
    expect(onRangeChange).toHaveBeenLastCalledWith(61, 120);
    press(start, 'End');
    expect(onRangeChange).toHaveBeenLastCalledWith(119, 120);
    press(start, 'Home');
    expect(onRangeChange).toHaveBeenLastCalledWith(0, 120);
    press(end, 'Home');
    expect(onRangeChange).toHaveBeenLastCalledWith(0, 1);
    press(end, 'End');
    expect(onRangeChange).toHaveBeenLastCalledWith(0, 120);
  });

  it('takes the whole of a buffer shorter than a minute', async () => {
    serve(true, 25);
    const onRangeChange = vi.fn();
    renderInKit(<ReplayTrim onRangeChange={onRangeChange} />);
    await screen.findByRole('slider', { name: 'Trim start time' });
    expect(onRangeChange).toHaveBeenLastCalledWith(0, 25);
  });

  it('keeps the selection length on Refresh, ending at the new end', async () => {
    let buffer = 120;
    server.use(
      http.get(`${API}/livekit/replay/session-info`, () => HttpResponse.json({ hasActiveSession: true })),
      http.post(`${API}/livekit/replay/preview/snapshot`, () =>
        HttpResponse.json({ snapshotId: `snap-${buffer}`, durationSeconds: buffer, bufferStartTime: new Date(0).toISOString() }),
      ),
    );
    const onRangeChange = vi.fn();
    const { user } = renderInKit(<ReplayTrim onRangeChange={onRangeChange} />);
    setHandle(await screen.findByRole('slider', { name: 'Trim start time' }), 20);
    setHandle(screen.getByRole('slider', { name: 'Trim end time' }), 50);
    buffer = 200;
    await user.click(screen.getByRole('button', { name: 'Refresh preview' }));
    await waitFor(() => expect(onRangeChange).toHaveBeenLastCalledWith(170, 200));
  });
});

const BUFFER_START = Date.parse('2026-01-01T00:00:00Z');

/** An active session whose snapshots are answered by `answer`, counted from 1. */
function serveSnapshots(answer: (n: number, signal: AbortSignal) => Response | Promise<Response>) {
  const asked = { count: 0 };
  server.use(
    http.get(`${API}/livekit/replay/session-info`, () => HttpResponse.json({ hasActiveSession: true })),
    http.post(`${API}/livekit/replay/preview/snapshot`, ({ request }) => answer((asked.count += 1), request.signal)),
  );
  return asked;
}

const snapshot = (n = 1, movedSeconds = 0) =>
  HttpResponse.json({
    snapshotId: `snap-${n}`,
    durationSeconds: 120,
    bufferStartTime: new Date(BUFFER_START + movedSeconds * 1000).toISOString(),
  });
const busyAnswer = (message: string) => HttpResponse.json({ statusCode: 429, message }, { status: 429 });
const BEING_MADE = 'A replay preview is already being made. Wait for it to finish.';

/** The view over the box, while it shows these words. */
const view = (words = 'Loading preview') =>
  screen.queryAllByTestId('media-loading').find((element) => element.textContent === words) ?? null;
const spinner = () => view();
const SLOW = 'Still loading, this is taking longer than usual';
const video = () => screen.getByLabelText('Replay buffer preview') as HTMLVideoElement;
const fire = (type: string) => act(() => void video().dispatchEvent(new Event(type)));
/** Lets the faked clock and the requests move on. */
const pass = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));

async function openWithPreview() {
  const view = renderInKit(<ReplayTrim onRangeChange={vi.fn()} />);
  await screen.findByRole('slider', { name: 'Trim start time' });
  return view;
}

describe('ReplayTrim loading and errors', () => {
  afterEach(() => vi.useRealTimers());

  it('spins, without the warming-up text, while the first snapshot is on its way', async () => {
    const asked = serveSnapshots(async () => {
      await delay('infinite');
      return snapshot();
    });
    renderInKit(<ReplayTrim onRangeChange={vi.fn()} />);
    await waitFor(() => expect(asked.count).toBe(1));
    await delay(50);
    expect(spinner()).toBeInTheDocument();
    // In the box the video will take
    expect(video()).toBeInTheDocument();
    expect(screen.queryByText(/Getting your replay ready/)).not.toBeInTheDocument();
  });

  it('shows one box from the moment it opens until the first frame: the same status and video throughout', async () => {
    serveSnapshots(() => snapshot());
    renderInKit(<ReplayTrim onRangeChange={vi.fn()} />);
    // Before the session has answered
    const status = spinner();
    const said = screen.getByRole('status');
    await waitFor(() => expect(said).toHaveTextContent('Loading preview'));
    const element = video();
    await screen.findByRole('slider', { name: 'Trim start time' });
    expect(spinner()).toBe(status);
    expect(video()).toBe(element);
    fire('loadedmetadata');
    expect(spinner()).toBe(status);
    fire('seeked');
    expect(spinner()).not.toBeInTheDocument();
    expect(video()).toBe(element);
    expect(screen.getByRole('status')).toBe(said);
    await waitFor(() => expect(said).toHaveTextContent(''));
  });

  it('says after ten seconds that the wait is long, and starts again for the next wait', async () => {
    serveSnapshots(() => snapshot());
    vi.useFakeTimers({ shouldAdvanceTime: true });
    await openWithPreview();
    const slow = () => view(SLOW);
    await pass(9_000);
    expect(slow()).not.toBeInTheDocument();
    await pass(1_500);
    expect(slow()).toBeInTheDocument();
    fire('seeked');
    expect(slow()).not.toBeInTheDocument();
    fire('seeking');
    await pass(200);
    expect(spinner()).toBeInTheDocument();
    expect(slow()).not.toBeInTheDocument();
    fire('seeked');
  });

  it('keeps the box, not the keep-sharing line, once the buffer has time in it', async () => {
    let answer = () => {};
    const released = new Promise<void>((resolve) => (answer = resolve));
    let recorded = 0;
    server.use(
      http.get(`${API}/livekit/replay/session-info`, () =>
        HttpResponse.json({ hasActiveSession: true, totalDurationSeconds: recorded }),
      ),
      http.post(`${API}/livekit/replay/preview/snapshot`, async () => {
        if (recorded === 0) return HttpResponse.json({ snapshotId: 's', durationSeconds: 0, bufferStartTime: new Date(0).toISOString() });
        await released;
        return snapshot();
      }),
    );
    vi.useFakeTimers({ shouldAdvanceTime: true });
    renderInKit(<ReplayTrim onRangeChange={vi.fn()} />);
    expect(await screen.findByText(/Getting your replay ready/)).toBeInTheDocument();
    expect(spinner()).not.toBeInTheDocument();
    recorded = 30;
    await pass(5_000);
    await waitFor(() => expect(spinner()).toBeInTheDocument());
    expect(screen.queryByText(/Getting your replay ready/)).not.toBeInTheDocument();
    answer();
    await screen.findByRole('slider', { name: 'Trim start time' });
  });

  it('spins until the first seek lands', async () => {
    serveSnapshots(() => snapshot());
    await openWithPreview();
    fire('loadedmetadata');
    expect(spinner()).toBeInTheDocument();
    fire('seeked');
    expect(spinner()).not.toBeInTheDocument();
  });

  it.each([
    ['seeking', 'seeked'],
    ['waiting', 'playing'],
  ])('spins on a long %s only, until %s', async (from, until) => {
    serveSnapshots(() => snapshot());
    await openWithPreview();
    fire('seeked');
    vi.useFakeTimers();
    fire(from);
    await pass(100);
    expect(spinner()).not.toBeInTheDocument();
    fire(until);
    await pass(1000);
    expect(spinner()).not.toBeInTheDocument();
    fire(from);
    await pass(200);
    expect(spinner()).toBeInTheDocument();
    fire(until);
    expect(spinner()).not.toBeInTheDocument();
  });

  it('gives up on a snapshot after a minute, cancels it and offers Retry', async () => {
    let signal: AbortSignal | undefined;
    const asked = serveSnapshots(async (_, requestSignal) => {
      signal = requestSignal;
      await delay('infinite');
      return snapshot();
    });
    vi.useFakeTimers({ shouldAdvanceTime: true });
    renderInKit(<ReplayTrim onRangeChange={vi.fn()} />);
    await waitFor(() => expect(asked.count).toBe(1));
    await pass(59_000);
    expect(screen.queryByRole('button', { name: 'Retry' })).not.toBeInTheDocument();
    await pass(2_000);
    expect(await screen.findByText('The preview took too long. Try again.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Retry' })).toBeInTheDocument();
    await waitFor(() => expect(signal?.aborted).toBe(true));
  });

  it('waits out a preview that is still being made', async () => {
    const asked = serveSnapshots((n) => (n < 3 ? busyAnswer(BEING_MADE) : snapshot()));
    vi.useFakeTimers({ shouldAdvanceTime: true });
    renderInKit(<ReplayTrim onRangeChange={vi.fn()} />);
    await waitFor(() => expect(asked.count).toBe(1));
    await pass(10_000);
    await waitFor(() => expect(asked.count).toBe(2));
    expect(screen.queryByText(BEING_MADE)).not.toBeInTheDocument();
    await pass(10_000);
    expect(await screen.findByRole('slider', { name: 'Trim start time' })).toBeInTheDocument();
  });

  it('stops waiting after a minute', async () => {
    const asked = serveSnapshots(() => busyAnswer(BEING_MADE));
    vi.useFakeTimers({ shouldAdvanceTime: true });
    renderInKit(<ReplayTrim onRangeChange={vi.fn()} />);
    for (let n = 1; n <= 7; n += 1) {
      await waitFor(() => expect(asked.count).toBe(n));
      await pass(10_000);
    }
    expect(await screen.findByText(BEING_MADE)).toBeInTheDocument();
    await pass(60_000);
    expect(asked.count).toBe(7);
  });

  it('says to wait when rate limited, without asking again', async () => {
    const asked = serveSnapshots(() => busyAnswer('ThrottlerException: Too Many Requests'));
    renderInKit(<ReplayTrim onRangeChange={vi.fn()} />);
    expect(await screen.findByText('Too many preview requests. Wait a minute, then try again.')).toBeInTheDocument();
    expect(asked.count).toBe(1);
  });

  it('asks nothing more once closed', async () => {
    const asked = serveSnapshots(() => busyAnswer(BEING_MADE));
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const view = renderInKit(<ReplayTrim onRangeChange={vi.fn()} />);
    await waitFor(() => expect(asked.count).toBe(1));
    await pass(1_000);
    view.unmount();
    await pass(60_000);
    expect(asked.count).toBe(1);
  });

  it.each([
    [404, 'This replay preview has expired.'],
    [429, 'Too many preview requests. Wait a minute, then try again.'],
    [500, 'Could not load the video preview. Please try again.'],
  ])('asks for one byte after a video error: %s', async (status, message) => {
    serveSnapshots(() => snapshot());
    const ranges: (string | null)[] = [];
    // MSW's copy of the request drops `cache`: read what fetch was given
    const fetched = vi.spyOn(globalThis, 'fetch');
    server.use(
      http.get('*/livekit/replay/preview/snapshot/:id', ({ request }) => {
        ranges.push(request.headers.get('Range'));
        return new HttpResponse(null, { status });
      }),
    );
    await openWithPreview();
    fire('error');
    expect(await screen.findByText(message)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Retry' })).toBeInTheDocument();
    expect(spinner()).not.toBeInTheDocument();
    expect(ranges).toEqual(['bytes=0-0']);
    expect(fetched).toHaveBeenCalledWith(
      expect.stringContaining('/preview/snapshot/snap-1'),
      expect.objectContaining({ cache: 'no-store' }),
    );
    fetched.mockRestore();
  });

  it('keeps the picked footage on Retry', async () => {
    // The buffer's start has moved 5 s on by the second snapshot
    serveSnapshots((n) => snapshot(n, (n - 1) * 5));
    server.use(http.get('*/livekit/replay/preview/snapshot/:id', () => new HttpResponse(null, { status: 404 })));
    const onRangeChange = vi.fn();
    const onSnapshotChange = vi.fn();
    const { user } = renderInKit(<ReplayTrim onRangeChange={onRangeChange} onSnapshotChange={onSnapshotChange} />);
    setHandle(await screen.findByRole('slider', { name: 'Trim start time' }), 20);
    setHandle(screen.getByRole('slider', { name: 'Trim end time' }), 50);
    fire('error');
    await user.click(await screen.findByRole('button', { name: 'Retry' }));
    await waitFor(() => expect(onSnapshotChange).toHaveBeenLastCalledWith('snap-2'));
    expect(onRangeChange).toHaveBeenLastCalledWith(15, 45);
  });

  it.each([
    ['partly gone', 30, [0, 20]],
    ['all gone', 60, [90, 120]],
    ['of an earlier share', 3600, [90, 120]],
  ])('on Retry with the picked footage %s', async (_, movedSeconds, [start, end]) => {
    serveSnapshots((n) => snapshot(n, (n - 1) * movedSeconds));
    server.use(http.get('*/livekit/replay/preview/snapshot/:id', () => new HttpResponse(null, { status: 404 })));
    const onRangeChange = vi.fn();
    const onSnapshotChange = vi.fn();
    const { user } = renderInKit(<ReplayTrim onRangeChange={onRangeChange} onSnapshotChange={onSnapshotChange} />);
    setHandle(await screen.findByRole('slider', { name: 'Trim start time' }), 20);
    setHandle(screen.getByRole('slider', { name: 'Trim end time' }), 50);
    fire('error');
    await user.click(await screen.findByRole('button', { name: 'Retry' }));
    await waitFor(() => expect(onSnapshotChange).toHaveBeenLastCalledWith('snap-2'));
    expect(onRangeChange).toHaveBeenLastCalledWith(start, end);
  });

  it('gives the video its source when the snapshot answers before the session', async () => {
    let answerSession = () => {};
    const sessionAnswered = new Promise<void>((resolve) => (answerSession = resolve));
    server.use(
      http.get(`${API}/livekit/replay/session-info`, async () => {
        await sessionAnswered;
        return HttpResponse.json({ hasActiveSession: true });
      }),
      http.post(`${API}/livekit/replay/preview/snapshot`, () => snapshot()),
    );
    const onSnapshotChange = vi.fn();
    renderInKit(<ReplayTrim onRangeChange={vi.fn()} onSnapshotChange={onSnapshotChange} />);
    await waitFor(() => expect(onSnapshotChange).toHaveBeenCalledWith('snap-1'));
    answerSession();
    await screen.findByRole('slider', { name: 'Trim start time' });
    expect(video().getAttribute('src')).toContain('/preview/snapshot/snap-1');
    fire('seeked');
    expect(spinner()).not.toBeInTheDocument();
  });

  it.each(['seeked', 'error'])('keeps spinning through a Refresh when the old video fires %s', async (type) => {
    let answer = () => {};
    const released = new Promise<void>((resolve) => (answer = resolve));
    const asked = serveSnapshots(async (n) => {
      if (n > 1) await released;
      return snapshot(n);
    });
    server.use(http.get('*/livekit/replay/preview/snapshot/:id', () => new HttpResponse(null, { status: 404 })));
    const onSnapshotChange = vi.fn();
    const { user } = renderInKit(<ReplayTrim onRangeChange={vi.fn()} onSnapshotChange={onSnapshotChange} />);
    await screen.findByRole('slider', { name: 'Trim start time' });
    fire('seeked');
    await user.click(screen.getByRole('button', { name: 'Refresh preview' }));
    await waitFor(() => expect(asked.count).toBe(2));
    fire(type);
    if (type === 'error') await screen.findByText('This replay preview has expired.');
    else expect(spinner()).toBeInTheDocument();
    // Every state of the box from the answer on: words or the spinner, never empty
    const empty: string[] = [];
    const seen = new MutationObserver(() => {
      if (!spinner() && !screen.queryByText('This replay preview has expired.')) empty.push(video().src);
    });
    seen.observe(document.body, { childList: true, subtree: true, attributes: true });
    answer();
    await waitFor(() => expect(video().getAttribute('src')).toContain('snap-2'));
    seen.disconnect();
    expect(empty).toEqual([]);
    expect(spinner()).toBeInTheDocument();
    fire('seeked');
    expect(spinner()).not.toBeInTheDocument();
  });

  /** A video that has its metadata and no frame, as iOS leaves it until a tap. */
  async function openWithMetadataOnly() {
    serveSnapshots(() => snapshot());
    const view = await openWithPreview();
    const play = vi.fn(() => Promise.resolve());
    Object.defineProperty(video(), 'readyState', { value: 1, configurable: true });
    Object.defineProperty(video(), 'play', { value: play, configurable: true });
    return { ...view, play };
  }

  it('stops spinning when no frame follows the metadata', async () => {
    await openWithMetadataOnly();
    vi.useFakeTimers();
    fire('loadedmetadata');
    // The seek that is held back
    fire('seeking');
    await pass(4_000);
    expect(spinner()).toBeInTheDocument();
    await pass(2_000);
    expect(spinner()).not.toBeInTheDocument();
  });

  it('keeps spinning through a quiet spell in a slow load', async () => {
    await openWithMetadataOnly();
    let networkState: number = HTMLMediaElement.NETWORK_LOADING;
    Object.defineProperty(video(), 'networkState', { get: () => networkState, configurable: true });
    vi.useFakeTimers();
    fire('loadedmetadata');
    await pass(12_000);
    expect(screen.getByTestId('media-loading')).toBeInTheDocument();
    // The browser stops asking for data: held back.
    networkState = HTMLMediaElement.NETWORK_IDLE;
    await pass(5_000);
    expect(screen.queryByTestId('media-loading')).not.toBeInTheDocument();
  });

  it('waits again from the last bytes', async () => {
    await openWithMetadataOnly();
    vi.useFakeTimers();
    fire('loadedmetadata');
    await pass(4_000);
    fire('progress');
    await pass(4_000);
    expect(spinner()).toBeInTheDocument();
    await pass(1_500);
    expect(spinner()).not.toBeInTheDocument();
  });

  it('offers Retry when the warm-up tries run out with nothing in them', async () => {
    const asked = { count: 0 };
    server.use(
      // The server's total counts the open chunk by the clock, ahead of what a snapshot holds
      http.get(`${API}/livekit/replay/session-info`, () =>
        HttpResponse.json({ hasActiveSession: true, totalDurationSeconds: 1 + Math.random() }),
      ),
      http.post(`${API}/livekit/replay/preview/snapshot`, () => {
        asked.count += 1;
        return HttpResponse.json({ snapshotId: 's', durationSeconds: 0, bufferStartTime: new Date(0).toISOString() });
      }),
    );
    vi.useFakeTimers({ shouldAdvanceTime: true });
    renderInKit(<ReplayTrim onRangeChange={vi.fn()} />);
    await waitFor(() => expect(asked.count).toBeGreaterThan(0));
    for (let i = 0; i < 30; i += 1) await pass(5_000);
    expect(await screen.findByText('The preview is still not ready. Try again.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Retry' })).toBeInTheDocument();
    expect(spinner()).not.toBeInTheDocument();
    expect(asked.count).toBe(25);
  });

  it.each(['Play video', 'Play selection from start'])('plays with the metadata only: %s', async (name) => {
    const { user, play } = await openWithMetadataOnly();
    fire('loadedmetadata');
    await user.click(screen.getByRole('button', { name }));
    expect(play).toHaveBeenCalled();
    fire('playing');
    expect(spinner()).not.toBeInTheDocument();
  });
});

describe('ReplayTrim review fixes', () => {
  afterEach(() => vi.restoreAllMocks());

  async function openReady(readyState: number) {
    serve(true);
    const onRangeChange = vi.fn();
    const view = renderInKit(<ReplayTrim onRangeChange={onRangeChange} />);
    const start = await screen.findByRole('slider', { name: 'Trim start time' });
    const end = screen.getByRole('slider', { name: 'Trim end time' });
    measureTrack();
    const video = document.querySelector('video')!;
    Object.defineProperty(video, 'readyState', { value: readyState, configurable: true });
    fireEvent(video, new Event('seeked'));
    return { ...view, onRangeChange, start, end, video };
  }
  const area = () => screen.getByTestId('trim-press-area');
  const at = (type: 'pointerDown' | 'pointerMove' | 'pointerUp' | 'pointerCancel' | 'lostPointerCapture', clientX: number, pointerId = 1) =>
    fireEvent[type](area(), { clientX, pointerId, button: 0, pointerType: 'mouse' });

  it('plays from the start when the playhead is at or past the end', async () => {
    vi.spyOn(HTMLMediaElement.prototype, 'play').mockResolvedValue(undefined);
    const { end, video } = await openReady(4);
    setHandle(end, 80);
    at('pointerDown', 110);
    expect(video.currentTime).toBe(110);
    fireEvent.click(screen.getByRole('button', { name: 'Play video' }));
    expect(video.currentTime).toBe(60);
  });

  it('plays on from the playhead when it is inside the selection', async () => {
    vi.spyOn(HTMLMediaElement.prototype, 'play').mockResolvedValue(undefined);
    const { video } = await openReady(4);
    at('pointerDown', 90);
    fireEvent.click(screen.getByRole('button', { name: 'Play video' }));
    expect(video.currentTime).toBe(90);
  });

  it('seeks and jumps with only the metadata loaded', async () => {
    const { video } = await openReady(1);
    at('pointerDown', 20);
    expect(video.currentTime).toBe(20);
    fireEvent.click(screen.getByRole('button', { name: 'Jump to start of selection' }));
    expect(video.currentTime).toBe(60);
    fireEvent.click(screen.getByRole('button', { name: 'Jump to end of selection' }));
    expect(video.currentTime).toBe(119);
  });

  it('stays where a paused seek past the end put it, with loop on', async () => {
    const { end, video } = await openReady(4);
    setHandle(end, 80);
    fireEvent.click(screen.getByRole('button', { name: /Loop/ }));
    at('pointerDown', 110);
    fireEvent(video, new Event('timeupdate'));
    expect(video.currentTime).toBe(110);
  });

  it('ignores a second pointer during a drag, and reads only the dragging pointer', async () => {
    const { onRangeChange } = await openReady(4);
    at('pointerDown', 60);
    at('pointerDown', 120, 2);
    at('pointerMove', 100, 2);
    expect(onRangeChange).toHaveBeenCalledTimes(1);
    at('pointerUp', 100, 2);
    at('pointerMove', 30);
    expect(onRangeChange).toHaveBeenLastCalledWith(30, 120);
  });

  it.each(['pointerCancel', 'lostPointerCapture'] as const)('takes a new drag after %s', async (type) => {
    const { onRangeChange } = await openReady(4);
    at('pointerDown', 60);
    at(type, 60);
    at('pointerMove', 10);
    expect(onRangeChange).toHaveBeenCalledTimes(1);
    at('pointerDown', 120, 2);
    at('pointerMove', 90, 2);
    expect(onRangeChange).toHaveBeenLastCalledWith(60, 90);
  });

  it('focuses a handle without scrolling to it', async () => {
    const { start, end } = await openReady(4);
    const startFocus = vi.spyOn(start, 'focus');
    const endFocus = vi.spyOn(end, 'focus');
    at('pointerDown', 60);
    at('pointerUp', 60);
    expect(startFocus).toHaveBeenCalledWith({ preventScroll: true });
    at('pointerDown', 20);
    expect(startFocus).toHaveBeenCalledTimes(2);
    expect(startFocus).toHaveBeenLastCalledWith({ preventScroll: true });
    expect(endFocus).not.toHaveBeenCalled();
  });

  it('names the Loop button with the words on it', async () => {
    await openReady(4);
    const loop = screen.getByRole('button', { name: 'Loop OFF' });
    fireEvent.click(loop);
    expect(loop).toHaveAccessibleName('Loop ON');
    expect(loop).toHaveAttribute('aria-pressed', 'true');
  });
});
