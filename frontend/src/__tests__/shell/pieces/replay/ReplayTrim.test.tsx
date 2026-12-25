/** The shell's trim: its states, and that the range keeps a second between its ends. */
import { describe, it, expect, vi, afterEach } from 'vitest';
import { act, fireEvent, screen, waitFor } from '@testing-library/react';
import { delay, http, HttpResponse } from 'msw';
import { server } from '../../../msw/server';
import { ReplayTrim } from '../../../../shell/lounge/pieces/replay/ReplayTrim';
import { API, renderInKit } from './replaySetup';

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
    const start = await screen.findByRole('slider', { name: 'Start' });
    const end = screen.getByRole('slider', { name: 'End' });
    expect(onSnapshotChange).toHaveBeenCalledWith('snap-1');
    expect(onRangeChange).toHaveBeenLastCalledWith(60, 120);

    fireEvent.change(start, { target: { value: '120' } });
    await waitFor(() => expect(onRangeChange).toHaveBeenLastCalledWith(119, 120));
    fireEvent.change(end, { target: { value: '0' } });
    await waitFor(() => expect(onRangeChange).toHaveBeenLastCalledWith(119, 120));
    fireEvent.change(start, { target: { value: '0' } });
    fireEvent.change(end, { target: { value: '0' } });
    await waitFor(() => expect(onRangeChange).toHaveBeenLastCalledWith(0, 1));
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
  await screen.findByRole('slider', { name: 'Start' });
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
    await screen.findByRole('slider', { name: 'Start' });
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
    await screen.findByRole('slider', { name: 'Start' });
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
    expect(await screen.findByRole('slider', { name: 'Start' })).toBeInTheDocument();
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
    fireEvent.change(await screen.findByRole('slider', { name: 'Start' }), { target: { value: '20' } });
    fireEvent.change(screen.getByRole('slider', { name: 'End' }), { target: { value: '50' } });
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
    fireEvent.change(await screen.findByRole('slider', { name: 'Start' }), { target: { value: '20' } });
    fireEvent.change(screen.getByRole('slider', { name: 'End' }), { target: { value: '50' } });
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
    await screen.findByRole('slider', { name: 'Start' });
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
    await screen.findByRole('slider', { name: 'Start' });
    fire('seeked');
    await user.click(screen.getByRole('button', { name: 'Refresh segments' }));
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
