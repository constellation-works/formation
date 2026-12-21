//! Room-scoped authority grants, withholds, effective lists and checks.

mod authority;
mod binding;
pub mod catalog;
mod house;
mod load;
mod rule;
#[cfg(test)]
mod tests;

use cw_base::{Error, Kind};
use formation_store::contract::roster::Rank;
use formation_store::contract::{
    ADMIRAL, AuditInput, GENERAL, GrantOrigin as Origin, GrantRecord, GroupLifecycle, HouseClass,
    NewGrant, RevokeStatus, rfc3339,
};
use formation_store::{
    GroupId, GroupSnapshot, GroupTx, HomeStore, RosterSeat, Snapshot, Store, Tx,
};
use std::collections::HashSet;

use crate::Env;
use crate::app::roster::catalog::GroupVersion;
use crate::app::roster::keeper;
use crate::composition::Caller;
use crate::runtime;
use crate::runtime::{App, AuditAction, Ctx, RoomAccess, Target};

pub use authority::{AuthorityGroup, AuthorityLine, AuthorityList, GroupBy, ListQuery};
pub use binding::{
    MAX_SEAT_BYTES, MAX_SEAT_RULES, RuleListWarning, RuleView, SeatRuleGroup, SeatRuleList,
    format_rule_line, format_seat_list,
};
pub use catalog::{CATALOG, ClassSpec, DefaultHolder};
pub use formation_store::contract::{
    GrantEffect, GrantLifetime, GrantOrigin, GrantTargetKind, RuleLifetime, RuleOrigin,
};
pub use house::{CheckedHouse, MAX_RULE_WORKSPACES};
pub use load::Loaded;
pub use rule::{ALL_WORKSPACES, EffectiveEntry, EffectiveSeat};

/// A grant operation.
pub enum Command<'a> {
    /// Add a day grant to, or withhold a class from, a rank or seat.
    Set {
        /// Whether the record widens (`Grant`) or narrows (`Withhold`) authority.
        effect: GrantEffect,
        /// Rank or seat name.
        to: String,
        /// Authority class name.
        class: String,
        /// Workspace name or `all`.
        workspace: String,
        /// Optional condition in words.
        limit: Option<String>,
        /// Lifetime (`day`).
        lifetime: String,
        /// Where the admiral gave this direction; optional from a terminal.
        source: Option<String>,
        /// Queue a fixed wake for an idle Codex session.
        queue: &'a dyn Fn(&str) -> bool,
    },
    /// Revoke an active grant or withhold by identifier.
    Revoke {
        /// Grant identifier.
        id: i64,
        /// Queue a fixed wake for an idle Codex session.
        queue: &'a dyn Fn(&str) -> bool,
    },
    /// Load the house catalog from its bytes, replacing the earlier house entries together.
    Load {
        /// The house catalog (version 1, 2 or 3), a TOML or JSON document.
        bytes: Vec<u8>,
        /// Queue a fixed wake for an idle Codex session.
        queue: &'a dyn Fn(&str) -> bool,
    },
    /// Validate a house catalog offline without opening a room.
    CheckHouse {
        /// The house catalog (version 1, 2 or 3), a TOML or JSON document.
        bytes: Vec<u8>,
    },
    /// List active room grants, one seat's effective authority, or who settles what.
    List {
        /// The seat, grouping axis and filters to list by.
        query: ListQuery,
    },
    /// Check whether a seat may settle a class in a workspace.
    Check {
        /// Seat name in the applied roster.
        seat: String,
        /// Authority class name.
        class: String,
        /// Optional workspace override.
        workspace: Option<String>,
    },
    /// List active or retired rules in the room, or those binding one seat.
    ListRule {
        /// Optional seat whose binding rules should be listed.
        seat: Option<String>,
        /// Optional workspace filter.
        workspace: Option<String>,
        /// Optional subject filter.
        about: Option<String>,
        /// Whether to list retired rules instead of active rules.
        retired: bool,
    },
    /// Show one rule record by identifier.
    ShowRule {
        /// Rule slug identifier.
        id: String,
    },
}

/// One active grant or withhold as listed by `grant list` and returned by `add`/`withhold`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GrantView {
    /// Room grant identifier.
    pub id: i64,
    /// Whether this record grants or withholds authority.
    pub effect: GrantEffect,
    /// Target rank or seat name.
    pub to: String,
    /// Whether `to` names a seat or a rank.
    pub target_kind: GrantTargetKind,
    /// Authority class identifier.
    pub class: String,
    /// Workspace identifier or `"all"`.
    pub workspace: String,
    /// Optional condition in words.
    pub limit: Option<String>,
    /// Lifetime (`day` or `standing`).
    pub lifetime: GrantLifetime,
    /// Operator direction source text.
    pub source: String,
    /// Seat that entered the grant; `None` only for a record from an earlier build.
    pub entered_by: Option<String>,
    /// When entered, as RFC 3339 UTC.
    pub entered_at: Option<String>,
    /// Whether the holder is the caller's own seat or rank.
    pub self_entered: bool,
    /// Where the entry lives: the room for a day entry, the house file for a standing one.
    pub origin: Origin,
}

/// Grant outcomes, independent of CLI presentation.
pub enum Outcome {
    /// A grant or withhold was added.
    Recorded {
        /// Stored record view.
        grant: GrantView,
        /// Joined seats mailed because their effective list changed.
        notified: Vec<String>,
    },
    /// A grant or withhold was revoked.
    Revoked {
        /// Revoked grant identifier.
        id: i64,
        /// Seat that revoked it; `None` only for a record from an earlier build.
        revoked_by: Option<String>,
        /// When revoked, as RFC 3339 UTC.
        revoked_at: Option<String>,
        /// Joined seats mailed because their effective list changed.
        notified: Vec<String>,
    },
    /// The house catalog was loaded.
    Loaded(Loaded),
    /// A house catalog passed offline validation.
    CheckedHouse(CheckedHouse),
    /// Active grants and withholds in the room.
    RoomList(Vec<GrantView>),
    /// Effective authority for one seat.
    SeatList(EffectiveSeat),
    /// Who settles which class, grouped by one axis.
    AuthorityList(AuthorityList),
    /// A `grant check` succeeded.
    Checked {
        /// Checked seat name.
        seat: String,
        /// Checked seat role.
        role: String,
        /// Winning entry covering the class and workspace.
        entry: EffectiveEntry,
    },
    /// Rules in the room matching a room-wide query.
    RuleRoomList {
        /// Matching rules.
        rules: Vec<RuleView>,
        /// Whether this list holds retired rules.
        retired: bool,
    },
    /// Rules resolved for one seat in the applied roster.
    RuleSeatList(SeatRuleList),
    /// One rule record retrieved by identifier.
    RuleShown(RuleView),
}

