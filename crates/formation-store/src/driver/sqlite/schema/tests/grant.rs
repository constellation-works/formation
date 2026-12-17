use cw_sqlite::Db;

use crate::GrantRead;
use crate::driver::sqlite::schema::MIGRATIONS;

#[test]
fn legacy_delegations_are_inert_before_and_after_upgrade() -> Result<(), Box<dyn std::error::Error>>
{
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let path = root.path().join("room.sqlite3");
    for steps in [&MIGRATIONS[..31], MIGRATIONS] {
        Db::new(&path, steps).write(|tx| -> Result<(), Box<dyn std::error::Error>> {
            if steps.len() == 31 {
                tx.execute_batch(
                    "INSERT INTO room_grant(effect,target_kind,target,class,workspace,lifetime,
                        source,entered_at,origin) VALUES
                        ('grant','rank','chief','land','all','standing','old',1,'house_file'),
                        ('withhold','rank','captain','ship','all','standing','old',1,'house_file'),
                        ('grant','rank','chief','repair','all','day','today',2,'room');
                     INSERT INTO room_house_catalog VALUES ('custom','Test','chief',NULL);",
                )?;
            }
            let grants = GrantRead {
                conn: tx,
                available: true,
                house: true,
            };
            let active = grants.active()?;
            assert_eq!(active.iter().map(|row| row.id).collect::<Vec<_>>(), [2, 3]);
            assert_eq!(grants.house_classes()?[0].holder, "nobody");
            let retired: bool = tx.query_row(
                "SELECT revoked_at IS NOT NULL FROM room_grant WHERE id=1",
                [],
                |row| row.get(0),
            )?;
            assert_eq!(retired, steps.len() > 31);
            Ok(())
        })?;
    }
    Ok(())
}
