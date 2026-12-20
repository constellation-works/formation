//! The `duty` app: reads the operator's `duty.toml` from the Formation home, validates it
//! offline and composes global and rank text by phase.
//!
//! The file is the only duty catalog; there is no database editor. Its text is inert: nothing
//! here executes an instruction or derives a grant, waiver or permission to message from it.
//! Reading it needs no group, session or database. [`load`] returns the exact text and its
//! SHA-256 digest so group opening can pin one complete, validated read.

mod assigned;
mod file;

use cw_base::{Error, Kind};
use formation_store::scaffold;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

use crate::Env;
use crate::composition;
use crate::runtime::{self, App, AuditAction, Ctx, RoomAccess};

pub use assigned::{Assignment, Change};
pub use file::{Duties, Instruction, Phase, PhaseDuty, Scope, Sourced, parse};
pub use formation_store::contract::duty::Action;

/// Largest `duty.toml` read.
pub const MAX_BYTES: usize = 64 * 1024;

/// One complete, validated read of `duty.toml`: what group opening pins.
#[derive(Clone, Debug)]
pub struct DutyFile {
    /// Where it was read.
    pub path: PathBuf,
    /// The exact text read, byte for byte.
    pub text: String,
    /// `sha256:` and the lowercase hex SHA-256 of [`Self::text`].
    pub digest: String,
    /// The validated tables.
    pub duties: Duties,
}

/// Offline catalog and group-scoped assignment commands.
pub enum Command {
    /// Validate the whole file.
    Check,
    /// List every instruction by scope and phase.
    List,
    /// Show the text one scope receives by phase: `global` or a full rank name.
    Show(String),
    /// Read one or all assigned seats.
    Assigned(Option<String>),
    /// Append an event against a current assignment.
    Record(Change),
}

/// What `duty check` reports.
#[derive(Debug, serde::Serialize)]
pub struct Check {
    /// Where the file was read.
    pub path: PathBuf,
    /// `sha256:` and the hex digest of the exact text.
    pub digest: String,
    /// The exact text, for pinning.
    pub text: String,
    /// Bytes read.
    pub size: usize,
    /// Tables defined, `global` first.
    pub scopes: Vec<Scope>,
    /// Non-blank instructions.
    pub instructions: usize,
    /// Always `false`: duty text grants no authority, waiver or route.
    pub grants_authority: bool,
}

/// What `duty list` reports.
#[derive(Debug, serde::Serialize)]
pub struct Listing {
    /// Where the file was read.
    pub path: PathBuf,
    /// `sha256:` and the hex digest of the exact text.
    pub digest: String,
    /// Every non-blank instruction, by scope and phase.
    pub instructions: Vec<Instruction>,
    /// Always `false`: duty text grants no authority, waiver or route.
    pub grants_authority: bool,
}

/// What `duty show` reports.
#[derive(Debug, serde::Serialize)]
pub struct View {
    /// The scope shown.
    pub scope: Scope,
    /// Where the file was read.
    pub path: PathBuf,
    /// `sha256:` and the hex digest of the exact text.
    pub digest: String,
    /// The composed text for each phase.
    pub phases: Vec<PhaseDuty>,
    /// Always `false`: duty text grants no authority, waiver or route.
    pub grants_authority: bool,
}

/// A successful duty command.
pub enum Outcome {
    /// The file is valid.
    Checked(Check),
    /// Every instruction.
    Listed(Listing),
    /// One scope's composed text.
    Shown(View),
    /// Frozen assignments and evidence history.
    Assigned(Vec<Assignment>),
    /// Committed event.
    Recorded(formation_store::contract::duty::Event),
}

struct DutyApp;

impl App for DutyApp {
    type Command = Command;

    type Outcome = Outcome;

