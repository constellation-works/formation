//! Run the room's watch set while holding its reader lease.

use cw_base::{Error, Kind};
use formation_store::contract::{WatchEntry, WatchRole, WatchState};
use std::collections::{HashMap, VecDeque};
use std::error::Error as StdError;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread::Scope;
use std::time::{Duration, Instant};

use super::poll::{ProbeVerdict, operator_delivery_refusal, send_changes};
use super::room::{self, Occupant, Room};
use super::{ProbeLimits, ProbeRunner, rule, unread};
use crate::Env;
use crate::composition::HomeHookContext;
use crate::runtime::{self, App, AuditAction, Ctx, RoomAccess};

const HEARTBEAT: Duration = Duration::from_secs(15);

const LEASE_SECONDS: i64 = 45;

const LEASE_DURATION: Duration = Duration::from_secs(45);

/// How often the reader looks for mail nobody has read.
const UNREAD_INTERVAL: Duration = Duration::from_secs(30);

const PASS_INTERVAL: Duration = Duration::from_secs(1);

const IO_BACKOFF_INITIAL: Duration = Duration::from_secs(1);

const IO_BACKOFF_MAX: Duration = Duration::from_secs(8);

const IO_STOP_POLL: Duration = Duration::from_millis(200);

/// Start the reader or wait as an eligible standby.
pub struct Command<'a> {
    /// The display PID of this invocation.
    pub pid: u32,
    /// Host probe runner and signal observer.
    pub runner: &'a (dyn ProbeRunner + Sync),
    /// Queue a fixed wake for an idle Codex session.
    pub queue: &'a dyn Fn(&str) -> bool,
}

/// A reader invocation exited.
pub struct Outcome {
    /// Room whose reader or standby exited.
    pub room: String,
}

struct ReaderApp<'a>(std::marker::PhantomData<&'a ()>);

impl<'a> App for ReaderApp<'a> {
    type Command = Command<'a>;

    type Outcome = Outcome;

    fn room_access<'cmd>(_: &'cmd Command<'a>) -> RoomAccess<'cmd> {
        RoomAccess::Member
    }

    fn audit(_: &Command<'a>) -> Option<AuditAction> {
        None
    }

    fn run(ctx: &Ctx<'_>, cmd: Command<'a>) -> Result<Outcome, Error> {
        let (room, caller) = room::resolve(ctx)?;
        let clock = ctx.clock;
        let (occupant, id, role) = room.write(|tx| {
            let occupant = tx.occupant(caller)?;
            let now = clock().unix_timestamp();
            let (id, role) = tx.register(&occupant.seat, cmd.pid, now, now + LEASE_SECONDS)?;
            Ok((occupant, id, role))
        })?;

        let result = std::thread::scope(|scope| {
            Reader::new(ctx, &cmd, room, occupant, id, role).read_set(scope)
        });
        // Release only after cancelling and reaping the probes from this invocation.
        let leave = room.write_unless_closed_group(|tx| tx.leave(id, clock().unix_timestamp()));
        result?;
        leave?;
        Ok(Outcome {
            room: room.name().to_owned(),
        })
    }
}

type WatchKey = (String, String);

type Completed = (WatchEntry, Option<ProbeVerdict>);

struct Job {
    revision: i64,
    cancelled: Arc<AtomicBool>,
    result: Receiver<Completed>,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

enum StorePassError {
    Retry(Error),
    Fatal(Error),
}

struct Reader<'a> {
    room: Room<'a>,
    occupant: Occupant,
    id: i64,
    ctx: &'a Ctx<'a>,
    queue: &'a dyn Fn(&str) -> bool,
    runner: &'a (dyn ProbeRunner + Sync),
    jobs: HashMap<WatchKey, Job>,
    pending: VecDeque<(WatchEntry, ProbeVerdict)>,
    role: WatchRole,
    next_unread: Instant,
    lease_expires_at: Instant,
    io_backoff: Duration,
}

