//! Seat procedure catalog, incarnation, phase run, attempt and handoff record shapes.

use serde::{Deserialize, Serialize};
use std::fmt::Write as _;

use super::roster::Role;

const SHA256_INIT: [u32; 8] = [
    0x6a09_e667,
    0xbb67_ae85,
    0x3c6e_f372,
    0xa54f_f53a,
    0x510e_527f,
    0x9b05_688c,
    0x1f83_d9ab,
    0x5be0_cd19,
];

const SHA256_ROUND: [u32; 64] = [
    0x428a_2f98,
    0x7137_4491,
    0xb5c0_fbcf,
    0xe9b5_dba5,
    0x3956_c25b,
    0x59f1_11f1,
    0x923f_82a4,
    0xab1c_5ed5,
    0xd807_aa98,
    0x1283_5b01,
    0x2431_85be,
    0x550c_7dc3,
    0x72be_5d74,
    0x80de_b1fe,
    0x9bdc_06a7,
    0xc19b_f174,
    0xe49b_69c1,
    0xefbe_4786,
    0x0fc1_9dc6,
    0x240c_a1cc,
    0x2de9_2c6f,
    0x4a74_84aa,
    0x5cb0_a9dc,
    0x76f9_88da,
    0x983e_5152,
    0xa831_c66d,
    0xb003_27c8,
    0xbf59_7fc7,
    0xc6e0_0bf3,
    0xd5a7_9147,
    0x06ca_6351,
    0x1429_2967,
    0x27b7_0a85,
    0x2e1b_2138,
    0x4d2c_6dfc,
    0x5338_0d13,
    0x650a_7354,
    0x766a_0abb,
    0x81c2_c92e,
    0x9272_2c85,
    0xa2bf_e8a1,
    0xa81a_664b,
    0xc24b_8b70,
    0xc76c_51a3,
    0xd192_e819,
    0xd699_0624,
    0xf40e_3585,
    0x106a_a070,
    0x19a4_c116,
    0x1e37_6c08,
    0x2748_774c,
    0x34b0_bcb5,
    0x391c_0cb3,
    0x4ed8_aa4a,
    0x5b9c_ca4f,
    0x682e_6ff3,
    0x748f_82ee,
    0x78a5_636f,
    0x84c8_7814,
    0x8cc7_0208,
    0x90be_fffa,
    0xa450_6ceb,
    0xbef9_a3f7,
    0xc671_78f2,
];

/// Shift phase that a procedure applies to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProcedurePhase {
    /// Obligations checked when joining or starting a seat incarnation.
    Start,
    /// Obligations checked before closing the shift.
    Close,
}

impl ProcedurePhase {
    /// Parse a stored or wire phase token.
    pub fn from_wire(value: &str) -> Option<Self> {
        match value {
            "start" => Some(Self::Start),
            "close" => Some(Self::Close),
            _ => None,
        }
    }

    /// Stable wire token for this phase.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Close => "close",
        }
    }
}

/// Resolution scope for a procedure binding.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProcedureScope {
    /// One obligation per seat with a distinguished null workspace.
    Seat,
    /// One obligation per explicitly assigned workspace on the roster seat.
    AssignedWorkspaces,
}

impl ProcedureScope {
    /// Parse a stored or wire scope token.
    pub fn from_wire(value: &str) -> Option<Self> {
        match value {
            "seat" => Some(Self::Seat),
            "assigned_workspaces" => Some(Self::AssignedWorkspaces),
            _ => None,
        }
    }

    /// Stable wire token for this scope.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Seat => "seat",
            Self::AssignedWorkspaces => "assigned_workspaces",
        }
    }
}

/// Trust boundary required to satisfy a procedure step.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProcedureEvidenceMode {
    /// Authenticated claimant records a self-reported claim.
    SelfReport,
    /// A registered independent reader observes the scoped target.
    IndependentReader,
    /// A named authenticated reviewer distinct from the claimant reviews scoped evidence.
    PeerReview,
}

