use formation_store::HomeStore;
use formation_store::contract::{GroupSeatState, HookProvider};

use crate::app::mail::{Outcome, Reach, SeatRef, ack, join, reach, send, who};
use crate::composition::{HomeJoinContext, open_group};

#[test]
fn absence_holds_new_mail_and_preserves_replays() -> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let group = open_group(root.path(), "g-1");
    let ctx = HomeJoinContext {
        group,
        home: HomeStore::open(root.path())?,
        session: None,
    };
    for seat in ["colonel", "captain"] {
        join::run(&ctx, &crate::Env::default(), seat.into(), None, 0)?;
    }
    let HomeJoinContext {
        home: store, group, ..
    } = ctx;
    let colonel = SeatRef::Name("colonel");
    let captain = SeatRef::Name("captain");
    let send = |now, id: &str, body| {
        let draft = send::Draft {
            to: "captain",
            id: id.into(),
            body,
            reply_to: None,
        };
        send::commit(&store, &group, colonel, now, draft)
    };

    let (
        Outcome::Sent {
            receipt,
            recipient: Some(Reach::Away),
            ..
        },
        true,
    ) = send(100, "first", "hello")?
    else {
        panic!("send outcome")
    };
    who::run(&store, &group, captain, 100)?;
    let near = send(150, "second", "more")?;
    let state = |sent: &(Outcome, bool)| match sent {
        (Outcome::Sent { recipient, .. }, true) => *recipient,
        _ => None,
    };
    assert_eq!(state(&near), Some(Reach::Listening));
    let late = send(190, "third", "again")?;
    assert_eq!(state(&late), Some(Reach::Away));

    let replay = send(190, "first", "hello")?;
    assert!(matches!(replay, (Outcome::Sent { receipt: id, .. }, false) if id == receipt));

    ack::run(&store, &group, captain, 190, vec![receipt])?;
    assert_eq!(
        store
            .read()?
            .group(&group)?
            .messages()
            .unread("captain")?
            .len(),
        2
    );
    Ok(())
}

/// The states a host decides, which no fixture of the executable reaches for every provider.
#[test]
fn a_seats_reach_follows_its_host_and_its_waiter() -> Result<(), Box<dyn std::error::Error>> {
    use HookProvider::{Antigravity, Claude, Codex};
    use Reach::{Away, Listening, Working};

    // Provider, busy, live waiter, wake requested, age of the oldest waiting mail, seconds since
    // the last activity, reach.
    let rows = [
        (Some(Claude), Some(false), true, false, None, 10, Listening),
        (Some(Claude), Some(false), false, false, None, 10, Away),
        (Some(Claude), Some(true), false, false, None, 4_000, Working),
        (
            Some(Codex),
            Some(false),
            false,
            false,
            None,
            4_000,
            Listening,
        ),
        (
            Some(Codex),
            Some(false),
            false,
            true,
            Some(0),
            4_000,
            Listening,
        ),
        (
            Some(Codex),
            Some(false),
            false,
            true,
            Some(119),
            4_000,
            Listening,
        ),
        (
            Some(Codex),
            Some(false),
            false,
            true,
            Some(120),
            4_000,
            Away,
        ),
        (Some(Codex), Some(false), false, true, None, 10, Away),
        (Some(Codex), None, false, false, None, 10, Away),
        (Some(Codex), Some(true), false, false, None, 10, Working),
        (
            Some(Antigravity),
            Some(false),
            false,
            false,
            None,
            10,
            Listening,
        ),
        (
            Some(Antigravity),
            Some(false),
            false,
            false,
            None,
            4_000,
            Away,
        ),
        (None, None, false, false, None, 10, Listening),
        (None, None, false, false, None, 4_000, Away),
    ];
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let group = open_group(root.path(), "g-1");
    for (hook_provider, hook_busy, waiter, wake_requested, age, idle, expected) in rows {
        let mut seat = GroupSeatState {
            group_id: group.clone(),
            name: "captain".into(),
            generation: 1,
            session_id: None,
            seen: 10_000 - idle,
            hook_provider,
            hook_busy,
            wake_requested,
            retired_at: None,
        };
        let row = format!(
            "{hook_provider:?} busy {hook_busy:?} waiter {waiter} wake {wake_requested} \
             mail age {age:?} idle {idle}"
        );
        let waiting = age.map(|age| 10_000 - age);
        assert_eq!(reach::of(&seat, waiter, waiting, 10_000), expected, "{row}");
        seat.retired_at = Some(9_999);
        assert_eq!(
            reach::of(&seat, waiter, waiting, 10_000),
            Away,
            "retired {row}"
        );
    }
    Ok(())
}
