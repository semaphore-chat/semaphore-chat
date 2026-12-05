// Bundles the replay worker (dist/src/worker.js, after `nest build`) and the
// encoder benchmark into single files for the replay worker image, so that
// image carries no node_modules. Output: dist-worker/{worker,encode-bench}.js
import { build } from 'esbuild';

// Nest loads these optionally (try/require) for features the worker doesn't
// use; left out of the bundle, their require fails and Nest skips them.
const optional = [
  '@nestjs/microservices',
  '@nestjs/microservices/microservices-module',
  '@nestjs/websockets',
  '@nestjs/websockets/socket-module',
  '@nestjs/platform-express',
  '@fastify/static',
  'class-transformer',
  'class-transformer/storage',
  'class-validator',
];

await build({
  entryPoints: {
    worker: 'dist/src/worker.js',
    'encode-bench': 'dist/src/replay-worker/encode-bench.js',
  },
  outdir: 'dist-worker',
  bundle: true,
  platform: 'node',
  target: 'node24',
  format: 'cjs',
  // Nest reads class names (logger contexts, injection tokens)
  keepNames: true,
  external: optional,
  logLevel: 'warning',
  legalComments: 'linked',
});
