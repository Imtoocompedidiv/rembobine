//! Disassembly, with the usual register names and pseudo-instructions.

use crate::isa::{Insn, Op, SINK};
use std::fmt::Write;

#[rustfmt::skip]
pub const REGISTER_NAMES: [&str; 32] = [
    "zero", "ra", "sp", "gp", "tp", "t0", "t1", "t2", "s0", "s1",
    "a0", "a1", "a2", "a3", "a4", "a5", "a6", "a7",
    "s2", "s3", "s4", "s5", "s6", "s7", "s8", "s9", "s10", "s11",
    "t3", "t4", "t5", "t6",
];

/// Register behind a decoded field; the sink is `zero` again.
fn reg(index: usize) -> &'static str {
    if index == SINK as usize {
        "zero"
    } else {
        REGISTER_NAMES[index]
    }
}

pub struct Text {
    pub mnemonic: &'static str,
    pub operands: String,
    /// Destination of a direct jump or branch, or address built by `auipc`.
    pub target: Option<u64>,
}

pub fn disassemble(pc: u64, insn: Insn) -> Text {
    let (rd, rs1, rs2) = (reg(insn.rd()), reg(insn.rs1()), reg(insn.rs2()));
    let imm = insn.imm;
    let zero = |r: &str| r == "zero";
    let near = pc.wrapping_add(imm as i64 as u64);
    let text = |mnemonic, operands| Text { mnemonic, operands, target: None };
    let jump = |mnemonic, before: &str| Text {
        mnemonic,
        operands: format!("{before}{near:x}"),
        target: Some(near),
    };

    use Op::*;
    match insn.op {
        Undecoded | PageEnd | Straddle | Illegal => text("illegal", format!("{:#x}", imm as u32)),
        Lui => text("lui", format!("{rd},{:#x}", imm as u32 >> 12)),
        Auipc => Text {
            mnemonic: "auipc",
            operands: format!("{rd},{:#x}", imm as u32 >> 12),
            target: Some(near),
        },
        Jal if zero(rd) => jump("j", ""),
        Jal if rd == "ra" => jump("jal", ""),
        Jal => jump("jal", &format!("{rd},")),
        Jalr if zero(rd) && rs1 == "ra" && imm == 0 => text("ret", String::new()),
        Jalr if zero(rd) && imm == 0 => text("jr", rs1.into()),
        Jalr if rd == "ra" && imm == 0 => text("jalr", rs1.into()),
        Jalr if zero(rd) => text("jr", format!("{imm}({rs1})")),
        Jalr if rd == "ra" => text("jalr", format!("{imm}({rs1})")),
        Jalr => text("jalr", format!("{rd},{imm}({rs1})")),

        Beq if zero(rs2) => jump("beqz", &format!("{rs1},")),
        Bne if zero(rs2) => jump("bnez", &format!("{rs1},")),
        Blt if zero(rs2) => jump("bltz", &format!("{rs1},")),
        Bge if zero(rs2) => jump("bgez", &format!("{rs1},")),
        Blt if zero(rs1) => jump("bgtz", &format!("{rs2},")),
        Bge if zero(rs1) => jump("blez", &format!("{rs2},")),
        Beq | Bne | Blt | Bge | Bltu | Bgeu => jump(name(insn.op), &format!("{rs1},{rs2},")),

        Lb | Lh | Lw | Ld | Lbu | Lhu | Lwu => text(name(insn.op), format!("{rd},{imm}({rs1})")),
        Sb | Sh | Sw | Sd => text(name(insn.op), format!("{rs2},{imm}({rs1})")),

        Addi if zero(rd) && zero(rs1) && imm == 0 => text("nop", String::new()),
        Addi if zero(rs1) => text("li", format!("{rd},{imm}")),
        Addi if imm == 0 => text("mv", format!("{rd},{rs1}")),
        Add if zero(rs1) => text("mv", format!("{rd},{rs2}")),
        Addiw if imm == 0 => text("sext.w", format!("{rd},{rs1}")),
        Xori if imm == -1 => text("not", format!("{rd},{rs1}")),
        Sltiu if imm == 1 => text("seqz", format!("{rd},{rs1}")),
        Andi if imm == 255 => text("zext.b", format!("{rd},{rs1}")),
        Sub if zero(rs1) => text("neg", format!("{rd},{rs2}")),
        Subw if zero(rs1) => text("negw", format!("{rd},{rs2}")),
        Sltu if zero(rs1) => text("snez", format!("{rd},{rs2}")),
        Addi | Slti | Sltiu | Xori | Ori | Andi | Slli | Srli | Srai | Addiw | Slliw | Srliw
        | Sraiw => text(name(insn.op), format!("{rd},{rs1},{imm}")),
        Add | Sub | Sll | Slt | Sltu | Xor | Srl | Sra | Or | And | Addw | Subw | Sllw | Srlw
        | Sraw | Mul | Mulh | Mulhsu | Mulhu | Div | Divu | Rem | Remu | Mulw | Divw | Divuw
        | Remw | Remuw => text(name(insn.op), format!("{rd},{rs1},{rs2}")),

        LrW | LrD => text(name(insn.op), format!("{rd},({rs1})")),
        ScW | ScD | AmoSwapW | AmoAddW | AmoXorW | AmoAndW | AmoOrW | AmoMinW | AmoMaxW
        | AmoMinuW | AmoMaxuW | AmoSwapD | AmoAddD | AmoXorD | AmoAndD | AmoOrD | AmoMinD
        | AmoMaxD | AmoMinuD | AmoMaxuD => text(name(insn.op), format!("{rd},{rs2},({rs1})")),

        Fence | FenceI | Ecall | Ebreak | Sret | Mret | Wfi => text(name(insn.op), String::new()),
        SfenceVma if zero(rs1) && zero(rs2) => text("sfence.vma", String::new()),
        SfenceVma => text("sfence.vma", format!("{rs1},{rs2}")),

        Csrrs if insn.rs1() == 0 => text("csrr", format!("{rd},{}", csr(imm))),
        Csrrw if zero(rd) => text("csrw", format!("{},{rs1}", csr(imm))),
        Csrrs if zero(rd) => text("csrs", format!("{},{rs1}", csr(imm))),
        Csrrc if zero(rd) => text("csrc", format!("{},{rs1}", csr(imm))),
        Csrrwi if zero(rd) => text("csrwi", format!("{},{}", csr(imm), insn.rs1())),
        Csrrsi if zero(rd) => text("csrsi", format!("{},{}", csr(imm), insn.rs1())),
        Csrrci if zero(rd) => text("csrci", format!("{},{}", csr(imm), insn.rs1())),
        Csrrw | Csrrs | Csrrc => text(name(insn.op), format!("{rd},{},{rs1}", csr(imm))),
        Csrrwi | Csrrsi | Csrrci => {
            text(name(insn.op), format!("{rd},{},{}", csr(imm), insn.rs1()))
        }
    }
}

