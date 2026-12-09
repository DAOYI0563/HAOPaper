use haopaper_compute::{shell_quote, validate_remote_root};
use haopaper_domain::relative_path;

#[test]
fn shell_arguments_remain_single_literal_arguments() {
    assert_eq!(
        shell_quote("a'$(touch /tmp/no)").unwrap(),
        "'a'\\''$(touch /tmp/no)'"
    );
    assert!(shell_quote("a\0b").is_err());
}

#[test]
fn files_and_compute_roots_cannot_escape_project_scope() {
    for path in [
        "../other",
        "/etc/passwd",
        "a/../b",
        "C:\\data",
        "a//b",
        "a\nfile",
    ] {
        assert!(relative_path(path).is_err(), "{path}");
    }
    assert!(relative_path("algorithms/estimate.py").is_ok());
    for path in [
        "/",
        "/home",
        "/home/user",
        "relative",
        "/home/user/../shared",
    ] {
        assert!(validate_remote_root(path).is_err(), "{path}");
    }
    assert!(validate_remote_root("/home/user/projects/haopaper").is_ok());
}
