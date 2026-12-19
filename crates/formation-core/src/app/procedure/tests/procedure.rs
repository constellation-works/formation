use cw_base::Error;
use cw_testkit::TempRoot;
use formation_store::Store;
use formation_store::contract::{
    ProcedureAttemptStatus as Status, ProcedurePhase as Phase, ProcedurePhaseState as State,
};
use serde_json::{Value, json};

use crate::Env;
use crate::app::procedure::{
    self, Command, EMPTY_SCOPE, Evidence, Handoff, HandoffItem, Observation, Outcome, Query,
    ReadResult, ReaderRegistry, Recorded, Request, Row, Selector, Submission, Summary, Target,
    exec,
};
use crate::app::{card, grant, mail, roster, status};

type Test = Result<(), Box<dyn std::error::Error>>;

struct Reader(Option<Status>);

impl ReaderRegistry for Reader {
    fn observe(&self, room: &str, kind: &str, scope: &Target) -> Option<Observation> {
        assert_eq!(room, "room");
        assert_eq!(kind, "health");
        Some(Observation {
            scope: scope.clone(),
            target: scope.workspace.clone()?,
            revision: (self.0 == Some(Status::Verified)).then(|| "v2".to_owned()),
            evidence_ref: "receipt-empty".into(),
            result: match self.0? {
                Status::Verified => ReadResult::Complete,
                Status::Unreadable => ReadResult::Unreadable,
                Status::Partial => ReadResult::Partial,
                Status::Failed => ReadResult::Failed,
                Status::Stale => ReadResult::Stale,
                Status::Blocked => ReadResult::Blocked,
                Status::Waived | Status::Reported => panic!("invalid reader result"),
            },
        })
    }
}

fn fixture() -> Result<(TempRoot, Env, Env), Box<dyn std::error::Error>> {
    let root = TempRoot::new("FORMATION")?;
    let cap = Env::test_session(root.path(), "one");
    let chief = Env::test_session(root.path(), "two");
    join(&cap, "cap")?;
    join(&chief, "chief")?;
    let seats = json!({"version":2,"routes":[],"seats":[
        {"name":"chief","role":"chief","host":"claude-desktop"},
        {"name":"cap","role":"captain","host":"codex-desktop","workspace":"alpha",
            "workspaces":["beta","alpha"]},
        {"name":"away","role":"captain","host":"codex-desktop","workspace":"gamma"}
    ]});
    roster::exec(
        &chief,
        roster::Command::Apply(serde_json::to_vec(&seats)?),
        |row| row,
    )?;
    Ok((root, cap, chief))
}

fn join(env: &Env, name: &str) -> Result<(), Error> {
    mail::exec(env, mail::Command::Join(name.into()), |row| row.map(|_| ()))
}

fn catalog() -> Value {
    json!({"version":3,"procedure_steps":[
        {"id":"board","instructions":"Read board","evidence":"independent_reader",
         "reader":"health"},
        {"id":"note","instructions":"Write note","evidence":"self_report"},
        {"id":"review","instructions":"Review note","evidence":"peer_review"}
    ],"procedures":[
        {"role":"captain","phase":"start","scope":"assigned_workspaces","steps":["board"]},
        {"role":"captain","phase":"start","scope":"seat","steps":["note","review"]},
        {"role":"captain","phase":"close","scope":"assigned_workspaces","steps":["board"]}
    ]})
}

fn load(env: &Env, file: &Value) -> Result<Vec<String>, Error> {
    let cmd = grant::Command::Load {
        bytes: file.to_string().into_bytes(),
        house: true,
        queue: &|_| false,
    };
    let grant::Outcome::Loaded(loaded) = grant::exec(env, cmd, |row| row)? else {
        panic!("load")
    };
    Ok(loaded.notified)
}

fn plan(env: &Env, name: &str) -> Result<Summary, Error> {
    let view = status::exec(env, 10, |row| row)?;
    Ok(view
        .procedures
        .into_iter()
        .find(|row| row.seat == name)
        .unwrap_or_else(|| panic!("seat")))
}