#[rustfmt::skip]
fn name(op: Op) -> &'static str {
    use Op::*;
    match op {
        Undecoded | PageEnd | Straddle | Illegal => "illegal",
        Lui => "lui", Auipc => "auipc", Jal => "jal", Jalr => "jalr",
        Beq => "beq", Bne => "bne", Blt => "blt", Bge => "bge", Bltu => "bltu", Bgeu => "bgeu",
        Lb => "lb", Lh => "lh", Lw => "lw", Ld => "ld", Lbu => "lbu", Lhu => "lhu", Lwu => "lwu",
        Sb => "sb", Sh => "sh", Sw => "sw", Sd => "sd",
        Addi => "addi", Slti => "slti", Sltiu => "sltiu", Xori => "xori", Ori => "ori",
        Andi => "andi", Slli => "slli", Srli => "srli", Srai => "srai",
        Add => "add", Sub => "sub", Sll => "sll", Slt => "slt", Sltu => "sltu", Xor => "xor",
        Srl => "srl", Sra => "sra", Or => "or", And => "and",
        Addiw => "addiw", Slliw => "slliw", Srliw => "srliw", Sraiw => "sraiw",
        Addw => "addw", Subw => "subw", Sllw => "sllw", Srlw => "srlw", Sraw => "sraw",
        Mul => "mul", Mulh => "mulh", Mulhsu => "mulhsu", Mulhu => "mulhu",
        Div => "div", Divu => "divu", Rem => "rem", Remu => "remu",
        Mulw => "mulw", Divw => "divw", Divuw => "divuw", Remw => "remw", Remuw => "remuw",
        LrW => "lr.w", LrD => "lr.d", ScW => "sc.w", ScD => "sc.d",
        AmoSwapW => "amoswap.w", AmoAddW => "amoadd.w", AmoXorW => "amoxor.w",
        AmoAndW => "amoand.w", AmoOrW => "amoor.w", AmoMinW => "amomin.w",
        AmoMaxW => "amomax.w", AmoMinuW => "amominu.w", AmoMaxuW => "amomaxu.w",
        AmoSwapD => "amoswap.d", AmoAddD => "amoadd.d", AmoXorD => "amoxor.d",
        AmoAndD => "amoand.d", AmoOrD => "amoor.d", AmoMinD => "amomin.d",
        AmoMaxD => "amomax.d", AmoMinuD => "amominu.d", AmoMaxuD => "amomaxu.d",
        Fence => "fence", FenceI => "fence.i",
        Ecall => "ecall", Ebreak => "ebreak", Sret => "sret", Mret => "mret", Wfi => "wfi",
        SfenceVma => "sfence.vma",
        Csrrw => "csrrw", Csrrs => "csrrs", Csrrc => "csrrc",
        Csrrwi => "csrrwi", Csrrsi => "csrrsi", Csrrci => "csrrci",
    }
}

