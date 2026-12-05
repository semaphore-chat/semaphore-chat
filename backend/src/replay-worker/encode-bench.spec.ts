import { parseBenchArgs } from './encode-bench';

describe('parseBenchArgs', () => {
  it('reads the options, with the environment as defaults', () => {
    expect(parseBenchArgs([], { REPLAY_ENCODER: 'h264_nvenc' })).toEqual({
      encoder: 'h264_nvenc',
      device: undefined,
      qualities: [],
      compare: false,
      sample: '/app/replay-bench/sample.webm',
    });
    expect(
      parseBenchArgs(
        [
          '--encoder',
          'h264_qsv',
          '--device',
          '/dev/dri/renderD129',
          '--quality',
          '19, 23',
          '--compare',
          '--sample',
          '/s.webm',
        ],
        {},
      ),
    ).toEqual({
      encoder: 'h264_qsv',
      device: '/dev/dri/renderD129',
      qualities: [19, 23],
      compare: true,
      sample: '/s.webm',
    });
  });

  it('refuses unknown options and bad qualities', () => {
    expect(() => parseBenchArgs(['--fast'], {})).toThrow(
      'unknown option --fast',
    );
    expect(() => parseBenchArgs(['--quality', 'high'], {})).toThrow(
      '--quality',
    );
    expect(() => parseBenchArgs(['--encoder'], {})).toThrow('needs a value');
  });
});
