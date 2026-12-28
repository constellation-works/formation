//! Legacy-target write refusal shared across apps.

/// A write to a legacy room, which is only read.
pub(crate) fn legacy_read_only() -> cw_base::Error {
    cw_base::Error::new(
        cw_base::Kind::Refused,
        "legacy_read_only",
        std::io::Error::other(
            "this is a legacy group and read-only; `group show`, `roster show` and `mail log` read it",
        ),
    )
}
