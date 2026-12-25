// The console as a document in which every character knows when it was sent.
//
// A Screen interprets the bytes the machine sent. Each cell keeps the index of
// the byte that put it there, and through it the step of the machine. The
// screen can be asked for its state after any number of bytes, which is how the
// page shows the terminal as it was at any instant.

export const COLUMNS = 80;
export const ROWS = 24;

const BLANK = 32;
const CHECKPOINT = 4096;

export const BOLD = 1 << 8;
export const INVERSE = 1 << 9;
export const DIM = 1 << 10;
export const UNDERLINE = 1 << 11;
// Low byte of a style: foreground + 1 in the low nibble, background + 1 above;
// zero for the default colour. Bright colours use bits 12 and 13.
const BRIGHT = 1 << 12;
const BRIGHT_BACKGROUND = 1 << 13;

const blankRow = () => ({
  codes: new Uint32Array(COLUMNS).fill(BLANK),
  styles: new Uint16Array(COLUMNS),
  // Byte index + 1; zero where nothing was ever written.
  sources: new Uint32Array(COLUMNS),
});

const copyRow = (row) => ({
  codes: row.codes.slice(),
  styles: row.styles.slice(),
  sources: row.sources.slice(),
});

export class Screen {
  constructor() {
    this.checkpoints = [];
    this.reset();
  }

  reset() {
    // Rows above `top` have scrolled out and never change again.
    this.rows = Array.from({ length: ROWS }, blankRow);
    this.top = 0;
    this.x = 0;
    this.y = 0;
    this.style = 0;
    this.wrapped = false;
    this.margins = [0, ROWS - 1];
    this.saved = [0, 0, 0];
    this.state = ground;
    this.parameters = '';
    this.pending = 0;
    this.code = 0;
    this.cursorHidden = false;
    this.count = 0;
  }

  // Brings the screen to its state after the first `count` of `bytes`.
  show(bytes, count) {
    if (count < this.count) {
      while (this.checkpoints.length && this.checkpoints.at(-1).count > count) this.checkpoints.pop();
      const checkpoint = this.checkpoints.at(-1);
      if (checkpoint) this.restore(checkpoint);
      else this.reset();
    }
    while (this.count < count) {
      if (this.count % CHECKPOINT === 0 && this.count > (this.checkpoints.at(-1)?.count ?? 0)) {
        this.checkpoints.push(this.checkpoint());
      }
      this.source = this.count + 1;
      this.count += 1;
      this.state(this, bytes[this.count - 1]);
    }
  }

  // Forgets checkpoints past the first `count` bytes, when what follows them
  // is replaced by another take.
  forget(count) {
    if (this.count > count) this.show([], count);
    this.checkpoints = this.checkpoints.filter((checkpoint) => checkpoint.count <= count);
  }

  checkpoint() {
    const { rows, checkpoints, ...rest } = this;
    return {
      ...rest,
      margins: [...this.margins],
      saved: [...this.saved],
      live: rows.slice(this.top).map(copyRow),
    };
  }

  restore({ live, ...rest }) {
    Object.assign(this, rest, { margins: [...rest.margins], saved: [...rest.saved] });
    this.rows.length = this.top;
    this.rows.push(...live.map(copyRow));
  }

  // --- Drawing -----------------------------------------------------------

  row(y = this.y) {
    return this.rows[this.top + y];
  }

  put(code) {
    if (this.wrapped) {
      this.x = 0;
      this.lineFeed();
    }
    const row = this.row();
    row.codes[this.x] = code;
    row.styles[this.x] = this.style;
    row.sources[this.x] = this.source;
    this.wrapped = this.x === COLUMNS - 1;
    if (!this.wrapped) this.x += 1;
  }

  lineFeed() {
    this.wrapped = false;
    if (this.y === this.margins[1]) this.scrollUp(1);
    else if (this.y < ROWS - 1) this.y += 1;
  }

  scrollUp(count) {
    const [first, last] = this.margins;
    for (let i = 0; i < count; i += 1) {
      if (first === 0 && last === ROWS - 1) {
        this.top += 1;
        this.rows.push(blankRow());
      } else {
        this.rows.splice(this.top + first, 1);
        this.rows.splice(this.top + last, 0, blankRow());
      }
    }
  }

