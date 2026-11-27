// ./src-tauri/src/core/ssh_tests.rs
//! Offline SSH boundary tests; run `cargo test --lib core::ssh`.
//! Exercises host parsing, remote path containment and bounded transfer failure cases.
//! No network access, credential stores or real SD data are used.
use super::*;
use std::io::Cursor;

#[test]
fn host_parser_accepts_dns_ipv4_and_bracketed_ipv6() {
    assert_eq!(parse_host("switch.local").unwrap().1, 22);
    assert_eq!(parse_host("127.0.0.1:2222").unwrap().1, 2222);
    assert_eq!(parse_host("[::1]:2222").unwrap().0, "::1");
    for host in [
        "",
        "host:0",
        "host:65536",
        "host:abc",
        "host\n",
        "user@host",
        "-host",
    ] {
        assert!(parse_host(host).is_err(), "accepted invalid host: {host:?}");
    }
}

#[test]
fn remote_paths_reject_traversal_and_root_deletion() {
    for raw in ["relative", "/sd/../etc", "/sd\\escape", "/sd/line\n"] {
        assert!(normalize_remote_path(raw).is_err());
    }
    assert_eq!(
        normalize_remote_path("/sd//./switch").unwrap(),
        "/sd/switch"
    );
    assert!(validate_root("/", false).is_err());
    assert_eq!(validate_root("/", true).unwrap(), "/");
    assert!(is_within_remote_root("/sd/switch", "/sd"));
    assert!(!is_within_remote_root("/sd-other/file", "/sd"));
    assert!(reject_root_delete("/sd", "/sd").is_err());
    assert!(remote_entry_name("/sd", Path::new("/elsewhere/file")).is_err());
    assert!(remote_entry_name("/sd", Path::new("/sd/../file")).is_err());
    assert_eq!(
        remote_entry_name("/sd", Path::new("/sd/file")).unwrap(),
        "file"
    );
}

#[test]
fn bounded_copy_detects_short_long_and_timed_out_transfers() {
    let timeout = Duration::from_secs(5);
    let mut output = Vec::new();
    assert_eq!(
        copy_bounded(
            &mut Cursor::new(b"abc"),
            &mut output,
            3,
            3,
            Instant::now(),
            timeout
        )
        .unwrap(),
        3
    );
    assert_eq!(output, b"abc");
    for (bytes, limit, expected) in [
        (b"ab".as_slice(), 3, 3),
        (b"abcd".as_slice(), 3, 3),
        (b"abc".as_slice(), 2, 3),
    ] {
        assert!(
            copy_bounded(
                &mut Cursor::new(bytes),
                &mut Vec::new(),
                limit,
                expected,
                Instant::now(),
                timeout
            )
            .is_err()
        );
    }
    assert!(
        copy_bounded(
            &mut Cursor::new(b"abc"),
            &mut Vec::new(),
            3,
            3,
            Instant::now(),
            Duration::ZERO
        )
        .is_err()
    );
}

#[test]
fn local_download_target_must_stay_inside_approved_root() {
    let root = std::env::temp_dir();
    assert!(validate_download_target(&root, &root.join("../escape.txt")).is_err());
    assert!(validate_download_target(&root, Path::new("relative.txt")).is_err());
    assert!(validate_download_target(&root, &root).is_err());
}
