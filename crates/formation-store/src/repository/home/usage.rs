//! Whether anything was ever done in a group, from every table that can say so.
//!
//! A group counts as unused only when each of its rows is on the list below. A table this module
//! does not know counts as use, so a new one stays harmless only by being added here.

use cw_base::Error;
use cw_sqlite::rusqlite::{Connection, params};

use crate::contract::{GroupId, GroupUse};
use crate::error;

/// Tables whose rows are no work by themselves: those that opening a group or changing its plan
/// writes, and the logs that stand beside the row a command changed.
const HARMLESS: &[&str] = &[
    "group_record",
    "group_history",
    "group_audit",
    "opening_attempt",
    "group_plan",
    "group_duty_snapshot",
    "group_roster_application",
    "group_roster_route",
    "group_roster_workspace",
    "group_roster_seat_workspace",
    "group_seat_history",
];

/// A roster record that opening the group did not write. Opening records each seat's own unit
/// there, or the planned subject on an advisor's own seat.
const NAMES_A_TASK: &str = "t.record IS NOT NULL AND t.record IS NOT t.unit AND NOT EXISTS (
            SELECT 1 FROM group_plan AS p, json_each(p.plan, '$.advisors') AS advisor
             WHERE p.group_id = t.group_id AND t.unit IS NULL
               AND COALESCE(json_extract(advisor.value, '$.seat'),
                       '0-maj-' || json_extract(advisor.value, '$.id')) = t.name
               AND json_extract(advisor.value, '$.subject') = t.record)";

/// Tables whose rows count as use only when the condition holds, and what they then show. The
/// condition reads the row as `t` and the current Unix time as `?2`.
const CONDITIONAL: &[(&str, &str, &str)] = &[
    ("group_roster_seat", NAMES_A_TASK, "seat with a task record"),
    // A seat joined without a session has no session ID, so it is held until its history says that
    // it was left.
    (
        "group_seat",
        "t.session_id IS NOT NULL OR t.hook_provider IS NOT NULL OR t.hook_busy IS NOT NULL
            OR t.wake_requested <> 0
            OR (t.retired_at IS NULL AND NOT EXISTS (
                SELECT 1 FROM group_seat_history AS h
                 WHERE h.group_id = t.group_id AND h.seat = t.name
                   AND h.generation = t.generation
                   AND h.event IN ('unbind', 'transfer_out', 'retire', 'group_close')))",
        "joined seat",
    ),
    (
        "group_hook_waiter",
        "t.session_id IS NOT NULL AND t.expires_at > ?2",
        "live hook waiter",
    ),
    // Opening a group plans one start per seat. Anything a host or an attempt added is use.
    (
        "group_seat_start",
        "t.state <> 'planned' OR t.token IS NOT NULL OR t.expected_generation IS NOT NULL
            OR t.session_id IS NOT NULL OR t.host_provider IS NOT NULL
            OR t.host_model IS NOT NULL OR t.host_effort IS NOT NULL
            OR t.generation IS NOT NULL OR t.headless <> 0 OR t.reason IS NOT NULL
            OR t.title IS NOT NULL OR t.title_state IS NOT NULL OR t.replacing <> 0
            OR t.expected_assignment_rev IS NOT NULL",
        "seat start",
    ),
    // A plan fills in none of these. Adding or retiring a unit does.
    (
        "group_unit",
        "t.temporary <> 0 OR t.scopes <> '[]' OR t.worktree IS NOT NULL OR t.reason IS NOT NULL
            OR t.exit_condition IS NOT NULL OR t.via_seat IS NOT NULL OR t.request_id IS NOT NULL
            OR t.retired_at IS NOT NULL OR t.retired_by IS NOT NULL
            OR t.retire_reason IS NOT NULL OR t.pickup_claims IS NOT NULL
            OR t.pickup_evidence <> '[]' OR t.pickup_worktree IS NOT NULL
            OR t.pickup_helper_results IS NOT NULL OR t.pickup_owner IS NOT NULL",
        "unit with work",
    ),
    // A number once given out shows a record even where its row is gone.
    (
        "group_sequence",
        "t.last_receipt > 0 OR t.last_grant_id > 0 OR t.last_rule_seq > 0
            OR t.last_watch_participant_id > 0",
        "numbered record",
    ),
];