struct MutationInput<'a> {
    effect: GrantEffect,
    to: &'a str,
    class: &'a str,
    workspace: &'a str,
    limit: Option<&'a str>,
    lifetime: &'a str,
    source: Option<&'a str>,
}

/// Who sends grant-change notification envelopes.
struct Notifier<'a> {
    seat: &'a str,
    terminal: bool,
}

/// The seats a change can reach and the classes in force after it.
struct Audience<'a> {
    roster: &'a [RosterSeat],
    joined: &'a HashSet<String>,
    classes: &'a [ClassSpec<'a>],
}

/// What changed, for the mail each affected seat receives.
enum Change<'a> {
    /// One room grant or withhold was added or revoked.
    Grant {
        grant: &'a GrantRecord,
        action: &'a str,
        self_entered: bool,
    },
    /// The house grants file was loaded.
    Load { entries: usize, classes: usize },
}

struct GrantApp<'a>(std::marker::PhantomData<&'a ()>);

impl<'a> App for GrantApp<'a> {
    type Command = Command<'a>;

    type Outcome = Outcome;

    fn room_access<'cmd>(cmd: &'cmd Command<'a>) -> RoomAccess<'cmd> {
        match cmd {
            Command::CheckHouse { .. } => RoomAccess::None,
            Command::Set { .. }
            | Command::Revoke { .. }
            | Command::Load { .. }
            | Command::List { .. }
            | Command::Check { .. }
            | Command::ListRule { .. }
            | Command::ShowRule { .. } => RoomAccess::OptionalMember,
        }
    }

    fn audit(cmd: &Command<'a>) -> Option<AuditAction> {
        match cmd {
            Command::Set {
                effect,
                limit,
                source,
                ..
            } => {
                let name = match effect {
                    GrantEffect::Grant => "grant add",
                    GrantEffect::Withhold => "grant withhold",
                };
                Some(AuditAction::new(
                    name,
                    [
                        ("to", AuditInput::Redacted),
                        ("class", AuditInput::Redacted),
                        ("workspace", AuditInput::Redacted),
                        ("limit", AuditInput::redacted_if(limit.is_some())),
                        ("lifetime", AuditInput::Redacted),
                        ("source", AuditInput::redacted_if(source.is_some())),
                    ],
                ))
            }
            Command::Revoke { id, .. } => Some(AuditAction::new(
                "grant revoke",
                [("id", AuditInput::Integer(*id))],
            )),
            Command::Load { .. } => Some(AuditAction::new(
                "house load",
                [("catalog", AuditInput::Redacted)],
            )),
            Command::CheckHouse { .. }
            | Command::List { .. }
            | Command::Check { .. }
            | Command::ListRule { .. }
            | Command::ShowRule { .. } => None,
        }
    }

    fn run(ctx: &Ctx<'_>, cmd: Command<'a>) -> Result<Outcome, Error> {
        if let Command::CheckHouse { bytes } = cmd {
            return house::check(&bytes).map(Outcome::CheckedHouse);
        }
        let now = (ctx.clock)();
        let now_sec = now.unix_timestamp();
        let now_ns = i64::from(now.nanosecond());

        match ctx.target()? {
            Target::Legacy(mail) => {
                let store = &mail.store;
                match cmd {
                    Command::Set {
                        effect,
                        to,
                        class,
                        workspace,
                        limit,
                        lifetime,
                        source,
                        queue,
                    } => {
                        let (outcome, notified) = record_grant(
                            store,
                            &mail.caller,
                            now_sec,
                            now_ns,
                            &MutationInput {
                                effect,
                                to: &to,
                                class: &class,
                                workspace: &workspace,
                                limit: limit.as_deref(),
                                lifetime: &lifetime,
                                source: source.as_deref(),
                            },
                        )?;
                        wake_notified(ctx, &notified, queue);
                        Ok(outcome)
                    }
                    Command::Revoke { id, queue } => {
                        let (outcome, notified) = revoke_grant(store, &mail.caller, now_sec, id)?;
                        wake_notified(ctx, &notified, queue);
                        Ok(outcome)
                    }
                    Command::Load { bytes, queue } => {
                        let (outcome, notified) =
                            load::load(store, &mail.caller, now_sec, now_ns, &bytes, "house load")?;
                        wake_notified(ctx, &notified, queue);
                        Ok(outcome)
                    }
                    Command::CheckHouse { .. } => unreachable!(),
                    Command::List { query } => list_grants(store, &mail.caller, query),
                    Command::Check {
                        seat,
                        class,
                        workspace,
                    } => check_grant(store, &mail.caller, &seat, &class, workspace.as_deref()),
                    Command::ListRule {
                        seat,
                        workspace,
                        about,
                        retired,
                    } => list_rules(
                        store,
                        &mail.caller,
                        seat.as_deref(),
                        workspace.as_deref(),
                        about.as_deref(),
                        retired,
                    ),
                    Command::ShowRule { id } => show_rule(store, &mail.caller, &id),
                }
            }
            Target::Home(home_group) => {
                let home = &home_group.home;
                let group = &home_group.group;
                match cmd {
                    Command::Set {
                        effect,
                        to,
                        class,
                        workspace,
                        limit,
                        lifetime,
                        source,
                        queue,
                    } => {
                        let (outcome, notified) = record_grant_group(
                            home,
                            group,
                            &home_group.caller,
                            now_sec,
                            now_ns,
                            &MutationInput {
                                effect,
                                to: &to,
                                class: &class,
                                workspace: &workspace,
                                limit: limit.as_deref(),
                                lifetime: &lifetime,
                                source: source.as_deref(),
                            },
                        )?;
                        wake_notified(ctx, &notified, queue);
                        Ok(outcome)
                    }
                    Command::Revoke { id, queue } => {
                        let (outcome, notified) =
                            revoke_grant_group(home, group, &home_group.caller, now_sec, id)?;
                        wake_notified(ctx, &notified, queue);
                        Ok(outcome)
                    }
                    Command::Load { bytes, queue } => {
                        let (outcome, notified) = load::load_group(
                            home,
                            group,
                            &home_group.caller,
                            now_sec,
                            now_ns,
                            &bytes,
                            "house load",
                        )?;
                        wake_notified(ctx, &notified, queue);
                        Ok(outcome)
                    }
                    Command::CheckHouse { .. } => unreachable!(),
                    Command::List { query } => {
                        list_grants_group(home, group, &home_group.caller, query)
                    }
                    Command::Check {
                        seat,
                        class,
                        workspace,
                    } => check_grant_group(
                        home,
                        group,
                        &home_group.caller,
                        &seat,
                        &class,
                        workspace.as_deref(),
                    ),
                    Command::ListRule {
                        seat,
                        workspace,
                        about,
                        retired,
                    } => list_rules_group(
                        home,
                        group,
                        &home_group.caller,
                        seat.as_deref(),
                        workspace.as_deref(),
                        about.as_deref(),
                        retired,
                    ),
                    Command::ShowRule { id } => {
                        show_rule_group(home, group, &home_group.caller, &id)
                    }
                }
            }
        }
    }

