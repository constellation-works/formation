//! Owns the process environment captured once and composed per invocation and may import
//! formation-store, cw-base, thiserror, serde and serde_json.
//!
//! This is the one core module that reads the process environment (STD-02 R3);
//! `clippy.toml` refuses every other read.
#![expect(
    clippy::disallowed_methods,
    reason = "the core's one read of the process environment, at its composition root"
)]

use cw_base::{Error, Kind};
use formation_store::contract::{ADMIRAL, GENERAL, GroupLifecycle, StoreFormat};
use formation_store::{
    GroupId, HomeStore, InvalidGroupId, InvalidSessionId, SessionId, Store, scaffold,
};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// Overrides the base Formation directory (default: `~/.formation`).
const ENV_FORMATION_HOME: &str = "FORMATION_HOME";

/// Default group name or path (overridden by `--group` or `--room`).
const ENV_FORMATION_GROUP: &str = "FORMATION_GROUP";

/// Legacy default room name or path (overridden by `--group` or `--room`).
const ENV_FORMATION_ROOM: &str = "FORMATION_ROOM";

/// Claude Code session identifier.
///
/// Takes precedence over `CODEX_THREAD_ID` and `ANTIGRAVITY_CONVERSATION_ID`.
const ENV_CLAUDE_SESSION: &str = "CLAUDE_CODE_SESSION_ID";

/// Codex thread identifier, used when `CLAUDE_CODE_SESSION_ID` is unset.
const ENV_CODEX_SESSION: &str = "CODEX_THREAD_ID";

/// Antigravity conversation identifier, used when the Claude and Codex ids are unset.
const ENV_ANTIGRAVITY_SESSION: &str = "ANTIGRAVITY_CONVERSATION_ID";

/// User home directory used for `~/.formation` and `~` room paths.
const ENV_HOME: &str = "HOME";

/// Claude Code's configuration directory (default: `~/.claude`), used by `formation init`.
const ENV_CLAUDE_CONFIG_DIR: &str = "CLAUDE_CONFIG_DIR";

/// Codex's home directory (default: `~/.codex`), used by `formation init`.
const ENV_CODEX_HOME: &str = "CODEX_HOME";

/// The search path `formation update` resolves `curl` and `openssl` on.
const ENV_PATH: &str = "PATH";

/// The file name of the operator's duty catalog in the Formation home.
pub(crate) const DUTY_FILE: &str = "duty.toml";

/// Host inputs for one invocation.
#[derive(Clone, Default)]
pub struct Env {
    home: Option<OsString>,
    user_home: Option<PathBuf>,
    explicit_group: Option<OsString>,
    env_group: Option<OsString>,
    env_room: Option<OsString>,
    seat: Option<String>,
    claude_session: Option<OsString>,
    codex_session: Option<OsString>,
    antigravity_session: Option<OsString>,
    claude_config_dir: Option<PathBuf>,
    codex_home: Option<PathBuf>,
    search_path: Option<OsString>,
    pub(crate) redactions: Vec<String>,
    terminal: bool,
    cli_v2: bool,
    pub(crate) actor: Option<String>,
    pub(crate) cwd: Option<PathBuf>,
}

impl Env {
    /// Capture Formation's process inputs.
    pub fn from_process() -> Self {
        let mut redactions: Vec<_> = std::env::vars_os()
            .filter_map(|(name, value)| {
                let name = name.to_str()?.to_ascii_uppercase();
                let sensitive = name.split('_').any(|part| {
                    matches!(
                        part,
                        "TOKEN" | "SECRET" | "PASSWORD" | "PASSWD" | "CREDENTIAL" | "KEY"
                    )
                });
                let value = value.to_str()?;
                (sensitive && value.len() >= 8 && value.chars().any(|ch| !ch.is_alphabetic()))
                    .then(|| value.to_owned())
            })
            .collect();
        redactions.sort_by_key(|value| std::cmp::Reverse(value.len()));
        redactions.dedup();
        Self {
            home: std::env::var_os(ENV_FORMATION_HOME),
            user_home: std::env::var_os(ENV_HOME).map(PathBuf::from),
            explicit_group: None,
            env_group: std::env::var_os(ENV_FORMATION_GROUP),
            env_room: std::env::var_os(ENV_FORMATION_ROOM),
            seat: None,
            claude_session: std::env::var_os(ENV_CLAUDE_SESSION),
            codex_session: std::env::var_os(ENV_CODEX_SESSION),
            antigravity_session: std::env::var_os(ENV_ANTIGRAVITY_SESSION),
            claude_config_dir: std::env::var_os(ENV_CLAUDE_CONFIG_DIR)
                .filter(|value| !value.is_empty())
                .map(PathBuf::from),
            codex_home: std::env::var_os(ENV_CODEX_HOME)
                .filter(|value| !value.is_empty())
                .map(PathBuf::from),
            search_path: std::env::var_os(ENV_PATH),
            redactions,
            terminal: false,
            cli_v2: false,
            actor: std::env::var("USER")
                .or_else(|_| std::env::var("USERNAME"))
                .ok(),
            cwd: std::env::current_dir().ok(),
        }
    }

    /// Record whether the call is attached to a terminal, as the CLI's output module probes it.
    ///
    /// Mail, request and grant treat a terminal call with no agent session and no `--as` as the
    /// admiral's.
    #[must_use]
    pub fn with_terminal(mut self, attached: bool) -> Self {
        self.terminal = attached;
        self
    }

    /// Record whether the caller selected CLI contract version 2.
    #[must_use]
    pub fn with_cli_v2(mut self, enabled: bool) -> Self {
        self.cli_v2 = enabled;
        self
    }

    /// Apply explicit command-line group/room and seat options over the captured environment.
    pub fn with_mail_options(mut self, room: Option<String>, seat: Option<String>) -> Self {
        if let Some(room) = room {
            self.explicit_group = Some(room.into());
        }
        if let Some(seat) = seat {
            self.seat = Some(seat);
        }
        self
    }

    /// Whether both `FORMATION_GROUP` and `FORMATION_ROOM` are set with no explicit CLI selector.
    pub fn has_conflicting_group_env(&self) -> bool {
        self.explicit_group.is_none() && self.env_group.is_some() && self.env_room.is_some()
    }

    /// Whether target selection falls back to the legacy `FORMATION_ROOM` variable.
    pub fn uses_legacy_room_env(&self) -> bool {
        self.explicit_group.is_none() && self.env_group.is_none() && self.env_room.is_some()
    }

    /// Whether the caller passed an explicit `--group`, `--room` or positional target.
    pub(crate) fn has_explicit_target(&self) -> bool {
        self.explicit_group.is_some()
    }

    /// Whether a group selector was supplied on the command line or in the environment.
    pub(crate) fn has_configured_target(&self) -> bool {
        self.has_explicit_target() || self.env_group.is_some() || self.env_room.is_some()
    }

    /// Whether the caller selected CLI contract version 2.
    pub(crate) fn is_cli_v2(&self) -> bool {
        self.cli_v2
    }

    /// Whether stdin, stdout or stderr is attached to a terminal.
    pub(crate) fn is_terminal(&self) -> bool {
        self.terminal
    }

    /// Resolve an unnamed join from the caller's open Scribe group.
    ///
    /// # Errors
    /// Refuses when the session or a unique Scribe seat cannot be resolved.
    pub fn scribe_join(
        mut self,
        explicit_room: bool,
        run: impl FnOnce() -> Result<Vec<u8>, String>,
    ) -> Result<(Self, String), Error> {
        let session = resolve_session(&self)?.ok_or(ComposeError::SeatRequired)?;
        let (group, seat) = lookup_scribe_seat(session.as_str(), run)?;
        if !explicit_room {
            self.explicit_group = Some(group.into());
        }
        Ok((self, seat))
    }
}

