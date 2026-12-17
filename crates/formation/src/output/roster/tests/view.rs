use cw_app::Env;
use cw_cli::{Format, Probe, Sink, Terminal};
use formation_core::app::mail::SeatStatus;
use formation_core::app::roster::{Status, View, ViewSeat};
use std::error::Error;
use time::{Date, Month};

use crate::output::roster::view::emit;

fn render(view: &View, today: Date) -> Result<String, Box<dyn Error>> {
    let terminal = Terminal::decide(
        &Env::default(),
        "formation",
        Probe::terminal(None),
        Some(Format::Table),
    );
    let mut out = Vec::new();
    let mut err = Vec::new();
    let mut sink = Sink::new(terminal, &mut out, &mut err);
    emit(&mut sink, view, today)?;
    sink.finish()?;
    assert!(err.is_empty());
    Ok(String::from_utf8(out)?)
}

fn closed_view() -> View {
    View {
        room: "earlier".into(),
        status: Status::Closed,
        closed_at: Some("2026-12-06T23:59:59Z".into()),
        closed_by: Some("chief".into()),
        applied_at: Some("2026-12-06T23:49:59Z".into()),
        applied_by: Some("chief".into()),
        roster_applied: true,
        seats: vec![
            ViewSeat {
                name: "captain".into(),
                role: "captain".into(),
                workspace: Some("app".into()),
                workspaces: vec!["app".into()],
                reports_to: None,
                model: None,
                effort: None,
                record: None,
                live: None,
            },
            ViewSeat {
                name: "chief".into(),
                role: "chief".into(),
                workspace: None,
                workspaces: Vec::new(),
                reports_to: None,
                model: None,
                effort: None,
                record: None,
                live: Some(SeatStatus {
                    name: "chief".into(),
                    undelivered: 0,
                    unacknowledged: 0,
                    held: Some(false),
                    seen: Some("2026-12-06T23:59:59Z".into()),
                }),
            },
        ],
        not_on_roster: Vec::new(),
    }
}

#[test]
fn table_shows_each_assigned_workspace() -> Result<(), Box<dyn Error>> {
    let mut view = closed_view();
    let captain = &mut view.seats[0];
    captain.workspace = Some("orbit".into());
    captain.workspaces = vec!["orbit".into(), "scribe".into()];
    let today = Date::from_calendar_date(2026, Month::December, 6)?;

    assert!(render(&view, today)?.contains("orbit, scribe"));
    Ok(())
}

#[test]
fn closed_roster_title_and_table_cross_utc_midnight_with_exact_alignment()
-> Result<(), Box<dyn Error>> {
    let view = closed_view();
    let same_day = Date::from_calendar_date(2026, Month::December, 6)?;
    let next_day = Date::from_calendar_date(2026, Month::December, 7)?;

    assert_eq!(
        render(&view, same_day)?,
        concat!(
            "room earlier, closed 23:59 by chief, roster applied 23:49 by chief\n",
            "SEAT        RANK     WORKSPACE  MODEL  EFFORT  RECORD  PRESENCE    UNREAD\n",
            "admiral     -        -          -      -       -       -                -\n",
            "├─ captain  captain  app        -      -       -       not joined       -\n",
            "└─ chief    chief    -          -      -       -       seen 23:59       0\n",
        )
    );
    assert_eq!(
        render(&view, next_day)?,
        concat!(
            "room earlier, closed 12-06 23:59 by chief, roster applied 12-06 23:49 by chief\n",
            "SEAT        RANK     WORKSPACE  MODEL  EFFORT  RECORD  PRESENCE          UNREAD\n",
            "admiral     -        -          -      -       -       -                      -\n",
            "├─ captain  captain  app        -      -       -       not joined             -\n",
            "└─ chief    chief    -          -      -       -       seen 12-06 23:59       0\n",
        )
    );
    Ok(())
}

#[test]
fn unapplied_and_unrostered_seats_align_across_utc_midnight() -> Result<(), Box<dyn Error>> {
    let mut view = closed_view();
    view.not_on_roster.push(SeatStatus {
        name: "late".into(),
        undelivered: 2,
        unacknowledged: 2,
        held: Some(false),
        seen: Some("2026-12-06T23:59:59Z".into()),
    });
    let same_day = Date::from_calendar_date(2026, Month::December, 6)?;
    let next_day = Date::from_calendar_date(2026, Month::December, 7)?;

    assert_eq!(
        render(&view, same_day)?,
        concat!(
            "room earlier, closed 23:59 by chief, roster applied 23:49 by chief\n",
            "SEAT               RANK     WORKSPACE  MODEL  EFFORT  RECORD  PRESENCE    UNREAD\n",
            "admiral            -        -          -      -       -       -                -\n",
            "├─ captain         captain  app        -      -       -       not joined       -\n",
            "└─ chief           chief    -          -      -       -       seen 23:59       0\n",
            "not on the roster\n",
            "late               -        -          -      -       -       seen 23:59       2\n",
        )
    );
    assert_eq!(
        render(&view, next_day)?,
        concat!(
            "room earlier, closed 12-06 23:59 by chief, roster applied 12-06 23:49 by chief\n",
            "SEAT               RANK     WORKSPACE  MODEL  EFFORT  RECORD  PRESENCE          UNREAD\n",
            "admiral            -        -          -      -       -       -                      -\n",
            "├─ captain         captain  app        -      -       -       not joined             -\n",
            "└─ chief           chief    -          -      -       -       seen 12-06 23:59       0\n",
            "not on the roster\n",
            "late               -        -          -      -       -       seen 12-06 23:59       2\n",
        )
    );

    view.roster_applied = false;
    view.seats.clear();
    assert_eq!(
        render(&view, same_day)?,
        concat!(
            "room earlier, closed 23:59 by chief, no roster applied\n",
            "SEAT  PRESENCE    UNREAD\n",
            "late  seen 23:59       2\n",
        )
    );
    assert_eq!(
        render(&view, next_day)?,
        concat!(
            "room earlier, closed 12-06 23:59 by chief, no roster applied\n",
            "SEAT  PRESENCE          UNREAD\n",
            "late  seen 12-06 23:59       2\n",
        )
    );
    Ok(())
}
