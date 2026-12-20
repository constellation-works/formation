use formation_store::{GroupId, HomeStore};
use std::time::Instant;

use super::{
    Ctx, Duration, Error, HEARTBEAT_INTERVAL, Outcome, POLL_INTERVAL, SeatRef, Store, touch,
    touch_group,
};

pub(super) fn run(
    ctx: &Ctx<'_>,
    store: &Store,
    caller: SeatRef<'_>,
    timeout: Duration,
) -> Result<Outcome, Error> {
    let start = Instant::now();
    let heartbeat = || store.write(|tx| touch(tx, caller, (ctx.clock)().unix_timestamp()));
    let seat = heartbeat()?;
    let mut refresh = start;

    loop {
        let mail = read_snapshot(&store.read()?, &seat)?;
        if !mail.is_empty() || start.elapsed() >= timeout {
            return Ok(Outcome::Inbox {
                seat,
                messages: mail,
            });
        }

        let remaining = timeout.saturating_sub(start.elapsed());
        std::thread::sleep(POLL_INTERVAL.min(remaining));

        if refresh.elapsed() >= HEARTBEAT_INTERVAL {
            heartbeat()?;
            refresh = Instant::now();
        }
    }
}

pub(super) fn run_group(
    ctx: &Ctx<'_>,
    home: &HomeStore,
    group: &GroupId,
    caller: SeatRef<'_>,
    timeout: Duration,
) -> Result<Outcome, Error> {
    let start = Instant::now();
    let heartbeat = || {
        home.write_group(group, |tx| {
            touch_group(tx, caller, (ctx.clock)().unix_timestamp())
        })
    };
    let seat = heartbeat()?;
    let mut refresh = start;

    loop {
        let mail = home.read()?.group(group)?.messages().unread(&seat)?;
        if !mail.is_empty() || start.elapsed() >= timeout {
            return Ok(Outcome::Inbox {
                seat,
                messages: mail,
            });
        }

        let remaining = timeout.saturating_sub(start.elapsed());
        std::thread::sleep(POLL_INTERVAL.min(remaining));

        if refresh.elapsed() >= HEARTBEAT_INTERVAL {
            heartbeat()?;
            refresh = Instant::now();
        }
    }
}

// Read unread mail without renewing presence.
pub(crate) fn read_snapshot(
    snapshot: &formation_store::Snapshot,
    seat: &str,
) -> Result<Vec<formation_store::contract::Message>, Error> {
    snapshot.messages().unread(seat)
}
