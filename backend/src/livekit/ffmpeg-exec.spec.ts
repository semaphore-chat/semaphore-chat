/**
 * The media tool runner against a real shell, with scripts standing in for
 * ffmpeg and ffprobe.
 */
import { chmod, mkdtemp, rm, writeFile } from 'fs/promises';
import { tmpdir } from 'os';
import { join } from 'path';
import {
  MEDIA_TOOL_MAX_OUTPUT_BYTES,
  MEDIA_TOOL_MEMORY_LIMIT_KIB,
  MEDIA_TOOL_STACK_KIB,
} from '@/common/constants/media-limits.constant';
import { runFfmpeg } from './ffmpeg-exec';

describe('runFfmpeg', () => {
  let dir: string;

  const useTool = async (
    body: string,
    variable: 'FFMPEG_PATH' | 'FFPROBE_PATH' = 'FFMPEG_PATH',
  ) => {
    const script = join(dir, variable);
    await writeFile(script, `#!/bin/sh\n${body}\n`);
    await chmod(script, 0o755);
    process.env[variable] = script;
  };

  beforeAll(async () => {
    dir = await mkdtemp(join(tmpdir(), 'media-tool-'));
  });

  afterAll(async () => {
    await rm(dir, { recursive: true, force: true });
  });

  afterEach(() => {
    delete process.env.FFMPEG_PATH;
    delete process.env.FFPROBE_PATH;
  });

  it('runs the tool under the memory limit', async () => {
    await useTool('ulimit -s; ulimit -v; echo "$MALLOC_ARENA_MAX"');

    await expect(runFfmpeg([], { timeoutMs: 5000 })).resolves.toBe(
      `${MEDIA_TOOL_STACK_KIB}\n${MEDIA_TOOL_MEMORY_LIMIT_KIB}\n2\n`,
    );
  });

  it('limits threads for every input and the output, keeping the arguments', async () => {
    await useTool('printf "%s\\n" "$@"');

    const out = await runFfmpeg(['-i', 'a b', '-i', '$(x);y', 'out.mp4'], {
      timeoutMs: 5000,
    });

    expect(out.trimEnd().split('\n')).toEqual([
      '-filter_threads',
      '1',
      '-filter_complex_threads',
      '1',
      '-threads',
      '1',
      '-i',
      'a b',
      '-threads',
      '1',
      '-i',
      '$(x);y',
      '-threads',
      '1',
      'out.mp4',
    ]);
  });

  it('runs ffprobe from its own path, with one thread', async () => {
    await useTool('echo "$@"', 'FFPROBE_PATH');

    await expect(
      runFfmpeg(['file'], { timeoutMs: 5000, binary: 'ffprobe' }),
    ).resolves.toBe('-threads 1 file\n');
  });

  it('kills a run that passes the time limit', async () => {
    await useTool('exec sleep 30');

    await expect(runFfmpeg([], { timeoutMs: 100 })).rejects.toThrow(
      'ffmpeg timed out after 100 ms',
    );
  });

  it('kills a run that passes the output limit', async () => {
    await useTool(`exec head -c ${MEDIA_TOOL_MAX_OUTPUT_BYTES + 1} /dev/zero`);

    await expect(runFfmpeg([], { timeoutMs: 10_000 })).rejects.toThrow(
      'ffmpeg printed too much',
    );
  });

  it('rejects with the end of stderr when the tool fails', async () => {
    await useTool('echo "Cannot allocate memory" >&2; exit 3');

    await expect(runFfmpeg([], { timeoutMs: 5000 })).rejects.toThrow(
      'ffmpeg exited with 3: Cannot allocate memory',
    );
  });

  it('rejects when a signal ends the tool', async () => {
    await useTool('kill -SEGV $$');

    await expect(runFfmpeg([], { timeoutMs: 5000 })).rejects.toThrow(
      'ffmpeg exited with SIGSEGV',
    );
  });

  it('rejects when the tool is not installed', async () => {
    process.env.FFMPEG_PATH = join(dir, 'absent');

    await expect(runFfmpeg([], { timeoutMs: 5000 })).rejects.toThrow(
      'ffmpeg exited with 127',
    );
  });
});
