use cw_sqlite::Db;

use crate::driver::sqlite::schema::MIGRATIONS;

#[test]
fn upgrade_preserves_pre_engine_room_close() -> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let path = root.path().join("room.sqlite3");
    Db::new(&path, &MIGRATIONS[..29]).write(|tx| -> Result<(), Box<dyn std::error::Error>> {
        tx.execute_batch(
            "INSERT INTO seats(name, session_id, seen) VALUES ('chief','thread',0);
             INSERT INTO roster_seat(name, role) VALUES ('chief','chief');
             INSERT INTO room_close VALUES (1, 123, 'chief');",
        )?;
        Ok(())
    })?;
    Db::new(path, MIGRATIONS).write(|tx| -> Result<(), Box<dyn std::error::Error>> {
        let close: (i64, String) =
            tx.query_row("SELECT closed_at, closed_by FROM room_close", [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })?;
        assert_eq!(close, (123, "chief".into()));
        let count: i64 = tx.query_row("SELECT count(*) FROM seat_incarnation", [], |row| {
            row.get(0)
        })?;
        assert_eq!(count, 0);
        Ok(())
    })
}

#[test]
fn upgrade_opens_existing_bindings_and_preserves_prior_attempts()
-> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let path = root.path().join("room.sqlite3");
    Db::new(&path, &MIGRATIONS[..30]).write(|tx| -> Result<(), Box<dyn std::error::Error>> {
        tx.execute_batch(
            "INSERT INTO seats(name, session_id, seen) VALUES ('chief','thread',0);
             INSERT INTO seat_incarnation(seat,incarnation,opened_at) VALUES ('cap',1,1);
             INSERT INTO procedure_phase_run(seat,incarnation,phase,state,opened_at)
                VALUES ('cap',1,'start','open',1);
             INSERT INTO procedure_step_def(id,revision,instructions,evidence,entered_at)
                VALUES ('note','v1','Write','self_report',1);
             INSERT INTO procedure_attempt(seq,seat,incarnation,phase,step_id,step_revision,
                attempt,status,actor,recorded_at)
                VALUES (42,'cap',1,'start','note','v1',1,'reported','cap',2);",
        )?;
        Ok(())
    })?;
    Db::new(path, MIGRATIONS).write(|tx| -> Result<(), Box<dyn std::error::Error>> {
        let binding: String = tx.query_row(
            "SELECT session_id FROM seat_incarnation JOIN procedure_phase_run
             USING(seat,incarnation) WHERE seat='chief' AND phase='start' AND state='open'",
            [],
            |row| row.get(0),
        )?;
        assert_eq!(binding, "thread");
        let status: String = tx.query_row(
            "SELECT status FROM procedure_attempt WHERE seq=42",
            [],
            |row| row.get(0),
        )?;
        assert_eq!(status, "reported");
        Ok(())
    })
}
