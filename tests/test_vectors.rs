//! Checks that the test vectors in the repository match the current encoder

use std::fs;
use std::path::Path;

use lits::test_vectors::{render, test_vectors};

#[test]
fn test_vectors_are_up_to_date() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../test-vectors");
    for tv in test_vectors() {
        let path = dir.join(format!("{}.txt", tv.name));
        let expected = fs::read_to_string(&path).unwrap_or_default();
        assert!(
            render(&tv).unwrap() == expected,
            "{} is outdated, regenerate the test vectors with \
             `cargo run -- test-vectors test-vectors`",
            path.display()
        );
    }
}
