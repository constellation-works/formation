//! Public roster paths for platoon rank and unit definitions.

pub(crate) use crate::app::platoon::catalog::GroupVersion;
pub use crate::app::platoon::catalog::{
    BATTALIONS_PER_GROUP, COMPANY_MAX_PLATOONS, COMPANY_MIN_PLATOONS, MAX_ARMY_GROUPS_PER_GROUP,
    MAX_COLONELS_PER_GROUP, MAX_GENERALS_PER_GROUP, MODEL_POLICY, RANKS, RESERVED_IDS,
    RankDefinition, SQUAD_MAX_MEMBERS, SQUAD_MAX_PRIVATES, UNITS, UnitDefinition,
    allowed_parent_kinds, commander_rank, is_reserved_id, rank, rank_names_list, rank_of, ranks,
    unit, unit_names_list, unit_of, units,
};
