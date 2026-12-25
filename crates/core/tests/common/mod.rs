//! A small assembler, and a generator of programs that try hard to make a
//! replay diverge.

pub mod rng;

use rembobine::{Linux, Machine};
use rng::Rng;

pub const RAM: usize = 2 << 20;
const BASE: u64 = 0x8000_0000;
const TABLES: u64 = BASE + 0x10_0000;
/// Two pages that a window shows in turn, each with a short function.
const BEHIND: u64 = BASE + 0x10_4000;
const FUNCTION: i32 = 0x40;
/// Data that ordinary loads and stores work on.
pub const DATA: u64 = BASE + 0x11_0000;
pub const DATA_SIZE: u64 = 0x2_0000;
const WINDOW: u64 = 0x4000_0000;

#[derive(Default)]
struct Asm(Vec<u32>);

#[rustfmt::skip]
impl Asm {
    fn r(&mut self, f7: u32, rs2: u32, rs1: u32, f3: u32, rd: u32, op: u32) {
        self.0.push(f7 << 25 | rs2 << 20 | rs1 << 15 | f3 << 12 | rd << 7 | op);
    }
    fn i(&mut self, imm: i32, rs1: u32, f3: u32, rd: u32, op: u32) {
        self.0.push((imm as u32) << 20 | rs1 << 15 | f3 << 12 | rd << 7 | op);
    }
    fn addi(&mut self, rd: u32, rs1: u32, imm: i32) { self.i(imm, rs1, 0, rd, 0x13) }
    fn store(&mut self, f3: u32, rs2: u32, imm: i32, rs1: u32) {
        let imm = imm as u32;
        self.r(imm >> 5 & 0x7f, rs2, rs1, f3, imm & 31, 0x23)
    }
    fn branch(&mut self, f3: u32, rs1: u32, rs2: u32, imm: i32) {
        let i = imm as u32;
        self.r((i >> 12 & 1) << 6 | i >> 5 & 63, rs2, rs1, f3, (i >> 1 & 15) << 1 | i >> 11 & 1, 0x63)
    }
    fn jump(&mut self, imm: i32) {
        let i = imm as u32;
        self.0.push((i >> 20 & 1) << 31 | (i >> 1 & 1023) << 21 | (i >> 11 & 1) << 20 | i & 0xff000 | 0x6f)
    }
    fn csrw(&mut self, csr: i32, rs1: u32) { self.i(csr, rs1, 1, 0, 0x73) }
    fn ecall(&mut self) { self.0.push(0x73) }
    /// Loads a constant of the form n << shift.
    fn li(&mut self, rd: u32, value: u64) {
        let shift = value.trailing_zeros().min(63);
        let n = value >> shift;
        assert!(n < 1 << 30, "{value:#x}");
        let low = (n as i32) << 20 >> 20;
        self.0.push(((n as i32 - low) as u32) & 0xffff_f000 | rd << 7 | 0x37);
        self.addi(rd, rd, low);
        self.i(shift as i32, rd, 1, rd, 0x13);
    }
    fn here(&self) -> usize { self.0.len() }
    fn back_to(&self, at: usize) -> i32 { (at as i32 - self.0.len() as i32) * 4 }
}

/// Registers with a fixed role; the generated body uses the others.
const DATA_REG: u32 = 9;
const WINDOW_REG: u32 = 18;
const ENTRY_REG: u32 = 19;
const PTE_REG: u32 = 20;
const FLIP_REG: u32 = 21;
const PATCH_REG: u32 = 22;
const PATCH_FLIP_REG: u32 = 23;
const TICKS_REG: u32 = 24;
const TYPED_REG: u32 = 25;

/// Sums of what the code that changes adds. Nothing else writes them, so that
/// one wrong instruction shows for ever after.
const CALLED_REG: u32 = 1;
const PATCHED_REG: u32 = 2;

