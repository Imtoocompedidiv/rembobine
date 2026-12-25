// The whole life of the machine as a strip of tape. Its height at any point is
// the memory written there; the light part is the share of ordinary programs,
// the dark part the kernel's. Above it, what was typed is noted where it was
// typed; takes that left the current one lie below.

const LANE = 12;
const LANES = 4;
const EDGE = 16;
const NOTES = 16;
// Blank tape shown when the machine starts, in steps.
const SHORTEST = 24e6;

export class Tape {
  get band() {
    return this.width < 700 ? 40 : 60;
  }

  // `travel(step, take)` is called while the visitor drags.
  constructor(element, { travel }) {
    this.element = element;
    this.canvas = element.querySelector('canvas');
    this.travel = travel;
    this.epochs = [];
    this.takes = [{ start: 0, end: 0 }];
    this.current = 0;
    this.typed = [];
    this.notes = [];
    this.step = 0;
    this.end = 0;
    this.epoch = 1;
    this.span = SHORTEST;
    this.pointer = null;
    new ResizeObserver(() => this.draw()).observe(element);
    this.listen();
  }

  receive({ takes, activity, typed, end }) {
    const { current } = takes;
    this.takes = takes.takes;
    this.current = current;
    this.epoch = takes.epoch;
    this.typed = typed.steps;
    this.notes = notes(typed);
    this.end = end;
    const known = this.epochs[current] ?? [];
    known.length = activity.from * 2;
    known.push(...activity.bytes);
    this.epochs[current] = known;
    const longest = Math.max(...this.takes.map((take) => take.end));
    while (longest > this.span * 0.94) this.span *= 1.3;
  }

  // The stretches of tape that make up a take, oldest first.
  lineage(take) {
    const stretches = [];
    let to = this.takes[take].end;
    for (let at = take; at !== undefined; at = this.takes[at].parent) {
      stretches.unshift({ take: at, from: this.takes[at].start, to });
      to = this.takes[at].start;
    }
    return stretches;
  }

  // Lines of the other takes: each on the first lane that has room.
  lanes() {
    const onTape = new Set(this.lineage(this.current).map((stretch) => stretch.take));
    const lanes = [];
    this.takes.forEach(({ start, end }, take) => {
      let from = start;
      if (onTape.has(take)) {
        // What follows the point where the current take left it.
        const next = this.lineage(this.current).find((s) => this.takes[s.take].parent === take);
        if (!next) return;
        from = next.from;
      }
      if (end <= from) return;
      let lane = lanes.findIndex((busy) => busy.every((s) => s.to < from || s.from > end));
      if (lane < 0) lane = lanes.push([]) - 1;
      lanes[lane].push({ take, from, to: end });
    });
    return lanes.slice(0, LANES);
  }

  // --- Drawing -------------------------------------------------------------

  x(step) {
    return EDGE + (step / this.span) * (this.width - 2 * EDGE);
  }

  draw() {
    const { canvas, element } = this;
    this.width = element.clientWidth;
    const BAND = this.band;
    const lanes = this.lanes();
    this.laneList = lanes;
    const height = NOTES + BAND + 14 + (lanes.length ? lanes.length * LANE + 2 : 0);
    const ratio = devicePixelRatio || 1;
    if (canvas.width !== Math.round(this.width * ratio) || canvas.height !== Math.round(height * ratio)) {
      canvas.width = Math.round(this.width * ratio);
      canvas.height = Math.round(height * ratio);
      canvas.style.height = `${height}px`;
    }
    const colours = getComputedStyle(element);
    const colour = (name) => colours.getPropertyValue(name).trim();
    const paint = canvas.getContext('2d');
    paint.setTransform(ratio, 0, 0, ratio, 0, 0);
    paint.clearRect(0, 0, this.width, height);

    const top = NOTES + 8;
    const endX = this.x(this.end);
    // Blank tape first, then what has been recorded.
    paint.fillStyle = colour('--tape-blank');
    paint.fillRect(0, top, this.width, BAND);
    paint.fillStyle = colour('--tape');
    paint.fillRect(0, top, endX, BAND);
    this.drawActivity(paint, top, colour('--tape-kernel'), colour('--tape-user'));

    // The future of the present take, already recorded.
    const headX = Math.round(this.x(this.step));
    if (endX > headX) {
      paint.fillStyle = colour('--tape-veil');
      paint.fillRect(headX, top, endX - headX, BAND);
    }

    // Splices, where the current take left another.
    paint.fillStyle = colour('--splice');
    for (const { take, from } of this.lineage(this.current)) {
      if (this.takes[take].parent === undefined) continue;
      const x = this.x(from);
      paint.beginPath();
      paint.moveTo(x - 1, top);
      paint.lineTo(x + 4, top);
      paint.lineTo(x + 1, top + BAND);
      paint.lineTo(x - 4, top + BAND);
      paint.fill();
    }
    // What was typed.
    paint.fillStyle = colour('--typed');
    for (const step of this.typed) paint.fillRect(Math.round(this.x(step)), top, 1, 7);
    this.drawNotes(paint, colour('--typed'));

    lanes.forEach((lane, i) => {
      const y = top + BAND + 6 + i * LANE;
      for (const { from, to } of lane) {
        const x = this.x(from);
        paint.fillStyle = colour('--splice');
        paint.fillRect(x, top + BAND, 1, y - top - BAND + 7);
        paint.fillStyle = colour('--tape-lane');
        paint.fillRect(x, y, Math.max(3, this.x(to) - x), 7);
      }
    });

    if (this.pointer !== null) {
      paint.fillStyle = colour('--typed');
      paint.fillRect(Math.round(this.x(this.pointer)), top - 4, 1, BAND + 8);
    }
    paint.fillStyle = colour('--head');
    paint.fillRect(headX - 1, NOTES, 2, BAND + 14);
    paint.beginPath();
    paint.moveTo(headX - 7, NOTES);
    paint.lineTo(headX + 7, NOTES);
    paint.lineTo(headX, NOTES + 9);
    paint.fill();
  }

