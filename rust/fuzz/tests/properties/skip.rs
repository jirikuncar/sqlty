/// Report a test that cannot run here. Libtest has no runtime skip, so the test says so on
/// stderr, and under CI, which provides every server and interpreter these tests need, it fails.
pub fn missing(test: &str, need: &str) {
    eprintln!("SKIPPED {test}: set {need}");
    assert!(
        std::env::var_os("CI").is_none(),
        "{test} was skipped under CI: set {need}"
    );
}
