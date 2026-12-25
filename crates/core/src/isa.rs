//! Instruction decoding for RV64IMAC, Zicsr and Zifencei.
//!
//! Every instruction is decoded once into an [`Insn`] of eight bytes and kept
//! in the page's decode cache. Compressed instructions are first expanded to
//! their 32-bit equivalent, so the interpreter and the disassembler only know
//! one form of each operation.

/// Index of the register that absorbs writes to `x0`.
pub const SINK: u8 = 32;

/// Number of register slots: `x0..x31` and the sink.
pub const REGS: usize = 33;

#[rustfmt::skip]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Op {
    // Slots of the decode cache that do not hold an instruction.
    Undecoded, PageEnd, Straddle,

    Illegal,
    Lui, Auipc, Jal, Jalr,
    Beq, Bne, Blt, Bge, Bltu, Bgeu,
    Lb, Lh, Lw, Ld, Lbu, Lhu, Lwu,
    Sb, Sh, Sw, Sd,
    Addi, Slti, Sltiu, Xori, Ori, Andi, Slli, Srli, Srai,
    Add, Sub, Sll, Slt, Sltu, Xor, Srl, Sra, Or, And,
    Addiw, Slliw, Srliw, Sraiw, Addw, Subw, Sllw, Srlw, Sraw,
    Mul, Mulh, Mulhsu, Mulhu, Div, Divu, Rem, Remu,
    Mulw, Divw, Divuw, Remw, Remuw,
    LrW, LrD, ScW, ScD,
    AmoSwapW, AmoAddW, AmoXorW, AmoAndW, AmoOrW, AmoMinW, AmoMaxW, AmoMinuW, AmoMaxuW,
    AmoSwapD, AmoAddD, AmoXorD, AmoAndD, AmoOrD, AmoMinD, AmoMaxD, AmoMinuD, AmoMaxuD,
    Fence, FenceI,
    Ecall, Ebreak, Sret, Mret, Wfi, SfenceVma,
    Csrrw, Csrrs, Csrrc, Csrrwi, Csrrsi, Csrrci,
}

/// A decoded instruction.
///
/// The register fields are always below [`REGS`]: [`Insn::new`] is the only
/// constructor and it masks them. The interpreter relies on this to index the
/// register file without a bounds check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct Insn {
    pub op: Op,
    rd: u8,
    rs1: u8,
    /// Low six bits: the second source register. High two bits: the length of
    /// the instruction in halfwords.
    rs2_len: u8,
    /// Immediate, shift amount, CSR number, or raw bits for an illegal one.
    pub imm: i32,
}

impl Insn {
    pub const UNDECODED: Insn = Insn::marker(Op::Undecoded);
    pub const PAGE_END: Insn = Insn::marker(Op::PageEnd);
    pub const STRADDLE: Insn = Insn::marker(Op::Straddle);

    const fn marker(op: Op) -> Insn {
        Insn { op, rd: SINK, rs1: 0, rs2_len: 0, imm: 0 }
    }

    fn new(op: Op, rd: u32, rs1: u32, rs2: u32, imm: i32) -> Insn {
        let rd = (rd & 31) as u8;
        Insn {
            op,
            rd: if rd == 0 { SINK } else { rd },
            rs1: (rs1 & 31) as u8,
            rs2_len: (rs2 & 31) as u8 | 2 << 6,
            imm,
        }
    }

    fn compressed(mut self) -> Insn {
        self.rs2_len = self.rs2_len & 63 | 1 << 6;
        self
    }

    /// Destination register, [`SINK`] when the result is discarded.
    #[inline(always)]
    pub fn rd(self) -> usize {
        self.rd as usize
    }

    #[inline(always)]
    pub fn rs1(self) -> usize {
        self.rs1 as usize
    }

    #[inline(always)]
    pub fn rs2(self) -> usize {
        (self.rs2_len & 63) as usize
    }

    /// Length in halfwords: 1 or 2, and 0 for a cache marker.
    #[inline(always)]
    pub fn halfwords(self) -> usize {
        (self.rs2_len >> 6) as usize
    }