pub(crate) enum Caller {
    /// The operator: a terminal call with no agent session and no seat named.
    Admiral,
    Join {
        session: Option<SessionId>,
        sessions_dir: Option<PathBuf>,
        room_record: String,
    },
    Explicit(String),
    Session(SessionId),
    None,
}

pub(crate) struct MailContext {
    pub(crate) room: String,
    pub(crate) store: Store,
    pub(crate) caller: Caller,
}

pub(crate) struct HomeJoinContext {
    pub(crate) group: GroupId,
    pub(crate) home: HomeStore,
    pub(crate) session: Option<SessionId>,
}

pub(crate) struct HomeGroupContext {
    pub(crate) group: GroupId,
    pub(crate) home: HomeStore,
    pub(crate) caller: Caller,
    pub(crate) explicit_target: bool,
}

pub(crate) enum TargetContext {
    Legacy(MailContext),
    Home(HomeGroupContext),
}

#[cfg(test)]
impl TargetContext {
    pub(crate) fn target_name(&self) -> &str {
        match self {
            Self::Legacy(mail) => &mail.room,
            Self::Home(group) => group.group.as_str(),
        }
    }
}

pub(crate) struct HomeHookContext {
    pub(crate) home: HomeStore,
    pub(crate) group: GroupId,
    pub(crate) seat: String,
    pub(crate) generation: u64,
    pub(crate) session: SessionId,
}

pub(crate) enum JoinContext {
    Legacy(MailContext),
    Home(HomeJoinContext),
}

pub(crate) enum HookContext {
    Legacy(MailContext),
    Home(HomeHookContext),
}

struct ResolvedRoom {
    path: PathBuf,
    record: String,
    is_named: bool,
}

enum LegacyPointerState {
    Absent,
    Verified(MailContext),
    Stale,
    Unverifiable(Error),
}

#[derive(Clone, Copy)]
enum TargetPolicy {
    /// Only an explicit selector or environment names the target.
    ExplicitOnly,
    /// A selector, the environment, a joined session or the sole active room names it; with no
    /// active room to default to, the refusal says how to name one.
    Joining,
}

enum ResolvedTargetStore {
    Legacy(ResolvedRoom),
    Home {
        home: HomeStore,
        group: GroupId,
        explicit_target: bool,
    },
}

/// The directories `formation init` writes under.
pub(crate) struct InitRoots {
    /// The Formation home (`$FORMATION_HOME` or `~/.formation`).
    pub(crate) formation: PathBuf,
    /// Claude Code's configuration directory (`$CLAUDE_CONFIG_DIR` or `~/.claude`).
    pub(crate) claude: PathBuf,
    /// Codex's home (`$CODEX_HOME` or `~/.codex`).
    pub(crate) codex: PathBuf,
    /// The shared agent skills directory Codex reads (`~/.agents/skills`).
    pub(crate) agents_skills: PathBuf,
    /// Antigravity's configuration directory (`~/.gemini`).
    pub(crate) gemini: PathBuf,
}

pub(crate) enum ReadTarget {
    Named(String),
    Path(PathBuf),
    SoleActive,
}

/// How one command family words its home-group target refusals.
pub(crate) struct HomeGroupWording {
    /// The plural command-family phrase, such as `v2 unit commands`.
    pub(crate) commands: &'static str,
    /// What the caller should know when the target is a legacy room.
    pub(crate) legacy_guidance: &'static str,
}

pub(crate) struct DiscoveredRoom {
    pub(crate) name: String,
    pub(crate) store: Result<Store, Error>,
}

#[derive(Debug, thiserror::Error)]
enum ComposeError {
    #[error("room required: pass --room or set FORMATION_ROOM")]
    RoomRequired,
    #[error("group required: pass --group or set FORMATION_GROUP")]
    GroupRequired,
    #[error("room required: {0}")]
    ActiveRoomRequired(String),
    #[error("group required: {0}")]
    ActiveGroupRequired(String),
    #[error("{0} require a group ID in formation.sqlite3, not a directory path")]
    HomeGroupPath(&'static str),
    #[error(transparent)]
    HomeGroupId(#[from] InvalidGroupId),
    #[error("`{group}` is a legacy room; {guidance}")]
    LegacyWriter {
        group: GroupId,
        guidance: &'static str,
    },
    #[error("group `{0}` not found")]
    GroupNotFound(GroupId),
    #[error("FORMATION_GROUP cannot be used with FORMATION_ROOM; set one or pass --group")]
    ConflictingGroupEnv,
    #[error("seat required: pass --as <seat> or join this room from your session")]
    SeatRequired,
    #[error("no scribe seat found; join the scribe group first or pass the seat")]
    NoScribeSeat,
    #[error("multiple scribe seats found: {0}")]
    AmbiguousScribeSeat(String),
    #[error("scribe unavailable: {0}; use formation mail join <seat> --room <room>")]
    ScribeUnavailable(String),
    #[error("invalid room name (use 1-96 letters, digits, hyphens or underscores, or a path)")]
    InvalidRoom,
    #[error("invalid group id (use 1-96 ASCII letters, digits, hyphens or underscores)")]
    InvalidGroup,
    #[error(
        "group `{0}` already exists as a legacy room; reserve distinct names during coexistence"
    )]
    LegacyRoomCollision(String),
    #[error("room `{0}` is already reserved by a versioned group in formation.sqlite3")]
    HomeGroupCollision(String),
    #[error("conflicting session route: {0}")]
    SessionRouteConflict(String),
    #[error(
        "group `{0}` does not exist and `mail join` does not create one; check the ID with \
         `formation --cli-version 2 group list`, or open the group with \
         `formation --cli-version 2 group add`"
    )]
    JoinGroupNotFound(String),
    #[error(
        "ambiguous session route: session is bound in both formation.sqlite3 and a legacy room"
    )]
    AmbiguousSessionRoute,
    #[error("unsupported tilde path; use ~/ or an explicit path")]
    UnsupportedTilde,
    #[error("cannot determine home directory; set FORMATION_HOME or HOME")]
    MissingHome,
    #[error("invalid FORMATION_HOME directory")]
    InvalidHome,
    #[error("invalid identifier (use 1-96 letters, digits, hyphens or underscores)")]
    InvalidSeat,
    #[error("--as does not match the seat name passed to join")]
    ConflictingSeat,
    #[error("`{0}` is the operator's reserved seat; pass this session's own seat")]
    ReservedSeat(String),
    #[error("private subagents hold no Formation seat, mailbox, grant or independent assignment")]
    PrivateNoSeat,
    #[error("unauthorized session: {0}")]
    UnauthorizedSession(String),
    #[error(transparent)]
    InvalidSession(#[from] InvalidSessionId),
    #[error("cannot resolve working directory: {0}")]
    CurrentDir(#[from] std::io::Error),
}

impl From<ComposeError> for Error {
    fn from(error: ComposeError) -> Self {
        let (kind, code) = match &error {
            ComposeError::NoScribeSeat => (Kind::Refused, "no_scribe_seat"),
            ComposeError::AmbiguousScribeSeat(_) => (Kind::Refused, "ambiguous_scribe_seat"),
            ComposeError::ScribeUnavailable(_) => (Kind::Refused, "scribe_unavailable"),
            ComposeError::RoomRequired
            | ComposeError::GroupRequired
            | ComposeError::ActiveRoomRequired(_)
            | ComposeError::ActiveGroupRequired(_) => (Kind::Refused, "room_required"),
            ComposeError::ConflictingGroupEnv => (Kind::Refused, "group_selector_conflict"),
            ComposeError::SeatRequired => (Kind::Refused, "seat_required"),
            ComposeError::InvalidRoom | ComposeError::UnsupportedTilde => {
                (Kind::Refused, "invalid_room")
            }
            ComposeError::InvalidGroup => (Kind::Refused, "invalid_group_id"),
            ComposeError::HomeGroupPath(_) | ComposeError::HomeGroupId(_) => {
                (Kind::Usage, "invalid_group_id")
            }
            ComposeError::LegacyWriter { .. } => (Kind::Refused, "legacy_writer"),
            ComposeError::GroupNotFound(_) => (Kind::NotFound, "group_not_found"),
            ComposeError::LegacyRoomCollision(_) => {
                (Kind::Refused, "legacy_room_conversion_refused")
            }
            ComposeError::HomeGroupCollision(_) => (Kind::Refused, "group_identity_conflict"),
            ComposeError::SessionRouteConflict(_) => (Kind::Refused, "session_route_conflict"),
            ComposeError::JoinGroupNotFound(_) => (Kind::NotFound, "group_not_found"),
            ComposeError::AmbiguousSessionRoute => (Kind::Refused, "ambiguous_session_route"),
            ComposeError::MissingHome | ComposeError::InvalidHome => (Kind::Config, "mail_home"),
            ComposeError::InvalidSeat => (Kind::Refused, "invalid_identifier"),
            ComposeError::ConflictingSeat => (Kind::Refused, "conflicting_seat"),
            ComposeError::ReservedSeat(_) => (Kind::Refused, "reserved_seat"),
            ComposeError::PrivateNoSeat => (Kind::Refused, "private_no_seat"),
            ComposeError::UnauthorizedSession(_) => (Kind::Refused, "unauthorized_session"),
            ComposeError::InvalidSession(_) => (Kind::Refused, "invalid_session_id"),
            ComposeError::CurrentDir(_) => (Kind::Io, "mail_room"),
        };
        Self::new(kind, code, error)
    }
}

/// Resolve `program` to the first executable file of that name on `PATH`.
pub(crate) fn find_program(env: &Env, program: &str) -> Option<PathBuf> {
    std::env::split_paths(env.search_path.as_ref()?)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(program))
        .find(|path| formation_store::scaffold::is_executable(path))
}