impl ProcedureEvidenceMode {
    /// Parse a stored or wire evidence mode token.
    pub fn from_wire(value: &str) -> Option<Self> {
        match value {
            "self_report" => Some(Self::SelfReport),
            "independent_reader" => Some(Self::IndependentReader),
            "peer_review" => Some(Self::PeerReview),
            _ => None,
        }
    }

    /// Stable wire token for this evidence mode.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::SelfReport => "self_report",
            Self::IndependentReader => "independent_reader",
            Self::PeerReview => "peer_review",
        }
    }
}

/// Outcome recorded on an append-only procedure evidence attempt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProcedureAttemptStatus {
    /// Satisfies a `self_report` requirement; never relabeled `verified`.
    Reported,
    /// Satisfies an `independent_reader` or `peer_review` requirement.
    Verified,
    /// Step cannot proceed because a prerequisite or assignment is blocked.
    Blocked,
    /// Explicit exception recorded with actor and reason, not completion.
    Waived,
    /// Source could not be read or accessed.
    Unreadable,
    /// Prior observation is no longer fresh.
    Stale,
    /// Observation covered only part of the required scope.
    Partial,
}

impl ProcedureAttemptStatus {
    /// Parse a stored or wire attempt status token.
    pub fn from_wire(value: &str) -> Option<Self> {
        match value {
            "reported" => Some(Self::Reported),
            "verified" => Some(Self::Verified),
            "blocked" => Some(Self::Blocked),
            "waived" => Some(Self::Waived),
            "unreadable" => Some(Self::Unreadable),
            "stale" => Some(Self::Stale),
            "partial" => Some(Self::Partial),
            _ => None,
        }
    }

    /// Stable wire token for this attempt status.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Reported => "reported",
            Self::Verified => "verified",
            Self::Blocked => "blocked",
            Self::Waived => "waived",
            Self::Unreadable => "unreadable",
            Self::Stale => "stale",
            Self::Partial => "partial",
        }
    }
}

/// Lifecycle state of a seat incarnation's procedure phase run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProcedurePhaseState {
    /// Phase is open and recomputed against the room's active procedure catalog.
    Open,
    /// Phase closed cleanly with every obligation satisfied and pinned to a catalog revision.
    Complete,
    /// Phase closed with unresolved obligations and an explicit recorded handoff.
    Incomplete,
    /// Role and phase had no procedure steps; distinct from `complete`.
    NoSteps,
}

impl ProcedurePhaseState {
    /// Parse a stored or wire phase state token.
    pub fn from_wire(value: &str) -> Option<Self> {
        match value {
            "open" => Some(Self::Open),
            "complete" => Some(Self::Complete),
            "incomplete" => Some(Self::Incomplete),
            "no_steps" => Some(Self::NoSteps),
            _ => None,
        }
    }

    /// Stable wire token for this phase state.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Complete => "complete",
            Self::Incomplete => "incomplete",
            Self::NoSteps => "no_steps",
        }
    }
}

/// Normalized input for one procedure step definition in a house catalog.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcedureStepInput {
    /// Stable step identifier.
    pub id: String,
    /// Human-readable step instructions (never executable code).
    pub instructions: String,
    /// Trust boundary required to satisfy the step.
    pub evidence: ProcedureEvidenceMode,
    /// Registered reader identifier when `evidence` is `independent_reader`.
    pub reader: Option<String>,
}

impl ProcedureStepInput {
    /// Deterministic SHA-256 content revision hash for this normalized step definition.
    pub fn revision(&self) -> String {
        step_revision(
            &self.id,
            &self.instructions,
            self.evidence,
            self.reader.as_deref(),
        )
    }
}