impl<'a> Reader<'a> {
    fn new(
        ctx: &'a Ctx<'a>,
        cmd: &Command<'a>,
        room: Room<'a>,
        occupant: Occupant,
        id: i64,
        role: WatchRole,
    ) -> Self {
        Self {
            room,
            occupant,
            id,
            ctx,
            queue: cmd.queue,
            runner: cmd.runner,
            jobs: HashMap::new(),
            pending: VecDeque::new(),
            role,
            next_unread: Instant::now(),
            lease_expires_at: Instant::now() + ctx.env.wall_duration(LEASE_DURATION),
            io_backoff: ctx.env.wall_duration(IO_BACKOFF_INITIAL),
        }
    }

    /// Record one completed probe and mail what is new. `false` means the group has closed.
    fn commit(&self, watch: &WatchEntry, verdict: &ProbeVerdict) -> Result<bool, Error> {
        let written = self.room.write_unless_closed_group(|tx| {
            let now = (self.ctx.clock)().unix_timestamp();
            if !tx.holds_lease(self.id, now)? {
                return Ok(false);
            }
            tx.ensure_current(&self.occupant)?;
            if let Some(code) = operator_delivery_refusal(tx, &watch.recipient, &watch.added_by)? {
                tx.record_read(watch, now, &format!("refused: {code}"))?;
                return Ok(false);
            }
            if tx.record_read(watch, now, &verdict.summary())? {
                return send_changes(tx, &self.occupant.seat, watch, verdict, now);
            }
            Ok(false)
        })?;
        let Some(inserted) = written else {
            return Ok(false);
        };
        if inserted {
            crate::app::wake::after_commit(self.ctx, &watch.recipient, self.queue);
        }
        Ok(true)
    }

    /// Tell the owners of mail that lies unread at a seat nothing will wake.
    fn tell_of_unread_mail(&self) -> Result<(), Error> {
        let told = self.room.write_unless_closed_group(|tx| {
            let now = (self.ctx.clock)().unix_timestamp();
            if !tx.holds_lease(self.id, now)? {
                return Ok(Vec::new());
            }
            tx.ensure_current(&self.occupant)?;
            unread::tell_owners(tx, &self.occupant.seat, now)
        })?;
        for seat in told.unwrap_or_default() {
            crate::app::wake::after_commit(self.ctx, &seat, self.queue);
        }
        Ok(())
    }

