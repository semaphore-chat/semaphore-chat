import { parseQueueCheckArgs, sampleJob } from './queue-check';

describe('queue-check', () => {
  it('parses its options', () => {
    expect(parseQueueCheckArgs([])).toEqual({
      sample: '/app/replay-bench/sample.webm',
      seconds: 10,
      timeoutSeconds: 120,
    });
    expect(
      parseQueueCheckArgs([
        '--sample',
        '/s.webm',
        '--seconds',
        '5',
        '--timeout',
        '30',
      ]),
    ).toEqual({ sample: '/s.webm', seconds: 5, timeoutSeconds: 30 });
    expect(() => parseQueueCheckArgs(['--seconds', '0'])).toThrow(
      '--seconds needs a positive number',
    );
    expect(() => parseQueueCheckArgs(['--nope'])).toThrow('unknown option');
  });

  it('builds an encode job for the start of the sample', () => {
    const job = sampleJob(
      "/a b's.webm",
      {
        streams: [
          { codec_type: 'video', width: 3440, height: 1440 },
          { codec_type: 'audio' },
        ],
        duration: 15.008,
      },
      10,
      '/tmp/out.mp4',
    );
    expect(job).toEqual({
      source: {
        concat:
          "ffconcat version 1.0\nfile '/a b'\\''s.webm'\nduration 15.008\n",
        durationSeconds: 15.008,
        hasAudio: true,
        width: 3440,
        height: 1440,
      },
      startSeconds: 0,
      endSeconds: 10,
      outputPath: '/tmp/out.mp4',
    });
    expect(() =>
      sampleJob('/x.webm', { streams: [], duration: 1 }, 10, '/tmp/o.mp4'),
    ).toThrow('has no video stream');
  });
});
