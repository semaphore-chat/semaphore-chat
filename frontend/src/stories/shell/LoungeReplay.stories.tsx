/**
 * The replay features: the capture dialog (in a call) with each destination and state, its custom trim,
 * and the clip library (your own, and another person's public clips, which is read only).
 */
import { useState, type JSX } from 'react';
import { delay, http, HttpResponse, type HttpHandler } from 'msw';
import { Button, Icon, Stack } from '../../kit';
import CaptureDialog, { CaptureResult } from '../../shell/lounge/pieces/replay/CaptureDialog';
import { ClipLibrary } from '../../shell/lounge/pieces/replay/ClipLibrary';
import { CaptureUnavailable, ClipsUnavailable } from '../../shell/lounge/pieces/replay/unavailable';
import { ReplayTrimView } from '../../shell/lounge/pieces/replay/ReplayTrim';
import {
  PREVIEW_EXPIRED_MESSAGE,
  PREVIEW_FAILED_MESSAGE,
  PREVIEW_TOOK_TOO_LONG_MESSAGE,
  PREVIEW_TOO_MANY_MESSAGE,
} from '../../data/replayTrim';
import { AdaptiveDialog } from '../../shell/lounge/pieces/channelAdmin/AdaptiveDialog';
import type { ModeName } from '../../theme/derive/derivePalette';
import { defineComponent } from '../fixtures/componentStory';
import { useDriver, wait } from '../fixtures/edge/chat';
import { KitStage } from '../fixtures/kitStory';
import { bigCommunityScenario } from '../fixtures/scenarios';

const noop = () => undefined;
const COMMUNITY = bigCommunityScenario.communities[0]!.id;

const clip = (i: number, filename = `replay-${i}.mp4`, isPublic = i % 2 === 0) => ({
  id: `clip-${i}`,
  fileId: `file-${i}`,
  channelId: null,
  durationSeconds: 30 * i,
  isPublic,
  capturedAt: `2026-03-${String((i % 28) + 1).padStart(2, '0')}T15:30:00Z`,
  downloadUrl: `/file/file-${i}`,
  sizeBytes: 12_000_000 * i,
  filename: `${filename}`,
  // A clip from before names, or from an older app, has none
  name: filename.startsWith('replay-') ? null : filename,
  hasThumbnail: i % 3 !== 0,
  hasVoices: false,
});

/** The first has a picture, the second none. */
const TWO = [clip(2, 'boss-fight'), clip(3, 'the-joke', false)];
const MANY = Array.from({ length: 11 }, (_, i) => clip(i + 1));
const LONG = [
  clip(4, '2026-03-05 Friday game night, that one ridiculous comeback in the final round, take two'),
  clip(1, 'a'.repeat(100)),
];

const PICTURE =
  '<svg xmlns="http://www.w3.org/2000/svg" width="320" height="180"><rect width="320" height="180" fill="#456"/><circle cx="230" cy="60" r="30" fill="#e9b44c"/><path d="M0 180L110 70L220 180Z" fill="#234"/></svg>';

const clips = (list: unknown[]): HttpHandler[] => [
  http.get('/api/file/:id/thumbnail', () => new HttpResponse(PICTURE, { headers: { 'Content-Type': 'image/svg+xml' } })),
  http.get('/api/livekit/clips', () => HttpResponse.json(list)),
  http.get('/api/livekit/clips/user/:userId', () => HttpResponse.json(list)),
];
const pendingClips = [
  http.get('/api/livekit/clips', async () => {
    await delay('infinite');
    return HttpResponse.json([]);
  }),
];
const failedClips = [http.get('/api/livekit/clips', () => HttpResponse.json({ message: 'no' }, { status: 500 }))];

