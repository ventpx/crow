use super::*;

#[test]
fn parameters_stay_by_the_name_and_types_go_to_the_right() {
    let cases = [
        // (labelDetails.detail, description, 名称旁, 靠右)
        (" any", None, "", "any"),
        ("(ctx Context) error", None, "(ctx Context)", "error"),
        ("() (int, error)", None, "()", "(int, error)"),
        ("[T any](x T) T", None, "[T any](x T)", "T"),
        (
            "<F: Fn() -> u8>(f: F): u8",
            None,
            "<F: Fn() -> u8>(f: F)",
            "u8",
        ),
        ("[]func() error", None, "", "[]func() error"),
        (
            "(alias Map) (use a::B)",
            None,
            " (alias Map) (use a::B)",
            "",
        ),
        (" = 5", Some("u8"), " = 5", "u8"),
        (" *Logger", Some("go.uber.org/zap"), "", "go.uber.org/zap"),
    ];
    for (sent, description, left, right) in cases {
        let details = CompletionLabelDetails {
            detail: Some(sent.into()),
            description: description.map(Into::into),
        };
        let shown = row_texts(Some(&details), None);
        assert_eq!((&*shown.0, &*shown.1), (left, right), "{sent:?}");
    }
}

/// 指令候选的属性值占位符只在标记语言中去掉，光标落在引号中。
#[test]
fn an_attribute_placeholder_is_dropped_only_in_markup() {
    let insert = |file| without_placeholder("v-if=\"$1\"".into(), crow_syntax::detect(file));
    assert_eq!(insert("a.vue"), ("v-if=\"\"".into(), 6));
    assert_eq!(insert("a.sh"), ("v-if=\"$1\"".into(), 9));
}

#[test]
fn map_through_keeps_moves_or_drops_ranges_around_later_edits() {
    let before = Rope::from_str("use a;\nfn mainland() {}\n");
    let now = Rope::from_str("use a;\nfn mainland(é) {}\n");
    // 插入的「é」占 2 个字节、1 个字符。
    let edit = ByteEdit {
        old: 19..19,
        new: 19..21,
    };
    let edits = [edit];
    assert_eq!(map_through(&before, &now, &edits, 0..0), Some(0..0));
    assert_eq!(map_through(&before, &now, &edits, 20..22), Some(21..23));
    assert_eq!(map_through(&before, &now, &edits, 18..20), None);
    assert_eq!(map_through(&before, &before, &[], 3..5), Some(3..5));
    assert_eq!(map_through(&before, &before, &[], 3..99), None);
}

/// 范围夹在先后两次修改之间时保留：逐次换算，只与某一次修改相交时才放弃。
#[test]
fn map_through_keeps_ranges_between_two_later_edits() {
    let before = Rope::from_str("use a;\nfn main() {}\n");
    // 先在开头插入「x」，再在 `{` 之后插入「y」（位置相对于第一次修改之后的文本）。
    let now = Rope::from_str("xuse a;\nfn main() {y}\n");
    let edits = [
        ByteEdit {
            old: 0..0,
            new: 0..1,
        },
        ByteEdit {
            old: 19..19,
            new: 19..20,
        },
    ];
    assert_eq!(map_through(&before, &now, &edits, 6..7), Some(7..8));
    assert_eq!(map_through(&before, &now, &edits, 0..1), Some(1..2));
    assert_eq!(map_through(&before, &now, &edits, 17..19), None);
}

#[test]
fn fuzzy_completion_matches_abbreviations_and_ranks_quality() {
    let score = |q: &str, raw: &str| fuzzy_score(q, &raw.to_lowercase(), raw);
    assert!(score("httr", "HttpRequest").is_some());
    assert!(score("camel", "camelCaseName").is_some());
    assert!(score("xyz", "HttpRequest").is_none());

    // 前缀匹配高于中间子串匹配，词边界（驼峰/下划线）匹配高于零散匹配。
    assert!(score("req", "request").unwrap() > score("req", "HttpRequest").unwrap());
    assert!(score("hr", "HttpRequest").unwrap() > score("hr", "anchor").unwrap());
    assert!(score("fb", "foo_bar").unwrap() > score("fb", "fxxbxx").unwrap());
}

#[test]
fn stale_incomplete_lsp_reply_after_backspace_keeps_valid_popup() {
    use crow_editor::Command;

    let mut app = App::for_test(
        crow_editor::Editor::default(),
        crow_config::Config::default(),
    );
    app.new_file();
    app.editor.active_mut().unwrap().set_language("short.rs");

    let doc = app.editor.active_mut().unwrap();
    doc.path = Some(std::env::current_dir().unwrap().join("short.rs"));
    doc.attach_lsp(1, PositionEncoding::Utf16, crow_lsp::SyncKind::Full)
        .unwrap();
    app.focus = crate::app::Focus::Editor;
    app.run(Command::Insert("fo".into()));

    let server = ServerKey {
        root: std::path::PathBuf::new(),
        program: std::path::PathBuf::from("fake-ls"),
        args: Vec::new(),
        options: None,
        user_options: None,
        env: Vec::new(),
        overrides: Vec::new(),
        project: None,
    };
    let initial = Completion {
        incomplete: true,
        items: vec![
            CompletionItem::new("foo_one".into()),
            CompletionItem::new("for_two".into()),
        ],
    };
    app.lsp_completion_result(vec![(server.clone(), PositionEncoding::Utf16, initial)]);
    assert!(app.lsp.completion.list.is_some());
    assert!(app.preview.markdown.suggest.at.is_some());

    // 模拟输入 'o' 发起不完整刷新后退格回 "fo"，且旧刷新应答早于 `lsp_completion_tick` 到达。
    app.run(Command::Insert("o".into()));
    let cursor_foo = app.completion_cursor().unwrap();
    let rope_foo = app.editor.active().unwrap().text().rope().unwrap().clone();
    app.lsp.completion.lsp_pending = Some((cursor_foo, rope_foo, false));

    app.run(Command::Backspace { word: false });
    let stale = Completion {
        incomplete: false,
        items: vec![CompletionItem::new("foo_stale".into())],
    };
    app.lsp_completion_result(vec![(server, PositionEncoding::Utf16, stale)]);

    assert!(app.lsp.completion.list.is_some());
    assert!(app.preview.markdown.suggest.at.is_some());
    let rows: Vec<_> = (app.preview.markdown.suggest.hits.iter())
        .filter_map(|hit| match hit {
            Hit::LanguageServer(row) => Some(row.label.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(rows, ["foo_one", "for_two"]);
}
