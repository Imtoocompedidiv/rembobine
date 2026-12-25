//! The code of the guest's programs, as their files hold it.
//!
//! Linux fills the page tables of a process on demand, and a forked process
//! starts without the pages of its code. The functions active in it may then
//! be in no memory it can reach, but the initramfs still has them.

/// Executable segments, with their addresses, of the programs in a cpio
/// archive of the "newc" format.
pub fn code_segments(mut archive: &[u8]) -> Vec<(u64, Box<[u8]>)> {
    let mut segments = Vec::new();
    while let Some((file, rest)) = first_file(archive) {
        if file.starts_with(b"\x7fELF") {
            segments.extend(executable(file).unwrap_or_default());
        }
        archive = rest;
    }
    segments
}

/// Contents of the first file, and what follows it.
fn first_file(archive: &[u8]) -> Option<(&[u8], &[u8])> {
    const HEADER: usize = 110;
    let header = archive.get(..HEADER)?.strip_prefix(b"070701")?;
    let field = |index: usize| {
        let digits = std::str::from_utf8(&header[index * 8..][..8]).ok()?;
        usize::from_str_radix(digits, 16).ok()
    };
    let (size, name) = (field(6)?, field(11)?);
    let start = (HEADER + name).next_multiple_of(4);
    let end = start.checked_add(size)?;
    let rest = archive.get(end.next_multiple_of(4)..).unwrap_or_default();
    Some((archive.get(start..end)?, rest))
}

fn executable(elf: &[u8]) -> Option<Vec<(u64, Box<[u8]>)>> {
    let read = |at: usize, len: usize| {
        let mut bytes = [0; 8];
        bytes[..len].copy_from_slice(elf.get(at..at.checked_add(len)?)?);
        Some(u64::from_le_bytes(bytes))
    };
    let (table, size, count) = (read(32, 8)?, read(54, 2)?, read(56, 2)?);
    let mut segments = Vec::new();
    for index in 0..count {
        let header = usize::try_from(table.checked_add(index * size)?).ok()?;
        let (kind, flags) = (read(header, 4)?, read(header.checked_add(4)?, 4)?);
        const LOAD: u64 = 1;
        const EXECUTABLE: u64 = 1;
        if kind == LOAD && flags & EXECUTABLE != 0 {
            let (offset, address) = (read(header + 8, 8)? as usize, read(header + 16, 8)?);
            let end = offset.checked_add(read(header + 32, 8)? as usize)?;
            segments.push((address, elf.get(offset..end)?.into()));
        }
    }
    Some(segments)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, contents: &[u8]) -> Vec<u8> {
        let mut out = b"070701".to_vec();
        let mut fields = [0; 13];
        (fields[6], fields[11]) = (contents.len(), name.len() + 1);
        fields.iter().for_each(|f| out.extend(format!("{f:08x}").bytes()));
        for part in [name.as_bytes(), b"\0"] {
            out.extend(part);
        }
        out.resize(out.len().next_multiple_of(4), 0);
        out.extend(contents);
        out.resize(out.len().next_multiple_of(4), 0);
        out
    }

    #[test]
    fn finds_the_code_of_the_programs_and_nothing_else() {
        let mut elf = vec![0; 200];
        elf[..4].copy_from_slice(b"\x7fELF");
        (elf[32], elf[54], elf[56]) = (64, 56, 2);
        // A segment of data, then one of code: 5 bytes at offset 190.
        (elf[64], elf[68]) = (1, 6);
        (elf[120], elf[124], elf[128], elf[137], elf[152]) = (1, 5, 190, 0x10, 5);
        elf[190..195].copy_from_slice(b"hello");

        let archive =
            [entry("notes", b"text"), entry("bin/a", &elf), entry("TRAILER!!!", b"")].concat();
        assert_eq!(code_segments(&archive), [(0x1000, b"hello".as_slice().into())]);
        // Cut anywhere, it is read as far as it goes.
        for len in 0..archive.len() {
            assert!(code_segments(&archive[..len]).len() <= 1);
        }
    }
}
