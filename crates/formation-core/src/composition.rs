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
use formation_store::contract::{ADMIRAL, GENERAL, GroupIdOrigin, GroupLifecycle, HookProvider};
use formation_store::{GroupId, HomeStore, InvalidGroupId, InvalidSessionId, SessionId, Store};
use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

/// Overrides the base Formation directory (default: `~/.formation`).
const ENV_FORMATION_HOME: &str = "FORMATION_HOME";

/// Default group name or path (overridden by `--group`).
const ENV_FORMATION_GROUP: &str = "FORMATION_GROUP";

/// Named the default room before groups. No longer read, so a call that relies on it refuses.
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
    room_setting: bool,
    seat: Option<String>,
    claude_session: Option<OsString>,
    codex_session: Option<OsString>,
    antigravity_session: Option<OsString>,
    claude_config_dir: Option<PathBuf>,
    codex_home: Option<PathBuf>,
    search_path: Option<OsString>,
    pub(crate) redactions: Vec<String>,
    terminal: bool,
    pub(crate) actor: Option<String>,
    pub(crate) cwd: Option<PathBuf>,
    #[cfg(feature = "fixture-clock")]
    pub(crate) fixture_clock: bool,
}

impl Env {
    #[cfg(feature = "fixture-clock")]
    pub(crate) const FIXTURE_RATE: u32 = 10;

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
        let home = std::env::var_os(ENV_FORMATION_HOME);
        // Confine the integration clock to the child command's explicit fixture home.
        #[cfg(feature = "fixture-clock")]
        let fixture_clock = home.as_ref().is_some_and(|path| {
            !path.is_empty() && std::env::var_os("FORMATION_FIXTURE_CLOCK").as_ref() == Some(path)
        });
        Self {
            home,
            user_home: std::env::var_os(ENV_HOME).map(PathBuf::from),
            explicit_group: None,
            env_group: std::env::var_os(ENV_FORMATION_GROUP),
            room_setting: std::env::var_os(ENV_FORMATION_ROOM).is_some(),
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
            actor: std::env::var("USER")
                .or_else(|_| std::env::var("USERNAME"))
                .ok(),
            cwd: std::env::current_dir().ok(),
            #[cfg(feature = "fixture-clock")]
            fixture_clock,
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

    /// Use `home` as the Formation home in place of the captured one.
    pub fn with_home(mut self, home: PathBuf) -> Self {
        self.home = Some(home.into_os_string());
        self
    }

    /// Apply explicit command-line group and seat options over the captured environment.
    pub fn with_mail_options(mut self, group: Option<String>, seat: Option<String>) -> Self {
        if let Some(group) = group {
            self.explicit_group = Some(group.into());
        }
        if let Some(seat) = seat {
            self.seat = Some(seat);
        }
        self
    }

    /// Whether the environment sets `FORMATION_ROOM`, which no longer selects anything.
    pub fn sets_a_room(&self) -> bool {
        self.room_setting
    }

    /// Convert a clock interval to the time a process waits on its monotonic timer.
    pub(crate) fn wall_duration(&self, interval: std::time::Duration) -> std::time::Duration {
        #[cfg(feature = "fixture-clock")]
        if self.fixture_clock {
            return interval / Self::FIXTURE_RATE;
        }
        interval
    }

    /// Whether a group selector was supplied on the command line or in the environment.
    pub(crate) fn has_configured_target(&self) -> bool {
        self.explicit_group.is_some() || self.env_group.is_some()
    }

    /// Whether stdin, stdout or stderr is attached to a terminal.
    pub(crate) fn is_terminal(&self) -> bool {
        self.terminal
    }

    /// Keep the provider and variable paired with the session Formation actually binds.
    pub(crate) fn session_source(&self) -> Option<(&'static str, &'static str, &OsString)> {
        [
            (ENV_CLAUDE_SESSION, "claude-code", &self.claude_session),
            (ENV_CODEX_SESSION, "codex", &self.codex_session),
            (
                ENV_ANTIGRAVITY_SESSION,
                "antigravity",
                &self.antigravity_session,
            ),
        ]
        .into_iter()
        .find_map(|(key, provider, value)| Some((key, provider, value.as_ref()?)))
    }

    /// Whether an unnamed target may default to the operator's: a terminal call for no other seat.
    fn is_operator(&self) -> bool {
        self.terminal && self.seat.as_deref().is_none_or(|seat| seat == GENERAL)
    }

    /// Resolve an unnamed join only through a group opened with an explicit Scribe id.
    ///
    /// # Errors
    /// Refuses when the session or a unique linked Scribe seat cannot be resolved,
    /// or when a configured group does not exist.
    pub fn scribe_join(
        mut self,
        run: impl FnOnce() -> Result<Vec<u8>, String>,
    ) -> Result<(Self, String), Error> {
        let session = resolve_session(&self)?.ok_or(ComposeError::SeatRequired)?;
        let configured = self.has_configured_target();
        let home = open_existing_home_store(&self)?;
        let target = if configured {
            Some(resolve_join_target(&self, home.as_ref(), Some(&session))?)
        } else {
            session_group(home.as_ref(), &session)?
        };
        let groups = match &home {
            Some(home) => home.read_compat()?.groups().list()?,
            None => Vec::new(),
        };
        let mut linked = groups
            .iter()
            .filter(|record| {
                record.id_origin == GroupIdOrigin::Scribe
                    && !matches!(record.lifecycle, GroupLifecycle::Closed(_))
                    && target.as_ref().is_none_or(|id| id == &record.id)
            })
            .peekable();
        if linked.peek().is_none() {
            // A configured group absent from Formation gets the refusal a named
            // join returns; one that exists but is not an open linked group
            // keeps the seat hint. Neither path invokes Scribe.
            if configured
                && let Some(group) = &target
                && !groups.iter().any(|record| &record.id == group)
            {
                if legacy_room(&self, group.as_str())?.is_some() {
                    return Err(ComposeError::LegacyReadOnly(group.as_str().to_owned()).into());
                }
                return Err(ComposeError::JoinGroupNotFound(group.as_str().to_owned()).into());
            }
            return Err(ComposeError::NoScribeSeat.into());
        }
        let (group, seat) = lookup_scribe_seat(
            session.as_str(),
            |id| linked.clone().any(|record| record.id.as_str() == id),
            run,
        )?;
        self.explicit_group = Some(group.into());
        Ok((self, seat))
    }
}

pub(crate) enum Caller {
    /// The operator: a terminal call with no agent session and no seat named.
    Admiral,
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
    /// A legacy room, which is only read.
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

struct ResolvedRoom {
    path: PathBuf,
    record: String,
}

enum ResolvedTargetStore {
    Legacy(ResolvedRoom),
    Home {
        home: HomeStore,
        group: GroupId,
        explicit_target: bool,
    },
}

/// The directories `formation init` writes under, used by core unit tests.
#[cfg(test)]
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

/// Verified physical roots for one provider's skill and hook locations.
pub(crate) struct ProviderRoots {
    /// The directory whose presence enables auto-detection.
    pub(crate) detect: PathBuf,
    /// The directory under which missing skill or plugin subdirectories may be created.
    pub(crate) root: PathBuf,
    /// The hook root directory when hooks merge into a shared document.
    pub(crate) hooks_root: Option<PathBuf>,
}

/// Outcome of a bounded, non-executing filtered scan of `PATH` entries.
pub(crate) struct PathSearch {
    /// First executable candidate found in a trusted absolute `PATH` directory.
    pub(crate) candidate: Option<PathBuf>,
    /// Whether an empty, relative, dot-segment, or world-writable `PATH` entry appeared before
    /// `candidate` (or anywhere on `PATH` when no trusted candidate was found).
    pub(crate) untrusted_preceding: bool,
}

/// Lazy provider-root resolver for `formation init` and `formation uninstall`.
///
/// Resolving each provider only when selected keeps an invalid setting on an unused provider from
/// blocking another provider, while anchoring every active provider to its physical path without
/// dereferencing `.agents`, `.claude`, `.codex` or `.gemini` themselves.
pub(crate) struct InitEnv {
    formation: PathBuf,
    user_home: PathBuf,
    claude_config_dir: Option<PathBuf>,
    codex_home: Option<PathBuf>,
    search_path: Option<OsString>,
    cwd: Option<PathBuf>,
    #[cfg(test)]
    fixed: Option<InitRoots>,
}

impl InitEnv {
    #[cfg(test)]
    pub(crate) fn fixed(roots: InitRoots) -> Self {
        Self {
            formation: roots.formation.clone(),
            user_home: PathBuf::new(),
            claude_config_dir: None,
            codex_home: None,
            search_path: None,
            cwd: None,
            fixed: Some(roots),
        }
    }