    fn room_access(_: &Command) -> RoomAccess<'_> {
        RoomAccess::None
    }

    fn audit(_: &Command) -> Option<AuditAction> {
        None
    }

    fn run(ctx: &Ctx<'_>, cmd: Command) -> Result<Outcome, Error> {
        match cmd {
            Command::Assigned(seat) => assigned::read(ctx, seat.as_deref()).map(Outcome::Assigned),
            Command::Record(change) => assigned::record(ctx, change).map(Outcome::Recorded),
            Command::Check => {
                let file = load(ctx.env)?;
                let size = file.text.len();
                let scopes = file.duties.scopes();
                let instructions = file.duties.instructions().len();
                Ok(Outcome::Checked(Check {
                    path: file.path,
                    digest: file.digest,
                    text: file.text,
                    size,
                    scopes,
                    instructions,
                    grants_authority: false,
                }))
            }
            Command::List => {
                let file = load(ctx.env)?;
                Ok(Outcome::Listed(Listing {
                    path: file.path,
                    digest: file.digest,
                    instructions: file.duties.instructions(),
                    grants_authority: false,
                }))
            }
            Command::Show(name) => {
                let scope = Scope::parse(&name).ok_or_else(|| unknown_scope(&name))?;
                let file = load(ctx.env)?;
                Ok(Outcome::Shown(View {
                    scope,
                    path: file.path,
                    digest: file.digest,
                    phases: file.duties.assigned(scope),
                    grants_authority: false,
                }))
            }
        }
    }
}

/// Run through the shared execution boundary.
pub fn exec<R>(env: &Env, cmd: Command, finish: impl FnOnce(Result<Outcome, Error>) -> R) -> R {
    runtime::exec::<DutyApp, R>(env, cmd, finish)
}

/// Read and validate the Formation home's `duty.toml` in one read, returning the exact text and
/// its digest. A missing or invalid file is an error and nothing is created.
///
/// # Errors
/// `duty_missing` when there is no Formation home or `duty.toml`; `invalid_duty` for a
/// symlinked, non-directory, foreign-owned or group/other-writable Formation home, a symlinked,
/// non-regular, foreign-owned or group/other-writable file, one over [`MAX_BYTES`], non-UTF-8
/// text or a schema violation.
pub fn load(env: &Env) -> Result<DutyFile, Error> {
    let path = composition::duty_file(env)?;
    let bytes = read(&path)?;
    let text = String::from_utf8(bytes).map_err(|_| {
        invalid(
            Kind::Config,
            format!("{} is not UTF-8 text", path.display()),
        )
    })?;
    let duties = file::parse(&text).map_err(|error| {
        invalid(
            Kind::Config,
            format!(
                "invalid duty file {}: {}",
                path.display(),
                error.to_string().trim_end()
            ),
        )
    })?;
    let digest = digest(text.as_bytes());
    Ok(DutyFile {
        path,
        text,
        digest,
        duties,
    })
}

/// `sha256:` and the lowercase hex SHA-256 of `bytes`.
#[must_use]
pub fn digest(bytes: &[u8]) -> String {
    let hex: String = Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("sha256:{hex}")
}

fn read(path: &Path) -> Result<Vec<u8>, Error> {
    let cap = u64::try_from(MAX_BYTES).unwrap_or(u64::MAX);
    let Some(bytes) = scaffold::read_owned(path, cap).map_err(|error| {
        let kind = error.kind();
        invalid(kind, error.to_string())
    })?
    else {
        return Err(Error::new(
            Kind::NotFound,
            "duty_missing",
            std::io::Error::other(format!(
                "no duty file at {}; run `formation init` to create the example, or write one",
                path.display()
            )),
        ));
    };
    Ok(bytes)
}

fn invalid(kind: Kind, message: String) -> Error {
    Error::new(kind, "invalid_duty", std::io::Error::other(message))
}

fn unknown_scope(name: &str) -> Error {
    Error::new(
        Kind::Usage,
        "unknown_scope",
        std::io::Error::other(format!(
            "unknown duty scope {name:?}; expected one of: {}",
            Scope::names_list()
        )),
    )
}
