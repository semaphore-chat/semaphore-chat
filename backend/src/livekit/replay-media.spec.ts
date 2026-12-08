import {
  PlanChunk,
  buildRecordingPlan,
  concatList,
  continues,
  clipCopyArgs,
  SNAPSHOT_PREVIEW,
  silenceArgs,
  snapshotArgs,
} from './replay-media';

/** A chunk as the recorder reports it: 30 s, on the sender's clock. */
function chunk(seq: number, over: Partial<PlanChunk> = {}): PlanChunk {
  return {
    seq,
    path: `/r/c-${seq}.webm`,
    startSeconds: seq * 30,
    durationSeconds: 30,
    width: 1920,
    height: 1080,
    hasAudio: true,
    sync: 'sr',
    epochSync: 'sr',
    recorder: 'rec-a',
    ...over,
  };
}

describe('continues', () => {
  it('joins chunks of one recorder that line up, on the same clock', () => {
    expect(continues(chunk(0), chunk(1))).toBe(true);
    // the recorder's 6-decimal rounding
    expect(
      continues(
        chunk(0, { durationSeconds: 30.000001 }),
        chunk(1, { startSeconds: 30.0000005 }),
      ),
    ).toBe(true);
  });

  it('breaks on a time gap (a lost chunk, a takeover)', () => {
    expect(continues(chunk(0), chunk(2))).toBe(false);
    expect(continues(chunk(0), chunk(1, { startSeconds: 30.01 }))).toBe(false);
  });

  it('breaks when the recorder changes', () => {
    expect(continues(chunk(0), chunk(1, { recorder: 'rec-b' }))).toBe(false);
  });

  it('breaks when sync and epochSync disagree on one side only', () => {
    const arrival = { sync: 'arrival', epochSync: 'sr' };
    expect(continues(chunk(0), chunk(1, arrival))).toBe(false);
    expect(continues(chunk(0, arrival), chunk(1))).toBe(false);
    // two chunks of the same takeover on the other clock line up with each other
    expect(continues(chunk(0, arrival), chunk(1, arrival))).toBe(true);
  });

  it('breaks after a recovered chunk (its recorder died)', () => {
    expect(continues(chunk(0, { recovered: true }), chunk(1))).toBe(false);
  });
});

describe('buildRecordingPlan', () => {
  it('lists every chunk with its duration, in one segment', () => {
    const plan = buildRecordingPlan([chunk(0), chunk(1), chunk(2)], 600);
    expect(plan).toEqual({
      entries: [0, 1, 2].map((seq) => ({
        seq,
        path: `/r/c-${seq}.webm`,
        durationSeconds: 30,
        segment: 0,
        needsSilence: false,
      })),
      durationSeconds: 90,
      hasAudio: true,
      width: 1920,
      height: 1080,
      segments: 1,
      startSeconds: 0,
    });
    expect(concatList(plan)).toBe(
      [
        'ffconcat version 1.0',
        "file '/r/c-0.webm'",
        'duration 30.000000',
        "file '/r/c-1.webm'",
        'duration 30.000000',
        "file '/r/c-2.webm'",
        'duration 30.000000',
        '',
      ].join('\n'),
    );
  });

  it('starts on the chunk boundary that covers the window', () => {
    const chunks = Array.from({ length: 30 }, (_, i) => chunk(i));
    const plan = buildRecordingPlan(chunks, 600);
    expect(plan.entries[0].seq).toBe(10);
    expect(plan.durationSeconds).toBe(600);
    expect(plan.startSeconds).toBe(300);
    expect(buildRecordingPlan(chunks, 590).entries[0].seq).toBe(10);
    expect(buildRecordingPlan(chunks, 601).entries[0].seq).toBe(9);
  });

  it('tolerates gaps in seq and makes each break a new segment', () => {
    const plan = buildRecordingPlan(
      [
        chunk(0),
        chunk(1),
        // lost chunk 2; chunk 4 after a takeover, on the other clock
        chunk(3),
        chunk(4, { startSeconds: 125, recorder: 'rec-b', sync: 'arrival' }),
        chunk(5, { startSeconds: 155, recorder: 'rec-b', sync: 'arrival' }),
      ],
      600,
    );
    expect(plan.entries.map((e) => [e.seq, e.segment])).toEqual([
      [0, 0],
      [1, 0],
      [3, 1],
      [4, 2],
      [5, 2],
    ]);
    expect(plan.segments).toBe(3);
    // the gaps collapse: the timeline is the sum of the chunks
    expect(plan.durationSeconds).toBe(150);
  });

  it('marks chunks without audio for a silent track when others have audio', () => {
    const plan = buildRecordingPlan(
      [chunk(0, { hasAudio: false }), chunk(1)],
      600,
    );
    expect(plan.hasAudio).toBe(true);
    expect(plan.entries.map((e) => e.needsSilence)).toEqual([true, false]);

    const silent = buildRecordingPlan(
      [chunk(0, { hasAudio: false }), chunk(1, { hasAudio: false })],
      600,
    );
    expect(silent.hasAudio).toBe(false);
    expect(silent.entries.every((e) => !e.needsSilence)).toBe(true);
  });

  it('takes the largest picture and no start off the epoch clock', () => {
    const plan = buildRecordingPlan(
      [
        chunk(0, { width: 1720, height: 720, sync: 'arrival' }),
        chunk(1, { width: 3440, height: 1440, sync: 'arrival' }),
      ],
      600,
    );
    expect([plan.width, plan.height]).toEqual([3440, 1440]);
    expect(plan.startSeconds).toBeNull();
  });

  it('skips chunks without a length and refuses an empty recording', () => {
    expect(
      buildRecordingPlan([chunk(0, { durationSeconds: 0 }), chunk(1)], 600)
        .entries.length,
    ).toBe(1);
    expect(() => buildRecordingPlan([], 600)).toThrow(/no finished chunks/);
  });

  it('quotes paths for ffconcat', () => {
    const plan = buildRecordingPlan([chunk(0, { path: "/r/it's.webm" })], 600);
    expect(concatList(plan)).toContain("file '/r/it'\\''s.webm'");
  });
});