fn target(plan: &Summary, phase: Phase, index: usize) -> Target {
    let item = match phase {
        Phase::Start => &plan.start,
        Phase::Close => &plan.close,
    };
    let item = &item.obligations[index];
    Target {
        seat: plan.seat.clone(),
        incarnation: plan.incarnation.unwrap_or_default(),
        phase,
        workspace: item.workspace.clone(),
        step_id: item.step_id.clone(),
        step_revision: item.step_revision.clone(),
    }
}

#[test]
fn closed_legacy_room_refuses_catalog_loads_and_stays_without_duties() -> Test {
    let root = TempRoot::new("FORMATION")?;
    let chief = Env::test_session(root.path(), "chief-session");
    join(&chief, "chief")?;
    let seats = json!({"version":2,"routes":[],"seats":[
        {"name":"chief","role":"chief","host":"claude-desktop"},
        {"name":"cap","role":"captain","host":"codex-desktop","workspace":"alpha"},
        {"name":"away","role":"captain","host":"codex-desktop","workspace":"beta"}
    ]});
    roster::exec(
        &chief,
        roster::Command::Apply(serde_json::to_vec(&seats)?),
        |row| row,
    )?;
    // Missing phase histories match the result of the pre-engine migration.
    let store = Store::open(&root.path().join("rooms/room"))?;
    store.write(|tx| tx.close_room(123, "chief"))?;
    let before = plan(&chief, "cap")?;
    assert_eq!(before.start.total, 0);
    assert_eq!(
        load(&chief, &catalog()).err().map(|error| error.code()),
        Some("room_closed")
    );
    for name in ["cap", "away"] {
        let summary = plan(&chief, name)?;
        for phase in [&summary.start, &summary.close] {
            assert!(phase.pinned);
            assert_eq!(phase.state, State::NoSteps);
            assert_eq!(phase.total, 0);
            assert_eq!(phase.revision, None);
        }
    }
    let mut replacement = catalog();
    replacement["procedure_steps"][0]["instructions"] = json!("Changed later");
    assert_eq!(
        load(&chief, &replacement).err().map(|error| error.code()),
        Some("room_closed")
    );
    assert_eq!(plan(&chief, "cap")?.start.total, 0);
    let snapshot = Store::open(&root.path().join("rooms/room"))?.read_strict()?;
    assert_eq!(snapshot.closure()?, Some((123, "chief".into())));
    assert!(snapshot.procedures().catalog(1)?.is_none());
    Ok(())
}

fn attempt(
    env: &Env,
    key: &Target,
    evidence: Evidence,
    result: Option<Status>,
) -> Result<Status, Error> {
    exec(
        env,
        Submission {
            target: key.clone(),
            evidence,
        },
        &Reader(result),
        |row| row.map(|row| row.status),
    )
}