    fn target(out: &Outcome) -> Option<String> {
        match out {
            Outcome::Recorded { grant, .. } => Some(grant.id.to_string()),
            Outcome::Revoked { id, .. } => Some(id.to_string()),
            Outcome::Loaded(_)
            | Outcome::CheckedHouse(_)
            | Outcome::RoomList(_)
            | Outcome::SeatList(_)
            | Outcome::AuthorityList(_)
            | Outcome::Checked { .. }
            | Outcome::RuleRoomList { .. }
            | Outcome::RuleSeatList(_)
            | Outcome::RuleShown(_) => None,
        }
    }
}

/// Run a grant operation and hand its typed outcome to the CLI surface.
pub fn exec<R>(env: &Env, cmd: Command<'_>, finish: impl FnOnce(Result<Outcome, Error>) -> R) -> R {
    runtime::exec::<GrantApp<'_>, R>(env, cmd, finish)
}

fn record_grant(
    store: &Store,
    caller: &Caller,
    now_sec: i64,
    now_ns: i64,
    input: &MutationInput<'_>,
) -> Result<(Outcome, Vec<String>), Error> {
    store.write(|tx| {
        require_open_tx(tx)?;
        let version = GroupVersion::from_record(tx.group().get()?.as_ref());
        let roster = require_roster_tx(tx)?;
        let entered_by = require_joined_caller_tx(tx, caller, &roster)?;
        let terminal = matches!(caller, Caller::Admiral);

        let house = tx.grants().house_classes()?;
        let classes = catalog::with_house(&house);
        rule::validate_class_for_mutation_for(version, input.class, &classes)?;
        let workspace = rule::validate_write_workspace(input.workspace, &roster)?;
        let lifetime = rule::validate_lifetime(input.lifetime)?;
        let source = rule::resolve_source_for(version, input.source, terminal)?;
        let limit = rule::validate_limit(input.limit)?;
        let (target_kind, target) = rule::resolve_holder_for(version, input.to, &roster)?;

        let joined: HashSet<String> = tx.seats().all_names()?.into_iter().collect();
        let before_grants = tx.grants().active()?;
        let before_map =
            snapshot_effective_for(version, &roster, &joined, &before_grants, &classes);

        let inserted = tx.grants().insert(&NewGrant {
            effect: input.effect,
            target_kind,
            target: &target,
            class: input.class,
            workspace,
            limit,
            lifetime,
            origin: Origin::Room,
            source,
            entered_by: Some(entered_by.as_str()),
            entered_at: now_sec,
            entered_at_ns: now_ns,
        })?;

        let after_grants = tx.grants().active()?;
        let self_entered = rule::is_self_entered(&inserted, &roster);
        let action = match input.effect {
            GrantEffect::Grant => "added",
            GrantEffect::Withhold => "withheld",
        };
        let notified = notify_changed(
            tx,
            version,
            &Audience {
                roster: &roster,
                joined: &joined,
                classes: &classes,
            },
            &before_map,
            &after_grants,
            &Change::Grant {
                grant: &inserted,
                action,
                self_entered,
            },
            Notifier {
                seat: entered_by.as_str(),
                terminal,
            },
            now_sec,
        )?;

        Ok((
            Outcome::Recorded {
                grant: grant_view(inserted, self_entered),
                notified: notified.clone(),
            },
            notified,
        ))
    })
}

fn record_grant_group(
    home: &HomeStore,
    group: &GroupId,
    caller: &Caller,
    now_sec: i64,
    now_ns: i64,
    input: &MutationInput<'_>,
) -> Result<(Outcome, Vec<String>), Error> {
    home.write_group(group, |tx| {
        let version = GroupVersion::from_format(tx.record().format_version);
        let roster = require_roster_group_tx(tx)?;
        let entered_by = require_joined_caller_group_tx(tx, caller, &roster)?;
        let terminal = matches!(caller, Caller::Admiral);

        let house = tx.grants().house_classes()?;
        let classes = catalog::with_house(&house);
        rule::validate_class_for_mutation_for(version, input.class, &classes)?;
        let workspace = rule::validate_write_workspace(input.workspace, &roster)?;
        let lifetime = rule::validate_lifetime(input.lifetime)?;
        let source = rule::resolve_source_for(version, input.source, terminal)?;
        let limit = rule::validate_limit(input.limit)?;
        let (target_kind, target) = rule::resolve_holder_for(version, input.to, &roster)?;

        let joined: HashSet<String> = tx.seats().all_active_names()?.into_iter().collect();
        let before_grants = tx.grants().active()?;
        let before_map =
            snapshot_effective_for(version, &roster, &joined, &before_grants, &classes);

        let inserted = tx.grants().insert(&NewGrant {
            effect: input.effect,
            target_kind,
            target: &target,
            class: input.class,
            workspace,
            limit,
            lifetime,
            origin: Origin::Room,
            source,
            entered_by: Some(entered_by.as_str()),
            entered_at: now_sec,
            entered_at_ns: now_ns,
        })?;

        let after_grants = tx.grants().active()?;
        let self_entered = rule::is_self_entered(&inserted, &roster);
        let action = match input.effect {
            GrantEffect::Grant => "added",
            GrantEffect::Withhold => "withheld",
        };
        let notified = notify_changed_group(
            tx,
            version,
            &Audience {
                roster: &roster,
                joined: &joined,
                classes: &classes,
            },
            &before_map,
            &after_grants,
            &Change::Grant {
                grant: &inserted,
                action,
                self_entered,
            },
            Notifier {
                seat: entered_by.as_str(),
                terminal,
            },
            now_sec,
        )?;

        Ok((
            Outcome::Recorded {
                grant: grant_view(inserted, self_entered),
                notified: notified.clone(),
            },
            notified,
        ))
    })
}

