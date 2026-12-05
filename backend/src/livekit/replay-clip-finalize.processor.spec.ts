import { ServerEvents } from '@semaphore-chat/shared';
import { ReplayClipFinalizeProcessor } from './replay-clip-finalize.processor';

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
  const ws = { sendToRoom: jest.fn() };
  const processor = new ReplayClipFinalizeProcessor(replay as any, ws as any);

  beforeEach(() => jest.clearAllMocks());

  it('saves the encoded clip and tells the user', async () => {
    const clip = {
      clipId: 'clip-1',
      fileId: 'file-1',
      durationSeconds: 60,
      requestedDurationSeconds: 60,
      sizeBytes: 1,
      downloadUrl: '/file/file-1',
    };
    replay.finalizePassthroughClip.mockResolvedValue(clip);
    await expect(
      processor.process(job({}, { 'encode:1': { outputPath: '/c.mp4' } })),
    ).resolves.toBe(clip);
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
      processor.process(job({}, {}, { 'encode:1': 'ffmpeg exited with 1' })),
    ).rejects.toThrow('could not be encoded');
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
  });
});
