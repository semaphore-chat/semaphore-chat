import { ServerEvents } from '@semaphore-chat/shared';
import { ReplayClipCopyProcessor } from './replay-clip-copy.processor';
import { ReplayClipOutcomeService } from './replay-clip-outcome.service';

const finalize = {
  userId: 'user-1',
  sessionId: 'session-1',
  channelId: 'room-1',
  destination: 'library' as const,
  requestedDurationSeconds: 60,
  estimatedDurationSeconds: 60,
  snapshotDir: '/w/snapshots/session-1/snap-1',
};
const copy = {
  source: {
    concat: 'ffconcat version 1.0\n',
    durationSeconds: 300,
    hasAudio: true,
    width: 1920,
    height: 1080,
  },
  startSeconds: 240,
  endSeconds: 300,
  outputPath: '/w/clips/job-1.mp4',
};

describe('ReplayClipCopyProcessor', () => {
  const replay = { finalizePassthroughClip: jest.fn() };
  const passthrough = {
    copyClip: jest.fn(),
    claimClipOutcome: jest.fn(),
    releaseClip: jest.fn(),
    holdClipRun: jest.fn(),
  };
  const endRun = jest.fn();
  const ws = { sendToRoom: jest.fn() };
  const processor = new ReplayClipCopyProcessor(
    passthrough as any,
    new ReplayClipOutcomeService(replay as any, passthrough as any, ws as any),
  );
  const job = { id: 'job-1', data: { copy, finalize } } as any;

  beforeEach(() => {
    jest.clearAllMocks();
    passthrough.claimClipOutcome.mockResolvedValue(true);
    passthrough.releaseClip.mockResolvedValue(undefined);
    passthrough.holdClipRun.mockResolvedValue(endRun);
  });

  it('copies the clip, then saves it and tells the user', async () => {
    const clip = { clipId: 'clip-1', messageId: 'msg-1' };
    passthrough.copyClip.mockResolvedValue({ outputPath: copy.outputPath });
    replay.finalizePassthroughClip.mockResolvedValue({ clip });

    await expect(processor.process(job)).resolves.toBe(clip);

    expect(passthrough.copyClip).toHaveBeenCalledWith(copy, 'job-1');
    expect(replay.finalizePassthroughClip).toHaveBeenCalledWith(
      finalize,
      copy.outputPath,
    );
    expect(ws.sendToRoom).toHaveBeenCalledWith(
      expect.stringContaining('user-1'),
      ServerEvents.REPLAY_CLIP_READY,
      { ...clip, jobId: 'job-1' },
    );
    expect(passthrough.releaseClip).toHaveBeenCalledWith('job-1', finalize);
  });

  it('names the saved clip when its destination refused it', async () => {
    const clip = { clipId: 'clip-1' };
    passthrough.copyClip.mockResolvedValue({ outputPath: copy.outputPath });
    replay.finalizePassthroughClip.mockResolvedValue({
      clip,
      notPosted: 'Slow mode is on.',
    });

    await processor.process(job);

    expect(ws.sendToRoom).toHaveBeenCalledWith(
      expect.stringContaining('user-1'),
      ServerEvents.REPLAY_CLIP_FAILED,
      {
        jobId: 'job-1',
        clipId: 'clip-1',
        error:
          'Your clip was saved to your library but not posted: Slow mode is on.',
      },
    );
  });

  it('holds the snapshot for this run while it copies', async () => {
    passthrough.copyClip.mockImplementation(() => {
      expect(passthrough.holdClipRun).toHaveBeenCalledWith(finalize);
      expect(endRun).not.toHaveBeenCalled();
      return Promise.reject(new Error('ffmpeg exited with 1'));
    });

    await expect(processor.process(job)).rejects.toThrow();

    expect(endRun).toHaveBeenCalled();
    expect.assertions(4);
  });

  it('reports a copy that failed and lets go of the snapshot', async () => {
    passthrough.copyClip.mockRejectedValue(new Error('ffmpeg exited with 1'));

    await expect(processor.process(job)).rejects.toThrow(
      'The clip could not be made',
    );

    expect(replay.finalizePassthroughClip).not.toHaveBeenCalled();
    expect(ws.sendToRoom).toHaveBeenCalledWith(
      expect.stringContaining('user-1'),
      ServerEvents.REPLAY_CLIP_FAILED,
      {
        jobId: 'job-1',
        error: 'The clip could not be made. Please try again.',
      },
    );
    expect(passthrough.releaseClip).toHaveBeenCalledWith('job-1', finalize);
  });

  it('keeps the snapshot for a failed job that will be retried', async () => {
    passthrough.copyClip.mockRejectedValue(new Error('ffmpeg exited with 1'));
    const attempt = (attemptsMade: number) =>
      processor.process({ ...job, attemptsMade, opts: { attempts: 2 } });

    await expect(attempt(0)).rejects.toThrow();
    expect(passthrough.releaseClip).not.toHaveBeenCalled();

    await expect(attempt(1)).rejects.toThrow();
    expect(passthrough.releaseClip).toHaveBeenCalledWith('job-1', finalize);
  });

  it('discards a clip whose request gave up', async () => {
    passthrough.copyClip.mockResolvedValue({ outputPath: '/nowhere.mp4' });
    passthrough.claimClipOutcome.mockResolvedValue(false);

    await expect(processor.process(job)).rejects.toThrow('gave up');

    expect(replay.finalizePassthroughClip).not.toHaveBeenCalled();
    expect(ws.sendToRoom).not.toHaveBeenCalled();
  });
});