    pub(crate) fn formation(&self) -> &Path {
        &self.formation
    }

    pub(crate) fn user_home(&self) -> &Path {
        &self.user_home
    }

    /// Scan `PATH` left to right without executing candidates or probing relative, dot-segment or
    /// world-writable directories. Records whether any untrusted entry preceded the returned
    /// candidate so callers never claim a filtered match equals the launcher's unfiltered lookup.
    pub(crate) fn find_trusted_program(&self, program: &str) -> PathSearch {
        let Some(search_path) = self.search_path.as_ref() else {
            return PathSearch {
                candidate: None,
                untrusted_preceding: false,
            };
        };
        let mut untrusted_preceding = false;
        for dir in std::env::split_paths(search_path) {
            if !dir.is_absolute()
                || dir
                    .components()
                    .any(|part| matches!(part, Component::CurDir | Component::ParentDir))
            {
                untrusted_preceding = true;
                continue;
            }
            match formation_store::scaffold::check_trusted_executable_in(&dir, program) {
                formation_store::scaffold::TrustedExecutable::Candidate(path) => {
                    return PathSearch {
                        candidate: Some(path),
                        untrusted_preceding,
                    };
                }
                formation_store::scaffold::TrustedExecutable::Untrusted => {
                    untrusted_preceding = true;
                }
                formation_store::scaffold::TrustedExecutable::Absent => {}
            }
        }
        PathSearch {
            candidate: None,
            untrusted_preceding,
        }
    }