  scrollDown(count) {
    const [first, last] = this.margins;
    for (let i = 0; i < count; i += 1) {
      this.rows.splice(this.top + last, 1);
      this.rows.splice(this.top + first, 0, blankRow());
    }
  }

  erase(row, from, to) {
    row.codes.fill(BLANK, from, to);
    row.styles.fill(0, from, to);
    row.sources.fill(0, from, to);
  }

  moveTo(x, y) {
    this.x = Math.max(0, Math.min(COLUMNS - 1, x));
    this.y = Math.max(0, Math.min(ROWS - 1, y));
    this.wrapped = false;
  }

  control(final) {
    const numbers = this.parameters.replace(/^[?>=]/, '').split(';').map((n) => parseInt(n, 10) || 0);
    const n = Math.max(1, numbers[0]);
    const { x, y } = this;
    switch (final) {
      case 'A': return this.moveTo(x, y - n);
      case 'B': case 'e': return this.moveTo(x, y + n);
      case 'C': case 'a': return this.moveTo(x + n, y);
      case 'D': return this.moveTo(x - n, y);
      case 'E': return this.moveTo(0, y + n);
      case 'F': return this.moveTo(0, y - n);
      case 'G': case '`': return this.moveTo(n - 1, y);
      case 'd': return this.moveTo(x, n - 1);
      case 'H': case 'f': return this.moveTo(Math.max(1, numbers[1] || 1) - 1, n - 1);
      case 'J': {
        const [from, to] = [[y + 1, ROWS], [0, y], [0, ROWS], [0, ROWS]][numbers[0]] ?? [0, 0];
        for (let line = from; line < to; line += 1) this.erase(this.row(line), 0, COLUMNS);
        if (numbers[0] === 0) this.erase(this.row(), x, COLUMNS);
        if (numbers[0] === 1) this.erase(this.row(), 0, x + 1);
        return undefined;
      }
      case 'K': {
        const [from, to] = [[x, COLUMNS], [0, x + 1], [0, COLUMNS]][numbers[0]] ?? [0, 0];
        return this.erase(this.row(), from, to);
      }
      case 'X': return this.erase(this.row(), x, Math.min(COLUMNS, x + n));
      case 'P': case '@': return this.shift(final === 'P' ? n : -n);
      case 'L': case 'M': {
        const margins = this.margins;
        if (y < margins[0] || y > margins[1]) return undefined;
        this.margins = [y, margins[1]];
        if (final === 'L') this.scrollDown(Math.min(n, ROWS));
        else this.scrollRegionUp(Math.min(n, ROWS));
        this.margins = margins;
        return undefined;
      }
      case 'S': return this.scrollUp(Math.min(n, ROWS));
      case 'T': return this.scrollDown(Math.min(n, ROWS));
      case 'm': return this.setStyle(numbers);
      case 'r': {
        const last = numbers[1] || ROWS;
        if (n < last && last <= ROWS) this.margins = [n - 1, last - 1];
        return this.moveTo(0, 0);
      }
      case 's': this.saved = [x, y, this.style]; return undefined;
      case 'u': [this.x, this.y, this.style] = this.saved; return undefined;
      case 'h': case 'l':
        if (this.parameters === '?25') this.cursorHidden = final === 'l';
        return undefined;
      default: return undefined;
    }
  }

  // Deleting lines at the top of the screen must not feed the scrollback.
  scrollRegionUp(count) {
    const [first, last] = this.margins;
    for (let i = 0; i < count; i += 1) {
      this.rows.splice(this.top + first, 1);
      this.rows.splice(this.top + last, 0, blankRow());
    }
  }

  shift(count) {
    const row = this.row();
    const { x } = this;
    for (const cells of [row.codes, row.styles, row.sources]) {
      if (count > 0) cells.copyWithin(x, x + count);
      else cells.copyWithin(x - count, x);
    }
    if (count > 0) this.erase(row, Math.max(x, COLUMNS - count), COLUMNS);
    else this.erase(row, x, Math.min(COLUMNS, x - count));
  }