#[test]
fn superseded_reader_cannot_append_its_older_observation() -> Test {
    struct VersionedReader<'a> {
        revision: &'a str,
        receipt: &'a str,
    }

    impl ReaderRegistry for VersionedReader<'_> {
        fn observe(&self, _: &str, _: &str, scope: &Target) -> Option<Observation> {
            Some(Observation {
                scope: scope.clone(),
                target: scope.workspace.clone()?,
                revision: Some(self.revision.into()),
                evidence_ref: self.receipt.into(),
                result: ReadResult::Complete,
            })
        }
    }

    struct InterleavedReader<'a>(&'a Env);

    impl ReaderRegistry for InterleavedReader<'_> {
        fn observe(&self, _: &str, _: &str, scope: &Target) -> Option<Observation> {
            let newer = VersionedReader {
                revision: "v3",
                receipt: "newer receipt",
            };
            assert!(
                exec(
                    self.0,
                    Submission {
                        target: scope.clone(),
                        evidence: Evidence::Read,
                    },
                    &newer,
                    |row| row,
                )
                .is_ok()
            );
            Some(Observation {
                scope: scope.clone(),
                target: scope.workspace.clone()?,
                revision: Some("v1".into()),
                evidence_ref: "older receipt".into(),
                result: ReadResult::Stale,
            })
        }
    }

    let (root, cap, chief) = fixture()?;
    let mut file = catalog();
    file["procedures"] = json!([
        {"role":"captain","phase":"start","scope":"assigned_workspaces","steps":["board"]}
    ]);
    load(&chief, &file)?;
    let initial = plan(&cap, "cap")?;
    let key = target(&initial, Phase::Start, 0);
    let other = target(&initial, Phase::Start, 1);
    let first = VersionedReader {
        revision: "v2",
        receipt: "first receipt",
    };
    for target in [&key, &other] {
        exec(
            &cap,
            Submission {
                target: target.clone(),
                evidence: Evidence::Read,
            },
            &first,
            |row| row,
        )?;
    }
    assert_eq!(plan(&cap, "cap")?.readiness, "ready");
    assert!(
        exec(
            &cap,
            Submission {
                target: key.clone(),
                evidence: Evidence::Read
            },
            &InterleavedReader(&cap),
            |row| row,
        )
        .is_err()
    );
    assert_eq!(plan(&cap, "cap")?.readiness, "ready");
    let snapshot = Store::open(&root.path().join("rooms/room"))?.read_strict()?;
    let attempts = snapshot
        .procedures()
        .attempts("cap", key.incarnation, Phase::Start)?;
    let history: Vec<_> = attempts
        .iter()
        .filter(|row| row.workspace == key.workspace)
        .collect();
    assert_eq!(history.len(), 2);
    assert_eq!(history[0].status, Status::Verified);
    assert_eq!(history[0].observed_revision.as_deref(), Some("v2"));
    assert_eq!(history[0].evidence_ref.as_deref(), Some("first receipt"));
    assert_eq!(history[1].status, Status::Verified);
    assert_eq!(history[1].reason, history[0].reason);
    assert_eq!(history[1].observed_revision.as_deref(), Some("v3"));
    assert_eq!(history[1].evidence_ref.as_deref(), Some("newer receipt"));
    Ok(())
}

#[test]
fn scope_and_trust_survive_retries_and_replacement() -> Test {
    let (root, cap, chief) = fixture()?;
    assert_eq!(load(&chief, &catalog())?, ["cap"]);
    let initial = plan(&cap, "cap")?;
    assert_eq!(initial.readiness, "not_ready");
    assert!(initial.start.started);
    assert_eq!(initial.start.total, 4);
    assert_eq!(
        initial.start.obligations[1].workspace.as_deref(),
        Some("beta")
    );
    let away = plan(&cap, "away")?;
    assert_eq!(away.readiness, "absent");
    assert!(!away.start.started);
    assert_eq!(away.start.total, 3);
    assert_eq!(plan(&cap, "chief")?.start.state, State::NoSteps);
    let view = status::exec(&cap, 10, |row| row)?;
    assert_eq!(view.inbox.len(), 1);
    let card::Outcome::Shown(shown) =
        card::exec(&cap, card::Command::Show("cap".into()), |row| row)?
    else {
        panic!("card")
    };
    assert!(
        shown
            .lines
            .iter()
            .any(|line| line.text.contains("not_ready"))
    );
    let first = target(&initial, Phase::Start, 0);
    assert!(attempt(&cap, &first, Evidence::Read, None).is_err());
    assert_eq!(
        attempt(&cap, &first, Evidence::Report("empty".into()), None)?,
        Status::Reported
    );
    for result in [
        Status::Unreadable,
        Status::Partial,
        Status::Failed,
        Status::Stale,
    ] {
        assert_eq!(attempt(&cap, &first, Evidence::Read, Some(result))?, result);
        assert_eq!(plan(&cap, "cap")?.start.satisfied, 0);
    }
    for index in 0..2 {
        attempt(
            &cap,
            &target(&initial, Phase::Start, index),
            Evidence::Read,
            Some(Status::Verified),
        )?;
    }
    let note = target(&initial, Phase::Start, 2);
    assert!(
        attempt(
            &cap,
            &note,
            Evidence::Exception(Status::Waived, " ".into()),
            None
        )
        .is_err()
    );
    attempt(
        &cap,
        &note,
        Evidence::Exception(Status::Waived, "offline".into()),
        None,
    )?;
    assert_eq!(plan(&cap, "cap")?.start.satisfied, 2);
    assert_eq!(
        attempt(&cap, &note, Evidence::Report("memo".into()), None)?,
        Status::Reported
    );
    let review = target(&initial, Phase::Start, 3);
    let approve = || Evidence::Review {
        target: "note".into(),
        revision: "1".into(),
        evidence_ref: "ok".into(),
        empty: false,
    };
    assert!(attempt(&cap, &review, approve(), None).is_err());
    assert!(attempt(&chief, &note, approve(), None).is_err());
    attempt(&chief, &review, approve(), None)?;
    join(&cap, "cap")?;
    assert_eq!(plan(&cap, "cap")?.readiness, "ready");
    let new = Env::test_session(root.path(), "three");
    join(&new, "cap")?;
    assert!(attempt(&new, &note, Evidence::Report("old".into()), None).is_err());
    let current = plan(&new, "cap")?;
    assert_eq!(current.incarnation, Some(2));
    assert_eq!(current.start.satisfied, 0);
    let snapshot = Store::open(&root.path().join("rooms/room"))?.read_strict()?;
    let history = snapshot.procedures().attempts("cap", 1, Phase::Start)?;
    assert_eq!(history[5].attempt, 6);
    assert_eq!(history[5].reader.as_deref(), Some("health"));
    assert_eq!(history[7].reason.as_deref(), Some("offline"));
    assert_eq!(history[9].reviewer.as_deref(), Some("chief"));
    assert!(snapshot.grants().active()?.is_empty());
    Ok(())
}

