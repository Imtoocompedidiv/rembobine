//! The recording: everything needed to put the machine back at any step.
//!
//! A run is determined by the images it booted from and by what was typed, so
//! the tape holds the typed characters with the step at which each was
//! delivered, and snapshots to avoid replaying from the start. Going to a step
//! restores the last snapshot before it and runs forward.
//!
//! Typing somewhere in the past starts a new *take*, which shares everything
//! before that point with the take it leaves. Nothing is ever erased.

use crate::exec::{Nobody, Observer};
use crate::hart::{Halt, State};
use crate::isa::{Insn, Op};
use crate::machine::{Machine, Sent, Stop, Watch};
use crate::mmu::EPOCH;
use crate::pages::{Image, PageStore};
use crate::ram::{PAGE_SIZE, RAM_BASE};

/// A character typed on the console, delivered just before step `step` runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Typed {
    pub step: u64,
    pub byte: u8,
}

/// What the machine did during one epoch, for the drawing of the tape.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Activity {
    /// Steps spent in user mode.
    pub user: u32,
    /// Distinct pages written.
    pub pages: u32,
}

struct Snapshot {
    state: State,
    image: Image,
}

/// One line of history.
pub struct Take {
    /// The take this one left, and the step where it did.
    pub parent: Option<usize>,
    pub start: u64,
    /// Furthest step computed.
    pub end: u64,
    pub halted: Option<Halt>,
    typed: Vec<Typed>,
    sent: Vec<Sent>,
    /// Epochs from `start / EPOCH` on; the first is partial after a branch.
    activity: Vec<Activity>,
    snapshots: Vec<Snapshot>,
}

impl Take {
    fn new(parent: Option<usize>, start: u64) -> Take {
        Take {
            parent,
            start,
            end: start,
            halted: None,
            typed: Vec::new(),
            sent: Vec::new(),
            activity: Vec::new(),
            snapshots: Vec::new(),
        }
    }

    pub fn activity(&self) -> &[Activity] {
        &self.activity
    }
}

pub struct Tape {
    machine: Machine,
    store: PageStore,
    /// What RAM holds, apart from the pages written since.
    resident: Image,
    takes: Vec<Take>,
    current: usize,
    /// Everything typed along the current take, ancestors included, and how
    /// much of it the machine has received.
    script: Vec<Typed>,
    delivered: usize,
    /// How many of the characters sent along the current take are before the
    /// present step.
    sent_before: usize,
    budget: usize,
    /// Start of the replay in progress; its snapshot survives thinning.
    anchor: u64,
    /// User steps already counted in the activity of the tape.
    user_seen: u64,
    divergences: u64,
}

/// Snapshots kept while recording, if the budget allows.
const SNAPSHOTS: u64 = 256;
const SHORTEST_INTERVAL: u64 = 4 * EPOCH;

impl Tape {
    /// Starts recording a machine that has not run yet, keeping snapshots
    /// within `budget` bytes.
    pub fn new(mut machine: Machine, budget: usize) -> Tape {
        assert_eq!(machine.state.steps, 0, "the tape starts with the machine");
        let mut store = PageStore::default();
        machine.ram.take_dirty();
        let image = store.capture_all(&machine.ram);
        let resident = store.share(&image);
        let mut first = Take::new(None, 0);
        first.snapshots.push(Snapshot { state: machine.state.clone(), image });
        Tape {
            machine,
            store,
            resident,
            takes: vec![first],
            current: 0,
            script: Vec::new(),
            delivered: 0,
            sent_before: 0,
            budget,
            anchor: 0,
            user_seen: 0,
            divergences: 0,
        }
    }

    pub fn machine(&self) -> &Machine {
        &self.machine
    }

    pub fn step(&self) -> u64 {
        self.machine.state.steps
    }

    pub fn takes(&self) -> &[Take] {
        &self.takes
    }

    pub fn current(&self) -> usize {
        self.current
    }

    /// Furthest step computed on the current take.
    pub fn end(&self) -> u64 {
        self.takes[self.current].end
    }

