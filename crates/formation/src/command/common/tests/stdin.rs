use std::io::{self, Read};

use crate::command::common::stdin::{ReadError, read_from};

#[test]
fn bounded_read_accepts_the_limit_and_rejects_one_more() {
    assert!(matches!(read_from(&b"1234"[..], 4), Ok(bytes) if bytes == b"1234"));
    assert!(matches!(
        read_from(&b"12345"[..], 4),
        Err(ReadError::TooLarge)
    ));
}

#[test]
fn read_error_is_not_mistaken_for_oversize() {
    struct Broken;
    impl Read for Broken {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::other("read failed"))
        }
    }
    match read_from(Broken, 4) {
        Err(ReadError::Io(error)) => assert_eq!(error.to_string(), "read failed"),
        _ => panic!("expected the original I/O error"),
    }
}
