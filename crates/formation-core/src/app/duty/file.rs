//! Pure parsing and composition of `duty.toml`: one required `global` table and optional rank
//! tables, each with optional `starting`, `during` and `closing` text.

use formation_store::contract::roster::Rank;
use serde::{Deserialize, Serialize, Serializer};

use crate::app::roster::catalog;

/// A duty phase. Every scope uses the same three names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    /// When a seat starts its shift.
    Starting,
    /// While the seat works.
    During,
    /// Before the seat closes or retires.
    Closing,
}

impl Phase {
    /// Every phase in shift order.
    pub const ALL: [Self; 3] = [Self::Starting, Self::During, Self::Closing];

    /// The phase name used in `duty.toml` and output.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Starting => "starting",
            Self::During => "during",
            Self::Closing => "closing",
        }
    }
}

/// Where a duty instruction comes from: the shared `global` table or one rank's table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// `[duty.global]`, applied once to every rank.
    Global,
    /// `[duty.<rank>]`, added after the global text for that rank.
    Rank(Rank),
}

impl Scope {
    /// Parse `global` or a full rank name.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        if name == "global" {
            return Some(Self::Global);
        }
        catalog::rank(name).map(|definition| Self::Rank(definition.rank))
    }

    /// Every scope name `duty.toml` accepts, in file order.
    #[must_use]
    pub fn names_list() -> String {
        std::iter::once("global")
            .chain(catalog::ranks().iter().map(|rank| rank.name))
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// The scope's table name in `duty.toml`.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Global => "global",
            Self::Rank(rank) => catalog::rank_of(rank).name,
        }
    }
}

impl Serialize for Scope {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.name())
    }
}

/// One non-blank instruction as written in the file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Instruction {
    /// The table it came from.
    pub scope: Scope,
    /// The phase it applies to.
    pub phase: Phase,
    /// The text exactly as written. It is inert: never executed and never a grant.
    pub text: String,
}

/// Instructions from one source for one phase.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Sourced {
    /// The table it came from.
    pub scope: Scope,
    /// The text exactly as written.
    pub text: String,
}

/// The composed text for one phase: global first, then the rank addition.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PhaseDuty {
    /// The phase.
    pub phase: Phase,
    /// Global text, then rank text; blank or absent text adds nothing.
    pub instructions: Vec<Sourced>,
}

/// A validated `duty.toml`: the global table and every rank table it defines.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Duties {
    tables: Vec<(Scope, [Option<String>; 3])>,
}

impl Duties {
    /// The scopes the file defines, `global` first, then ranks in hierarchy order.
    #[must_use]
    pub fn scopes(&self) -> Vec<Scope> {
        self.tables.iter().map(|(scope, _)| *scope).collect()
    }

    /// Every non-blank instruction, by scope and then phase.
    #[must_use]
    pub fn instructions(&self) -> Vec<Instruction> {
        self.tables
            .iter()
            .flat_map(|(scope, texts)| {
                Phase::ALL
                    .into_iter()
                    .zip(texts)
                    .filter_map(|(phase, text)| {
                        text.as_ref().map(|text| Instruction {
                            scope: *scope,
                            phase,
                            text: text.clone(),
                        })
                    })
            })
            .collect()
    }

    /// The text a scope receives in each phase. `global` gets the shared text only; a rank gets
    /// the shared text once, then its own addition. A blank rank field never removes the global
    /// instruction.
    #[must_use]
    pub fn assigned(&self, scope: Scope) -> Vec<PhaseDuty> {
        let sources: Vec<Scope> = match scope {
            Scope::Global => vec![Scope::Global],
            Scope::Rank(_) => vec![Scope::Global, scope],
        };
        Phase::ALL
            .into_iter()
            .enumerate()
            .map(|(index, phase)| PhaseDuty {
                phase,
                instructions: sources
                    .iter()
                    .filter_map(|source| {
                        let (_, texts) = self.tables.iter().find(|(table, _)| table == source)?;
                        texts[index].as_ref().map(|text| Sourced {
                            scope: *source,
                            text: text.clone(),
                        })
                    })
                    .collect(),
            })
            .collect()
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    duty: Tables,
}

/// Field order matches [`Rank::ALL`] so error messages list ranks in hierarchy order.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Tables {
    global: Texts,
    general: Option<Texts>,
    colonel: Option<Texts>,
    major: Option<Texts>,
    captain: Option<Texts>,
    lieutenant: Option<Texts>,
    sergeant: Option<Texts>,
    private: Option<Texts>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Texts {
    starting: Option<String>,
    during: Option<String>,
    closing: Option<String>,
}

impl Texts {
    fn into_phases(self) -> [Option<String>; 3] {
        [self.starting, self.during, self.closing].map(|text| text.filter(|text| !blank(text)))
    }
}

fn blank(text: &str) -> bool {
    text.trim().is_empty()
}

/// Validate `duty.toml` text. TOML refuses duplicate keys and tables; the schema refuses a
/// missing `global` table, unknown scopes or phases (such as `ending`) and non-string values,
/// naming the location and the expected spellings.
///
/// # Errors
/// The TOML parse or schema error, with its line and column.
pub fn parse(text: &str) -> Result<Duties, toml::de::Error> {
    let document: Document = toml::from_str(text)?;
    let Tables {
        global,
        general,
        colonel,
        major,
        captain,
        lieutenant,
        sergeant,
        private,
    } = document.duty;
    let ranks = [
        (Rank::General, general),
        (Rank::Colonel, colonel),
        (Rank::Major, major),
        (Rank::Captain, captain),
        (Rank::Lieutenant, lieutenant),
        (Rank::Sergeant, sergeant),
        (Rank::Private, private),
    ];
    let mut tables = vec![(Scope::Global, global.into_phases())];
    for (rank, texts) in ranks {
        if let Some(texts) = texts {
            tables.push((Scope::Rank(rank), texts.into_phases()));
        }
    }
    Ok(Duties { tables })
}
