use cw_sqlite::Db;
use cw_sqlite::rusqlite::Connection;

use crate::driver::sqlite::schema::MIGRATIONS;

const LEGACY_ROOM_SQL: &str = include_str!("../../../../../tests/legacy_room.sql");

#[derive(Debug, PartialEq, Eq)]
struct WatchReaderRow {
    singleton: i64,
    reader_id: Option<i64>,
    stopped_at: Option<i64>,
    released_at: Option<i64>,
    revision: i64,
}

fn normalize_sql(sql: &str) -> String {
    let mut out = String::with_capacity(sql.len());
    let mut pending_space = false;
    for ch in sql.chars() {
        if ch.is_whitespace() {
            pending_space = !out.is_empty();
            continue;
        }
        if matches!(ch, '(' | ')' | ',') {
            out.push(ch);
            pending_space = false;
            continue;
        }
        if pending_space && !out.ends_with('(') && !out.ends_with(',') {
            out.push(' ');
        }
        pending_space = false;
        out.push(ch);
    }
    out
}

/// Split top-level comma-separated clauses inside `CREATE TABLE ... (...)`, sorting table-level
/// constraints after column definitions so `ALTER TABLE ADD COLUMN` matches a clean `CREATE TABLE`.
fn canonical_table_sql(sql: &str) -> String {
    let normalized = normalize_sql(sql);
    let Some(open) = normalized.find('(') else {
        return normalized;
    };
    let Some(close) = normalized.rfind(')') else {
        return normalized;
    };
    let header = normalized[..open].replace('"', "");
    let body = &normalized[open + 1..close];
    let tail = &normalized[close + 1..];

    let mut clauses = Vec::new();
    let mut depth = 0usize;
    let mut in_quote = false;
    let mut start = 0usize;
    for (idx, ch) in body.char_indices() {
        match ch {
            '\'' => in_quote = !in_quote,
            '(' if !in_quote => depth += 1,
            ')' if !in_quote => depth = depth.saturating_sub(1),
            ',' if !in_quote && depth == 0 => {
                clauses.push(body[start..idx].trim());
                start = idx + 1;
            }
            _ => {}
        }
    }
    clauses.push(body[start..].trim());

    let (mut constraints, mut columns): (Vec<&str>, Vec<&str>) = clauses
        .into_iter()
        .partition(|clause| is_table_constraint(clause));
    columns.append(&mut constraints);
    format!("{header}({}){tail}", columns.join(","))
}

fn is_table_constraint(clause: &str) -> bool {
    let upper = clause.to_ascii_uppercase();
    upper.starts_with("PRIMARY KEY")
        || upper.starts_with("UNIQUE(")
        || upper.starts_with("UNIQUE (")
        || upper.starts_with("CHECK(")
        || upper.starts_with("CHECK (")
        || upper.starts_with("FOREIGN KEY")
}

fn schema_entries(
    conn: &Connection,
) -> Result<Vec<(String, String, String, String)>, cw_sqlite::rusqlite::Error> {
    let mut stmt = conn.prepare(
        "SELECT type, name, tbl_name, COALESCE(sql, '')
           FROM sqlite_schema
          WHERE name NOT GLOB 'sqlite_*'
          ORDER BY type ASC, name ASC",
    )?;
    stmt.query_map([], |row| {
        let kind: String = row.get(0)?;
        let sql: String = row.get(3)?;
        let canonical = if kind == "table" {
            canonical_table_sql(&sql)
        } else {
            normalize_sql(&sql)
        };
        Ok((kind, row.get(1)?, row.get(2)?, canonical))
    })?
    .collect()
}

fn table_row_counts(conn: &Connection) -> Result<Vec<(String, i64)>, cw_sqlite::rusqlite::Error> {
    let mut stmt = conn.prepare(
        "SELECT name FROM sqlite_schema
          WHERE type = 'table' AND name NOT GLOB 'sqlite_*'
          ORDER BY name ASC",
    )?;
    let tables: Vec<String> = stmt
        .query_map([], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    let mut counts = Vec::with_capacity(tables.len());
    for table in tables {
        let count: i64 =
            conn.query_row(&format!("SELECT count(*) FROM \"{table}\""), [], |row| {
                row.get(0)
            })?;
        counts.push((table, count));
    }
    Ok(counts)
}

#[test]
fn legacy_room_fixture_matches_migrations() -> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let migrated_path = root.path().join("migrated.sqlite3");
    Db::new(&migrated_path, MIGRATIONS).write(|_| Ok::<(), cw_sqlite::Error>(()))?;

    let fixture_path = root.path().join("fixture.sqlite3");
    let fixture = Connection::open(&fixture_path)?;
    fixture.execute_batch(LEGACY_ROOM_SQL)?;

    let migrated = Connection::open(&migrated_path)?;

    let migrated_version: u32 =
        migrated.pragma_query_value(None, "user_version", |row| row.get(0))?;
    let fixture_version: u32 =
        fixture.pragma_query_value(None, "user_version", |row| row.get(0))?;
    assert_eq!(migrated_version, fixture_version);
    assert_eq!(u32::try_from(MIGRATIONS.len())?, fixture_version);

    let migrated_mode: String =
        migrated.pragma_query_value(None, "journal_mode", |row| row.get(0))?;
    let fixture_mode: String =
        fixture.pragma_query_value(None, "journal_mode", |row| row.get(0))?;
    assert!(migrated_mode.eq_ignore_ascii_case("wal"), "{migrated_mode}");
    assert!(fixture_mode.eq_ignore_ascii_case("wal"), "{fixture_mode}");

    let migrated_schema = schema_entries(&migrated)?;
    let fixture_schema = schema_entries(&fixture)?;
    assert_eq!(migrated_schema.len(), fixture_schema.len());
    for (left, right) in migrated_schema.iter().zip(fixture_schema.iter()) {
        assert_eq!(left, right, "schema mismatch for {}", left.1);
    }
    assert_eq!(table_row_counts(&migrated)?, table_row_counts(&fixture)?);

    let admiral = |conn: &Connection| -> Result<(String, Option<String>, i64), _> {
        conn.query_row(
            "SELECT name, session_id, seen FROM seats WHERE name = 'admiral'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
    };
    assert_eq!(admiral(&migrated)?, admiral(&fixture)?);

    let reader = |conn: &Connection| -> Result<WatchReaderRow, _> {
        conn.query_row(
            "SELECT singleton, reader_id, stopped_at, released_at, revision FROM watch_reader",
            [],
            |row| {
                Ok(WatchReaderRow {
                    singleton: row.get(0)?,
                    reader_id: row.get(1)?,
                    stopped_at: row.get(2)?,
                    released_at: row.get(3)?,
                    revision: row.get(4)?,
                })
            },
        )
    };
    assert_eq!(reader(&migrated)?, reader(&fixture)?);
    Ok(())
}