#[test]
fn close_refusal_opens_phase_and_only_exact_handoff_pins_history() -> Test {
    let (_root, cap, chief) = fixture()?;
    let mut file = catalog();
    load(&chief, &file)?;
    let named = cap.clone().with_mail_options(None, Some("chief".into()));
    assert!(roster::exec(&named, roster::Command::Close, |row| row).is_err());
    assert!(!plan(&cap, "cap")?.close.started);
    assert!(roster::exec(&chief, roster::Command::Close, |row| row).is_err());
    let current = plan(&cap, "cap")?;
    assert!(current.close.started);
    attempt(
        &cap,
        &target(&current, Phase::Close, 0),
        Evidence::Read,
        Some(Status::Verified),
    )?;
    file["procedures"][2]["steps"] = json!(["board", "note"]);
    assert_eq!(load(&chief, &file)?, ["cap"]);
    let updated = plan(&cap, "cap")?;
    assert_eq!((updated.close.satisfied, updated.close.total), (1, 4));
    let named = |plan: &Summary| {
        plan.pending()
            .into_iter()
            .map(|row| HandoffItem {
                seat: row.seat,
                workspace: row.workspace,
                missing_assignment: row.missing_assignment,
                step_id: row.step_id,
                next_action: "retry".into(),
            })
            .collect::<Vec<_>>()
    };
    let mut items = named(&updated);
    let handoff = |items| {
        roster::Command::CloseIncomplete(Handoff {
            owner: "next".into(),
            reason: "source outage".into(),
            items,
        })
    };
    assert!(roster::exec(&chief, handoff(items.clone()), |row| row).is_err());
    let away = plan(&cap, "away")?;
    items.extend(named(&away));
    roster::exec(&chief, handoff(items), |row| row)?;
    let view = status::exec(&chief, 10, |row| row)?;
    assert_eq!(view.roster.status, roster::Status::Closed);
    let saved = view.handoff.ok_or("missing handoff")?;
    let card::Outcome::Shown(shown) =
        card::exec(&cap, card::Command::Show("cap".into()), |row| row)?
    else {
        panic!("card")
    };
    assert!(shown.lines.iter().any(|line| line.label == "procedures"
        && line.text.contains("source outage")
        && line.text.contains("retry")));
    assert_eq!(saved.recorded_by, "chief");
    assert_eq!(saved.next_actions.len(), 5);
    assert!(
        saved
            .unresolved_items
            .iter()
            .any(|item| item.status == "absent")
    );
    assert_eq!(
        load(&chief, &catalog()).err().map(|error| error.code()),
        Some("room_closed")
    );
    let pinned = plan(&chief, "cap")?;
    assert_eq!(pinned.close.state, State::Incomplete);
    assert_eq!(pinned.close.revision, updated.close.revision);
    assert_eq!(pinned.close.total, 4);
    assert_eq!(plan(&chief, "away")?.readiness, "absent");
    Ok(())
}