fn revoke_grant(
    store: &Store,
    caller: &Caller,
    now_sec: i64,
    id: i64,
) -> Result<(Outcome, Vec<String>), Error> {
    store.write(|tx| {
        require_open_tx(tx)?;
        let version = GroupVersion::from_record(tx.group().get()?.as_ref());
        let roster = require_roster_tx(tx)?;
        let revoked_by = require_joined_caller_tx(tx, caller, &roster)?;
        require_room_authority_tx(tx, caller, &revoked_by, "grant revoke")?;
        let terminal = matches!(caller, Caller::Admiral);

        let house = tx.grants().house_classes()?;
        let classes = catalog::with_house(&house);
        let joined: HashSet<String> = tx.seats().all_names()?.into_iter().collect();
        let before_grants = tx.grants().active()?;
        if before_grants
            .iter()
            .any(|grant| grant.id == id && grant.origin == Origin::HouseFile)
        {
            return Err(rule::refused(
                "grant_standing",
                format!(
                    "grant `{id}` is a house-file entry; change the grants file and load it again"
                ),
            ));
        }
        let before_map =
            snapshot_effective_for(version, &roster, &joined, &before_grants, &classes);

        let revoked = match tx.grants().revoke(id, Some(revoked_by.as_str()), now_sec)? {
            RevokeStatus::Revoked(record) => *record,
            RevokeStatus::NotFound => {
                return Err(rule::refused(
                    "unknown_grant",
                    format!("no grant `{id}` in this room; run `formation grant list` to see ids"),
                ));
            }
            RevokeStatus::AlreadyRevoked => {
                return Err(rule::refused(
                    "grant_already_revoked",
                    format!("grant `{id}` is already revoked"),
                ));
            }
        };

        let after_grants = tx.grants().active()?;
        let self_entered = rule::is_self_entered(&revoked, &roster);
        let notified = notify_changed(
            tx,
            version,
            &Audience {
                roster: &roster,
                joined: &joined,
                classes: &classes,
            },
            &before_map,
            &after_grants,
            &Change::Grant {
                grant: &revoked,
                action: "revoked",
                self_entered,
            },
            Notifier {
                seat: revoked_by.as_str(),
                terminal,
            },
            now_sec,
        )?;

        Ok((
            Outcome::Revoked {
                id,
                revoked_by: Some(revoked_by),
                revoked_at: rfc3339(now_sec),
                notified: notified.clone(),
            },
            notified,
        ))
    })
}

fn revoke_grant_group(
    home: &HomeStore,
    group: &GroupId,
    caller: &Caller,
    now_sec: i64,
    id: i64,
) -> Result<(Outcome, Vec<String>), Error> {
    home.write_group(group, |tx| {
        let version = GroupVersion::from_format(tx.record().format_version);
        let roster = require_roster_group_tx(tx)?;
        let revoked_by = require_joined_caller_group_tx(tx, caller, &roster)?;
        require_group_authority_tx(tx, caller, &revoked_by, "grant revoke")?;
        let terminal = matches!(caller, Caller::Admiral);

        let house = tx.grants().house_classes()?;
        let classes = catalog::with_house(&house);
        let joined: HashSet<String> = tx.seats().all_active_names()?.into_iter().collect();
        let before_grants = tx.grants().active()?;
        if before_grants
            .iter()
            .any(|grant| grant.id == id && grant.origin == Origin::HouseFile)
        {
            return Err(rule::refused(
                "grant_standing",
                format!(
                    "grant `{id}` is a house-file entry; change the grants file and load it again"
                ),
            ));
        }
        let before_map =
            snapshot_effective_for(version, &roster, &joined, &before_grants, &classes);

        let revoked = match tx.grants().revoke(id, Some(revoked_by.as_str()), now_sec)? {
            RevokeStatus::Revoked(record) => *record,
            RevokeStatus::NotFound => {
                return Err(rule::refused(
                    "unknown_grant",
                    format!("no grant `{id}` in this group; run `formation grant list` to see ids"),
                ));
            }
            RevokeStatus::AlreadyRevoked => {
                return Err(rule::refused(
                    "grant_already_revoked",
                    format!("grant `{id}` is already revoked"),
                ));
            }
        };

        let after_grants = tx.grants().active()?;
        let self_entered = rule::is_self_entered(&revoked, &roster);
        let notified = notify_changed_group(
            tx,
            version,
            &Audience {
                roster: &roster,
                joined: &joined,
                classes: &classes,
            },
            &before_map,
            &after_grants,
            &Change::Grant {
                grant: &revoked,
                action: "revoked",
                self_entered,
            },
            Notifier {
                seat: revoked_by.as_str(),
                terminal,
            },
            now_sec,
        )?;

        Ok((
            Outcome::Revoked {
                id,
                revoked_by: Some(revoked_by),
                revoked_at: rfc3339(now_sec),
                notified: notified.clone(),
            },
            notified,
        ))
    })
}

fn list_grants(store: &Store, caller: &Caller, query: ListQuery) -> Result<Outcome, Error> {
    let snapshot = store.read_compat()?;
    let version = GroupVersion::from_store_format(&snapshot.group().store_format()?);
    let roster = listed_roster_snapshot(&snapshot)?;
    validate_caller_snapshot(&snapshot, caller, &roster)?;
    let closed = snapshot.closure()?.is_some();
    let active = snapshot.grants().active()?;
    let house = snapshot.grants().house_classes()?;
    render_grant_list(version, &roster, active, house, closed, query)
}

