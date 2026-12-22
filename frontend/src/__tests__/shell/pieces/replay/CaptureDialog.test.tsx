/**
 * The new design's capture dialog (on `useReplayCapture`): what it sends, what it refuses, how a busy server and a
 * failed capture read, what a DM call leaves out, and that a trim waits for its preview.
 */
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { screen, waitFor } from '@testing-library/react';
import { delay, http, HttpResponse } from 'msw';
import { server } from '../../../msw/server';
import CaptureDialog from '../../../../shell/lounge/pieces/replay/CaptureDialog';
import { resetClipJobs } from '../../../../data/replayClipJobs';
import { API, renderInKit } from './replaySetup';

vi.mock('../../../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});
vi.mock('../../../../utils/tokenService', async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  getAccessToken: () => 'access-token',
}));

let sent: unknown[];

beforeEach(() => {
  resetClipJobs();
  sent = [];
  server.use(
    http.post(`${API}/livekit/replay/capture-async`, async ({ request }) => {
      sent.push(await request.json());
      return HttpResponse.json({ jobId: 'job-1' }, { status: 202 });
    }),
  );
});

function open(props: { communityId?: string } = { communityId: 'c-1' }) {
  const onClose = vi.fn();
  const view = renderInKit(<CaptureDialog open communityId={props.communityId} onClose={onClose} />);
  return { ...view, onClose };
}

const capture = () => screen.getByRole('button', { name: 'Capture' });

describe('CaptureDialog', () => {
  it('saves the last five minutes to the library by default', async () => {
    const { user, onClose } = open();
    expect(screen.getByRole('radio', { name: '5 min' })).toBeChecked();
    await user.click(capture());
    await waitFor(() => expect(onClose).toHaveBeenCalled());
    expect(sent).toEqual([{ durationMinutes: 5, destination: 'library' }]);
    expect(await screen.findByText(/Making your clip/)).toBeInTheDocument();
  });

  it('sends the chosen length to the chosen text channel, and refuses without one', async () => {
    server.use(
      http.get(`${API}/channels/community/:id`, () =>
        HttpResponse.json([
          { id: 'ch-1', name: 'general', type: 'TEXT' },
          { id: 'vc-1', name: 'Lobby', type: 'VOICE' },
        ]),
      ),
    );
    const { user, onClose } = open();
    await user.click(screen.getByRole('radio', { name: '10 min' }));
    await user.click(screen.getByRole('radio', { name: 'Share to channel' }));
    await user.click(capture());
    expect(await screen.findByText('Please select a channel')).toBeInTheDocument();
    expect(sent).toEqual([]);

    await user.click(screen.getByRole('combobox', { name: 'Select Channel' }));
    expect(screen.queryByRole('option', { name: '#Lobby' })).not.toBeInTheDocument();
    await user.click(await screen.findByRole('option', { name: '#general' }));
    await user.click(capture());
    await waitFor(() => expect(onClose).toHaveBeenCalled());
    expect(sent).toEqual([{ durationMinutes: 10, destination: 'channel', targetChannelId: 'ch-1' }]);
  });

  it('offers no channel in a DM call', () => {
    open({ communityId: undefined });
    expect(screen.queryByRole('radio', { name: 'Share to channel' })).not.toBeInTheDocument();
    expect(screen.getByRole('radio', { name: 'Share to DM' })).toBeInTheDocument();
  });

  it("shows why a capture failed (nothing is being recorded) and stays open", async () => {
    server.use(
      http.post(`${API}/livekit/replay/capture-async`, () =>
        HttpResponse.json({ statusCode: 404, message: 'No active replay session' }, { status: 404 }),
      ),
    );
    const { user, onClose } = open();
    await user.click(capture());
    expect(await screen.findByText('No active replay session')).toBeInTheDocument();
    expect(onClose).not.toHaveBeenCalled();
    expect(capture()).toBeEnabled();
  });

  it('waits while the request is out: the button is busy and Cancel is off', async () => {
    server.use(
      http.post(`${API}/livekit/replay/capture-async`, async () => {
        await delay('infinite');
        return HttpResponse.json({});
      }),
    );
    const { user } = open();
    await user.click(capture());
    expect(await screen.findByRole('button', { name: /Capturing/ })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Cancel' })).toBeDisabled();
  });

  describe('a busy server', () => {
    afterEach(() => vi.useRealTimers());

    it('says so, waits and tries once more', async () => {
      vi.useFakeTimers({ shouldAdvanceTime: true });
      let tries = 0;
      server.use(
        http.post(`${API}/livekit/replay/capture-async`, () => {
          tries += 1;
          return tries === 1
            ? HttpResponse.json({ statusCode: 503, message: 'Replay is busy' }, { status: 503, headers: { 'Retry-After': '1' } })
            : HttpResponse.json({ jobId: 'job-2' }, { status: 202 });
        }),
      );
      const { user, onClose } = open();
      await user.click(capture());
      expect(await screen.findByText('Replay is busy, try again in a moment.')).toBeInTheDocument();
      await vi.advanceTimersByTimeAsync(1100);
      await waitFor(() => expect(onClose).toHaveBeenCalled());
      expect(tries).toBe(2);
    });
  });

  it('keeps Capture off until the trim has a preview', async () => {
    server.use(
      http.get(`${API}/livekit/replay/session-info`, async () => {
        await delay('infinite');
        return HttpResponse.json({});
      }),
    );
    const { user } = open();
    await user.click(screen.getByRole('button', { name: 'Custom Trim' }));
    expect(await screen.findByRole('status', { name: 'Loading replay preview' })).toBeInTheDocument();
    expect(capture()).toBeDisabled();
    // A preset turns the trim off again.
    await user.click(screen.getByRole('radio', { name: '2 min' }));
    expect(capture()).toBeEnabled();
  });
});
