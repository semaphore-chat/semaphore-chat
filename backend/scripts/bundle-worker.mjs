// Bundles the replay worker (dist/src/worker.js, after `nest build`) and the
// encoder benchmark into single files for the replay worker image, so that
// image carries no node_modules. Output: dist-worker/{worker,encode-bench,
// queue-check}.js,
// and dist-worker/licenses/: the license texts of every npm package in the
// bundles (THIRD_PARTY_LICENSES.txt, from esbuild's metafile) and the legal
// comments esbuild kept (*.LEGAL.txt).
import { build } from 'esbuild';
import { mkdirSync, readdirSync, readFileSync, renameSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';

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

const result = await build({
  entryPoints: {
    worker: 'dist/src/worker.js',
    'encode-bench': 'dist/src/replay-worker/encode-bench.js',
    'queue-check': 'dist/src/replay-worker/queue-check.js',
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
  legalComments: 'external',
  metafile: true,
});

mkdirSync('dist-worker/licenses', { recursive: true });
for (const file of readdirSync('dist-worker')) {
  if (file.endsWith('.LEGAL.txt')) {
    renameSync(join('dist-worker', file), join('dist-worker/licenses', file));
  }
}

// The package root of each bundled input: the path up to the last
// node_modules/<name> (or node_modules/@scope/<name>)
const roots = new Set();
for (const input of Object.keys(result.metafile.inputs)) {
  const match = /^(.*node_modules\/(?:@[^/]+\/)?[^/]+)\//.exec(input);
  if (match) roots.add(resolve(match[1]));
}
/** A markdown README's License section, up to the next heading of its level or above. */
function readmeLicense(text) {
  const lines = text.split('\n');
  const start = lines.findIndex((line) => /^#{1,6}\s*licen[cs]e\b/i.test(line));
  if (start < 0) return '';
  const level = /^#+/.exec(lines[start])[0].length;
  const end = lines.findIndex((line, i) => i > start && /^#+/.test(line) && /^#+/.exec(line)[0].length <= level);
  return lines.slice(start + 1, end < 0 ? undefined : end).join('\n').trim();
}

const LICENSE_FILE = /^(licen[cs]e|copying|notice)([.-].*)?$/i;
const packages = [...roots]
  .map((root) => {
    const pkg = JSON.parse(readFileSync(join(root, 'package.json'), 'utf8'));
    const files = readdirSync(root).filter((file) => LICENSE_FILE.test(file)).sort();
    return { root, pkg, files };
  })
  .sort((a, b) => a.pkg.name.localeCompare(b.pkg.name) || a.root.localeCompare(b.root));
const seen = new Set();
const sections = [];
const missing = [];
for (const { root, pkg, files } of packages) {
  const id = `${pkg.name}@${pkg.version}`;
  if (seen.has(id)) continue;
  seen.add(id);
  const license = typeof pkg.license === 'string' ? pkg.license : JSON.stringify(pkg.license ?? 'UNKNOWN');
  const repo = typeof pkg.repository === 'string' ? pkg.repository : pkg.repository?.url;
  const texts = files.map((file) => `--- ${file} ---\n${readFileSync(join(root, file), 'utf8').trim()}`);
  if (!texts.length) {
    // No license file: the README's License section, where the text is
    const readme = readdirSync(root).find((file) => /^readme(\..*)?$/i.test(file));
    const section = readme && readmeLicense(readFileSync(join(root, readme), 'utf8'));
    if (section) {
      texts.push(`--- ${readme}, License section ---\n${section}`);
    } else {
      missing.push(id);
      texts.push(`(The package ships no license text; its package.json says "${license}".)`);
    }
  }
  sections.push(
    [`${'='.repeat(72)}`, `${pkg.name} ${pkg.version} (${license})${repo ? `\n${repo}` : ''}`, '', ...texts].join('\n'),
  );
}
writeFileSync(
  'dist-worker/licenses/THIRD_PARTY_LICENSES.txt',
  `Third-party npm packages bundled into the replay worker (dist/src/worker.js,\n` +
    `dist/src/encode-bench.js), with their license texts: ${seen.size} packages.\n\n` +
    `${sections.join('\n\n')}\n`,
);
console.log(
  `bundle-worker: ${seen.size} bundled packages, license texts in dist-worker/licenses/THIRD_PARTY_LICENSES.txt` +
    (missing.length ? ` (no license file: ${missing.join(', ')})` : ''),
);