fn list_grants_group(
    home: &HomeStore,
    group: &GroupId,
    caller: &Caller,
    query: ListQuery,
) -> Result<Outcome, Error> {
    let home_snap = home.read()?;
    let snapshot = home_snap.group(group)?;
    let version = GroupVersion::from_format(snapshot.record().format_version);
    let roster = require_roster_group_snapshot(&snapshot)?;
    validate_caller_group_snapshot(&snapshot, caller, &roster)?;
    let closed = matches!(snapshot.record().lifecycle, GroupLifecycle::Closed(_));
    let active = snapshot.grants().active()?;
    let house = snapshot.grants().house_classes()?;
    render_grant_list(version, &roster, active, house, closed, query)
}

fn render_grant_list(
    version: GroupVersion,
    roster: &[RosterSeat],
    active: Vec<GrantRecord>,
    house: Vec<HouseClass>,
    closed: bool,
    query: ListQuery,
) -> Result<Outcome, Error> {
    if query.is_authority_view() {
        let grants = authorizing(active, closed);
        let classes = catalog::with_house(&house);
        return authority::authority_list_for(version, roster, &grants, &classes, query)
            .map(Outcome::AuthorityList);
    }
    if let Some(seat_name) = query.seat.as_deref() {
        if version.is_platoon() && seat_name == Rank::Private.as_str() {
            return Err(rule::private_no_seat());
        }
        let roster_seat = find_roster_seat(roster, seat_name)?;
        let grants = authorizing(active, closed);
        let classes = catalog::with_house(&house);
        Ok(Outcome::SeatList(rule::effective_for_seat_for(
            version,
            roster_seat,
            roster,
            &grants,
            &classes,
        )))
    } else {
        let views = active
            .into_iter()
            .map(|record| {
                let self_entered = rule::is_self_entered(&record, roster);
                grant_view(record, self_entered)
            })
            .collect();
        Ok(Outcome::RoomList(views))
    }
}

pub(super) fn effective_seat(
    snapshot: &Snapshot,
    seat: &RosterSeat,
    roster: &[RosterSeat],
) -> Result<EffectiveSeat, Error> {
    let version = GroupVersion::from_store_format(&snapshot.group().store_format()?);
    let grants = authorizing(snapshot.grants().active()?, snapshot.closure()?.is_some());
    let house = snapshot.grants().house_classes()?;
    let classes = catalog::with_house(&house);
    Ok(rule::effective_for_seat_for(
        version, seat, roster, &grants, &classes,
    ))
}

pub(super) fn active_rule_count(snapshot: &Snapshot, seat: &RosterSeat) -> Result<usize, Error> {
    let version = GroupVersion::from_store_format(&snapshot.group().store_format()?);
    let records = snapshot.rules().active()?;
    Ok(
        binding::seat_rules_for(version, seat, &records, None, None, false)
            .all_rules()
            .len(),
    )
}

pub(super) fn effective_seat_group(
    snapshot: &GroupSnapshot<'_>,
    seat: &RosterSeat,
    roster: &[RosterSeat],
) -> Result<EffectiveSeat, Error> {
    let version = GroupVersion::from_format(snapshot.record().format_version);
    let closed = matches!(snapshot.record().lifecycle, GroupLifecycle::Closed(_));
    let grants = authorizing(snapshot.grants().active()?, closed);
    let house = snapshot.grants().house_classes()?;
    let classes = catalog::with_house(&house);
    Ok(rule::effective_for_seat_for(
        version, seat, roster, &grants, &classes,
    ))
}

pub(super) fn active_rule_count_group(
    snapshot: &GroupSnapshot<'_>,
    seat: &RosterSeat,
) -> Result<usize, Error> {
    let version = GroupVersion::from_format(snapshot.record().format_version);
    let records = snapshot.rules().active()?;
    Ok(
        binding::seat_rules_for(version, seat, &records, None, None, false)
            .all_rules()
            .len(),
    )
}

fn check_grant(
    store: &Store,
    caller: &Caller,
    seat: &str,
    class: &str,
    workspace: Option<&str>,
) -> Result<Outcome, Error> {
    let snapshot = store.read_compat()?;
    let version = GroupVersion::from_store_format(&snapshot.group().store_format()?);
    let roster = require_roster_snapshot(&snapshot)?;
    validate_caller_snapshot(&snapshot, caller, &roster)?;
    let grants = authorizing(snapshot.grants().active()?, snapshot.closure()?.is_some());
    let house = snapshot.grants().house_classes()?;
    run_check_grant(version, &roster, &grants, &house, seat, class, workspace)
}

fn check_grant_group(
    home: &HomeStore,
    group: &GroupId,
    caller: &Caller,
    seat: &str,
    class: &str,
    workspace: Option<&str>,
) -> Result<Outcome, Error> {
    let home_snap = home.read()?;
    let snapshot = home_snap.group(group)?;
    let version = GroupVersion::from_format(snapshot.record().format_version);
    let roster = require_roster_group_snapshot(&snapshot)?;
    validate_caller_group_snapshot(&snapshot, caller, &roster)?;
    let closed = matches!(snapshot.record().lifecycle, GroupLifecycle::Closed(_));
    let grants = authorizing(snapshot.grants().active()?, closed);
    let house = snapshot.grants().house_classes()?;
    run_check_grant(version, &roster, &grants, &house, seat, class, workspace)
}

fn run_check_grant(
    version: GroupVersion,
    roster: &[RosterSeat],
    grants: &[GrantRecord],
    house: &[HouseClass],
    seat: &str,
    class: &str,
    workspace: Option<&str>,
) -> Result<Outcome, Error> {
    if version.is_platoon() && seat == Rank::Private.as_str() {
        return Err(rule::private_no_seat());
    }
    let roster_seat = find_roster_seat(roster, seat)?;
    let assigned = roster_seat.assigned_workspaces();
    let workspace = match workspace {
        Some(value) => rule::validate_workspace(value)?,
        None => assigned.first().map_or(ALL_WORKSPACES, String::as_str),
    };
    let entry = check_authority_for(
        version,
        roster_seat,
        class,
        workspace,
        roster,
        grants,
        house,
    )?;
    Ok(Outcome::Checked {
        seat: roster_seat.name.clone(),
        role: roster_seat.role.clone(),
        entry,
    })
}

