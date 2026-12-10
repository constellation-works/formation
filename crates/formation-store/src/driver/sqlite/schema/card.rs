//! Applied roster metadata and seat-card storage.

pub(super) const CREATE: cw_sqlite::Step = cw_sqlite::Step::sql(
    "ALTER TABLE roster_seat ADD COLUMN crew TEXT;
    ALTER TABLE roster_application ADD COLUMN version INTEGER;
    ALTER TABLE roster_application ADD COLUMN skill TEXT;
    ALTER TABLE roster_application ADD COLUMN house_rules TEXT;
    CREATE TABLE roster_route(
        from_seat TEXT NOT NULL,
        to_seat TEXT NOT NULL,
        PRIMARY KEY(from_seat, to_seat)
    ) STRICT;
    CREATE TABLE roster_workspace(
        name TEXT PRIMARY KEY,
        selector TEXT,
        repo TEXT,
        base TEXT
    ) STRICT;
    CREATE TABLE seat_card(
        seat TEXT PRIMARY KEY,
        filed_at INTEGER NOT NULL,
        filed_by TEXT NOT NULL
    ) STRICT;
    CREATE TABLE seat_card_line(
        seat TEXT NOT NULL REFERENCES seat_card(seat) ON DELETE CASCADE,
        position INTEGER NOT NULL,
        label TEXT NOT NULL,
        text TEXT NOT NULL,
        PRIMARY KEY(seat, label)
    ) STRICT;",
);
