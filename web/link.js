// A link to an instant holds everything the machine needs to come back to it:
// what was typed and when, the step, and the start of the state's digest.

const VERSION = '1';

export function encode({ script, step, digest }) {
  const bytes = [];
  const number = (n) => {
    while (n >= 128) {
      bytes.push((n % 128) + 128);
      n = Math.floor(n / 128);
    }
    bytes.push(n);
  };
  let last = 0;
  for (let i = 0; i < script.steps.length && script.steps[i] < step; i += 1) {
    number(script.steps[i] - last);
    bytes.push(script.bytes[i]);
    last = script.steps[i];
  }
  const typed = btoa(String.fromCharCode(...bytes)).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
  return `#${[VERSION, step.toString(36), digest.slice(0, 8), typed].join('.')}`;
}

export function decode(hash) {
  const [version, step, digest, typed = ''] = hash.replace(/^#/, '').split('.');
  if (version !== VERSION || !/^[0-9a-z]+$/.test(step) || !digest) return null;
  let text;
  try {
    text = atob(typed.replace(/-/g, '+').replace(/_/g, '/'));
  } catch {
    return null;
  }
  const steps = [];
  const bytes = [];
  let last = 0;
  for (let at = 0; at < text.length; ) {
    let scale = 1;
    let byte;
    do {
      byte = text.charCodeAt(at);
      last += (byte % 128) * scale;
      scale *= 128;
      at += 1;
    } while (byte >= 128);
    steps.push(last);
    bytes.push(text.charCodeAt(at));
    at += 1;
  }
  return { step: parseInt(step, 36), digest, script: { steps, bytes } };
}