const captureRoutes = (answer: 'ok' | 'pending' | 'failed' | 'busy'): HttpHandler[] => [
  http.post('/api/livekit/replay/capture-async', async () => {
    if (answer === 'pending') await delay('infinite');
    if (answer === 'failed') return HttpResponse.json({ statusCode: 404, message: 'No active replay session' }, { status: 404 });
    if (answer === 'busy')
      return HttpResponse.json({ statusCode: 503, message: 'Replay is busy' }, { status: 503, headers: { 'Retry-After': '60' } });
    return HttpResponse.json({ jobId: 'job-1' }, { status: 202 });
  }),
  http.get('/api/channels/community/:id', () =>
    HttpResponse.json([
      { id: 'ch-1', name: 'general', type: 'TEXT' },
      { id: 'ch-2', name: 'clips-and-highlights-from-friday-nights', type: 'TEXT' },
    ]),
  ),
  http.get('/api/direct-messages', () =>
    HttpResponse.json([{ id: 'dm-1', members: [{ user: { username: 'aiko' } }, { user: { username: 'dropbear' } }] }]),
  ),
  http.post('/api/livekit/clips/:id/share', () => HttpResponse.json({ messageId: 'm' })),
  http.get('/api/community/mine', () => HttpResponse.json([{ id: COMMUNITY, name: 'Squad' }])),
];

/** Clicks each in turn, by role and name (a radio is named by its label), waiting for it to show. */
function Press({ names }: { names: string[] }): null {
  useDriver([
    ...names.flatMap((name) => [
      () => {
        const named = (element: Element) => {
          const id = element.getAttribute('aria-labelledby');
          return (element.getAttribute('aria-label') ?? (id ? document.getElementById(id)?.textContent : element.textContent)) === name;
        };
        const target = Array.from(document.querySelectorAll<HTMLElement>('button, input[type="radio"]')).find(named);
        target?.click();
        return target !== undefined;
      },
      wait(400),
    ]),
  ]);
  return null;
}

const dialogStory = ({
  mode = 'dark',
  answer = 'ok',
  press = [],
  community = true,
  extra = [],
}: {
  mode?: ModeName;
  answer?: 'ok' | 'pending' | 'failed' | 'busy';
  press?: string[];
  community?: boolean;
  extra?: HttpHandler[];
} = {}) =>
  defineComponent(
    bigCommunityScenario,
    () => (
      <KitStage mode={mode}>
        <CaptureDialog open communityId={community ? COMMUNITY : undefined} onClose={noop} />
        <Press names={press} />
      </KitStage>
    ),
    { maxWidth: false, extraHandlers: [...extra, ...captureRoutes(answer)] },
  );

const libraryStory = (handlers: HttpHandler[], { own = true, mode = 'dark' as ModeName, press = [] as string[] } = {}) =>
  defineComponent(
    bigCommunityScenario,
    () => (
      <KitStage mode={mode}>
        <div style={{ width: '100%' }}>
          <ClipLibrary userId={bigCommunityScenario.me.id} own={own} />
        </div>
        <Press names={press} />
      </KitStage>
    ),
    { maxWidth: false, extraHandlers: [...handlers, ...captureRoutes('ok')] },
  );

const WHITE =
  'data:image/svg+xml;utf8,<svg xmlns="http://www.w3.org/2000/svg" width="16" height="9"><rect width="16" height="9" fill="white"/></svg>';
const showWhite = (video: HTMLVideoElement | null) => {
  if (video) video.poster = WHITE;
};