  // Commands above the tape, except where they would run into one another.
  drawNotes(paint, colour) {
    paint.font = `400 13px ${getComputedStyle(this.element).fontFamily}`;
    paint.fillStyle = colour;
    let free = 0;
    this.written = [];
    for (const { step, text } of this.notes) {
      const { width } = paint.measureText(text);
      const x = Math.min(this.x(step), this.width - EDGE - width);
      if (x < free) continue;
      paint.fillText(text, x, NOTES - 4);
      this.written.push({ step, from: x, to: x + width });
      free = x + width + 14;
    }
  }

  drawActivity(paint, top, kernel, user) {
    const middle = top + this.band / 2;
    const reach = this.band / 2 - 5;
    const perPixel = this.span / (this.width - 2 * EDGE);
    for (const { take, from, to } of this.lineage(this.current)) {
      const epochs = this.epochs[take];
      if (!epochs) continue;
      const first = Math.floor(this.takes[take].start / this.epoch);
      const start = Math.floor(this.x(from));
      const stop = Math.ceil(this.x(to));
      for (let x = Math.max(EDGE, start); x < stop; x += 2) {
        const low = Math.floor(((x - EDGE) * perPixel) / this.epoch) - first;
        const high = Math.max(low + 1, Math.floor(((x + 2 - EDGE) * perPixel) / this.epoch) - first);
        let pages = 0;
        let share = 0;
        let count = 0;
        for (let i = Math.max(0, low); i < high && i * 2 < epochs.length; i += 1) {
          pages = Math.max(pages, epochs[i * 2 + 1]);
          share += epochs[i * 2];
          count += 1;
        }
        if (!count) continue;
        const size = 1 + (Math.log2(1 + pages) / 8) * (reach - 1);
        const light = size * (share / count / 255);
        paint.fillStyle = kernel;
        paint.fillRect(x, middle - size, 1.4, size * 2);
        paint.fillStyle = user;
        paint.fillRect(x, middle - light, 1.4, light * 2);
      }
    }
  }

  // --- Pointing ------------------------------------------------------------

  at(event) {
    const box = this.element.getBoundingClientRect();
    const x = event.clientX - box.left;
    const y = event.clientY - box.top;
    const note = y < NOTES && this.written.find((n) => x >= n.from && x <= n.to);
    if (note) return { take: this.current, step: note.step };
    const step = Math.round(((x - EDGE) / (this.width - 2 * EDGE)) * this.span);
    const lanesAt = NOTES + 8 + this.band + 4;
    const lane = this.laneList?.[Math.floor((y - lanesAt) / LANE)];
    const other = lane?.find((s) => step >= s.from - this.span / 100 && step <= s.to + this.span / 100);
    const take = other ? other.take : this.current;
    const end = this.takes[take].end;
    return { take, step: Math.max(0, Math.min(end, step)) };
  }

  listen() {
    const { element } = this;
    let dragging = null;
    element.addEventListener('pointerdown', (event) => {
      if (event.button !== 0 || !this.end) return;
      element.setPointerCapture(event.pointerId);
      const at = this.at(event);
      dragging = at.take;
      this.travel(at.step, at.take);
    });
    element.addEventListener('pointermove', (event) => {
      const at = this.at(event);
      if (dragging !== null) this.travel(Math.min(at.step, this.takes[dragging].end), dragging);
      else if (event.pointerType === 'mouse') {
        this.pointer = at.step;
        this.draw();
      }
    });
    const stop = () => {
      dragging = null;
      this.pointer = null;
      this.draw();
    };
    element.addEventListener('pointerup', stop);
    element.addEventListener('pointercancel', stop);
    element.addEventListener('pointerleave', () => {
      if (dragging === null) stop();
    });
  }
}

// The commands typed so far, each with the step of its first character.
function notes({ steps, bytes }) {
  const found = [];
  let text = '';
  let from = 0;
  bytes.forEach((byte, i) => {
    if (byte === 13) {
      if (text.trim()) found.push({ step: from, text: text.trim() });
      text = '';
      return;
    }
    if (!text) from = steps[i];
    if (byte === 127) text = text.slice(0, -1);
    else if (byte >= 32 && byte < 127) text += String.fromCharCode(byte);
  });
  if (text.trim()) found.push({ step: from, text: text.trim() });
  return found;
}