/// Resolve the directories `formation init` writes under.
pub(crate) fn init_roots(env: &Env) -> Result<InitRoots, Error> {
    let home = user_home(env)?;
    Ok(InitRoots {
        formation: formation_home(env)?,
        claude: env
            .claude_config_dir
            .clone()
            .unwrap_or_else(|| home.join(".claude")),
        codex: env
            .codex_home
            .clone()
            .unwrap_or_else(|| home.join(".codex")),
        agents_skills: home.join(".agents").join("skills"),
        gemini: home.join(".gemini"),
    })
}

/// The operator's duty catalog in the Formation home.
pub(crate) fn duty_file(env: &Env) -> Result<PathBuf, Error> {
    Ok(formation_home(env)?.join(DUTY_FILE))
}

pub(crate) fn compose_join(env: &Env, seat: &str) -> Result<JoinContext, Error> {
    if env.cli_v2 {
        return compose_join_home(env, seat);
    }

    let session = resolve_session(env)?;
    if let Some(as_seat) = named_seat(env, session.as_ref())?
        && as_seat != seat
    {
        return Err(ComposeError::ConflictingSeat.into());
    }

    let room = resolve_target(env, session.as_ref(), TargetPolicy::Joining)?;
    let home = formation_home(env)?;
    if let Some(home_store) = open_existing_home(&home, env.cli_v2)? {
        let snapshot = home_store.read()?;
        if let Some(name) = named_room_slot(&room, &home)
            && let Ok(group_id) = GroupId::try_new(&name)
        {
            if snapshot.import_manifest_for_room(&name)?.is_some() {
                return Err(ComposeError::HomeGroupCollision(name).into());
            }
            if matches!(Store::open(&room.path), Err(ref err) if err.kind() == Kind::NotFound)
                && snapshot.groups().get(&group_id)?.is_some()
            {
                return Err(ComposeError::HomeGroupCollision(name).into());
            }
        }
        if let Some(session_id) = session.as_ref()
            && let Some(bound) = snapshot.session_route(session_id)?
        {
            return Err(ComposeError::SessionRouteConflict(format!(
                "session is already bound to group `{}` in formation.sqlite3",
                bound.group_id
            ))
            .into());
        }
    }

    let sessions_dir = session.as_ref().map(|_| home.join("sessions"));
    let store = Store::create(&room.path)?;
    Ok(JoinContext::Legacy(MailContext {
        room: room.record.clone(),
        store,
        caller: Caller::Join {
            session,
            sessions_dir,
            room_record: room.record,
        },
    }))
}

fn named_room_slot(room: &ResolvedRoom, home: &Path) -> Option<String> {
    if room.is_named {
        return Some(room.record.clone());
    }
    let parent = room.path.parent()?;
    let rooms = home.join("rooms");
    // Resolve the home parent as well, since a recovered home need not have a rooms/ tree.
    let same = parent == rooms
        || (parent.file_name().is_some_and(|name| name == "rooms")
            && parent
                .parent()
                .and_then(|path| scaffold::canonical(path).ok())
                .zip(scaffold::canonical(home).ok())
                .is_some_and(|(left, right)| left == right))
        || scaffold::canonical(parent)
            .ok()
            .zip(scaffold::canonical(&rooms).ok())
            .is_some_and(|(left, right)| left == right);
    if !same {
        return None;
    }
    room.path.file_name()?.to_str().map(str::to_owned)
}

fn compose_join_home(env: &Env, seat: &str) -> Result<JoinContext, Error> {
    let session = resolve_session(env)?;
    if let Some(as_seat) = named_home_seat(env, session.as_ref())?
        && as_seat != seat
    {
        return Err(ComposeError::ConflictingSeat.into());
    }

    let home = formation_home(env)?;
    let group = resolve_home_join_target(env, &home, session.as_ref())?;

    let existing_in_home = match open_existing_home(&home, true)? {
        Some(store) => store.read()?.groups().get(&group)?.is_some(),
        None => false,
    };
    if !existing_in_home {
        let legacy_path = home.join("rooms").join(group.as_str());
        match Store::open(&legacy_path) {
            Ok(_) => {
                return Err(ComposeError::LegacyRoomCollision(group.as_str().to_owned()).into());
            }
            Err(error) if error.kind() == Kind::NotFound => {
                return Err(ComposeError::JoinGroupNotFound(group.as_str().to_owned()).into());
            }
            Err(error) => return Err(error),
        }
    }

    if let Some(session_id) = session.as_ref() {
        match inspect_legacy_pointer(env, &home, session_id) {
            LegacyPointerState::Absent | LegacyPointerState::Stale => {}
            LegacyPointerState::Verified(mail) => {
                return Err(ComposeError::SessionRouteConflict(format!(
                    "session is already bound to legacy room `{}`",
                    mail.room
                ))
                .into());
            }
            LegacyPointerState::Unverifiable(error) => return Err(error),
        }
    }

    let home_store = HomeStore::create(&home)?;
    Ok(JoinContext::Home(HomeJoinContext {
        group,
        home: home_store,
        session,
    }))
}

