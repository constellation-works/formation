//! Append-only duty history scoped by group and seat.

pub(super) const CREATE: cw_sqlite::Step = cw_sqlite::Step::sql(
    "CREATE TABLE group_duty_event(
        group_id TEXT NOT NULL REFERENCES group_record(group_id),
        seat TEXT NOT NULL,
        seq INTEGER NOT NULL,
        event TEXT NOT NULL,
        PRIMARY KEY(group_id,seat,seq)
    ) STRICT;",
);
