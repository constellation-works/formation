use cw_base::Kind;
use formation_store::HomeStore;

use crate::composition::open_group;
use crate::runtime::envelope::reserve_envelope_id;

#[test]
fn reserves_after_collision_and_reports_exhaustion() -> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let group = open_group(root.path(), "g-1");
    HomeStore::open(root.path())?.write_group(&group, |tx| {
        tx.messages()
            .insert("sender", "recipient", "x-5", "body", 0)?;
        tx.messages()
            .insert("sender", "recipient", &format!("x-{}", i64::MAX), "body", 0)?;
        let mut sequence = 5;
        assert_eq!(
            reserve_envelope_id(tx, "sender", &mut sequence, "x")?,
            "x-6"
        );
        assert_eq!(sequence, 6);
        let mut sequence = i64::MAX;
        let Err(error) = reserve_envelope_id(tx, "sender", &mut sequence, "x") else {
            panic!("colliding maximum sequence should be exhausted");
        };
        assert_eq!(error.kind(), Kind::Internal);
        assert_eq!(error.code(), "mail_identifier_exhausted");
        assert_eq!(
            error.to_string(),
            "could not reserve an envelope identifier"
        );
        Ok(())
    })?;
    Ok(())
}

#[test]
fn reserves_unoccupied_maximum_then_exhausts_the_next() -> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let group = open_group(root.path(), "g-1");
    HomeStore::open(root.path())?.write_group(&group, |tx| {
        let maximum = format!("x-{}", i64::MAX);
        let mut sequence = i64::MAX;
        assert_eq!(
            reserve_envelope_id(tx, "sender", &mut sequence, "x")?,
            maximum
        );
        assert_eq!(sequence, i64::MAX);
        tx.messages()
            .insert("sender", "recipient", &maximum, "body", 0)?;
        let Err(error) = reserve_envelope_id(tx, "sender", &mut sequence, "x") else {
            panic!("a reservation after the inserted maximum should be exhausted");
        };
        assert_eq!(error.kind(), Kind::Internal);
        assert_eq!(error.code(), "mail_identifier_exhausted");
        Ok(())
    })?;
    Ok(())
}