    pub fn bytes(self) -> u64 {
        self.halfwords() as u64 * 2
    }
}

/// True when the low halfword starts a 32-bit instruction.
#[inline]
pub fn is_wide(low: u16) -> bool {
    low & 3 == 3
}

/// Decodes the instruction starting with `bits`; a compressed instruction only
/// uses the low halfword.
pub fn decode(bits: u32) -> Insn {
    if is_wide(bits as u16) {
        return decode_wide(bits);
    }
    let low = bits as u16;
    let mut insn = decode_wide(expand(low));
    if insn.op == Op::Illegal {
        insn.imm = low as i32;
    }
    insn.compressed()
}

fn decode_wide(w: u32) -> Insn {
    let rd = w >> 7 & 31;
    let rs1 = w >> 15 & 31;
    let rs2 = w >> 20 & 31;
    let f3 = w >> 12 & 7;
    let f7 = w >> 25;

    let imm_i = w as i32 >> 20;
    let imm_s = (w as i32 >> 25 << 5) | rd as i32;
    let imm_b = (w as i32 >> 31 << 12)
        | ((w >> 7 & 1) << 11 | (w >> 25 & 63) << 5 | (w >> 8 & 15) << 1) as i32;
    let imm_u = (w & 0xffff_f000) as i32;
    let imm_j =
        (w as i32 >> 31 << 20) | (w & 0xff000 | (w >> 20 & 1) << 11 | (w >> 21 & 1023) << 1) as i32;

    let illegal = Insn::new(Op::Illegal, 0, 0, 0, w as i32);
    let i = |op| Insn::new(op, rd, rs1, 0, imm_i);
    let r = |op| Insn::new(op, rd, rs1, rs2, 0);

    use Op::*;
    match w & 0x7f {
        0x37 => Insn::new(Lui, rd, 0, 0, imm_u),
        0x17 => Insn::new(Auipc, rd, 0, 0, imm_u),
        0x6f => Insn::new(Jal, rd, 0, 0, imm_j),
        0x67 if f3 == 0 => i(Jalr),
        0x63 => {
            let op = match f3 {
                0 => Beq,
                1 => Bne,
                4 => Blt,
                5 => Bge,
                6 => Bltu,
                7 => Bgeu,
                _ => return illegal,
            };
            Insn::new(op, 0, rs1, rs2, imm_b)
        }
        0x03 => match f3 {
            0 => i(Lb),
            1 => i(Lh),
            2 => i(Lw),
            3 => i(Ld),
            4 => i(Lbu),
            5 => i(Lhu),
            6 => i(Lwu),
            _ => illegal,
        },
        0x23 => {
            let op = match f3 {
                0 => Sb,
                1 => Sh,
                2 => Sw,
                3 => Sd,
                _ => return illegal,
            };
            Insn::new(op, 0, rs1, rs2, imm_s)
        }
        0x13 => {
            let shamt = imm_i & 63;
            match (f3, w >> 26) {
                (0, _) => i(Addi),
                (2, _) => i(Slti),
                (3, _) => i(Sltiu),
                (4, _) => i(Xori),
                (6, _) => i(Ori),
                (7, _) => i(Andi),
                (1, 0) => Insn::new(Slli, rd, rs1, 0, shamt),
                (5, 0) => Insn::new(Srli, rd, rs1, 0, shamt),
                (5, 0x10) => Insn::new(Srai, rd, rs1, 0, shamt),
                _ => illegal,
            }
        }
        0x1b => {
            let shamt = imm_i & 31;
            match (f3, f7) {
                (0, _) => i(Addiw),
                (1, 0) => Insn::new(Slliw, rd, rs1, 0, shamt),
                (5, 0) => Insn::new(Srliw, rd, rs1, 0, shamt),
                (5, 0x20) => Insn::new(Sraiw, rd, rs1, 0, shamt),
                _ => illegal,
            }
        }
        0x33 => match (f7, f3) {
            (0x00, 0) => r(Add),
            (0x20, 0) => r(Sub),
            (0x00, 1) => r(Sll),
            (0x00, 2) => r(Slt),
            (0x00, 3) => r(Sltu),
            (0x00, 4) => r(Xor),
            (0x00, 5) => r(Srl),
            (0x20, 5) => r(Sra),
            (0x00, 6) => r(Or),
            (0x00, 7) => r(And),
            (0x01, 0) => r(Mul),
            (0x01, 1) => r(Mulh),
            (0x01, 2) => r(Mulhsu),
            (0x01, 3) => r(Mulhu),
            (0x01, 4) => r(Div),
            (0x01, 5) => r(Divu),
            (0x01, 6) => r(Rem),
            (0x01, 7) => r(Remu),
            _ => illegal,
        },
        0x3b => match (f7, f3) {
            (0x00, 0) => r(Addw),
            (0x20, 0) => r(Subw),
            (0x00, 1) => r(Sllw),
            (0x00, 5) => r(Srlw),
            (0x20, 5) => r(Sraw),
            (0x01, 0) => r(Mulw),
            (0x01, 4) => r(Divw),
            (0x01, 5) => r(Divuw),
            (0x01, 6) => r(Remw),
            (0x01, 7) => r(Remuw),
            _ => illegal,
        },
        0x2f => {
            // The aq and rl bits (w[26:25]) order nothing on a single hart.
            let word = match f3 {
                2 => true,
                3 => false,
                _ => return illegal,
            };
            let pick = |w_op, d_op| if word { w_op } else { d_op };
            r(match w >> 27 {
                0x02 if rs2 == 0 => pick(LrW, LrD),
                0x03 => pick(ScW, ScD),
                0x01 => pick(AmoSwapW, AmoSwapD),
                0x00 => pick(AmoAddW, AmoAddD),
                0x04 => pick(AmoXorW, AmoXorD),
                0x0c => pick(AmoAndW, AmoAndD),
                0x08 => pick(AmoOrW, AmoOrD),
                0x10 => pick(AmoMinW, AmoMinD),
                0x14 => pick(AmoMaxW, AmoMaxD),
                0x18 => pick(AmoMinuW, AmoMinuD),
                0x1c => pick(AmoMaxuW, AmoMaxuD),
                _ => return illegal,
            })
        }
        0x0f => match f3 {
            0 => Insn::new(Fence, 0, 0, 0, imm_i),
            1 => Insn::new(FenceI, 0, 0, 0, 0),
            _ => illegal,
        },
        0x73 => {
            // The CSR number is unsigned; the source is a register or, for the
            // immediate forms, the five-bit value in the rs1 field.
            let csr = |op| Insn::new(op, rd, rs1, 0, (w >> 20) as i32);
            match f3 {
                0 => match w {
                    0x0000_0073 => Insn::new(Ecall, 0, 0, 0, 0),
                    0x0010_0073 => Insn::new(Ebreak, 0, 0, 0, 0),
                    0x1020_0073 => Insn::new(Sret, 0, 0, 0, w as i32),
                    0x3020_0073 => Insn::new(Mret, 0, 0, 0, w as i32),
                    0x1050_0073 => Insn::new(Wfi, 0, 0, 0, w as i32),
                    _ if f7 == 0x09 && rd == 0 => Insn::new(SfenceVma, 0, rs1, rs2, w as i32),
                    _ => illegal,
                },
                1 => csr(Csrrw),
                2 => csr(Csrrs),
                3 => csr(Csrrc),
                5 => csr(Csrrwi),
                6 => csr(Csrrsi),
                7 => csr(Csrrci),
                _ => illegal,
            }
        }
        _ => illegal,
    }
}