describe('silenceArgs and snapshotArgs', () => {
  it('copies the video and adds 48 kHz stereo AAC-LC silence in Matroska', () => {
    const args = silenceArgs('/r/c-0.mkv', 30, '/s/silent-0.mkv');
    expect(args.join(' ')).toBe(
      '-v error -y -i /r/c-0.mkv -f lavfi -t 30.000000 -i anullsrc=r=48000:cl=stereo ' +
        '-map 0:v:0 -map 1:a:0 -c:v copy -c:a aac -profile:a aac_low -b:a 160k -f matroska /s/silent-0.mkv',
    );
    expect(args.slice(-3, -1)).toEqual(['-f', 'matroska']);
  });

  it('stream-copies the list into an MP4 preview, with the audio only when the plan has it', () => {
    const plan = { hasAudio: false, width: 1920, height: 1080 };
    const args = snapshotArgs(plan, '/s/plan', '/s/p.mp4');
    expect(args.join(' ')).toBe(
      '-v error -y -f concat -safe 0 -i /s/plan -map 0:v:0 -c copy -f mp4 /s/p.mp4',
    );
    expect(args.slice(-3, -1)).toEqual(['-f', 'mp4']);
    expect(SNAPSHOT_PREVIEW).toEqual({
      file: 'preview.mp4',
      format: 'mp4',
      contentType: 'video/mp4',
    });
    expect(
      snapshotArgs({ ...plan, hasAudio: true }, '/s/plan', '/s/p.mp4'),
    ).toEqual(expect.arrayContaining(['-map', '0:a:0']));
  });
});

describe('clipCopyArgs', () => {
  it('seeks the list to the start and copies the range into a faststart MP4', () => {
    const plan = { hasAudio: true, width: 1920, height: 1080 };
    expect(
      clipCopyArgs({
        plan,
        concatPath: '/c/1.mp4.ffconcat',
        startSeconds: 15,
        endSeconds: 50.5,
        outputPath: '/c/1.mp4',
      }).join(' '),
    ).toBe(
      '-v error -y -f concat -safe 0 -ss 15.000 -i /c/1.mp4.ffconcat -map 0:v:0 -map 0:a:0 ' +
        '-c copy -t 35.500 -movflags +faststart -f mp4 /c/1.mp4',
    );
    // From the start: no seek; no audio: no audio map
    expect(
      clipCopyArgs({
        plan: { ...plan, hasAudio: false },
        concatPath: '/c/1.mp4.ffconcat',
        startSeconds: 0,
        endSeconds: 10,
        outputPath: '/c/1.mp4',
      }).join(' '),
    ).toBe(
      '-v error -y -f concat -safe 0 -i /c/1.mp4.ffconcat -map 0:v:0 ' +
        '-c copy -t 10.000 -movflags +faststart -f mp4 /c/1.mp4',
    );
  });
});
