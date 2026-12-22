//! Explicit cross-group transfer boundaries with source, destination and authority verification.

use cw_base::Error;
use cw_sqlite::rusqlite::{Connection, Row, params};
use time::OffsetDateTime;

use super::grant;
use super::request;
use super::roster;
use super::seat;
use crate::contract::{
    GroupId, GroupLifecycle, Request, RequestState, SeatHistoryEvent, SessionTransferOutcome,
    TransferAuthorization, TransferKind, TransferRecord, TransferRequest, TransferSession,
    bounded_identifier,
};
use crate::error;
use crate::error::Failure;

const SESSION_TRANSFER_CLASS: &str = "transfer";

const TRANSFER_COLUMNS: &str = "transfer_id, kind, source_group_id, destination_group_id, \
    subject, actor, auth_kind, auth_source, source_grant_id, destination_grant_id, reason, at";

/// Read-only view of committed cross-group transfers in a Formation home snapshot.
pub struct HomeTransferRead<'a> {
    pub(crate) conn: &'a Connection,
    pub(crate) available: bool,
}

impl HomeTransferRead<'_> {
    /// List all committed cross-group transfers in ascending `transfer_id` order.
    pub fn list(&self) -> Result<Vec<TransferRecord>, Error> {
        if !self.available {
            return Ok(Vec::new());
        }
        list_transfers(self.conn)
    }

    /// List committed cross-group transfers involving `group_id` as source or destination.
    pub fn for_group(&self, group_id: &GroupId) -> Result<Vec<TransferRecord>, Error> {
        if !self.available {
            return Ok(Vec::new());
        }
        list_transfers_for_group(self.conn, group_id)
    }
}

/// Transactional cross-group transfer boundary on `HomeTx`.
pub struct HomeTransferMut<'a> {
    pub(crate) conn: &'a Connection,
}