/// Immutable normalized definition persisted behind one `(id, revision)` pair.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcedureStepDef {
    /// Stable step identifier.
    pub id: String,
    /// Deterministic content revision hash.
    pub revision: String,
    /// Human-readable step instructions.
    pub instructions: String,
    /// Trust boundary required to satisfy the step.
    pub evidence: ProcedureEvidenceMode,
    /// Registered reader identifier when `evidence` is `independent_reader`.
    pub reader: Option<String>,
    /// Seat that first persisted this revision, if known.
    pub entered_by: Option<String>,
    /// Unix seconds when this revision was first persisted.
    pub entered_at: i64,
}

/// Stored catalog-step placement (active or retired) joined with its immutable definition.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcedureStepRecord {
    /// Monotonic row sequence within the room.
    pub seq: i64,
    /// Catalog revision that activated this placement.
    pub catalog_revision: i64,
    /// Zero-based order within that catalog revision.
    pub position: usize,
    /// Stable step identifier.
    pub id: String,
    /// Deterministic content revision hash.
    pub revision: String,
    /// Human-readable step instructions.
    pub instructions: String,
    /// Trust boundary required to satisfy the step.
    pub evidence: ProcedureEvidenceMode,
    /// Registered reader identifier when `evidence` is `independent_reader`.
    pub reader: Option<String>,
    /// Seat that entered this step revision, if known.
    pub entered_by: Option<String>,
    /// Unix seconds when this step revision was first persisted.
    pub entered_at: i64,
    /// Unix seconds when this placement was retired, if retired.
    pub retired_at: Option<i64>,
    /// Seat that retired this placement, if retired.
    pub retired_by: Option<String>,
}

/// One step reference pinned to a concrete step revision inside a procedure binding.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcedureStepRef {
    /// Stable step identifier.
    pub step_id: String,
    /// Deterministic content revision hash pinned for that step.
    pub step_revision: String,
}

/// Normalized input for one role/phase/scope procedure binding in a house catalog.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcedureBindingInput {
    /// Roster role bound by this procedure.
    pub role: Role,
    /// Shift phase (`start` or `close`).
    pub phase: ProcedurePhase,
    /// Scope (`seat` or `assigned_workspaces`).
    pub scope: ProcedureScope,
    /// Ordered, non-empty list of shared step IDs.
    pub steps: Vec<String>,
}

/// Stored procedure binding (active or retired) with pinned step revisions.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcedureBindingRecord {
    /// Monotonic row sequence within the room.
    pub seq: i64,
    /// Catalog revision that activated this binding.
    pub catalog_revision: i64,
    /// Zero-based order within that catalog revision.
    pub position: usize,
    /// Roster role bound by this procedure.
    pub role: Role,
    /// Shift phase (`start` or `close`).
    pub phase: ProcedurePhase,
    /// Scope (`seat` or `assigned_workspaces`).
    pub scope: ProcedureScope,
    /// Ordered step references pinned to the catalog revision's step hashes.
    pub steps: Vec<ProcedureStepRef>,
    /// Seat that loaded this binding, if known.
    pub entered_by: Option<String>,
    /// Unix seconds when loaded.
    pub entered_at: i64,
    /// Unix seconds when retired, if retired.
    pub retired_at: Option<i64>,
    /// Seat that retired this binding, if retired.
    pub retired_by: Option<String>,
}

/// Metadata for one loaded procedure catalog revision in a room.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcedureCatalogRevision {
    /// Monotonic catalog revision number within the room (1-based).
    pub revision: i64,
    /// House catalog format version (e.g. `3`).
    pub catalog_version: u32,
    /// Deterministic SHA-256 hash of the normalized procedure steps and bindings.
    pub content_hash: String,
    /// Seat that loaded this catalog revision, if known.
    pub loaded_by: Option<String>,
    /// Unix seconds when loaded.
    pub loaded_at: i64,
    /// Sub-second nanoseconds (`0..1_000_000_000`) when loaded.
    pub loaded_at_ns: i64,
}

