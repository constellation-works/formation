//! The order of a group change and a later writer, which the built binary cannot hold still.

use crate::app::mail;
use crate::app::roster::staffing::{UpdateChange, UpdateRequest, update_then};
use crate::app::roster::{Command, GroupStatus, OpenRequest, Outcome, exec};
use crate::composition::test_env;
use crate::runtime::Ctx;

const PLAN: &[u8] = include_bytes!("../../../../../../examples/plan.json");

const DUTY: &[u8] = b"[duty.global]\n[duty.lieutenant]\nclosing = \"Finish the report\"\n";

#[test]
#[cfg(unix)]
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a test writes its own duty.toml under a temporary home"
)]
fn group_update_reports_its_own_commit_after_a_later_writer_resumes() {
    use std::os::unix::fs::PermissionsExt;

    let root = cw_testkit::TempRoot::new("FORMATION").unwrap();
    let home = root.home().join(".formation");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::set_permissions(&home, std::fs::Permissions::from_mode(0o700)).unwrap();
    let duty = home.join("duty.toml");
    std::fs::write(&duty, DUTY).unwrap();
    std::fs::set_permissions(&duty, std::fs::Permissions::from_mode(0o600)).unwrap();
    let env = test_env(&home, None, None, None, false);
    let join = |seat: &str, session: &str| {
        let env = test_env(&home, Some("g-23"), None, Some(session), false);
        mail::exec(&env, mail::Command::Join(seat.into()), |joined| {
            let _ = joined.unwrap();
        });
    };
    let opening = OpenRequest {
        attempt: "opening-1".into(),
        scribe_id: Some("g-23".into()),
        title: None,
        from: None,
        plan: PLAN.to_vec(),
    };
    exec(&env, Command::OpenGroup(opening), |opened| {
        let _ = opened.unwrap();
    });
    join("orbit-lt", "orbit-lt-session");

    let ctx = Ctx {
        env: &env,
        mail: None,
        home_group: None,
        home_join: None,
        home_hook: None,
        actor: None,
        cwd: None,
        clock: || time::OffsetDateTime::UNIX_EPOCH,
    };
    let suspend = UpdateRequest {
        group: "g-23".into(),
        revision: 1,
        change: UpdateChange::Suspend(Some("shift over".into())),
    };
    let mut resumed = None;
    let suspended = update_then(&ctx, suspend, || {
        let resume = UpdateRequest {
            group: "g-23".into(),
            revision: 2,
            change: UpdateChange::Resume(None),
        };
        exec(&env, Command::UpdateGroup(resume), |outcome| {
            resumed = Some(outcome.unwrap());
        });
        join("formation-lt", "formation-lt-session");
    })
    .unwrap();

    assert_eq!(suspended.revision, 2, "the suspension's own revision");
    assert_eq!(suspended.status, GroupStatus::Suspended);
    assert!(suspended.suspended_at.is_some());
    assert_eq!(suspended.suspended_reason.as_deref(), Some("shift over"));
    assert_eq!(suspended.joined_seats, 1);
    assert_eq!(
        suspended.closing_duty_gaps,
        ["duty/orbit-lt/closing (orbit-lt closing duty lacks current verified evidence)"]
    );
    let Some(Outcome::GroupChanged(resumed)) = resumed else {
        panic!("the resume reports its group change");
    };
    assert_eq!(resumed.revision, 3, "the resume's own revision");
    assert_eq!(resumed.status, GroupStatus::Active);
    assert_eq!(resumed.suspended_at, None);
}
