/**
 * The virtual MP4 the desktop player's tests open
 * (native/crates/semaphore-player/tests/replay_preview.rs): the recorder's chunk
 * fixtures 0, 3 (no audio, so filled with silence) and 1, indexed and served by
 * this code. The committed file must equal what the code makes, so that a change
 * here reaches the player's tests. To write it again:
 *
 *   scripts/test-stack.sh <ticket> run-backend env WRITE_PLAYER_FIXTURE=1 pnpm run test replay-player-fixture
 */
import { promises as fs } from 'fs';
import * as os from 'os';
import * as path from 'path';
import { ChunkIndex, readChunkIndex } from './replay-chunk-index';
import { SNAPSHOT_PREVIEW } from './replay-media';
import { previewParts } from './replay-preview-response';
import { buildVirtualMp4, VirtualMp4Plan } from './replay-virtual-mp4';

const CHUNKS = path.join(__dirname, '../../test/fixtures/replay-chunks');
const FIXTURE = path.join(
  __dirname,
  '../../../shared/fixtures/replay-preview.mp4',
);

describe("the desktop player's replay preview fixture", () => {
  let dir: string;

  beforeAll(async () => {
    dir = await fs.mkdtemp(path.join(os.tmpdir(), 'player-fixture-'));
  });

  afterAll(async () => {
    await fs.rm(dir, { recursive: true, force: true });
  });

  /** The whole virtual file, as a GET without a range reads it */
  async function preview(): Promise<Buffer> {
    const entries: VirtualMp4Plan['entries'] = [];
    const indexes: ChunkIndex[] = [];
    for (const seq of [0, 3, 1]) {
      const name = `c-00000${seq}.mkv`;
      for (const file of [name, name.replace('.mkv', '.idx')]) {
        await fs.copyFile(path.join(CHUNKS, file), path.join(dir, file));
      }
      entries.push({ path: path.join(dir, name), durationSeconds: 2 });
      indexes.push(await readChunkIndex(path.join(dir, name)));
    }
    const { head, layout, size } = buildVirtualMp4({ entries }, indexes);
    await fs.writeFile(path.join(dir, SNAPSHOT_PREVIEW.head), head);
    const parts = previewParts(dir, layout, size, 0, size - 1);
    return Buffer.concat(
      await Promise.all(
        parts.map(async (part) =>
          Buffer.isBuffer(part)
            ? part
            : (await fs.readFile(part.file)).subarray(
                part.from,
                part.from + part.length,
              ),
        ),
      ),
    );
  }

  it('is what the code makes of the chunk fixtures', async () => {
    const made = await preview();
    if (process.env.WRITE_PLAYER_FIXTURE) await fs.writeFile(FIXTURE, made);

    const committed = await fs.readFile(FIXTURE);

    expect(committed.length).toBe(made.length);
    expect(committed.equals(made)).toBe(true);
  });
});