/// Parameters for atomically replacing the room's active procedure catalog.
pub struct ProcedureCatalogUpdate<'a> {
    /// House catalog format version (e.g. `3`).
    pub catalog_version: u32,
    /// Ordered normalized step definitions.
    pub steps: &'a [ProcedureStepInput],
    /// Ordered normalized procedure bindings.
    pub bindings: &'a [ProcedureBindingInput],
    /// Seat that loaded the catalog, or `None` outside a session.
    pub loaded_by: Option<&'a str>,
    /// Unix seconds when loaded.
    pub loaded_at: i64,
    /// Sub-second nanoseconds (`0..1_000_000_000`) when loaded.
    pub loaded_at_ns: i64,
}

/// Summary returned after replacing the room's active procedure catalog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcedureCatalogReplaceResult {
    /// Newly assigned monotonic room catalog revision.
    pub catalog_revision: i64,
    /// Deterministic SHA-256 hash of the normalized catalog content.
    pub content_hash: String,
    /// Number of previously active steps retired by this replacement.
    pub steps_replaced: usize,
    /// Number of previously active bindings retired by this replacement.
    pub bindings_replaced: usize,
}

/// One seat occupancy incarnation (active or replaced).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeatIncarnation {
    /// Seat name.
    pub seat: String,
    /// Per-seat 1-based monotonic incarnation number.
    pub incarnation: i64,
    /// Bound authenticated session identifier, if any.
    pub session_id: Option<String>,
    /// Seat or actor that opened this incarnation, if known.
    pub opened_by: Option<String>,
    /// Unix seconds when opened.
    pub opened_at: i64,
    /// Unix seconds when replaced by a newer occupant, if replaced.
    pub replaced_at: Option<i64>,
    /// Seat or actor that replaced this incarnation, if replaced.
    pub replaced_by: Option<String>,
}

/// One seat incarnation's procedure phase run, including any historical pinned catalog revision.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcedurePhaseRun {
    /// Seat name.
    pub seat: String,
    /// Per-seat incarnation number.
    pub incarnation: i64,
    /// Phase (`start` or `close`).
    pub phase: ProcedurePhase,
    /// Lifecycle state (`open`, `complete`, `incomplete`, `no_steps`).
    pub state: ProcedurePhaseState,
    /// Unix seconds when opened.
    pub opened_at: i64,
    /// Seat or actor that opened the phase run, if known.
    pub opened_by: Option<String>,
    /// Unix seconds when closed and pinned, if closed.
    pub closed_at: Option<i64>,
    /// Seat or actor that closed the phase run, if closed.
    pub closed_by: Option<String>,
    /// Historical catalog revision pinned at close time, if any.
    pub pinned_catalog_revision: Option<i64>,
    /// Snapshot of assigned workspaces pinned at close time.
    pub pinned_workspaces: Vec<String>,
}

/// Parameters for closing and pinning a procedure phase run.
pub struct CloseProcedurePhase<'a> {
    /// Seat name.
    pub seat: &'a str,
    /// Per-seat incarnation number.
    pub incarnation: i64,
    /// Phase (`start` or `close`).
    pub phase: ProcedurePhase,
    /// Terminal phase state (`complete`, `incomplete`, or `no_steps`).
    pub state: ProcedurePhaseState,
    /// Historical catalog revision to pin, or `None` when closing `no_steps` without a catalog.
    pub pinned_catalog_revision: Option<i64>,
    /// Snapshot of assigned workspaces to pin for this historical phase.
    pub pinned_workspaces: &'a [String],
    /// Seat or actor closing the phase, if known.
    pub closed_by: Option<&'a str>,
    /// Unix seconds when closed.
    pub closed_at: i64,
}

