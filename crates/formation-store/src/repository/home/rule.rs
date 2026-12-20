//! Group-scoped house catalog subjects and active/retired rules.

use cw_base::Error;
use cw_sqlite::rusqlite::{Connection, OptionalExtension, Row, params};
use std::collections::HashSet;

use crate::contract::{GroupId, HouseSubject, NewRule, RuleLifetime, RuleOrigin, RuleRecord};
use crate::error;

const SELECT_COLUMNS: &str = "seq, id, rule, targets, workspaces, about, source, supersedes, \
    instead_of, beside, enforced_by, lifetime, origin, entered_by, entered_at, entered_at_ns, \
    retired_at, retired_by";

/// Read house subjects and rules visible in one group's snapshot.
pub struct GroupRuleRead<'a> {
    pub(crate) conn: &'a Connection,
    pub(crate) group_id: &'a GroupId,
    pub(crate) available: bool,
}

impl GroupRuleRead<'_> {
    /// Subjects declared in this group's house catalog, ordered by name.
    pub fn subjects(&self) -> Result<Vec<HouseSubject>, Error> {
        if !self.available {
            return Ok(Vec::new());
        }
        subjects(self.conn, self.group_id)
    }

    /// Active (non-retired) rules in this group ordered by per-group sequence ascending.
    pub fn active(&self) -> Result<Vec<RuleRecord>, Error> {
        if !self.available {
            return Ok(Vec::new());
        }
        select_rules(
            self.conn,
            self.group_id,
            &format!(
                "SELECT {SELECT_COLUMNS} FROM group_rule
                  WHERE group_id = ?1 AND retired_at IS NULL
                  ORDER BY seq ASC"
            ),
        )
    }

    /// Retired rules in this group ordered by per-group sequence ascending.
    pub fn retired(&self) -> Result<Vec<RuleRecord>, Error> {
        if !self.available {
            return Ok(Vec::new());
        }
        select_rules(
            self.conn,
            self.group_id,
            &format!(
                "SELECT {SELECT_COLUMNS} FROM group_rule
                  WHERE group_id = ?1 AND retired_at IS NOT NULL
                  ORDER BY seq ASC"
            ),
        )
    }

    /// Look up one rule by id in this group: active first, then most recently retired.
    pub fn get(&self, id: &str) -> Result<Option<RuleRecord>, Error> {
        if !self.available {
            return Ok(None);
        }
        self.conn
            .query_row(
                &format!(
                    "SELECT {SELECT_COLUMNS} FROM group_rule
                      WHERE group_id = ?1 AND id = ?2
                      ORDER BY (retired_at IS NOT NULL) ASC, seq DESC
                      LIMIT 1"
                ),
                params![self.group_id.as_str(), id],
                map_row,
            )
            .optional()
            .map_err(error::sql)
    }
}

/// Group-scoped rule and house subject mutations inside one write transaction.
pub struct GroupRuleMut<'a> {
    pub(crate) conn: &'a Connection,
    pub(crate) group_id: &'a GroupId,
}

impl GroupRuleMut<'_> {
    /// Subjects declared in this group's house catalog, ordered by name.
    pub fn subjects(&self) -> Result<Vec<HouseSubject>, Error> {
        subjects(self.conn, self.group_id)
    }

    /// Active (non-retired) rules in this group ordered by sequence ascending.
    pub fn active(&self) -> Result<Vec<RuleRecord>, Error> {
        GroupRuleRead {
            conn: self.conn,
            group_id: self.group_id,
            available: true,
        }
        .active()
    }

    /// Replace this group's house catalog subjects without touching other groups.
    pub fn replace_subjects(&self, items: &[HouseSubject]) -> Result<(), Error> {
        self.conn
            .execute(
                "DELETE FROM group_house_subject WHERE group_id = ?1",
                [self.group_id.as_str()],
            )
            .map_err(error::sql)?;
        for subject in items {
            self.conn
                .execute(
                    "INSERT INTO group_house_subject (group_id, name, covers)
                     VALUES (?1, ?2, ?3)",
                    params![self.group_id.as_str(), subject.name, subject.covers],
                )
                .map_err(error::sql)?;
        }
        Ok(())
    }

    /// Insert one rule into this group with a per-group monotonic sequence number.
    pub fn insert(&self, entry: &NewRule<'_>) -> Result<i64, Error> {
        insert(self.conn, self.group_id, entry)
    }

    /// Replace active house rules in this group while preserving retired lineage.
    pub fn replace_house_rules(
        &self,
        entries: &[NewRule<'_>],
        retired_by: Option<&str>,
        retired_at: i64,
    ) -> Result<usize, Error> {
        let before = self.active()?;
        let held = before
            .iter()
            .filter(|rule| rule.origin == RuleOrigin::House)
            .count();
        let next_ids: HashSet<&str> = entries.iter().map(|entry| entry.id).collect();
        for existing in &before {
            if existing.origin != RuleOrigin::House {
                continue;
            }
            if next_ids.contains(existing.id.as_str()) {
                self.conn
                    .execute(
                        "DELETE FROM group_rule WHERE group_id = ?1 AND seq = ?2",
                        params![self.group_id.as_str(), existing.seq],
                    )
                    .map_err(error::sql)?;
            } else {
                self.conn
                    .execute(
                        "UPDATE group_rule SET retired_at = ?3, retired_by = ?4
                          WHERE group_id = ?1 AND seq = ?2",
                        params![self.group_id.as_str(), existing.seq, retired_at, retired_by],
                    )
                    .map_err(error::sql)?;
            }
        }
        for entry in entries {
            let _ = insert(self.conn, self.group_id, entry)?;
        }
        Ok(held)
    }
}