fn list_rules(
    store: &Store,
    caller: &Caller,
    seat: Option<&str>,
    workspace: Option<&str>,
    about: Option<&str>,
    retired: bool,
) -> Result<Outcome, Error> {
    let snapshot = store.read_compat()?;
    let version = GroupVersion::from_store_format(&snapshot.group().store_format()?);
    let roster = listed_roster_snapshot(&snapshot)?;
    validate_caller_snapshot(&snapshot, caller, &roster)?;
    let workspace = workspace.map(rule::validate_workspace).transpose()?;
    let records = if retired {
        snapshot.rules().retired()?
    } else {
        snapshot.rules().active()?
    };
    render_rule_list(version, &roster, records, seat, workspace, about, retired)
}

fn list_rules_group(
    home: &HomeStore,
    group: &GroupId,
    caller: &Caller,
    seat: Option<&str>,
    workspace: Option<&str>,
    about: Option<&str>,
    retired: bool,
) -> Result<Outcome, Error> {
    let home_snap = home.read()?;
    let snapshot = home_snap.group(group)?;
    let version = GroupVersion::from_format(snapshot.record().format_version);
    let roster = require_roster_group_snapshot(&snapshot)?;
    validate_caller_group_snapshot(&snapshot, caller, &roster)?;
    let workspace = workspace.map(rule::validate_workspace).transpose()?;
    let records = if retired {
        snapshot.rules().retired()?
    } else {
        snapshot.rules().active()?
    };
    render_rule_list(version, &roster, records, seat, workspace, about, retired)
}

fn render_rule_list(
    version: GroupVersion,
    roster: &[RosterSeat],
    records: Vec<formation_store::contract::RuleRecord>,
    seat: Option<&str>,
    workspace: Option<&str>,
    about: Option<&str>,
    retired: bool,
) -> Result<Outcome, Error> {
    if let Some(seat_name) = seat {
        if version.is_platoon() && seat_name == Rank::Private.as_str() {
            return Err(rule::private_no_seat());
        }
        let roster_seat = find_roster_seat(roster, seat_name)?;
        let list =
            binding::seat_rules_for(version, roster_seat, &records, workspace, about, retired);
        Ok(Outcome::RuleSeatList(list))
    } else {
        let rules = binding::filter_room_rules(records, workspace, about);
        Ok(Outcome::RuleRoomList { rules, retired })
    }
}

fn show_rule(store: &Store, caller: &Caller, id: &str) -> Result<Outcome, Error> {
    let snapshot = store.read_compat()?;
    let roster = listed_roster_snapshot(&snapshot)?;
    validate_caller_snapshot(&snapshot, caller, &roster)?;
    let record = snapshot.rules().get(id)?.ok_or_else(|| {
        rule::refused(
            "unknown_rule",
            format!("no rule `{id}` in this room; run `formation rule list` to see ids"),
        )
    })?;
    Ok(Outcome::RuleShown(binding::rule_view(record)))
}

fn show_rule_group(
    home: &HomeStore,
    group: &GroupId,
    caller: &Caller,
    id: &str,
) -> Result<Outcome, Error> {
    let home_snap = home.read()?;
    let snapshot = home_snap.group(group)?;
    let roster = require_roster_group_snapshot(&snapshot)?;
    validate_caller_group_snapshot(&snapshot, caller, &roster)?;
    let record = snapshot.rules().get(id)?.ok_or_else(|| {
        rule::refused(
            "unknown_rule",
            format!("no rule `{id}` in this group; run `formation rule list` to see ids"),
        )
    })?;
    Ok(Outcome::RuleShown(binding::rule_view(record)))
}

pub(super) fn check_authority_for(
    version: GroupVersion,
    seat: &RosterSeat,
    class: &str,
    workspace: &str,
    roster: &[RosterSeat],
    grants: &[GrantRecord],
    house: &[HouseClass],
) -> Result<EffectiveEntry, Error> {
    if version.is_platoon() && seat.role == Rank::Private.as_str() {
        return Err(rule::private_no_seat());
    }
    let classes = catalog::with_house(house);
    let spec = rule::validate_class_for_check(class, &classes, grants)?;
    let winner = rule::evaluate_one_for(version, seat, class, workspace, roster, grants, &classes);
    match winner {
        Some(entry) if entry.effect == GrantEffect::Grant => Ok(entry),
        other => {
            let holders = roster.iter().filter(|candidate| {
                rule::evaluate_one_for(
                    version, candidate, class, workspace, roster, grants, &classes,
                )
                .is_some_and(|entry| entry.effect == GrantEffect::Grant)
            });
            Err(rule::check_refusal(
                version,
                seat,
                class,
                workspace,
                spec,
                other.as_ref(),
                holders,
            ))
        }
    }
}

pub(super) fn validate_class(
    class: &str,
    grants: &[GrantRecord],
    house: &[HouseClass],
) -> Result<(), Error> {
    let classes = catalog::with_house(house);
    rule::validate_class_for_check(class, &classes, grants).map(|_| ())
}

/// Refuse a write to a closed room: a closed room is read-only.
pub(super) fn require_open_tx(tx: &Tx<'_>) -> Result<(), Error> {
    if tx.closure()?.is_some() {
        return Err(closed_room());
    }
    Ok(())
}

/// Refuse a closed room before any other record is read, so a refusal reads nothing else.
pub(super) fn require_open_snapshot(snapshot: &Snapshot) -> Result<(), Error> {
    if snapshot.closure()?.is_some() {
        return Err(closed_room());
    }
    Ok(())
}

fn closed_room() -> Error {
    rule::refused(
        "room_closed",
        "room is closed; open a new room or inspect read-only with `show`/`list`",
    )
}

/// The grants that still authorize: a day grant ends with its room, so a closed room keeps only
/// its withholds, which only narrow authority.
pub(super) fn authorizing(grants: Vec<GrantRecord>, closed: bool) -> Vec<GrantRecord> {
    if !closed {
        return grants;
    }
    grants
        .into_iter()
        .filter(|grant| grant.effect != GrantEffect::Grant)
        .collect()
}

pub(super) fn require_roster_tx(tx: &Tx<'_>) -> Result<Vec<RosterSeat>, Error> {
    let seats = tx.roster().seats()?;
    if seats.is_empty() {
        return Err(no_roster());
    }
    Ok(seats)
}

