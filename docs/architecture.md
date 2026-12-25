# How rembobine works

rembobine is a RISC-V computer that can be put back at any instruction of its past. This document follows the design from the processor to the page, says what each decision costs, and records the mistakes that taught something. Paths are relative to the root of the repository.

- [The machine](#the-machine)
- [Time is a count](#time-is-a-count)
- [Hidden state](#hidden-state)
- [Running fast enough](#running-fast-enough)
- [The tape](#the-tape)
- [Asking the past](#asking-the-past)
- [Reading a stack at any instruction](#reading-a-stack-at-any-instruction)
- [Names](#names)
- [The page](#the-page)
- [The guest](#the-guest)
- [What the tests can see](#what-the-tests-can-see)
- [Limits](#limits)

## The machine

`crates/core` is the computer. It depends on nothing outside the Rust standard library.

| Part | What there is |
| --- | --- |
| Instructions | RV64I with M, A, C, Zicsr and Zifencei. No F or D: the kernel and its programs are compiled for soft float, ABI `lp64` |
| Privilege | machine, supervisor and user modes, trap delegation, one hart |
| Memory | 64 MB at `0x80000000`, Sv39 with its three page sizes, accessed and dirty bits left to software |
| Firmware | the calls of the Supervisor Binary Interface that Linux needs, answered by the emulator |
| Devices | none: the console and the timer go through the firmware |

Machine mode is complete enough to run the official tests, which boot from it. Linux starts in supervisor mode, in the state that firmware would leave, with a device tree built in `fdt.rs`.

The console uses the oldest call of the firmware interface, which sends one character. Linux has a newer one that sends a buffer, and it would be faster. With the old one, each character on the screen has an `ecall` of its own, and that instruction is where a click on the character leads.

## Time is a count

Everything rests on one counter, `steps`. It goes up by one for each instruction executed, for each instruction that traps, and for each interrupt taken. Every instant between two instructions has a number, and the machine has no other source of time:

- The guest's clock is `steps / 8` plus the time it slept, at 10 MHz. Linux believes that it runs on an 80 MIPS processor.
- `wfi` moves the clock straight to the next timer deadline. The host waits if someone is watching, and that wait changes nothing in the machine.
- A typed character is logged with the step at which it was delivered.

A run is therefore a function of the kernel image, the initramfs, the command line and the list of typed characters. That list is short, so a link can carry a whole session: `web/link.js` packs the keystrokes and their steps, the step to go to, and the first eight digits of the digest of the machine there. The page that opens the link computes the session again and compares the digest.

## Hidden state

An emulator is full of state that the architecture does not mention. If any of it can influence the guest, two replays that reach the same step by different roads may disagree. Two caches needed care.

### The TLB is part of the guest's world

Until an `sfence.vma`, a RISC-V processor may keep using a stale translation. Linux relies on this: it does not flush after every change, and accepts a spurious page fault now and then. Whether that fault happens depends on what the TLB holds, so the content of the TLB at step N has to be the same whether the machine ran there from power-on or from a snapshot.

Saving the TLB in snapshots would do it. `mmu.rs` does something cheaper. The TLB is emptied at every multiple of 2^18 steps, an *epoch*, and snapshots are taken only at those points. A machine restored with an empty TLB is then in exactly the state of one that ran through.

There is a second trap in the same place. The interpreter also uses the TLB to skip its own bookkeeping, and has to withdraw those shortcuts for reasons that the guest knows nothing about: a page has just been decoded, or a search has just started watching an address. If withdrawing a shortcut also dropped the translation, the history of the *host* would leak into the guest. So each entry has two tags. `arch` says that the translation is cached, and only the guest's accesses and flushes change it. `fast` says that the bookkeeping can be skipped, and host events clear that one alone.

### Decoded code never goes stale

Decoding is cached by physical page (`code.rs`), with one eight-byte slot per halfword. A real instruction cache may serve old code until `fence.i`. Reproducing that would again be hidden state, so a store into a decoded page clears the slots it overlaps, including the instruction that starts one halfword earlier, and `fence.i` has nothing left to do. A page that takes 64 stores is considered reused for data and loses its slots.

## Running fast enough

The loop in `exec.rs` keeps the index of the current instruction inside its page and leaves the inner loop only when the program counter leaves the page. Straight code and near branches never look at address translation.

Three things can interrupt the guest between two instructions: the timer, the end of an epoch, and the step where the caller wants to stop. The caller takes the nearest of the three as a limit, and the loop compares one counter with it.

Breakpoints and searches need to see each instruction. They implement a trait, `Observer`, with a constant that says whether it is active. The loop is compiled once for each observer, and the compiler removes the hook from the version that has none.

The WebAssembly module is 270 kB and exports plain functions (`crates/wasm`). There is no binding generator and no post-processing of the binary.

## The tape

`tape.rs` records the machine and takes it back. It keeps the typed characters, the characters sent with their steps, and snapshots.

**Snapshots.** The recorder takes one every 2^20 steps in a short session, then less often as the session gets longer, one for each 256th of its length. An image of memory is a two-level table of page numbers in a store (`pages.rs`). Capturing one copies the pages written since the last, and the table blocks that lead to them; the rest is shared and reference counted. After a loop that ran for 1.19 billion steps, 614 snapshots of a 64 MB machine occupied 67 MB in total.

**Going to a step** restores the last snapshot before it and runs forward. Restoring only copies the pages that differ from what is in memory. The replay uses the same code as the recording, and checks itself on the way: characters sent must be those on record, and when a replay crosses a snapshot, the registers must agree with it. `divergences()` counts disagreements, and tests require zero.

**Stepping back** goes to the step before, which would mean replaying up to an interval for each press of a key. So a travel also leaves a snapshot at the last epoch before its destination, and what follows starts from there.

**The budget** is 192 MB in the page. When it is exceeded, the store drops the snapshot whose absence leaves the smallest gap. Snapshots stay evenly spread, and the longest replay stays as short as the budget allows. A tight budget costs time and never exactness, which one of the tests verifies with 1 MB.

**Takes.** Typing in the past opens a new *take*, which records the step where it left its parent and shares everything before. Its snapshots refer to the same pages. Nothing is erased: the abandoned future remains a take that the visitor can select, and it can be left in turn.

## Asking the past

A search goes backwards over the intervals between snapshots, the most recent first. Inside an interval the machine can only run forwards, so it restores the start, replays to the end while noting each match, and keeps the last.

**Who wrote here last** sets a watch on a physical range. Stores to that page lose their shortcut and go through a function that compares addresses; everything else runs at full speed. Most intervals need no replay at all. In the page store a number is never reused while an image refers to it, so when two consecutive snapshots have the same number for a page, nobody wrote to it in between.

This is where the design has a bad case. Take a byte that was written at boot and shares its page with a counter that changes all the time. Every interval has to be replayed, back to the start. The measurements in the README include it: over forty kernel addresses and a history of 1.19 billion steps, the median answer takes a few milliseconds and the slowest took 20 seconds on a laptop. The page shows how far the search has gone and lets the visitor give up.

**What set this register** and **when did this instruction last run** look at every instruction through an observer. The first has a subtlety: a load that faults names a destination register and does not write it. An instruction is counted once the next step shows that it did not trap.

**Going to a caller** in the stack is a search too. It looks for the last execution of the call instruction with the stack pointer of that frame, which picks the right activation of a recursive function.

## Reading a stack at any instruction

A debugger usually stops at a breakpoint or a call. Here the visitor lands on any instruction, in the middle of a prologue as easily as elsewhere, and the first version of the stack was often wrong there. It followed frame pointers and looked at the start of the function to guess whether the frame was complete.

`unwind.rs` now makes no guess. For each function on the stack it reads the machine code from the first instruction to the one of interest, following branches, and tracks where the caller's `sp`, `s0` and `ra` are at that point: still in their registers, or in which slot of the stack. It applies the result and moves on to the caller. At the entry of a trap handler it works out in the same way which of the interrupted registers are already saved, and then goes on in the program below, across the boundary between the kernel and user space. No unwinding tables are involved.

Two tests check it on the real kernel.

- One runs a program one instruction at a time, keeps the list of calls that have not returned, and compares that list with the stack read from memory at every step, kernel and traps included. 400,657 stacks were compared for `ledger` and `ls -l /`, and all of them match.
- The other goes to 4,000 random instants of a session and requires every stack to reach the entry point of the program, the kernel or the kernel thread. 3,806 do. The other 194 are processes in the middle of `exit` or `execve`, whose memory Linux has already taken away, and the test checks that too.

Those tests found what reading the code had not:

- musl often sets `s0` before it saves `ra`, so a frame pointer that is in place does not mean that the frame is complete.
- The routines that copy between the kernel and user space keep `ra` in `t6`.
- A function that allocates an array of variable size has a stack pointer that depends on the path taken. Its frame pointer does not.
- During a change of task there is an instruction where `sp` belongs to the new task and `s0` to the old one.
- Linux copies the page tables of a forked process without those of its code. The functions that are active in the child are then in no memory that it can reach. `initramfs.rs` reads them from the files the machine booted from.

## Names

`crates/symbols` turns the ELF files of the guest into one compact file, 982 kB once compressed for Linux, BusyBox and the example programs. It holds three things: the symbol table, the line of each instruction, and the calls that the compiler inlined, which is why a stack can show `new_sync_write` inside `vfs_write`. A build tool writes it with the help of `gimli` and `object`. The reader, in the core, depends on nothing.

Each program is linked at its own address. An address in user space therefore names a program and a function without asking the kernel which process is running.

Links on kernel lines go to [elixir.bootlin.com](https://elixir.bootlin.com/linux/v6.18.70/source) at the same version, those on BusyBox and musl to the sources of the versions used.

## The page

The machine runs in a worker, in slices of a few milliseconds, so that neither it nor the page waits for the other. The page is written without a framework.

The terminal (`web/terminal.js`) interprets the bytes sent by the guest and remembers, for each cell, which byte wrote it. Bytes have steps, so a cell leads to an instruction directly. Every 4,096 bytes it keeps a copy of its state, and it can be drawn as it was after any number of bytes. That is what makes the text disappear when the tape goes back.

The height of the tape is the number of distinct memory pages written in each epoch. A first version counted the misses of the TLB on stores, which cost nothing to obtain. The drawing was a solid block from one end to the other.

## The guest

`guest/build.sh` compiles everything from the upstream archives of Linux 6.18.70, BusyBox 1.37.0 and musl 1.2.5, whose digests are in `guest/versions.env`. No source is patched. The workflow `guest.yml` runs it on GitHub's machines and publishes the result with the sources. Two independent runs gave identical files.

Two choices in the build serve the debugger: frame pointers everywhere, and no tail calls, so that a function that calls another as its last act stays on the stack. The rest is a small configuration of a standard kernel.

`ledger` and `guess` are two short programs for the guided tours. The first copies a name of twelve letters into a field of twelve bytes, and the zero that ends the string lands on the balance next to it.

## What the tests can see

A test that passes says little until it has been seen to fail, so faults were put into the core on purpose. Each line below is a change of a line or two, and the number of tests in `crates/core/tests/time_travel.rs`, out of eight, that noticed.

| Fault | Tests that fail |
| --- | --- |
| The TLB is not emptied at the end of an epoch | 4 |
| Decoding a page also drops its cached translations | 5 |
| A restore keeps the TLB | 4 |
| A restore keeps decoded code | 4 |
| A restore forgets the pages written since the snapshot | 3 |
| A store leaves decoded code in place | 4 |
| A store forgets the instruction that starts one halfword earlier | 4 |
| A replay loses a character typed at the step of a snapshot | 4 |
| A search skips the interval after the last snapshot | 1 |
| A search keeps the first writer it meets | 1 |
| A search misses a write that begins before the watched byte | 1 |
| An instruction that trapped counts as having set its register | 1 |
| Values returned by the firmware do not count as setting a register | 1 |

Five of these went unnoticed the first time, and each showed something that the tests did not do.

- The search that skips an interval was compared with a scan of every write, at forty random addresses. Hardly any of them had been written after the last snapshot. The test now also takes the bytes written last and those written around a snapshot.
- The generated programs never executed a load that faults, never patched the second half of an instruction, and never ran code through a window whose translation was stale. They do now.
- To check that patched code is seen, a program added what two patched instructions add, one of which went from 1 to 3 while the other went from 3 to 1. The sum was 4 whether the code was stale or not.
- Stale code after a restore can only be seen in an instruction that runs before and after it is patched, with a snapshot in between, and that is not the first one executed in its page. It took three attempts to write that program.

The page had a similar blind spot. Its browser tests ran with reduced motion, to be faster, and none of them saw that the rewinding of the terminal did not play on the first click of a visit. There is now a test that watches it.

## Limits

- One hart, 64 MB, no network and no disk.
- No floating point: a program compiled for the usual `lp64d` ABI does not run.
- No physical memory protection and no debug triggers. One official test needs the former and is skipped.
- The memory of the machine is replayed, never logged. A search for a write that happened long ago in a page that changes constantly has to replay everything since.
- A stack stops at a signal handler. What the signal interrupted is not followed.
- History lives in the tab and goes with it. A link brings back an instant by computing it again, so a link into a long session takes as long to open as the session took to compute.
