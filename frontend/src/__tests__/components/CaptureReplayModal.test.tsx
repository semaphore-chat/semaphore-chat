import { describe, it, expect, vi, afterEach } from 'vitest';
import { screen, waitFor, act } from '@testing-library/react';
import { http, HttpResponse } from 'msw';
import { ServerEvents } from '@semaphore-chat/shared';
import { server } from '../msw/server';
import { renderWithProviders } from '../test-utils';
import { CaptureReplayModal } from '../../components/Voice/CaptureReplayModal';
import { SocketHubContext } from '../../socket-hub/SocketHubContext';
import { createEventBus } from '../../socket-hub/emitter';

vi.mock('../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});

const token = vi.hoisted(() => ({ value: 'access-token' as string | null }));
vi.mock('../../utils/tokenService', async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  getAccessToken: () => token.value,
}));

// The real trim preview needs hls.js; this one only reports a range, which is
// all the download needs.
vi.mock('../../components/Voice/TrimPreview', async () => {
  const React = await import('react');
  return {
    TrimPreview: ({ onRangeChange }: { onRangeChange: (start: number, end: number) => void }) => {
      React.useEffect(() => onRangeChange(10, 40), [onRangeChange]);
      return React.createElement('div', { 'data-testid': 'trim-preview' });
    },
  };
});

const BASE_URL = 'http://localhost:3000';

function mockApi(recording: 'composite' | 'passthrough' | undefined) {
  const calls: { path: string; body: unknown }[] = [];
  let served!: () => void;
  sessionInfoServed = new Promise<void>((resolve) => (served = resolve)).then(
    () => new Promise((r) => setTimeout(r, 0)),
  );
  server.use(
    http.get(`${BASE_URL}/api/livekit/replay/session-info`, () => {
      setTimeout(served, 0);
      return HttpResponse.json({
        hasActiveSession: true,
        totalDurationSeconds: 300,
        ...(recording && { recording }),
      });
    }),
    http.post(`${BASE_URL}/api/livekit/replay/capture`, async ({ request }) => {
      calls.push({ path: 'capture', body: await request.json() });
      return HttpResponse.json(
        {
          clipId: 'clip-1',
          fileId: 'file-1',
          durationSeconds: 300,
          requestedDurationSeconds: 300,
          sizeBytes: 1,
          downloadUrl: '/file/file-1',
        },
        { status: 201 },
      );
    }),
    http.post(`${BASE_URL}/api/livekit/replay/capture-async`, async ({ request }) => {
      calls.push({ path: 'capture-async', body: await request.json() });
      return HttpResponse.json({ jobId: 'job-1' }, { status: 202 });
    }),
  );
  return calls;
}

/** The modal reads how the buffer records from session-info before capturing. */
let sessionInfoServed: Promise<void> = Promise.resolve();
async function waitUntilModeKnown() {
  await act(() => sessionInfoServed);
}

function renderModal(onClose = vi.fn()) {
  const bus = createEventBus();
  const view = renderWithProviders(
    <SocketHubContext.Provider value={bus}>
      <CaptureReplayModal open onClose={onClose} />
    </SocketHubContext.Provider>,
  );
  return { ...view, bus, onClose };
}

