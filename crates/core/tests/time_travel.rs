//! Properties of time travel on generated programs. They need no guest image;
//! `linux.rs` checks the same ones on a real kernel.

mod common;

use common::rng::Rng;
use common::{program, DATA, DATA_SIZE};
use rembobine::isa::Op;
use rembobine::{Machine, Query, Sent, Tape, EPOCH};
use std::collections::HashMap;

const LENGTH: u64 = 24 * EPOCH + 1234;
const BUDGET: usize = 64 << 20;

/// Records a program while typing at random moments, a third of them where a
/// snapshot may be.
fn record(seed: u64, budget: usize) -> Tape {
    let mut rng = Rng(seed ^ 0xabcd);
    let mut tape = Tape::new(program(seed), budget);
    while tape.end() < LENGTH {
        let next = tape.end() + rng.below(3 * EPOCH);
        let boundary = next.next_multiple_of(EPOCH);
        tape.run(if rng.below(3) == 0 { boundary } else { next }.min(LENGTH), false);
        if tape.end() < LENGTH {
            tape.type_bytes(&[rng.next() as u8]);
        }
    }
    tape
}

/// Digests at random steps, taken by a machine that only ever goes forward.
fn straight_digests(tape: &Tape, seed: u64, count: usize) -> Vec<(u64, u64)> {
    let mut rng = Rng(seed);
    let mut steps: Vec<u64> = (0..count).map(|_| rng.below(LENGTH)).collect();
    // The delicate places are around epoch boundaries.
    steps.extend([EPOCH - 1, EPOCH, EPOCH + 1, 9 * EPOCH - 1, 9 * EPOCH, 9 * EPOCH + 1]);
    steps.sort();
    let script: Vec<_> = tape.typed(tape.current()).collect();
    let mut fresh = Tape::new(program(seed), BUDGET);
    fresh.follow(&script);
    steps
        .into_iter()
        .map(|step| {
            fresh.run(step, false);
            (step, fresh.machine().digest())
        })
        .collect()
}

#[test]
fn the_programs_exercise_what_they_should() {
    let tape = record(1, BUDGET);
    let state = &tape.machine().state;
    assert_eq!(state.halted, None);
    assert!(state.x[24] > 100, "timer interrupts: {}", state.x[24]);
    assert!(state.x[1] > 1000 && state.x[2] > 100, "code that changes: {:?}", &state.x[1..3]);
    assert!(state.slept > 0, "wfi moved the clock");
    assert!(tape.sent(0).count() > 1000, "characters printed");
    assert!(state.input.len() < 8, "typed characters were read");
}

#[test]
fn a_step_has_one_state_however_it_is_reached() {
    for seed in 0..4 {
        let mut tape = record(seed, BUDGET);
        let digests = straight_digests(&tape, seed, 24);
        let mut rng = Rng(seed);
        for _ in 0..60 {
            let (step, digest) = digests[rng.below(digests.len() as u64) as usize];
            tape.go_to(step);
            assert_eq!(tape.step(), step);
            assert_eq!(tape.machine().digest(), digest, "seed {seed}, step {step}");
        }
        assert_eq!(tape.divergences(), 0);
    }
}

#[test]
fn a_tight_budget_costs_time_and_not_exactness() {
    let mut tape = record(5, 1 << 20);
    assert!(tape.snapshot_bytes() <= 1 << 20);
    for (step, digest) in straight_digests(&tape, 5, 12).into_iter().rev() {
        tape.go_to(step);
        assert_eq!(tape.machine().digest(), digest, "step {step}");
    }
    assert_eq!(tape.divergences(), 0);
}

#[test]
fn stepping_back_is_the_inverse_of_stepping() {
    let mut tape = record(6, BUDGET);
    let mut rng = Rng(6);
    let mut steps: Vec<u64> = (0..40).map(|_| 1 + rng.below(LENGTH - 1)).collect();
    steps.extend([1, EPOCH, EPOCH + 1, 2 * EPOCH]);
    for step in steps {
        tape.go_to(step);
        let here = tape.machine().digest();
        tape.go_to(step - 1);
        let before = tape.machine().digest();
        tape.run(step, false);
        assert_eq!(tape.machine().digest(), here, "forward again to {step}");
        tape.go_to(step - 1);
        assert_eq!(tape.machine().digest(), before, "back again from {step}");
    }
}

#[test]
fn the_length_of_runs_does_not_matter() {
    let tape = record(7, BUDGET);
    let script: Vec<_> = tape.typed(0).collect();
    let mut rng = Rng(7);
    let mut chopped = Tape::new(program(7), BUDGET);
    chopped.follow(&script);
    while chopped.step() < LENGTH {
        // Many single steps, and a few long strides.
        let stride = if rng.below(4) == 0 { rng.below(EPOCH) } else { 1 + rng.below(3) };
        chopped.run((chopped.step() + stride).min(LENGTH), false);
    }
    assert_eq!(chopped.machine().digest(), tape.machine().digest());
    assert!(chopped.sent(0).eq(tape.sent(0)));
}

