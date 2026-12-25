//! Loading: a Linux image with its device tree, or a bare ELF file.

use crate::fdt::Fdt;
use crate::hart::TIMEBASE_HZ;
use crate::machine::Machine;
use crate::ram::{PAGE_SIZE, RAM_BASE};

/// What Linux is started with. The machine is a function of these bytes and of
/// what is typed afterwards.
pub struct Linux<'a> {
    pub image: &'a [u8],
    pub initramfs: &'a [u8],
    pub command_line: &'a str,
    pub ram_bytes: usize,
}

pub const COMMAND_LINE: &str = "console=hvc0 earlycon=sbi panic=-1";
pub const RAM_BYTES: usize = 64 << 20;

/// Boot entropy. A constant, so that "random" numbers are the same for
/// everyone until they type something different.
const SEED: [u8; 32] = *b"every tape begins the same way..";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoadError {
    NotLinux,
    TooLarge,
    NotRiscvElf,
}

impl std::fmt::Display for LoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            LoadError::NotLinux => "not a RISC-V Linux image",
            LoadError::TooLarge => "the images do not fit in RAM",
            LoadError::NotRiscvElf => "not a 64-bit RISC-V ELF file",
        })
    }
}

impl std::error::Error for LoadError {}

impl Machine {
    /// Places the kernel at the start of RAM and the initramfs and device tree
    /// at the end, then enters the kernel the way SBI firmware does.
    pub fn linux(boot: &Linux) -> Result<Machine, LoadError> {
        let image = boot.image;
        if image.get(0x38..0x3c) != Some(b"RSC\x05") {
            return Err(LoadError::NotLinux);
        }
        // The header gives the size with .bss, which the file leaves out.
        let size = u64::from_le_bytes(image[0x10..0x18].try_into().expect("8 bytes"));
        let page = PAGE_SIZE as u64;
        let mut machine = Machine::with_firmware(boot.ram_bytes);
        let end = machine.ram_end();
        let initrd = (end - boot.initramfs.len() as u64) & !(page - 1);
        let tree = device_tree(boot, initrd);
        let tree_at = initrd - (tree.len() as u64).next_multiple_of(page);
        if (image.len() as u64).max(size) + RAM_BASE > tree_at {
            return Err(LoadError::TooLarge);
        }
        machine.load(RAM_BASE, image);
        machine.load(tree_at, &tree);
        machine.load(initrd, boot.initramfs);
        machine.state.pc = RAM_BASE;
        machine.state.x[10] = 0; // hart number
        machine.state.x[11] = tree_at;
        Ok(machine)
    }

    /// Loads an ELF file at its physical addresses on a bare machine, ready to
    /// start in machine mode.
    pub fn elf(file: &[u8], ram_bytes: usize) -> Result<Machine, LoadError> {
        let half = |at: usize| Some(u16::from_le_bytes(file.get(at..at + 2)?.try_into().ok()?));
        let word = |at: usize| Some(u64::from_le_bytes(file.get(at..at + 8)?.try_into().ok()?));
        if file.get(..5) != Some(b"\x7fELF\x02") || half(18) != Some(243) {
            return Err(LoadError::NotRiscvElf);
        }
        let mut machine = Machine::bare(ram_bytes);
        let mut load = || {
            machine.state.pc = word(24)?;
            let table = word(32)? as usize;
            for i in 0..half(56)? as usize {
                let header = table + i * half(54)? as usize;
                if file.get(header..header + 4)? != [1, 0, 0, 0] {
                    continue;
                }
                let (offset, pa) = (word(header + 8)? as usize, word(header + 24)?);
                let data = file.get(offset..offset + word(header + 32)? as usize)?;
                machine.ram.offset(pa, word(header + 40)? as usize)?;
                machine.load(pa, data);
            }
            Some(())
        };
        load().ok_or(LoadError::NotRiscvElf)?;
        Ok(machine)
    }
}

fn device_tree(boot: &Linux, initrd: u64) -> Vec<u8> {
    let initrd_end = initrd + boot.initramfs.len() as u64;
    let mut t = Fdt::new();
    t.begin("");
    t.u32("#address-cells", &[2]);
    t.u32("#size-cells", &[2]);
    t.text("compatible", &["rembobine"]);
    t.text("model", &["rembobine"]);
    {
        t.begin("chosen");
        t.text("bootargs", &[boot.command_line]);
        t.u64("linux,initrd-start", &[initrd]);
        t.u64("linux,initrd-end", &[initrd_end]);
        t.bytes("rng-seed", &SEED);
        t.end();
    }
    {
        t.begin("cpus");
        t.u32("#address-cells", &[1]);
        t.u32("#size-cells", &[0]);
        t.u32("timebase-frequency", &[TIMEBASE_HZ]);
        t.begin("cpu@0");
        t.text("device_type", &["cpu"]);
        t.u32("reg", &[0]);
        t.text("status", &["okay"]);
        t.text("compatible", &["riscv"]);
        t.text("riscv,isa", &["rv64imac_zicntr_zicsr_zifencei"]);
        t.text("riscv,isa-base", &["rv64i"]);
        t.text("riscv,isa-extensions", &["i", "m", "a", "c", "zicntr", "zicsr", "zifencei"]);
        t.text("mmu-type", &["riscv,sv39"]);
        t.begin("interrupt-controller");
        t.u32("#interrupt-cells", &[1]);
        t.bytes("interrupt-controller", &[]);
        t.text("compatible", &["riscv,cpu-intc"]);
        t.u32("phandle", &[1]);
        t.end();
        t.end();
        t.end();
    }
    {
        t.begin("memory@80000000");
        t.text("device_type", &["memory"]);
        t.u64("reg", &[RAM_BASE, boot.ram_bytes as u64]);
        t.end();
    }
    t.end();
    t.finish()
}
