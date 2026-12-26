// A small static server for looking at dist/ as it will be hosted: clean addresses, the 404 page
// and the headers of _headers (so a Content-Security-Policy mistake shows here).
import { createServer } from 'node:http';
import { existsSync, readFileSync, statSync } from 'node:fs';
import { extname, join, normalize } from 'node:path';

const root = process.argv[2] ?? 'dist';
const port = Number(process.argv[3] ?? 4321);
const types = { '.html': 'text/html; charset=utf-8', '.css': 'text/css', '.js': 'text/javascript', '.svg': 'image/svg+xml', '.webp': 'image/webp', '.png': 'image/png', '.woff2': 'font/woff2', '.mp4': 'video/mp4', '.webm': 'video/webm', '.xml': 'application/xml', '.txt': 'text/plain; charset=utf-8' };

const rules = [];
for (const line of existsSync(join(root, '_headers')) ? readFileSync(join(root, '_headers'), 'utf8').split('\n') : []) {
  if (line.startsWith('/')) rules.push({ prefix: line.trim().replace(/\*$/, ''), exact: !line.trim().endsWith('*'), headers: {} });
  else if (/^\s+\S+:/.test(line)) {
    const at = line.indexOf(':');
    rules.at(-1).headers[line.slice(0, at).trim()] = line.slice(at + 1).trim();
  }
}

createServer((request, response) => {
  const path = normalize(decodeURIComponent(new URL(request.url, 'http://x').pathname));
  const isFile = (f) => existsSync(f) && statSync(f).isFile();
  let file = [join(root, path), join(root, `${path}.html`), join(root, path, 'index.html')].find(isFile);
  const status = file ? 200 : 404;
  file ??= join(root, '404.html');
  const headers = { 'Content-Type': types[extname(file)] ?? 'application/octet-stream' };
  for (const r of rules) if (r.exact ? path === r.prefix : path.startsWith(r.prefix)) Object.assign(headers, r.headers);
  // http on localhost: a browser must not remember it as https only
  delete headers['Strict-Transport-Security'];
  let body = readFileSync(file);
  let code = status;
  // byte ranges, which a browser needs to jump around in a video
  const range = status === 200 && /^bytes=(\d+)-(\d*)$/.exec(request.headers.range ?? '');
  headers['Accept-Ranges'] = 'bytes';
  if (range) {
    const start = Number(range[1]);
    const end = Math.min(range[2] ? Number(range[2]) : body.length - 1, body.length - 1);
    if (start <= end) {
      code = 206;
      headers['Content-Range'] = `bytes ${start}-${end}/${body.length}`;
      body = body.subarray(start, end + 1);
    }
  }
  response.writeHead(code, headers);
  response.end(body);
}).listen(port, () => console.log(`serving ${root} on http://localhost:${port}`));
