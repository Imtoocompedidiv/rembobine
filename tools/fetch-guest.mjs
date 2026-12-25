// Fetches the guest image from its GitHub release, checks it against the sums
// in this repository, and prepares what the tests and the page need.
//
//   node tools/fetch-guest.mjs            the release named below
//   node tools/fetch-guest.mjs <folder>   files built or downloaded elsewhere
//
// target/guest/   kernel, initramfs and symbols, ready for the native tests
// web/guest/      the same, compressed, for the page

import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { copyFileSync, existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { gunzipSync, gzipSync } from 'node:zlib';

const REPOSITORY = 'Imtoocompedidiv/rembobine';
const RELEASE = 'guest-1';
const FILES = ['linux.gz', 'initramfs.gz', 'elf.tar.xz', 'riscv-tests.tar.xz'];

const root = fileURLToPath(new URL('..', import.meta.url));
const guest = join(root, 'target', 'guest');
const page = join(root, 'web', 'guest');
const [given] = process.argv.slice(2);

const sha256 = (path) => createHash('sha256').update(readFileSync(path)).digest('hex');

async function download(name, path) {
  const url = `https://github.com/${REPOSITORY}/releases/download/${RELEASE}/${name}`;
  const response = await fetch(url);
  if (response.ok) {
    writeFileSync(path, Buffer.from(await response.arrayBuffer()));
    return;
  }
  // A private fork answers 404 to strangers; gh knows who is asking.
  const order = ['release', 'download', RELEASE, '-R', REPOSITORY, '-p', name, '-O', path, '--clobber'];
  execFileSync('gh', order, { stdio: 'inherit' });
}

mkdirSync(guest, { recursive: true });
mkdirSync(page, { recursive: true });

const sums = new Map(
  readFileSync(join(root, 'guest', 'SHA256SUMS'), 'utf8')
    .trim()
    .split('\n')
    .map((line) => line.split(/\s+/).reverse()),
);

for (const name of FILES) {
  const path = join(guest, name);
  if (given) {
    copyFileSync(join(given, name), path);
    continue;
  }
  if (existsSync(path) && sha256(path) === sums.get(name)) continue;
  await download(name, path);
  if (sha256(path) !== sums.get(name)) throw new Error(`${name} does not match guest/SHA256SUMS`);
}

for (const name of ['elf.tar.xz', 'riscv-tests.tar.xz']) {
  rmSync(join(guest, name.replace('.tar.xz', '')), { recursive: true, force: true });
  execFileSync('tar', ['-xJf', name], { cwd: guest, stdio: 'inherit' });
}

const programs = ['linux', 'busybox', 'ledger', 'guess'];
const symbols = join(guest, 'symbols');
const pack = ['run', '--release', '-q', '-p', 'rembobine-symbols', '--', symbols];
execFileSync('cargo', [...pack, ...programs.map((name) => `${name}=${join(guest, 'elf', name)}`)], {
  cwd: root,
  stdio: 'inherit',
});

const delivered = {
  linux: readFileSync(join(guest, 'linux.gz')),
  initramfs: readFileSync(join(guest, 'initramfs.gz')),
  symbols: gzipSync(readFileSync(symbols), { level: 9 }),
};
writeFileSync(join(guest, 'linux'), gunzipSync(delivered.linux));
writeFileSync(join(guest, 'initramfs'), gunzipSync(delivered.initramfs));
// Servers may not say how long a file is, so the page is told in advance.
const sizes = {};
for (const [name, bytes] of Object.entries(delivered)) {
  writeFileSync(join(page, `${name}.gz`), bytes);
  sizes[name] = bytes.length;
}
writeFileSync(join(page, 'sizes.json'), `${JSON.stringify(sizes)}\n`);
// The page shows the source of the example programs beside their code.
for (const name of ['ledger.c', 'guess.c']) {
  copyFileSync(join(root, 'guest', 'programs', name), join(page, name));
}