    fn read_set<'scope>(&mut self, scope: &'scope Scope<'scope, 'a>) -> Result<(), Error> {
        let mut next_beat = Instant::now() + self.ctx.env.wall_duration(HEARTBEAT);
        while !self.runner.stopped() {
            let pass_start = Instant::now();
            let alive = match self.run_pass(scope, &mut next_beat) {
                Ok(alive) => {
                    self.io_backoff = self.ctx.env.wall_duration(IO_BACKOFF_INITIAL);
                    alive
                }
                Err(StorePassError::Retry(error)) => {
                    if !self.wait_after_io_error(error)? {
                        break;
                    }
                    continue;
                }
                Err(StorePassError::Fatal(error)) => return Err(error),
            };
            if !alive {
                break;
            }

            let next_pass = (pass_start + self.ctx.env.wall_duration(PASS_INTERVAL)).min(next_beat);
            std::thread::sleep(next_pass.saturating_duration_since(Instant::now()));
        }
        Ok(())
    }

    fn run_pass<'scope>(
        &mut self,
        scope: &'scope Scope<'scope, 'a>,
        next_beat: &mut Instant,
    ) -> Result<bool, StorePassError> {
        if !self.pulse(next_beat)? {
            return Ok(false);
        }

        if matches!(self.role, WatchRole::Reader) {
            if !self.commit_completed(next_beat)? {
                return Ok(false);
            }
            let now = (self.ctx.clock)().unix_timestamp();
            let watches = self
                .room
                .read(|view| {
                    if !view.holds_lease(self.id, now)? {
                        return Ok(None);
                    }
                    if !view.current(&self.occupant)? {
                        return Err(room::superseded(&self.occupant.seat));
                    }
                    view.watches().map(Some)
                })
                .map_err(store_err)?;
            let Some(watches) = watches else {
                return Ok(false);
            };
            self.schedule(scope, watches, now)
                .map_err(StorePassError::Fatal)?;
            if Instant::now() >= self.next_unread {
                self.tell_of_unread_mail().map_err(store_err)?;
                self.next_unread = Instant::now() + self.ctx.env.wall_duration(UNREAD_INTERVAL);
            }
        }
        Ok(true)
    }

    fn wait_after_io_error(&mut self, error: Error) -> Result<bool, Error> {
        let now = Instant::now();
        if now >= self.lease_expires_at {
            return Err(error);
        }
        let delay = self
            .io_backoff
            .min(self.lease_expires_at.saturating_duration_since(now));
        let cause = error_chain(&error);
        tracing::warn!(
            code = error.code(),
            error = %cause,
            retry_in_ms = delay.as_millis(),
            "watch reader store error; retrying within lease"
        );
        let max_backoff = self.ctx.env.wall_duration(IO_BACKOFF_MAX);
        self.io_backoff = self.io_backoff.saturating_mul(2).min(max_backoff);
        let stop_poll = self.ctx.env.wall_duration(IO_STOP_POLL);
        let deadline = now + delay;
        while !self.runner.stopped() {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            std::thread::sleep(remaining.min(stop_poll));
        }
        Ok(!self.runner.stopped())
    }

    fn pulse(&mut self, next_beat: &mut Instant) -> Result<bool, StorePassError> {
        let start = Instant::now();
        let beat_due = start >= *next_beat;
        if !beat_due && matches!(self.role, WatchRole::Reader) {
            return Ok(true);
        }
        // A closed group takes no beat: closing it ends this reader.
        let role = self
            .room
            .write_unless_closed_group(|tx| {
                tx.ensure_current(&self.occupant)?;
                let now = (self.ctx.clock)().unix_timestamp();
                let renewal = beat_due.then_some(now + LEASE_SECONDS);
                tx.pulse(self.id, now, renewal)
            })
            .map_err(store_err)?;
        let Some(role) = role.flatten() else {
            return Ok(false);
        };
        self.role = role;
        if beat_due {
            *next_beat = start + self.ctx.env.wall_duration(HEARTBEAT);
            self.lease_expires_at = start + self.ctx.env.wall_duration(LEASE_DURATION);
        }
        Ok(true)
    }

    fn commit_completed(&mut self, next_beat: &mut Instant) -> Result<bool, StorePassError> {
        let mut results = Vec::new();
        self.jobs.retain(|_, job| match job.result.try_recv() {
            Ok(result) => {
                results.push(result);
                false
            }
            Err(TryRecvError::Disconnected) => false,
            Err(TryRecvError::Empty) => true,
        });
        for (watch, verdict) in results {
            if let Some(verdict) = verdict {
                self.pending.push_back((watch, verdict));
            }
        }
        while let Some((watch, verdict)) = self.pending.pop_front() {
            if self.runner.stopped() {
                return Ok(true);
            }
            match self.commit(&watch, &verdict).map_err(store_err) {
                Ok(true) => {}
                Ok(false) => return Ok(false),
                Err(error) => {
                    if matches!(error, StorePassError::Retry(_)) {
                        self.pending.push_front((watch, verdict));
                    }
                    return Err(error);
                }
            }
            // A batch can contain multiple bounded queue calls. Keep the lease
            // renewed between them.
            if !self.pulse(next_beat)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn schedule<'scope>(
        &mut self,
        scope: &'scope Scope<'scope, 'a>,
        watches: Vec<WatchEntry>,
        now: i64,
    ) -> Result<(), Error> {
        let mut current = HashMap::new();
        for watch in watches
            .into_iter()
            .filter(|watch| watch.state == WatchState::On)
        {
            let key = (watch.recipient.clone(), watch.name.clone());
            current.insert(key.clone(), watch.revision);
            if self.jobs.contains_key(&key)
                || watch
                    .last_read
                    .is_some_and(|last| now < last.saturating_add(watch.every))
            {
                continue;
            }

            let cancelled = Arc::new(AtomicBool::new(false));
            let worker_cancelled = Arc::clone(&cancelled);
            let runner = self.runner;
            let probe_timeout = self
                .ctx
                .env
                .wall_duration(Duration::from_secs(rule::PROBE_TIMEOUT_SECONDS));
            let revision = watch.revision;
            // A worker sends one result. The single slot lets it finish before the next pass.
            let (sender, result) = mpsc::sync_channel(1);
            std::thread::Builder::new()
                .spawn_scoped(scope, move || {
                    let limits = ProbeLimits {
                        probe_timeout,
                        command_remaining: None,
                    };
                    let output = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        runner.run(&watch.command, Some(Path::new(&watch.cwd)), limits, &|| {
                            worker_cancelled.load(Ordering::Relaxed)
                        })
                    }))
                    .unwrap_or_else(|_| super::ProbeOutput::Failed("probe worker panicked".into()));
                    let _ = sender.send((watch, ProbeVerdict::from_output(output)));
                })
                .map_err(|error| Error::new(Kind::Io, "probe_worker", error))?;
            self.jobs.insert(
                key,
                Job {
                    revision,
                    cancelled,
                    result,
                },
            );
        }
        for (key, job) in &self.jobs {
            if current.get(key) != Some(&job.revision) {
                job.cancelled.store(true, Ordering::Relaxed);
            }
        }
        Ok(())
    }
}

