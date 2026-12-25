import assert from 'node:assert/strict';
import { test } from 'node:test';
import { COLUMNS, ROWS, Screen, text } from '../web/terminal.js';

const encode = (string) => new TextEncoder().encode(string);
const show = (string) => {
  const screen = new Screen();
  const bytes = encode(string);
  screen.show(bytes, bytes.length);
  return screen;
};

test('text, carriage returns, tabs and backspaces', () => {
  assert.equal(text(show('one\r\ntwo\tx\r\nabc\b\bX')), 'one\ntwo     x\naXc');
});

test('long lines wrap, and only when another character follows', () => {
  const full = 'x'.repeat(COLUMNS);
  assert.equal(text(show(`${full}\r\ny`)), `${full}\ny`);
  assert.equal(text(show(`${full}y`)), `${full}\ny`);
});

test('scrolled rows stay in the document', () => {
  const lines = Array.from({ length: ROWS + 10 }, (_, i) => `line ${i}`);
  const screen = show(lines.join('\r\n'));
  assert.equal(text(screen), lines.join('\n'));
  assert.equal(screen.top, 10);
});

test('erasing, positioning, inserting and deleting', () => {
  assert.equal(text(show('hello\x1b[2D\x1b[K')), 'hel');
  assert.equal(text(show('a\r\nb\r\nc\x1b[2;1H\x1b[M')), 'a\nc');
  assert.equal(text(show('a\r\nc\x1b[2;1H\x1b[Lb')), 'a\nb\nc');
  assert.equal(text(show('abcd\x1b[3D\x1b[2P')), 'ad');
  assert.equal(text(show('ad\x1b[1D\x1b[2@bc')), 'abcd');
  assert.equal(text(show('x\x1b[2J\x1b[Hy')), 'y');
});

test('colours and UTF-8', () => {
  const screen = show('\x1b[1;34mdir\x1b[m é└');
  assert.equal(text(screen), 'dir é└');
  assert.equal(screen.rows[0].styles[0], (1 << 8) | 5);
  assert.equal(screen.rows[0].styles[4], 0);
});

test('each cell remembers the byte that wrote it', () => {
  const screen = show('ab\r\n\x1b[31mc');
  assert.deepEqual([...screen.rows[0].sources.slice(0, 3)], [1, 2, 0]);
  assert.equal(screen.rows[1].sources[0], 10);
});

test('any earlier state can be shown again', () => {
  let seed = 7;
  const random = (n) => {
    seed = (seed * 1103515245 + 12345) & 0x7fffffff;
    return seed % n;
  };
  const pieces = ['word ', '\r\n', '\x1b[A', '\x1b[2K', '\x1b[31m', '\x1b[m', '\b', '\x1b[5;10H', '\x1b[3;20r', '\x1b[L', 'é'];
  const bytes = encode(Array.from({ length: 9000 }, () => pieces[random(pieces.length)]).join(''));
  const picture = (screen) => JSON.stringify([text(screen), screen.x, screen.y, screen.top, screen.style]);

  const travelling = new Screen();
  travelling.show(bytes, bytes.length);
  for (let i = 0; i < 40; i += 1) {
    const count = random(bytes.length);
    travelling.show(bytes, count);
    const fresh = new Screen();
    fresh.show(bytes, count);
    assert.equal(picture(travelling), picture(fresh), `after ${count} bytes`);
  }
});