/** A fake trim state: a story cannot play a snapshot, so the video box stays blank. */
function TrimDialog({
  mode = 'dark',
  error = null,
  isLoading = false,
  isBuffering = false,
  maxDuration = 120,
  isSlow = false,
  white = false,
  initial = { start: 60, end: 120 },
}: {
  mode?: ModeName;
  error?: string | null;
  isLoading?: boolean;
  isBuffering?: boolean;
  /** 0: no snapshot yet */
  maxDuration?: number;
  isSlow?: boolean;
  /** A white picture in the video box, as of a white screen share */
  white?: boolean;
  initial?: { start: number; end: number };
}): JSX.Element {
  const [loop, setLoop] = useState(false);
  const [range, setRange] = useState(initial);
  return (
    <KitStage mode={mode}>
      <AdaptiveDialog
        open
        onClose={noop}
        title="Capture Replay"
        size="lg"
        actions={
          <>
            <Button variant="ghost" onClick={noop}>
              Cancel
            </Button>
            <Button variant="primary" startIcon={<Icon name="Video" size="sm" />} onClick={noop}>
              Capture
            </Button>
          </>
        }
      >
        <Stack gap="md">
          <ReplayTrimView
            trim={{
              videoRef: white ? showWhite : noop,
              sessionLoading: false,
              hasActiveSession: true,
              isLoading,
              isBuffering,
              isSlow,
              nothingRecorded: false,
              error,
              isPlaying: false,
              currentTime: range.start + 10,
              loopEnabled: loop,
              setLoopEnabled: setLoop,
              startTime: range.start,
              endTime: range.end,
              maxDuration,
              setStart: (start) => setRange((r) => ({ ...r, start: Math.min(start, r.end - 1) })),
              setEnd: (end) => setRange((r) => ({ ...r, end: Math.max(end, r.start + 1) })),
              seek: noop,
              playSelection: noop,
              togglePlay: noop,
              pause: noop,
              jumpToStart: noop,
              jumpToEnd: noop,
              retry: noop,
              refresh: noop,
              resnapshot: noop,
            }}
          />
        </Stack>
      </AdaptiveDialog>
    </KitStage>
  );
}

export default { title: 'Shell/LoungeReplay' };

export const Capture = dialogStory();
export const CaptureLight = dialogStory({ mode: 'light' });
/** A DM call: no channel to post in. */
export const CaptureInDm = dialogStory({ community: false });
export const CaptureToChannel = dialogStory({ press: ['Share to channel'] });
export const CaptureChannelMissing = dialogStory({ press: ['Share to channel', 'Capture'] });
export const CaptureToDm = dialogStory({ press: ['Share to DM'] });
export const CaptureDownload = dialogStory({ press: ['Download only'] });
export const Capturing = dialogStory({ answer: 'pending', press: ['Capture'] });
/** The clip is made: its name and the profile switch. */
const resultStory = (name: string, clipId?: string, mode: ModeName = 'dark', end: { error?: string; lost?: boolean } = {}) =>
  defineComponent(
    bigCommunityScenario,
    () => (
      <KitStage mode={mode}>
        <AdaptiveDialog
          open
          onClose={noop}
          title="Capture Replay"
          size="md"
          actions={
            <Button variant="primary" onClick={noop}>
              {clipId === undefined ? 'Close' : 'Done'}
            </Button>
          }
        >
          <CaptureResult name={name} clipId={clipId} {...end} />
        </AdaptiveDialog>
      </KitStage>
    ),
    { maxWidth: false },
  );