/// Parameters for appending one immutable procedure evidence attempt.
pub struct NewProcedureAttempt<'a> {
    /// Seat name.
    pub seat: &'a str,
    /// Per-seat incarnation number.
    pub incarnation: i64,
    /// Phase (`start` or `close`).
    pub phase: ProcedurePhase,
    /// Assigned workspace name, or `None` for the distinguished `seat`-scope sentinel.
    pub workspace: Option<&'a str>,
    /// Step identifier.
    pub step_id: &'a str,
    /// Immutable step revision hash bound to this attempt.
    pub step_revision: &'a str,
    /// Recorded outcome status.
    pub status: ProcedureAttemptStatus,
    /// Authenticated claimant or actor submitting the attempt.
    pub actor: &'a str,
    /// Registered reader identifier when produced by an independent reader.
    pub reader: Option<&'a str>,
    /// Named reviewer distinct from the claimant when produced by peer review.
    pub reviewer: Option<&'a str>,
    /// Observed target identifier (for example workspace, repository or run).
    pub observed_target: Option<&'a str>,
    /// Observed revision or commit identifier at observation time.
    pub observed_revision: Option<&'a str>,
    /// Reference to audit evidence or artifact.
    pub evidence_ref: Option<&'a str>,
    /// Reason or note (for example waiver, blocked, unreadable or partial detail).
    pub reason: Option<&'a str>,
    /// Unix seconds when recorded.
    pub recorded_at: i64,
    /// Sub-second nanoseconds (`0..1_000_000_000`) when recorded.
    pub recorded_at_ns: i64,
}

/// One stored append-only procedure evidence attempt.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcedureAttemptRecord {
    /// Monotonic row sequence within the room.
    pub seq: i64,
    /// Seat name.
    pub seat: String,
    /// Per-seat incarnation number.
    pub incarnation: i64,
    /// Phase (`start` or `close`).
    pub phase: ProcedurePhase,
    /// Assigned workspace name, or `None` for the `seat`-scope sentinel.
    pub workspace: Option<String>,
    /// Step identifier.
    pub step_id: String,
    /// Immutable step revision hash bound to this attempt.
    pub step_revision: String,
    /// One-based retry counter within
    /// `(seat, incarnation, phase, workspace, step_id, step_revision)`.
    pub attempt: i64,
    /// Recorded outcome status.
    pub status: ProcedureAttemptStatus,
    /// Authenticated claimant or actor.
    pub actor: String,
    /// Registered reader provenance, if any.
    pub reader: Option<String>,
    /// Named reviewer provenance, if any.
    pub reviewer: Option<String>,
    /// Observed target identifier, if any.
    pub observed_target: Option<String>,
    /// Observed target revision, if any.
    pub observed_revision: Option<String>,
    /// Reference to audit evidence, if any.
    pub evidence_ref: Option<String>,
    /// Reason or note, if any.
    pub reason: Option<String>,
    /// Unix seconds when recorded.
    pub recorded_at: i64,
    /// Sub-second nanoseconds (`0..1_000_000_000`) when recorded.
    pub recorded_at_ns: i64,
}

/// One unresolved procedure item carried in an incomplete-close handoff.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcedureHandoffItem {
    /// Seat owning the unresolved obligation.
    pub seat: String,
    /// Incarnation number, or `None` when the seat never joined.
    pub incarnation: Option<i64>,
    /// Phase (`start` or `close`).
    pub phase: ProcedurePhase,
    /// Assigned workspace name, or `None` for `seat` scope.
    pub workspace: Option<String>,
    /// Step identifier.
    pub step_id: String,
    /// Step revision hash, if resolved.
    pub step_revision: Option<String>,
    /// Observed unresolved state (for example `absent`, `not_started`, `waived`, `unreadable`).
    pub status: String,
    /// Concrete next action for this unresolved item.
    pub next_action: String,
}

/// Parameters for recording an incomplete-close handoff.
pub struct NewProcedureHandoff<'a> {
    /// Named handoff owner responsible for follow-up.
    pub owner: &'a str,
    /// Explicit reason for choosing incomplete close.
    pub reason: &'a str,
    /// Every unresolved obligation item and its next action.
    pub unresolved_items: &'a [ProcedureHandoffItem],
    /// Ordered follow-up next actions for the next shift.
    pub next_actions: &'a [String],
    /// Authenticated actor that recorded the handoff.
    pub recorded_by: &'a str,
    /// Unix seconds when recorded.
    pub recorded_at: i64,
    /// Sub-second nanoseconds (`0..1_000_000_000`) when recorded.
    pub recorded_at_ns: i64,
}

