//! The same promises, kept by a real kernel. These tests boot the released
//! guest image and are ignored unless asked for:
//!
//!     node tools/fetch-guest.mjs
//!     cargo test --release -p rembobine --test linux -- --ignored

#[path = "common/rng.rs"]
mod rng;

use rembobine::effect::{next_effect, Effect};
use rembobine::isa::Op;
use rembobine::symbols::Symbols;
use rembobine::unwind::{call_stack, current_process, names, Entered};
use rembobine::{Linux, Machine, Query, Stop, Tape, COMMAND_LINE, RAM_BYTES};
use rng::Rng;
use std::path::PathBuf;

const BUDGET: usize = 256 << 20;

fn guest(name: &str) -> Vec<u8> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/guest");
    std::fs::read(dir.join(name)).unwrap_or_else(|_| panic!("{name}: run tools/fetch-guest.mjs"))
}

fn symbols() -> Symbols {
    let mut symbols = Symbols::parse(&guest("symbols")).expect("readable symbols");
    symbols.read_code(&guest("initramfs"));
    symbols
}

fn power_on() -> Tape {
    let machine = Machine::linux(&Linux {
        image: &guest("linux"),
        initramfs: &guest("initramfs"),
        command_line: COMMAND_LINE,
        ram_bytes: RAM_BYTES,
    });
    Tape::new(machine.expect("a bootable image"), BUDGET)
}

