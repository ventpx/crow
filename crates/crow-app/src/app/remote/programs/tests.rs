//! `programs` 的测试：清单、下载地址、缓存的清理和取出的程序的核对。

use super::*;

/// 安装位置或缓存中的程序要与清单相符才用：字节数和 SHA-256 都核对。
#[test]
fn a_program_is_used_only_when_it_matches_the_manifest() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("crow-server-Linux-x86_64");
    std::fs::write(&path, b"server").unwrap();
    let listed = Listed {
        system: "Linux-x86_64".to_owned(),
        size: 6,
        sha256: sha256(b"server"),
    };
    assert_eq!(read(&path, &listed).as_deref(), Some(&b"server"[..]));
    std::fs::write(&path, b"sErver").unwrap();
    assert_eq!(read(&path, &listed), None);
}

#[test]
fn servers_are_downloaded_from_the_matching_release_tag() {
    let version = crow_version::VERSION;
    let repository = env!("CARGO_PKG_REPOSITORY");
    assert_eq!(
        server_url("Linux-x86_64"),
        format!("{repository}/releases/download/v{version}/crow-server-{version}-Linux-x86_64"),
    );
}
