//! Polling loop, transactional handover deduplication, and mail delivery for `formation watch`.

use cw_base::Kind;
use formation_store::contract::WatchEntry;
use std::collections::HashSet;
use std::path::Path;
use std::time::{Duration, Instant};

use super::room::{Occupant, Room, RoomTx};
use super::{
    Command, Ctx, Error, Failure, Item, Outcome, ProbeLimits, ProbeOutput, ProbeRunner, SeatRef,
    rule,
};

const SLEEP_SLICE: Duration = Duration::from_millis(50);

pub(super) enum ProbeVerdict {
    Read(rule::ProbeRead),
    Failed(String),
}

impl ProbeVerdict {
    pub(super) fn from_output(output: ProbeOutput) -> Option<Self> {
        match output {
            ProbeOutput::Cancelled => None,
            ProbeOutput::Failed(message) => Some(Self::Failed(rule::first_line(&message))),
            ProbeOutput::Success { stdout } => Some(match rule::parse_output(&stdout) {
                Ok(read) => Self::Read(read),
                Err(message) => Self::Failed(rule::first_line(&message)),
            }),
        }
    }

    pub(super) fn summary(&self) -> String {
        match self {
            Self::Read(read) => rule::read_result(read.items.len(), read.warning.is_some()),
            Self::Failed(_) => rule::READ_FAILED.to_owned(),
        }
    }
}

/// What a read has to tell that was not told before.
#[derive(Default)]
struct Changes {
    items: Vec<Item>,
    failures: Vec<Failure>,
}

/// What to do with an incomplete read that has not been reported yet.
#[derive(Clone, Copy)]
enum Failures {
    /// Report it now.
    Report,
    /// Say nothing: many failures are gone at the next read.
    AwaitRepeat,
}

enum MailEntry {
    Item(Item),
    Failure(Failure),
}

impl MailEntry {
    fn line(&self) -> String {
        match self {
            Self::Item(item) => rule::mail_line(&item.probe, &item.text),
            Self::Failure(failure) => rule::failed_mail_line(&failure.probe, &failure.error),
        }
    }
}

pub(super) fn run(
    ctx: &Ctx<'_>,
    room: &Room<'_>,
    caller: SeatRef<'_>,
    cmd: Command<'_>,
) -> Result<Outcome, Error> {
    let probes = rule::parse_probes(&cmd.probes)?;
    let occupant = room.read(|view| view.occupant(caller))?;
    let timeout = cmd
        .timeout
        .unwrap_or_else(|| Duration::from_secs(rule::DEFAULT_WAIT_TIMEOUT_SECONDS));
    let start = Instant::now();
    let mut cycle_start = start;

    loop {
        if cmd.runner.stopped() {
            return Ok(empty_report(false));
        }
        let limits = ProbeLimits {
            probe_timeout: Duration::from_secs(rule::PROBE_TIMEOUT_SECONDS),
            command_remaining: (!timeout.is_zero())
                .then(|| timeout.saturating_sub(start.elapsed())),
        };
        let verdicts = run_probes(&probes, cmd.runner, ctx.cwd, limits);
        if cmd.runner.stopped() {
            return Ok(empty_report(false));
        }
        if verdicts.is_empty() {
            return Ok(empty_report(
                !cmd.runner.stopped() && start.elapsed() >= timeout,
            ));
        }

        let now = (ctx.clock)().unix_timestamp();
        let (items, failed, remaining) = commit_report(room, &occupant, &verdicts, now)?;
        if !items.is_empty() || !failed.is_empty() {
            return Ok(Outcome {
                items,
                failed,
                remaining,
                expired: false,
            });
        }

        let wait = cmd
            .every
            .saturating_sub(cycle_start.elapsed())
            .min(timeout.saturating_sub(start.elapsed()));
        sleep_interruptible(wait, cmd.runner);
        if cmd.runner.stopped() || start.elapsed() >= timeout {
            return Ok(empty_report(!cmd.runner.stopped()));
        }
        cycle_start = Instant::now();
    }
}