/// Physical range written by the instruction about to run, worked out from the
/// registers alone.
fn written(machine: &Machine) -> Option<(u64, u64)> {
    let insn = machine.peek_insn(machine.state.pc)?;
    let size = match insn.op {
        Op::Sb => 1,
        Op::Sh => 2,
        Op::Sw => 4,
        Op::Sd | Op::AmoSwapD => 8,
        _ => return None,
    };
    let base = machine.state.x[insn.rs1()];
    let offset = if insn.op == Op::AmoSwapD { 0 } else { insn.imm as i64 as u64 };
    Some((machine.peek_address(base.wrapping_add(offset))?, size))
}

#[test]
fn last_writer_and_last_result_match_a_brute_force_scan() {
    let mut tape = record(8, BUDGET);
    let end = 6 * EPOCH + 4321;
    let script: Vec<_> = tape.typed(0).collect();

    // One instruction at a time, noting every write to every byte.
    let mut scan = Tape::new(program(8), BUDGET);
    scan.follow(&script);
    let mut writers: HashMap<u64, u64> = HashMap::new();
    let mut results = [None; 32];
    for step in 0..end {
        let machine = scan.machine();
        let pc = machine.state.pc;
        let store = written(machine);
        let insn = machine.peek_insn(pc);
        scan.run(step + 1, false);
        let state = &scan.machine().state;
        // An interrupt takes the step of the instruction it displaces, and one
        // that faults does nothing.
        if state.sepc == pc && state.pc == state.stvec {
            continue;
        }
        if let Some((pa, size)) = store {
            for byte in pa..pa + size {
                writers.insert(byte, step);
            }
        }
        if let Some(insn) = insn.filter(|i| i.rd() < 32) {
            results[insn.rd()] = Some(step);
        } else if insn.is_some_and(|i| i.op == Op::Ecall) {
            (results[10], results[11]) = (Some(step), Some(step));
        }
    }

    tape.go_to(end);
    let here = tape.machine().digest();
    let mut rng = Rng(8);
    let mut addresses: Vec<u64> = (0..40).map(|_| DATA + rng.below(DATA_SIZE)).collect();
    // Few of those are written after the last snapshot, or just before it.
    let mut latest: Vec<(u64, u64)> = writers
        .iter()
        .filter(|(pa, _)| (DATA..DATA + DATA_SIZE).contains(pa))
        .map(|(&pa, &step)| (step, pa))
        .collect();
    latest.sort();
    addresses.extend(latest.iter().rev().take(20).map(|&(_, pa)| pa));
    let snapshot = latest.partition_point(|&(step, _)| step < 6 * EPOCH);
    addresses.extend(latest[snapshot - 10..snapshot + 10].iter().map(|&(_, pa)| pa));
    for pa in addresses {
        assert_eq!(tape.find(Query::Write { pa, len: 1 }), writers.get(&pa).copied(), "{pa:#x}");
    }
    for (register, &expected) in results.iter().enumerate().skip(1) {
        let found = tape.find(Query::Register { index: register });
        assert_eq!(found, expected, "x{register}");
    }
    assert_eq!(tape.machine().digest(), here, "a search returns where it started");
}

#[test]
fn an_instruction_is_found_at_its_last_execution() {
    let mut tape = record(9, BUDGET);
    let mut rng = Rng(9);
    for _ in 0..10 {
        tape.go_to(EPOCH + rng.below(LENGTH - EPOCH));
        let (step, pc) = (tape.step(), tape.machine().state.pc);
        let found =
            tape.find(Query::Execute { any_of: vec![pc], sp: None }).expect("the program loops");
        assert!(found < step);
        tape.go_to(found);
        assert_eq!(tape.machine().state.pc, pc);
    }
    assert_eq!(tape.find(Query::Execute { any_of: vec![0x1234], sp: None }), None);
}

#[test]
fn typing_in_the_past_starts_a_take_and_keeps_the_other() {
    let mut tape = record(10, BUDGET);
    let original = tape.machine().digest();
    let sent: Vec<Sent> = tape.sent(0).collect();

    let fork = 10 * EPOCH + 77;
    tape.go_to(fork);
    let before = tape.sent_before();
    assert!(tape.type_bytes(b"something else"));
    tape.run(LENGTH, false);
    let other = tape.machine().digest();
    assert_ne!(original, other);
    assert_eq!(tape.takes()[1].parent, Some(0));
    let branch: Vec<Sent> = tape.sent(1).collect();
    assert_eq!(branch[..before], sent[..before]);
    assert_ne!(branch, sent);

    // A take of the take.
    tape.go_to(fork + 2 * EPOCH);
    assert!(tape.type_bytes(b"!"));
    tape.run(LENGTH, false);
    assert_eq!(tape.takes()[2].parent, Some(1));

    for (take, digest) in [(0, original), (1, other), (0, original)] {
        tape.seek_take(take, LENGTH);
        tape.run(LENGTH, false);
        assert_eq!(tape.machine().digest(), digest, "take {take}");
    }
    assert!(tape.sent(0).eq(sent));
    assert_eq!(tape.divergences(), 0);
}