pub(super) fn require_roster_snapshot(snapshot: &Snapshot) -> Result<Vec<RosterSeat>, Error> {
    let seats = snapshot.roster().seats()?;
    if seats.is_empty() {
        if snapshot.closure()?.is_some() {
            return Err(rule::refused(
                "no_roster",
                "this closed group never had a roster",
            ));
        }
        return Err(no_roster());
    }
    Ok(seats)
}

/// The roster a list reads against. A room that closed without one lists nothing from it, where
/// an open one still needs its roster applied.
pub(super) fn listed_roster_snapshot(snapshot: &Snapshot) -> Result<Vec<RosterSeat>, Error> {
    let seats = snapshot.roster().seats()?;
    if seats.is_empty() && snapshot.closure()?.is_some() {
        return Ok(seats);
    }
    require_roster_snapshot(snapshot)
}

pub(super) fn require_roster_group_tx(tx: &GroupTx<'_>) -> Result<Vec<RosterSeat>, Error> {
    let seats = tx.roster().seats()?;
    if seats.is_empty() {
        return Err(no_group_roster());
    }
    Ok(seats)
}

pub(super) fn require_roster_group_snapshot(
    snapshot: &GroupSnapshot<'_>,
) -> Result<Vec<RosterSeat>, Error> {
    let seats = snapshot.roster().seats()?;
    if seats.is_empty() {
        return Err(no_group_roster());
    }
    Ok(seats)
}

fn no_roster() -> Error {
    rule::refused(
        "no_roster",
        "no roster applied to this room; run `formation roster apply --room <room>` first",
    )
}

fn no_group_roster() -> Error {
    rule::refused(
        "no_roster",
        "no roster applied to this group; apply a group plan first",
    )
}

pub(super) fn find_roster_seat<'a>(
    roster: &'a [RosterSeat],
    name: &str,
) -> Result<&'a RosterSeat, Error> {
    roster.iter().find(|seat| seat.name == name).ok_or_else(|| {
        rule::refused(
            "unknown_seat",
            format!("seat `{name}` is not in the applied roster"),
        )
    })
}

/// Resolve the joined seat or terminal admiral entering a grant change.
///
/// A non-terminal call with no seat is a missing identity, not an admiral, and is refused.
fn require_joined_caller_tx(
    tx: &Tx<'_>,
    caller: &Caller,
    roster: &[RosterSeat],
) -> Result<String, Error> {
    match caller {
        Caller::Admiral => Ok(ADMIRAL.to_owned()),
        Caller::Explicit(name) => {
            if tx.seats().seen(name)?.is_some() {
                Ok(name.clone())
            } else if roster.iter().any(|seat| seat.name == *name) {
                Err(rule::refused(
                    "seat_required",
                    format!(
                        "seat `{name}` has not joined this room; run `formation mail join` first"
                    ),
                ))
            } else {
                Err(rule::refused(
                    "unknown_seat",
                    format!("seat `{name}` is not in the applied roster or joined to this room"),
                ))
            }
        }
        Caller::Session(session) => tx.seats().by_session(session)?.ok_or_else(seat_required),
        Caller::None => Err(seat_required()),
        Caller::Join { .. } => Err(Error::new(
            Kind::Internal,
            "missing_context",
            std::io::Error::other("grant caller context unavailable"),
        )),
    }
}

/// Resolve the active joined seat or terminal general entering a group grant change.
fn require_joined_caller_group_tx(
    tx: &GroupTx<'_>,
    caller: &Caller,
    roster: &[RosterSeat],
) -> Result<String, Error> {
    match caller {
        Caller::Admiral => Ok(GENERAL.to_owned()),
        Caller::Explicit(name) => {
            if name == Rank::Private.as_str()
                || roster
                    .iter()
                    .find(|seat| seat.name == *name)
                    .is_some_and(|seat| seat.role == Rank::Private.as_str())
            {
                return Err(rule::private_no_seat());
            }
            if tx.seats().active_seen(name)?.is_some() {
                Ok(name.clone())
            } else if roster.iter().any(|seat| seat.name == *name) {
                Err(rule::refused(
                    "seat_required",
                    format!(
                        "seat `{name}` is not an active seat in this group; run `formation mail join` first"
                    ),
                ))
            } else {
                Err(rule::refused(
                    "unknown_seat",
                    format!("seat `{name}` is not in the applied roster or joined to this group"),
                ))
            }
        }
        Caller::Session(session) => {
            let Some(bound) = tx.seats().by_session(session)? else {
                return Err(rule::refused(
                    "unauthorized_session",
                    "session is not bound to an active seat in this group",
                ));
            };
            if roster
                .iter()
                .find(|seat| seat.name == bound)
                .is_some_and(|seat| seat.role == Rank::Private.as_str())
            {
                return Err(rule::private_no_seat());
            }
            Ok(bound)
        }
        Caller::None => Err(seat_required()),
        Caller::Join { .. } => Err(Error::new(
            Kind::Internal,
            "missing_context",
            std::io::Error::other("grant caller context unavailable"),
        )),
    }
}

/// Refuse a room-wide change unless the resolved caller holds room authority.
pub(super) fn require_room_authority_tx(
    tx: &Tx<'_>,
    caller: &Caller,
    seat: &str,
    action: &str,
) -> Result<(), Error> {
    let claimant = keeper::Claimant::of(caller, Some(seat));
    keeper::require(tx, claimant, action, keeper::Disclose::Holder)
}

/// Refuse a group-wide change unless the resolved caller holds group authority.
pub(super) fn require_group_authority_tx(
    tx: &GroupTx<'_>,
    caller: &Caller,
    seat: &str,
    action: &str,
) -> Result<(), Error> {
    let claimant = keeper::Claimant::of(caller, Some(seat));
    keeper::require(tx, claimant, action, keeper::Disclose::Holder)
}

fn seat_required() -> Error {
    rule::refused(
        "seat_required",
        "pass --as <seat> or join this room from your session before changing a grant",
    )
}