#[test]
fn reload_keeps_only_continuous_keys_and_clean_close_requires_fresh_results() -> Test {
    let (_root, cap, chief) = fixture()?;
    let mut file = catalog();
    file["procedures"][2] = json!({"role":"chief","phase":"close","scope":"seat","steps":["note"]});
    load(&chief, &file)?;
    assert!(load(&chief, &file)?.is_empty());
    assert!(roster::exec(&chief, roster::Command::Close, |row| row).is_err());
    let key = target(&plan(&chief, "chief")?, Phase::Close, 0);
    attempt(&chief, &key, Evidence::Report("memo".into()), None)?;
    file["procedure_steps"][0]["instructions"] = json!("Refresh board");
    assert_eq!(load(&chief, &file)?, ["cap"]);
    assert_eq!(plan(&cap, "chief")?.close.satisfied, 1);
    file["procedure_steps"][1]["instructions"] = json!("New note");
    load(&chief, &file)?;
    assert_eq!(plan(&cap, "chief")?.close.satisfied, 0);
    assert!(attempt(&chief, &key, Evidence::Report("obsolete".into()), None).is_err());
    file["procedure_steps"][1]["instructions"] = json!("Write note");
    load(&chief, &file)?;
    assert_eq!(
        plan(&cap, "chief")?.close.obligations[0].status,
        Some(Status::Stale)
    );
    attempt(&chief, &key, Evidence::Report("fresh".into()), None)?;
    roster::exec(&chief, roster::Command::Close, |row| row)?;
    assert_eq!(plan(&cap, "chief")?.close.state, State::Complete);
    assert_eq!(plan(&cap, "cap")?.close.state, State::NoSteps);
    Ok(())
}

#[test]
fn wrong_scope_and_missing_assignments_fail_closed() -> Test {
    struct WrongScope;

    impl ReaderRegistry for WrongScope {
        fn observe(&self, room: &str, kind: &str, scope: &Target) -> Option<Observation> {
            let mut observed = Reader(Some(Status::Verified)).observe(room, kind, scope)?;
            observed.scope.workspace = Some("beta".into());
            Some(observed)
        }
    }

    let (_root, cap, chief) = fixture()?;
    let mut file = catalog();
    file["procedures"][2]["role"] = json!("chief");
    load(&chief, &file)?;
    let key = target(&plan(&cap, "cap")?, Phase::Start, 0);
    let submission = Submission {
        target: key,
        evidence: Evidence::Read,
    };
    assert!(exec(&cap, submission, &WrongScope, |row| row).is_err());
    assert_eq!(plan(&cap, "cap")?.start.satisfied, 0);
    assert!(roster::exec(&chief, roster::Command::Close, |row| row).is_err());
    let current = plan(&chief, "chief")?;
    assert_eq!(current.close.total, 1);
    assert!(current.close.obligations[0].missing_assignment);
    assert_eq!(current.close.obligations[0].status, Some(Status::Blocked));
    Ok(())
}

fn duties(env: &Env, query: Query) -> Result<Vec<Row>, Error> {
    let Outcome::Listed(rows) = procedure::run(env, Command::List(query), |row| row)? else {
        panic!("list")
    };
    Ok(rows)
}

fn submit(
    env: &Env,
    step: &str,
    workspace: Option<&str>,
    request: Request,
) -> Result<Recorded, Error> {
    let selector = Selector {
        seat: None,
        phase: None,
        workspace: workspace.map(str::to_owned),
        step_id: step.into(),
    };
    let Outcome::Recorded(row) =
        procedure::run(env, Command::Submit(selector, request), |row| row)?
    else {
        panic!("record")
    };
    Ok(*row)
}