impl HomeTransferMut<'_> {
    /// List all committed cross-group transfers inside this write transaction.
    pub fn list(&self) -> Result<Vec<TransferRecord>, Error> {
        list_transfers(self.conn)
    }

    /// List committed cross-group transfers involving `group_id` inside this write transaction.
    pub fn for_group(&self, group_id: &GroupId) -> Result<Vec<TransferRecord>, Error> {
        list_transfers_for_group(self.conn, group_id)
    }

    /// Atomically transfer a live host session between two distinct groups after verifying source,
    /// destination, lifecycle, occupant generation and explicit authorization.
    pub fn transfer_session(
        &self,
        req: &TransferSession<'_>,
    ) -> Result<SessionTransferOutcome, Error> {
        validate_endpoints(req.source_group, req.destination_group, req.reason)?;
        let source_group = super::require_record_by_id(self.conn, req.source_group)?;
        let dest_group = super::require_record_by_id(self.conn, req.destination_group)?;
        if matches!(source_group.lifecycle, GroupLifecycle::Closed(_)) {
            return Err(
                Failure::GroupState("cannot transfer a session out of a closed group").into(),
            );
        }
        if !matches!(dest_group.lifecycle, GroupLifecycle::Active) {
            return Err(
                Failure::GroupState("destination group must be active for transfer").into(),
            );
        }
        let verified_auth = verify_authorization(
            self.conn,
            req.source_group,
            req.destination_group,
            req.authorization,
            TransferScope::Session {
                source_seat: req.source_seat,
                destination_seat: req.destination_seat,
            },
        )?;

        let _ = seat::verify_occupant(
            self.conn,
            req.source_group,
            req.source_seat,
            req.expected_source_generation,
            req.session,
        )?;
        if let Some(existing_dest) =
            seat::load_seat(self.conn, req.destination_group, req.destination_seat)?
        {
            if existing_dest.retired_at.is_some() {
                return Err(Failure::SeatRetired(req.destination_seat.to_owned()).into());
            }
            if let Some(expected_dest) = req.expected_destination_generation
                && existing_dest.generation != expected_dest
            {
                return Err(Failure::StaleSeatGeneration {
                    seat: req.destination_seat.to_owned(),
                    expected: expected_dest,
                    actual: existing_dest.generation,
                }
                .into());
            }
        } else if req.expected_destination_generation.is_some() {
            return Err(Failure::SeatNotFound(req.destination_seat.to_owned()).into());
        }

        let source_after = seat::unbind_seat_in_group(
            self.conn,
            req.source_group,
            req.source_seat,
            SeatHistoryEvent::TransferOut,
            req.at,
        )?;
        let dest_bind = seat::bind_seat(
            self.conn,
            req.destination_group,
            req.destination_seat,
            req.expected_destination_generation,
            Some(req.session),
            Some(SeatHistoryEvent::TransferIn),
            req.at,
        )?;
        let transfer = insert_transfer(
            self.conn,
            TransferKind::Session,
            req.source_group,
            req.destination_group,
            req.session.as_str(),
            &verified_auth,
            req.reason,
            req.at,
        )?;
        Ok(SessionTransferOutcome {
            source: source_after,
            destination: dest_bind.seat,
            replaced_destination_session: dest_bind.replaced_session,
            transfer,
        })
    }

    /// Atomically transfer an open request between two distinct groups after verifying source,
    /// destination, lifecycle and explicit authorization. Never carries source holders or grants.
    pub fn transfer_request(&self, req: &TransferRequest<'_>) -> Result<TransferRecord, Error> {
        validate_endpoints(req.source_group, req.destination_group, req.reason)?;
        let source_group = super::require_record_by_id(self.conn, req.source_group)?;
        let dest_group = super::require_record_by_id(self.conn, req.destination_group)?;
        if matches!(source_group.lifecycle, GroupLifecycle::Closed(_)) {
            return Err(
                Failure::GroupState("cannot transfer a request out of a closed group").into(),
            );
        }
        if !matches!(dest_group.lifecycle, GroupLifecycle::Active) {
            return Err(
                Failure::GroupState("destination group must be active for transfer").into(),
            );
        }
        let Some(existing) = request::load_request(self.conn, req.source_group, req.request_id)?
        else {
            return Err(Failure::RequestNotFound(req.request_id.to_owned()).into());
        };
        if !matches!(existing.state, RequestState::Open { .. }) {
            return Err(Failure::RequestConflict(
                "only open requests can be transferred across groups",
            )
            .into());
        }
        let target_workspaces = request_target_workspaces(&existing);
        let verified_auth = verify_authorization(
            self.conn,
            req.source_group,
            req.destination_group,
            req.authorization,
            TransferScope::Request {
                class: &existing.class,
                workspaces: &target_workspaces,
            },
        )?;
        if request::load_request(self.conn, req.destination_group, req.request_id)?.is_some() {
            return Err(
                Failure::RequestConflict("request id already exists in destination group").into(),
            );
        }

        let updated_at = OffsetDateTime::from_unix_timestamp(req.at)
            .map_err(|_| Failure::InvalidTransfer("transfer timestamp is out of range"))?;
        let moved = Request {
            updated_at,
            state: RequestState::Open {
                holder: req.destination_holder.map(str::to_owned),
            },
            ..existing
        };
        request::insert_request(self.conn, req.destination_group, &moved)?;
        request::delete_request(self.conn, req.source_group, req.request_id)?;
        insert_transfer(
            self.conn,
            TransferKind::Request,
            req.source_group,
            req.destination_group,
            req.request_id,
            &verified_auth,
            req.reason,
            req.at,
        )
    }
}

enum TransferScope<'a> {
    Session {
        source_seat: &'a str,
        destination_seat: &'a str,
    },
    Request {
        class: &'a str,
        workspaces: &'a [&'a str],
    },
}

struct VerifiedAuth<'a> {
    actor: &'a str,
    auth_kind: &'static str,
    auth_source: Option<&'a str>,
    source_grant_id: Option<i64>,
    destination_grant_id: Option<i64>,
}

struct RawTransferRow {
    transfer_id: i64,
    kind: String,
    source_group_id: String,
    destination_group_id: String,
    subject: String,
    actor: String,
    auth_kind: String,
    auth_source: Option<String>,
    source_grant_id: Option<i64>,
    destination_grant_id: Option<i64>,
    reason: String,
    at: i64,
}

fn validate_endpoints(
    source_group: &GroupId,
    destination_group: &GroupId,
    reason: &str,
) -> Result<(), Error> {
    if source_group == destination_group {
        return Err(Failure::InvalidTransfer(
            "source and destination groups must be distinct for cross-group transfer",
        )
        .into());
    }
    if reason.trim().is_empty() {
        return Err(Failure::InvalidTransfer("transfer reason must not be empty").into());
    }
    Ok(())
}

