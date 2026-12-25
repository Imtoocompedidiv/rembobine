// Everything the page says, in French and in English.

const texts = {
  en: {
    tagline: 'A computer that runs backwards',
    guide: 'Guided tours',
    source: 'Source code',
    language: 'Language',
    terminal: 'Terminal',
    inspector: 'Inspection',
    keys: 'Keys',
    keyboard: 'Keyboard',
    escape: 'Esc',
    up: 'Up arrow',
    typing: 'Type here',

    loading: (done, total) => `Loading Linux, ${done} of ${total} MB.`,
    booting: 'Linux is starting, computed in this tab.',
    live: 'Live. Type a command, or click any character.',
    past: 'In the past. Type to start another take from here.',
    playing: 'Playing the recording again.',
    searching: (step) => `Searching the past, now at instruction ${step}.`,
    halted: 'The machine has stopped. Click a character to go back to when it ran.',
    pointed: (what, step) => `${what} was sent by instruction ${step}.`,
    toPresent: 'Back to the present',

    welcomeTitle: 'Click any character on the terminal',
    welcomeText:
      'This page runs a complete RISC-V computer, and has just started Linux on it. Click a character and the machine goes back to the very instruction that sent it, with its registers, its code and the functions that led there.',
    welcomeTape:
      'The tape below holds its whole life. Drag along it to see any instant again. If you type something in the past, the story takes another course from there and the first one is kept.',
    toursTitle: 'Guided tours',
    more: 'How it works, and the source code',

    stack: 'How it got here',
    code: 'Code',
    values: 'Registers and memory',
    registers: 'Registers',
    control: 'Control',
    memory: 'Memory',
    share: 'Copy a link to this instant',
    shared: 'Link copied',
    shareFailed: 'Copy the address of this page',
    back: (step) => `Return to instruction ${step}`,

    headline: {
      print: (n, x) => `Instruction ${n} sends ${x} to the console`,
      store: (n, value, place) => `Instruction ${n} writes ${value} to ${place}`,
      load: (n, value, place) => `Instruction ${n} reads ${value} from ${place}`,
      write: (n, text) => `Instruction ${n} asks the kernel to write ${text}`,
      syscall: (n, name) => `Instruction ${n} calls the kernel for ${name}`,
      interrupt: (n) => `At instruction ${n}, the timer interrupts the processor`,
      read: (n) => `Instruction ${n} asks whether a key has been typed`,
      timer: (n) => `Instruction ${n} sets the next timer interrupt`,
      firmware: (n) => `Instruction ${n} calls the firmware`,
      sleep: (n) => `Instruction ${n} puts the processor to sleep`,
      fault: (n) => `Instruction ${n} is on a page that is not loaded yet`,
      none: (n, code) => `Instruction ${n} runs ${code}`,
      halted: (n) => `The machine stopped after ${n} instructions`,
    },
    quoted: (c) => `“${c}”`,
    characters: {
      7: 'a bell',
      8: 'a backspace',
      9: 'a tab',
      10: 'a line feed',
      13: 'a carriage return',
      27: 'an escape character',
      32: 'a space',
    },
    otherCharacter: (code) => `byte ${code}`,
    kernelMode: 'in the kernel',
    userMode: 'in a program',
    process: (name, pid) => `process ${pid}, ${name}`,
    noProcess: 'before any process',
    clock: (seconds) => `${seconds} s after power-on`,

    arrivals: {
      write: (what, distance) => `Last write to ${what}, ${distance} instructions earlier.`,
      register: (what, distance) => `Last instruction to set ${what}, ${distance} earlier.`,
      call: (what) => `The moment ${what} was called.`,
      trap: 'The moment the kernel took over.',
      breakpoint: 'Breakpoint reached.',
      noWrite: (what) => `Nothing has written to ${what} since power-on.`,
      noRegister: (what) => `Nothing has set ${what} since power-on.`,
      noCall: 'That call is not on the tape.',
      noBreakpoint: 'No breakpoint was reached before this instant.',
      unmapped: 'That address does not exist in this process at this instant.',
      link: 'You followed a link to this instant.',
      changed: 'This link was made with another version of the machine. The instant may differ.',
    },

    goToCall: (name) => `Go to the moment ${name} was called`,
    inlined: 'Functions in grey are inlined in their caller.',
    crossings: {
      'system call': 'System call',
      'timer interrupt': 'Timer interrupt',
      'instruction page fault': 'Page fault',
      'load page fault': 'Page fault',
      'store page fault': 'Page fault',
      other: 'Trap',
    },
    pageTable: (root) => `Sv39, page table at ${root}`,
    noPaging: 'translation off',
    noStack: 'No known function here.',
    noCode: 'No readable code at this address.',
    addBreakpoint: (pc) => `Set a breakpoint at ${pc}`,
    removeBreakpoint: (pc) => `Remove the breakpoint at ${pc}`,
    breakpoints: (count) => (count === 1 ? 'One breakpoint is set.' : `${count} breakpoints are set.`),
    breakpointHint: 'Click the margin to set a breakpoint, then run back to it.',
    clearBreakpoints: 'Clear',
    whoSet: 'What set it last?',
    whoWrote: 'What wrote here last?',
    seeMemory: 'See the memory it points to',
    decimal: (value) => `${value} in decimal`,
    pickRegister: 'Select a register to ask what set it.',
    pickByte: 'Select a byte to ask what wrote it.',
    address: 'Address or symbol',
    show: 'Show',
    unknownAddress: 'No symbol has that name.',
    notMapped: 'Nothing is mapped here at this instant.',
    earlierBytes: 'Lower addresses',
    laterBytes: 'Higher addresses',
    as32: (value) => `${value} as a 32-bit integer`,

    counter: 'Instructions since power-on',
    transport: 'Travel',
    tape: 'Life of the machine',
    tapeValue: (step, end) => `instruction ${step} of ${end}`,
    take: 'Take',
    takeName: (n) => `${n}, from power-on`,
    branchName: (n, step) => `${n}, from instruction ${step}`,
    kept: (count, size) => `${count} snapshots, ${size} MB`,
    buttons: {
      start: 'Start',
      previousBreakpoint: 'Previous breakpoint',
      previousCharacter: 'Previous character',
      stepBack: 'Step back',
      pause: 'Pause',
      stopSearch: 'Stop searching',
      play: 'Play',
      stepForward: 'Step forward',
      nextCharacter: 'Next character',
      nextBreakpoint: 'Next breakpoint',
      present: 'Present',
    },

    failureTitle: 'The machine did not start',
    failureText: (reason) => `The browser reported: ${reason}. A recent version of Chrome, Edge, Firefox or Safari is needed.`,
    retry: 'Try again',

    tours: {
      leave: 'Leave the tour',
      done: 'Finish',
      letter: {
        title: 'Where a letter comes from',
        summary: 'From the shell to the firmware, through the kernel.',
        steps: [
          ['We will have the shell say hello, then follow one letter of its answer.', 'Type echo hello'],
          ['The shell answered. Its five letters were sent by five different instructions.', 'Go to the letter h'],
          [
            'The machine is back at the instant the letter leaves the kernel. Read the list from the bottom: the shell runs echo, asks the kernel to write, and the kernel passes the letter from its terminal layer to the console driver, then to the firmware.',
            'Go to the system call',
          ],
          [
            'This is the same letter, earlier: the shell has it in memory and is about to hand it to the kernel. Every function in the list can be visited this way, at the moment it was called.',
            null,
          ],
        ],
      },
      ledger: {
        title: 'Who took the money',
        summary: 'A program damages its own accounts. One question finds the line.',
        steps: [
          ['The program ledger keeps four accounts and trades between three of them. The total should not change.', 'Run ledger'],
          ['232 are missing from Ada’s account, which nobody traded with. Go to the instant the wrong balance is printed.', 'Go to 768'],
          ['The balance sits in memory at accounts + 12. Ask which instruction wrote there last.', 'What wrote here last?'],
          [
            'Here is the culprit, 60,000 trades earlier. The new name, Ada Lovelace, takes twelve letters and fills its field. The zero that ends the string lands on the balance: 1000 becomes 768.',
            null,
          ],
        ],
      },
      guess: {
        title: 'Win a lost game',
        summary: 'Lose, go back to before your answer, and play again.',
        steps: [
          ['The program guess picks a number from 1 to 100 and gives you one try.', 'Play, and answer 50'],
          ['That was the wrong number, and the program told us the right one. Go back to before the answer.', 'Go back'],
          ['The number is already drawn, and nothing has been typed yet. This time we know it.', 'Type the right number'],
          ['Won. The game we lost still exists: it is the thin line under the tape, and you can return to it.', null],
        ],
      },
      crash: {
        title: 'Survive a kernel panic',
        summary: 'Crash Linux on purpose, then return to before the crash.',
        steps: [
          ['Linux offers a way to crash itself, meant for testing. It will not come back from this.', 'Crash the kernel'],
          ['The kernel panicked and the machine stopped. Its past is still on the tape.', 'Go back to before the crash'],
          ['The shell is waiting, as it was. Whatever we type now leads somewhere else.', 'Type echo still here'],
          ['The machine is running again. The crash is on the other take.', null],
        ],
      },
    },
  },

  fr: {
    tagline: 'Un ordinateur qui marche aussi à reculons',
    guide: 'Visites guidées',
    source: 'Code source',
    language: 'Langue',
    terminal: 'Terminal',
    inspector: 'Inspection',
    keys: 'Touches',
    keyboard: 'Clavier',
    escape: 'Échap',
    up: 'Flèche haut',
    typing: 'Saisie',

    loading: (done, total) => `Chargement de Linux, ${done} Mo sur ${total}.`,
    booting: 'Linux démarre, calculé dans cet onglet.',
    live: 'En direct. Tapez une commande ou cliquez sur un caractère.',
    past: 'Dans le passé. Tapez pour ouvrir une autre prise à partir d’ici.',
    playing: 'L’enregistrement défile à nouveau.',
    searching: (step) => `Recherche dans le passé, vers l’instruction ${step}.`,
    halted: 'La machine s’est arrêtée. Cliquez sur un caractère pour revenir au temps où elle marchait.',
    pointed: (what, step) => `L’instruction ${step} a envoyé ${what}.`,
    toPresent: 'Revenir au présent',

    welcomeTitle: 'Cliquez sur un caractère du terminal',
    welcomeText:
      'Cette page fait tourner un ordinateur RISC-V complet, qui vient de démarrer Linux. Cliquez sur un caractère et la machine revient à l’instruction précise qui l’a envoyé, avec ses registres, son code et les fonctions qui y ont mené.',
    welcomeTape:
      'La bande, en bas, contient toute sa vie. Cliquez ou glissez dessus pour revoir n’importe quel instant. Si vous tapez quelque chose dans le passé, l’histoire prend un autre cours à partir de là et la première est conservée.',
    toursTitle: 'Visites guidées',
    more: 'Comment ça marche, et le code source',

    stack: 'Comment on est arrivé là',
    code: 'Code',
    values: 'Registres et mémoire',
    registers: 'Registres',
    control: 'Contrôle',
    memory: 'Mémoire',
    share: 'Copier un lien vers cet instant',
    shared: 'Lien copié',
    shareFailed: 'Copiez l’adresse de cette page',
    back: (step) => `Retourner à l’instruction ${step}`,

    headline: {
      print: (n, x) => `L’instruction ${n} envoie ${x} à la console`,
      store: (n, value, place) => `L’instruction ${n} écrit ${value} dans ${place}`,
      load: (n, value, place) => `L’instruction ${n} lit ${value} dans ${place}`,
      write: (n, text) => `L’instruction ${n} demande au noyau d’écrire ${text}`,
      syscall: (n, name) => `L’instruction ${n} appelle le noyau pour ${name}`,
      interrupt: (n) => `À l’instruction ${n}, l’horloge interrompt le processeur`,
      read: (n) => `L’instruction ${n} demande si une touche a été tapée`,
      timer: (n) => `L’instruction ${n} règle la prochaine interruption d’horloge`,
      firmware: (n) => `L’instruction ${n} appelle le micrologiciel`,
      sleep: (n) => `L’instruction ${n} endort le processeur`,
      fault: (n) => `L’instruction ${n} est sur une page qui n’est pas encore chargée`,
      none: (n, code) => `L’instruction ${n} exécute ${code}`,
      halted: (n) => `La machine s’est arrêtée après ${n} instructions`,
    },
    quoted: (c) => `« ${c} »`,
    characters: {
      7: 'une sonnerie',
      8: 'un retour arrière',
      9: 'une tabulation',
      10: 'un saut de ligne',
      13: 'un retour chariot',
      27: 'un caractère d’échappement',
      32: 'un espace',
    },
    otherCharacter: (code) => `l’octet ${code}`,
    kernelMode: 'dans le noyau',
    userMode: 'dans un programme',
    process: (name, pid) => `processus ${pid}, ${name}`,
    noProcess: 'avant tout processus',
    clock: (seconds) => `${seconds} s après l’allumage`,

    arrivals: {
      write: (what, distance) => `Dernière écriture dans ${what}, ${distance} instructions plus tôt.`,
      register: (what, distance) => `Dernière instruction à avoir fixé ${what}, ${distance} plus tôt.`,
      call: (what) => `Le moment où ${what} a été appelée.`,
      trap: 'Le moment où le noyau a pris la main.',
      breakpoint: 'Point d’arrêt atteint.',
      noWrite: (what) => `Rien n’a écrit dans ${what} depuis l’allumage.`,
      noRegister: (what) => `Rien n’a fixé ${what} depuis l’allumage.`,
      noCall: 'Cet appel n’est pas sur la bande.',
      noBreakpoint: 'Aucun point d’arrêt n’a été atteint avant cet instant.',
      unmapped: 'Cette adresse n’existe pas dans ce processus à cet instant.',
      link: 'Vous avez suivi un lien vers cet instant.',
      changed: 'Ce lien vient d’une autre version de la machine. L’instant peut différer.',
    },

    goToCall: (name) => `Aller au moment où ${name} a été appelée`,
    inlined: 'En gris, les fonctions intégrées à leur appelante.',
    crossings: {
      'system call': 'Appel système',
      'timer interrupt': 'Interruption d’horloge',
      'instruction page fault': 'Défaut de page',
      'load page fault': 'Défaut de page',
      'store page fault': 'Défaut de page',
      other: 'Déroutement',
    },
    pageTable: (root) => `Sv39, table des pages en ${root}`,
    noPaging: 'traduction coupée',
    noStack: 'Aucune fonction connue à cet endroit.',
    noCode: 'Aucun code lisible à cette adresse.',
    addBreakpoint: (pc) => `Poser un point d’arrêt en ${pc}`,
    removeBreakpoint: (pc) => `Retirer le point d’arrêt en ${pc}`,
    breakpoints: (count) => (count === 1 ? 'Un point d’arrêt est posé.' : `${count} points d’arrêt sont posés.`),
    breakpointHint: 'Cliquez dans la marge pour poser un point d’arrêt, puis revenez jusqu’à lui.',
    clearBreakpoints: 'Retirer',
    whoSet: 'Qui l’a fixé en dernier ?',
    whoWrote: 'Qui a écrit ici en dernier ?',
    seeMemory: 'Voir la mémoire qu’il désigne',
    decimal: (value) => `${value} en décimal`,
    pickRegister: 'Choisissez un registre pour savoir qui l’a fixé.',
    pickByte: 'Choisissez un octet pour savoir qui l’a écrit.',
    address: 'Adresse ou symbole',
    show: 'Afficher',
    unknownAddress: 'Aucun symbole ne porte ce nom.',
    notMapped: 'Rien n’est présent ici à cet instant.',
    earlierBytes: 'Adresses inférieures',
    laterBytes: 'Adresses supérieures',
    as32: (value) => `${value} en entier de 32 bits`,

    counter: 'Instructions depuis l’allumage',
    transport: 'Déplacement',
    tape: 'Vie de la machine',
    tapeValue: (step, end) => `instruction ${step} sur ${end}`,
    take: 'Prise',
    takeName: (n) => `${n}, depuis l’allumage`,
    branchName: (n, step) => `${n}, depuis l’instruction ${step}`,
    kept: (count, size) => `${count} instantanés, ${size} Mo`,
    buttons: {
      start: 'Début',
      previousBreakpoint: 'Point d’arrêt précédent',
      previousCharacter: 'Caractère précédent',
      stepBack: 'Reculer d’un pas',
      pause: 'Pause',
      stopSearch: 'Arrêter',
      play: 'Lecture',
      stepForward: 'Avancer d’un pas',
      nextCharacter: 'Caractère suivant',
      nextBreakpoint: 'Point d’arrêt suivant',
      present: 'Présent',
    },

    failureTitle: 'La machine n’a pas démarré',
    failureText: (reason) => `Le navigateur indique : ${reason}. Il faut une version récente de Chrome, Edge, Firefox ou Safari.`,
    retry: 'Réessayer',

    tours: {
      leave: 'Quitter la visite',
      done: 'Terminer',
      letter: {
        title: 'D’où vient une lettre',
        summary: 'Du shell au micrologiciel, à travers le noyau.',
        steps: [
          ['Nous allons faire dire bonjour au shell, puis suivre une lettre de sa réponse.', 'Taper echo bonjour'],
          ['Le shell a répondu. Chaque lettre a été envoyée par une instruction différente.', 'Aller à la lettre b'],
          [
            'La machine est revenue à l’instant où la lettre quitte le noyau. Lisez la liste depuis le bas : le shell exécute echo, demande au noyau d’écrire, et le noyau fait passer la lettre de sa couche terminal au pilote de la console, puis au micrologiciel.',
            'Aller à l’appel système',
          ],
          [
            'Voici la même lettre, plus tôt : le shell l’a en mémoire et s’apprête à la confier au noyau. Chaque fonction de la liste se visite ainsi, au moment où elle a été appelée.',
            null,
          ],
        ],
      },
      ledger: {
        title: 'Qui a pris l’argent',
        summary: 'Un programme abîme ses propres comptes. Une question suffit à trouver la ligne.',
        steps: [
          ['Le programme ledger tient quatre comptes et fait des échanges entre trois d’entre eux. Le total ne devrait pas changer.', 'Lancer ledger'],
          ['Il manque 232 sur le compte d’Ada, que personne n’a touché. Allons à l’instant où le mauvais solde s’affiche.', 'Aller à 768'],
          ['Ce solde se trouve en mémoire, dans accounts + 12. Demandons quelle instruction y a écrit en dernier.', 'Qui a écrit ici en dernier ?'],
          [
            'Voici la coupable, 60 000 échanges plus tôt. Le nouveau nom, Ada Lovelace, compte douze lettres et remplit son champ. Le zéro qui termine la chaîne tombe sur le solde : 1000 devient 768.',
            null,
          ],
        ],
      },
      guess: {
        title: 'Gagner une partie perdue',
        summary: 'Perdre, revenir avant sa réponse et rejouer.',
        steps: [
          ['Le programme guess choisit un nombre de 1 à 100 et vous laisse un seul essai.', 'Jouer, et répondre 50'],
          ['Mauvais nombre, et le programme vient de donner le bon. Revenons avant la réponse.', 'Revenir en arrière'],
          ['Le nombre est déjà tiré et rien n’a encore été tapé. Cette fois, nous le connaissons.', 'Taper le bon nombre'],
          ['Gagné. La partie perdue existe toujours : c’est le trait fin sous la bande, et vous pouvez y retourner.', null],
        ],
      },
      crash: {
        title: 'Survivre à un plantage du noyau',
        summary: 'Planter Linux exprès, puis revenir avant le plantage.',
        steps: [
          ['Linux sait se planter lui-même, pour les essais. Il ne s’en relèvera pas.', 'Planter le noyau'],
          ['Le noyau a paniqué et la machine s’est arrêtée. Son passé est toujours sur la bande.', 'Revenir avant le plantage'],
          ['Le shell attend, comme avant. Ce que nous tapons maintenant mène ailleurs.', 'Taper echo toujours en vie'],
          ['La machine tourne de nouveau. Le plantage est resté sur l’autre prise.', null],
        ],
      },
    },
  },
};

const stored = () => {
  try {
    return localStorage.getItem('rembobine-language');
  } catch {
    return null;
  }
};

export let language = stored() ?? (navigator.language.startsWith('fr') ? 'fr' : 'en');
export let t = texts[language];

export function choose(next) {
  language = next;
  t = texts[next];
  try {
    localStorage.setItem('rembobine-language', next);
  } catch {
    // Private windows may refuse; the choice then lasts as long as the page.
  }
}

export const count = (n) => new Intl.NumberFormat(language).format(n);
export const decimals = (n, digits) =>
  new Intl.NumberFormat(language, { minimumFractionDigits: digits, maximumFractionDigits: digits }).format(n);

// Fills the elements marked in the page.
export function translate(root = document) {
  document.documentElement.lang = language;
  for (const element of root.querySelectorAll('[data-text]')) element.textContent = t[element.dataset.text];
  for (const element of root.querySelectorAll('[data-label]')) {
    element.setAttribute('aria-label', t[element.dataset.label]);
  }
}