/// A supervisor program that never ends. On top of random arithmetic, loads
/// and stores it takes interrupts and faults, prints, reads the console, sleeps,
/// rewrites its own code, and reads, writes and calls through a window whose
/// page table entry it changes without flushing the TLB: which page it reaches
/// then depends on what the TLB remembers.
pub fn program(seed: u64) -> Machine {
    let mut rng = Rng(seed);
    let mut a = Asm::default();

    // The header of a Linux image; its first instruction jumps over it.
    a.jump(64);
    a.0.resize(16, 0);
    a.0[14] = u32::from_le_bytes(*b"RSC\x05");

    // Identity-mapped gigabyte page for RAM, and the window through three
    // levels of tables.
    let leaf = 0xcf; // V R W X A D
    let ppn = |pa: u64| pa >> 12 << 10;
    let (l1, l0) = (TABLES + 0x1000, TABLES + 0x2000);
    for (at, value) in [
        (TABLES + 2 * 8, ppn(BASE) | leaf),
        (TABLES + 8, ppn(l1) | 1),
        (l1, ppn(l0) | 1),
        (l0, ppn(BEHIND) | leaf),
    ] {
        a.li(5, at);
        a.li(PTE_REG, value);
        a.store(3, PTE_REG, 0, 5);
    }
    for page in 0..2 {
        a.li(5, BEHIND + page * 0x1000 + FUNCTION as u64);
        // It adds 1 or 3 and returns to x8. What changes comes second: the
        // instruction a page is entered by is decoded again after a restore.
        let registers = CALLED_REG << 15 | CALLED_REG << 7;
        let add = 0x0010_0013 | page << 21 | registers as u64;
        for (at, word) in [(0, 0x13), (4, add), (8, 0x0004_0067)] {
            a.li(6, word);
            a.store(2, 6, at, 5);
        }
    }
    a.li(FLIP_REG, ppn(0x1000));
    a.li(ENTRY_REG, l0);
    a.li(WINDOW_REG, WINDOW);
    a.li(DATA_REG, DATA + 0x800);
    a.li(5, 8 << 60);
    a.li(6, TABLES >> 12);
    a.r(0, 6, 5, 6, 5, 0x33);
    a.csrw(0x180, 5);

    // Trap handler, skipped on the way. An interrupt is counted, and the timer
    // armed again; an instruction that faulted is skipped.
    let arm = |a: &mut Asm| {
        a.store(3, 10, -0x700, DATA_REG);
        a.store(3, 17, -0x6f8, DATA_REG);
        a.i(0xc01, 0, 2, 10, 0x73);
        a.addi(10, 10, 700);
        a.addi(17, 0, 0);
        a.ecall();
        a.i(-0x700, DATA_REG, 3, 10, 0x03);
        a.i(-0x6f8, DATA_REG, 3, 17, 0x03);
    };
    const SRET: u32 = 0x1020_0073;
    a.jump(4 * 17);
    let handler = a.here();
    a.i(0x142, 0, 2, 3, 0x73); // scause
    a.branch(5, 3, 0, 4 * 11);
    a.addi(TICKS_REG, TICKS_REG, 1);
    arm(&mut a);
    a.0.push(SRET);
    a.i(0x141, 0, 2, 3, 0x73); // sepc
    a.addi(3, 3, 4);
    a.csrw(0x141, 3);
    a.0.push(SRET);
    assert_eq!(a.here(), handler + 16);

    a.li(5, BASE + handler as u64 * 4);
    a.csrw(0x105, 5);
    a.addi(5, 0, 0x20);
    a.csrw(0x104, 5);
    arm(&mut a);
    a.i(0x100, 2, 6, 0, 0x73); // sstatus.SIE

    let patch_setup = a.here();
    a.0.resize(patch_setup + 3, 0);
    a.li(PATCH_FLIP_REG, 1 << 21);

    let body = a.here();
    let free = [5, 6, 7, 11, 12, 13, 14, 15, 16, 26, 27, 28, 29, 30, 31];
    for n in 0..600 {
        let mut pick = || free[rng.below(free.len() as u64) as usize];
        let (rd, rs1, rs2) = (pick(), pick(), pick());
        let near = rng.below(0x700) as i32 & !7;
        match rng.below(21) {
            0..=5 => a.r([0, 0, 0x20, 1][rng.below(4) as usize], rs2, rs1, 0, rd, 0x33),
            6 => a.r(1, rs2, rs1, rng.below(8) as u32, rd, 0x33),
            7..=8 => a.addi(rd, rs1, rng.below(4096) as i32 - 2048),
            9 => a.i(rng.below(64) as i32, rs1, 5, rd, 0x13),
            10..=11 => a.i(near + rng.below(8) as i32, DATA_REG, rng.below(4) as u32, rd, 0x03),
            12..=14 => a.store(rng.below(4) as u32, rs2, near + rng.below(8) as i32, DATA_REG),
            15 => {
                // A store further away: DATA plus a masked register.
                a.i(0x7f8, rs1, 7, 8, 0x13);
                a.i(6, 8, 1, 8, 0x13);
                a.r(0, 8, DATA_REG, 0, 8, 0x33);
                a.store(3, rs2, 0, 8);
            }
            16 => a.r(0x04, rs2, DATA_REG, 3, rd, 0x2f), // amoswap.d.aq
            17 => a.branch(rng.below(2) as u32, rs1, rs2, 8),
            18 => {
                // Remap the window with no flush, then use it.
                a.r(0, FLIP_REG, PTE_REG, 4, PTE_REG, 0x33);
                a.store(3, PTE_REG, 0, ENTRY_REG);
                a.i(near, WINDOW_REG, 3, rd, 0x03);
                a.store(3, rs2, 0x400 + (near & 0x1f8), WINDOW_REG);
                a.i(FUNCTION, WINDOW_REG, 0, 8, 0x67);
                // One of the pages is also called at its own address.
                a.li(8, BEHIND);
                a.i(FUNCTION, 8, 0, 8, 0x67);
            }
            19 => a.i(near, 0, 3, rd, 0x03), // nothing is mapped at zero
            _ => {
                a.addi(17, 0, 1);
                a.i(63, rs1, 7, 10, 0x13);
                a.addi(10, 10, 48);
                a.ecall();
            }
        }
        a.addi(0, 0, 0); // where the skipping branches land at worst
        match n {
            300 => {
                // Rewrite the next instruction, then run it: what it adds
                // goes from 1 to 3 and back.
                a.i(0, PATCH_REG, 2, 10, 0x03);
                a.r(0, PATCH_FLIP_REG, 10, 4, 10, 0x33);
                a.store(2, 10, 0, PATCH_REG);
                let mut setup = Asm::default();
                setup.li(PATCH_REG, BASE + a.here() as u64 * 4);
                a.0[patch_setup..patch_setup + 3].copy_from_slice(&setup.0);
                a.addi(PATCHED_REG, PATCHED_REG, 1);
                // The same with its second half alone, after running it, and
                // from 1 to 5, or the two would always add up to 4.
                a.addi(PATCHED_REG, PATCHED_REG, 1);
                a.i(6, PATCH_REG, 5, 10, 0x03);
                a.i(1 << 6, 10, 4, 10, 0x13);
                a.store(1, 10, 6, PATCH_REG);
                // And a function that is called all along the loop.
                a.li(8, BEHIND + FUNCTION as u64);
                a.i(6, 8, 5, 10, 0x03);
                a.i(1 << 6, 10, 4, 10, 0x13);
                a.store(1, 10, 6, 8);
            }
            450 => {
                a.addi(17, 0, 2);
                a.ecall();
                // Everything typed so far leaves its mark on what follows.
                a.r(0, 10, TYPED_REG, 4, TYPED_REG, 0x33);
                a.li(8, 0x1f);
                a.r(1, 8, TYPED_REG, 0, TYPED_REG, 0x33);
                a.r(0, TYPED_REG, 11, 4, 11, 0x33);
                a.addi(17, 0, 1);
                a.i(63, TYPED_REG, 7, 10, 0x13);
                a.addi(10, 10, 48);
                a.ecall();
            }
            500 => {
                // Sleep one time in 64.
                a.i(63, TICKS_REG, 7, 8, 0x13);
                a.branch(1, 8, 0, 8);
                a.0.push(0x1050_0073);
            }
            _ => {}
        }
    }
    let end = a.back_to(body);
    a.jump(end);

    let image: Vec<u8> = a.0.iter().flat_map(|w| w.to_le_bytes()).collect();
    Machine::linux(&Linux { image: &image, initramfs: &[], command_line: "", ram_bytes: RAM })
        .expect("a loadable program")
}