/// Read the group's watches inside a waiting hook while nobody else does, and until `wait`, one
/// bounded step of that hook's own wait, returns `false`.
///
/// Returns at once when the hook's seat has no watch that lacks a reader. A store error or a lost
/// lease only ends the reading: the caller goes on waiting and may call again.
pub(in crate::app) fn read_while_waiting(
    ctx: &Ctx<'_>,
    hook: &HomeHookContext,
    cmd: &Command<'_>,
    mut wait: impl FnMut() -> bool,
) -> Result<(), Error> {
    let room = Room::Group {
        home: &hook.home,
        id: &hook.group,
    };
    let now = || (ctx.clock)().unix_timestamp();
    if !room.read(|view| view.lacks_reader(&hook.seat, now()))? {
        return Ok(());
    }
    let occupant = Occupant::bound(&hook.seat, hook.generation);
    let id = room.write_unless_closed_group(|tx| {
        tx.ensure_current(&occupant)?;
        let now = now();
        tx.register_vacant(&hook.seat, cmd.pid, now, now + LEASE_SECONDS)
    })?;
    let Some(id) = id.flatten() else {
        return Ok(());
    };

    let result = std::thread::scope(|scope| {
        let mut reader = Reader::new(ctx, cmd, room, occupant, id, WatchRole::Reader);
        let mut next_beat = Instant::now() + ctx.env.wall_duration(HEARTBEAT);
        let mut next_pass = Instant::now();
        loop {
            if Instant::now() >= next_pass {
                match reader.run_pass(scope, &mut next_beat) {
                    Ok(true) => next_pass = Instant::now() + ctx.env.wall_duration(PASS_INTERVAL),
                    Ok(false) => return Ok(()),
                    Err(StorePassError::Retry(error) | StorePassError::Fatal(error)) => {
                        return Err(error);
                    }
                }
            }
            if !wait() {
                return Ok(());
            }
        }
    });
    // Release only after cancelling and reaping the probes, as the reader command does.
    let leave = room.write_unless_closed_group(|tx| tx.leave(id, now()));
    result?;
    leave.map(|_| ())
}

/// Run the leased reader and hand its typed outcome to the CLI.
pub fn exec<R>(env: &Env, cmd: Command<'_>, finish: impl FnOnce(Result<Outcome, Error>) -> R) -> R {
    runtime::exec::<ReaderApp<'_>, R>(env, cmd, finish)
}

/// Retry an I/O error, or a lock another connection held past the store's lock wait.
fn store_err(error: Error) -> StorePassError {
    if matches!(error.kind(), Kind::Io | Kind::Busy) {
        StorePassError::Retry(error)
    } else {
        StorePassError::Fatal(error)
    }
}

fn error_chain(error: &Error) -> String {
    let mut text = error.to_string();
    let mut source = StdError::source(error);
    while let Some(cause) = source {
        let part = cause.to_string();
        if !part.is_empty() && !text.contains(&part) {
            text.push_str(": ");
            text.push_str(&part);
        }
        source = cause.source();
    }
    text
}
