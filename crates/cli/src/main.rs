//! Command line companion of the machine: official tests, booting, timing.

use rembobine::{Linux, Machine, Stop, Tape, Typed, COMMAND_LINE, RAM_BYTES};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

const USAGE: &str = "usage:
  rembobine test <directory>                          run the official ISA tests
  rembobine boot <directory> [steps]                  boot Linux and time it
  rembobine digests <directory> <step>=<text>... <step>...
                                                      type, then print state digests";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let ok = match args[..] {
        ["test", dir] => test(Path::new(dir)),
        ["boot", dir] => boot(Path::new(dir), 200_000_000),
        ["boot", dir, steps] => boot(Path::new(dir), steps.parse().expect("a number of steps")),
        ["digests", dir, ref rest @ ..] => digests(Path::new(dir), rest),
        _ => {
            eprintln!("{USAGE}");
            false
        }
    };
    std::process::exit(!ok as i32);
}

/// Tests of optional features that the machine does not have.
const SKIPPED: [(&str, &str); 1] =
    [("rv64mi-p-pmpaddr", "it assumes physical memory protection, and the machine has none")];

/// Runs every ELF file of a directory as an official ISA test: the program
/// reports by writing to its `tohost` symbol, 1 for success.
fn test(dir: &Path) -> bool {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .expect("readable directory")
        .map(|entry| entry.expect("directory entry").path())
        .filter(|path| path.file_name().is_some_and(|n| n.to_string_lossy().starts_with("rv64")))
        .collect();
    files.sort();
    let (mut failed, mut skipped) = (0, 0);
    let mut passed: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for path in &files {
        let name = path.file_name().expect("file name").to_string_lossy().into_owned();
        if let Some((_, reason)) = SKIPPED.iter().find(|(skipped, _)| *skipped == name) {
            println!("{name}: skipped, {reason}");
            skipped += 1;
            continue;
        }
        // rv64ui-p-add: suite, environment, test.
        let split = name.match_indices('-').nth(1).map_or(name.len(), |(at, _)| at);
        match test_one(&std::fs::read(path).expect("readable test")) {
            Ok(()) => passed
                .entry(name[..split].to_string())
                .or_default()
                .push(name[split..].trim_start_matches('-').to_string()),
            Err(reason) => {
                failed += 1;
                println!("FAILED {name}: {reason}");
            }
        }
    }
    for (suite, names) in &passed {
        println!("{suite}: {} passed: {}", names.len(), names.join(" "));
    }
    println!("{} passed, {failed} failed, {skipped} skipped", files.len() - failed - skipped);
    failed == 0 && !files.is_empty()
}

fn test_one(file: &[u8]) -> Result<(), String> {
    let mut machine = Machine::elf(file, 4 << 20).map_err(|e| e.to_string())?;
    let tohost = symbol(file, "tohost").ok_or("no tohost symbol")?;
    let offset = machine.ram().offset(tohost, 8).ok_or("tohost outside RAM")?;
    while machine.state.steps < 10_000_000 {
        let stop = machine.run(machine.state.steps + 10_000);
        match machine.ram().read(offset, 8) {
            0 => {}
            1 => return Ok(()),
            code => return Err(format!("test case {} (tohost {code:#x})", code >> 1)),
        }
        if stop != Stop::Target {
            return Err(format!("{stop:?}"));
        }
    }
    Err(format!("still running at pc {:#x}", machine.state.pc))
}

/// Address of a symbol in an ELF file.
fn symbol(file: &[u8], name: &str) -> Option<u64> {
    let int = |at: usize, n: usize| -> usize {
        file[at..at + n].iter().rev().fold(0, |v, &b| v << 8 | b as usize)
    };
    let sections = int(40, 8);
    let header = |i: usize| sections + i * 64;
    let table = (0..int(60, 2)).map(header).find(|&h| int(h + 4, 4) == 2)?;
    let strings = int(header(int(table + 40, 4)) + 24, 8);
    let (at, size) = (int(table + 24, 8), int(table + 32, 8));
    (at..at + size).step_by(24).find_map(|entry| {
        let start = strings + int(entry, 4);
        let end = start + file[start..].iter().position(|&b| b == 0)?;
        (&file[start..end] == name.as_bytes()).then(|| int(entry + 8, 8) as u64)
    })
}

fn power_on(dir: &Path) -> Machine {
    let image = std::fs::read(dir.join("linux")).expect("kernel image");
    let initramfs = std::fs::read(dir.join("initramfs")).expect("initramfs");
    Machine::linux(&Linux {
        image: &image,
        initramfs: &initramfs,
        command_line: COMMAND_LINE,
        ram_bytes: RAM_BYTES,
    })
    .expect("bootable images")
}

fn boot(dir: &Path, steps: u64) -> bool {
    let mut machine = power_on(dir);
    let start = Instant::now();
    let stop = machine.run(steps);
    let elapsed = start.elapsed().as_secs_f64();
    let sent = machine.take_sent();
    let text: Vec<u8> = sent.iter().map(|s| s.byte).collect();
    println!("{}", String::from_utf8_lossy(&text));
    println!(
        "{stop:?} at step {}, {elapsed:.2} s, {:.0} million steps per second, last character at step {}",
        machine.state.steps,
        machine.state.steps as f64 / elapsed / 1e6,
        sent.last().map_or(0, |s| s.step),
    );
    true
}

/// Replays a session and prints the digest of the whole machine at some steps,
/// to compare with another build. `\r` in a text stands for the Return key.
fn digests(dir: &Path, rest: &[&str]) -> bool {
    let mut tape = Tape::new(power_on(dir), 256 << 20);
    let mut script = Vec::new();
    let mut steps: Vec<u64> = Vec::new();
    for arg in rest {
        let (step, text) = arg.split_once('=').unwrap_or((arg, ""));
        let step = step.parse().expect("a step");
        if text.is_empty() {
            steps.push(step);
        }
        script.extend(text.replace("\\r", "\r").bytes().map(|byte| Typed { step, byte }));
    }
    tape.follow(&script);
    for step in steps {
        tape.run(step, false);
        println!("{} {:016x}", tape.step(), tape.machine().digest());
    }
    true
}