fn subjects(conn: &Connection, group_id: &GroupId) -> Result<Vec<HouseSubject>, Error> {
    let mut stmt = conn
        .prepare(
            "SELECT name, covers FROM group_house_subject
              WHERE group_id = ?1
              ORDER BY name ASC",
        )
        .map_err(error::sql)?;
    stmt.query_map([group_id.as_str()], |row| {
        Ok(HouseSubject {
            name: row.get(0)?,
            covers: row.get(1)?,
        })
    })
    .map_err(error::sql)?
    .collect::<Result<_, _>>()
    .map_err(error::sql)
}

fn select_rules(
    conn: &Connection,
    group_id: &GroupId,
    sql: &str,
) -> Result<Vec<RuleRecord>, Error> {
    let mut stmt = conn.prepare(sql).map_err(error::sql)?;
    stmt.query_map([group_id.as_str()], map_row)
        .map_err(error::sql)?
        .collect::<Result<_, _>>()
        .map_err(error::sql)
}

fn insert(conn: &Connection, group_id: &GroupId, entry: &NewRule<'_>) -> Result<i64, Error> {
    let seq = super::next_rule_seq(conn, group_id)?;
    let targets = serde_json::to_string(entry.to).map_err(error::rule_encode)?;
    let workspaces = serde_json::to_string(entry.workspaces).map_err(error::rule_encode)?;
    let about = serde_json::to_string(entry.about).map_err(error::rule_encode)?;
    let supersedes = serde_json::to_string(entry.supersedes).map_err(error::rule_encode)?;
    let instead_of = serde_json::to_string(entry.instead_of).map_err(error::rule_encode)?;
    let beside = serde_json::to_string(entry.beside).map_err(error::rule_encode)?;
    conn.execute(
        "INSERT INTO group_rule(
            group_id, seq, id, rule, targets, workspaces, about, source, supersedes,
            instead_of, beside, enforced_by, lifetime, origin, entered_by, entered_at,
            entered_at_ns
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)",
        params![
            group_id.as_str(),
            seq,
            entry.id,
            entry.rule,
            targets,
            workspaces,
            about,
            entry.source,
            supersedes,
            instead_of,
            beside,
            entry.enforced_by,
            entry.lifetime.as_str(),
            entry.origin.as_str(),
            entry.entered_by,
            entry.entered_at,
            entry.entered_at_ns,
        ],
    )
    .map_err(error::sql)?;
    Ok(seq)
}

fn map_row(row: &Row<'_>) -> cw_sqlite::rusqlite::Result<RuleRecord> {
    let lifetime_raw: String = row.get(11)?;
    let origin_raw: String = row.get(12)?;
    let lifetime = RuleLifetime::from_wire(&lifetime_raw).ok_or_else(|| {
        cw_sqlite::rusqlite::Error::FromSqlConversionFailure(
            11,
            cw_sqlite::rusqlite::types::Type::Text,
            format!("invalid rule lifetime: {lifetime_raw}").into(),
        )
    })?;
    let origin = RuleOrigin::from_wire(&origin_raw).ok_or_else(|| {
        cw_sqlite::rusqlite::Error::FromSqlConversionFailure(
            12,
            cw_sqlite::rusqlite::types::Type::Text,
            format!("invalid rule origin: {origin_raw}").into(),
        )
    })?;
    Ok(RuleRecord {
        seq: row.get(0)?,
        id: row.get(1)?,
        rule: row.get(2)?,
        to: decode_list(row, 3)?,
        workspaces: decode_list(row, 4)?,
        about: decode_list(row, 5)?,
        source: row.get(6)?,
        supersedes: decode_list(row, 7)?,
        instead_of: decode_list(row, 8)?,
        beside: decode_list(row, 9)?,
        enforced_by: row.get(10)?,
        lifetime,
        origin,
        entered_by: row.get(13)?,
        entered_at: row.get(14)?,
        entered_at_ns: row.get(15)?,
        retired_at: row.get(16)?,
        retired_by: row.get(17)?,
    })
}

fn decode_list(row: &Row<'_>, index: usize) -> cw_sqlite::rusqlite::Result<Vec<String>> {
    let raw: String = row.get(index)?;
    serde_json::from_str(&raw).map_err(|source| {
        cw_sqlite::rusqlite::Error::FromSqlConversionFailure(
            index,
            cw_sqlite::rusqlite::types::Type::Text,
            Box::new(source),
        )
    })
}
