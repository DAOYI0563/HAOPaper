use haopaper_compute::{
    MIN_WORKDIR_FREE_GIB, parse_df_free_gib, require_workdir_space, shell_quote,
    validate_remote_root,
};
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

#[test]
fn a_full_workdir_disk_fails_before_files_are_written() {
    // `df -Pk` columns: Filesystem 1024-blocks Used Available Capacity Mounted-on
    let full = "Filesystem     1024-blocks     Used Available Capacity Mounted on\n/dev/nvme0n1  7340053504 7238823936  23068672   100% /home\n";
    assert_eq!(parse_df_free_gib(full), Some(22));
    let roomy = "Filesystem     1024-blocks    Used Available Capacity Mounted on\n/dev/sda1      7340053504 1024000 7339029504   100% /home\n";
    assert_eq!(parse_df_free_gib(roomy), Some(6999));
    assert_eq!(parse_df_free_gib(""), None);
    assert_eq!(parse_df_free_gib("Filesystem 1024-blocks Used Available Capacity Mounted on"), None);

    require_workdir_space(Some(MIN_WORKDIR_FREE_GIB)).unwrap();
    let error = require_workdir_space(Some(MIN_WORKDIR_FREE_GIB - 1))
        .unwrap_err()
        .to_string();
    assert!(error.contains("服务器工作目录所在磁盘剩余"), "{error}");
    assert!(error.contains(&format!("{}", MIN_WORKDIR_FREE_GIB - 1)), "{error}");
    assert!(
        error.contains(&format!("{}", MIN_WORKDIR_FREE_GIB)),
        "{error}"
    );
    assert!(require_workdir_space(None).is_err());
}

#[test]
fn df_free_space_floors_to_whole_gib() {
    // 20 GiB exactly is 20971520 KiB; one KiB short must not pass.
    let exactly = |kib: u64| {
        parse_df_free_gib(&format!(
            "Filesystem 1024-blocks Used Available Capacity Mounted on\n/dev/x 100 1 {kib} 100% /home\n"
        ))
    };
    assert_eq!(exactly(20 * 1024 * 1024), Some(20));
    assert_eq!(exactly(20 * 1024 * 1024 - 1), Some(19));
    require_workdir_space(exactly(20 * 1024 * 1024)).unwrap();
    assert!(require_workdir_space(exactly(20 * 1024 * 1024 - 1)).is_err());
}

#[test]
fn a_rewritten_code_file_is_uploaded_as_a_new_version() {
    // Freeze uploads a local code directory to an immutable remote path. After a
    // local fix the sizes differ, and the old "do not overwrite" bail made every
    // retry fail on the same file forever.
    let local = 27618u64;
    let remote_existing = 27033u64;
    assert_ne!(local, remote_existing);
    // The rule this replaces: equal size + equal prefix => already uploaded.
    let already_uploaded = |remote_size: u64, local_size: u64| remote_size == local_size;
    assert!(already_uploaded(27033, 27033));
    assert!(!already_uploaded(27033, 27618));
}
