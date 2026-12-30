//! Room-scoped authority grants, withholds, effective lists and checks.

mod authority;
mod binding;
pub mod catalog;
mod guard;
mod house;
mod load;
mod read;
mod rule;
#[cfg(test)]
mod tests;
mod write;

use cw_base::Error;
use formation_store::contract::{AuditInput, GrantOrigin as Origin};

use crate::Env;
use crate::runtime;
use crate::runtime::{App, AuditAction, Ctx, RoomAccess, Target};
use guard::require_joined_caller_group_tx;
use read::{
    RuleQuery, check_grant, check_grant_group, list_grants, list_grants_group, list_rules,
    list_rules_group, show_rule, show_rule_group,
};
use write::{
    Audience, Change, MutationInput, Notifier, notify_changed_group, record_grant_group,
    revoke_grant_group, snapshot_effective_for, wake_notified,
};

pub use authority::{AuthorityGroup, AuthorityLine, AuthorityList, GroupBy, ListQuery};
pub use binding::{
    MAX_SEAT_BYTES, MAX_SEAT_RULES, RuleListWarning, RuleView, SeatRuleGroup, SeatRuleList,
    format_rule_line, format_seat_list,
};
pub use catalog::{CATALOG, ClassSpec, DefaultHolder};
pub use formation_store::contract::{
    GrantEffect, GrantLifetime, GrantOrigin, GrantTargetKind, RuleLifetime, RuleOrigin,
};
pub(super) use guard::{
    GrantRoster, authorizing, find_roster_seat, listed_roster_snapshot, require_group_authority_tx,
    require_roster_group_snapshot, require_roster_group_tx, require_roster_snapshot,
};
pub use house::{CheckedHouse, MAX_RULE_WORKSPACES};
pub use load::Loaded;
pub use read::{Attribution, HistoryEntry};
pub(super) use read::{
    active_rule_count, active_rule_count_group, check_authority, effective_seat,
    effective_seat_group, validate_class,
};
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
        /// Only rules a seat recorded or retired in the operator's name.
        relayed: bool,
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

impl GrantView {
    /// The seat that recorded the entry in the operator's name; none when the operator entered it.
    pub fn relayed_by(&self) -> Option<&str> {
        rule::relayed_by(self.entered_by.as_deref())
    }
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
    /// All entries, including those that no longer confer authority.
    History(Vec<HistoryEntry>),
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
        /// Group the rules belong to.
        group: String,
        /// Matching rules.
        rules: Vec<RuleView>,
        /// Whether this list holds retired rules.
        retired: bool,
    },
    /// Rules resolved for one seat in the applied roster.
    RuleSeatList {
        /// Group the seat belongs to.
        group: String,
        /// The seat's rules.
        list: SeatRuleList,
    },
    /// One rule record retrieved by identifier.
    RuleShown(RuleView),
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
                    Command::Set { .. } | Command::Revoke { .. } | Command::Load { .. } => {
                        Err(runtime::legacy_read_only())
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
                        relayed,
                    } => list_rules(
                        store,
                        &mail.room,
                        &mail.caller,
                        RuleQuery {
                            seat: seat.as_deref(),
                            workspace: workspace.as_deref(),
                            about: about.as_deref(),
                            retired,
                            relayed,
                        },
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
                        relayed,
                    } => list_rules_group(
                        home,
                        group,
                        &home_group.caller,
                        RuleQuery {
                            seat: seat.as_deref(),
                            workspace: workspace.as_deref(),
                            about: about.as_deref(),
                            retired,
                            relayed,
                        },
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
            | Outcome::History(_)
            | Outcome::SeatList(_)
            | Outcome::AuthorityList(_)
            | Outcome::Checked { .. }
            | Outcome::RuleRoomList { .. }
            | Outcome::RuleSeatList { .. }
            | Outcome::RuleShown(_) => None,
        }
    }
}

/// Run a grant operation and hand its typed outcome to the CLI surface.
pub fn exec<R>(env: &Env, cmd: Command<'_>, finish: impl FnOnce(Result<Outcome, Error>) -> R) -> R {
    runtime::exec::<GrantApp<'_>, R>(env, cmd, finish)
}