    pub(crate) fn resolve_provider(&self, provider: HookProvider) -> Result<ProviderRoots, Error> {
        #[cfg(test)]
        if let Some(roots) = &self.fixed {
            return Ok(match provider {
                HookProvider::Claude => ProviderRoots {
                    detect: roots.claude.clone(),
                    root: roots.claude.clone(),
                    hooks_root: Some(roots.claude.clone()),
                },
                HookProvider::Codex => ProviderRoots {
                    detect: roots.codex.clone(),
                    root: roots.agents_skills.clone(),
                    hooks_root: Some(roots.codex.clone()),
                },
                HookProvider::Antigravity => ProviderRoots {
                    detect: roots.gemini.clone(),
                    root: roots.gemini.clone(),
                    hooks_root: None,
                },
            });
        }
        match provider {
            HookProvider::Claude => {
                let claude = match &self.claude_config_dir {
                    Some(raw) => self.resolve_root(raw)?,
                    None => self.resolve_home()?.join(".claude"),
                };
                Ok(ProviderRoots {
                    detect: claude.clone(),
                    root: claude.clone(),
                    hooks_root: Some(claude),
                })
            }
            HookProvider::Codex => {
                let home = self.resolve_home()?;
                let codex = match &self.codex_home {
                    Some(raw) => self.resolve_root(raw)?,
                    None => home.join(".codex"),
                };
                // Keep `.agents` and `skills` un-dereferenced so link refusals on `~/.agents`
                // still fire instead of following a swapped link into another profile.
                let agents_skills = home.join(".agents").join("skills");
                Ok(ProviderRoots {
                    detect: codex.clone(),
                    root: agents_skills,
                    hooks_root: Some(codex),
                })
            }
            HookProvider::Antigravity => {
                let gemini = self.resolve_home()?.join(".gemini");
                Ok(ProviderRoots {
                    detect: gemini.clone(),
                    root: gemini,
                    hooks_root: None,
                })
            }
        }
    }

