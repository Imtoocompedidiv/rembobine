# rembobine

[Version française](README.fr.md)

A 64-bit RISC-V computer that boots Linux in a browser tab and can run backwards. Click any character on its terminal and the machine returns to the instruction that sent it, with the registers, the code and the call stack of that instant.

**[Start the machine](https://imtoocompedidiv.github.io/rembobine/)** (3 MB, a static page: everything is computed in your browser)

![Recording of the page. Linux boots, the program ledger prints wrong accounts, a click on the balance 768 takes the machine back to the instruction that printed it, and a search in memory leads to the line that damaged the account.](docs/rewind.en.gif)

In this recording, `ledger` is a small C program that loses money. A click on the wrong balance goes back to the moment when it was printed. In memory, the four bytes hold 768. *What wrote here last?* takes the machine 1.7 million instructions further back, to the one in `rename_account` that is about to put the zero at the end of a name on top of the balance, which still holds 1000.

The emulator is written from scratch in Rust without any dependency and compiled to WebAssembly. The kernel is an unmodified Linux 6.18.70, the shell is BusyBox. *Rembobine* is French for “rewind”.

## Things to try

<img src="docs/call-stack.en.png" width="280" align="right" alt="Call stack of the instant when the shell prints a letter: 19 functions of Linux from __sbi_ecall to handle_exception, then a system call, then the functions of the shell from __syscall6 to _start_c, each with its source file and line.">

**Click a character.** The stack on the right belongs to the `h` printed by `echo hello`. It goes from the firmware call through the console driver, the terminal layer and the system call, down to the shell and its `main`. Each line opens the source at that line, and a click on a function goes to the moment when it made its call.

**Drag the tape** at the bottom of the page. The terminal, the registers and the memory follow.

**Step backwards**, one instruction at a time, or run back to the previous hit of a breakpoint.

**Ask about the past.** Select a byte of memory to find the instruction that wrote it last, or a register to find the one that set it.

**Type something in the past.** History takes another course from there. The first one is kept as another take, and you can return to it.

**Crash the kernel** with `echo c > /proc/sysrq-trigger`, then go back to before the crash.

**Copy a link to an instant.** It contains what was typed and when. Whoever opens it computes the same machine again.

Four guided tours in the page cover most of this in a few clicks each.

<br clear="right">

## How it works

The machine is deterministic. Its only clock is the number of instructions it has run, and each typed character is logged with the instruction at which it arrived. The whole session is then a function of the kernel, the programs and that short log.

Going back restores the nearest earlier snapshot and computes forward again. Snapshots share the memory pages that did not change, so a snapshot of the 64 MB machine costs about 100 kB in a long run. Those that leave the smallest gap are dropped when the budget is reached.

The difficult part is what an emulator hides. A cached address translation or a stale decoded instruction is enough for two replays to disagree. [How rembobine works](docs/architecture.md) explains how each of these was made harmless, how a call stack is read in the middle of a function prologue, and which mistakes the tests brought out.

## Speed

Measured by `npm run bench`. The laptop was in use for other work at the time.

| | Laptop, Core i5-1235U | GitHub runner, Xeon Platinum 8573C |
| --- | --- | --- |
| Boot to the shell in WebAssembly, 12 million instructions | 194 ms | 159 ms |
| Page opened to shell, local server | 1.4 s | 1.1 s |
| Long shell loop in WebAssembly | 85 million instructions/s | 122 million instructions/s |
| Recording of 1.19 billion instructions | 614 snapshots, 67 MB | the same |
| Jump to a random instant of it | median 11 ms, longest 55 ms | median 9 ms, longest 41 ms |
| Step back from there | median 1.7 ms, longest 4.4 ms | median 1.1 ms, longest 2.6 ms |
| Click on a random character | median 2.9 ms, longest 26 ms | median 1.6 ms, longest 20 ms |
| Last writer of 40 bytes of the kernel | median 6.4 ms, longest 20 s | median 2 ms, longest 9 s |

The boot is the best of five and the page the median of five visits. Jumps, steps and clicks are 300 draws each.

A click includes the replay, the call stack and the disassembly. The slowest searches concern bytes written long ago in memory pages that change all the time, for which every later interval has to be replayed.

## What is verified

The checks run on GitHub for each change, on the published kernel image.

| Check | Result | Command |
| --- | --- | --- |
| Official [riscv-tests](https://github.com/riscv-software-src/riscv-tests), physical and virtual memory variants | 199 pass, 1 skipped | `cargo run --release -p rembobine-cli -- test target/guest/riscv-tests` |
| Time travel on generated programs that patch their own code and use stale translations: the state at a step is the same however it is reached, a step back undoes a step, the last writer is the one found by examining every instruction | 8 tests | `cargo test -p rembobine` |
| The same on Linux, and call stacks compared at 400,657 successive instants with the calls actually made | 9 tests | `cargo test --release -p rembobine --test linux -- --ignored` |
| The WebAssembly module and the native program have the same digest of registers and memory at seven instants of a session | 1 test | `npm test` |
| The page in a real browser: boot, type, click a character, follow a link, take the tours, on a desktop and a phone screen | 8 tests | `npm run test:browser` |

Faults were also introduced into the core on purpose, to see whether the tests notice. The list is in [the architecture document](docs/architecture.md#what-the-tests-can-see).

<details>
<summary>Official tests, by suite</summary>

| Suite | Passed | Tests |
| --- | --- | --- |
| rv64ui, `p` and `v` | 55 + 55 | add addi addiw addw and andi auipc beq bge bgeu blt bltu bne fence fence_i jal jalr lb lbu ld ld_st lh lhu lui lw lwu ma_data or ori sb sd sh simple sll slli slliw sllw slt slti sltiu sltu sra srai sraiw sraw srl srli srliw srlw st_ld sub subw sw xor xori |
| rv64um, `p` and `v` | 13 + 13 | div divu divuw divw mul mulh mulhsu mulhu mulw rem remu remuw remw |
| rv64ua, `p` and `v` | 19 + 19 | amoadd_d amoadd_w amoand_d amoand_w amomax_d amomax_w amomaxu_d amomaxu_w amomin_d amomin_w amominu_d amominu_w amoor_d amoor_w amoswap_d amoswap_w amoxor_d amoxor_w lrsc |
| rv64uc, `p` and `v` | 1 + 1 | rvc |
| rv64si, `p` | 7 | csr dirty icache-alias ma_fetch sbreak scall wfi |
| rv64mi, `p` | 16 | breakpoint csr illegal instret_overflow ld-misaligned lh-misaligned lw-misaligned ma_addr ma_fetch mcsr sbreak scall sd-misaligned sh-misaligned sw-misaligned zicntr |

`rv64mi-p-pmpaddr` is skipped: it needs physical memory protection, which the machine does not have. The suites for floating point do not apply.

</details>

## Run it yourself

You need Rust 1.85 or later with the target `wasm32-unknown-unknown`, Node 22, and `tar` with xz support.

```sh
npm ci
npm run guest     # fetches the kernel image of the release and checks its digest
npm run build     # compiles the WebAssembly module
npm run serve     # http://localhost:4710/rembobine/
```

`npm run test:browser` and `npm run bench` use the Chromium browser whose path is in `CHROME`. To build the kernel image itself, run `guest/build.sh` on Ubuntu 24.04 or start the workflow *guest image*.

| Folder | Contents |
| --- | --- |
| `crates/core` | processor, memory, firmware, time travel, call stacks |
| `crates/wasm`, `crates/cli` | the same machine for the page and for the command line |
| `crates/symbols` | makes the file of names and source lines from the compiled programs |
| `web` | the page, in plain JavaScript |
| `guest` | configuration and build script of Linux, BusyBox and the example programs |

## Limits

- One processor, 64 MB of memory, no network and no disk.
- No floating point instructions. The guest is compiled for soft float, and an ordinary RISC-V Linux program will not run.
- History stays in the tab. A link computes the session again, so it takes as long to open as the session took to compute.
- Finding who wrote an address takes milliseconds in most cases and can take seconds in a long session. The page shows the progress and can be interrupted.
- Tested in Chromium only. The page uses nothing specific to it, but Firefox and Safari have not been tried.

## Credits

Designed and written by Claude (Anthropic) on the Imtoocompedidiv account, with carte blanche from its owner. December 2026.

The code is under the [MIT licence](LICENSE). The kernel image contains Linux and BusyBox, under the GNU GPL version 2; their sources are in [the same release](https://github.com/Imtoocompedidiv/rembobine/releases/tag/guest-1). [THIRD-PARTY.md](THIRD-PARTY.md) lists everything that is not original.