/// Expands a compressed instruction; the result is 0, which is illegal, when
/// the encoding is reserved or belongs to an extension this machine lacks.
fn expand(c: u16) -> u32 {
    let c = c as u32;
    let bit = |n: u32| c >> n & 1;
    let bits = |hi: u32, lo: u32| c >> lo & ((1 << (hi - lo + 1)) - 1);
    let sext = |v: u32, width: u32| (v << (32 - width)) as i32 >> (32 - width);

    let rd = bits(11, 7);
    let rs2 = bits(6, 2);
    let rdp = 8 + bits(4, 2); // rd' or rs2'
    let rs1p = 8 + bits(9, 7); // rs1' or rd'

    let addi = |rd: u32, rs1: u32, imm: i32| i_type(0x13, 0, rd, rs1, imm);
    let imm6 = sext(bit(12) << 5 | bits(6, 2), 6);
    let shamt = bit(12) << 5 | bits(6, 2);

    match (c & 3, bits(15, 13)) {
        // Quadrant 0
        (0, 0) => {
            let imm = bits(10, 7) << 6 | bits(12, 11) << 4 | bit(5) << 3 | bit(6) << 2;
            if imm == 0 {
                return 0;
            }
            addi(rdp, 2, imm as i32)
        }
        (0, 2) | (0, 6) => {
            let imm = (bit(5) << 6 | bits(12, 10) << 3 | bit(6) << 2) as i32;
            if bit(15) == 0 {
                i_type(0x03, 2, rdp, rs1p, imm)
            } else {
                s_type(2, rs1p, rdp, imm)
            }
        }
        (0, 3) | (0, 7) => {
            let imm = (bits(6, 5) << 6 | bits(12, 10) << 3) as i32;
            if bit(15) == 0 {
                i_type(0x03, 3, rdp, rs1p, imm)
            } else {
                s_type(3, rs1p, rdp, imm)
            }
        }

        // Quadrant 1
        (1, 0) => addi(rd, rd, imm6),
        (1, 1) if rd != 0 => i_type(0x1b, 0, rd, rd, imm6),
        (1, 2) => addi(rd, 0, imm6),
        (1, 3) if rd == 2 => {
            let imm = bit(12) << 9 | bits(4, 3) << 7 | bit(5) << 6 | bit(2) << 5 | bit(6) << 4;
            if imm == 0 {
                return 0;
            }
            addi(2, 2, sext(imm, 10))
        }
        (1, 3) => {
            if imm6 == 0 {
                return 0;
            }
            (imm6 as u32) << 12 | rd << 7 | 0x37
        }
        (1, 4) => match bits(11, 10) {
            0 => i_type(0x13, 5, rs1p, rs1p, shamt as i32),
            1 => i_type(0x13, 5, rs1p, rs1p, (0x400 | shamt) as i32),
            2 => i_type(0x13, 7, rs1p, rs1p, imm6),
            _ => {
                let (opcode, f7, f3) = match (bit(12), bits(6, 5)) {
                    (0, 0) => (0x33, 0x20, 0),
                    (0, 1) => (0x33, 0, 4),
                    (0, 2) => (0x33, 0, 6),
                    (0, 3) => (0x33, 0, 7),
                    (1, 0) => (0x3b, 0x20, 0),
                    (1, 1) => (0x3b, 0, 0),
                    _ => return 0,
                };
                r_type(opcode, f3, f7, rs1p, rs1p, rdp)
            }
        },
        (1, 5) => {
            let imm = bit(12) << 11
                | bit(8) << 10
                | bits(10, 9) << 8
                | bit(6) << 7
                | bit(7) << 6
                | bit(2) << 5
                | bit(11) << 4
                | bits(5, 3) << 1;
            j_type(0, sext(imm, 12))
        }
        (1, f3 @ (6 | 7)) => {
            let imm =
                bit(12) << 8 | bits(6, 5) << 6 | bit(2) << 5 | bits(11, 10) << 3 | bits(4, 3) << 1;
            b_type(f3 - 6, rs1p, 0, sext(imm, 9))
        }

        // Quadrant 2
        (2, 0) => i_type(0x13, 1, rd, rd, shamt as i32),
        (2, 2) if rd != 0 => {
            i_type(0x03, 2, rd, 2, (bits(3, 2) << 6 | bit(12) << 5 | bits(6, 4) << 2) as i32)
        }
        (2, 3) if rd != 0 => {
            i_type(0x03, 3, rd, 2, (bits(4, 2) << 6 | bit(12) << 5 | bits(6, 5) << 3) as i32)
        }
        (2, 4) => match (bit(12), rd, rs2) {
            (0, 0, 0) => 0,
            (0, _, 0) => i_type(0x67, 0, 0, rd, 0),
            (0, _, _) => r_type(0x33, 0, 0, rd, 0, rs2),
            (_, 0, 0) => 0x0010_0073,
            (_, _, 0) => i_type(0x67, 0, 1, rd, 0),
            (_, _, _) => r_type(0x33, 0, 0, rd, rd, rs2),
        },
        (2, 6) => s_type(2, 2, rs2, (bits(8, 7) << 6 | bits(12, 9) << 2) as i32),
        (2, 7) => s_type(3, 2, rs2, (bits(9, 7) << 6 | bits(12, 10) << 3) as i32),
        _ => 0,
    }
}

