import { describe, it, expect, vi } from 'vitest';
import { fireEvent, screen, waitFor } from '@testing-library/react';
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

const hls = vi.hoisted(() => ({ created: 0 }));
vi.mock('hls.js', () => {
  class MockHls {
    static isSupported() {
      return true;
    }
    static Events = { MANIFEST_PARSED: 'm', ERROR: 'e', FRAG_LOADED: 'f' };
    loadSource = vi.fn();
    attachMedia = vi.fn();
    on = vi.fn();
    destroy = vi.fn();
    constructor() {
      hls.created += 1;
    }
  }
  return { default: MockHls };
});

const BASE_URL = 'http://localhost:3000';

/** A passthrough session; each snapshot request takes the next answer (the last one repeats). */
function mockPassthrough(...snapshots: Array<{ snapshotId: string; durationSeconds: number } | 'warming-up'>) {
  const queue = [...snapshots];
  const requests: number[] = [];
  server.use(
    http.get(`${BASE_URL}/api/livekit/replay/session-info`, () =>
      HttpResponse.json({ hasActiveSession: true, totalDurationSeconds: 95, recording: 'passthrough' }),
    ),
    http.post(`${BASE_URL}/api/livekit/replay/preview/snapshot`, () => {
      requests.push(Date.now());
      const next = queue.length > 1 ? queue.shift()! : queue[0];
      if (next === 'warming-up') {
        return HttpResponse.json(
          { statusCode: 400, message: 'Your replay is still warming up.' },
          { status: 400 },
        );
      }
      return HttpResponse.json({ ...next, bufferStartTime: '2026-12-05T10:00:00.000Z' }, { status: 201 });
    }),
  );
  return requests;
}

describe('TrimPreview (passthrough recording)', () => {
  it('plays a snapshot in a plain <video>, without hls.js', async () => {
    mockPassthrough({ snapshotId: 'snap-1', durationSeconds: 90 });
    const onRangeChange = vi.fn();
    const onSnapshotChange = vi.fn();
    renderWithProviders(
      <TrimPreview onRangeChange={onRangeChange} onSnapshotChange={onSnapshotChange} />,
    );

    const video = await screen.findByLabelText('Replay buffer preview');
    await waitFor(() =>
      expect(video.getAttribute('src')).toContain('/livekit/replay/preview/snapshot/snap-1'),
    );
    expect(onSnapshotChange).toHaveBeenCalledWith('snap-1');
    // Default range: the last 60 seconds of the snapshot.
    expect(onRangeChange).toHaveBeenCalledWith(30, 90);
    expect(hls.created).toBe(0);
  });

  it('"Refresh segments" takes a new snapshot and keeps the selection length', async () => {
    const requests = mockPassthrough(
      { snapshotId: 'snap-1', durationSeconds: 90 },
      { snapshotId: 'snap-2', durationSeconds: 120 },
    );
    const onRangeChange = vi.fn();
    const onSnapshotChange = vi.fn();
    const { user } = renderWithProviders(
      <TrimPreview onRangeChange={onRangeChange} onSnapshotChange={onSnapshotChange} />,
    );
    const video = await screen.findByLabelText('Replay buffer preview');
    await waitFor(() => expect(video.getAttribute('src')).toContain('snap-1'));

    await user.click(screen.getByRole('button', { name: 'Refresh segments' }));

    await waitFor(() => expect(video.getAttribute('src')).toContain('snap-2'));
    expect(requests).toHaveLength(2);
    expect(onSnapshotChange).toHaveBeenLastCalledWith('snap-2');
    expect(onRangeChange).toHaveBeenLastCalledWith(60, 120);
  });

  it('shows why there is no snapshot yet and retries', async () => {
    const requests = mockPassthrough('warming-up', { snapshotId: 'snap-1', durationSeconds: 40 });
    const { user } = renderWithProviders(<TrimPreview onRangeChange={vi.fn()} />);

    expect(await screen.findByText(/still warming up/)).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Retry' }));

    const video = await screen.findByLabelText('Replay buffer preview');
    await waitFor(() => expect(video.getAttribute('src')).toContain('snap-1'));
    expect(requests).toHaveLength(2);
  });

  it('Retry after the preview fails to play takes a fresh snapshot', async () => {
    // snap-1 was tidied away on the server (or expired): reloading its URL can't help
    const requests = mockPassthrough(
      { snapshotId: 'snap-1', durationSeconds: 90 },
      { snapshotId: 'snap-2', durationSeconds: 95 },
    );
    const { user } = renderWithProviders(<TrimPreview onRangeChange={vi.fn()} />);
    const video = await screen.findByLabelText('Replay buffer preview');
    await waitFor(() => expect(video.getAttribute('src')).toContain('snap-1'));

    fireEvent.error(video);
    expect(await screen.findByText('Could not load the video preview. Please try again.')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Retry' }));

    await waitFor(() => expect(video.getAttribute('src')).toContain('snap-2'));
    expect(requests).toHaveLength(2);
    expect(screen.queryByText('Could not load the video preview. Please try again.')).not.toBeInTheDocument();
  });

  it('a new snapshot clears an error the old preview reported while it was being made', async () => {
    let release!: () => void;
    const gate = new Promise<void>((resolve) => (release = resolve));
    let calls = 0;
    server.use(
      http.get(`${BASE_URL}/api/livekit/replay/session-info`, () =>
        HttpResponse.json({ hasActiveSession: true, totalDurationSeconds: 95, recording: 'passthrough' }),
      ),
      http.post(`${BASE_URL}/api/livekit/replay/preview/snapshot`, async () => {
        calls += 1;
        if (calls === 2) await gate; // the refresh is slow
        return HttpResponse.json(
          { snapshotId: `snap-${calls}`, durationSeconds: 90 + calls, bufferStartTime: '2026-12-05T10:00:00.000Z' },
          { status: 201 },
        );
      }),
    );
    const { user } = renderWithProviders(<TrimPreview onRangeChange={vi.fn()} />);
    const video = await screen.findByLabelText('Replay buffer preview');
    await waitFor(() => expect(video.getAttribute('src')).toContain('snap-1'));

    await user.click(screen.getByRole('button', { name: 'Refresh segments' }));
    await waitFor(() => expect(calls).toBe(2));
    // The server tidied the old preview away meanwhile: it errors
    fireEvent.error(video);
    expect(await screen.findByText('Could not load the video preview. Please try again.')).toBeInTheDocument();
    release();

    await waitFor(() => expect(video.getAttribute('src')).toContain('snap-2'));
    await waitFor(() =>
      expect(screen.queryByText('Could not load the video preview. Please try again.')).not.toBeInTheDocument(),
    );
  });
});