  setStyle(numbers) {
    for (let i = 0; i < numbers.length; i += 1) {
      const n = numbers[i];
      const colour = n % 10;
      if (n === 0) this.style = 0;
      else if (n === 1) this.style |= BOLD;
      else if (n === 2) this.style |= DIM;
      else if (n === 4) this.style |= UNDERLINE;
      else if (n === 7) this.style |= INVERSE;
      else if (n === 22) this.style &= ~(BOLD | DIM);
      else if (n === 24) this.style &= ~UNDERLINE;
      else if (n === 27) this.style &= ~INVERSE;
      else if (n >= 30 && n <= 37) this.style = (this.style & ~(0x0f | BRIGHT)) | (colour + 1);
      else if (n === 39) this.style &= ~(0x0f | BRIGHT);
      else if (n >= 40 && n <= 47) this.style = (this.style & ~(0xf0 | BRIGHT_BACKGROUND)) | ((colour + 1) << 4);
      else if (n === 49) this.style &= ~(0xf0 | BRIGHT_BACKGROUND);
      else if (n >= 90 && n <= 97) this.style = (this.style & ~0x0f) | (colour + 1) | BRIGHT;
      else if (n >= 100 && n <= 107) this.style = (this.style & ~0xf0) | ((colour + 1) << 4) | BRIGHT_BACKGROUND;
      else if (n === 38 || n === 48) i += numbers[i + 1] === 5 ? 2 : 4;
    }
  }
}

// --- Parser states ---------------------------------------------------------

function ground(screen, byte) {
  if (screen.pending > 0 && (byte & 0xc0) === 0x80) {
    screen.code = (screen.code << 6) | (byte & 0x3f);
    screen.pending -= 1;
    if (screen.pending === 0) screen.put(screen.code);
    return;
  }
  screen.pending = 0;
  if (byte >= 0x20 && byte < 0x7f) screen.put(byte);
  else if (byte === 0x0a) screen.lineFeed();
  else if (byte === 0x0d) screen.moveTo(0, screen.y);
  else if (byte === 0x08) screen.moveTo(screen.x - 1, screen.y);
  else if (byte === 0x09) screen.moveTo((screen.x | 7) + 1, screen.y);
  else if (byte === 0x1b) screen.state = escape;
  else if (byte >= 0xc0) {
    screen.pending = byte >= 0xf0 ? 3 : byte >= 0xe0 ? 2 : 1;
    screen.code = byte & (0x3f >> screen.pending);
  }
}

function escape(screen, byte) {
  screen.state = ground;
  const letter = String.fromCharCode(byte);
  if (letter === '[') {
    screen.parameters = '';
    screen.state = sequence;
  } else if (letter === ']') screen.state = title;
  else if ('()*+#%'.includes(letter)) screen.state = ignoreOne;
  else if (letter === '7') screen.saved = [screen.x, screen.y, screen.style];
  else if (letter === '8') [screen.x, screen.y, screen.style] = screen.saved;
  else if (letter === 'D') screen.lineFeed();
  else if (letter === 'E') {
    screen.x = 0;
    screen.lineFeed();
  } else if (letter === 'M') {
    if (screen.y === screen.margins[0]) screen.scrollDown(1);
    else screen.moveTo(screen.x, screen.y - 1);
  } else if (letter === 'c') {
    for (let y = 0; y < ROWS; y += 1) screen.erase(screen.row(y), 0, COLUMNS);
    screen.moveTo(0, 0);
    screen.style = 0;
    screen.margins = [0, ROWS - 1];
  }
}

function sequence(screen, byte) {
  if (byte >= 0x40 && byte < 0x7f) {
    screen.state = ground;
    screen.control(String.fromCharCode(byte));
  } else if (byte >= 0x20 && byte < 0x40) screen.parameters += String.fromCharCode(byte);
  else ground(screen, byte);
}

function title(screen, byte) {
  if (byte === 0x07) screen.state = ground;
  else if (byte === 0x1b) screen.state = ignoreOne;
}

function ignoreOne(screen) {
  screen.state = ground;
}

// Plain text of a screen, without trailing blanks.
export function text(screen) {
  return screen.rows
    .map((row) => String.fromCodePoint(...row.codes).trimEnd())
    .join('\n')
    .trimEnd();
}