#[test]
fn named_duties_resolve_filter_and_record_through_the_command() -> Test {
    let (_root, cap, chief) = fixture()?;
    load(&chief, &catalog())?;
    let all = duties(&chief, Query::default())?;
    assert_eq!(all.len(), 4 + 2 + 3 + 1);
    assert!(all.iter().all(|row| row.attempts.is_none()));
    let away = duties(
        &chief,
        Query {
            seat: Some("away".into()),
            phase: Some(Phase::Start),
            workspace: Some("gamma".into()),
            history: true,
        },
    )?;
    assert_eq!(away.len(), 1);
    assert_eq!(away[0].item, "away/gamma/board");
    assert_eq!(away[0].readiness, "absent");
    assert_eq!(away[0].attempts.as_deref().map(<[_]>::len), Some(0));
    let unknown = duties(
        &chief,
        Query {
            seat: Some("ghost".into()),
            ..Query::default()
        },
    );
    assert_eq!(
        unknown.err().map(|error| error.code()),
        Some("unknown_seat")
    );

    let ambiguous = submit(&cap, "board", None, Request::Block("down".into()));
    assert_eq!(
        ambiguous.err().map(|error| error.code()),
        Some("ambiguous_duty")
    );
    let blocked = submit(&cap, "board", Some("beta"), Request::Block("down".into()))?;
    assert_eq!(
        (blocked.item.as_str(), blocked.satisfied),
        ("cap/beta/board", false)
    );
    assert_eq!(blocked.attempt.status, Status::Blocked);
    let read = submit(&cap, "board", Some("alpha"), Request::Read);
    assert_eq!(
        read.err().map(|error| error.code()),
        Some("procedure_refused")
    );
    let waived = submit(&cap, "note", None, Request::Waive("quiet".into()))?;
    assert!(!waived.satisfied);
    let reported = submit(&cap, "note", None, Request::Report("memo".into()))?;
    assert!(reported.satisfied);
    assert_eq!(reported.attempt.attempt, 2);
    assert!(reported.attempt.recorded_at.is_some());
    let review = || Request::Review {
        target: "memo".into(),
        revision: "1".into(),
        evidence_ref: "rv".into(),
        empty: true,
    };
    assert!(submit(&cap, "review", None, review()).is_err());
    let selector = Selector {
        seat: Some("cap".into()),
        phase: Some(Phase::Start),
        workspace: None,
        step_id: "review".into(),
    };
    let Outcome::Recorded(verified) =
        procedure::run(&chief, Command::Submit(selector, review()), |row| row)?
    else {
        panic!("review")
    };
    assert!(verified.satisfied);
    assert_eq!(verified.attempt.reviewer.as_deref(), Some("chief"));
    assert_eq!(verified.attempt.reason.as_deref(), Some(EMPTY_SCOPE));

    let show = Command::Show {
        seat: "cap".into(),
        history: true,
    };
    let Outcome::Shown(detail) = procedure::run(&chief, show, |row| row)? else {
        panic!("show")
    };
    assert_eq!(detail.summary.workspaces, ["alpha", "beta"]);
    assert_eq!(detail.summary.start.satisfied, 2);
    assert_eq!(detail.attempts.as_deref().map(<[_]>::len), Some(4));
    Ok(())
}

