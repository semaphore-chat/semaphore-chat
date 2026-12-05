import { describe, it, expect, vi } from 'vitest';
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
});
