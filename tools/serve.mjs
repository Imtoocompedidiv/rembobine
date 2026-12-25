// Serves the page as GitHub Pages will: static files under /rembobine/.
//
//   node tools/serve.mjs [port]

import { createReadStream, statSync } from 'node:fs';
import { createServer } from 'node:http';
import { extname, join, normalize } from 'node:path';
import { fileURLToPath } from 'node:url';

const BASE = '/rembobine/';
const root = fileURLToPath(new URL('../web', import.meta.url));

const types = {
  '.html': 'text/html; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.js': 'text/javascript; charset=utf-8',
  '.svg': 'image/svg+xml',
  '.png': 'image/png',
  '.wasm': 'application/wasm',
  '.woff2': 'font/woff2',
  '.gz': 'application/gzip',
  '.c': 'text/plain; charset=utf-8',
};

export function serve(port) {
  const server = createServer((request, response) => {
    const { pathname } = new URL(request.url, 'http://localhost');
    if (!pathname.startsWith(BASE)) {
      response.writeHead(302, { location: BASE }).end();
      return;
    }
    const name = normalize(decodeURIComponent(pathname.slice(BASE.length))) || 'index.html';
    const path = join(root, name === '.' ? 'index.html' : name);
    let file;
    try {
      file = statSync(path);
    } catch {
      file = null;
    }
    if (name.startsWith('..') || !file?.isFile()) {
      response.writeHead(404, { 'content-type': 'text/plain' }).end('not found');
      return;
    }
    response.writeHead(200, {
      'content-type': types[extname(path)] ?? 'application/octet-stream',
      'content-length': file.size,
      'cache-control': 'no-store',
    });
    createReadStream(path).pipe(response);
  });
  return new Promise((resolve) => server.listen(port, '127.0.0.1', () => resolve(server)));
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const port = Number(process.argv[2] ?? 4710);
  await serve(port);
  console.log(`http://localhost:${port}${BASE}`);
}
