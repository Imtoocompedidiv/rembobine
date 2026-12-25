import assert from 'node:assert/strict';
import { test } from 'node:test';
import { decode, encode } from '../web/link.js';

test('a link carries the session up to its instant', () => {
  const script = { steps: [90_000_001, 90_000_001, 2 ** 40, 2 ** 41], bytes: [0x6c, 0x0d, 0xc3, 0x41] };
  const link = encode({ script, step: 2 ** 40 + 5, digest: '0123456789abcdef' });
  assert.match(link, /^#[\w.-]+$/);
  assert.deepEqual(decode(link), {
    step: 2 ** 40 + 5,
    digest: '01234567',
    // The last key was pressed after that instant.
    script: { steps: script.steps.slice(0, 3), bytes: script.bytes.slice(0, 3) },
  });
});

test('anything else is not a link', () => {
  for (const hash of ['', '#', '#about', '#2.abc.0.', '#1.abc.01234567.***']) assert.equal(decode(hash), null);
});
