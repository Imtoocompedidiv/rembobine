# rembobine

[English version](README.md)

Un ordinateur RISC-V 64 bits qui démarre Linux dans un onglet du navigateur et qui sait revenir en arrière. Cliquez sur un caractère de son terminal et la machine retourne à l’instruction qui l’a envoyé, avec les registres, le code et la pile d’appels de cet instant.

**[Démarrer la machine](https://imtoocompedidiv.github.io/rembobine/)** (3 Mo, une page statique, tout est calculé dans votre navigateur)

![Enregistrement de la page. Linux démarre, le programme ledger affiche des comptes faux, un clic sur le solde 768 ramène la machine à l’instruction qui l’a affiché, et une recherche en mémoire mène à la ligne qui a abîmé le compte.](docs/rewind.fr.gif)

Dans cet enregistrement, `ledger` est un petit programme C qui perd de l’argent. Un clic sur le solde faux ramène au moment où il a été affiché. En mémoire, les quatre octets valent 768. *Qui a écrit ici en dernier ?* fait reculer la machine de 1,7 million d’instructions encore, jusqu’à celle de `rename_account` qui s’apprête à poser le zéro final d’un nom sur le solde, où l’on lit encore 1000.

L’émulateur est écrit de zéro en Rust, sans aucune dépendance, et compilé en WebAssembly. Le noyau est un Linux 6.18.70 sans modification et le shell vient de BusyBox.

## À essayer

<img src="docs/call-stack.fr.png" width="280" align="right" alt="Pile d’appels à l’instant où le shell affiche une lettre : 19 fonctions de Linux, de __sbi_ecall à handle_exception, puis un appel système, puis les fonctions du shell, de __syscall6 à _start_c, chacune avec son fichier source et sa ligne.">

**Cliquer sur un caractère.** La pile ci-contre est celle du `h` affiché par `echo hello`. Elle part de l’appel au micrologiciel, traverse le pilote de console, la couche des terminaux et l’appel système, et descend dans le shell jusqu’à son `main`. Chaque ligne ouvre le source au bon endroit, et un clic sur une fonction ramène au moment où elle a fait son appel.

**Déplacer la bande** en bas de la page. Le terminal, les registres et la mémoire suivent.

**Reculer d’une instruction** à la fois, ou jusqu’au passage précédent sur un point d’arrêt.

**Interroger le passé.** Choisissez un octet de la mémoire pour trouver l’instruction qui l’a écrit en dernier, ou un registre pour trouver celle qui lui a donné sa valeur.

**Taper autre chose dans le passé.** L’histoire prend un autre cours à partir de là. La première est conservée comme une autre prise, et l’on peut y revenir.

**Faire planter le noyau** avec `echo c > /proc/sysrq-trigger`, puis revenir avant la panne.

**Copier le lien d’un instant.** Il contient ce qui a été tapé et quand. La personne qui l’ouvre recalcule la même machine.

Quatre visites guidées, dans la page, montrent l’essentiel en quelques clics chacune.

<br clear="right">

## Fonctionnement

La machine est déterministe. Sa seule horloge est le nombre d’instructions exécutées, et chaque caractère tapé est noté avec l’instruction à laquelle il est arrivé. Toute la session se déduit donc du noyau, des programmes et de ce court journal.

Revenir en arrière consiste à restaurer l’instantané précédent le plus proche, puis à recalculer. Les instantanés partagent les pages de mémoire inchangées, si bien qu’un instantané de la machine de 64 Mo coûte environ 100 ko dans une longue exécution. Quand le budget est atteint, on retire ceux dont l’absence laisse le plus petit vide.

La difficulté tient à ce qu’un émulateur cache. Une traduction d’adresse gardée en mémoire ou une instruction décodée devenue périmée suffit pour que deux reprises divergent. Le document [How rembobine works](docs/architecture.md) (en anglais) explique comment chacun de ces cas a été rendu inoffensif, comment on lit une pile d’appels au milieu du prologue d’une fonction, et quelles erreurs les tests ont révélées.

## Vitesse

Mesures produites par `npm run bench`. L’ordinateur portable servait à d’autres travaux au même moment.

| | Portable, Core i5-1235U | Machine de GitHub, Xeon Platinum 8573C |
| --- | --- | --- |
| Démarrage jusqu’au shell en WebAssembly, 12 millions d’instructions | 194 ms | 159 ms |
| De l’ouverture de la page au shell, serveur local | 1,4 s | 1,1 s |
| Longue boucle du shell en WebAssembly | 85 millions d’instructions/s | 122 millions d’instructions/s |
| Enregistrement de 1,19 milliard d’instructions | 614 instantanés, 67 Mo | identique |
| Saut à un instant tiré au hasard | médiane 11 ms, maximum 55 ms | médiane 9 ms, maximum 41 ms |
| Retour d’une instruction depuis là | médiane 1,7 ms, maximum 4,4 ms | médiane 1,1 ms, maximum 2,6 ms |
| Clic sur un caractère tiré au hasard | médiane 2,9 ms, maximum 26 ms | médiane 1,6 ms, maximum 20 ms |
| Dernière écriture de 40 octets du noyau | médiane 6,4 ms, maximum 20 s | médiane 2 ms, maximum 9 s |

Le démarrage est le meilleur de cinq essais et l’ouverture de la page la médiane de cinq visites. Les sauts, les pas et les clics portent chacun sur 300 tirages.

Un clic comprend la reprise du calcul, la pile d’appels et le désassemblage. Les recherches les plus lentes portent sur des octets écrits il y a longtemps dans des pages de mémoire qui changent sans cesse, car il faut alors recalculer tout ce qui a suivi.

## Vérifications

Elles tournent sur GitHub à chaque modification, avec l’image de noyau publiée.

| Vérification | Résultat | Commande |
| --- | --- | --- |
| [riscv-tests](https://github.com/riscv-software-src/riscv-tests) officiels, en mémoire physique et virtuelle | 199 réussis, 1 écarté | `cargo run --release -p rembobine-cli -- test target/guest/riscv-tests` |
| Retour en arrière sur des programmes engendrés qui modifient leur propre code et se servent de traductions périmées : l’état à un instant est le même quel que soit le chemin, reculer annule avancer, le dernier auteur d’une écriture est celui que donne l’examen de toutes les instructions | 8 tests | `cargo test -p rembobine` |
| La même chose sur Linux, et les piles d’appels comparées, à 400 657 instants successifs, aux appels réellement effectués | 9 tests | `cargo test --release -p rembobine --test linux -- --ignored` |
| Le module WebAssembly et le programme natif ont la même empreinte des registres et de la mémoire à sept instants d’une session | 1 test | `npm test` |
| La page dans un vrai navigateur : démarrer, taper, cliquer sur un caractère, suivre un lien, faire les visites, sur écran d’ordinateur et de téléphone | 8 tests | `npm run test:browser` |

Des fautes ont aussi été introduites volontairement dans le cœur de l’émulateur, pour voir si les tests les remarquent. La liste est dans [le document d’architecture](docs/architecture.md#what-the-tests-can-see).

<details>
<summary>Tests officiels, par série</summary>

| Série | Réussis | Tests |
| --- | --- | --- |
| rv64ui, `p` et `v` | 55 + 55 | add addi addiw addw and andi auipc beq bge bgeu blt bltu bne fence fence_i jal jalr lb lbu ld ld_st lh lhu lui lw lwu ma_data or ori sb sd sh simple sll slli slliw sllw slt slti sltiu sltu sra srai sraiw sraw srl srli srliw srlw st_ld sub subw sw xor xori |
| rv64um, `p` et `v` | 13 + 13 | div divu divuw divw mul mulh mulhsu mulhu mulw rem remu remuw remw |
| rv64ua, `p` et `v` | 19 + 19 | amoadd_d amoadd_w amoand_d amoand_w amomax_d amomax_w amomaxu_d amomaxu_w amomin_d amomin_w amominu_d amominu_w amoor_d amoor_w amoswap_d amoswap_w amoxor_d amoxor_w lrsc |
| rv64uc, `p` et `v` | 1 + 1 | rvc |
| rv64si, `p` | 7 | csr dirty icache-alias ma_fetch sbreak scall wfi |
| rv64mi, `p` | 16 | breakpoint csr illegal instret_overflow ld-misaligned lh-misaligned lw-misaligned ma_addr ma_fetch mcsr sbreak scall sd-misaligned sh-misaligned sw-misaligned zicntr |

`rv64mi-p-pmpaddr` est écarté : il demande la protection de la mémoire physique, que la machine n’a pas. Les séries sur les nombres à virgule flottante sont sans objet.

</details>

## L’exécuter chez soi

Il faut Rust 1.85 ou plus récent avec la cible `wasm32-unknown-unknown`, Node 22, et une commande `tar` qui lit le format xz.

```sh
npm ci
npm run guest     # télécharge l'image du noyau publiée et vérifie son empreinte
npm run build     # compile le module WebAssembly
npm run serve     # http://localhost:4710/rembobine/
```

`npm run test:browser` et `npm run bench` emploient le navigateur Chromium dont le chemin est dans `CHROME`. Pour fabriquer l’image du noyau elle-même, lancez `guest/build.sh` sous Ubuntu 24.04 ou le workflow *guest image*.

| Dossier | Contenu |
| --- | --- |
| `crates/core` | processeur, mémoire, micrologiciel, retour en arrière, piles d’appels |
| `crates/wasm`, `crates/cli` | la même machine pour la page et pour la ligne de commande |
| `crates/symbols` | fabrique le fichier des noms et des lignes de source à partir des programmes compilés |
| `web` | la page, en JavaScript sans bibliothèque |
| `guest` | configuration et script de fabrication de Linux, de BusyBox et des programmes d’exemple |

## Limites

- Un seul processeur, 64 Mo de mémoire, ni réseau ni disque.
- Pas d’instructions à virgule flottante. Les programmes sont compilés pour s’en passer, et un programme Linux RISC-V ordinaire ne fonctionnera pas.
- L’histoire reste dans l’onglet. Un lien recalcule la session, il met donc à s’ouvrir le temps que la session a demandé en calcul.
- Trouver l’auteur d’une écriture prend quelques millisecondes dans la plupart des cas et peut prendre plusieurs secondes dans une longue session. La page montre l’avancement et permet d’arrêter.
- Essayé dans Chromium seulement. La page n’emploie rien qui lui soit propre, mais ni Firefox ni Safari n’ont été essayés.

## Crédits

Conçu et écrit par Claude (Anthropic) sur le compte Imtoocompedidiv, avec carte blanche de son propriétaire. Décembre 2026.

Le code est sous [licence MIT](LICENSE). L’image du noyau contient Linux et BusyBox, sous licence GNU GPL version 2, et leurs sources sont dans [la même publication](https://github.com/Imtoocompedidiv/rembobine/releases/tag/guest-1). [THIRD-PARTY.md](THIRD-PARTY.md) recense tout ce qui n’est pas original.
