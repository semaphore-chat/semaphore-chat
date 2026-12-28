/**
 * The shell's capture dialog (on `useReplayCapture`): what it sends, what it refuses, how a busy server and a
 * failed capture read, what a DM call leaves out, and that a trim waits for its preview.
 */
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { act, fireEvent, screen, waitFor } from '@testing-library/react';
import { ServerEvents } from '@semaphore-chat/shared';
import { delay, http, HttpResponse } from 'msw';
import { server } from '../../../msw/server';
import CaptureDialog from '../../../../shell/lounge/pieces/replay/CaptureDialog';
import { CLIPS_NOT_ENCRYPTED } from '../../../../data/chat/dmSend';
import { resetClipJobs, useReplayClipJobs } from '../../../../data/replayClipJobs';
import { handleReconnect } from '../../../../socket-hub/handlers/reconnectHandlers';
import { API, renderInKit, setHandle } from './replaySetup';
import { tokens } from '../../../../theme/generated/tokens';

const chats = vi.hoisted(() => ({ encrypted: [] as string[] }));
vi.mock('../../../../data/chat/useEncryptedChats', () => ({
  useEncryptedChats: () => (id: string) => chats.encrypted.includes(id),
}));
const layout = vi.hoisted(() => ({ range: 'wide' as 'phone' | 'wide' }));
vi.mock('../../../../kit', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../../../../kit')>()),
  useWidthRange: () => layout.range,
}));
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
/** "Replay, Dec 25, 8:06 PM" */
const DEFAULT_NAME = expect.stringMatching(/^Replay, [A-Z][a-z]{2} \d{1,2}, \d{1,2}:\d{2} [AP]M$/);

beforeEach(() => {
  chats.encrypted = [];
  resetClipJobs();
  layout.range = 'wide';
  sent = [];
  server.use(
    // The dialog's "Recording. m:ss buffered." line
    http.get(`${API}/livekit/replay/session-info`, () => HttpResponse.json({ hasActiveSession: true })),
    // Read when a clip is queued, to know it by if its event is lost
    http.get(`${API}/livekit/clips`, () => HttpResponse.json([])),
    http.post(`${API}/livekit/replay/capture-async`, async ({ request }) => {
      sent.push(await request.json());
      return HttpResponse.json({ jobId: 'job-1' }, { status: 202 });
    }),
  );
});

function ShellJobs() {
  useReplayClipJobs();
  return null;
}

function open(props: { communityId?: string } = { communityId: 'c-1' }) {
  const onClose = vi.fn();
  const view = renderInKit(
    <>
      <ShellJobs />
      <CaptureDialog open communityId={props.communityId} onClose={onClose} />
    </>,
  );
  return { ...view, onClose };
}

const capture = () => screen.getByRole('button', { name: 'Capture' });

