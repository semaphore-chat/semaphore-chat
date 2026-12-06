import { parseChunkEvent, videoCodecOf } from './replay-recorder.util';

const base = {
  seq: '3',
  startSeconds: '60',
  durationSeconds: '20',
  width: '1920',
  height: '1080',
  hasAudio: 'true',
  sync: 'sr',
  epochSync: 'sr',
  recorder: 'rec-a',
};

describe('parseChunkEvent', () => {
  it('reads a VP8 chunk (codec absent: a recorder from before H.264)', () => {
    expect(parseChunkEvent({ ...base, file: 'c-000003.webm' })).toMatchObject({
      seq: 3,
      filename: 'c-000003.webm',
      codec: 'vp8',
      audioCodec: 'opus',
      spsHash: null,
    });
  });

  it('reads an H.264 chunk: Matroska with AAC and its parameter-set hash', () => {
    expect(
      parseChunkEvent({
        ...base,
        file: 'c-000003.mkv',
        codec: 'h264',
        audioCodec: 'aac',
        spsHash: '1a2b3c4d',
      }),
    ).toMatchObject({
      filename: 'c-000003.mkv',
      codec: 'h264',
      audioCodec: 'aac',
      spsHash: '1a2b3c4d',
      durationSeconds: 20,
    });
    // audioCodec is only sent with audio
    expect(
      parseChunkEvent({
        ...base,
        hasAudio: 'false',
        file: 'c-000003.mkv',
        codec: 'h264',
      }),
    ).toMatchObject({ codec: 'h264', audioCodec: 'aac', hasAudio: false });
  });

  it.each([
    ['an .mkv without codec=h264', { file: 'c-1.mkv' }],
    ['a .webm said to be H.264', { file: 'c-1.webm', codec: 'h264' }],
    ['another codec', { file: 'c-1.mkv', codec: 'av1' }],
    ['VP8 with AAC', { file: 'c-1.webm', audioCodec: 'aac' }],
    ['H.264 with Opus', { file: 'c-1.mkv', codec: 'h264', audioCodec: 'opus' }],
    ['a path', { file: '../c-1.mkv', codec: 'h264' }],
    ['a hidden file', { file: '.c-1.mkv', codec: 'h264' }],
  ])('refuses %s', (_name, fields) => {
    expect(parseChunkEvent({ ...base, ...fields })).toBeNull();
  });
});

describe('videoCodecOf', () => {
  it('maps MIME types and codec names, anything unknown to vp8', () => {
    expect(videoCodecOf('video/H264')).toBe('h264');
    expect(videoCodecOf('h264')).toBe('h264');
    expect(videoCodecOf('video/VP8')).toBe('vp8');
    expect(videoCodecOf('video/AV1')).toBe('vp8');
    expect(videoCodecOf(undefined)).toBe('vp8');
    expect(videoCodecOf('')).toBe('vp8');
  });
});
