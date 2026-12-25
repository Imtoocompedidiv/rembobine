// Draws the terminal as it was at any step, with what came after in grey.

import { h, reducedMotion } from './dom.js';
import { BOLD, COLUMNS, DIM, INVERSE, Screen, UNDERLINE } from './terminal.js';

const FUTURE = 1 << 15;
const NEXT = 1 << 14;

export class Console {
  // `choose` receives the index of a clicked character, `point` that of the
  // character under the mouse, or null.
  constructor(sheet, { choose, point }) {
    this.sheet = sheet;
    this.rows = sheet.querySelector('#rows');
    this.hover = sheet.querySelector('#hover');
    this.now = new Screen();
    this.last = new Screen();
    this.bytes = new Uint8Array(1 << 16);
    this.steps = new Float64Array(1 << 16);
    this.length = 0;
    this.shown = 0;
    this.drawn = [];
    this.listen(choose, point);
  }

  // Replaces everything from the `from`-th character on.
  receive({ from, bytes, steps }) {
    const length = from + bytes.length;
    if (length > this.bytes.length) {
      const grow = (old) => {
        const larger = new old.constructor(Math.max(length, old.length * 2));
        larger.set(old);
        return larger;
      };
      this.bytes = grow(this.bytes);
      this.steps = grow(this.steps);
    }
    if (from < this.length) {
      this.last.forget(from);
      this.now.forget(from);
    }
    this.bytes.set(bytes, from);
    this.steps.set(steps, from);
    this.length = length;
  }

  // Number of characters sent before a step.
  sentBefore(step) {
    let low = 0;
    let high = this.length;
    while (low < high) {
      const middle = (low + high) >> 1;
      if (this.steps[middle] < step) low = middle + 1;
      else high = middle;
    }
    return low;
  }

  // Index of the first character of the last occurrence of a text.
  find(text, before = this.length) {
    const wanted = new TextEncoder().encode(text);
    for (let at = before - wanted.length; at >= 0; at -= 1) {
      if (wanted.every((byte, i) => this.bytes[at + i] === byte)) return at;
    }
    return -1;
  }

  endsWith(text) {
    return this.find(text) === this.length - text.length;
  }

  // --- Drawing -------------------------------------------------------------

  // Shows the terminal at a step. `inspecting` marks the next character.
  draw(step, { inspecting, follow }) {
    const { sheet, now, last } = this;
    const atBottom = sheet.scrollHeight - sheet.scrollTop - sheet.clientHeight < 40;
    this.shown = this.sentBefore(step);
    now.show(this.bytes, this.shown);
    last.show(this.bytes, this.length);

    const cursor = now.cursorHidden ? -1 : now.top + now.y;
    const used = Math.max(lastUsed(now), lastUsed(last), now.top + now.y) + 1;
    for (let y = 0; y < used; y += 1) {
      this.drawRow(y, inspecting, y === cursor && !inspecting);
    }
    while (this.rows.childElementCount > used) this.rows.lastElementChild.remove();
    this.drawn.length = used;

    if (follow && atBottom) sheet.scrollTop = sheet.scrollHeight;
  }

  drawRow(y, inspecting, hasCursor) {
    const { shown } = this;
    const row = this.now.rows[y];
    const later = this.last.rows[y];
    const cells = new Array(COLUMNS);
    // A later screen that overwrote this row has nothing to add to it.
    const same = later && (!row || row.sources.every((source, x) => !source || later.sources[x] === source));
    let end = 0;
    for (let x = 0; x < COLUMNS; x += 1) {
      let code = row ? row.codes[x] : 32;
      let style = row ? row.styles[x] : 0;
      if (same && later.sources[x] > shown) {
        code = later.codes[x];
        style = later.styles[x] | FUTURE;
        if (inspecting && later.sources[x] === shown + 1) style |= NEXT;
      } else if (hasCursor && x === this.now.x) {
        style |= NEXT;
      }
      if (code !== 32 || style !== 0) end = x + 1;
      cells[x] = [code, style];
    }

    let signature = '';
    for (let x = 0; x < end; x += 1) signature += String.fromCodePoint(cells[x][0], cells[x][1] + 0x10000);
    if (this.drawn[y] === signature && this.rows.children[y]) return;
    this.drawn[y] = signature;

    const runs = [];
    for (let x = 0; x < end; ) {
      const style = cells[x][1];
      let text = '';
      while (x < end && cells[x][1] === style) {
        text += String.fromCodePoint(cells[x][0]);
        x += 1;
      }
      runs.push(style === 0 ? text : h('span', { class: classes(style) }, text));
    }
    const line = h('div', {}, ...(runs.length ? runs : [' ']));
    const old = this.rows.children[y];
    if (old) old.replaceWith(line);
    else this.rows.append(line);
  }

