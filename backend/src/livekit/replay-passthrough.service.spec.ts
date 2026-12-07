import {
  BadRequestException,
  HttpException,
  NotFoundException,
  ServiceUnavailableException,
} from '@nestjs/common';
import { Job } from 'bullmq';
import { promises as fs } from 'fs';
import * as os from 'os';
import * as path from 'path';
import {
  ClipAbandonedError,
  ReplayPassthroughService,
  ReplaySnapshot,
} from './replay-passthrough.service';
import * as ffmpegExec from './ffmpeg-exec';

jest.mock('./ffmpeg-exec');

function setup(env: Record<string, string> = {}) {
  const db = {
    egressSession: {
      create: jest.fn(),
      delete: jest.fn().mockResolvedValue(undefined),
      findMany: jest.fn().mockResolvedValue([]),
    },
    replayChunk: {
      findMany: jest.fn().mockResolvedValue([]),
    },
  };
  const storage = {
    resolveSegmentPath: jest.fn((p: string) => `/segments/${p}`),
    ensureDirectory: jest.fn().mockResolvedValue(undefined),
  };
  const redis = {
    set: jest.fn().mockResolvedValue('OK'),
    get: jest.fn().mockResolvedValue(null),
    mget: jest.fn(),
    scan: jest.fn().mockResolvedValue(['0', []]),
    hset: jest.fn().mockResolvedValue(1),
    hdel: jest.fn().mockResolvedValue(1),
    hkeys: jest.fn().mockResolvedValue([]),
    publish: jest.fn().mockResolvedValue(1),
    expire: jest.fn(),
    eval: jest.fn().mockResolvedValue(1),
    // No events stream yet
    xinfo: jest.fn().mockRejectedValue(new Error('ERR no such key')),
    xpending: jest.fn().mockResolvedValue([]),
    xrange: jest.fn().mockResolvedValue([]),
    xrevrange: jest.fn().mockResolvedValue([]),
  };
  const finalizeQueue = { name: 'replay-clip-finalize', opts: {} };
  const flow = { add: jest.fn() };
  const clipQueue = { name: 'replay-clip', opts: {}, add: jest.fn() };
  const config = {
    get: jest.fn(
      (key: string) =>
        ({
          REPLAY_RECORDING: 'passthrough',
          ...env,
        })[key],
    ),
  };
  const service = new ReplayPassthroughService(
    config as any,
    db as any,
    storage as any,
    redis as any,
    finalizeQueue as any,
    flow as any,
    clipQueue as any,
  );
  return { service, db, storage, redis, flow, clipQueue };
}

/** A live recorder with `active` of `capacity` recordings. */
function heartbeat(
  redis: ReturnType<typeof setup>['redis'],
  ...beats: { active: number; capacity: number }[]
) {
  redis.scan.mockResolvedValue([
    '0',
    beats.map((_, i) => `replay:rec:node:rec-${i}`),
  ]);
  redis.mget.mockResolvedValue(beats.map((b) => JSON.stringify(b)));
}

const session = {
  id: 'session-1',
  egressId: 'recorder-session-1',
  userId: 'user-1',
  roomName: 'room-1',
  channelId: 'room-1',
  segmentPath: 'seg-1',
  recording: 'passthrough',
  status: 'active',
} as any;

/** A ReplayChunk row as the events consumer writes it. */
function row(seq: number, over: Record<string, unknown> = {}) {
  return {
    id: `chunk-${seq}`,
    sessionId: 'session-1',
    seq,
    filename: `c-${String(seq).padStart(6, '0')}.webm`,
    startSeconds: seq * 30,
    durationSeconds: 30,
    width: 1920,
    height: 1080,
    hasAudio: true,
    sync: 'sr',
    epochSync: 'sr',
    recovered: false,
    recorder: 'rec-a',
    createdAt: new Date(),
    ...over,
  };
}

