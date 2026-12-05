import { ReplayWorkerHeartbeatService } from './replay-worker-heartbeat.service';

describe('ReplayWorkerHeartbeatService', () => {
  beforeEach(() => jest.useFakeTimers());
  afterEach(() => jest.useRealTimers());

  it('keeps a heartbeat key alive while running and removes it on shutdown', async () => {
    const redis = {
      set: jest.fn().mockResolvedValue('OK'),
      del: jest.fn().mockResolvedValue(1),
    };
    const service = new ReplayWorkerHeartbeatService(redis as any, {
      settings: {
        encoder: 'h264_qsv',
        device: '/dev/dri/renderD128',
        x264Preset: 'faster',
        x264Crf: 18,
        hwQuality: 23,
        fallback: true,
        tier: 'cqp',
      },
      ffmpegVersion: '8.1.4',
    });
    service.onApplicationBootstrap();
    expect(redis.set).toHaveBeenCalledWith(
      expect.stringMatching(/^replay:worker:.+-\d+$/),
      expect.any(String),
      'EX',
      30,
    );
    expect(JSON.parse(redis.set.mock.calls[0][1])).toEqual({
      at: expect.any(Number),
      encoder: 'h264_qsv',
      device: '/dev/dri/renderD128',
      tier: 'cqp',
      ffmpeg: '8.1.4',
    });
    jest.advanceTimersByTime(20_000);
    expect(redis.set).toHaveBeenCalledTimes(3);

    await service.onModuleDestroy();
    expect(redis.del).toHaveBeenCalledWith(redis.set.mock.calls[0][0]);
    jest.advanceTimersByTime(20_000);
    expect(redis.set).toHaveBeenCalledTimes(3);
  });
});