describe('CaptureReplayModal', () => {
  it('captures synchronously for a composite buffer', async () => {
    const calls = mockApi(undefined);
    const { user, onClose } = renderModal();

    await user.click(screen.getByRole('button', { name: 'Capture' }));

    await waitFor(() => expect(onClose).toHaveBeenCalled());
    expect(calls).toEqual([
      { path: 'capture', body: { durationMinutes: 5, destination: 'library' } },
    ]);
    expect(await screen.findByText('Recording saved')).toBeInTheDocument();
  });

  it('queues the clip for a passthrough buffer and reports it when ready', async () => {
    const calls = mockApi('passthrough');
    const { user, bus, onClose } = renderModal();
    await waitUntilModeKnown();

    await user.click(screen.getByRole('button', { name: 'Capture' }));

    await waitFor(() => expect(onClose).toHaveBeenCalled());
    expect(calls).toEqual([
      { path: 'capture-async', body: { durationMinutes: 5, destination: 'library' } },
    ]);
    expect(await screen.findByText(/Making your clip/)).toBeInTheDocument();

    act(() => {
      // Someone else's job: ignored
      bus.emit(ServerEvents.REPLAY_CLIP_FAILED, { jobId: 'job-other', error: 'nope' });
      bus.emit(ServerEvents.REPLAY_CLIP_READY, {
        jobId: 'job-1',
        clipId: 'clip-1',
        fileId: 'file-1',
        durationSeconds: 300,
        requestedDurationSeconds: 300,
        sizeBytes: 1,
        downloadUrl: '/file/file-1',
        messageId: null,
      });
    });
    expect(await screen.findByText('Recording saved')).toBeInTheDocument();
    expect(screen.queryByText('nope')).not.toBeInTheDocument();
  });

  it('shows a failed passthrough clip', async () => {
    mockApi('passthrough');
    const { user, bus } = renderModal();
    await waitUntilModeKnown();
    await user.click(screen.getByRole('button', { name: 'Capture' }));
    await screen.findByText(/Making your clip/);

    act(() => {
      bus.emit(ServerEvents.REPLAY_CLIP_FAILED, {
        jobId: 'job-1',
        error: 'The clip could not be encoded. Please try again.',
      });
    });
    expect(await screen.findByText('The clip could not be encoded. Please try again.')).toBeInTheDocument();
  });

  describe('busy server and unsupported codec', () => {
    afterEach(() => {
      vi.restoreAllMocks();
    });

    it('shows the busy message on a 503 download, retries once after Retry-After, and names the file from its type', async () => {
      mockApi('passthrough');
      let requests = 0;
      server.use(
        http.get(`${BASE_URL}/api/livekit/replay/stream`, () => {
          requests += 1;
          if (requests === 1) {
            return HttpResponse.json(
              { statusCode: 503, message: 'Replay is busy, try again in a moment.', errorCode: 'UNAVAILABLE' },
              { status: 503, headers: { 'Retry-After': '1' } },
            );
          }
          return new HttpResponse(new Blob(['clip-bytes']), {
            headers: { 'Content-Type': 'video/webm' },
          });
        }),
      );
      Object.defineProperty(URL, 'createObjectURL', { configurable: true, value: vi.fn(() => 'blob:replay') });
      Object.defineProperty(URL, 'revokeObjectURL', { configurable: true, value: vi.fn() });
      const downloads: string[] = [];
      vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(function (this: HTMLAnchorElement) {
        downloads.push(this.download);
      });
      const { user, onClose } = renderModal();
      await waitUntilModeKnown();

      await user.click(screen.getByRole('radio', { name: /Download only/ }));
      await user.click(screen.getByRole('button', { name: 'Capture' }));

      expect(await screen.findByText('Replay is busy, try again in a moment.')).toBeInTheDocument();
      await waitFor(() => expect(onClose).toHaveBeenCalled(), { timeout: 3000 });
      expect(requests).toBe(2);
      expect(downloads).toHaveLength(1);
      expect(downloads[0]).toMatch(/^replay-\d+\.webm$/);
    });

    it('downloads the trim range when a custom trim is on', async () => {
      mockApi('passthrough');
      let streamQuery = '';
      server.use(
        http.get(`${BASE_URL}/api/livekit/replay/stream`, ({ request }) => {
          streamQuery = new URL(request.url).search;
          return new HttpResponse(new Blob(['clip-bytes']), {
            headers: { 'Content-Type': 'video/mp4' },
          });
        }),
      );
      Object.defineProperty(URL, 'createObjectURL', { configurable: true, value: vi.fn(() => 'blob:replay') });
      Object.defineProperty(URL, 'revokeObjectURL', { configurable: true, value: vi.fn() });
      vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => {});
      const { user, onClose } = renderModal();
      await waitUntilModeKnown();

      await user.click(screen.getByRole('button', { name: 'Custom Trim' }));
      expect(await screen.findByTestId('trim-preview')).toBeInTheDocument();
      await user.click(screen.getByRole('radio', { name: /Download only/ }));
      await user.click(screen.getByRole('button', { name: 'Capture' }));

      await waitFor(() => expect(onClose).toHaveBeenCalled());
      expect(streamQuery).toBe('?startSeconds=10&endSeconds=40');
    });

    it('shows the busy message when the retry is busy too', async () => {
      mockApi('passthrough');
      let requests = 0;
      server.use(
        http.get(`${BASE_URL}/api/livekit/replay/stream`, () => {
          requests += 1;
          return HttpResponse.json(
            { statusCode: 503, message: 'Replay is busy, try again in a moment.', errorCode: 'UNAVAILABLE' },
            { status: 503, headers: { 'Retry-After': '1' } },
          );
        }),
      );
      const { user, onClose } = renderModal();
      await waitUntilModeKnown();

      await user.click(screen.getByRole('radio', { name: /Download only/ }));
      await user.click(screen.getByRole('button', { name: 'Capture' }));

      await waitFor(() => expect(requests).toBe(2), { timeout: 3000 });
      await waitFor(() => expect(screen.getByRole('button', { name: 'Capture' })).toBeEnabled());
      expect(screen.getAllByText('Replay is busy, try again in a moment.').length).toBeGreaterThan(0);
      expect(onClose).not.toHaveBeenCalled();
    });

    it('retries a busy clip once after Retry-After', async () => {
      const calls = mockApi('passthrough');
      let attempts = 0;
      server.use(
        http.post(`${BASE_URL}/api/livekit/replay/capture-async`, async ({ request }) => {
          attempts += 1;
          if (attempts === 1) {
            return HttpResponse.json(
              { statusCode: 503, message: 'Replay is busy, try again in a moment.', errorCode: 'UNAVAILABLE' },
              { status: 503, headers: { 'Retry-After': '1' } },
            );
          }
          calls.push({ path: 'capture-async', body: await request.json() });
          return HttpResponse.json({ jobId: 'job-1' }, { status: 202 });
        }),
      );
      const { user, onClose } = renderModal();
      await waitUntilModeKnown();

      await user.click(screen.getByRole('button', { name: 'Capture' }));

      expect(await screen.findByText('Replay is busy, try again in a moment.')).toBeInTheDocument();
      await waitFor(() => expect(onClose).toHaveBeenCalled(), { timeout: 3000 });
      expect(attempts).toBe(2);
      expect(calls).toEqual([
        { path: 'capture-async', body: { durationMinutes: 5, destination: 'library' } },
      ]);
    });

    it('closing the dialog during the busy wait cancels the retry: no clip is made', async () => {
      mockApi('passthrough');
      let attempts = 0;
      server.use(
        http.post(`${BASE_URL}/api/livekit/replay/capture-async`, () => {
          attempts += 1;
          if (attempts === 1) {
            return HttpResponse.json(
              { statusCode: 503, message: 'Replay is busy, try again in a moment.', errorCode: 'UNAVAILABLE' },
              { status: 503, headers: { 'Retry-After': '1' } },
            );
          }
          return HttpResponse.json({ jobId: 'job-1' }, { status: 202 });
        }),
      );
      const { user, rerender, bus } = renderModal();
      await waitUntilModeKnown();

      await user.click(screen.getByRole('button', { name: 'Capture' }));
      expect(await screen.findByText('Replay is busy, try again in a moment.')).toBeInTheDocument();
      rerender(
        <SocketHubContext.Provider value={bus}>
          <CaptureReplayModal open={false} onClose={vi.fn()} />
        </SocketHubContext.Provider>,
      );

      await new Promise((r) => setTimeout(r, 1500)); // past Retry-After
      expect(attempts).toBe(1);
      expect(screen.queryByText(/Making your clip/)).not.toBeInTheDocument();
    });

    it('unmounting during a busy download wait downloads nothing', async () => {
      mockApi('passthrough');
      let requests = 0;
      server.use(
        http.get(`${BASE_URL}/api/livekit/replay/stream`, () => {
          requests += 1;
          if (requests === 1) {
            return HttpResponse.json(
              { statusCode: 503, message: 'Replay is busy, try again in a moment.' },
              { status: 503, headers: { 'Retry-After': '1' } },
            );
          }
          return new HttpResponse(new Blob(['clip-bytes']), { headers: { 'Content-Type': 'video/mp4' } });
        }),
      );
      const click = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => {});
      const { user, unmount } = renderModal();
      await waitUntilModeKnown();

      await user.click(screen.getByRole('radio', { name: /Download only/ }));
      await user.click(screen.getByRole('button', { name: 'Capture' }));
      expect(await screen.findByText('Replay is busy, try again in a moment.')).toBeInTheDocument();
      unmount();

      await new Promise((r) => setTimeout(r, 1500)); // past Retry-After
      expect(requests).toBe(1);
      expect(click).not.toHaveBeenCalled();
    });

    it('explains a share in a codec replay cannot use (422 REPLAY_UNSUPPORTED_CODEC)', async () => {
      mockApi('passthrough');
      server.use(
        http.post(`${BASE_URL}/api/livekit/replay/capture-async`, () =>
          HttpResponse.json(
            { statusCode: 422, message: 'The share is not H.264', errorCode: 'REPLAY_UNSUPPORTED_CODEC' },
            { status: 422 },
          ),
        ),
      );
      const { user, onClose } = renderModal();
      await waitUntilModeKnown();

      await user.click(screen.getByRole('button', { name: 'Capture' }));

      expect(
        await screen.findByText('Replay needs an H.264 screen share. Update the app, or use a browser that can send H.264.'),
      ).toBeInTheDocument();
      expect(onClose).not.toHaveBeenCalled();
    });

    it('explains an unsupported codec on a download too', async () => {
      mockApi('passthrough');
      server.use(
        http.get(`${BASE_URL}/api/livekit/replay/stream`, () =>
          HttpResponse.json(
            { statusCode: 422, message: 'The share is not H.264', errorCode: 'REPLAY_UNSUPPORTED_CODEC' },
            { status: 422 },
          ),
        ),
      );
      const { user } = renderModal();
      await waitUntilModeKnown();

      await user.click(screen.getByRole('radio', { name: /Download only/ }));
      await user.click(screen.getByRole('button', { name: 'Capture' }));

      expect(
        await screen.findByText('Replay needs an H.264 screen share. Update the app, or use a browser that can send H.264.'),
      ).toBeInTheDocument();
    });
  });
});