describe('ReplayPassthroughService', () => {
  beforeEach(() => jest.clearAllMocks());

  it('reads the mode from the environment and refuses a bad value', () => {
    expect(setup().service.recordingMode).toBe('passthrough');
    expect(setup({ REPLAY_RECORDING: '' }).service.recordingMode).toBe(
      'composite',
    );
    expect(() => setup({ REPLAY_RECORDING: 'hls' })).toThrow(
      /REPLAY_RECORDING/,
    );
  });

  describe('start', () => {
    const params = {
      userId: 'user-1',
      channelId: 'room-1',
      roomName: 'room-1',
      videoTrackId: 'TR_v',
      audioTrackId: 'TR_a',
    };

    it('creates the session, then asks the recorder for it', async () => {
      const { service, db, redis } = setup({ REPLAY_CHUNK_SECONDS: '20' });
      heartbeat(redis, { active: 1, capacity: 8 });
      db.egressSession.create.mockImplementation(({ data }) =>
        Promise.resolve(data),
      );

      const result = await service.start(params);

      const data = db.egressSession.create.mock.calls[0][0].data;
      expect(data).toMatchObject({
        egressId: `recorder-${data.id}`,
        segmentPath: data.id,
        recording: 'passthrough',
        status: 'active',
      });
      expect(result.id).toBe(data.id);
      // no codec given: not known yet (the first chunk's)
      expect(data.videoCodec).toBeNull();
      expect(redis.hset).toHaveBeenCalledWith(
        'replay:rec:want',
        data.id,
        expect.any(String),
      );
      expect(JSON.parse(redis.hset.mock.calls[0][2])).toEqual({
        sessionId: data.id,
        room: 'room-1',
        participantIdentity: 'user-1',
        videoTrackSid: 'TR_v',
        audioTrackSid: 'TR_a',
        dir: data.id,
        chunkSeconds: 20,
      });
      expect(redis.publish).toHaveBeenCalledWith('replay:rec:changed', data.id);
    });

    it('stores the codec of the published track', async () => {
      const { service, db, redis } = setup();
      heartbeat(redis, { active: 0, capacity: 8 });
      db.egressSession.create.mockImplementation(({ data }) =>
        Promise.resolve(data),
      );
      await service.start({ ...params, videoCodec: 'video/H264' });
      await service.start({ ...params, videoCodec: 'video/VP8' });
      await service.start({ ...params, videoCodec: 'video/AV1' });
      expect(
        db.egressSession.create.mock.calls.map((c) => c[0].data.videoCodec),
      ).toEqual(['h264', 'vp8', null]);
    });

    it('is 503 without a live recorder heartbeat, and nothing is created', async () => {
      const { service, db, redis } = setup();
      await expect(service.start(params)).rejects.toThrow(
        ServiceUnavailableException,
      );
      // A heartbeat that expired between the scan and the read
      redis.scan.mockResolvedValue(['0', ['replay:rec:node:gone']]);
      redis.mget.mockResolvedValue([null]);
      await expect(service.start(params)).rejects.toThrow(
        ServiceUnavailableException,
      );
      expect(db.egressSession.create).not.toHaveBeenCalled();
      expect(redis.hset).not.toHaveBeenCalled();
    });

    it('is 503 when every recorder is full', async () => {
      const { service, redis } = setup();
      heartbeat(redis, { active: 8, capacity: 8 }, { active: 2, capacity: 2 });
      await expect(service.start(params)).rejects.toThrow(/busy/);
      heartbeat(redis, { active: 8, capacity: 8 }, { active: 1, capacity: 2 });
      await expect(service.assertRecorderAvailable()).resolves.toBeUndefined();
    });

    it('removes the session again when Redis refuses the request', async () => {
      const { service, db, redis } = setup();
      heartbeat(redis, { active: 0, capacity: 8 });
      db.egressSession.create.mockImplementation(({ data }) =>
        Promise.resolve(data),
      );
      redis.hset.mockRejectedValue(new Error('READONLY'));
      await expect(service.start(params)).rejects.toThrow('READONLY');
      expect(db.egressSession.delete).toHaveBeenCalledWith({
        where: { id: db.egressSession.create.mock.calls[0][0].data.id },
      });
    });
  });

  describe('stopRecording', () => {
    it('removes the session from want and waits for the recorder to let go', async () => {
      const { service, redis } = setup();
      redis.get
        .mockResolvedValueOnce('rec-a')
        .mockResolvedValueOnce('rec-a')
        .mockResolvedValueOnce(null);
      await service.stopRecording('session-1');
      expect(redis.hdel).toHaveBeenCalledWith('replay:rec:want', 'session-1');
      expect(redis.publish).toHaveBeenCalledWith(
        'replay:rec:changed',
        'session-1',
      );
      expect(redis.get).toHaveBeenCalledTimes(3);
      expect(redis.get).toHaveBeenCalledWith('replay:rec:lease:session-1');
    });

    it("doesn't wait for a share that ended by itself", async () => {
      const { service, redis } = setup();
      redis.hdel.mockResolvedValue(0);
      redis.get.mockResolvedValue('ended');
      await service.stopRecording('session-1');
      expect(redis.publish).not.toHaveBeenCalled();
      expect(redis.get).toHaveBeenCalledTimes(1);
    });
  });

  describe('createSnapshot', () => {
    /** REPLAY_SEGMENTS_PATH */
    let root: string;
    /** The session's directory (the recorder's chunks) */
    let dir: string;
    let ffmpeg: string[][];
    beforeEach(async () => {
      root = await fs.mkdtemp(path.join(os.tmpdir(), 'replay-snap-'));
      dir = path.join(root, 'seg-1');
      await fs.mkdir(dir);
      ffmpeg = [];
      jest.mocked(ffmpegExec.runFfmpeg).mockImplementation(async (args) => {
        ffmpeg.push(args);
        // Takes a moment, so concurrent snapshots interleave
        await new Promise((resolve) => setTimeout(resolve, 5));
        await fs.writeFile(args[args.length - 1], 'webm');
        return '';
      });
    });
    afterEach(() => fs.rm(root, { recursive: true, force: true }));

    function snapshotSetup() {
      const t = setup();
      t.storage.resolveSegmentPath.mockImplementation((p: string) =>
        path.join(root, p),
      );
      t.storage.ensureDirectory.mockImplementation((d: string) =>
        fs.mkdir(d, { recursive: true }).then(() => undefined),
      );
      return t;
    }

    const snapshotsOf = (sessionId: string) =>
      path.join(root, '_replay-work', 'snapshots', sessionId);
    const ago = (ms: number) => new Date(Date.now() - ms);
    async function age(snapshotDir: string, ms: number) {
      await fs.utimes(path.join(snapshotDir, '.used'), ago(ms), ago(ms));
    }

    it('stream-copies the finished chunks with a plain concat list', async () => {
      const { service, db, redis } = snapshotSetup();
      const rows = [row(0, { hasAudio: false }), row(1), row(3)];
      for (const r of rows) await fs.writeFile(path.join(dir, r.filename), '');
      db.replayChunk.findMany.mockResolvedValue([...rows].reverse());
      redis.get.mockImplementation((key: string) =>
        Promise.resolve(
          key === 'replay:rec:epoch:session-1'
            ? '1700000000000000000 sr'
            : null,
        ),
      );

      const snapshot = await service.createSnapshot('user-1', session);

      const snapDir = path.dirname(snapshot.path);
      // Chunk 0 has no audio: a copy with a silent track takes its place
      expect(ffmpeg[0]).toEqual(
        expect.arrayContaining([
          path.join(snapDir, rows[0].filename),
          'anullsrc=r=48000:cl=stereo',
          path.join(snapDir, 'silent-0.webm'),
        ]),
      );
      expect(snapshot.concat).toBe(
        [
          'ffconcat version 1.0',
          `file '${path.join(snapDir, 'silent-0.webm')}'`,
          'duration 30.000000',
          `file '${path.join(snapDir, rows[1].filename)}'`,
          'duration 30.000000',
          `file '${path.join(snapDir, rows[2].filename)}'`,
          'duration 30.000000',
          '',
        ].join('\n'),
      );
      // seq 2 is missing: chunk 3 starts a new segment
      expect(snapshot.plan.segments).toBe(2);
      expect(snapshot.plan.durationSeconds).toBe(90);
      expect(snapshot.startWallMs).toBe(1_700_000_000_000);
      expect(ffmpeg[1]).toEqual([
        '-v',
        'error',
        '-y',
        '-f',
        'concat',
        '-safe',
        '0',
        '-i',
        path.join(snapDir, 'plan.ffconcat'),
        '-map',
        '0:v:0',
        '-map',
        '0:a:0',
        '-c',
        'copy',
        '-f',
        'webm',
        snapshot.path,
      ]);
      await expect(
        fs.readFile(path.join(snapDir, 'plan.ffconcat'), 'utf8'),
      ).resolves.toBe(snapshot.concat);
      expect(redis.set).toHaveBeenCalledWith(
        'replay:snapshot:' + snapshot.snapshotId,
        JSON.stringify(snapshot),
        'EX',
        3600,
      );
    });

    it('adds what the recorder has written of the open chunk', async () => {
      const { service, db, redis } = snapshotSetup();
      await fs.writeFile(path.join(dir, row(0).filename), '');
      await fs.writeFile(path.join(dir, 'c-000001.webm.part'), '');
      db.replayChunk.findMany.mockResolvedValue([row(0)]);
      const open = {
        seq: 1,
        file: 'c-000001.webm',
        startSeconds: 30,
        width: 1920,
        height: 1080,
        hasAudio: true,
        sync: 'sr',
        epochSync: 'sr',
      };
      redis.get.mockImplementation((key: string) =>
        Promise.resolve(
          (
            {
              'replay:rec:open:session-1': JSON.stringify(open),
              'replay:rec:lease:session-1': 'rec-a',
            } as Record<string, string>
          )[key] ?? null,
        ),
      );
      jest.mocked(ffmpegExec.probeVideo).mockResolvedValue({
        durationSeconds: 12.5,
        startSeconds: 0,
        width: 1920,
        height: 1080,
      });

      const snapshot = await service.createSnapshot('user-1', session);

      const snapDir = path.dirname(snapshot.path);
      expect(ffmpeg[0]).toEqual(
        expect.arrayContaining([
          path.join(dir, 'c-000001.webm.part'),
          path.join(snapDir, 'open-c-000001.webm'),
        ]),
      );
      expect(snapshot.plan.durationSeconds).toBe(42.5);
      expect(snapshot.plan.segments).toBe(1);
      expect(snapshot.concat).toContain(
        `file '${path.join(snapDir, 'open-c-000001.webm')}'\nduration 12.500000`,
      );
    });

    /** An H.264 chunk row (Matroska, AAC) */
    const h264 = (seq: number, over: Record<string, unknown> = {}) =>
      row(seq, {
        filename: `c-${String(seq).padStart(6, '0')}.mkv`,
        codec: 'h264',
        audioCodec: 'aac',
        spsHash: 'aa11',
        ...over,
      });

    it('H.264: Matroska chunks into an MP4 preview; chunks of another codec are left out', async () => {
      const { service, db } = snapshotSetup();
      const rows = [row(0), h264(1, { hasAudio: false }), h264(2)];
      for (const r of rows) await fs.writeFile(path.join(dir, r.filename), '');
      db.replayChunk.findMany.mockResolvedValue([...rows].reverse());

      const snapshot = await service.createSnapshot('user-1', session);

      const snapDir = path.dirname(snapshot.path);
      expect(snapshot.codec).toBe('h264');
      expect(path.basename(snapshot.path)).toBe('preview.mp4');
      // Chunk 1 has no audio: silent AAC in Matroska takes its place
      expect(ffmpeg[0]).toEqual(
        expect.arrayContaining([
          path.join(snapDir, 'c-000001.mkv'),
          'aac',
          'matroska',
          path.join(snapDir, 'silent-1.mkv'),
        ]),
      );
      expect(snapshot.concat).toBe(
        [
          'ffconcat version 1.0',
          `file '${path.join(snapDir, 'silent-1.mkv')}'`,
          'duration 30.000000',
          `file '${path.join(snapDir, 'c-000002.mkv')}'`,
          'duration 30.000000',
          '',
        ].join('\n'),
      );
      expect(ffmpeg[1].slice(-3)).toEqual(['-f', 'mp4', snapshot.path]);
    });

    it('H.264: remuxes the open chunk as Matroska', async () => {
      const { service, db, redis } = snapshotSetup();
      await fs.writeFile(path.join(dir, h264(0).filename), '');
      await fs.writeFile(path.join(dir, 'c-000001.mkv.part'), '');
      db.replayChunk.findMany.mockResolvedValue([h264(0)]);
      const open = {
        seq: 1,
        file: 'c-000001.mkv',
        startSeconds: 30,
        width: 1920,
        height: 1080,
        hasAudio: true,
        sync: 'sr',
        epochSync: 'sr',
        codec: 'h264',
        spsHash: 'aa11',
      };
      redis.get.mockImplementation((key: string) =>
        Promise.resolve(
          key === 'replay:rec:open:session-1' ? JSON.stringify(open) : null,
        ),
      );
      jest.mocked(ffmpegExec.probeVideo).mockResolvedValue({
        durationSeconds: 8,
        startSeconds: 0,
        width: 1920,
        height: 1080,
      });

      const snapshot = await service.createSnapshot('user-1', session);

      const snapDir = path.dirname(snapshot.path);
      expect(ffmpeg[0].slice(-4)).toEqual([
        'copy',
        '-f',
        'matroska',
        path.join(snapDir, 'open-c-000001.mkv'),
      ]);
      expect(snapshot.codec).toBe('h264');
      expect(snapshot.plan.durationSeconds).toBe(38);
    });

    it('H.264: copyClipNow copies the range in the request and lets go of the snapshot', async () => {
      const { service, db } = snapshotSetup();
      await fs.writeFile(path.join(dir, h264(0).filename), '');
      db.replayChunk.findMany.mockResolvedValue([h264(0)]);
      const snapshot = await service.createSnapshot('user-1', session);
      ffmpeg = [];

      const out = await service.copyClipNow(snapshot, {
        startSeconds: 5,
        endSeconds: 25,
      });

      expect(path.dirname(out)).toBe(path.join(root, '_replay-work', 'clips'));
      expect(ffmpeg).toHaveLength(1);
      expect(ffmpeg[0]).toEqual(
        expect.arrayContaining(['-ss', '5.000', '-c', 'copy', '-t', '20.000']),
      );
      expect(ffmpeg[0].at(-1)).toBe(out);
      // no hold on the snapshot and no list left behind
      const files = await fs.readdir(snapshot.dir);
      expect(files.filter((f) => f.startsWith('ref-'))).toEqual([]);
      await expect(fs.access(`${out}.ffconcat`)).rejects.toThrow();
    });

    it('copyClip makes its work folder itself, for a job that runs on another replica', async () => {
      const { service, db, storage } = snapshotSetup();
      await fs.writeFile(path.join(dir, h264(0).filename), '');
      db.replayChunk.findMany.mockResolvedValue([h264(0)]);
      const snapshot = await service.createSnapshot('user-1', session);
      ffmpeg = [];
      // queued elsewhere: this replica never made (or can't yet see) the folder
      const folder = path.join(root, '_replay-work', 'clips-elsewhere');
      const job = service['clipJob'](
        snapshot,
        { startSeconds: 5, endSeconds: 25 },
        path.join(folder, 'clip.mp4'),
      );

      await service.copyClip(job, 'clip');

      expect(storage.ensureDirectory).toHaveBeenCalledWith(folder);
      expect(ffmpeg).toHaveLength(1);
    });

    it('reads the duration of a recovered chunk from its file and skips removed ones', async () => {
      const { service, db } = snapshotSetup();
      const rows = [
        row(0),
        row(1, { durationSeconds: null, recovered: true }),
        row(2, { startSeconds: 64, recorder: 'rec-b' }),
      ];
      // chunk 0 was removed by the segment cleanup
      for (const r of rows.slice(1)) {
        await fs.writeFile(path.join(dir, r.filename), '');
      }
      db.replayChunk.findMany.mockResolvedValue([...rows].reverse());
      jest.mocked(ffmpegExec.probeVideo).mockResolvedValue({
        durationSeconds: 27.25,
        startSeconds: 0,
        width: 1920,
        height: 1080,
      });

      const snapshot = await service.createSnapshot('user-1', session);

      expect(snapshot.plan.entries.map((e) => e.seq)).toEqual([1, 2]);
      expect(snapshot.plan.durationSeconds).toBe(57.25);
      expect(snapshot.plan.segments).toBe(2);
    });

    it('works outside the session directory', async () => {
      const { service, db } = snapshotSetup();
      await fs.writeFile(path.join(dir, row(0).filename), '');
      db.replayChunk.findMany.mockResolvedValue([row(0)]);
      const snapshot = await service.createSnapshot('user-1', session);
      expect(snapshot.dir).toBe(
        path.join(snapshotsOf('session-1'), snapshot.snapshotId),
      );
      expect(snapshot.path.startsWith(dir + path.sep)).toBe(false);
    });

    it('two snapshots made at once both finish (neither prunes the other)', async () => {
      const { service, db } = snapshotSetup();
      await fs.writeFile(path.join(dir, row(0).filename), '');
      db.replayChunk.findMany.mockResolvedValue([row(0)]);
      const [a, b] = await Promise.all([
        service.createSnapshot('user-1', session),
        service.createSnapshot('user-1', session),
      ]);
      await expect(fs.access(a.path)).resolves.toBeUndefined();
      await expect(fs.access(b.path)).resolves.toBeUndefined();
      // and a third one made right after leaves both previews: in use
      const c = await service.createSnapshot('user-1', session);
      for (const snap of [a, b, c]) {
        await expect(fs.access(snap.path)).resolves.toBeUndefined();
      }
    });

    it('prunes only previews unused for a while, and snapshots unused for long without queued clips', async () => {
      const { service, db } = snapshotSetup();
      await fs.writeFile(path.join(dir, row(0).filename), '');
      db.replayChunk.findMany.mockResolvedValue([row(0)]);

      const idle = await service.createSnapshot('user-1', session);
      const old = await service.createSnapshot('user-1', session);
      const queued = await service.createSnapshot('user-1', session);
      const recent = await service.createSnapshot('user-1', session);
      await age(idle.dir, 10 * 60 * 1000);
      await age(old.dir, 3 * 3600 * 1000);
      await age(queued.dir, 3 * 3600 * 1000);
      // a clip cut from `queued` is waiting for the worker
      await fs.writeFile(path.join(queued.dir, 'ref-job-1'), '');
      const latest = await service.createSnapshot('user-1', session);

      // unused for 10 minutes: its preview goes, its links stay
      await expect(fs.access(idle.path)).rejects.toThrow();
      await expect(
        fs.access(path.join(idle.dir, row(0).filename)),
      ).resolves.toBeUndefined();
      // unused for 3 hours, no clip: all of it goes
      await expect(fs.access(old.dir)).rejects.toThrow();
      // unused for 3 hours, but a clip needs it: its links stay
      await expect(
        fs.access(path.join(queued.dir, row(0).filename)),
      ).resolves.toBeUndefined();
      // used recently: untouched
      await expect(fs.access(recent.path)).resolves.toBeUndefined();
      await expect(fs.access(latest.path)).resolves.toBeUndefined();
    });

    it('getSnapshot marks the snapshot used', async () => {
      const { service, db, redis } = snapshotSetup();
      await fs.writeFile(path.join(dir, row(0).filename), '');
      db.replayChunk.findMany.mockResolvedValue([row(0)]);
      const snapshot = await service.createSnapshot('user-1', session);
      await age(snapshot.dir, 10 * 60 * 1000);
      redis.get.mockResolvedValue(JSON.stringify(snapshot));
      await service.getSnapshot('user-1', snapshot.snapshotId);
      const used = (await fs.stat(path.join(snapshot.dir, '.used'))).mtimeMs;
      expect(Date.now() - used).toBeLessThan(5_000);
    });

    it('includes chunks the recorder reported that the consumer has not stored yet', async () => {
      const { service, db, redis } = snapshotSetup();
      for (const seq of [0, 1, 2]) {
        await fs.writeFile(path.join(dir, row(seq).filename), '');
      }
      await fs.writeFile(path.join(dir, 'c-000003.webm.part'), '');
      db.replayChunk.findMany.mockResolvedValue([row(0)]);
      const event = (seq: number, sessionId = 'session-1') => [
        'type',
        'chunk',
        'sessionId',
        sessionId,
        'recorder',
        'rec-a',
        'seq',
        String(seq),
        'file',
        row(seq).filename,
        'startSeconds',
        String(seq * 30),
        'durationSeconds',
        '30',
        'width',
        '1920',
        'height',
        '1080',
        'hasAudio',
        'true',
        'sync',
        'sr',
        'epochSync',
        'sr',
        'recovered',
        'false',
      ];
      redis.xinfo.mockResolvedValue([
        [
          'name',
          'backend',
          'consumers',
          1,
          'pending',
          1,
          'last-delivered-id',
          '5-0',
        ],
      ]);
      // chunk 1: read by a replica that died before storing it
      redis.xpending.mockResolvedValue([['4-0', 'gone-1', 90000, 1]]);
      redis.xrange.mockImplementation((_key: string, start: string) =>
        Promise.resolve(
          start === '4-0'
            ? [['4-0', event(1)]]
            : start === '(5-0'
              ? [
                  // chunk 2: not delivered yet
                  ['6-0', event(2)],
                  ['7-0', event(9, 'other-session')],
                ]
              : [],
        ),
      );
      redis.get.mockImplementation((key: string) =>
        Promise.resolve(
          key === 'replay:rec:open:session-1'
            ? JSON.stringify({
                seq: 3,
                file: 'c-000003.webm',
                startSeconds: 90,
                width: 1920,
                height: 1080,
                hasAudio: true,
                sync: 'sr',
                epochSync: 'sr',
              })
            : key === 'replay:rec:lease:session-1'
              ? 'rec-a'
              : null,
        ),
      );
      jest.mocked(ffmpegExec.probeVideo).mockResolvedValue({
        durationSeconds: 10,
        startSeconds: 0,
        width: 1920,
        height: 1080,
      });

      const snapshot = await service.createSnapshot('user-1', session);

      expect(snapshot.plan.entries.map((e) => e.seq)).toEqual([0, 1, 2, 3]);
      expect(snapshot.plan.segments).toBe(1);
      expect(snapshot.plan.durationSeconds).toBe(100);
    });

    it('withSnapshotLock lets one preview per user be made at a time', async () => {
      const { service, redis } = setup();
      redis.set.mockResolvedValueOnce(null);
      const make = jest.fn().mockResolvedValue('made');
      await expect(service.withSnapshotLock('user-1', make)).rejects.toThrow(
        HttpException,
      );
      expect(make).not.toHaveBeenCalled();

      redis.set.mockResolvedValueOnce('OK');
      await expect(service.withSnapshotLock('user-1', make)).resolves.toBe(
        'made',
      );
      expect(redis.set).toHaveBeenLastCalledWith(
        'replay:snapshot-lock:user-1',
        expect.any(String),
        'PX',
        expect.any(Number),
        'NX',
      );
      // released (only if still ours)
      expect(redis.eval).toHaveBeenCalledWith(
        expect.stringContaining('DEL'),
        1,
        'replay:snapshot-lock:user-1',
        redis.set.mock.calls.at(-1)[1],
      );
    });

    it("a queued clip's files outlive the session's directory (stop right after capture)", async () => {
      const { service, db, flow } = snapshotSetup();
      for (const seq of [0, 1]) {
        await fs.writeFile(path.join(dir, row(seq).filename), '');
      }
      db.replayChunk.findMany.mockResolvedValue([row(1), row(0)]);
      const snapshot = await service.createSnapshot('user-1', session);
      const jobId = await service.enqueueClip({
        snapshot,
        range: { startSeconds: 0, endSeconds: 60 },
        finalize: {
          userId: 'user-1',
          sessionId: 'session-1',
          channelId: 'room-1',
          destination: 'channel',
          targetChannelId: 'ch-1',
          requestedDurationSeconds: 60,
          estimatedDurationSeconds: 60,
        },
      });

      // The share ends at once: the stop deletes the session's directory
      await fs.rm(dir, { recursive: true, force: true });
      db.egressSession.findMany.mockResolvedValue([]); // no longer active
      await age(snapshot.dir, 3 * 3600 * 1000);
      await service.sweepWork();

      const tree = flow.add.mock.calls[0][0];
      const encode = tree.children[0].data;
      expect(encode.outputPath).toBe(
        path.join(root, '_replay-work', 'clips', `${jobId}.mp4`),
      );
      expect(tree.data.snapshotDir).toBe(snapshot.dir);
      // every file the encode reads is still there
      const files = [...encode.source.concat.matchAll(/^file '(.*)'$/gm)].map(
        (m: RegExpMatchArray) => m[1],
      );
      expect(files).toHaveLength(2);
      for (const file of files) {
        await expect(fs.access(file)).resolves.toBeUndefined();
      }

      // Once the finalize ran, the next sweep removes the snapshot
      await service.releaseClip(jobId, tree.data);
      await service.sweepWork();
      await expect(fs.access(snapshot.dir)).rejects.toThrow();
      await expect(fs.access(snapshotsOf('session-1'))).rejects.toThrow();
    });

    it('sweepWork removes worker outputs nobody picked up after a day', async () => {
      const { service } = snapshotSetup();
      const clips = path.join(root, '_replay-work', 'clips');
      await fs.mkdir(clips, { recursive: true });
      await fs.writeFile(path.join(clips, 'old.mp4'), '');
      await fs.writeFile(path.join(clips, 'new.mp4'), '');
      const dayAgo = ago(25 * 3600 * 1000);
      await fs.utimes(path.join(clips, 'old.mp4'), dayAgo, dayAgo);
      await service.sweepWork();
      await expect(fs.readdir(clips)).resolves.toEqual(['new.mp4']);
    });

    it('releaseClip only touches the work directory', async () => {
      const { service } = snapshotSetup();
      const outside = path.join(dir, 'ref-job-1');
      await fs.writeFile(outside, '');
      await service.releaseClip('job-1', {
        snapshotDir: dir,
      } as any);
      await expect(fs.access(outside)).resolves.toBeUndefined();
    });

    it('is still warming up before any chunk is written', async () => {
      const { service, db } = snapshotSetup();
      db.replayChunk.findMany.mockResolvedValue([]);
      await expect(service.createSnapshot('user-1', session)).rejects.toThrow(
        BadRequestException,
      );
    });
  });

  it('bufferedSeconds counts the finished chunks and the open one', async () => {
    const { service, db } = setup();
    db.replayChunk.findMany.mockResolvedValue([
      { durationSeconds: 30, createdAt: new Date(Date.now() - 40_000) },
      { durationSeconds: 30, createdAt: new Date(Date.now() - 10_000) },
    ]);
    const buffered = await service.bufferedSeconds('session-1');
    expect(buffered.chunks).toBe(2);
    expect(buffered.seconds).toBeGreaterThanOrEqual(69.9);
    expect(buffered.seconds).toBeLessThan(71);
  });

  describe('clips', () => {
    const fixture: ReplaySnapshot = {
      snapshotId: 'snap-1',
      userId: 'user-1',
      sessionId: 'session-1',
      dir: '/segments/_replay-work/snapshots/session-1/snap-1',
      path: '/segments/_replay-work/snapshots/session-1/snap-1/preview.webm',
      plan: {
        entries: [],
        durationSeconds: 300,
        hasAudio: true,
        width: 1920,
        height: 1080,
        segments: 1,
        startSeconds: 0,
      },
      concat: 'ffconcat version 1.0\n',
      startWallMs: 1,
    };

    it("getSnapshot hides other people's snapshots", async () => {
      const { service, redis } = setup();
      redis.get.mockResolvedValue(JSON.stringify(fixture));
      await expect(service.getSnapshot('user-1', 'snap-1')).resolves.toEqual(
        fixture,
      );
      await expect(service.getSnapshot('user-2', 'snap-1')).rejects.toThrow(
        NotFoundException,
      );
      redis.get.mockResolvedValue(null);
      await expect(service.getSnapshot('user-1', 'snap-1')).rejects.toThrow(
        NotFoundException,
      );
    });

    it('resolveRange clamps a custom range and takes presets from the end', () => {
      const { service } = setup();
      expect(
        service.resolveRange(fixture, { startSeconds: 250, endSeconds: 400 }),
      ).toEqual({ startSeconds: 250, endSeconds: 300 });
      expect(service.resolveRange(fixture, { durationMinutes: 1 })).toEqual({
        startSeconds: 240,
        endSeconds: 300,
      });
      expect(service.resolveRange(fixture, { durationMinutes: 10 })).toEqual({
        startSeconds: 0,
        endSeconds: 300,
      });
      expect(() =>
        service.resolveRange(fixture, { startSeconds: 300, endSeconds: 310 }),
      ).toThrow(BadRequestException);
      expect(() =>
        service.resolveRange(fixture, { startSeconds: 20, endSeconds: 10 }),
      ).toThrow(BadRequestException);
    });

    it('refuses clips while no worker heartbeat is live', async () => {
      const { service, redis } = setup();
      redis.scan.mockResolvedValue(['0', []]);
      await expect(service.assertWorkerRunning()).rejects.toThrow(
        ServiceUnavailableException,
      );
      redis.scan.mockResolvedValue(['0', ['replay:worker:host-1']]);
      await expect(service.assertWorkerRunning()).resolves.toBeUndefined();
      expect(redis.scan).toHaveBeenLastCalledWith(
        '0',
        'MATCH',
        'replay:worker:*',
        'COUNT',
        100,
      );
    });

    describe('a request that gives up waiting', () => {
      function waiting(service: ReplayPassthroughService, results: unknown[]) {
        jest.spyOn(service as any, 'eventsOf').mockResolvedValue({});
        const job = {
          waitUntilFinished: jest.fn(),
          isFailed: jest.fn().mockResolvedValue(false),
        };
        for (const r of results) {
          if (r instanceof Error)
            job.waitUntilFinished.mockRejectedValueOnce(r);
          else job.waitUntilFinished.mockResolvedValueOnce(r);
        }
        jest.spyOn(Job, 'fromId').mockResolvedValue(job as any);
        return job;
      }
      afterEach(() => jest.restoreAllMocks());

      it('cancels the clip when the finalize has not started', async () => {
        const { service, redis } = setup();
        waiting(service, [new Error('timed out')]);
        redis.set.mockResolvedValueOnce('OK');
        await expect(service.waitForClip('job-1', 10)).rejects.toThrow(
          ClipAbandonedError,
        );
        expect(redis.set).toHaveBeenCalledWith(
          'replay:clip-outcome:job-1',
          'abandoned',
          'EX',
          expect.any(Number),
          'NX',
        );
        // ...so the finalize, when it runs, discards it
        redis.set.mockResolvedValueOnce(null);
        redis.get.mockResolvedValueOnce('abandoned');
        await expect(service.claimClipOutcome('job-1')).resolves.toBe(false);
      });

      it('waits on when the finalize already has the clip', async () => {
        const { service, redis } = setup();
        const clip = { clipId: 'clip-1' };
        const job = waiting(service, [new Error('timed out'), clip]);
        redis.set.mockResolvedValueOnce(null); // the finalize claimed it
        await expect(service.waitForClip('job-1', 10)).resolves.toBe(clip);
        expect(job.waitUntilFinished).toHaveBeenCalledTimes(2);
      });

      it('passes a failed clip through', async () => {
        const { service, redis } = setup();
        const job = waiting(service, [new Error('could not be encoded')]);
        job.isFailed.mockResolvedValue(true);
        await expect(service.waitForClip('job-1', 10)).rejects.toThrow(
          'could not be encoded',
        );
        expect(redis.set).not.toHaveBeenCalled();
      });

      it('the finalize claims an outcome nobody gave up on', async () => {
        const { service, redis } = setup();
        redis.set.mockResolvedValueOnce('OK');
        await expect(service.claimClipOutcome('job-1')).resolves.toBe(true);
        // a second run of the same finalize (a stalled job) still owns it
        redis.set.mockResolvedValueOnce(null);
        redis.get.mockResolvedValueOnce('finalize');
        await expect(service.claimClipOutcome('job-1')).resolves.toBe(true);
      });
    });

    it('a clip of an H.264 recording needs no worker; one of a VP8 recording does', async () => {
      const { service, redis } = setup();
      redis.scan.mockResolvedValue(['0', []]);
      await expect(service.assertCanClip('h264')).resolves.toBeUndefined();
      await expect(service.assertCanClip('vp8')).rejects.toThrow(
        ServiceUnavailableException,
      );
      await expect(service.assertCanClip(undefined)).rejects.toThrow(
        ServiceUnavailableException,
      );
    });

    it('enqueueClip queues an H.264 clip as one replay-clip job (copy, then finalize)', async () => {
      const { service, flow, clipQueue } = setup();
      const snapDir = await fs.mkdtemp(path.join(os.tmpdir(), 'snap-'));
      const snapshot: ReplaySnapshot = {
        ...fixture,
        dir: snapDir,
        codec: 'h264',
      };
      const finalize = {
        userId: 'user-1',
        sessionId: 'session-1',
        channelId: 'room-1',
        destination: 'library' as const,
        requestedDurationSeconds: 60,
        estimatedDurationSeconds: 60,
      };
      const jobId = await service.enqueueClip({
        snapshot,
        range: { startSeconds: 240, endSeconds: 300 },
        finalize,
      });
      expect(flow.add).not.toHaveBeenCalled();
      expect(clipQueue.add).toHaveBeenCalledWith(
        'clip',
        {
          copy: {
            startSeconds: 240,
            endSeconds: 300,
            outputPath: `/segments/_replay-work/clips/${jobId}.mp4`,
            source: {
              concat: fixture.concat,
              durationSeconds: 300,
              hasAudio: true,
              width: 1920,
              height: 1080,
            },
          },
          finalize: { ...finalize, snapshotDir: snapDir },
        },
        expect.objectContaining({ jobId, attempts: 1 }),
      );
      await expect(
        fs.access(path.join(snapDir, `ref-${jobId}`)),
      ).resolves.toBeUndefined();
      await fs.rm(snapDir, { recursive: true, force: true });
    });

    it('waitForClip finds a clip in the replay-clip queue', async () => {
      const { service } = setup();
      const job = { waitUntilFinished: jest.fn().mockResolvedValue('done') };
      const fromId = jest
        .spyOn(Job, 'fromId')
        .mockResolvedValueOnce(undefined)
        .mockResolvedValueOnce(job as any);
      const events = jest
        .spyOn(service as any, 'eventsOf')
        .mockResolvedValue({});
      await expect(service.waitForClip('job-1', 10)).resolves.toBe('done');
      expect((fromId.mock.calls[1][0] as any).name).toBe('replay-clip');
      expect((events.mock.calls[0][0] as any).name).toBe('replay-clip');
      jest.restoreAllMocks();
    });

    it('enqueueClip adds a finalize with the encode as its child', async () => {
      const { service, flow } = setup();
      const snapDir = await fs.mkdtemp(path.join(os.tmpdir(), 'snap-'));
      const snapshot = { ...fixture, dir: snapDir };
      const finalize = {
        userId: 'user-1',
        sessionId: 'session-1',
        channelId: 'room-1',
        destination: 'library' as const,
        requestedDurationSeconds: 60,
        estimatedDurationSeconds: 60,
      };
      const jobId = await service.enqueueClip({
        snapshot,
        range: { startSeconds: 240, endSeconds: 300 },
        finalize,
      });
      const tree = flow.add.mock.calls[0][0];
      expect(tree).toMatchObject({
        queueName: 'replay-clip-finalize',
        data: { ...finalize, snapshotDir: snapDir },
        opts: { jobId },
      });
      // the clip holds the snapshot's files until its finalize
      await expect(
        fs.access(path.join(snapDir, `ref-${jobId}`)),
      ).resolves.toBeUndefined();
      await fs.rm(snapDir, { recursive: true, force: true });
      expect(tree.children).toHaveLength(1);
      expect(tree.children[0]).toMatchObject({
        queueName: 'replay-clip-encode',
        data: {
          startSeconds: 240,
          endSeconds: 300,
          outputPath: `/segments/_replay-work/clips/${jobId}.mp4`,
          source: {
            concat: fixture.concat,
            durationSeconds: 300,
            hasAudio: true,
            width: 1920,
            height: 1080,
          },
        },
        opts: { ignoreDependencyOnFailure: true, attempts: 2 },
      });
    });
  });
});