    /// Whether the machine is at the end of its history, about to make more.
    pub fn is_live(&self) -> bool {
        self.step() == self.end()
    }

    /// Replays that did not match the recording. Always zero unless the
    /// machine has hidden state, which would be a bug.
    pub fn divergences(&self) -> u64 {
        self.divergences
    }

    pub fn snapshot_count(&self) -> usize {
        self.takes.iter().map(|take| take.snapshots.len()).sum()
    }

    pub fn snapshot_bytes(&self) -> usize {
        self.store.bytes()
    }

    /// The takes leading to `take`, oldest first, each with the step at which
    /// the next one leaves it.
    fn lineage(&self, take: usize) -> Vec<(usize, u64)> {
        let mut path = vec![(take, u64::MAX)];
        let mut at = take;
        while let Some(parent) = self.takes[at].parent {
            path.push((parent, self.takes[at].start));
            at = parent;
        }
        path.reverse();
        path
    }

    /// All characters sent along a take, in order.
    pub fn sent(&self, take: usize) -> impl Iterator<Item = Sent> + '_ {
        self.sent_from(take, 0)
    }

    /// Characters sent along a take, from the `skip`-th on.
    pub fn sent_from(&self, take: usize, mut skip: usize) -> impl Iterator<Item = Sent> + '_ {
        self.lineage(take).into_iter().flat_map(move |(take, until)| {
            let sent = &self.takes[take].sent;
            let sent = &sent[..sent.partition_point(|s| s.step < until)];
            let from = skip.min(sent.len());
            skip -= from;
            sent[from..].iter().copied()
        })
    }

    /// All characters typed along a take, in order.
    pub fn typed(&self, take: usize) -> impl Iterator<Item = Typed> + '_ {
        self.lineage(take).into_iter().flat_map(move |(take, until)| {
            self.takes[take].typed.iter().copied().take_while(move |typed| typed.step < until)
        })
    }

    /// Number of characters on the console at the present step.
    pub fn sent_before(&self) -> usize {
        self.sent_before
    }

    /// Characters typed and not delivered yet.
    pub fn is_input_waiting(&self) -> bool {
        !self.machine.state.input.is_empty() || self.delivered < self.script.len()
    }

    // --- Recording ---------------------------------------------------------

    /// Types on the console. At the end of history this extends the current
    /// take; anywhere else it starts a new one. Returns true in that case.
    pub fn type_bytes(&mut self, bytes: &[u8]) -> bool {
        let step = self.step();
        let branch = !self.is_live();
        if branch {
            self.takes.push(Take::new(Some(self.current), step));
            self.current = self.takes.len() - 1;
            self.script.truncate(self.script.partition_point(|typed| typed.step < step));
        }
        let typed = bytes.iter().map(|&byte| Typed { step, byte });
        self.takes[self.current].typed.extend(typed.clone());
        self.script.extend(typed);
        branch
    }

    /// Prepares a machine that has not started yet to receive the characters
    /// of another recording.
    pub fn follow(&mut self, script: &[Typed]) {
        assert_eq!(self.end(), 0, "only a new tape can follow a script");
        self.takes[0].typed = script.to_vec();
        self.script = script.to_vec();
    }

    /// Runs forward along the current take, replaying what is recorded and
    /// recording what is new.
    pub fn run(&mut self, target: u64, stop_on_sleep: bool) -> Stop {
        self.run_observed(target, stop_on_sleep, &mut Nobody)
    }

    pub fn run_observed<O: Observer>(
        &mut self,
        target: u64,
        stop_on_sleep: bool,
        observer: &mut O,
    ) -> Stop {
        while self.step() < target {
            let step = self.step();
            while let Some(typed) = self.script.get(self.delivered).filter(|t| t.step <= step) {
                self.machine.state.input.push_back(typed.byte);
                self.delivered += 1;
            }
            let next_typed = self.script.get(self.delivered).map_or(u64::MAX, |t| t.step);
            let boundary = (step / EPOCH + 1) * EPOCH;
            // Replaying and recording are never mixed in one stretch.
            let edge = if step < self.end() { self.end() } else { u64::MAX };
            let limit = target.min(boundary).min(next_typed).min(edge);
            let stop = self.machine.run_observed(limit, stop_on_sleep, observer);
            self.log();
            if self.step() == boundary {
                self.at_boundary(target);
            }
            if stop != Stop::Target {
                return stop;
            }
        }
        match self.machine.state.halted {
            Some(halt) => Stop::Halted(halt),
            None => Stop::Target,
        }
    }

    /// Files what the machine just sent, or checks it against the recording.
    fn log(&mut self) {
        let sent = self.machine.take_sent();
        let step = self.step();
        let user = self.machine.state.user_steps_now();
        let user_before = std::mem::replace(&mut self.user_seen, user);
        let pages = std::mem::take(&mut self.machine.pages_written);
        if step <= self.end() {
            if !sent.is_empty() {
                let mut recorded = self.sent_from(self.current, self.sent_before);
                let same = sent.iter().all(|s| recorded.next() == Some(*s));
                drop(recorded);
                self.divergences += !same as u64;
            }
            self.sent_before += sent.len();
            return;
        }
        self.sent_before += sent.len();
        let halted = self.machine.state.halted;
        let take = &mut self.takes[self.current];
        // The step before `step` is the last one that ran.
        let epoch = ((step - 1) / EPOCH - take.start / EPOCH) as usize;
        if take.activity.len() <= epoch {
            take.activity.resize(epoch + 1, Activity::default());
        }
        take.activity[epoch].pages += pages;
        take.activity[epoch].user += (user - user_before) as u32;
        take.sent.extend(sent);
        take.end = step;
        take.halted = halted;
    }

    // --- Snapshots ---------------------------------------------------------

    fn at_boundary(&mut self, target: u64) {
        let step = self.step();
        if let Some((take, index)) = self.snapshot_before(step) {
            let snapshot = &self.takes[take].snapshots[index];
            if snapshot.state.steps == step {
                // A replay went through a snapshot: they must agree.
                if !snapshot.state.same_as(&self.machine.state) {
                    self.divergences += 1;
                }
                let image = self.store.share(&self.takes[take].snapshots[index].image);
                self.replace_resident(image);
                self.machine.ram.take_dirty();
                return;
            }
            let interval = SHORTEST_INTERVAL.max(self.end() / SNAPSHOTS);
            let due = step - snapshot.state.steps >= interval;
            // The last boundary before the destination: stepping back and
            // forth around it will start from here.
            let arrival = target > step && target - step < EPOCH && step < self.end();
            if !due && !arrival {
                return;
            }
            if arrival {
                self.anchor = step;
            }
        }
        self.take_snapshot();
    }

    fn take_snapshot(&mut self) {
        // The TLB is empty at a boundary, so no store fast path remains that
        // would skip marking a page dirty.
        debug_assert_eq!(self.step() % EPOCH, 0);
        let written = self.machine.ram.take_dirty();
        let image = self.store.capture(&self.resident, &self.machine.ram, &written);
        let resident = self.store.share(&image);
        self.replace_resident(resident);
        let state = self.machine.state.clone();
        let step = state.steps;
        // It belongs to the take that was being recorded at that step.
        let owner = self
            .lineage(self.current)
            .into_iter()
            .find(|&(_, until)| step <= until)
            .map_or(self.current, |(take, _)| take);
        let snapshots = &mut self.takes[owner].snapshots;
        let at = snapshots.partition_point(|s| s.state.steps < step);
        snapshots.insert(at, Snapshot { state, image });
        self.thin();
    }

    fn replace_resident(&mut self, image: Image) {
        let old = std::mem::replace(&mut self.resident, image);
        self.store.release(old);
    }

    /// Drops snapshots until the budget is met, always the one whose absence
    /// leaves the smallest gap. This keeps them evenly spread, and with them
    /// the longest replay as short as the budget allows.
    fn thin(&mut self) {
        while self.store.bytes() > self.budget {
            let mut best: Option<(u64, usize, usize)> = None;
            for (t, take) in self.takes.iter().enumerate() {
                for (i, snapshot) in take.snapshots.iter().enumerate() {
                    let step = snapshot.state.steps;
                    let newest = t == self.current && i + 1 == take.snapshots.len();
                    if step == 0 || newest || step == self.anchor {
                        continue;
                    }
                    let before = match i {
                        0 => take.start,
                        _ => take.snapshots[i - 1].state.steps,
                    };
                    let after = take.snapshots.get(i + 1).map_or(take.end, |s| s.state.steps);
                    let gap = after.saturating_sub(before);
                    if best.is_none_or(|(smallest, ..)| gap < smallest) {
                        best = Some((gap, t, i));
                    }
                }
            }
            let Some((_, t, i)) = best else { return };
            let dropped = self.takes[t].snapshots.remove(i);
            self.store.release(dropped.image);
        }
    }

    /// The last snapshot at or before `step` along the current take.
    fn snapshot_before(&self, step: u64) -> Option<(usize, usize)> {
        self.lineage(self.current).into_iter().rev().find_map(|(take, until)| {
            let snapshots = &self.takes[take].snapshots;
            let limit = step.min(until);
            snapshots.partition_point(|s| s.state.steps <= limit).checked_sub(1).map(|i| (take, i))
        })
    }

    // --- Travel ------------------------------------------------------------

    /// Moves to another take, at `step`, which must be part of it. The machine
    /// is put at or before that step; `run` covers the rest.
    pub fn seek_take(&mut self, take: usize, step: u64) {
        self.current = take;
        self.script = self.typed(take).collect();
        self.restore_before(step);
    }

    /// Puts the machine at or before `step` on the current take, as close as
    /// the snapshots allow; `run` covers the rest.
    pub fn seek(&mut self, step: u64) {
        let here = self.step();
        if here <= step {
            let closer = self
                .snapshot_before(step)
                .is_some_and(|(t, i)| self.takes[t].snapshots[i].state.steps > here);
            if !closer {
                return;
            }
        }
        self.restore_before(step);
    }

    fn restore_before(&mut self, step: u64) {
        let (take, index) = self.snapshot_before(step).expect("a snapshot at step 0");
        self.restore(take, index);
    }

    fn restore(&mut self, take: usize, index: usize) {
        let snapshot = &self.takes[take].snapshots[index];
        let written = self.machine.ram.take_dirty();
        let pages = written
            .iter()
            .map(|&page| page as usize)
            .chain(self.store.changes(&self.resident, &snapshot.image))
            .map(|page| (page, self.store.page_of(&snapshot.image, page)));
        self.machine.restore(&snapshot.state, pages);
        let step = snapshot.state.steps;
        let image = self.store.share(&snapshot.image);
        self.user_seen = self.machine.state.user_steps_now();
        self.anchor = step;
        self.replace_resident(image);
        self.delivered = self.script.partition_point(|typed| typed.step < step);
        self.sent_before = self
            .lineage(self.current)
            .into_iter()
            .map(|(take, until)| {
                let limit = step.min(until);
                self.takes[take].sent.partition_point(|s| s.step < limit)
            })
            .sum();
    }

    /// Goes to a step of the current take and stops there.
    pub fn go_to(&mut self, step: u64) {
        self.seek(step);
        self.run(step, false);
    }

    // --- Searches into the past --------------------------------------------

    /// Starts looking for the last step before the present one that satisfies
    /// `what`. The machine moves during the search.
    pub fn search(&mut self, what: Query) -> Search {
        Search { what, before: self.step(), upper: self.step() }
    }

    /// Examines one interval between snapshots, from the most recent back.
    pub fn search_step(&mut self, search: &mut Search) -> Progress {
        if search.upper == 0 {
            return Progress::Absent;
        }
        let (take, index) = self.snapshot_before(search.upper - 1).expect("a snapshot at step 0");
        let lower = self.takes[take].snapshots[index].state.steps;
        let upper = search.upper;
        search.upper = lower;

        if let Query::Write { pa, .. } = search.what {
            // Identical page numbers at both ends: nothing was written.
            let page = (pa - RAM_BASE) as usize / PAGE_SIZE;
            if let Some((t, i)) = self.snapshot_before(upper) {
                let (low, high) =
                    (&self.takes[take].snapshots[index], &self.takes[t].snapshots[i]);
                let untouched = !self.store.differs(&low.image, &high.image, page);
                if high.state.steps == upper && untouched {
                    return Progress::Searching(lower);
                }
            }
        }

        self.restore(take, index);
        let found = match &search.what {
            &Query::Write { pa, len } => {
                // The TLB is empty after a restore, so every store to the
                // page will take the slow path and be seen.
                self.machine.watch = Some(Watch { pa, len, last: None });
                self.run(upper, false);
                self.machine.watch.take().and_then(|watch| watch.last)
            }
            Query::Execute { any_of, sp } => {
                let mut last = LastExecution { any_of, sp: *sp, last: None };
                self.run_observed(upper, false, &mut last);
                last.last
            }
            Query::Register { index } => {
                let mut last = LastResult { register: *index, last: None, attempt: None };
                self.run_observed(upper, false, &mut last);
                let state = &self.machine.state;
                last.settle(state.steps, state.pc, state);
                last.last
            }
        };
        match found {
            Some(step) => Progress::Found(step),
            None if lower == 0 => Progress::Absent,
            None => Progress::Searching(lower),
        }
    }

    /// Runs a search to its end, then returns to the step it started from.
    pub fn find(&mut self, what: Query) -> Option<u64> {
        let mut search = self.search(what);
        let found = loop {
            match self.search_step(&mut search) {
                Progress::Searching(_) => {}
                Progress::Found(step) => break Some(step),
                Progress::Absent => break None,
            }
        };
        self.go_to(search.before);
        found
    }
}

