//! 语言服务器会话管理的测试。

use super::receive::take_diagnostics;
use super::*;

/// 主目录是符号链接时同时给出链接写法和真实路径；不是链接时只有一种写法。
#[cfg(unix)]
#[test]
fn home_spellings_include_the_real_path_of_a_linked_home() {
    let dir = std::env::temp_dir().join(format!("crow-lsp-home-spellings-{}", std::process::id()));
    let real = dir.join("real-home");
    let link = dir.join("home");
    std::fs::create_dir_all(&real).unwrap();
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let real = crow_config::files::canonicalize(&real).unwrap();
    assert_eq!(home_spellings(Some(link.clone())), [link, real.clone()]);
    assert_eq!(home_spellings(Some(real.clone())), [real]);
    assert!(home_spellings(None).is_empty());
    std::fs::remove_dir_all(dir).unwrap();
}

/// 回归 #1770：接收 `didChange` 但 `publishDiagnostics` 仍使用自身单调计数（如开启 `updateOnInsert`
/// 的 `bacon-ls`）的服务器，即使诊断版本与客户端文档版本不同也能正常采用；同一版本的后续更新仍采用，
/// 严格倒退的乱序版本被忽略。
#[test]
fn diagnostics_accept_server_monotonic_versions_and_reject_regressed_versions() {
    let mut editor = crow_editor::Editor::default();
    let index = editor.new_untitled();
    let id = editor.documents[index].id;
    let doc = editor.document_mut(id).unwrap();
    doc.path = Some(std::env::temp_dir().join("main.rs"));
    doc.attach_lsp(
        1,
        crow_lsp::PositionEncoding::Utf16,
        crow_lsp::SyncKind::Full,
    )
    .unwrap();
    let revision = doc.revision;

    let uri = crow_editor::shell::lsp_uri(doc.path.as_deref().unwrap()).unwrap();
    let mut session = Session::default();
    session.documents.insert(
        id,
        Sent {
            uri: uri.clone(),
            server: 1,
            version: 5,
            synced: true,
            revision,
            diagnostic_version: None,
            inactive_version: None,
            counts: (0, 0),
            pulled: (0, 0),
        },
    );
    for (version, expected) in [
        (Some(1), (Some(id), true)),
        (Some(2), (Some(id), true)),
        (Some(2), (Some(id), true)),
        (Some(1), (None, false)),
        (None, (Some(id), true)),
    ] {
        let diag = Diagnostics {
            uri: uri.clone(),
            version,
            items: Vec::new(),
        };
        assert_eq!(
            take_diagnostics(&mut session, &mut editor, id, &diag),
            expected
        );
    }
    let stale = Diagnostics {
        uri,
        version: Some(3),
        items: Vec::new(),
    };
    session.documents.get_mut(&id).unwrap().uri = "file:///tmp/renamed.rs".to_owned();
    assert_eq!(
        take_diagnostics(&mut session, &mut editor, id, &stale),
        (None, false)
    );
    session.documents.clear();
    assert_eq!(
        take_diagnostics(&mut session, &mut editor, id, &stale),
        (None, false)
    );
}

#[test]
fn background_diagnostics_refresh_only_when_the_contents_change() {
    use super::hub::update_background_diagnostics as update;
    let mut cache = HashMap::new();
    let mut next = Diagnostics {
        uri: "file:///project/lib.rs".into(),
        version: Some(1),
        items: vec![],
    };
    assert!(!update(&mut cache, next.clone()));
    assert!(cache.is_empty());

    let start = crow_lsp::Position {
        line: 0,
        character: 0,
    };
    next.items.push(crow_lsp::Diagnostic {
        range: crow_lsp::Range { start, end: start },
        severity: Some(crow_lsp::Severity::Warning),
        message: "unused".into(),
        source: None,
        code: None,
        tags: Default::default(),
        data: None,
    });
    assert!(update(&mut cache, next.clone()));
    next.version = Some(2);
    assert!(!update(&mut cache, next.clone()));
    assert_eq!(cache[&next.uri], next);
    next.items[0].severity = Some(crow_lsp::Severity::Error);
    assert!(update(&mut cache, next.clone()));
    assert_eq!(cache[&next.uri], next);
    next.items.clear();
    assert!(update(&mut cache, next.clone()));
    assert!(!update(&mut cache, next));
    assert!(cache.is_empty());
}