fn request_target_workspaces(request: &Request) -> Vec<&str> {
    let mut workspaces = Vec::with_capacity(1 + request.binds.len());
    workspaces.push(request.workspace.as_str());
    for bound in &request.binds {
        if !workspaces.contains(&bound.as_str()) {
            workspaces.push(bound.as_str());
        }
    }
    workspaces
}

fn required_seat_workspaces(
    conn: &Connection,
    endpoint: grant::TransferEndpoint,
    group_id: &GroupId,
    seat: &str,
) -> Result<Vec<String>, Error> {
    let ep = endpoint.as_str();
    let workspaces = roster::seat_assigned_workspaces(conn, group_id, seat)?.ok_or_else(|| {
        Failure::TransferUnauthorized(format!(
            "{ep} seat `{seat}` in group `{group_id}` is absent from the applied roster \
             for class `{SESSION_TRANSFER_CLASS}`"
        ))
    })?;
    if workspaces.is_empty() {
        return Err(Failure::TransferUnauthorized(format!(
            "{ep} seat `{seat}` in group `{group_id}` has no assigned workspaces \
             in the applied roster for class `{SESSION_TRANSFER_CLASS}`"
        ))
        .into());
    }
    Ok(workspaces)
}

fn verify_authorization<'a>(
    conn: &Connection,
    source_group: &GroupId,
    destination_group: &GroupId,
    authorization: TransferAuthorization<'a>,
    scope: TransferScope<'_>,
) -> Result<VerifiedAuth<'a>, Error> {
    match authorization {
        TransferAuthorization::Operator { actor, source } => {
            if !bounded_identifier(actor) {
                return Err(
                    Failure::InvalidTransfer("transfer actor must be a valid identifier").into(),
                );
            }
            if source.trim().is_empty() {
                return Err(Failure::TransferUnauthorized(
                    "operator transfer requires a non-empty authorization source".to_owned(),
                )
                .into());
            }
            Ok(VerifiedAuth {
                actor,
                auth_kind: "operator",
                auth_source: Some(source),
                source_grant_id: None,
                destination_grant_id: None,
            })
        }
        TransferAuthorization::Delegated {
            actor,
            source_grant_id,
            destination_grant_id,
        } => {
            if !bounded_identifier(actor) {
                return Err(
                    Failure::InvalidTransfer("transfer actor must be a valid identifier").into(),
                );
            }
            match scope {
                TransferScope::Session {
                    source_seat,
                    destination_seat,
                } => {
                    let source_workspaces = required_seat_workspaces(
                        conn,
                        grant::TransferEndpoint::Source,
                        source_group,
                        source_seat,
                    )?;
                    let destination_workspaces = required_seat_workspaces(
                        conn,
                        grant::TransferEndpoint::Destination,
                        destination_group,
                        destination_seat,
                    )?;
                    let source_refs: Vec<&str> =
                        source_workspaces.iter().map(String::as_str).collect();
                    let dest_refs: Vec<&str> =
                        destination_workspaces.iter().map(String::as_str).collect();
                    let _ = grant::verify_active_grant_for_actor(
                        conn,
                        grant::TransferEndpoint::Source,
                        source_group,
                        source_grant_id,
                        actor,
                        SESSION_TRANSFER_CLASS,
                        &source_refs,
                    )?;
                    let _ = grant::verify_active_grant_for_actor(
                        conn,
                        grant::TransferEndpoint::Destination,
                        destination_group,
                        destination_grant_id,
                        actor,
                        SESSION_TRANSFER_CLASS,
                        &dest_refs,
                    )?;
                }
                TransferScope::Request { class, workspaces } => {
                    let _ = grant::verify_active_grant_for_actor(
                        conn,
                        grant::TransferEndpoint::Source,
                        source_group,
                        source_grant_id,
                        actor,
                        class,
                        workspaces,
                    )?;
                    let _ = grant::verify_active_grant_for_actor(
                        conn,
                        grant::TransferEndpoint::Destination,
                        destination_group,
                        destination_grant_id,
                        actor,
                        class,
                        workspaces,
                    )?;
                }
            }
            Ok(VerifiedAuth {
                actor,
                auth_kind: "delegated",
                auth_source: None,
                source_grant_id: Some(source_grant_id),
                destination_grant_id: Some(destination_grant_id),
            })
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn insert_transfer(
    conn: &Connection,
    kind: TransferKind,
    source_group: &GroupId,
    destination_group: &GroupId,
    subject: &str,
    auth: &VerifiedAuth<'_>,
    reason: &str,
    at: i64,
) -> Result<TransferRecord, Error> {
    conn.execute(
        "INSERT INTO group_transfer(
            kind, source_group_id, destination_group_id, subject, actor,
            auth_kind, auth_source, source_grant_id, destination_grant_id, reason, at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        params![
            kind.as_str(),
            source_group.as_str(),
            destination_group.as_str(),
            subject,
            auth.actor,
            auth.auth_kind,
            auth.auth_source,
            auth.source_grant_id,
            auth.destination_grant_id,
            reason,
            at,
        ],
    )
    .map_err(error::sql)?;
    let transfer_id = conn.last_insert_rowid();
    Ok(TransferRecord {
        transfer_id,
        kind,
        source_group_id: source_group.clone(),
        destination_group_id: destination_group.clone(),
        subject: subject.to_owned(),
        actor: auth.actor.to_owned(),
        auth_kind: auth.auth_kind.to_owned(),
        auth_source: auth.auth_source.map(str::to_owned),
        source_grant_id: auth.source_grant_id,
        destination_grant_id: auth.destination_grant_id,
        reason: reason.to_owned(),
        at,
    })
}

fn list_transfers(conn: &Connection) -> Result<Vec<TransferRecord>, Error> {
    let query = format!("SELECT {TRANSFER_COLUMNS} FROM group_transfer ORDER BY transfer_id ASC");
    let mut stmt = conn.prepare(&query).map_err(error::sql)?;
    let rows = stmt
        .query_map([], decode_raw_transfer)
        .map_err(error::sql)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(error::sql)?;
    rows.into_iter().map(validate_raw_transfer).collect()
}

fn list_transfers_for_group(
    conn: &Connection,
    group_id: &GroupId,
) -> Result<Vec<TransferRecord>, Error> {
    let query = format!(
        "SELECT {TRANSFER_COLUMNS} FROM group_transfer
          WHERE source_group_id = ?1 OR destination_group_id = ?1
          ORDER BY transfer_id ASC"
    );
    let mut stmt = conn.prepare(&query).map_err(error::sql)?;
    let rows = stmt
        .query_map([group_id.as_str()], decode_raw_transfer)
        .map_err(error::sql)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(error::sql)?;
    rows.into_iter().map(validate_raw_transfer).collect()
}

fn decode_raw_transfer(row: &Row<'_>) -> cw_sqlite::rusqlite::Result<RawTransferRow> {
    Ok(RawTransferRow {
        transfer_id: row.get(0)?,
        kind: row.get(1)?,
        source_group_id: row.get(2)?,
        destination_group_id: row.get(3)?,
        subject: row.get(4)?,
        actor: row.get(5)?,
        auth_kind: row.get(6)?,
        auth_source: row.get(7)?,
        source_grant_id: row.get(8)?,
        destination_grant_id: row.get(9)?,
        reason: row.get(10)?,
        at: row.get(11)?,
    })
}

fn validate_raw_transfer(raw: RawTransferRow) -> Result<TransferRecord, Error> {
    let kind = TransferKind::from_wire(&raw.kind).ok_or_else(|| {
        Failure::HomeCorrupt(format!("invalid group_transfer.kind: {}", raw.kind))
    })?;
    let source_group_id = GroupId::try_new(raw.source_group_id)
        .map_err(|_| Failure::HomeCorrupt("invalid group_transfer.source_group_id".to_owned()))?;
    let destination_group_id = GroupId::try_new(raw.destination_group_id).map_err(|_| {
        Failure::HomeCorrupt("invalid group_transfer.destination_group_id".to_owned())
    })?;
    Ok(TransferRecord {
        transfer_id: raw.transfer_id,
        kind,
        source_group_id,
        destination_group_id,
        subject: raw.subject,
        actor: raw.actor,
        auth_kind: raw.auth_kind,
        auth_source: raw.auth_source,
        source_grant_id: raw.source_grant_id,
        destination_grant_id: raw.destination_grant_id,
        reason: raw.reason,
        at: raw.at,
    })
}