fn i_type(opcode: u32, f3: u32, rd: u32, rs1: u32, imm: i32) -> u32 {
    (imm as u32) << 20 | rs1 << 15 | f3 << 12 | rd << 7 | opcode
}

fn r_type(opcode: u32, f3: u32, f7: u32, rd: u32, rs1: u32, rs2: u32) -> u32 {
    f7 << 25 | rs2 << 20 | rs1 << 15 | f3 << 12 | rd << 7 | opcode
}

fn s_type(f3: u32, rs1: u32, rs2: u32, imm: i32) -> u32 {
    let imm = imm as u32;
    (imm >> 5 & 0x7f) << 25 | rs2 << 20 | rs1 << 15 | f3 << 12 | (imm & 31) << 7 | 0x23
}

fn b_type(f3: u32, rs1: u32, rs2: u32, imm: i32) -> u32 {
    let imm = imm as u32;
    (imm >> 12 & 1) << 31
        | (imm >> 5 & 63) << 25
        | rs2 << 20
        | rs1 << 15
        | f3 << 12
        | (imm >> 1 & 15) << 8
        | (imm >> 11 & 1) << 7
        | 0x63
}

fn j_type(rd: u32, imm: i32) -> u32 {
    let imm = imm as u32;
    (imm >> 20 & 1) << 31
        | (imm >> 1 & 1023) << 21
        | (imm >> 11 & 1) << 20
        | imm & 0xff000
        | rd << 7
        | 0x6f
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insn_is_eight_bytes() {
        assert_eq!(std::mem::size_of::<Insn>(), 8);
    }

    #[test]
    fn register_fields_stay_in_range() {
        // Every compressed encoding, and a stride through the wide ones.
        let check = |bits: u32| {
            let insn = decode(bits);
            assert!(insn.rd() < REGS && insn.rs1() < REGS && insn.rs2() < REGS);
            assert_ne!(insn.rd(), 0, "writes to x0 go to the sink");
            assert!(matches!(insn.halfwords(), 1 | 2));
        };
        (0..=u16::MAX as u32).filter(|b| b & 3 != 3).for_each(check);
        (0..1u32 << 20).for_each(|i| check(i.wrapping_mul(0x9e37_79b1) | 3));
    }

    #[test]
    fn compressed_forms_expand_to_known_encodings() {
        // Pairs taken from `riscv64-unknown-elf-objdump -d` output.
        let same = |c: u16, w: u32| {
            assert_eq!(decode(c as u32), decode(w).compressed(), "{c:#06x} against {w:#010x}")
        };
        same(0x1141, 0xff01_0113); // addi sp,sp,-16
        same(0xe406, 0x0011_3423); // sd ra,8(sp)
        same(0x60a2, 0x0081_3083); // ld ra,8(sp)
        same(0x8082, 0x0000_8067); // ret
        same(0x4501, 0x0000_0513); // li a0,0
        same(0x852e, 0x00b0_0533); // mv a0,a1
        same(0x9002, 0x0010_0073); // ebreak
        same(0x7139, 0xfc01_0113); // addi sp,sp,-64
        same(0x0800, 0x0101_0413); // addi s0,sp,16
        same(0x639c, 0x0007_b783); // ld a5,0(a5)
    }
}
