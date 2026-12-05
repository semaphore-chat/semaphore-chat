import { register } from 'prom-client';
import {
  REPLAY_CLIP_ENCODES_METRIC,
  REPLAY_WORKERS_METRIC,
  ReplayWorkerMetricsService,
} from './replay-worker-metrics.service';

describe('ReplayWorkerMetricsService', () => {
  const redis = { scan: jest.fn(), mget: jest.fn() };
  let service: ReplayWorkerMetricsService;

  beforeEach(() => {
    register.clear();
    jest.clearAllMocks();
    service = new ReplayWorkerMetricsService(redis as any);
  });
  afterAll(() => register.clear());

  it('counts live workers by encoder from their heartbeats', async () => {
    redis.scan
      .mockResolvedValueOnce(['7', ['replay:worker:a-1', 'replay:worker:b-1']])
      .mockResolvedValueOnce(['0', ['replay:worker:c-1', 'replay:worker:d-1']]);
    redis.mget.mockResolvedValue([
      JSON.stringify({ at: 1, encoder: 'h264_nvenc' }),
      JSON.stringify({ at: 1, encoder: 'h264_nvenc' }),
      JSON.stringify({ at: 1 }),
      null,
    ]);
    const text = await register.getSingleMetricAsString(REPLAY_WORKERS_METRIC);
    expect(text).toContain(`${REPLAY_WORKERS_METRIC}{encoder="h264_nvenc"} 2`);
    expect(text).toContain(`${REPLAY_WORKERS_METRIC}{encoder="unknown"} 1`);
    expect(redis.scan).toHaveBeenCalledWith(
      '0',
      'MATCH',
      'replay:worker:*',
      'COUNT',
      100,
    );
  });

  it('reports no workers when Redis fails', async () => {
    redis.scan.mockRejectedValue(new Error('down'));
    const text = await register.getSingleMetricAsString(REPLAY_WORKERS_METRIC);
    expect(text).not.toContain(`${REPLAY_WORKERS_METRIC}{`);
  });

  it('counts encodes by encoder, result and fallback', async () => {
    service.recordEncode({
      outputPath: '/a',
      encoder: 'h264_qsv',
      fallback: false,
    });
    service.recordEncode({
      outputPath: '/b',
      encoder: 'h264_nvenc',
      fallback: true,
    });
    service.recordEncode(undefined, 'h264_vaapi encode failed: ffmpeg exited');
    // a failure the worker didn't report (a stalled job), or a forged name
    service.recordEncode(undefined, 'job stalled more than allowable limit');
    service.recordEncode(undefined, 'evil encode failed: x');
    const text = await register.getSingleMetricAsString(
      REPLAY_CLIP_ENCODES_METRIC,
    );
    expect(text).toContain(
      `${REPLAY_CLIP_ENCODES_METRIC}{encoder="h264_qsv",result="ok",fallback="false"} 1`,
    );
    expect(text).toContain(
      `${REPLAY_CLIP_ENCODES_METRIC}{encoder="h264_nvenc",result="ok",fallback="true"} 1`,
    );
    expect(text).toContain(
      `${REPLAY_CLIP_ENCODES_METRIC}{encoder="h264_vaapi",result="failed",fallback="false"} 1`,
    );
    expect(text).toContain(
      `${REPLAY_CLIP_ENCODES_METRIC}{encoder="unknown",result="failed",fallback="false"} 2`,
    );
  });
});
