//! The `duty` app: reads the operator's `duty.toml` from the Formation home, validates it
//! offline and composes global and rank text by phase.
//!
//! The file is the only duty catalog; there is no database editor. Its text is inert: nothing
//! here executes an instruction or derives a grant, waiver or permission to message from it.
//! Reading it needs no group, session or database. [`load`] returns the exact text and its
//! SHA-256 digest so group opening can pin one complete, validated read.

mod file;

use cw_base::{Error, Kind};
use formation_store::scaffold;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

use crate::Env;
use crate::composition;
use crate::runtime::{self, App, AuditAction, Ctx, RoomAccess};

pub use file::{Duties, Instruction, Phase, PhaseDuty, Scope, Sourced, parse};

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

/// Duty commands. Each reads the file and changes nothing.
pub enum Command {
    /// Validate the whole file.
    Check,
    /// List every instruction by scope and phase.
    List,
    /// Show the text one scope receives by phase: `global` or a full rank name.
    Show(String),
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
/// `duty_missing` when there is no file; `invalid_duty` for a link, a non-file, a file writable by
/// group or other users, one over [`MAX_BYTES`], non-UTF-8 text or a schema violation.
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
    let entry = scaffold::inspect(path).map_err(|error| {
        let kind = error.kind();
        invalid(kind, error.to_string())
    })?;
    match entry {
        scaffold::Entry::Missing => Err(Error::new(
            Kind::NotFound,
            "duty_missing",
            std::io::Error::other(format!(
                "no duty file at {}; run `formation init` to create the example, or write one",
                path.display()
            )),
        )),
        scaffold::Entry::File { bytes, .. } if bytes.len() > MAX_BYTES => Err(invalid(
            Kind::Refused,
            format!(
                "refusing {}: it is larger than {MAX_BYTES} bytes",
                path.display()
            ),
        )),
        scaffold::Entry::File { bytes, .. } => Ok(bytes),
        scaffold::Entry::Link => Err(invalid(
            Kind::Refused,
            format!(
                "refusing {}: it is a symbolic link; replace the link with the file",
                path.display()
            ),
        )),
        scaffold::Entry::Dir | scaffold::Entry::Other => Err(invalid(
            Kind::Refused,
            format!("refusing {}: it is not a regular file", path.display()),
        )),
    }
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
