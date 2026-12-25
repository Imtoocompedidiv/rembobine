// Guided tours. Each step does one thing with the machine, by the same means
// the visitor has, then waits for the visitor to go on.

const PROMPT = '~ # ';

export const order = ['letter', 'ledger', 'guess', 'crash'];

// What each step does. `app` offers the visitor's own actions as promises.
export const tours = {
  letter: () => {
    const word = document.documentElement.lang === 'fr' ? 'bonjour' : 'hello';
    return [
      (app) => app.command(`echo ${word}`),
      (app) => app.toText(`\n${word}`, 1),
      (app) => app.toSystemCall(),
    ];
  },

  ledger: () => [
    (app) => app.command('ledger'),
    (app) => app.toText('768'),
    async (app) => {
      const [accounts] = await app.symbols('accounts');
      const balance = (BigInt(`0x${accounts.address}`) + 12n).toString(16);
      await app.whoWrote(balance, 'accounts + 12');
    },
  ],

  guess: () => {
    let question;
    let secret;
    return [
      async (app) => {
        await app.type('guess\r');
        await app.until((text) => text.endsWith('one guess: '));
        question = app.end();
        await app.type('50\r');
        const text = await app.until((all) => all.endsWith(PROMPT));
        secret = text.match(/(?:it was )?(\d+)\.(?: Correct[^\n]*)?\r\n~ # $/)[1];
      },
      (app) => app.goto(question),
      async (app) => {
        await app.type(`${secret}\r`);
        await app.until((text) => text.endsWith(PROMPT));
      },
    ];
  },

  crash: () => {
    let before;
    return [
      async (app) => {
        before = app.end();
        await app.type('echo c > /proc/sysrq-trigger\r');
        await app.untilHalted();
      },
      (app) => app.goto(before),
      (app) => app.command(document.documentElement.lang === 'fr' ? 'echo toujours en vie' : 'echo still here'),
    ];
  },
};

// Text on the console once a command has been answered.
export const answered = (text) => text.endsWith(PROMPT);