fn resolve_home_join_target(
    env: &Env,
    home: &Path,
    session: Option<&SessionId>,
) -> Result<GroupId, Error> {
    if let Some(raw) = env.explicit_group.as_ref() {
        let text = raw
            .to_str()
            .ok_or_else(|| Error::from(ComposeError::InvalidGroup))?;
        return parse_group_id(text);
    }

    if env.env_group.is_some() && env.env_room.is_some() {
        return Err(ComposeError::ConflictingGroupEnv.into());
    }

    if let Some(raw) = env.env_group.as_ref().or(env.env_room.as_ref()) {
        let text = raw
            .to_str()
            .ok_or_else(|| Error::from(ComposeError::InvalidGroup))?;
        return parse_group_id(text);
    }

    if let Some(session_id) = session {
        let home_route = match open_existing_home(home, true)? {
            Some(store) => store.read()?.session_route(session_id)?,
            None => None,
        };
        let legacy = inspect_legacy_pointer(env, home, session_id);
        return match (home_route, legacy) {
            (Some(bound), LegacyPointerState::Absent | LegacyPointerState::Stale) => {
                Ok(bound.group_id)
            }
            (Some(_), LegacyPointerState::Verified(_)) => {
                Err(ComposeError::AmbiguousSessionRoute.into())
            }
            (Some(_), LegacyPointerState::Unverifiable(error)) => Err(error),
            (None, LegacyPointerState::Verified(mail)) => Err(ComposeError::SessionRouteConflict(
                format!("session is already bound to legacy room `{}`", mail.room),
            )
            .into()),
            (None, LegacyPointerState::Unverifiable(error)) => Err(error),
            (None, LegacyPointerState::Absent | LegacyPointerState::Stale) => {
                Err(ComposeError::GroupRequired.into())
            }
        };
    }

    if env.terminal
        && env
            .seat
            .as_deref()
            .is_none_or(|seat| matches!(seat, ADMIRAL | GENERAL))
    {
        return resolve_sole_active_home_group(env, home);
    }

    Err(ComposeError::GroupRequired.into())
}

fn parse_group_id(raw: &str) -> Result<GroupId, Error> {
    if raw.is_empty()
        || raw.starts_with('.')
        || raw.starts_with('~')
        || raw.chars().any(std::path::is_separator)
    {
        return Err(ComposeError::InvalidGroup.into());
    }
    GroupId::try_new(raw).map_err(|_| ComposeError::InvalidGroup.into())
}

fn resolve_sole_active_home_group(env: &Env, home: &Path) -> Result<GroupId, Error> {
    let mut active_home = Vec::new();
    if let Some(store) = open_existing_home(home, true)? {
        for record in store.read()?.groups().list()? {
            if !matches!(record.lifecycle, GroupLifecycle::Closed(_)) {
                active_home.push(record.id);
            }
        }
    }
    let mut active_legacy = Vec::new();
    let mut unreadable = Vec::new();
    for candidate in discover_rooms(env)? {
        let name = candidate.name;
        match candidate
            .store
            .and_then(|store| store.read_strict())
            .and_then(|snapshot| snapshot.closure())
        {
            Ok(None) => active_legacy.push(name),
            Ok(Some(_)) => {}
            Err(_) => unreadable.push(name),
        }
    }
    active_home.sort_by(|left, right| left.as_str().cmp(right.as_str()));
    active_legacy.sort_unstable();
    unreadable.sort_unstable();

    if active_home.len() == 1 && active_legacy.is_empty() && unreadable.is_empty() {
        return Ok(active_home.remove(0));
    }
    if active_home.is_empty() && active_legacy.len() == 1 && unreadable.is_empty() {
        return Err(ComposeError::LegacyRoomCollision(active_legacy.remove(0)).into());
    }

    let mut active_names: Vec<String> = active_home
        .iter()
        .map(|id| id.as_str().to_owned())
        .chain(active_legacy)
        .collect();
    active_names.sort_unstable();
    active_names.dedup();
    let message = match (
        active_names.is_empty(),
        active_names.len(),
        unreadable.is_empty(),
    ) {
        (true, _, true) => {
            "no group is active; open one with `formation --cli-version 2 group add`".to_owned()
        }
        (true, _, false) => format!(
            "cannot determine active groups; unreadable groups: {}",
            unreadable.join(", ")
        ),
        (false, 1, false) => format!(
            "cannot confirm there is exactly one active group; active group: {}; unreadable groups: {}",
            active_names[0],
            unreadable.join(", ")
        ),
        (false, _, _) => {
            let mut message = format!(
                "multiple groups are active: {}; pass --group <group-id>",
                active_names.join(", ")
            );
            if !unreadable.is_empty() {
                message.push_str(&format!("; unreadable groups: {}", unreadable.join(", ")));
            }
            message
        }
    };
    Err(ComposeError::ActiveGroupRequired(message).into())
}

pub(crate) fn compose_room(env: &Env) -> Result<MailContext, Error> {
    let room = resolve_target(env, None, TargetPolicy::ExplicitOnly)?;
    let store = Store::open(&room.path)?;
    Ok(MailContext {
        room: room.record,
        store,
        caller: Caller::Explicit(String::new()),
    })
}

pub(crate) fn open_existing_home_store(env: &Env) -> Result<Option<HomeStore>, Error> {
    let home = formation_home(env)?;
    open_existing_home(&home, env.cli_v2)
}

/// Open the Formation home store, creating the private home and its database when absent.
pub(crate) fn create_home_store(env: &Env) -> Result<HomeStore, Error> {
    HomeStore::create(&formation_home(env)?)
}

/// Whether `<home>/rooms/<name>` holds a legacy room or interim singleton group.
pub(crate) fn legacy_room_exists(env: &Env, name: &str) -> Result<bool, Error> {
    Ok(legacy_room(env, name)?.is_some())
}