fn validate_caller_snapshot(
    snapshot: &Snapshot,
    caller: &Caller,
    roster: &[RosterSeat],
) -> Result<(), Error> {
    match caller {
        Caller::Explicit(name) => {
            if roster.iter().any(|seat| seat.name == *name) || snapshot.seats().contains(name)? {
                Ok(())
            } else {
                Err(rule::refused(
                    "unknown_seat",
                    format!("seat `{name}` is not in the applied roster or joined to this room"),
                ))
            }
        }
        Caller::Session(_) | Caller::None | Caller::Admiral => Ok(()),
        Caller::Join { .. } => Err(Error::new(
            Kind::Internal,
            "missing_context",
            std::io::Error::other("grant caller context unavailable"),
        )),
    }
}

fn validate_caller_group_snapshot(
    snapshot: &GroupSnapshot<'_>,
    caller: &Caller,
    roster: &[RosterSeat],
) -> Result<(), Error> {
    match caller {
        Caller::Explicit(name) => {
            if name == Rank::Private.as_str() {
                return Err(rule::private_no_seat());
            }
            if roster.iter().any(|seat| seat.name == *name) || snapshot.seats().contains(name)? {
                Ok(())
            } else {
                Err(rule::refused(
                    "unknown_seat",
                    format!("seat `{name}` is not in the applied roster or joined to this group"),
                ))
            }
        }
        Caller::Session(session) => {
            if snapshot.seats().by_session(session)?.is_some() {
                Ok(())
            } else {
                Err(rule::refused(
                    "unauthorized_session",
                    "session is not bound to an active seat in this group",
                ))
            }
        }
        Caller::None | Caller::Admiral => Ok(()),
        Caller::Join { .. } => Err(Error::new(
            Kind::Internal,
            "missing_context",
            std::io::Error::other("grant caller context unavailable"),
        )),
    }
}

fn snapshot_effective_for(
    version: GroupVersion,
    roster: &[RosterSeat],
    joined: &HashSet<String>,
    grants: &[GrantRecord],
    classes: &[ClassSpec<'_>],
) -> Vec<(String, EffectiveSeat)> {
    roster
        .iter()
        .filter(|seat| joined.contains(&seat.name))
        .map(|seat| {
            (
                seat.name.clone(),
                rule::effective_for_seat_for(version, seat, roster, grants, classes),
            )
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn notify_changed(
    tx: &Tx<'_>,
    version: GroupVersion,
    audience: &Audience<'_>,
    before: &[(String, EffectiveSeat)],
    after_grants: &[GrantRecord],
    change: &Change<'_>,
    notifier: Notifier<'_>,
    now_sec: i64,
) -> Result<Vec<String>, Error> {
    let sender = notifier.seat;
    let mut next_seq = tx.messages().next_receipt()?;
    let mut notified = Vec::new();

    for (seat_name, before_effective) in before {
        if !audience.joined.contains(seat_name) {
            continue;
        }
        let Some(roster_seat) = audience.roster.iter().find(|seat| seat.name == *seat_name) else {
            continue;
        };
        let after_effective = rule::effective_for_seat_for(
            version,
            roster_seat,
            audience.roster,
            after_grants,
            audience.classes,
        );
        if *before_effective == after_effective {
            continue;
        }

        let (body, label) = match change {
            Change::Grant {
                grant,
                action,
                self_entered,
            } => (
                rule::format_change_mail(seat_name, action, grant, *self_entered, &after_effective),
                format!("grant-{}-{action}", grant.id),
            ),
            Change::Load { entries, classes } => (
                rule::format_load_mail(seat_name, *entries, *classes, &after_effective),
                "grants-load".to_owned(),
            ),
        };
        let message_id = runtime::reserve_envelope_id(tx, sender, &mut next_seq, &label)?;

        let receipt = tx
            .messages()
            .insert(sender, seat_name, &message_id, &body, now_sec)?;
        if notifier.terminal {
            tx.messages().mark_terminal(receipt)?;
        }
        notified.push(seat_name.clone());
    }

    Ok(notified)
}

#[allow(clippy::too_many_arguments)]
fn notify_changed_group(
    tx: &GroupTx<'_>,
    version: GroupVersion,
    audience: &Audience<'_>,
    before: &[(String, EffectiveSeat)],
    after_grants: &[GrantRecord],
    change: &Change<'_>,
    notifier: Notifier<'_>,
    now_sec: i64,
) -> Result<Vec<String>, Error> {
    let sender = notifier.seat;
    let mut next_seq = tx.messages().next_receipt()?;
    let mut notified = Vec::new();

    for (seat_name, before_effective) in before {
        if !audience.joined.contains(seat_name) {
            continue;
        }
        let Some(roster_seat) = audience.roster.iter().find(|seat| seat.name == *seat_name) else {
            continue;
        };
        let after_effective = rule::effective_for_seat_for(
            version,
            roster_seat,
            audience.roster,
            after_grants,
            audience.classes,
        );
        if *before_effective == after_effective {
            continue;
        }

        let (body, label) = match change {
            Change::Grant {
                grant,
                action,
                self_entered,
            } => (
                rule::format_change_mail(seat_name, action, grant, *self_entered, &after_effective),
                format!("grant-{}-{action}", grant.id),
            ),
            Change::Load { entries, classes } => (
                rule::format_load_mail(seat_name, *entries, *classes, &after_effective),
                "grants-load".to_owned(),
            ),
        };
        let message_id = runtime::reserve_group_envelope_id(tx, sender, &mut next_seq, &label)?;

        let receipt = tx
            .messages()
            .insert(sender, seat_name, &message_id, &body, now_sec)?;
        if notifier.terminal {
            tx.messages().mark_terminal(receipt)?;
        }
        notified.push(seat_name.clone());
    }

    Ok(notified)
}

fn wake_notified(ctx: &Ctx<'_>, notified: &[String], queue: &dyn Fn(&str) -> bool) {
    for seat in notified {
        super::wake::after_commit(ctx, seat, queue);
    }
}

fn grant_view(record: GrantRecord, self_entered: bool) -> GrantView {
    GrantView {
        id: record.id,
        effect: record.effect,
        to: record.target,
        target_kind: record.target_kind,
        class: record.class,
        workspace: record.workspace,
        limit: record.limit,
        lifetime: record.lifetime,
        source: record.source,
        entered_by: record.entered_by,
        entered_at: rfc3339(record.entered_at),
        self_entered,
        origin: record.origin,
    }
}