/// Stored incomplete-close handoff retained for status and the next shift.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcedureHandoffRecord {
    /// Monotonic row sequence within the room.
    pub seq: i64,
    /// Named handoff owner.
    pub owner: String,
    /// Explicit reason for incomplete close.
    pub reason: String,
    /// Every unresolved item recorded at close time.
    pub unresolved_items: Vec<ProcedureHandoffItem>,
    /// Ordered next actions recorded at close time.
    pub next_actions: Vec<String>,
    /// Authenticated actor that recorded the handoff.
    pub recorded_by: String,
    /// Unix seconds when recorded.
    pub recorded_at: i64,
    /// Sub-second nanoseconds (`0..1_000_000_000`) when recorded.
    pub recorded_at_ns: i64,
}

/// Compute the deterministic SHA-256 content revision hash for one normalized procedure step.
pub fn step_revision(
    id: &str,
    instructions: &str,
    evidence: ProcedureEvidenceMode,
    reader: Option<&str>,
) -> String {
    let mut payload = Vec::new();
    push_frame(&mut payload, b"formation-procedure-step-v1");
    push_frame(&mut payload, id.as_bytes());
    push_frame(&mut payload, evidence.as_str().as_bytes());
    match reader {
        Some(value) => {
            payload.push(1);
            push_frame(&mut payload, value.as_bytes());
        }
        None => payload.push(0),
    }
    push_frame(&mut payload, instructions.as_bytes());
    format!("sha256:{}", sha256_hex(&payload))
}

/// Compute the deterministic SHA-256 content hash for a normalized procedure catalog section.
pub fn catalog_content_hash(
    steps: &[ProcedureStepInput],
    bindings: &[ProcedureBindingInput],
) -> String {
    let mut payload = Vec::new();
    push_frame(&mut payload, b"formation-procedure-catalog-v1");
    push_len(&mut payload, steps.len());
    for step in steps {
        push_frame(&mut payload, step.id.as_bytes());
        push_frame(&mut payload, step.revision().as_bytes());
    }
    push_len(&mut payload, bindings.len());
    for binding in bindings {
        push_frame(&mut payload, binding.role.as_str().as_bytes());
        push_frame(&mut payload, binding.phase.as_str().as_bytes());
        push_frame(&mut payload, binding.scope.as_str().as_bytes());
        push_len(&mut payload, binding.steps.len());
        for step_id in &binding.steps {
            push_frame(&mut payload, step_id.as_bytes());
        }
    }
    format!("sha256:{}", sha256_hex(&payload))
}

fn push_len(buf: &mut Vec<u8>, len: usize) {
    let count = u64::try_from(len).unwrap_or(u64::MAX);
    buf.extend_from_slice(&count.to_be_bytes());
}

fn push_frame(buf: &mut Vec<u8>, bytes: &[u8]) {
    push_len(buf, bytes.len());
    buf.extend_from_slice(bytes);
}

