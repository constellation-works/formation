use formation_store::contract::{GENERAL, LogMessage, ThreadLink};
use formation_store::{GroupId, GroupSnapshot, HomeStore, LogQuery, Snapshot};
use std::collections::HashMap;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use super::thread::Threads;
use super::{ADMIRAL, Error, LogOptions, Outcome, SeatRef, refused};

pub(in crate::app) fn caller(
    snapshot: &Snapshot,
    caller: SeatRef<'_>,
) -> Result<Option<String>, Error> {
    match caller {
        SeatRef::Admiral => Ok(None),
        SeatRef::Name(name) if name == ADMIRAL => Ok(None),
        SeatRef::Name(name) if snapshot.seats().contains(name)? => Ok(Some(name.to_owned())),
        SeatRef::Name(_) => Err(refused("unknown_seat", "seat never joined this group")),
        SeatRef::Session(session) => {
            snapshot
                .seats()
                .by_session(session)?
                .map(Some)
                .ok_or_else(|| {
                    refused(
                        "seat_required",
                        "seat required: pass --as <seat> or join this group from your session",
                    )
                })
        }
    }
}

pub(in crate::app) fn group_caller(
    snapshot: &GroupSnapshot<'_>,
    caller: SeatRef<'_>,
) -> Result<Option<String>, Error> {
    match caller {
        SeatRef::Admiral => Ok(None),
        SeatRef::Name(name) if name == GENERAL => Ok(None),
        SeatRef::Name(name) if snapshot.seats().contains(name)? => Ok(Some(name.to_owned())),
        SeatRef::Name(name) => Err(refused(
            "unknown_seat",
            format!(
                "seat `{name}` has not joined group `{group}`; \
                 run `formation mail join {name} --group {group}` from the seat's session first",
                group = snapshot.group_id(),
            ),
        )),
        SeatRef::Session(session) => {
            snapshot
                .seats()
                .by_session(session)?
                .map(Some)
                .ok_or_else(|| {
                    refused(
                        "unauthorized_session",
                        "session is not bound to an active seat in this group",
                    )
                })
        }
    }
}

pub(super) fn run(
    snapshot: &Snapshot,
    seat: SeatRef<'_>,
    options: LogOptions,
) -> Result<Outcome, Error> {
    let since = validate_log(&options)?;
    let caller = caller(snapshot, seat)?;
    let history = snapshot.messages();
    log_visible(
        &options,
        since,
        caller.as_deref(),
        |query| read_snapshot(snapshot, query),
        || history.thread_links(),
        |query, include| history.log_matching(query, include),
    )
}

pub(super) fn run_group(
    home: &HomeStore,
    group: &GroupId,
    seat: SeatRef<'_>,
    options: LogOptions,
) -> Result<Outcome, Error> {
    let since = validate_log(&options)?;
    let home_snap = home.read_strict()?;
    let snapshot = home_snap.group(group)?;
    let caller = group_caller(&snapshot, seat)?;
    let history = snapshot.messages();
    log_visible(
        &options,
        since,
        caller.as_deref(),
        |query| history.log(query),
        || history.thread_links(),
        |query, include| history.log_matching(query, include),
    )
}

fn log_visible(
    options: &LogOptions,
    since: Option<i64>,
    caller: Option<&str>,
    log: impl FnOnce(&LogQuery<'_>) -> Result<Vec<LogMessage>, Error>,
    thread_links: impl FnOnce() -> Result<Vec<ThreadLink>, Error>,
    log_matching: impl FnOnce(
        &LogQuery<'_>,
        &mut dyn FnMut(i64) -> bool,
    ) -> Result<Vec<LogMessage>, Error>,
) -> Result<Outcome, Error> {
    let query = LogQuery {
        caller,
        seat: options.seat.as_deref(),
        with: options.with.as_deref(),
        since,
        no_watch: options.no_watch,
        limit: if options.threads {
            i64::MAX
        } else {
            options.limit
        },
        receipts: None,
    };
    if options.threads {
        let threads = Threads::new(thread_links()?);
        let limit = usize::try_from(options.limit).unwrap_or(usize::MAX);
        let mut positions = HashMap::new();
        // Count every matching thread, but only load envelopes from the newest ones.
        let messages = log_matching(&query, &mut |receipt| {
            let next = positions.len();
            *positions.entry(threads.root(receipt)).or_insert(next) < limit
        })?;
        return Ok(Outcome::Threads {
            threads: threads.group(messages),
            total: positions.len(),
            full: options.full,
        });
    }
    Ok(Outcome::Log {
        messages: log(&query)?,
        full: options.full,
    })
}

pub(super) fn show(snapshot: &Snapshot, seat: SeatRef<'_>, receipt: i64) -> Result<Outcome, Error> {
    let caller = caller(snapshot, seat)?;
    let history = snapshot.messages();
    show_visible(
        receipt,
        caller.as_deref(),
        |query| history.log(query),
        || history.thread_links(),
    )
}

pub(super) fn show_group(
    home: &HomeStore,
    group: &GroupId,
    seat: SeatRef<'_>,
    receipt: i64,
) -> Result<Outcome, Error> {
    let home_snap = home.read_strict()?;
    let snapshot = home_snap.group(group)?;
    let caller = group_caller(&snapshot, seat)?;
    let history = snapshot.messages();
    show_visible(
        receipt,
        caller.as_deref(),
        |query| history.log(query),
        || history.thread_links(),
    )
}

fn show_visible(
    receipt: i64,
    caller: Option<&str>,
    log: impl Fn(&LogQuery<'_>) -> Result<Vec<LogMessage>, Error>,
    thread_links: impl FnOnce() -> Result<Vec<ThreadLink>, Error>,
) -> Result<Outcome, Error> {
    let mut query = LogQuery {
        caller: None,
        seat: None,
        with: None,
        since: None,
        no_watch: false,
        limit: 1,
        receipts: Some(std::slice::from_ref(&receipt)),
    };
    let message = log(&query)?
        .pop()
        .ok_or_else(|| refused("unknown_receipt", "receipt not found"))?;
    if caller.is_some_and(|seat| seat != message.sender && seat != message.recipient) {
        return Err(refused(
            "mail_forbidden",
            "receipt is not addressed to or sent by this seat",
        ));
    }
    let others = Threads::new(thread_links()?).others(receipt);
    let mut thread = Vec::new();
    if !others.is_empty() {
        query.caller = caller;
        query.receipts = Some(&others);
        query.limit = i64::MAX;
        thread = log(&query)?;
        thread.reverse();
    }
    let selected = thread.partition_point(|message| message.receipt < receipt);
    thread.insert(selected, message);
    Ok(Outcome::Show { selected, thread })
}

fn validate_log(options: &LogOptions) -> Result<Option<i64>, Error> {
    if options.limit < 1 {
        return Err(refused(
            "invalid_limit",
            "--limit must be a positive integer",
        ));
    }
    parse_since(options.since.as_deref())
}

fn parse_since(raw: Option<&str>) -> Result<Option<i64>, Error> {
    raw.map(|value| {
        OffsetDateTime::parse(value, &Rfc3339)
            .map(|time| time.unix_timestamp() + i64::from(time.nanosecond() > 0))
            .map_err(|_| refused("invalid_since", "--since must be an RFC 3339 timestamp"))
    })
    .transpose()
}

// Read flat history within the caller's snapshot.
pub(crate) fn read_snapshot(
    snapshot: &Snapshot,
    query: &LogQuery<'_>,
) -> Result<Vec<LogMessage>, Error> {
    snapshot.messages().log(query)
}