/// What to look for in the past.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Query {
    /// A store to any byte of a physical range within one page.
    Write { pa: u64, len: u64 },
    /// The execution of one of these instructions, optionally with a given
    /// stack pointer to single out one activation of a function.
    Execute { any_of: Vec<u64>, sp: Option<u64> },
    /// An instruction that set a register.
    Register { index: usize },
}

pub struct Search {
    what: Query,
    /// Where the search started.
    pub before: u64,
    upper: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Progress {
    /// Nothing between this step and the start of the search.
    Searching(u64),
    Found(u64),
    /// Never happened since power-on.
    Absent,
}

struct LastExecution<'a> {
    any_of: &'a [u64],
    sp: Option<u64>,
    last: Option<u64>,
}

impl Observer for LastExecution<'_> {
    fn before(&mut self, step: u64, pc: u64, _: Insn, state: &State) -> bool {
        if self.any_of.contains(&pc) && self.sp.is_none_or(|sp| state.x[2] == sp) {
            self.last = Some(step);
        }
        false
    }
}

struct LastResult {
    register: usize,
    last: Option<u64>,
    /// The latest instruction that sets the register, with its address. It
    /// counts once the next step shows that it did not trap.
    attempt: Option<(u64, u64)>,
}

impl LastResult {
    fn settle(&mut self, now: u64, pc: u64, state: &State) {
        if let Some((step, from)) = self.attempt.take() {
            let trapped = now == step + 1 && pc == state.stvec & !3 && state.sepc == from;
            if !trapped {
                self.last = Some(step);
            }
        }
    }
}

impl Observer for LastResult {
    fn before(&mut self, step: u64, pc: u64, insn: Insn, state: &State) -> bool {
        self.settle(step, pc, state);
        // A firmware call answers in a0 and a1.
        let answered = insn.op == Op::Ecall && matches!(self.register, 10 | 11);
        if insn.rd() == self.register || answered {
            self.attempt = Some((step, pc));
        }
        false
    }
}

/// Stops before any of a set of addresses.
pub struct Breakpoints<'a>(pub &'a [u64]);

impl Observer for Breakpoints<'_> {
    fn before(&mut self, _: u64, pc: u64, _: Insn, _: &State) -> bool {
        self.0.contains(&pc)
    }
}