fn csr(number: i32) -> String {
    let name = match number {
        0x100 => "sstatus",
        0x104 => "sie",
        0x105 => "stvec",
        0x106 => "scounteren",
        0x140 => "sscratch",
        0x141 => "sepc",
        0x142 => "scause",
        0x143 => "stval",
        0x144 => "sip",
        0x180 => "satp",
        0x300 => "mstatus",
        0x301 => "misa",
        0x302 => "medeleg",
        0x303 => "mideleg",
        0x304 => "mie",
        0x305 => "mtvec",
        0x340 => "mscratch",
        0x341 => "mepc",
        0x342 => "mcause",
        0x343 => "mtval",
        0x344 => "mip",
        0xc00 => "cycle",
        0xc01 => "time",
        0xc02 => "instret",
        _ => {
            let mut hex = String::new();
            let _ = write!(hex, "{number:#x}");
            return hex;
        }
    };
    name.into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::isa::decode;

    fn show(pc: u64, bits: u32) -> String {
        let text = disassemble(pc, decode(bits));
        format!("{} {}", text.mnemonic, text.operands).trim_end().into()
    }

    #[test]
    fn prints_what_objdump_prints() {
        assert_eq!(show(0x1000, 0xff01_0113), "addi sp,sp,-16");
        assert_eq!(show(0x1000, 0x8082), "ret");
        assert_eq!(show(0x1000, 0x4501), "li a0,0");
        assert_eq!(show(0x1000, 0x0000_0073), "ecall");
        assert_eq!(show(0x1000, 0x1002_7073), "csrci sstatus,4");
        assert_eq!(show(0x1000, 0x0011_3423), "sd ra,8(sp)");
        assert_eq!(show(0x1000, 0xfe05_1ee3), "bnez a0,ffc");
        assert_eq!(show(0x1000, 0x0080_00ef), "jal 1008");
    }
}
