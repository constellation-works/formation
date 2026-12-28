use cw_base::Kind;

use crate::runtime::legacy_read_only;

#[test]
fn legacy_write_refusal_keeps_kind_code_and_message() {
    let error = legacy_read_only();
    assert_eq!(error.kind(), Kind::Refused);
    assert_eq!(error.code(), "legacy_read_only");
    assert_eq!(
        error.to_string(),
        "this is a legacy group and read-only; `group show`, `roster show` and `mail log` read it"
    );
}