/// The store at `<home>/rooms/<name>`, a legacy room or interim singleton group, if there is one.
pub(crate) fn legacy_room(env: &Env, name: &str) -> Result<Option<Store>, Error> {
    match Store::open(&formation_home(env)?.join("rooms").join(name)) {
        Ok(store) => Ok(Some(store)),
        Err(error) if error.kind() == Kind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// Check the closure of a named compatibility room without opening it for writes.
pub(crate) fn legacy_room_closed(env: &Env, id: &GroupId) -> Result<Option<bool>, Error> {
    let path = formation_home(env)?.join("rooms").join(id.as_str());
    let store = match Store::open(&path) {
        Ok(store) => store,
        Err(error) if error.kind() == Kind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let format = store.read_compat()?.group().store_format()?;
    Ok(Some(match format {
        StoreFormat::LegacyRoom { closed, .. } => closed.is_some(),
        StoreFormat::VersionedGroup(record) => {
            matches!(record.lifecycle, GroupLifecycle::Closed(_))
        }
    }))
}

pub(crate) fn resolve_read_target(env: &Env) -> Result<ReadTarget, Error> {
    let session = resolve_session(env)?;
    if let Some(raw) = env.explicit_group.as_ref() {
        let text = raw
            .to_str()
            .ok_or_else(|| Error::from(missing_invalid_target(env)))?;
        return parse_read_spec(env, text);
    }

    if env.env_group.is_some() && env.env_room.is_some() {
        return Err(ComposeError::ConflictingGroupEnv.into());
    }

    if let Some(raw) = env.env_group.as_ref().or(env.env_room.as_ref()) {
        let text = raw
            .to_str()
            .ok_or_else(|| Error::from(missing_invalid_target(env)))?;
        return parse_read_spec(env, text);
    }

    if let Some(session_id) = session.as_ref() {
        let home = formation_home(env)?;
        let home_route = match open_existing_home(&home, env.cli_v2)? {
            Some(store) => store.read_compat()?.session_route(session_id)?,
            None => None,
        };
        let legacy = inspect_legacy_pointer(env, &home, session_id);
        return match (home_route, legacy) {
            (Some(bound), LegacyPointerState::Absent | LegacyPointerState::Stale) => {
                Ok(ReadTarget::Named(bound.group_id.as_str().to_owned()))
            }
            (Some(_), LegacyPointerState::Verified(_)) => {
                Err(ComposeError::AmbiguousSessionRoute.into())
            }
            (Some(_), LegacyPointerState::Unverifiable(error)) => Err(error),
            (None, LegacyPointerState::Verified(mail)) => {
                let target = mail.room;
                if target.starts_with('.')
                    || target.starts_with('~')
                    || target.chars().any(std::path::is_separator)
                {
                    Ok(ReadTarget::Path(expand_path(env, &target)?))
                } else {
                    Ok(ReadTarget::Named(target))
                }
            }
            (None, LegacyPointerState::Unverifiable(error)) => Err(error),
            (None, LegacyPointerState::Absent | LegacyPointerState::Stale) => {
                Err(missing_target_error(env))
            }
        };
    }

    if env.terminal && env.seat.as_deref().is_none_or(|seat| seat == ADMIRAL) {
        return Ok(ReadTarget::SoleActive);
    }

    Err(missing_target_error(env))
}

fn missing_invalid_target(env: &Env) -> ComposeError {
    if env.cli_v2 {
        ComposeError::InvalidGroup
    } else {
        ComposeError::InvalidRoom
    }
}

fn parse_read_spec(env: &Env, raw: &str) -> Result<ReadTarget, Error> {
    if raw.is_empty() {
        return Err(missing_invalid_target(env).into());
    }
    let is_path =
        raw.starts_with('.') || raw.starts_with('~') || raw.chars().any(std::path::is_separator);
    if is_path {
        return Ok(ReadTarget::Path(expand_path(env, raw)?));
    }
    validate_identifier(raw, missing_invalid_target(env))?;
    Ok(ReadTarget::Named(raw.to_owned()))
}

/// Resolve the read target to a group that `formation.sqlite3` holds.
///
/// With no target named from a terminal, the sole group that is not closed is it.
pub(crate) fn resolve_home_group(
    env: &Env,
    wording: &HomeGroupWording,
) -> Result<(HomeStore, GroupId), Error> {
    match resolve_read_target(env)? {
        ReadTarget::Path(_) => Err(ComposeError::HomeGroupPath(wording.commands).into()),
        ReadTarget::Named(name) => {
            let id = GroupId::try_new(name).map_err(ComposeError::from)?;
            if let Some(store) = open_existing_home_store(env)?
                && store.read_compat()?.groups().get(&id)?.is_some()
            {
                return Ok((store, id));
            }
            if legacy_room_exists(env, id.as_str())? {
                return Err(ComposeError::LegacyWriter {
                    group: id,
                    guidance: wording.legacy_guidance,
                }
                .into());
            }
            Err(ComposeError::GroupNotFound(id).into())
        }
        ReadTarget::SoleActive => {
            let none_active = || ComposeError::ActiveGroupRequired("no group is active".to_owned());
            let Some(store) = open_existing_home_store(env)? else {
                return Err(none_active().into());
            };
            let records = store.read_compat()?.groups().list()?;
            let mut active: Vec<GroupId> = records
                .into_iter()
                .filter(|record| !matches!(record.lifecycle, GroupLifecycle::Closed(_)))
                .map(|record| record.id)
                .collect();
            active.sort_unstable_by(|left, right| left.as_str().cmp(right.as_str()));
            match active.len() {
                0 => Err(none_active().into()),
                1 => Ok((store, active.remove(0))),
                _ => {
                    let names: Vec<&str> = active.iter().map(GroupId::as_str).collect();
                    Err(ComposeError::ActiveGroupRequired(format!(
                        "multiple groups are active: {}; pass --group <id>",
                        names.join(", ")
                    ))
                    .into())
                }
            }
        }
    }
}

/// Open a named group in `formation.sqlite3` if present, without falling back on database errors.
pub(crate) fn compose_named_home_group(
    env: &Env,
    raw: &str,
) -> Result<Option<(HomeStore, GroupId)>, Error> {
    if raw.is_empty()
        || raw.starts_with('.')
        || raw.starts_with('~')
        || raw.chars().any(std::path::is_separator)
    {
        return Ok(None);
    }
    let Ok(group_id) = GroupId::try_new(raw) else {
        return Ok(None);
    };
    let home = formation_home(env)?;
    let Some(home_store) = open_existing_home(&home, env.cli_v2)? else {
        return Ok(None);
    };
    if home_store.read()?.groups().get(&group_id)?.is_some() {
        return Ok(Some((home_store, group_id)));
    }
    Ok(None)
}

pub(crate) fn discover_rooms(env: &Env) -> Result<Vec<DiscoveredRoom>, Error> {
    let home = formation_home(env)?.join("rooms");
    Store::room_names(&home)?
        .into_iter()
        .map(|name| {
            let path = home.join(&name);
            let name = if validate_identifier(&name, ComposeError::InvalidRoom).is_ok() {
                name
            } else {
                absolute_record(&path)?
            };
            Ok(DiscoveredRoom {
                name,
                store: Store::open(&path),
            })
        })
        .collect()
}

pub(crate) fn compose_optional_seat(env: &Env) -> Result<TargetContext, Error> {
    compose_target(env, false, false)
}

pub(crate) fn compose_optional_member(env: &Env) -> Result<TargetContext, Error> {
    compose_target(env, false, true)
}

/// Compose a call on an existing room or versioned home group by a seat that must be known.
///
/// With `admiral`, a call with no agent session and no seat named, from a terminal, is the
/// operator (`admiral` in legacy rooms, `general` in versioned groups).
pub(crate) fn compose_existing(env: &Env, admiral: bool) -> Result<TargetContext, Error> {
    compose_target(env, true, admiral)
}

fn compose_target(
    env: &Env,
    require_caller: bool,
    allow_operator: bool,
) -> Result<TargetContext, Error> {
    let session = resolve_session(env)?;
    let target = resolve_target_store(env, session.as_ref())?;
    match target {
        ResolvedTargetStore::Home {
            home,
            group,
            explicit_target,
        } => {
            let caller =
                compose_home_caller(env, &home, &group, session, require_caller, allow_operator)?;
            Ok(TargetContext::Home(HomeGroupContext {
                group,
                home,
                caller,
                explicit_target,
            }))
        }
        ResolvedTargetStore::Legacy(room) => {
            let store = Store::open(&room.path)?;
            let caller = if let Some(seat) = named_seat(env, session.as_ref())? {
                validate_identifier(seat, ComposeError::InvalidSeat)?;
                Caller::Explicit(seat.to_owned())
            } else if let Some(session_id) = session {
                if require_caller && store.read()?.seats().by_session(&session_id)?.is_none() {
                    return Err(ComposeError::SeatRequired.into());
                }
                Caller::Session(session_id)
            } else if allow_operator && env.terminal {
                Caller::Admiral
            } else if require_caller {
                return Err(ComposeError::SeatRequired.into());
            } else {
                Caller::None
            };
            Ok(TargetContext::Legacy(MailContext {
                room: room.record,
                store,
                caller,
            }))
        }
    }
}

fn compose_home_caller(
    env: &Env,
    home: &HomeStore,
    group: &GroupId,
    session: Option<SessionId>,
    require_caller: bool,
    allow_operator: bool,
) -> Result<Caller, Error> {
    let as_seat = named_home_seat(env, session.as_ref())?;
    if let Some(seat) = as_seat {
        validate_identifier(seat, ComposeError::InvalidSeat)?;
    }

    if let Some(session_id) = session {
        let bound = home.read()?.session_route(&session_id)?;
        match bound {
            Some(state) if state.group_id == *group => {
                if let Some(explicit) = as_seat
                    && explicit != state.name
                {
                    return Err(ComposeError::UnauthorizedSession(format!(
                        "session is bound to seat `{}` in group `{group}`, not `{explicit}`",
                        state.name
                    ))
                    .into());
                }
                return Ok(Caller::Session(session_id));
            }
            Some(state) => {
                if require_caller || as_seat.is_some() {
                    return Err(ComposeError::UnauthorizedSession(format!(
                        "session is bound to group `{}`, not `{group}`",
                        state.group_id
                    ))
                    .into());
                }
                return Ok(Caller::Session(session_id));
            }
            None => {
                if require_caller || as_seat.is_some() {
                    return Err(ComposeError::UnauthorizedSession(format!(
                        "session is not bound to an active seat in group `{group}`"
                    ))
                    .into());
                }
                return Ok(Caller::Session(session_id));
            }
        }
    }

    if let Some(seat) = as_seat {
        return Ok(Caller::Explicit(seat.to_owned()));
    }
    if allow_operator && env.terminal {
        return Ok(Caller::Admiral);
    }
    if require_caller {
        return Err(ComposeError::SeatRequired.into());
    }
    Ok(Caller::None)
}

fn named_home_seat<'a>(
    env: &'a Env,
    session: Option<&SessionId>,
) -> Result<Option<&'a str>, Error> {
    match env.seat.as_deref() {
        Some(seat @ (ADMIRAL | GENERAL)) if session.is_some() => {
            Err(ComposeError::ReservedSeat(seat.to_owned()).into())
        }
        Some(ADMIRAL | GENERAL) => Ok(None),
        Some("private") => Err(ComposeError::PrivateNoSeat.into()),
        seat => Ok(seat),
    }
}

fn resolve_target_store(
    env: &Env,
    session: Option<&SessionId>,
) -> Result<ResolvedTargetStore, Error> {
    if let Some(raw) = env.explicit_group.as_ref() {
        let text = raw
            .to_str()
            .ok_or_else(|| Error::from(ComposeError::InvalidRoom))?;
        return resolve_named_or_legacy(env, text, true);
    }

    if env.env_group.is_some() && env.env_room.is_some() {
        return Err(ComposeError::ConflictingGroupEnv.into());
    }

    if let Some(raw) = env.env_group.as_ref().or(env.env_room.as_ref()) {
        let text = raw
            .to_str()
            .ok_or_else(|| Error::from(ComposeError::InvalidRoom))?;
        return resolve_named_or_legacy(env, text, false);
    }

    let home = formation_home(env)?;

    if let Some(session_id) = session {
        let home_store = open_existing_home(&home, env.cli_v2)?;
        let home_route = match &home_store {
            Some(store) => store.read()?.session_route(session_id)?,
            None => None,
        };
        let legacy = inspect_legacy_pointer(env, &home, session_id);
        return match (home_route, legacy) {
            (Some(bound), LegacyPointerState::Absent | LegacyPointerState::Stale) => {
                let store = home_store.ok_or_else(|| {
                    Error::new(
                        Kind::Internal,
                        "missing_context",
                        std::io::Error::other("home store unavailable for session route"),
                    )
                })?;
                let record = store
                    .read()?
                    .groups()
                    .get(&bound.group_id)?
                    .ok_or_else(|| {
                        Error::new(
                            Kind::Internal,
                            "missing_context",
                            std::io::Error::other("group record unavailable for session route"),
                        )
                    })?;
                Ok(ResolvedTargetStore::Home {
                    home: store,
                    group: record.id,
                    explicit_target: false,
                })
            }
            (Some(_), LegacyPointerState::Verified(_)) => {
                Err(ComposeError::AmbiguousSessionRoute.into())
            }
            (Some(_), LegacyPointerState::Unverifiable(error)) => Err(error),
            (None, LegacyPointerState::Verified(mail)) => {
                parse_room_spec(env, &mail.room).map(ResolvedTargetStore::Legacy)
            }
            (None, LegacyPointerState::Unverifiable(error)) => Err(error),
            (None, LegacyPointerState::Absent | LegacyPointerState::Stale) => {
                let sessions_dir = home.join("sessions");
                if let Some(recorded) = Store::session_room(&sessions_dir, session_id)? {
                    return parse_room_spec(env, &recorded).map(ResolvedTargetStore::Legacy);
                }
                Err(missing_target_error(env))
            }
        };
    }

    if env.terminal
        && env
            .seat
            .as_deref()
            .is_none_or(|seat| matches!(seat, ADMIRAL | GENERAL))
    {
        return resolve_sole_active_target(env, &home);
    }

    Err(missing_target_error(env))
}

fn resolve_named_or_legacy(
    env: &Env,
    raw: &str,
    explicit_target: bool,
) -> Result<ResolvedTargetStore, Error> {
    let is_path =
        raw.starts_with('.') || raw.starts_with('~') || raw.chars().any(std::path::is_separator);
    if !is_path
        && let Ok(group_id) = GroupId::try_new(raw)
        && let Some(store) = open_existing_home(&formation_home(env)?, env.cli_v2)?
        && let Some(record) = store.read()?.groups().get(&group_id)?
    {
        return Ok(ResolvedTargetStore::Home {
            home: store,
            group: record.id,
            explicit_target,
        });
    }
    parse_room_spec(env, raw).map(ResolvedTargetStore::Legacy)
}

fn resolve_sole_active_target(env: &Env, home: &Path) -> Result<ResolvedTargetStore, Error> {
    let home_store = open_existing_home(home, env.cli_v2)?;
    let mut active_home = Vec::new();
    if let Some(store) = &home_store {
        for record in store.read()?.groups().list()? {
            if !matches!(record.lifecycle, GroupLifecycle::Closed(_)) {
                active_home.push(record);
            }
        }
    }
    let mut active_legacy = Vec::new();
    let mut unreadable = Vec::new();
    for candidate in discover_rooms(env)? {
        let name = candidate.name;
        match candidate
            .store
            .and_then(|store| store.read_strict())
            .and_then(|snapshot| snapshot.closure())
        {
            Ok(None) => active_legacy.push(name),
            Ok(Some(_)) => {}
            Err(_) => unreadable.push(name),
        }
    }
    active_home.sort_by(|left, right| left.id.as_str().cmp(right.id.as_str()));
    active_legacy.sort_unstable();
    unreadable.sort_unstable();

    if active_home.len() == 1 && active_legacy.is_empty() && unreadable.is_empty() {
        let record = active_home.remove(0);
        let store = home_store.ok_or_else(|| {
            Error::new(
                Kind::Internal,
                "missing_context",
                std::io::Error::other("home store unavailable for active group"),
            )
        })?;
        return Ok(ResolvedTargetStore::Home {
            home: store,
            group: record.id,
            explicit_target: false,
        });
    }
    if active_home.is_empty() && active_legacy.len() == 1 && unreadable.is_empty() {
        return parse_room_spec(env, &active_legacy[0]).map(ResolvedTargetStore::Legacy);
    }

    let mut active: Vec<String> = active_home
        .iter()
        .map(|record| record.id.as_str().to_owned())
        .chain(active_legacy)
        .collect();
    active.sort_unstable();
    active.dedup();

    let (noun, plural, hint) = if env.cli_v2 {
        ("group", "groups", "pass --group NAME|PATH")
    } else {
        ("room", "rooms", "pass ROOM or --room NAME|PATH")
    };
    let message = match (active.is_empty(), active.len(), unreadable.is_empty()) {
        (true, _, true) => format!("no {noun} is active"),
        (true, _, false) => format!(
            "cannot determine active {plural}; unreadable {plural}: {}",
            unreadable.join(", ")
        ),
        (false, 1, false) => format!(
            "cannot confirm there is exactly one active {noun}; active {noun}: {}; unreadable {plural}: {}",
            active[0],
            unreadable.join(", ")
        ),
        (false, _, _) => {
            let mut message = format!(
                "multiple {plural} are active: {}; {hint}",
                active.join(", ")
            );
            if !unreadable.is_empty() {
                message.push_str(&format!("; unreadable {plural}: {}", unreadable.join(", ")));
            }
            message
        }
    };
    if env.cli_v2 {
        Err(ComposeError::ActiveGroupRequired(message).into())
    } else {
        Err(ComposeError::ActiveRoomRequired(message).into())
    }
}

/// The sole active room, for a terminal call that named none. With `creates`, the call can
/// make the room, so the refusal for none active says to name one.
fn resolve_admiral_room(env: &Env, creates: bool) -> Result<ResolvedRoom, Error> {
    let mut active = Vec::new();
    let mut unreadable = Vec::new();
    for candidate in discover_rooms(env)? {
        let name = candidate.name;
        match candidate
            .store
            .and_then(|store| store.read_strict())
            .and_then(|snapshot| snapshot.closure())
        {
            Ok(None) => active.push(name),
            Ok(Some(_)) => {}
            Err(_) => unreadable.push(name),
        }
    }
    active.sort_unstable();
    unreadable.sort_unstable();

    if active.len() == 1 && unreadable.is_empty() {
        return parse_room_spec(env, &active[0]);
    }

    let (noun, plural, hint, create_hint) = if env.cli_v2 {
        (
            "group",
            "groups",
            "pass --group NAME|PATH",
            "pass --group NAME|PATH to create one",
        )
    } else {
        (
            "room",
            "rooms",
            "pass ROOM or --room NAME|PATH",
            "pass --room NAME|PATH to create one",
        )
    };
    let message = match (active.is_empty(), active.len(), unreadable.is_empty()) {
        (true, _, true) if creates => format!("no {noun} is active; {create_hint}"),
        (true, _, true) => format!("no {noun} is active"),
        (true, _, false) => format!(
            "cannot determine active {plural}; unreadable {plural}: {}",
            unreadable.join(", ")
        ),
        (false, 1, false) => format!(
            "cannot confirm there is exactly one active {noun}; active {noun}: {}; unreadable {plural}: {}",
            active[0],
            unreadable.join(", ")
        ),
        (false, _, _) => {
            let mut message = format!(
                "multiple {plural} are active: {}; {hint}",
                active.join(", ")
            );
            if !unreadable.is_empty() {
                message.push_str(&format!("; unreadable {plural}: {}", unreadable.join(", ")));
            }
            message
        }
    };
    if env.cli_v2 {
        Err(ComposeError::ActiveGroupRequired(message).into())
    } else {
        Err(ComposeError::ActiveRoomRequired(message).into())
    }
}

pub(crate) fn compose_hook(env: &Env, session: &str) -> Result<Option<HookContext>, Error> {
    let session = SessionId::try_new(session).map_err(ComposeError::from)?;
    let home = formation_home(env)?;
    let home_store = open_existing_home(&home, env.cli_v2)?;
    let home_route = match &home_store {
        Some(store) => store.read()?.session_route(&session)?,
        None => None,
    };
    let legacy = inspect_legacy_pointer(env, &home, &session);
    match (home_route, legacy) {
        (Some(bound), LegacyPointerState::Absent | LegacyPointerState::Stale) => {
            let home_store = home_store.ok_or_else(|| {
                Error::new(
                    Kind::Internal,
                    "missing_context",
                    std::io::Error::other("home store unavailable for session route"),
                )
            })?;
            Ok(Some(HookContext::Home(HomeHookContext {
                home: home_store,
                group: bound.group_id,
                seat: bound.name,
                generation: bound.generation,
                session,
            })))
        }
        (Some(_), LegacyPointerState::Verified(_)) => {
            Err(ComposeError::AmbiguousSessionRoute.into())
        }
        (Some(_), LegacyPointerState::Unverifiable(error)) => Err(error),
        (None, LegacyPointerState::Verified(mail)) => Ok(Some(HookContext::Legacy(mail))),
        (None, LegacyPointerState::Absent | LegacyPointerState::Stale) => Ok(None),
        (None, LegacyPointerState::Unverifiable(error)) => Err(error),
    }
}

pub(crate) fn has_conflicting_legacy_hook_route(
    env: &Env,
    session: &SessionId,
) -> Result<bool, Error> {
    let home = formation_home(env)?;
    match inspect_legacy_pointer(env, &home, session) {
        LegacyPointerState::Absent | LegacyPointerState::Stale => Ok(false),
        LegacyPointerState::Verified(_) | LegacyPointerState::Unverifiable(_) => Ok(true),
    }
}

pub(crate) fn is_hook_room(env: &Env, room: &str, session: &SessionId) -> Result<bool, Error> {
    let home = formation_home(env)?;
    if let Some(home_store) = open_existing_home(&home, false)?
        && home_store.read()?.session_route(session)?.is_some()
    {
        return Ok(false);
    }
    let sessions_dir = home.join("sessions");
    let Some(recorded) = Store::session_room(&sessions_dir, session)? else {
        return Ok(false);
    };
    if recorded == room {
        return Ok(true);
    }
    let bound = parse_room_spec(env, &recorded)?.path.canonicalize();
    let current = parse_room_spec(env, room)?.path.canonicalize();
    Ok(matches!((bound, current), (Ok(bound), Ok(current)) if bound == current))
}

fn open_existing_home(home: &Path, strict_home_path: bool) -> Result<Option<HomeStore>, Error> {
    match HomeStore::open(home) {
        Ok(store) => Ok(Some(store)),
        Err(error)
            if error.kind() == Kind::NotFound
                || (!strict_home_path && error.code() == "invalid_home_path") =>
        {
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

fn inspect_legacy_pointer(env: &Env, home: &Path, session: &SessionId) -> LegacyPointerState {
    let sessions_dir = home.join("sessions");
    let recorded = match Store::session_room(&sessions_dir, session) {
        Ok(Some(recorded)) => recorded,
        Ok(None) => return LegacyPointerState::Absent,
        Err(error) => return LegacyPointerState::Unverifiable(error),
    };
    let room = match parse_room_spec(env, &recorded) {
        Ok(room) => room,
        Err(_) => return LegacyPointerState::Stale,
    };
    let store = match Store::open(&room.path) {
        Ok(store) => store,
        Err(error) if error.kind() == Kind::NotFound => return LegacyPointerState::Stale,
        Err(error) => return LegacyPointerState::Unverifiable(error),
    };
    let snapshot = match store.read_compat() {
        Ok(snapshot) => snapshot,
        Err(error) => return LegacyPointerState::Unverifiable(error),
    };
    match snapshot.group().store_format() {
        Ok(StoreFormat::LegacyRoom { closed: None, .. }) => {}
        Ok(StoreFormat::LegacyRoom {
            closed: Some(_), ..
        })
        | Ok(StoreFormat::VersionedGroup(_)) => return LegacyPointerState::Stale,
        Err(error) => return LegacyPointerState::Unverifiable(error),
    }
    match snapshot.seats().by_session(session) {
        Ok(Some(_)) => LegacyPointerState::Verified(MailContext {
            room: room.record,
            store,
            caller: Caller::Session(session.clone()),
        }),
        Ok(None) => LegacyPointerState::Stale,
        Err(error) => LegacyPointerState::Unverifiable(error),
    }
}

/// The seat passed with `--as`. `--as admiral` is refused inside an agent session and outside
/// one is the same as leaving `--as` out.
fn named_seat<'a>(env: &'a Env, session: Option<&SessionId>) -> Result<Option<&'a str>, Error> {
    match env.seat.as_deref() {
        Some(ADMIRAL) if session.is_some() => {
            Err(ComposeError::ReservedSeat(ADMIRAL.to_owned()).into())
        }
        Some(ADMIRAL) => Ok(None),
        seat => Ok(seat),
    }
}

/// The agent session the call runs in, if any.
pub(crate) fn known_session(env: &Env) -> Result<Option<SessionId>, Error> {
    resolve_session(env)
}

fn resolve_session(env: &Env) -> Result<Option<SessionId>, Error> {
    let raw = env
        .claude_session
        .as_ref()
        .or(env.codex_session.as_ref())
        .or(env.antigravity_session.as_ref());
    let Some(raw) = raw else {
        return Ok(None);
    };
    let text = raw
        .to_str()
        .ok_or_else(|| Error::from(ComposeError::InvalidSession(InvalidSessionId)))?;
    let session = SessionId::try_new(text).map_err(ComposeError::from)?;
    Ok(Some(session))
}

/// Resolve the invocation's target group/room centrally: explicit CLI selector first, then
/// `FORMATION_GROUP` or `FORMATION_ROOM` (refusing both together), then a verified joined session,
/// then a unique active group for a terminal without an agent session or non-admiral `--as`.
fn resolve_target(
    env: &Env,
    session: Option<&SessionId>,
    policy: TargetPolicy,
) -> Result<ResolvedRoom, Error> {
    if let Some(raw) = env.explicit_group.as_ref() {
        let text = raw
            .to_str()
            .ok_or_else(|| Error::from(ComposeError::InvalidRoom))?;
        return parse_room_spec(env, text);
    }

    if env.env_group.is_some() && env.env_room.is_some() {
        return Err(ComposeError::ConflictingGroupEnv.into());
    }

    if let Some(raw) = env.env_group.as_ref().or(env.env_room.as_ref()) {
        let text = raw
            .to_str()
            .ok_or_else(|| Error::from(ComposeError::InvalidRoom))?;
        return parse_room_spec(env, text);
    }

    if matches!(policy, TargetPolicy::ExplicitOnly) {
        return Err(missing_target_error(env));
    }

    if let Some(session_id) = session {
        let sessions_dir = formation_home(env)?.join("sessions");
        if let Some(recorded) = Store::session_room(&sessions_dir, session_id)? {
            return parse_room_spec(env, &recorded);
        }
        return Err(missing_target_error(env));
    }

    if env.terminal && env.seat.as_deref().is_none_or(|seat| seat == ADMIRAL) {
        return resolve_admiral_room(env, matches!(policy, TargetPolicy::Joining));
    }

    Err(missing_target_error(env))
}

fn missing_target_error(env: &Env) -> Error {
    if env.cli_v2 {
        ComposeError::GroupRequired.into()
    } else {
        ComposeError::RoomRequired.into()
    }
}

fn parse_room_spec(env: &Env, raw: &str) -> Result<ResolvedRoom, Error> {
    if raw.is_empty() {
        return Err(ComposeError::InvalidRoom.into());
    }

    let is_path =
        raw.starts_with('.') || raw.starts_with('~') || raw.chars().any(std::path::is_separator);

    if is_path {
        let path = expand_path(env, raw)?;
        let record = absolute_record(&path)?;
        return Ok(ResolvedRoom {
            path,
            record,
            is_named: false,
        });
    }

    validate_identifier(raw, ComposeError::InvalidRoom)?;
    let path = formation_home(env)?.join("rooms").join(raw);
    Ok(ResolvedRoom {
        path,
        record: raw.to_owned(),
        is_named: true,
    })
}

fn expand_path(env: &Env, raw: &str) -> Result<PathBuf, Error> {
    if raw == "~" {
        return user_home(env);
    }
    if let Some(rest) = raw.strip_prefix("~/").or_else(|| raw.strip_prefix("~\\")) {
        return Ok(user_home(env)?.join(rest));
    }
    if raw.starts_with('~') {
        return Err(ComposeError::UnsupportedTilde.into());
    }
    Ok(PathBuf::from(raw))
}

fn absolute_record(path: &Path) -> Result<String, Error> {
    let full = if path.is_relative() {
        std::env::current_dir()
            .map_err(ComposeError::CurrentDir)?
            .join(path)
    } else {
        path.to_path_buf()
    };
    full.into_os_string()
        .into_string()
        .map_err(|_| ComposeError::InvalidRoom.into())
}

pub(crate) fn formation_home(env: &Env) -> Result<PathBuf, Error> {
    if let Some(home) = env.home.as_ref() {
        if home.is_empty() {
            return Err(ComposeError::InvalidHome.into());
        }
        return Ok(PathBuf::from(home));
    }
    Ok(user_home(env)?.join(".formation"))
}

fn user_home(env: &Env) -> Result<PathBuf, Error> {
    env.user_home
        .as_ref()
        .filter(|path| !path.as_os_str().is_empty())
        .cloned()
        .ok_or_else(|| ComposeError::MissingHome.into())
}

fn validate_identifier(value: &str, error: ComposeError) -> Result<(), Error> {
    if formation_store::contract::bounded_identifier(value) {
        Ok(())
    } else {
        Err(error.into())
    }
}

fn lookup_scribe_seat(
    session: &str,
    run: impl FnOnce() -> Result<Vec<u8>, String>,
) -> Result<(String, String), Error> {
    #[derive(serde::Deserialize)]
    struct List {
        items: Vec<Group>,
    }
    #[derive(serde::Deserialize)]
    struct Group {
        id: String,
        closed: Option<serde_json::Value>,
        seats: Vec<Seat>,
    }
    #[derive(serde::Deserialize)]
    struct Seat {
        name: String,
        transcripts: Vec<String>,
    }

    let unavailable = |message: String| -> Error {
        ComposeError::ScribeUnavailable(
            message.lines().next().unwrap_or("unknown error").to_owned(),
        )
        .into()
    };
    let output = run().map_err(&unavailable)?;
    let list: List =
        serde_json::from_slice(&output).map_err(|error| unavailable(error.to_string()))?;
    let mut matches = Vec::new();
    for group in list
        .items
        .into_iter()
        .filter(|group| group.closed.is_none())
    {
        for seat in group.seats {
            if seat.transcripts.iter().any(|id| id == session) {
                matches.push((group.id.clone(), seat.name));
            }
        }
    }
    match matches.len() {
        0 => Err(ComposeError::NoScribeSeat.into()),
        1 => Ok(matches.remove(0)),
        _ => Err(ComposeError::AmbiguousScribeSeat(
            matches
                .iter()
                .map(|(group, seat)| format!("{group}/{seat}"))
                .collect::<Vec<_>>()
                .join(", "),
        )
        .into()),
    }
}

/// Test seam: resolve the admiral room against an explicit Formation home.
///
/// Builds an [`Env`] with `home` and no other input, so a test needs no process-environment
/// mutation, and returns the resolved room's record name.
#[cfg(test)]
pub(crate) fn resolve_admiral_room_in(home: &Path) -> Result<String, Error> {
    let env = Env {
        home: Some(home.as_os_str().to_owned()),
        ..Env::default()
    };
    resolve_admiral_room(&env, false).map(|room| room.record)
}

/// Test seam: construct a hermetic [`Env`] without mutating process environment variables.
#[cfg(test)]
pub(crate) fn test_env(
    home: &Path,
    explicit_group: Option<&str>,
    env_group: Option<&str>,
    env_room: Option<&str>,
    session: Option<&str>,
    terminal: bool,
    cli_v2: bool,
) -> Env {
    Env {
        home: Some(home.as_os_str().to_owned()),
        explicit_group: explicit_group.map(OsString::from),
        env_group: env_group.map(OsString::from),
        env_room: env_room.map(OsString::from),
        codex_session: session.map(OsString::from),
        terminal,
        cli_v2,
        ..Env::default()
    }
}