#[test]
fn incomplete_close_names_every_pending_duty_once() -> Test {
    let (_root, _cap, chief) = fixture()?;
    load(&chief, &catalog())?;
    let refusal = roster::exec(&chief, roster::Command::Close, |row| row.err());
    let refusal = refusal.ok_or("close should refuse")?;
    assert_eq!(refusal.code(), "closing_duties_pending");
    let message = refusal.to_string();
    for name in [
        "cap/alpha/board",
        "cap/beta/board",
        "away/gamma/board (absent)",
    ] {
        assert!(message.contains(name), "{message}");
    }
    let item = |text: &str| HandoffItem::parse(text, "rerun".into());
    assert_eq!(
        item("cap/a/b/c").err().map(|error| error.code()),
        Some("invalid_handoff_item")
    );
    let close = |items: Vec<HandoffItem>| {
        roster::exec(
            &chief,
            roster::Command::CloseIncomplete(Handoff {
                owner: "next".into(),
                reason: "outage".into(),
                items,
            }),
            |row| row.err().map(|error| error.code()),
        )
    };
    let names = ["cap/alpha/board", "cap/beta/board", "away/gamma/board"];
    let mut items = names
        .iter()
        .map(|name| item(name))
        .collect::<Result<Vec<_>, _>>()?;
    assert_eq!(close(items[..2].to_vec()), Some("handoff_mismatch"));
    let mut twice = items.clone();
    twice.push(item("cap/alpha/board")?);
    assert_eq!(close(twice), Some("handoff_mismatch"));
    items[0].next_action = " ".into();
    assert_eq!(close(items.clone()), Some("handoff_mismatch"));
    items[0].next_action = "rerun".into();
    assert_eq!(close(items), None);
    let late = submit(&chief, "note", None, Request::Report("late".into()));
    assert_eq!(late.err().map(|error| error.code()), Some("room_closed"));
    Ok(())
}

#[test]
fn absent_unassigned_and_seat_duties_have_distinct_handoffs() -> Test {
    let root = TempRoot::new("FORMATION")?;
    let chief = Env::test_session(root.path(), "chief-session");
    join(&chief, "chief")?;
    let seats = json!({"version":2,"routes":[],"seats":[
        {"name":"chief","role":"chief","host":"claude-desktop"},
        {"name":"away","role":"worker","host":"codex-desktop"}
    ]});
    roster::exec(
        &chief,
        roster::Command::Apply(serde_json::to_vec(&seats)?),
        |row| row,
    )?;
    let file = json!({"version":3,"procedure_steps":[
        {"id":"note","instructions":"Write note","evidence":"self_report"}
    ],"procedures":[
        {"role":"worker","phase":"close","scope":"seat","steps":["note"]},
        {"role":"worker","phase":"close","scope":"assigned_workspaces","steps":["note"]}
    ]});
    load(&chief, &file)?;
    let rows = duties(&chief, Query::default())?;
    let names: Vec<_> = rows.iter().map(|row| row.item.as_str()).collect();
    assert_eq!(names, ["away/note", "away/@missing-workspace/note"]);
    let refusal =
        roster::exec(&chief, roster::Command::Close, |row| row.err()).ok_or("expected refusal")?;
    assert!(
        refusal
            .to_string()
            .contains("away/@missing-workspace/note (absent)")
    );
    let close = |first: &str, second: &str| -> Result<(), Error> {
        roster::exec(
            &chief,
            roster::Command::CloseIncomplete(Handoff {
                owner: "next".into(),
                reason: "absent".into(),
                items: vec![
                    HandoffItem::parse(first, "seat action".into())?,
                    HandoffItem::parse(second, "workspace action".into())?,
                ],
            }),
            |row| row.map(|_| ()),
        )
    };
    assert_eq!(
        close(names[0], names[0]).err().map(|error| error.code()),
        Some("handoff_mismatch")
    );
    assert_eq!(
        close(names[1], names[1]).err().map(|error| error.code()),
        Some("handoff_mismatch")
    );
    close(names[0], names[1])?;
    let saved = status::exec(&chief, 10, |row| row)?
        .handoff
        .ok_or("missing handoff")?;
    assert_eq!(saved.unresolved_items.len(), 2);
    assert!(!saved.unresolved_items[0].missing_assignment);
    assert!(saved.unresolved_items[1].missing_assignment);
    assert_eq!(saved.unresolved_items[0].next_action, "seat action");
    assert_eq!(saved.unresolved_items[1].next_action, "workspace action");
    assert!(
        saved
            .unresolved_items
            .iter()
            .all(|row| row.status == "absent")
    );
    Ok(())
}