/// Tables that hold no group's rows.
const HOME_WIDE: &[&str] = &["home_store"];

/// Everything that shows `group` was used at `now`. Nothing found means it never was.
pub(super) fn find(conn: &Connection, group: &GroupId, now: i64) -> Result<Vec<GroupUse>, Error> {
    let mut found = Vec::new();
    for table in tables(conn)? {
        if HARMLESS.contains(&table.as_str()) || HOME_WIDE.contains(&table.as_str()) {
            continue;
        }
        let condition = CONDITIONAL.iter().find(|(name, _, _)| *name == table);
        // A row that cannot be read may be anything, so it counts as use.
        let count = match condition {
            Some((_, condition, _)) => count(
                conn,
                &table,
                &format!("t.group_id = ?1 AND ({condition})"),
                group,
                now,
            ),
            None => match owners(conn, &table) {
                Ok(owner) if owner.is_empty() => Ok(1),
                Ok(owner) => count(conn, &table, &owner, group, now),
                Err(error) => Err(error),
            },
        };
        let what = condition.map_or_else(
            || table.trim_start_matches("group_").replace('_', " "),
            |(_, _, what)| (*what).to_owned(),
        );
        let first = match count {
            Ok(0) => continue,
            Ok(_) if table == "group_roster_seat" => named_task(conn, group).ok(),
            _ => None,
        };
        found.push(GroupUse {
            what,
            count: count.ok(),
            first,
        });
    }
    Ok(found)
}

/// The first seat whose record names a task, and that task.
fn named_task(conn: &Connection, group: &GroupId) -> Result<String, Error> {
    conn.query_row(
        &format!(
            "SELECT t.name || ' names task ' || t.record FROM group_roster_seat AS t
              WHERE t.group_id = ?1 AND ({NAMES_A_TASK}) ORDER BY t.name LIMIT 1"
        ),
        [group.as_str()],
        |row| row.get(0),
    )
    .map_err(error::sql)
}

fn tables(conn: &Connection) -> Result<Vec<String>, Error> {
    let mut statement = conn
        .prepare(
            "SELECT name FROM sqlite_master
              WHERE type = 'table' AND name NOT GLOB 'sqlite_*' ORDER BY name",
        )
        .map_err(error::sql)?;
    let rows = statement
        .query_map([], |row| row.get(0))
        .map_err(error::sql)?;
    rows.collect::<Result<_, _>>().map_err(error::sql)
}

/// The condition that a row of `table` names the group, on either side of a link between two.
fn owners(conn: &Connection, table: &str) -> Result<String, Error> {
    let mut statement = conn
        .prepare(
            "SELECT name FROM pragma_table_info(?1)
              WHERE name = 'group_id' OR name GLOB '*_group_id'",
        )
        .map_err(error::sql)?;
    let columns = statement
        .query_map([table], |row| row.get::<_, String>(0))
        .map_err(error::sql)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(error::sql)?;
    Ok(columns
        .iter()
        .map(|column| format!("t.{} = ?1", quoted(column)))
        .collect::<Vec<_>>()
        .join(" OR "))
}

fn count(
    conn: &Connection,
    table: &str,
    condition: &str,
    group: &GroupId,
    now: i64,
) -> Result<u64, Error> {
    // Not every condition reads the time, and SQLite refuses a value that no parameter takes.
    let sql = format!(
        "SELECT count(*) FROM {} AS t WHERE ?2 IS NOT NULL AND ({condition})",
        quoted(table)
    );
    let count: i64 = conn
        .query_row(&sql, params![group.as_str(), now], |row| row.get(0))
        .map_err(error::sql)?;
    Ok(count.unsigned_abs())
}

fn quoted(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}