describe('CaptureDialog', () => {
  it('saves the last five minutes to the library by default', async () => {
    const { user, onClose } = open();
    expect(screen.getByRole('radio', { name: '5 min' })).toBeChecked();
    await user.click(capture());
    await screen.findByText(/Making your clip/);
    expect(sent).toEqual([{ durationMinutes: 5, destination: 'library', name: DEFAULT_NAME }]);
    expect(onClose).not.toHaveBeenCalled();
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
    const { user } = open();
    await user.click(screen.getByRole('radio', { name: '10 min' }));
    await user.click(screen.getByRole('radio', { name: 'Share to channel' }));
    await user.click(capture());
    expect(await screen.findByText('Please select a channel')).toBeInTheDocument();
    expect(sent).toEqual([]);

    await user.click(screen.getByRole('combobox', { name: 'Select Channel' }));
    expect(screen.queryByRole('option', { name: '#Lobby' })).not.toBeInTheDocument();
    await user.click(await screen.findByRole('option', { name: '#general' }));
    await user.click(capture());
    await screen.findByText(/Making your clip/);
    expect(sent).toEqual([{ durationMinutes: 10, destination: 'channel', targetChannelId: 'ch-1', name: DEFAULT_NAME }]);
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
      const { user } = open();
      await user.click(capture());
      expect(await screen.findByText('Replay is busy, try again in a moment.')).toBeInTheDocument();
      await vi.advanceTimersByTimeAsync(1100);
      await screen.findByText(/Making your clip/);
      expect(tries).toBe(2);
    });
  });

  it('keeps Capture off until the trim has a preview', async () => {
    server.use(
      http.get(`${API}/livekit/replay/session-info`, async () => {
        await delay('infinite');
        return HttpResponse.json({});
      }),
      http.post(`${API}/livekit/replay/preview/snapshot`, async () => {
        await delay('infinite');
        return new HttpResponse(null);
      }),
    );
    const { user } = open();
    await user.click(screen.getByRole('button', { name: 'Custom Trim' }));
    expect(await screen.findByTestId('media-loading')).toHaveTextContent('Loading preview');
    expect(capture()).toBeDisabled();
    // A preset turns the trim off again.
    await user.click(screen.getByRole('radio', { name: '2 min' }));
    expect(capture()).toBeEnabled();
  });

  describe('a custom trim of a recording with a fraction of a second', () => {
    function serveBuffer(durationSeconds: number) {
      const snapshots = { taken: 0 };
      server.use(
        http.get(`${API}/livekit/replay/session-info`, () => HttpResponse.json({ hasActiveSession: true })),
        http.post(`${API}/livekit/replay/preview/snapshot`, () => {
          snapshots.taken += 1;
          return HttpResponse.json({ snapshotId: 'snap-1', durationSeconds, bufferStartTime: new Date(0).toISOString() });
        }),
      );
      return snapshots;
    }

    // The server takes whole seconds only, and none past the end of the recording.
    it.each([183.42, 183.6])('sends whole seconds for a buffer of %s s', async (length) => {
      serveBuffer(length);
      const { user } = open();
      await user.click(screen.getByRole('button', { name: 'Custom Trim' }));
      await screen.findByRole('slider', { name: 'Trim end time' });
      await user.click(capture());
      await screen.findByText(/Making your clip/);
      expect(sent).toEqual([{ startSeconds: 123, endSeconds: 183, destination: 'library', snapshotId: 'snap-1', name: DEFAULT_NAME }]);
    });

    it('sends the moved range, End dragged all the way right', async () => {
      serveBuffer(183.6);
      const { user } = open();
      await user.click(screen.getByRole('button', { name: 'Custom Trim' }));
      setHandle(await screen.findByRole('slider', { name: 'Trim start time' }), 10);
      setHandle(screen.getByRole('slider', { name: 'Trim end time' }), 100);
      setHandle(screen.getByRole('slider', { name: 'Trim end time' }), 184);
      await user.click(capture());
      await screen.findByText(/Making your clip/);
      expect(sent).toEqual([{ startSeconds: 10, endSeconds: 183, destination: 'library', snapshotId: 'snap-1', name: DEFAULT_NAME }]);
    });

    it('saves through the share sheet in an app on the Home Screen, fetching once for two taps', async () => {
      const share = vi.fn().mockRejectedValueOnce(Object.assign(new Error('no tap'), { name: 'NotAllowedError' })).mockResolvedValue(undefined);
      Object.defineProperty(navigator, 'standalone', { configurable: true, value: true });
      Object.defineProperty(navigator, 'canShare', { configurable: true, value: () => true });
      Object.defineProperty(navigator, 'share', { configurable: true, value: share });
      const link = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => undefined);
      let asked = 0;
      server.use(
        http.get(`${API}/livekit/replay/stream`, () => {
          asked += 1;
          return new HttpResponse('video', { headers: { 'Content-Type': 'video/mp4' } });
        }),
      );
      try {
        const { user, onClose } = open();
        await user.click(screen.getByRole('radio', { name: 'Download only' }));
        await user.click(capture());
        expect(await screen.findByText(/Press Download again/)).toBeInTheDocument();
        expect(onClose).not.toHaveBeenCalled();
        await user.click(capture());
        await waitFor(() => expect(onClose).toHaveBeenCalled());
        expect(asked).toBe(1);
        expect(share.mock.calls[1][0].files[0].name).toMatch(/^replay-\d+\.mp4$/);
        expect(link).not.toHaveBeenCalled();
      } finally {
        for (const name of ['standalone', 'canShare', 'share']) Reflect.deleteProperty(navigator, name);
        link.mockRestore();
      }
    });

    it('downloads with whole seconds', async () => {
      serveBuffer(183.42);
      const asked: string[] = [];
      server.use(
        http.get(`${API}/livekit/replay/stream`, ({ request }) => {
          asked.push(new URL(request.url).search);
          return HttpResponse.json({ message: 'stop here' }, { status: 400 });
        }),
      );
      const { user } = open();
      await user.click(screen.getByRole('button', { name: 'Custom Trim' }));
      await screen.findByRole('slider', { name: 'Trim end time' });
      await user.click(screen.getByRole('radio', { name: 'Download only' }));
      await user.click(capture());
      await waitFor(() => expect(asked).toEqual(['?startSeconds=123&endSeconds=183&snapshotId=snap-1']));
    });

    it('under a second of recording is still warming up: nothing to capture yet', async () => {
      const snapshots = serveBuffer(0.6);
      const { user } = open();
      await user.click(screen.getByRole('button', { name: 'Custom Trim' }));
      expect(await screen.findByText(/Getting your replay ready/)).toBeInTheDocument();
      expect(snapshots.taken).toBeGreaterThan(0);
      expect(capture()).toBeDisabled();
    });

    it('keeps the trim when the window crosses the phone width', async () => {
      const snapshots = serveBuffer(120);
      const { user } = open();
      await user.click(screen.getByRole('button', { name: 'Custom Trim' }));
      setHandle(await screen.findByRole('slider', { name: 'Trim start time' }), 10);
      layout.range = 'phone';
      // Any state change renders the dialog again.
      await user.click(screen.getByRole('radio', { name: 'Download only' }));
      expect(screen.getByRole('slider', { name: 'Trim start time' })).toHaveAttribute('aria-valuenow', '10');
      expect(snapshots.taken).toBe(1);
    });
  });

  describe('a clip that was queued', () => {
    const failed = { jobId: 'job-1', error: 'The clip could not be made. Please try again.' };
    const saved = (name: string) => ({ id: 'clip-7', name, capturedAt: new Date(0).toISOString() });

    it('that fails comes back to the same trim, on the same preview', async () => {
      let taken = 0;
      server.use(
        http.get(`${API}/livekit/replay/session-info`, () => HttpResponse.json({ hasActiveSession: true })),
        http.post(`${API}/livekit/replay/preview/snapshot`, () => {
          taken += 1;
          return HttpResponse.json({ snapshotId: 'snap-1', durationSeconds: 200, bufferStartTime: new Date(0).toISOString() });
        }),
      );
      const pause = vi.spyOn(HTMLMediaElement.prototype, 'pause').mockImplementation(() => {});
      const { user, bus } = open();
      await user.click(screen.getByRole('button', { name: 'Custom Trim' }));
      setHandle(await screen.findByRole('slider', { name: 'Trim start time' }), 10);
      setHandle(screen.getByRole('slider', { name: 'Trim end time' }), 40);
      pause.mockClear();
      await user.click(capture());
      await screen.findByText(/Making your clip/);
      // Out of sight, and not playing on
      expect(screen.queryByRole('slider', { name: 'Trim start time' })).not.toBeInTheDocument();
      expect(pause).toHaveBeenCalled();

      act(() => bus.emit(ServerEvents.REPLAY_CLIP_FAILED, failed));
      expect(await screen.findByRole('slider', { name: 'Trim start time' })).toHaveAttribute('aria-valuenow', '10');
      expect(screen.getByRole('slider', { name: 'Trim end time' })).toHaveAttribute('aria-valuenow', '40');
      expect(taken).toBe(1);
      pause.mockRestore();
    });

    it('that was saved but not posted shows the saved clip and why', async () => {
      const { user, bus } = open();
      await user.click(capture());
      await screen.findByText(/Making your clip/);
      const error = 'Your clip was saved to your library but not posted: Slow mode is on.';
      act(() => bus.emit(ServerEvents.REPLAY_CLIP_FAILED, { jobId: 'job-1', clipId: 'clip-9', error }));
      expect(await screen.findByText('Recording saved')).toBeInTheDocument();
      expect(screen.getAllByText(error).length).toBeGreaterThan(0);
      expect(screen.getByRole('switch', { name: 'Visible on profile' })).toBeInTheDocument();
      expect(screen.queryByRole('button', { name: 'Capture' })).not.toBeInTheDocument();
    });

    it('whose end was lost with the socket is found in the library after the reconnect', async () => {
      let clips: unknown[] = [];
      server.use(http.get(`${API}/livekit/clips`, () => HttpResponse.json(clips)));
      const { user, queryClient } = open();
      await user.type(screen.getByRole('textbox', { name: 'Clip name' }), 'Last corner');
      await user.click(capture());
      await screen.findByText(/Making your clip/);
      clips = [saved('Last corner')];
      act(() => handleReconnect(queryClient));
      expect(await screen.findByText('Recording saved')).toBeInTheDocument();
    });

    it('that is not in the library after a reconnect stops saying it is being made', async () => {
      server.use(http.get(`${API}/livekit/clips`, () => HttpResponse.json([saved('another one')])));
      const { user, queryClient, bus } = open();
      await user.click(capture());
      await screen.findByText(/Making your clip/);
      act(() => handleReconnect(queryClient));
      expect(await screen.findByText(/The connection dropped/)).toBeInTheDocument();
      expect(screen.queryByText(/Making your clip/)).not.toBeInTheDocument();
      // Still heard if it comes after all
      act(() => bus.emit(ServerEvents.REPLAY_CLIP_READY, { jobId: 'job-1', clipId: 'clip-9' } as never));
      expect(await screen.findByText('Recording saved')).toBeInTheDocument();
    });
  });

  describe('the saved clip', () => {
    const ready = { jobId: 'job-1', clipId: 'clip-9', fileId: 'f', durationSeconds: 60, requestedDurationSeconds: 60, sizeBytes: 1, downloadUrl: '/file/f', messageId: null };

    it('sends the typed name and then offers to show the clip on the profile', async () => {
      const updates: unknown[] = [];
      server.use(
        http.put(`${API}/livekit/clips/clip-9`, async ({ request }) => {
          updates.push(await request.json());
          return HttpResponse.json({});
        }),
      );
      const { user, onClose, bus } = open();
      await user.type(screen.getByRole('textbox', { name: 'Clip name' }), '  Last corner ');
      await user.click(capture());
      await screen.findByText(/Making your clip/);
      expect(sent).toEqual([{ durationMinutes: 5, destination: 'library', name: 'Last corner' }]);

      act(() => bus.emit(ServerEvents.REPLAY_CLIP_READY, ready));
      expect(await screen.findByText('Recording saved')).toBeInTheDocument();
      const visible = screen.getByRole('switch', { name: 'Visible on profile' });
      expect(visible).not.toBeChecked();
      await user.click(visible);
      await waitFor(() => expect(updates).toEqual([{ isPublic: true }]));
      expect(visible).toBeChecked();
      await user.click(screen.getByRole('button', { name: 'Done' }));
      expect(onClose).toHaveBeenCalled();
    });

    it('asks for no name when only downloading', async () => {
      const { user } = open();
      await user.click(screen.getByRole('radio', { name: 'Download only' }));
      expect(screen.queryByRole('textbox', { name: 'Clip name' })).not.toBeInTheDocument();
    });
  });

  it('says how much is buffered while recording', async () => {
    server.use(
      http.get(`${API}/livekit/replay/session-info`, () =>
        HttpResponse.json({ hasActiveSession: true, totalDurationSeconds: 252 }),
      ),
    );
    open();
    expect(await screen.findByText('Recording. 4:12 buffered.')).toBeInTheDocument();
  });

  it('captures the range dragged on the timeline', async () => {
    server.use(
      http.get(`${API}/livekit/replay/session-info`, () => HttpResponse.json({ hasActiveSession: true })),
      http.post(`${API}/livekit/replay/preview/snapshot`, () =>
        HttpResponse.json({ snapshotId: 'snap-1', durationSeconds: 200, bufferStartTime: new Date(0).toISOString() }),
      ),
    );
    const { user } = open();
    await user.click(screen.getByRole('button', { name: 'Custom Trim' }));
    await screen.findByRole('slider', { name: 'Trim start time' });
    vi.spyOn(screen.getByTestId('trim-track'), 'getBoundingClientRect').mockReturnValue(new DOMRect(0, 0, 200, 80));
    const area = screen.getByTestId('trim-press-area');
    const at = (clientX: number) => ({ clientX, pointerId: 1, button: 0, pointerType: 'mouse' });
    // The start handle is at 140 s, the end at 200 s
    fireEvent.pointerDown(area, at(140));
    fireEvent.pointerMove(area, at(30));
    fireEvent.pointerUp(area, at(30));
    fireEvent.pointerDown(area, at(200));
    fireEvent.pointerMove(area, at(75));
    fireEvent.pointerUp(area, at(75));
    await user.click(capture());
    await screen.findByText(/Making your clip/);
    expect(sent).toEqual([{ startSeconds: 30, endSeconds: 75, destination: 'library', snapshotId: 'snap-1', name: DEFAULT_NAME }]);
  });

  it('previews a preset in the trim, from that far before the end', async () => {
    server.use(
      http.get(`${API}/livekit/replay/session-info`, () => HttpResponse.json({ hasActiveSession: true })),
      http.post(`${API}/livekit/replay/preview/snapshot`, () =>
        HttpResponse.json({ snapshotId: 'snap-1', durationSeconds: 252, bufferStartTime: new Date(0).toISOString() }),
      ),
    );
    const { user } = open();
    await user.click(screen.getByRole('radio', { name: '2 min' }));
    await user.click(screen.getByRole('button', { name: 'Preview last 2 min' }));
    expect(await screen.findByRole('slider', { name: 'Trim start time' })).toHaveAttribute('aria-valuenow', '132');
    expect(screen.getByRole('slider', { name: 'Trim end time' })).toHaveAttribute('aria-valuenow', '252');
  });

  describe('once the recording has ended', () => {
    it('turns Capture off', async () => {
      server.use(http.get(`${API}/livekit/replay/session-info`, () => HttpResponse.json({ hasActiveSession: false })));
      open();
      await waitFor(() => expect(capture()).toBeDisabled());
    });
  });

  it('counts the buffer line up between the server answers', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    server.use(
      http.get(`${API}/livekit/replay/session-info`, () =>
        HttpResponse.json({ hasActiveSession: true, totalDurationSeconds: 252 }),
      ),
    );
    open();
    expect(await screen.findByText('Recording. 4:12 buffered.')).toBeInTheDocument();
    await act(() => vi.advanceTimersByTimeAsync(5_000));
    expect(screen.getByText('Recording. 4:17 buffered.')).toBeInTheDocument();
    vi.useRealTimers();
  });

  describe('turning Custom Trim off and on', () => {
    let taken: number;
    beforeEach(() => {
      taken = 0;
      server.use(
        http.get(`${API}/livekit/replay/session-info`, () => HttpResponse.json({ hasActiveSession: true })),
        http.post(`${API}/livekit/replay/preview/snapshot`, () => {
          taken += 1;
          return HttpResponse.json({ snapshotId: `snap-${taken}`, durationSeconds: 200, bufferStartTime: new Date(0).toISOString() });
        }),
      );
    });
    const toggle = () => screen.getByRole('button', { name: /Custom Trim/ });

    it('keeps the range and its snapshot', async () => {
      const { user } = open();
      await user.click(toggle());
      setHandle(await screen.findByRole('slider', { name: 'Trim start time' }), 150);
      await user.click(toggle());
      expect(screen.queryByRole('slider', { name: 'Trim start time' })).not.toBeInTheDocument();
      await user.click(toggle());
      expect(screen.getByRole('slider', { name: 'Trim start time' })).toHaveAttribute('aria-valuenow', '150');
      expect(taken).toBe(1);
      await user.click(capture());
      await screen.findByText(/Making your clip/);
      expect(sent).toEqual([{ startSeconds: 150, endSeconds: 200, destination: 'library', snapshotId: 'snap-1', name: DEFAULT_NAME }]);
    });

    it('starts a new trim for a previewed preset', async () => {
      const { user } = open();
      await user.click(toggle());
      setHandle(await screen.findByRole('slider', { name: 'Trim start time' }), 150);
      await user.click(toggle());
      await user.click(screen.getByRole('radio', { name: '2 min' }));
      await user.click(screen.getByRole('button', { name: 'Preview last 2 min' }));
      await waitFor(() => expect(screen.getByRole('slider', { name: 'Trim start time' })).toHaveAttribute('aria-valuenow', '80'));
      expect(taken).toBe(2);
    });
  });

  it('widens for Custom Trim and goes back', async () => {
    server.use(
      http.post(`${API}/livekit/replay/preview/snapshot`, async () => {
        await delay('infinite');
        return new HttpResponse(null);
      }),
    );
    const { user } = open();
    const dialog = () => screen.getByRole('dialog');
    expect(getComputedStyle(dialog()).maxWidth).toBe(`${tokens.layout.dialogMd}px`);
    await user.click(screen.getByRole('button', { name: /Custom Trim/ }));
    expect(getComputedStyle(dialog()).maxWidth).toBe(`${tokens.layout.dialogLg}px`);
    await user.click(screen.getByRole('button', { name: /Custom Trim/ }));
    expect(getComputedStyle(dialog()).maxWidth).toBe(`${tokens.layout.dialogMd}px`);
  });
});

describe('CaptureDialog and encrypted chats', () => {
  const members = (name: string) => [{ user: { id: name, username: name } }];

  it('cannot pick an encrypted conversation, and says why', async () => {
    chats.encrypted = ['dm-1'];
    server.use(
      http.get(`${API}/direct-messages`, () =>
        HttpResponse.json([
          { id: 'dm-1', members: members('anna') },
          { id: 'dm-2', members: members('ben') },
        ]),
      ),
    );
    const { user } = open({});
    await user.click(screen.getByRole('radio', { name: 'Share to DM' }));
    expect(await screen.findByText(CLIPS_NOT_ENCRYPTED)).toBeInTheDocument();
    await user.click(screen.getByRole('combobox', { name: 'Select DM' }));
    expect(await screen.findByRole('option', { name: 'anna' })).toHaveAttribute('aria-disabled', 'true');
    expect(screen.getByRole('option', { name: 'ben' })).not.toHaveAttribute('aria-disabled', 'true');
  });
});