export const CaptureMaking = resultStory('Replay, Mar 5, 3:30 PM');
export const CaptureSaved = resultStory('Replay, Mar 5, 3:30 PM', 'clip-1');
export const CaptureSavedLongName = resultStory('a'.repeat(100), 'clip-1', 'light');
/** Saved, but the channel refused the post. */
export const CaptureSavedNotPosted = resultStory('Replay, Mar 5, 3:30 PM', 'clip-1', 'dark', {
  error: 'Your clip was saved to your library but not posted: Slow mode is on in that channel.',
});
/** The connection dropped and the clip isn't in the library. */
export const CaptureConnectionLost = resultStory('Replay, Mar 5, 3:30 PM', undefined, 'dark', { lost: true });
/** The server has nothing recorded: its message, and the dialog stays. */
export const CaptureFailed = dialogStory({ answer: 'failed', press: ['Capture'] });
export const CaptureServerBusy = dialogStory({ answer: 'busy', press: ['Capture'] });
export const TrimNotRecording = dialogStory({
  press: ['Custom Trim'],
  extra: [http.get('/api/livekit/replay/session-info', () => HttpResponse.json({ hasActiveSession: false }))],
});
export const TrimWarmingUp = dialogStory({
  press: ['Custom Trim'],
  extra: [
    http.get('/api/livekit/replay/session-info', () => HttpResponse.json({ hasActiveSession: true })),
    http.post('/api/livekit/replay/preview/snapshot', () =>
      HttpResponse.json({ snapshotId: 's', durationSeconds: 0, bufferStartTime: new Date(0).toISOString() }),
    ),
  ],
});
/** The first snapshot is on its way. */
export const TrimFirstLoad = dialogStory({
  press: ['Custom Trim'],
  extra: [
    http.get('/api/livekit/replay/session-info', () => HttpResponse.json({ hasActiveSession: true })),
    http.post('/api/livekit/replay/preview/snapshot', async () => {
      await delay('infinite');
      return HttpResponse.json({});
    }),
  ],
});
/** The snapshot is there, its first frame is not. */
export const TrimFirstFrame = () => <TrimDialog isLoading />;
export const TrimSeeking = () => <TrimDialog isBuffering white />;
/** Ten seconds on, the words say the wait is long. */
export const TrimSlow = () => <TrimDialog isBuffering isSlow white />;
export const TrimTookTooLong = () => <TrimDialog maxDuration={0} error={PREVIEW_TOOK_TOO_LONG_MESSAGE} />;
export const TrimExpired = () => <TrimDialog error={PREVIEW_EXPIRED_MESSAGE} />;
export const TrimTooManyRequests = () => <TrimDialog error={PREVIEW_TOO_MANY_MESSAGE} />;
export const TrimReady = () => <TrimDialog />;
/** The longest buffer: a label a minute. */
export const TrimLongBuffer = () => <TrimDialog maxDuration={600} initial={{ start: 95, end: 380 }} />;
/** A buffer shorter than the minute a trim starts with: all of it. */
export const TrimShortBuffer = () => <TrimDialog maxDuration={18} initial={{ start: 0, end: 18 }} />;
/** A second long, at the very start: the handles side by side. */
export const TrimShortest = () => <TrimDialog initial={{ start: 0, end: 1 }} />;
/** Recording: how much is buffered, over the choices. */
export const CaptureRecording = dialogStory({
  extra: [
    http.get('/api/livekit/replay/session-info', () =>
      HttpResponse.json({ hasActiveSession: true, totalDurationSeconds: 252 }),
    ),
  ],
});
/** A preset opened in the trim, to watch before capturing. A story has no footage, so the video box says so. */
export const CapturePreviewPreset = dialogStory({
  press: ['Preview last 5 min'],
  extra: [
    http.get('/api/livekit/replay/session-info', () => HttpResponse.json({ hasActiveSession: true })),
    http.post('/api/livekit/replay/preview/snapshot', () =>
      HttpResponse.json({ snapshotId: 's', durationSeconds: 420, bufferStartTime: new Date(0).toISOString() }),
    ),
  ],
});
export const TrimReadyLight = () => <TrimDialog mode="light" />;
export const TrimPreviewFailed = () => <TrimDialog error={PREVIEW_FAILED_MESSAGE} />;

/** A piece whose chunk could not be loaded: in the dialog's place, and under a profile. */
export const CaptureCouldNotLoad = () => (
  <KitStage mode="dark">
    <CaptureUnavailable open onClose={noop} onRetry={noop} />
  </KitStage>
);
export const ClipsCouldNotLoad = () => (
  <KitStage mode="dark">
    <div style={{ width: '100%', maxWidth: 480 }}>
      <ClipsUnavailable onRetry={noop} />
    </div>
  </KitStage>
);

export const Library = libraryStory(clips(TWO));
export const LibraryLight = libraryStory(clips(TWO), { mode: 'light' });
export const LibraryMany = libraryStory(clips(MANY));
export const LibraryLongNames = libraryStory(clips(LONG));
export const LibraryEmpty = libraryStory(clips([]));
export const LibraryLoading = libraryStory(pendingClips);
export const LibraryLoadFailed = libraryStory(failedClips);
export const LibraryRename = libraryStory(clips(TWO), { press: ['Rename boss-fight'] });
export const LibraryDeleteConfirm = libraryStory(clips(TWO), { press: ['Delete boss-fight'] });
export const LibraryShare = libraryStory(clips(TWO), { press: ['Share boss-fight'] });
export const LibraryShareDm = libraryStory(clips(TWO), { press: ['Share boss-fight', 'Share to DM'] });
/** Another person's public clips: play and download only. With none there is nothing to show. */
export const LibraryReadOnly = libraryStory(clips(TWO), { own: false });
