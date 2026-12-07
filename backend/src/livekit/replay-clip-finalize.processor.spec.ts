import { ServerEvents } from '@semaphore-chat/shared';
import { promises as fs } from 'fs';
import * as os from 'os';
import * as path from 'path';
import { ReplayClipFinalizeProcessor } from './replay-clip-finalize.processor';
import { ReplayClipOutcomeService } from './replay-clip-outcome.service';

function job(
  data: Record<string, unknown>,
  children: Record<string, unknown>,
  failures: Record<string, string> = {},
) {
  return {
    id: 'job-1',
    data: {
      userId: 'user-1',
      sessionId: 'session-1',
      channelId: 'room-1',
      destination: 'library',
      requestedDurationSeconds: 60,
      estimatedDurationSeconds: 60,
      ...data,
    },
    getChildrenValues: jest.fn().mockResolvedValue(children),
    getIgnoredChildrenFailures: jest.fn().mockResolvedValue(failures),
  } as any;
}

describe('ReplayClipFinalizeProcessor', () => {
  const replay = { finalizePassthroughClip: jest.fn() };
  const passthrough = {
    claimClipOutcome: jest.fn(),
    releaseClip: jest.fn(),
  };
  const ws = { sendToRoom: jest.fn() };
  const metrics = { recordEncode: jest.fn() };
  const processor = new ReplayClipFinalizeProcessor(
    passthrough as any,
    new ReplayClipOutcomeService(replay as any, passthrough as any, ws as any),
    metrics as any,
  );

  beforeEach(() => {
    jest.clearAllMocks();
    passthrough.claimClipOutcome.mockResolvedValue(true);
    passthrough.releaseClip.mockResolvedValue(undefined);
  });

  it('saves the encoded clip and tells the user', async () => {
    const clip = {
      clipId: 'clip-1',
      fileId: 'file-1',
      durationSeconds: 60,
      requestedDurationSeconds: 60,
      sizeBytes: 1,
      downloadUrl: '/file/file-1',
    };
    replay.finalizePassthroughClip.mockResolvedValue({ clip });
    const j = job({}, { 'encode:1': { outputPath: '/c.mp4' } });
    await expect(processor.process(j)).resolves.toBe(clip);
    expect(metrics.recordEncode).toHaveBeenCalledWith(
      { outputPath: '/c.mp4' },
      undefined,
    );
    // its hold on the snapshot is dropped
    expect(passthrough.releaseClip).toHaveBeenCalledWith('job-1', j.data);
    expect(replay.finalizePassthroughClip).toHaveBeenCalledWith(
      expect.objectContaining({ userId: 'user-1' }),
      '/c.mp4',
    );
    expect(ws.sendToRoom).toHaveBeenCalledWith(
      expect.stringContaining('user-1'),
      ServerEvents.REPLAY_CLIP_READY,
      { ...clip, jobId: 'job-1', messageId: null },
    );
  });

  it('hands a download its file without saving a clip', async () => {
    await expect(
      processor.process(
        job(
          { destination: 'download' },
          { 'encode:1': { outputPath: '/d.mp4' } },
        ),
      ),
    ).resolves.toEqual({ outputPath: '/d.mp4' });
    expect(replay.finalizePassthroughClip).not.toHaveBeenCalled();
    expect(ws.sendToRoom).not.toHaveBeenCalled();
  });

  it('reports a failed encode', async () => {
    await expect(
      processor.process(
        job(
          {},
          {},
          { 'encode:1': 'h264_nvenc encode failed: ffmpeg exited with 1' },
        ),
      ),
    ).rejects.toThrow('could not be encoded');
    expect(metrics.recordEncode).toHaveBeenCalledWith(
      undefined,
      'h264_nvenc encode failed: ffmpeg exited with 1',
    );
    expect(ws.sendToRoom).toHaveBeenCalledWith(
      expect.stringContaining('user-1'),
      ServerEvents.REPLAY_CLIP_FAILED,
      {
        jobId: 'job-1',
        error: expect.stringContaining('could not be encoded'),
      },
    );
  });

  it('reports a clip that could not be saved', async () => {
    replay.finalizePassthroughClip.mockRejectedValue(new Error('quota'));
    await expect(
      processor.process(job({}, { 'encode:1': { outputPath: '/c.mp4' } })),
    ).rejects.toThrow('quota');
    expect(ws.sendToRoom).toHaveBeenCalledWith(
      expect.any(String),
      ServerEvents.REPLAY_CLIP_FAILED,
      { jobId: 'job-1', error: 'quota' },
    );
    expect(passthrough.releaseClip).toHaveBeenCalled();
  });

  it('saves but reports a clip whose destination refused it since it was queued', async () => {
    const clip = { clipId: 'clip-1', fileId: 'file-1' };
    replay.finalizePassthroughClip.mockResolvedValue({
      clip,
      notPosted: "You don't have permission to post in that channel.",
    });
    await expect(
      processor.process(
        job(
          { destination: 'channel', targetChannelId: 'ch-1' },
          { 'encode:1': { outputPath: '/c.mp4' } },
        ),
      ),
    ).resolves.toBe(clip);
    expect(ws.sendToRoom).toHaveBeenCalledTimes(1);
    expect(ws.sendToRoom).toHaveBeenCalledWith(
      expect.any(String),
      ServerEvents.REPLAY_CLIP_FAILED,
      {
        jobId: 'job-1',
        error:
          "Your clip was saved to your library but not posted: You don't have permission to post in that channel.",
      },
    );
  });

  it('discards a clip whose request gave up on it: nothing saved, posted or sent', async () => {
    const dir = await fs.mkdtemp(path.join(os.tmpdir(), 'finalize-'));
    const output = path.join(dir, 'job-1.mp4');
    await fs.writeFile(output, 'mp4');
    passthrough.claimClipOutcome.mockResolvedValue(false);
    try {
      await expect(
        processor.process(
          job(
            { destination: 'channel', targetChannelId: 'ch-1' },
            { 'encode:1': { outputPath: output } },
          ),
        ),
      ).rejects.toThrow('gave up');
      expect(replay.finalizePassthroughClip).not.toHaveBeenCalled();
      expect(ws.sendToRoom).not.toHaveBeenCalled();
      await expect(fs.access(output)).rejects.toThrow();
      expect(passthrough.releaseClip).toHaveBeenCalled();
    } finally {
      await fs.rm(dir, { recursive: true, force: true });
    }
  });
});