  // Scrolls so that the next character to be sent is in view.
  reveal() {
    const mark = this.rows.querySelector('.next') ?? this.rows.children[this.now.top + this.now.y];
    if (!mark) return;
    const { sheet } = this;
    const frame = sheet.getBoundingClientRect();
    const box = mark.getBoundingClientRect();
    const margin = Math.min(72, frame.height / 4);
    let move = 0;
    if (box.top < frame.top + margin) move = box.top - frame.top - margin;
    else if (box.bottom > frame.bottom - margin) move = box.bottom - frame.bottom + margin;
    if (move) sheet.scrollBy({ top: move, behavior: reducedMotion() ? 'instant' : 'smooth' });
  }

  toBottom() {
    this.sheet.scrollTop = this.sheet.scrollHeight;
  }

  // --- Pointing ------------------------------------------------------------

  measure() {
    const probe = h('span', { class: 'probe' }, 'x'.repeat(50));
    this.rows.append(probe);
    const { width, height } = probe.getBoundingClientRect();
    probe.remove();
    return { width: width / 50, height };
  }

  // Row, column and character index under the pointer. Beyond the end of a
  // line, its last character.
  characterAt(event) {
    const line = event.target.closest?.('#rows > div');
    if (!line) return null;
    const y = Array.prototype.indexOf.call(this.rows.children, line);
    const box = line.getBoundingClientRect();
    const cell = this.measure();
    // Narrow screens fold long rows.
    const perLine = Math.max(1, Math.floor(box.width / cell.width + 0.01));
    const fold = Math.floor((event.clientY - box.top) / cell.height);
    let x = fold * perLine + Math.floor((event.clientX - box.left) / cell.width);
    const index = (at) => {
      const now = this.now.rows[y]?.sources[at] ?? 0;
      const later = this.last.rows[y]?.sources[at] ?? 0;
      return (now || later) - 1;
    };
    x = Math.min(x, COLUMNS - 1);
    while (x >= 0 && index(x) < 0) x -= 1;
    if (x < 0) return null;
    return {
      index: index(x),
      left: (x % perLine) * cell.width + line.offsetLeft,
      top: Math.floor(x / perLine) * cell.height + line.offsetTop,
      ...cell,
    };
  }

  listen(choose, point) {
    const { sheet, hover } = this;
    sheet.addEventListener('pointermove', (event) => {
      const at = event.pointerType === 'mouse' ? this.characterAt(event) : null;
      hover.hidden = !at;
      point(at && at.index);
      if (!at) return;
      hover.style.translate = `${at.left}px ${at.top}px`;
      hover.style.width = `${at.width}px`;
      hover.style.height = `${at.height}px`;
    });
    sheet.addEventListener('pointerleave', () => {
      hover.hidden = true;
      point(null);
    });
    hover.hidden = true;
    sheet.addEventListener('click', (event) => {
      // Selecting text must stay possible.
      if (!getSelection().isCollapsed) return;
      const at = this.characterAt(event);
      if (at) choose(at.index);
    });
  }
}

function lastUsed(screen) {
  let y = screen.rows.length - 1;
  while (y > 0 && !screen.rows[y].sources.some((source) => source)) y -= 1;
  return y;
}

function classes(style) {
  const names = [];
  if (style & FUTURE) names.push('future');
  if (style & NEXT) names.push('next');
  if (style & BOLD) names.push('bold');
  if (style & DIM) names.push('dim');
  if (style & UNDERLINE) names.push('underline');
  if (style & INVERSE) names.push('inverse');
  if (style & 0x0f) names.push(`ink${(style & 0x0f) - 1}`);
  if (style & 0xf0) names.push(`paper${((style & 0xf0) >> 4) - 1}`);
  return names.join(' ');
}

// Bytes a key press sends to a terminal, or null if it is not for the guest.
export function keyBytes(event) {
  const { key, ctrlKey, altKey, metaKey } = event;
  const special = {
    Enter: '\r',
    Backspace: '\x7f',
    Tab: '\t',
    Escape: '\x1b',
    ArrowUp: '\x1b[A',
    ArrowDown: '\x1b[B',
    ArrowRight: '\x1b[C',
    ArrowLeft: '\x1b[D',
    Home: '\x1b[H',
    End: '\x1b[F',
    Delete: '\x1b[3~',
    PageUp: '\x1b[5~',
    PageDown: '\x1b[6~',
  };
  let text = null;
  if (metaKey) return null;
  if (ctrlKey && !altKey) {
    // Leave the browser its own shortcuts, apart from the terminal's.
    if (/^[a-z]$/.test(key) && !event.shiftKey && !'rtnwvl'.includes(key)) {
      text = String.fromCharCode(key.charCodeAt(0) - 96);
    }
    if (key === 'l') text = '\x0c';
  } else if (special[key]) text = special[key];
  else if ([...key].length === 1) text = key;
  return text === null ? null : new TextEncoder().encode(text);
}
