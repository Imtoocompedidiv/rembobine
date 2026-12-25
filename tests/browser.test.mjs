// The page, used as a visitor would. Needs `npm run guest` and `npm run build`,
// and a Chromium browser whose path is in CHROME.

import assert from 'node:assert/strict';
import { mkdirSync } from 'node:fs';
import { after, before, test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright-core';
import { serve } from '../tools/serve.mjs';

const PORT = 4720;
const URL_ = `http://localhost:${PORT}/rembobine/`;
const shots = fileURLToPath(new URL('../test-results/', import.meta.url));

let server;
let browser;

before(async () => {
  mkdirSync(shots, { recursive: true });
  server = await serve(PORT);
  browser = await chromium.launch({ executablePath: process.env.CHROME, headless: true });
});
after(async () => {
  await browser?.close();
  server?.close();
});

async function open({ hash = '', ...options } = {}) {
  const context = await browser.newContext({
    locale: 'en-GB',
    viewport: { width: 1440, height: 900 },
    reducedMotion: 'reduce',
    ...options,
  });
  const page = await context.newPage();
  const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  page.on('console', (message) => message.type() === 'error' && errors.push(message.text()));
  page.errors = errors;
  await page.goto(URL_ + hash);
  return page;
}

const booted = (page) => page.locator('#tours button:enabled').first().waitFor({ timeout: 90_000 });
const headline = (page) => page.locator('#headline').textContent();
const step = async (page) => Number((await headline(page)).match(/\d[\d,]*/)[0].replace(/,/g, ''));
const functions = (page) => page.locator('#stack li:not(.program):not(.crossing) code').allTextContents();
const press = (page, name) => page.locator(`#transport [data-action="${name}"]`).click();

async function command(page, line, answer) {
  await page.locator('#terminal').focus();
  await page.keyboard.type(`${line}\n`);
  await page.locator('#rows > div', { hasText: answer }).last().waitFor();
}

// Clicks the first character of the last line that has exactly this text.
async function clickOn(page, text) {
  const line = page.locator('#rows > div').filter({ hasText: new RegExp(`^${text}$`) }).last();
  await line.scrollIntoViewIfNeeded();
  await line.click({ position: { x: 3, y: 8 } });
}

test('a click on a character leads to the instruction that sent it', async () => {
  const page = await open();
  await booted(page);
  await command(page, 'echo rewind me', /^rewind me$/);
  await clickOn(page, 'rewind me');

  await page.locator('#headline', { hasText: 'sends “r” to the console' }).waitFor();
  const calls = await functions(page);
  const wanted = ['n_tty_write', 'vfs_write', 'do_trap_ecall_u', 'echocmd', 'main'];
  let at = -1;
  for (const name of wanted) {
    const next = calls.indexOf(name);
    assert.ok(next > at, `${name} after ${calls[at]} in ${calls.join(', ')}`);
    at = next;
  }
  assert.match(await page.locator('.insn.here').textContent(), /ecall/);
  // The character travels in a0.
  const a0 = page.locator('#registers .grid button').filter({ hasText: /^a0/ });
  assert.equal(await a0.locator('span').textContent(), (0x72).toString(16).padStart(16, '0'));
  // It has not been sent yet, nor anything after it.
  assert.equal(await page.locator('#rows .next').textContent(), 'r');
  await page.screenshot({ path: `${shots}character.png` });

  // One step back and one forward is no journey at all.
  const here = await step(page);
  await press(page, 'stepBack');
  await page.waitForFunction((n) => !document.querySelector('#headline').textContent.includes(n), here.toLocaleString('en-GB'));
  assert.equal(await step(page), here - 1);
  await press(page, 'stepForward');
  await page.locator('#headline', { hasText: 'sends “r” to the console' }).waitFor();
  assert.equal(await step(page), here);

  // The next character is the next one of the line.
  await press(page, 'nextCharacter');
  await page.locator('#headline', { hasText: 'sends “e” to the console' }).waitFor();

  // Another command from here is another take; the first one is kept.
  await command(page, 'echo another course', /^another course$/);
  assert.equal(await page.locator('#takes option').count(), 2);
  await page.locator('#takes').selectOption('0');
  await page.locator('#rows > div', { hasText: /^another course$/ }).waitFor({ state: 'detached' });
  assert.equal(await page.locator('#rows > div', { hasText: /^rewind me$/ }).count(), 1);
  assert.deepEqual(page.errors, []);
  await page.context().close();
});

test('the damaged account leads to the line at fault', async () => {
  const page = await open();
  await booted(page);
  await command(page, 'ledger', /missing/);
  const line = page.locator('#rows > div', { hasText: /Ada Lovelace +768/ });
  const text = await line.textContent();
  const box = await line.boundingBox();
  const cell = await page.evaluate(() => {
    const probe = document.createElement('span');
    probe.textContent = 'x'.repeat(100);
    document.querySelector('#rows').append(probe);
    const { width } = probe.getBoundingClientRect();
    probe.remove();
    return width / 100;
  });
  await page.mouse.click(box.x + (text.indexOf('768') + 0.5) * cell, box.y + 8);
  await page.locator('#headline', { hasText: 'sends “7”' }).waitFor();

  await page.locator('#tab-memory').click();
  await page.locator('#address').fill('accounts');
  await page.locator('#memory form button').click();
  // Ada's balance follows her name: the twelfth byte.
  await page.locator('.hex button').nth(12).click();
  await page.locator('#memory .detail', { hasText: '768 as a 32-bit integer' }).waitFor();
  await page.getByRole('button', { name: 'What wrote here last?' }).click();

  await page.locator('#headline', { hasText: 'writes 0 to accounts + 12' }).waitFor();
  assert.deepEqual((await functions(page)).slice(0, 2), ['rename_account', 'main']);
  await page.locator('.place code', { hasText: "while ((*to++ = *name++) != '\\0')" }).waitFor();
  await page.screenshot({ path: `${shots}ledger.png` });

  // The caller's frame leads to the moment of the call.
  await page.locator('#stack li button', { hasText: /^main$/ }).click();
  await page.locator('#arrival', { hasText: 'rename_account was called' }).waitFor();
  assert.equal((await functions(page))[0], 'main');
  assert.deepEqual(page.errors, []);
  await page.context().close();
});

test('the page is seen running back, from the first click on', async () => {
  const page = await open({ reducedMotion: 'no-preference' });
  await booted(page);
  await command(page, 'echo rewind me', /^rewind me$/);
  await page.evaluate(() => {
    window.passed = new Set();
    const counter = document.querySelector('#counter');
    new MutationObserver(() => window.passed.add(Number(counter.textContent))).observe(counter, { childList: true });
  });
  await clickOn(page, 'rewind me');
  await page.locator('#headline', { hasText: 'sends “r” to the console' }).waitFor();
  const target = await step(page);
  await page.waitForFunction((end) => window.passed.has(end), target);
  // Until the click the machine idles and the counter goes up.
  const passed = await page.evaluate(() => [...window.passed]);
  const between = passed.slice(passed.indexOf(Math.max(...passed)) + 1, passed.indexOf(target));
  assert.ok(between.length >= 3, `positions shown on the way back: ${between}`);
});

test('a breakpoint can be reached backwards', async () => {
  const page = await open();
  await booted(page);
  await command(page, 'echo one', /^one$/);
  await clickOn(page, 'one');
  await page.locator('#headline', { hasText: 'sends “o”' }).waitFor();
  const last = await step(page);
  await page.locator('.insn.here .margin').click();
  await page.locator('.insn.here .margin[aria-pressed="true"]').waitFor();
  await press(page, 'previousBreakpoint');
  await page.locator('#arrival', { hasText: 'Breakpoint reached' }).waitFor();
  // The same instruction sent the character before: the end of the echo.
  assert.ok((await step(page)) < last);
  await page.locator('#headline', { hasText: 'a line feed' }).waitFor();
  await press(page, 'nextBreakpoint');
  await page.locator('#headline', { hasText: 'sends “o”' }).waitFor();
  assert.equal(await step(page), last);
  assert.deepEqual(page.errors, []);
  await page.context().close();
});

test('a long search shows where it is and can be stopped', async () => {
  const page = await open();
  await booted(page);
  await command(page, 'i=0; while [ $i -lt 20000 ]; do i=$((i+1)); done; echo over', /^over$/);
  await clickOn(page, 'over');
  await page.locator('#headline', { hasText: 'sends “o”' }).waitFor();
  const from = await step(page);

  // Written once at boot, next to a clock that changes all the time.
  await page.locator('#tab-memory').click();
  await page.locator('#address').fill('hrtimer_bases');
  await page.locator('#memory form button').click();
  await page.locator('#memory .detail button').first().click();
  const reached = async () => {
    const text = await page.locator('#status').textContent();
    return Number(text.match(/^Searching the past, now at instruction ([\d,]+)/)?.[1].replace(/,/g, ''));
  };
  await page.locator('#transport [data-action="pause"]').waitFor();
  await page.waitForTimeout(200);
  const first = await reached();
  await page.waitForTimeout(200);
  assert.ok((await reached()) < first && first < from, `from ${from}, then ${first}`);

  await press(page, 'pause');
  await page.locator('#transport [data-action="play"]').waitFor();
  assert.equal(await step(page), from);
  assert.deepEqual(page.errors, []);
  await page.context().close();
});

test('a link reproduces the instant it was made at', async () => {
  const page = await open();
  await booted(page);
  await command(page, 'uname -r', /^6\.18\.70/);
  await clickOn(page, '6.18.70-rembobine');
  await page.locator('#headline', { hasText: 'sends “6”' }).waitFor();
  const [before, stack] = [await headline(page), await functions(page)];
  await page.locator('#share').click();
  await page.waitForFunction(() => location.hash.length > 1);
  const hash = await page.evaluate(() => location.hash);
  await page.context().close();

  const other = await open({ hash });
  await other.locator('#arrival', { hasText: 'You followed a link' }).waitFor({ timeout: 90_000 });
  assert.equal(await headline(other), before);
  assert.deepEqual(await functions(other), stack);
  assert.deepEqual(other.errors, []);
  await other.context().close();
});

test('the guided tours run to their end, in French', async () => {
  const page = await open({ locale: 'fr-FR' });
  await booted(page);
  assert.equal(await page.locator('html').getAttribute('lang'), 'fr');
  for (const [index, steps] of [3, 3, 3, 3].entries()) {
    await page.locator('#tours button').nth(index).click();
    for (let i = 0; i < steps; i += 1) {
      const text = await page.locator('#tour p').textContent();
      await page.locator('#tour .main').click();
      await page.waitForFunction((old) => document.querySelector('#tour p')?.textContent !== old, text, { timeout: 60_000 });
      await page.screenshot({ path: `${shots}tour-${index + 1}-${i + 1}.png` });
    }
    await page.locator('#tour .main').click();
    await page.locator('#guide').click();
    await page.locator('#welcome').waitFor();
  }
  assert.deepEqual(page.errors, []);
  await page.context().close();
});

test('a phone shows everything without sideways scrolling', async () => {
  const page = await open({ viewport: { width: 375, height: 760 }, hasTouch: true, isMobile: true, deviceScaleFactor: 2 });
  await booted(page);
  await page.screenshot({ path: `${shots}phone-live.png` });
  await page.locator('#typing').focus();
  await page.keyboard.type('echo hello\n');
  await page.locator('#rows > div', { hasText: /^hello$/ }).waitFor();
  const line = page.locator('#rows > div', { hasText: /^hello$/ });
  await line.tap({ position: { x: 3, y: 8 } });
  await page.locator('#headline', { hasText: 'sends “h”' }).waitFor();
  await page.screenshot({ path: `${shots}phone-character.png` });
  await page.screenshot({ path: `${shots}phone-whole.png`, fullPage: true });
  const overflow = await page.evaluate(() => document.documentElement.scrollWidth - innerWidth);
  assert.ok(overflow <= 0, `${overflow} px too wide`);
  assert.deepEqual(page.errors, []);
  await page.context().close();
});