fn sha256_hex(data: &[u8]) -> String {
    let digest = sha256(data);
    let mut out = String::with_capacity(64);
    for byte in digest {
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

fn sha256(data: &[u8]) -> [u8; 32] {
    let mut state = SHA256_INIT;
    let bit_len = u64::try_from(data.len())
        .unwrap_or(u64::MAX)
        .wrapping_mul(8);

    let full_blocks = data.len() / 64;
    for block_idx in 0..full_blocks {
        let start = block_idx * 64;
        compress(&mut state, &data[start..start + 64]);
    }

    let rem = &data[full_blocks * 64..];
    let mut pad = [0u8; 128];
    pad[..rem.len()].copy_from_slice(rem);
    pad[rem.len()] = 0x80;
    let pad_len = if rem.len() < 56 { 64 } else { 128 };
    pad[pad_len - 8..pad_len].copy_from_slice(&bit_len.to_be_bytes());

    compress(&mut state, &pad[..64]);
    if pad_len == 128 {
        compress(&mut state, &pad[64..128]);
    }

    let mut out = [0u8; 32];
    for (idx, word) in state.iter().enumerate() {
        out[idx * 4..(idx + 1) * 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

fn compress(state: &mut [u32; 8], block: &[u8]) {
    let mut words = [0u32; 64];
    for (idx, slot) in words.iter_mut().enumerate().take(16) {
        let offset = idx * 4;
        *slot = u32::from_be_bytes([
            block[offset],
            block[offset + 1],
            block[offset + 2],
            block[offset + 3],
        ]);
    }
    for idx in 16..64 {
        let word15 = words[idx - 15];
        let word2 = words[idx - 2];
        let sig0 = word15.rotate_right(7) ^ word15.rotate_right(18) ^ (word15 >> 3);
        let sig1 = word2.rotate_right(17) ^ word2.rotate_right(19) ^ (word2 >> 10);
        words[idx] = words[idx - 16]
            .wrapping_add(sig0)
            .wrapping_add(words[idx - 7])
            .wrapping_add(sig1);
    }

    let [
        mut va,
        mut vb,
        mut vc,
        mut vd,
        mut ve,
        mut vf,
        mut vg,
        mut vh,
    ] = *state;
    for idx in 0..64 {
        let sum1 = ve.rotate_right(6) ^ ve.rotate_right(11) ^ ve.rotate_right(25);
        let choose = (ve & vf) ^ ((!ve) & vg);
        let temp1 = vh
            .wrapping_add(sum1)
            .wrapping_add(choose)
            .wrapping_add(SHA256_ROUND[idx])
            .wrapping_add(words[idx]);
        let sum0 = va.rotate_right(2) ^ va.rotate_right(13) ^ va.rotate_right(22);
        let majority = (va & vb) ^ (va & vc) ^ (vb & vc);
        let temp2 = sum0.wrapping_add(majority);

        vh = vg;
        vg = vf;
        vf = ve;
        ve = vd.wrapping_add(temp1);
        vd = vc;
        vc = vb;
        vb = va;
        va = temp1.wrapping_add(temp2);
    }

    state[0] = state[0].wrapping_add(va);
    state[1] = state[1].wrapping_add(vb);
    state[2] = state[2].wrapping_add(vc);
    state[3] = state[3].wrapping_add(vd);
    state[4] = state[4].wrapping_add(ve);
    state[5] = state[5].wrapping_add(vf);
    state[6] = state[6].wrapping_add(vg);
    state[7] = state[7].wrapping_add(vh);
}

#[cfg(test)]
mod tests {
    use super::{ProcedureEvidenceMode, ProcedureStepInput, sha256_hex};

    #[test]
    fn sha256_matches_fips_180_4_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

    #[test]
    fn step_revision_changes_on_any_semantic_field() {
        let base = ProcedureStepInput {
            id: "inspect-workspace".to_owned(),
            instructions: "Inspect the workspace.".to_owned(),
            evidence: ProcedureEvidenceMode::IndependentReader,
            reader: Some("workspace-health".to_owned()),
        };
        let same = base.clone();
        assert_eq!(base.revision(), same.revision());
        assert!(base.revision().starts_with("sha256:"));
        assert_eq!(base.revision().len(), "sha256:".len() + 64);

        let diff_instructions = ProcedureStepInput {
            instructions: "Inspect the assigned workspace.".to_owned(),
            ..base.clone()
        };
        assert_ne!(base.revision(), diff_instructions.revision());

        let diff_reader = ProcedureStepInput {
            reader: Some("other-reader".to_owned()),
            ..base.clone()
        };
        assert_ne!(base.revision(), diff_reader.revision());

        let diff_evidence = ProcedureStepInput {
            evidence: ProcedureEvidenceMode::SelfReport,
            reader: None,
            ..base.clone()
        };
        assert_ne!(base.revision(), diff_evidence.revision());
    }
}
