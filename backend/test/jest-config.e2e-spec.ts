/**
 * The e2e runs' own memory. V8 ends a process as "out of memory" once its live
 * heap stays over 80% of the limit and collecting takes too much of its time,
 * so a worker near that line dies on a busy machine only. ts-jest's type
 * checker over the whole backend took a worker there before its first test.
 */
import { readFileSync } from 'fs';
import * as path from 'path';
import tsJest from 'ts-jest';
import { getHeapStatistics } from 'v8';

const MB = 1024 * 1024;

interface Config {
  workerIdleMemoryLimit: string;
  transform: Record<string, [string, { tsconfig: string }]>;
}

describe('Jest configuration (e2e)', () => {
  const config = JSON.parse(
    readFileSync(path.join(__dirname, 'jest-e2e.json'), 'utf8'),
  ) as Config;

  it('compiles the app without holding a type checker', () => {
    const [[, options]] = Object.values(config.transform);
    const transformer = tsJest.createTransformer({
      ...options,
      tsconfig: options.tsconfig.replace('<rootDir>', __dirname),
    });
    const file = path.join(__dirname, '../src/app.module.ts');
    const before = process.memoryUsage().heapUsed;

    const { code } = transformer.process(readFileSync(file, 'utf8'), file, {
      config: {
        cwd: path.join(__dirname, '..'),
        rootDir: __dirname,
        globals: {},
        moduleFileExtensions: ['js', 'json', 'ts'],
        testMatch: [],
        testRegex: [],
        transform: [],
        transformIgnorePatterns: [],
      },
      supportsStaticESM: false,
      transformerConfig: {},
      cacheFS: new Map(),
    } as never);

    expect(code).toContain('AppModule');
    expect((process.memoryUsage().heapUsed - before) / MB).toBeLessThan(300);
  });

  it('replaces a worker well before its heap is too full', () => {
    const limit = /^(\d+)GB$/.exec(config.workerIdleMemoryLimit);
    const idle = Number(limit?.[1]) * 1000 ** 3;
    // A suite on top of what the earlier ones left may take this much
    const suite = 400 * MB;
    expect(idle + suite).toBeLessThan(
      0.8 * getHeapStatistics().heap_size_limit,
    );
  });
});