    fn resolve_home(&self) -> Result<PathBuf, Error> {
        let absolute = self.absolutize(&self.user_home)?;
        formation_store::scaffold::resolve_dir(&absolute)
    }

    fn resolve_root(&self, raw: &Path) -> Result<PathBuf, Error> {
        let absolute = self.absolutize(raw)?;
        formation_store::scaffold::resolve_root(&absolute)
    }

    fn absolutize(&self, raw: &Path) -> Result<PathBuf, Error> {
        if raw.is_absolute() {
            return Ok(raw.to_path_buf());
        }
        let cwd = match self.cwd.as_deref() {
            Some(cwd) => cwd.to_path_buf(),
            None => std::env::current_dir().map_err(ComposeError::CurrentDir)?,
        };
        Ok(cwd.join(raw))
    }
}

pub(crate) enum ReadTarget {
    Named(String),
    Path(PathBuf),
    SoleActive,
}

pub(crate) struct DiscoveredRoom {
    pub(crate) name: String,
    pub(crate) store: Result<Store, Error>,
}

#[derive(Debug, thiserror::Error)]
enum ComposeError {
    #[error("group required: pass --group or set FORMATION_GROUP")]
    GroupRequired,
    #[error("group required: {0}")]
    ActiveGroupRequired(String),
    #[error("{0} require a group ID in formation.sqlite3, not a directory path")]
    HomeGroupPath(&'static str),
    #[error(transparent)]
    HomeGroupId(#[from] InvalidGroupId),
    #[error("group `{0}` not found")]
    GroupNotFound(GroupId),
    #[error("seat required: pass --as <seat> or join this group from your session")]
    SeatRequired,
    #[error("no linked Scribe seat found; pass the seat and group to formation mail join")]
    NoScribeSeat,
    #[error("multiple scribe seats found: {0}")]
    AmbiguousScribeSeat(String),
    #[error("scribe unavailable: {0}; use formation mail join <seat> --group <group>")]
    ScribeUnavailable(String),
    #[error("invalid group name (use 1-96 letters, digits, hyphens or underscores, or a path)")]
    InvalidRoom,
    #[error("invalid group id (use 1-96 ASCII letters, digits, hyphens or underscores)")]
    InvalidGroup,
    #[error("`{0}` is a legacy group and read-only")]
    LegacyReadOnly(String),
    #[error(
        "group `{0}` does not exist and `mail join` does not create one; check the ID with \
         `formation group list`, or open the group with \
         `formation group add`"
    )]
    JoinGroupNotFound(String),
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
            ComposeError::GroupRequired | ComposeError::ActiveGroupRequired(_) => {
                (Kind::Refused, "room_required")
            }
            ComposeError::SeatRequired => (Kind::Refused, "seat_required"),
            ComposeError::InvalidRoom | ComposeError::UnsupportedTilde => {
                (Kind::Refused, "invalid_room")
            }
            ComposeError::InvalidGroup => (Kind::Refused, "invalid_group_id"),
            ComposeError::HomeGroupPath(_) | ComposeError::HomeGroupId(_) => {
                (Kind::Usage, "invalid_group_id")
            }
            ComposeError::GroupNotFound(_) => (Kind::NotFound, "group_not_found"),
            ComposeError::LegacyReadOnly(_) => (Kind::Refused, "legacy_read_only"),
            ComposeError::JoinGroupNotFound(_) => (Kind::NotFound, "group_not_found"),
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

/// Capture the lazy provider-root resolver for `formation init` and `formation uninstall`.
pub(crate) fn init_roots(env: &Env) -> Result<InitEnv, Error> {
    let home = user_home(env)?;
    Ok(InitEnv {
        formation: formation_home(env)?,
        user_home: home,
        claude_config_dir: env.claude_config_dir.clone(),
        codex_home: env.codex_home.clone(),
        search_path: env.search_path.clone(),
        cwd: env.cwd.clone(),
        #[cfg(test)]
        fixed: None,
    })
}

/// The operator's duty catalog in the Formation home.
pub(crate) fn duty_file(env: &Env) -> Result<PathBuf, Error> {
    Ok(formation_home(env)?.join(DUTY_FILE))
}

pub(crate) fn compose_join(env: &Env, seat: &str) -> Result<HomeJoinContext, Error> {
    let session = resolve_session(env)?;
    if let Some(as_seat) = named_seat(env, session.as_ref())?
        && as_seat != seat
    {
        return Err(ComposeError::ConflictingSeat.into());
    }

    let home = formation_home(env)?;
    let store = open_existing_home(&home)?;
    let group = resolve_join_target(env, store.as_ref(), session.as_ref())?;
    match store {
        Some(store) if store.read()?.groups().get(&group)?.is_some() => Ok(HomeJoinContext {
            group,
            home: store,
            session,
        }),
        _ if legacy_room(env, group.as_str())?.is_some() => {
            Err(ComposeError::LegacyReadOnly(group.as_str().to_owned()).into())
        }
        _ => Err(ComposeError::JoinGroupNotFound(group.as_str().to_owned()).into()),
    }
}

fn resolve_join_target(
    env: &Env,
    home: Option<&HomeStore>,
    session: Option<&SessionId>,
) -> Result<GroupId, Error> {
    if let Some(raw) = env.explicit_group.as_ref().or(env.env_group.as_ref()) {
        let text = raw
            .to_str()
            .ok_or_else(|| Error::from(ComposeError::InvalidGroup))?;
        return parse_group_id(text);
    }
    if let Some(session_id) = session {
        return session_group(home, session_id)?.ok_or_else(|| ComposeError::GroupRequired.into());
    }
    if env.is_operator() {
        return sole_active_group(home);
    }
    Err(ComposeError::GroupRequired.into())
}

/// The group `session` is joined to, if any.
fn session_group(home: Option<&HomeStore>, session: &SessionId) -> Result<Option<GroupId>, Error> {
    let Some(store) = home else {
        return Ok(None);
    };
    Ok(store
        .read_compat()?
        .session_route(session)?
        .map(|bound| bound.group_id))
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

/// The one group that is not closed. Legacy rooms are never picked: they must be named.
pub(crate) fn sole_active_group(home: Option<&HomeStore>) -> Result<GroupId, Error> {
    let mut active = Vec::new();
    if let Some(store) = home {
        for record in store.read_compat()?.groups().list()? {
            if !matches!(record.lifecycle, GroupLifecycle::Closed(_)) {
                active.push(record.id);
            }
        }
    }
    active.sort_by(|left, right| left.as_str().cmp(right.as_str()));
    if active.len() == 1 {
        return Ok(active.remove(0));
    }
    let message = if active.is_empty() {
        "no group is active; open one with `formation group add`".to_owned()
    } else {
        let names: Vec<_> = active.iter().map(GroupId::as_str).collect();
        format!(
            "multiple groups are not closed: {}; pass --group <group-id>",
            names.join(", ")
        )
    };
    Err(ComposeError::ActiveGroupRequired(message).into())
}

/// Open the legacy room `raw` names or points at, for reading.
pub(crate) fn compose_room(env: &Env, raw: &str) -> Result<MailContext, Error> {
    let room = parse_room_spec(env, raw)?;
    let store = Store::open(&room.path)?;
    Ok(MailContext {
        room: room.record,
        store,
        caller: Caller::None,
    })
}

pub(crate) fn open_existing_home_store(env: &Env) -> Result<Option<HomeStore>, Error> {
    let home = formation_home(env)?;
    open_existing_home(&home)
}

/// Open the Formation home store, creating the private home and its database when absent.
pub(crate) fn create_home_store(env: &Env) -> Result<HomeStore, Error> {
    HomeStore::create(&formation_home(env)?)
}

/// `<home>/rooms`, which holds the legacy rooms. Every reader that finds a room by name comes
/// through here, so all refuse a linked, foreign or shared directory alike. It may be absent.
fn rooms_dir(env: &Env) -> Result<PathBuf, Error> {
    let rooms = formation_home(env)?.join("rooms");
    Store::check_rooms(&rooms)?;
    Ok(rooms)
}

/// Whether `<home>/rooms/<name>` holds a legacy room.
pub(crate) fn legacy_room_exists(env: &Env, name: &str) -> Result<bool, Error> {
    Ok(legacy_room(env, name)?.is_some())
}

/// The store at `<home>/rooms/<name>`, if there is one.
pub(crate) fn legacy_room(env: &Env, name: &str) -> Result<Option<Store>, Error> {
    match Store::open(&rooms_dir(env)?.join(name)) {
        Ok(store) => Ok(Some(store)),
        Err(error) if error.kind() == Kind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// Check the closure of a named compatibility room without opening it for writes.
pub(crate) fn legacy_room_closed(env: &Env, id: &GroupId) -> Result<Option<bool>, Error> {
    let path = rooms_dir(env)?.join(id.as_str());
    let store = match Store::open(&path) {
        Ok(store) => store,
        Err(error) if error.kind() == Kind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    store.is_closed().map(Some)
}

pub(crate) fn resolve_read_target(env: &Env) -> Result<ReadTarget, Error> {
    let session = resolve_session(env)?;
    if let Some(raw) = env.explicit_group.as_ref().or(env.env_group.as_ref()) {
        let text = raw
            .to_str()
            .ok_or_else(|| Error::from(ComposeError::InvalidGroup))?;
        return parse_read_spec(env, text);
    }
    if let Some(session_id) = session.as_ref() {
        let home = open_existing_home(&formation_home(env)?)?;
        return session_group(home.as_ref(), session_id)?
            .map(|group| ReadTarget::Named(group.as_str().to_owned()))
            .ok_or_else(|| ComposeError::GroupRequired.into());
    }
    if env.is_operator() {
        return Ok(ReadTarget::SoleActive);
    }
    Err(ComposeError::GroupRequired.into())
}

fn parse_read_spec(env: &Env, raw: &str) -> Result<ReadTarget, Error> {
    if raw.is_empty() {
        return Err(ComposeError::InvalidGroup.into());
    }
    let is_path =
        raw.starts_with('.') || raw.starts_with('~') || raw.chars().any(std::path::is_separator);
    if is_path {
        return Ok(ReadTarget::Path(expand_path(env, raw)?));
    }
    validate_identifier(raw, ComposeError::InvalidGroup)?;
    Ok(ReadTarget::Named(raw.to_owned()))
}

/// Resolve the read target to a group that `formation.sqlite3` holds. `commands` names the caller's
/// command family in a refusal, such as `unit commands`.
///
/// With no target named from a terminal, the sole group that is not closed is it.
pub(crate) fn resolve_home_group(
    env: &Env,
    commands: &'static str,
) -> Result<(HomeStore, GroupId), Error> {
    match resolve_read_target(env)? {
        ReadTarget::Path(_) => Err(ComposeError::HomeGroupPath(commands).into()),
        ReadTarget::Named(name) => {
            let id = GroupId::try_new(name).map_err(ComposeError::from)?;
            if let Some(store) = open_existing_home_store(env)?
                && store.read_compat()?.groups().get(&id)?.is_some()
            {
                return Ok((store, id));
            }
            if legacy_room_exists(env, id.as_str())? {
                return Err(ComposeError::LegacyReadOnly(id.to_string()).into());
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
                        "multiple groups are not closed: {}; pass --group <id>",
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
    let Some(home_store) = open_existing_home(&home)? else {
        return Ok(None);
    };
    if home_store.read()?.groups().get(&group_id)?.is_some() {
        return Ok(Some((home_store, group_id)));
    }
    Ok(None)
}

pub(crate) fn discover_rooms(env: &Env) -> Result<Vec<DiscoveredRoom>, Error> {
    let home = rooms_dir(env)?;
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

pub(crate) fn compose_optional_member(env: &Env) -> Result<TargetContext, Error> {
    compose_target(env, false, true)
}

/// Compose a call on an existing group or legacy room by a seat that must be known.
///
/// With `admiral`, a call with no agent session and no seat named, from a terminal, is the
/// operator (`admiral` in legacy rooms, `general` in groups).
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
                if require_caller
                    && store
                        .read_compat()?
                        .seats()
                        .by_session(&session_id)?
                        .is_none()
                {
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
    let as_seat = named_seat(env, session.as_ref())?;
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
                        "session is not bound to an active seat in group `{group}`; if another \
                         session took its seat over, the group's colonel settles who holds it"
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

/// The seat passed with `--as`. `--as general` outside an agent session is the same as leaving it
/// out; the operator's names are refused everywhere else.
fn named_seat<'a>(env: &'a Env, session: Option<&SessionId>) -> Result<Option<&'a str>, Error> {
    match env.seat.as_deref() {
        Some(GENERAL) if session.is_none() => Ok(None),
        Some(seat @ (ADMIRAL | GENERAL)) => Err(ComposeError::ReservedSeat(seat.to_owned()).into()),
        Some("private") => Err(ComposeError::PrivateNoSeat.into()),
        seat => Ok(seat),
    }
}

fn resolve_target_store(
    env: &Env,
    session: Option<&SessionId>,
) -> Result<ResolvedTargetStore, Error> {
    for (raw, explicit_target) in [(&env.explicit_group, true), (&env.env_group, false)] {
        if let Some(raw) = raw {
            let text = raw
                .to_str()
                .ok_or_else(|| Error::from(ComposeError::InvalidRoom))?;
            return resolve_named_or_legacy(env, text, explicit_target);
        }
    }
    let home = open_existing_home(&formation_home(env)?)?;
    let group = if let Some(session_id) = session {
        session_group(home.as_ref(), session_id)?
    } else if env.is_operator() {
        Some(sole_active_group(home.as_ref())?)
    } else {
        None
    };
    match (home, group) {
        (Some(home), Some(group)) => Ok(ResolvedTargetStore::Home {
            home,
            group,
            explicit_target: false,
        }),
        _ => Err(ComposeError::GroupRequired.into()),
    }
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
        && let Some(store) = open_existing_home(&formation_home(env)?)?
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

pub(crate) fn compose_hook(env: &Env, session: &str) -> Result<Option<HomeHookContext>, Error> {
    let session = SessionId::try_new(session).map_err(ComposeError::from)?;
    let Some(home) = open_existing_home(&formation_home(env)?)? else {
        return Ok(None);
    };
    let Some(bound) = home.read()?.session_route(&session)? else {
        return Ok(None);
    };
    Ok(Some(HomeHookContext {
        home,
        group: bound.group_id,
        seat: bound.name,
        generation: bound.generation,
        session,
    }))
}

fn open_existing_home(home: &Path) -> Result<Option<HomeStore>, Error> {
    match HomeStore::open(home) {
        Ok(store) => Ok(Some(store)),
        Err(error) if error.kind() == Kind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// The agent session the call runs in, if any.
pub(crate) fn known_session(env: &Env) -> Result<Option<SessionId>, Error> {
    resolve_session(env)
}

fn resolve_session(env: &Env) -> Result<Option<SessionId>, Error> {
    let Some((_, _, raw)) = env.session_source() else {
        return Ok(None);
    };
    let text = raw
        .to_str()
        .ok_or_else(|| Error::from(ComposeError::InvalidSession(InvalidSessionId)))?;
    let session = SessionId::try_new(text).map_err(ComposeError::from)?;
    Ok(Some(session))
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
        return Ok(ResolvedRoom { path, record });
    }

    validate_identifier(raw, ComposeError::InvalidRoom)?;
    let path = rooms_dir(env)?.join(raw);
    Ok(ResolvedRoom {
        path,
        record: raw.to_owned(),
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
    eligible: impl Fn(&str) -> bool,
    run: impl FnOnce() -> Result<Vec<u8>, String>,
) -> Result<(String, String), Error> {
    // Require objects, not positional arrays that could impersonate a legacy seat.
    type ExtraFields = std::collections::BTreeMap<String, serde::de::IgnoredAny>;
    #[derive(serde::Deserialize)]
    struct List {
        items: Vec<RawGroup>,
        #[serde(flatten)]
        _extra: ExtraFields,
    }
    /// A list item as ordered fields, so its `id` can be read before any
    /// strict join-shape validation runs. Keeping the fields in order also
    /// preserves duplicate keys for the records that are validated.
    struct RawGroup {
        fields: Vec<(String, serde_json::Value)>,
    }
    impl<'de> serde::Deserialize<'de> for RawGroup {
        fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
        where
            D: serde::Deserializer<'de>,
        {
            struct Fields;
            impl<'de> serde::de::Visitor<'de> for Fields {
                type Value = RawGroup;

                fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                    formatter.write_str("a Scribe group object")
                }

                fn visit_map<A>(self, mut access: A) -> Result<RawGroup, A::Error>
                where
                    A: serde::de::MapAccess<'de>,
                {
                    let mut fields = Vec::new();
                    while let Some(key) = access.next_key::<String>()? {
                        fields.push((key, access.next_value()?));
                    }
                    Ok(RawGroup { fields })
                }
            }
            deserializer.deserialize_map(Fields)
        }
    }
    #[derive(serde::Deserialize)]
    struct Group {
        id: String,
        closed: Option<serde_json::Value>,
        seats: Vec<Seat>,
        #[serde(default)]
        seatless_join: bool,
        #[serde(flatten)]
        _extra: ExtraFields,
    }
    #[derive(serde::Deserialize)]
    struct Seat {
        name: String,
        transcripts: Vec<String>,
        #[serde(flatten)]
        _extra: ExtraFields,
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
    for item in list.items {
        let id = {
            let mut ids = item
                .fields
                .iter()
                .filter_map(|(key, value)| (key == "id").then_some(value));
            let Some(value) = ids.next() else {
                return Err(unavailable("missing group id".to_owned()));
            };
            let Some(id) = value.as_str() else {
                return Err(unavailable("invalid group id".to_owned()));
            };
            if ids.next().is_some() {
                return Err(unavailable("duplicate field `id`".to_owned()));
            }
            id.to_owned()
        };
        // Validate the strict join-shape fields only for eligible records,
        // so a malformed ineligible item cannot refuse a selected group's
        // named seat. Short joins can expose a placeholder label in a
        // transitional seat chain, so seatless records never match below.
        if !eligible(&id) {
            continue;
        }
        for key in ["closed", "seats", "seatless_join"] {
            if item.fields.iter().filter(|(name, _)| name == key).count() > 1 {
                return Err(unavailable(format!("duplicate field `{key}`")));
            }
        }
        let object: serde_json::Map<String, serde_json::Value> = item.fields.into_iter().collect();
        let group: Group = serde_json::from_value(serde_json::Value::Object(object))
            .map_err(|error| unavailable(error.to_string()))?;
        if group.seatless_join || group.closed.is_some() {
            continue;
        }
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

/// Open the bare active group `id` under `home`, for tests that need only a joined seat.
#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "fixture failures should panic")]
pub(crate) fn open_group(home: &Path, id: &str) -> GroupId {
    use formation_store::contract::{
        GROUP_FORMAT_VERSION, GroupIdentityRequest, OpenGroup, OpeningAttempt,
    };

    let group = GroupId::try_new(id).unwrap();
    let attempt = OpeningAttempt::try_new(format!("att-{id}")).unwrap();
    let _ = HomeStore::create(home)
        .unwrap()
        .open_group(&OpenGroup {
            format_version: GROUP_FORMAT_VERSION,
            opening_attempt: &attempt,
            identity: GroupIdentityRequest::Local(Some(&group)),
            title: None,
            actor: Some("0-colonel"),
            reason: "composition test",
            at: 100,
            affected_ids: &[],
            evidence_refs: &[],
        })
        .unwrap();
    group
}

/// Test seam: construct a hermetic [`Env`] without mutating process environment variables.
#[cfg(test)]
pub(crate) fn test_env(
    home: &Path,
    explicit_group: Option<&str>,
    env_group: Option<&str>,
    session: Option<&str>,
    terminal: bool,
) -> Env {
    Env {
        home: Some(home.as_os_str().to_owned()),
        explicit_group: explicit_group.map(OsString::from),
        env_group: env_group.map(OsString::from),
        codex_session: session.map(OsString::from),
        terminal,
        ..Env::default()
    }
}
