import { describe, it, expect, vi } from 'vitest';
import { act, screen, waitFor } from '@testing-library/react';
import { http, HttpResponse } from 'msw';
import { server } from '../msw/server';
import { renderWithProviders } from '../test-utils';
import { TrimPreview } from '../../components/Voice/TrimPreview';

vi.mock('../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});

const BASE_URL = 'http://localhost:3000';

/** Serve one snapshot per request; each request takes the next duration (the last one repeats). */
function mockSnapshots(...durations: number[]) {
  const queue = [...durations];
  let made = 0;
  server.use(
    http.get(`${BASE_URL}/api/livekit/replay/session-info`, () =>
      HttpResponse.json({ hasActiveSession: true }),
    ),
    http.post(`${BASE_URL}/api/livekit/replay/preview/snapshot`, () => {
      const durationSeconds = queue.length > 1 ? queue.shift()! : queue[0];
      made += 1;
      return HttpResponse.json({
        snapshotId: `snap-${made}`,
        durationSeconds,
        bufferStartTime: new Date(0).toISOString(),
      });
    }),
  );
  return { made: () => made };
}

describe('TrimPreview', () => {
  it('takes one snapshot and points the player at it', async () => {
    const snapshots = mockSnapshots(120);
    const onRangeChange = vi.fn();
    const onSnapshotChange = vi.fn();
    renderWithProviders(
      <TrimPreview onRangeChange={onRangeChange} onSnapshotChange={onSnapshotChange} />,
    );

    const video = await screen.findByLabelText('Replay buffer preview');
    await waitFor(() =>
      expect(video.getAttribute('src')).toContain('/livekit/replay/preview/snapshot/snap-1'),
    );
    // Default range: the last 60 seconds of the buffer.
    expect(onRangeChange).toHaveBeenCalledWith(60, 120);
    expect(onSnapshotChange).toHaveBeenCalledWith('snap-1');
    expect(snapshots.made()).toBe(1);
  });

  it('does not take a snapshot while the buffer has no duration yet', async () => {
    mockSnapshots(0);
    renderWithProviders(<TrimPreview onRangeChange={vi.fn()} />);

    expect(await screen.findByText(/Getting your replay ready/)).toBeInTheDocument();
  });

  it('reads the buffer again while it is warming up, and snapshots once it has time in it', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      // The one-shot egressSegmentsReady never comes: the poll must find the growth.
      const infos = [0, 120];
      const snapshots = mockSnapshots(0, 120);
      server.use(
        http.get(`${BASE_URL}/api/livekit/replay/session-info`, () =>
          HttpResponse.json({
            hasActiveSession: true,
            totalDurationSeconds: infos.length > 1 ? infos.shift()! : infos[0],
          }),
        ),
      );
      renderWithProviders(<TrimPreview onRangeChange={vi.fn()} />);

      expect(await screen.findByText(/Getting your replay ready/)).toBeInTheDocument();
      expect(snapshots.made()).toBe(1);

      await act(async () => {
        await vi.advanceTimersByTimeAsync(5_000);
      });

      const video = await screen.findByLabelText('Replay buffer preview');
      await waitFor(() =>
        expect(video.getAttribute('src')).toContain('/livekit/replay/preview/snapshot/snap-2'),
      );
      expect(snapshots.made()).toBe(2);

      // Ready: no more polling, no more snapshots.
      await act(async () => {
        await vi.advanceTimersByTimeAsync(15_000);
      });
      expect(snapshots.made()).toBe(2);
    } finally {
      vi.useRealTimers();
    }
  });

  it('does not re-snapshot by itself after a failure that is not the warm-up', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      let made = 0;
      server.use(
        http.get(`${BASE_URL}/api/livekit/replay/session-info`, () =>
          HttpResponse.json({ hasActiveSession: true, totalDurationSeconds: 120 }),
        ),
        http.post(`${BASE_URL}/api/livekit/replay/preview/snapshot`, () => {
          made += 1;
          return HttpResponse.json({ statusCode: 503, message: 'Replay is busy' }, { status: 503 });
        }),
      );
      renderWithProviders(<TrimPreview onRangeChange={vi.fn()} />);
      await waitFor(() => expect(made).toBe(1));
      await act(async () => {
        await vi.advanceTimersByTimeAsync(15_000);
      });
      expect(made).toBe(1);
      expect(screen.queryByText(/Getting your replay ready/)).not.toBeInTheDocument();
      expect(screen.getByText(/Replay is busy/)).toBeInTheDocument();
    } finally {
      vi.useRealTimers();
    }
  });

  it('re-snapshots after the warming-up 400 and initializes on a good snapshot', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      let made = 0;
      server.use(
        http.get(`${BASE_URL}/api/livekit/replay/session-info`, () =>
          HttpResponse.json({ hasActiveSession: true, totalDurationSeconds: 120 }),
        ),
        http.post(`${BASE_URL}/api/livekit/replay/preview/snapshot`, () => {
          made += 1;
          if (made === 1) {
            return HttpResponse.json(
              {
                statusCode: 400,
                message:
                  'Your replay is still warming up. Keep sharing your screen for a few seconds, then try again.',
              },
              { status: 400 },
            );
          }
          return HttpResponse.json({
            snapshotId: `snap-${made}`,
            durationSeconds: 120,
            bufferStartTime: new Date(0).toISOString(),
          });
        }),
      );
      renderWithProviders(<TrimPreview onRangeChange={vi.fn()} />);
      await waitFor(() => expect(made).toBe(1));
      await act(async () => {
        await vi.advanceTimersByTimeAsync(5_000);
      });
      const video = await screen.findByLabelText('Replay buffer preview');
      await waitFor(() =>
        expect(video.getAttribute('src')).toContain('/livekit/replay/preview/snapshot/snap-2'),
      );
      expect(made).toBe(2);
    } finally {
      vi.useRealTimers();
    }
  });

  it('"Refresh segments" takes a fresh snapshot and grows the buffer', async () => {
    const snapshots = mockSnapshots(120, 150);
    const onRangeChange = vi.fn();
    const { user } = renderWithProviders(
      <TrimPreview onRangeChange={onRangeChange} />,
    );

    await waitFor(() => expect(screen.getByText(/Buffer: 2:00 total/)).toBeInTheDocument());

    await user.click(screen.getByRole('button', { name: 'Refresh segments' }));

    await waitFor(() =>
      expect(screen.getByText(/Buffer: 2:30 total/)).toBeInTheDocument(),
    );
    expect(snapshots.made()).toBe(2);
    // The end handle sat at the old maximum, so it follows the new one.
    expect(onRangeChange).toHaveBeenLastCalledWith(90, 150);
  });

  it('exposes the loop toggle as a switch with aria-checked', async () => {
    mockSnapshots(120);
    const { user } = renderWithProviders(<TrimPreview onRangeChange={vi.fn()} />);

    const loop = await screen.findByRole('switch', { name: 'Toggle loop playback' });
    expect(loop).toHaveAttribute('aria-checked', 'false');

    await user.click(loop);

    expect(loop).toHaveAttribute('aria-checked', 'true');
    expect(loop).not.toHaveAttribute('aria-pressed');
  });
});