fn console(tape: &Tape) -> String {
    let bytes: Vec<u8> = tape.sent(tape.current()).map(|s| s.byte).collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

/// Runs until the console ends with a text.
fn wait_for(tape: &mut Tape, text: &str) {
    while !console(tape).ends_with(text) {
        assert!(tape.step() < 2_000_000_000, "no {text:?} in:\n{}", console(tape));
        let stop = tape.run(tape.step() + 500_000, false);
        assert_eq!(stop, Stop::Target, "{}", console(tape));
    }
}

const PROMPT: &str = "~ # ";

fn boot() -> Tape {
    let mut tape = power_on();
    wait_for(&mut tape, PROMPT);
    tape
}

fn command(tape: &mut Tape, line: &str) {
    tape.type_bytes(line.as_bytes());
    tape.type_bytes(b"\r");
    // Past the echo first.
    tape.run(tape.step() + 1_000_000, false);
    wait_for(tape, PROMPT);
}

/// Step at which the first character of the last occurrence of a text was sent.
fn sent_at(tape: &Tape, text: &str) -> u64 {
    let at = console(tape).rfind(text).unwrap_or_else(|| panic!("{text:?} on the console"));
    tape.sent(tape.current()).nth(at).expect("a character").step
}

/// Names of the functions on the stack, inlined ones included.
fn functions(tape: &Tape, symbols: &Symbols) -> Vec<String> {
    call_stack(tape.machine(), symbols)
        .iter()
        .flat_map(|frame| names(symbols, frame))
        .map(|active| active.function.to_string())
        .collect()
}

fn assert_in_order(functions: &[String], expected: &[&str]) {
    let mut rest = functions.iter();
    for name in expected {
        assert!(rest.any(|f| f == name), "{name} missing or out of order in {functions:#?}");
    }
}

#[test]
#[ignore = "needs the guest image"]
fn linux_boots_to_a_shell_and_answers() {
    let mut tape = boot();
    assert!(console(&tape).contains("Linux version 6.18.70-rembobine"));
    command(&mut tape, "echo $((6 * 7)) && uname -m && id -u");
    assert!(console(&tape).contains("\r\n42\r\nriscv64\r\n0\r\n"), "{}", console(&tape));
    tape.type_bytes(b"poweroff\r");
    let stop = tape.run(tape.step() + 500_000_000, false);
    assert!(matches!(stop, Stop::Halted(_)), "{stop:?}\n{}", console(&tape));
}

#[test]
#[ignore = "needs the guest image"]
fn a_step_of_linux_has_one_state_however_it_is_reached() {
    let mut tape = boot();
    command(&mut tape, "ls -l / | md5sum");
    let end = tape.end();
    let script: Vec<_> = tape.typed(0).collect();

    let mut rng = Rng(42);
    let mut steps: Vec<u64> = (0..12).map(|_| rng.below(end)).collect();
    steps.sort();
    let mut straight = power_on();
    straight.follow(&script);
    let mut digests: Vec<(u64, u64)> = Vec::new();
    for step in steps {
        straight.run(step, false);
        digests.push((step, straight.machine().digest()));
    }
    for _ in 0..24 {
        let (step, digest) = digests[rng.below(digests.len() as u64) as usize];
        tape.go_to(step);
        assert_eq!(tape.machine().digest(), digest, "step {step}");
        // And around it, one instruction at a time.
        if step > 3 {
            tape.go_to(step - 3);
            for next in step - 2..=step {
                tape.run(next, false);
            }
            assert_eq!(tape.machine().digest(), digest, "step {step} after stepping");
        }
    }
    assert_eq!(tape.divergences(), 0);
}

#[test]
#[ignore = "needs the guest image"]
fn a_character_leads_to_the_code_that_sent_it() {
    let symbols = symbols();
    let mut tape = boot();

    // A boot message, sent by the kernel for itself.
    let step = sent_at(&tape, "Freeing unused kernel");
    tape.go_to(step);
    assert_eq!(next_effect(tape.machine()), Effect::Print(b'F'));
    let stack = functions(&tape, &symbols);
    assert_in_order(&stack, &["hvc_console_print", "vprintk_emit", "_printk", "kernel_init"]);

    // A line of a program, followed from the firmware call to main().
    tape.go_to(tape.end());
    command(&mut tape, "ledger");
    tape.go_to(sent_at(&tape, "Evening"));
    assert_eq!(next_effect(tape.machine()), Effect::Print(b'E'));
    let stack = functions(&tape, &symbols);
    assert_in_order(
        &stack,
        &["hvc_push", "n_tty_write", "tty_write", "do_trap_ecall_u", "handle_exception", "main"],
    );
    let process = current_process(tape.machine(), &symbols).expect("a process");
    assert_eq!(process.name, "ledger");
}

#[test]
#[ignore = "needs the guest image"]
fn the_missing_money_leads_to_the_faulty_line() {
    let symbols = symbols();
    let mut tape = boot();
    command(&mut tape, "ledger");
    assert!(console(&tape).contains("232 missing"), "{}", console(&tape));

    // From the wrong balance on the console...
    tape.go_to(sent_at(&tape, "768"));
    let accounts = symbols.named("accounts").expect("the accounts").start;
    let balance = accounts + 12;
    let machine = tape.machine();
    assert_eq!(machine.peek_u64(balance).map(|v| v as u32), Some(768));

    // ...to the store that damaged it...
    let pa = machine.peek_address(balance).expect("mapped");
    let step = tape.find(Query::Write { pa, len: 1 }).expect("someone wrote it");
    tape.go_to(step);
    assert_eq!(
        next_effect(tape.machine()),
        Effect::Store { address: balance, size: 1, value: 0 },
        "the zero that ends a name of twelve letters"
    );
    // ...in rename_account, called by main.
    let stack = functions(&tape, &symbols);
    assert_eq!(stack[..2], ["rename_account", "main"]);
}

#[test]
#[ignore = "needs the guest image"]
fn a_frame_leads_to_the_moment_of_its_call() {
    let symbols = symbols();
    let mut tape = boot();
    command(&mut tape, "ledger");
    tape.go_to(sent_at(&tape, "Evening"));
    let here = tape.step();
    let frames = call_stack(tape.machine(), &symbols);
    assert!(frames.len() > 10, "{frames:#x?}");
    let mut later = here;
    for frame in &frames[1..] {
        let pc = match frame.entered {
            Entered::Call => frame.pc,
            Entered::Trap { handler, .. } => handler,
            Entered::Present => unreachable!("only the first frame"),
        };
        let query = Query::Execute { any_of: vec![pc], sp: Some(frame.sp) };
        let step = tape.find(query).expect("the call happened");
        assert!(step < later, "calls are found from the inside out");
        later = step;
    }
}

#[test]
#[ignore = "needs the guest image"]
fn the_past_can_be_played_again_to_win() {
    let mut tape = boot();
    tape.type_bytes(b"guess\r");
    wait_for(&mut tape, "one guess: ");
    let question = tape.step();
    tape.type_bytes(b"0\r");
    wait_for(&mut tape, PROMPT);
    let text = console(&tape);
    let secret = text.rsplit("it was ").next().and_then(|t| t.split('.').next()).expect("answer");

    tape.go_to(question);
    assert!(tape.type_bytes(secret.as_bytes()));
    tape.type_bytes(b"\r");
    wait_for(&mut tape, PROMPT);
    assert!(console(&tape).contains(&format!("{secret}. Correct")), "{}", console(&tape));
    tape.seek_take(0, question);
    tape.run(tape.end(), false);
    assert!(console(&tape).contains("No, it was"));
    assert_eq!(tape.divergences(), 0);
}

#[test]
#[ignore = "needs the guest image"]
fn a_panic_is_only_a_place_on_the_tape() {
    let mut tape = boot();
    let healthy = tape.step();
    tape.type_bytes(b"echo c > /proc/sysrq-trigger\r");
    let stop = tape.run(healthy + 1_000_000_000, false);
    assert!(matches!(stop, Stop::Halted(_)), "{}", console(&tape));
    assert!(console(&tape).contains("Kernel panic"));
    tape.go_to(healthy);
    command(&mut tape, "echo still here");
    assert!(console(&tape).ends_with("still here\r\n~ # "));
}

/// Runs a program one instruction at a time from one of its functions to its
/// end, noting the calls that have not returned, and compares them at every
/// step with the stack read from memory.
fn compare_stacks(line: &str, function: &str) {
    let symbols = symbols();
    let mut tape = boot();
    command(&mut tape, line);
    let entry = symbols.named(function).expect("a function").start;
    let start = tape.find(Query::Execute { any_of: vec![entry], sp: None }).expect("a call");
    tape.go_to(start);

    // The task on the hart: in the kernel `tp` points to it, and otherwise
    // `sscratch` does.
    let task = |tape: &Tape| {
        let state = &tape.machine().state;
        [state.x[4], state.sscratch].into_iter().find(|&t| (t as i64) < 0)
    };
    let watched = task(&tape);
    // One list for the program, and one for each trap being served.
    let mut calls: Vec<Vec<u64>> = vec![Vec::new()];
    let (mut compared, mut traps) = (0, 0);
    loop {
        let step = tape.step();
        let machine = tape.machine();
        let pc = machine.state.pc;
        // Nothing there yet when the page of a program is not loaded: the fetch
        // is what traps.
        let insn = machine.peek_insn(pc);
        if task(&tape) != watched {
            tape.run(step + 1, false);
            continue;
        }
        match symbols.find(pc).map(|(_, symbol)| &*symbol.name) {
            // The kernel takes the stack of the program away.
            Some("do_exit") => break,
            // Between two tasks, whose calls are those?
            Some("__switch_to") => {}
            _ => {
                let mut seen: Vec<Vec<u64>> = vec![Vec::new()];
                for frame in &call_stack(machine, &symbols)[1..] {
                    match frame.entered {
                        Entered::Call => seen.last_mut().expect("never empty").push(frame.pc),
                        _ => seen.push(Vec::new()),
                    }
                }
                seen.iter_mut().for_each(|list| list.reverse());
                seen.reverse();
                // What called the function we started from is not known.
                let unknown = seen[0].len().saturating_sub(calls[0].len());
                seen[0].drain(..unknown);
                assert_eq!(seen, calls, "step {step}, pc {pc:#x}");
                compared += 1;
            }
        }

        tape.run(step + 1, false);
        let state = &tape.machine().state;
        let list = calls.last_mut().expect("never empty");
        if state.pc == state.stvec && state.sepc == pc {
            traps += 1;
            calls.push(Vec::new());
        } else if let Some(insn) = insn {
            match insn.op {
                Op::Sret => drop(calls.pop()),
                Op::Jal | Op::Jalr if insn.rd() == 1 => list.push(pc),
                Op::Jalr if insn.rs1() == 1 => drop(list.pop()),
                _ => {}
            }
        }
    }
    println!("{line}: {compared} stacks, {traps} traps");
    assert!(compared > 10_000 && traps > 5, "{compared} stacks, {traps} traps");
}

#[test]
#[ignore = "needs the guest image"]
fn the_stack_is_the_calls_that_have_not_returned() {
    compare_stacks("ledger", "print_books");
    compare_stacks("ls -l /", "ls_main");
}

#[test]
#[ignore = "needs the guest image"]
fn stacks_reach_an_entry_point() {
    let symbols = symbols();
    let mut tape = boot();
    for line in ["ls -l /", "ledger", "uname -a | cat", "ps", "echo $((6 * 7))"] {
        command(&mut tape, line);
    }
    // Where the kernel, its idle task, its threads and the programs begin. A
    // signal handler returns to code that the kernel wrote on the stack.
    let entries = [
        "_start",
        "_start_c",
        "_start_kernel",
        "rest_init",
        "ret_from_fork_kernel_asm",
        "signal_handler",
    ];
    let (mut whole, mut gone) = (0, 0);
    let mut rng = Rng(11);
    for _ in 0..4000 {
        // Before that Linux has no stack yet.
        tape.go_to(200_000 + rng.below(tape.end() - 200_000));
        let machine = tape.machine();
        let frames = call_stack(machine, &symbols);
        let last = frames.last().expect("a frame");
        let name = symbols.find(last.pc).map_or("?", |(_, symbol)| &symbol.name);
        if entries.contains(&name) {
            whole += 1;
        } else {
            // A process that ends, or that becomes another program, loses its
            // stack while the kernel still works for it.
            let context = format!("{name}, step {}, {} frames", tape.step(), frames.len());
            assert!(matches!(name, "_Exit" | "execve"), "{context}");
            assert_eq!(machine.peek(last.sp, &mut [0]), 0, "{context}");
            gone += 1;
        }
    }
    println!("{whole} stacks to the entry point, {gone} without their memory");
    assert!(whole > 3_500);
}