fn empty_report(expired: bool) -> Outcome {
    Outcome {
        items: Vec::new(),
        failed: Vec::new(),
        remaining: 0,
        expired,
    }
}

fn sleep_interruptible(duration: Duration, runner: &dyn ProbeRunner) {
    let until = Instant::now();
    while !runner.stopped() {
        let elapsed = until.elapsed();
        if elapsed >= duration {
            break;
        }
        let step = duration.saturating_sub(elapsed).min(SLEEP_SLICE);
        std::thread::sleep(step);
    }
}

/// Runs every probe and returns the verdicts of those that finished. A probe cancelled at the
/// command deadline has no verdict, so it never discards what the others completed.
fn run_probes<'a>(
    probes: &'a [rule::ProbeSpec],
    runner: &(dyn ProbeRunner + Sync),
    cwd: Option<&Path>,
    limits: ProbeLimits,
) -> Vec<(&'a str, ProbeVerdict)> {
    let outputs: Vec<ProbeOutput> = if probes.len() == 1 {
        vec![runner.run(&probes[0].command, cwd, limits, &|| false)]
    } else {
        std::thread::scope(|scope| {
            let handles: Vec<_> = probes
                .iter()
                .map(|probe| {
                    scope.spawn(move || runner.run(&probe.command, cwd, limits, &|| false))
                })
                .collect();
            handles
                .into_iter()
                .map(|handle| match handle.join() {
                    Ok(output) => output,
                    Err(_) => ProbeOutput::Failed("probe worker panicked".to_owned()),
                })
                .collect()
        })
    };

    probes
        .iter()
        .zip(outputs)
        .filter_map(|(probe, output)| {
            ProbeVerdict::from_output(output).map(|verdict| (probe.name.as_str(), verdict))
        })
        .collect()
}

fn commit_report(
    room: &Room<'_>,
    occupant: &Occupant,
    verdicts: &[(&str, ProbeVerdict)],
    now: i64,
) -> Result<(Vec<Item>, Vec<Failure>, usize), Error> {
    room.write(|tx| {
        tx.ensure_current(occupant)?;
        let caller_seat = occupant.seat.as_str();

        let Changes {
            items: mut new_items,
            failures: new_failures,
        } = collect_changes(tx, caller_seat, verdicts, now)?;
        let total_new = new_items.len();
        let remaining = total_new.saturating_sub(rule::MAX_BATCH_ITEMS);
        new_items.truncate(rule::MAX_BATCH_ITEMS);

        for item in &new_items {
            tx.mark_handed(caller_seat, &item.probe, &item.fingerprint, now)?;
        }

        Ok((new_items, new_failures, remaining))
    })
}

/// Why a watch may no longer reach the operator: the seat that set it lost that authority.
pub(super) fn operator_delivery_refusal(
    tx: &RoomTx<'_, '_>,
    recipient: &str,
    added_by: &str,
) -> Result<Option<String>, Error> {
    match tx.ensure_may_reach(recipient, added_by) {
        Ok(()) => Ok(None),
        Err(error) if error.kind() == Kind::Refused => Ok(Some(error.code().to_owned())),
        Err(error) => Err(error),
    }
}

