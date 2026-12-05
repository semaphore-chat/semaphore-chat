import {
  replayChunkSeconds,
  replayEncoderSettings,
  replayRecordingMode,
} from './replay-recording.config';

describe('replay recording config', () => {
  it('defaults to composite and accepts passthrough', () => {
    expect(replayRecordingMode({})).toBe('composite');
    expect(replayRecordingMode({ REPLAY_RECORDING: ' ' })).toBe('composite');
    expect(replayRecordingMode({ REPLAY_RECORDING: 'Passthrough' })).toBe(
      'passthrough',
    );
    expect(() => replayRecordingMode({ REPLAY_RECORDING: 'hls' })).toThrow(
      /REPLAY_RECORDING/,
    );
  });

  it('reads the chunk length with a default and bounds', () => {
    expect(replayChunkSeconds({})).toBe(30);
    expect(replayChunkSeconds({ REPLAY_CHUNK_SECONDS: '60' })).toBe(60);
    expect(() => replayChunkSeconds({ REPLAY_CHUNK_SECONDS: '5' })).toThrow();
  });

  it('reads the encoder settings', () => {
    expect(replayEncoderSettings({})).toEqual({
      encoder: 'libx264',
      device: '',
      x264Preset: 'faster',
      x264Crf: 18,
      hwQuality: 25,
      fallback: true,
    });
    expect(
      replayEncoderSettings({
        REPLAY_HW_QUALITY: '20',
        REPLAY_ENCODER_FALLBACK: 'false',
      }),
    ).toMatchObject({ hwQuality: 20, fallback: false });
    expect(() =>
      replayEncoderSettings({ REPLAY_ENCODER_FALLBACK: 'maybe' }),
    ).toThrow(/REPLAY_ENCODER_FALLBACK/);
    expect(() => replayEncoderSettings({ REPLAY_HW_QUALITY: '0' })).toThrow(
      /REPLAY_HW_QUALITY/,
    );
    expect(
      replayEncoderSettings({
        REPLAY_ENCODER: 'h264_vaapi',
        REPLAY_ENCODER_DEVICE: '/dev/dri/renderD129',
      }),
    ).toMatchObject({ encoder: 'h264_vaapi', device: '/dev/dri/renderD129' });
    expect(() => replayEncoderSettings({ REPLAY_ENCODER: 'libx265' })).toThrow(
      /REPLAY_ENCODER/,
    );
    expect(() => replayEncoderSettings({ REPLAY_X264_PRESET: 'warp' })).toThrow(
      /REPLAY_X264_PRESET/,
    );
    expect(() => replayEncoderSettings({ REPLAY_X264_CRF: '60' })).toThrow();
  });
});
