use formation_store::HomeStore;

use crate::app::mail::{Outcome, SeatRef, ack, join, send, who};
use crate::composition::open_group;

#[test]
fn absence_holds_new_mail_and_preserves_replays() -> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let group = open_group(root.path(), "g-1");
    let store = HomeStore::open(root.path())?;
    join::run(&store, &group, None, "colonel".into(), 0)?;
    join::run(&store, &group, None, "captain".into(), 0)?;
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
            held: false,
            ..
        },
        true,
    ) = send(100, "first", "hello")?
    else {
        panic!("send outcome")
    };
    who::run(&store, &group, captain, 100)?;
    let near = send(150, "second", "more")?;
    assert!(matches!(near, (Outcome::Sent { held: true, .. }, true)));
    let late = send(190, "third", "again")?;
    assert!(matches!(late, (Outcome::Sent { held: false, .. }, true)));

    let replay = send(190, "first", "hello")?;
    assert!(matches!(replay, (Outcome::Sent { receipt: id, .. }, false) if id == receipt));

    ack::run(&store, &group, captain, 190, receipt)?;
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