/// Mail what one read of `watch` changed, as the reader's seat `caller_seat`.
///
/// `watch` is the entry as it stood before this read, so its last result tells a first failure,
/// which stays in `watch list`, from a repeated one, which is mailed.
pub(super) fn send_changes(
    tx: &RoomTx<'_, '_>,
    caller_seat: &str,
    watch: &WatchEntry,
    verdict: &ProbeVerdict,
    now: i64,
) -> Result<bool, Error> {
    let (recipient, added_by, probe_name) = (
        watch.recipient.as_str(),
        watch.added_by.as_str(),
        watch.name.as_str(),
    );
    if operator_delivery_refusal(tx, recipient, added_by)?.is_some() {
        return Ok(false);
    }
    let failures = if watch
        .last_result
        .as_deref()
        .is_some_and(rule::was_incomplete)
    {
        Failures::Report
    } else {
        Failures::AwaitRepeat
    };
    let mut changes = Changes::default();
    collect_change(
        tx,
        recipient,
        probe_name,
        verdict,
        failures,
        now,
        &mut changes,
    )?;
    let mut entries = Vec::with_capacity(changes.items.len() + changes.failures.len());
    entries.extend(changes.items.into_iter().map(MailEntry::Item));
    entries.extend(changes.failures.into_iter().map(MailEntry::Failure));

    if entries.is_empty() {
        return Ok(false);
    }

    let mut next_seq = tx.next_receipt()?;

    for chunk in entries.chunks(rule::MAX_BATCH_ITEMS) {
        let body = chunk
            .iter()
            .map(MailEntry::line)
            .collect::<Vec<_>>()
            .join("\n");

        let receipt = tx.deliver(caller_seat, recipient, &mut next_seq, &body, now)?;
        tx.mark_watch(receipt, probe_name, added_by)?;
        for entry in chunk {
            if let MailEntry::Item(item) = entry {
                tx.mark_handed(recipient, &item.probe, &item.fingerprint, now)?;
            }
        }
    }

    Ok(true)
}

fn collect_changes(
    tx: &RoomTx<'_, '_>,
    target_seat: &str,
    verdicts: &[(&str, ProbeVerdict)],
    now: i64,
) -> Result<Changes, Error> {
    let mut changes = Changes::default();

    for (probe_name, verdict) in verdicts {
        collect_change(
            tx,
            target_seat,
            probe_name,
            verdict,
            Failures::Report,
            now,
            &mut changes,
        )?;
    }

    Ok(changes)
}

fn collect_change(
    tx: &RoomTx<'_, '_>,
    target_seat: &str,
    probe_name: &str,
    verdict: &ProbeVerdict,
    failures: Failures,
    now: i64,
    changes: &mut Changes,
) -> Result<(), Error> {
    let failure = match verdict {
        ProbeVerdict::Read(read) => {
            let complete = read.warning.is_none();
            let handed = reconcile_remembered(tx, target_seat, probe_name, &read.items, complete)?;
            for line in &read.items {
                if !handed.contains(&line.fingerprint) {
                    changes.items.push(Item {
                        probe: probe_name.to_owned(),
                        fingerprint: line.fingerprint.clone(),
                        text: line.text.clone(),
                    });
                }
            }
            read.warning.as_ref()
        }
        ProbeVerdict::Failed(error) => Some(error),
    };
    if let Some(error) = failure {
        if matches!(failures, Failures::Report)
            && tx.record_failure(target_seat, probe_name, error, now)?
        {
            changes.failures.push(Failure {
                probe: probe_name.to_owned(),
                error: error.clone(),
            });
        }
    } else {
        tx.clear_failure(target_seat, probe_name)?;
    }
    Ok(())
}

/// Ages the fingerprints remembered for one probe against its fresh lines and returns the
/// fingerprints still handed over, so that only unseen lines become new items.
fn reconcile_remembered(
    tx: &RoomTx<'_, '_>,
    target_seat: &str,
    probe_name: &str,
    lines: &[rule::ParsedLine],
    complete: bool,
) -> Result<HashSet<String>, Error> {
    let present: HashSet<&str> = lines.iter().map(|line| line.fingerprint.as_str()).collect();
    let remembered = tx.remembered(target_seat, probe_name)?;
    let mut handed = HashSet::with_capacity(remembered.len());
    for entry in remembered {
        if present.contains(entry.fingerprint.as_str()) {
            if entry.absent_reads > 0 {
                tx.set_absent_reads(target_seat, probe_name, &entry.fingerprint, 0)?;
            }
            handed.insert(entry.fingerprint);
        } else if complete {
            let next_absent = entry.absent_reads.saturating_add(1);
            if next_absent >= rule::FORGET_AFTER_ABSENT_READS {
                tx.forget_handed(target_seat, probe_name, &entry.fingerprint)?;
            } else {
                tx.set_absent_reads(target_seat, probe_name, &entry.fingerprint, next_absent)?;
                handed.insert(entry.fingerprint);
            }
        }
    }
    Ok(handed)
}
