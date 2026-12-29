use super::*;

fn temporary(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("crow-run-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    root
}

/// 加入调试配置时保留原有的内容和注释，重名时加上序号，内容无效时不改动文件。
#[test]
fn adding_a_debug_config_keeps_the_rest_of_the_file() {
    let root = temporary("debug-draft");
    let path = run_configs_path(&root);
    let file = root.join("src/main file.c");
    let draft = debug_draft(&root, &file, false, |_| true).unwrap();
    let build = "clang -g \"src/main file.c\" -o \"src/main file.out\"";
    assert_eq!(draft.build.as_deref(), Some(build));

    assert_eq!(add_debug_config(&root, &draft).unwrap(), "main file");
    let (debug, problems) = load_debug_configs(&root);
    assert!(debug.len() == 1 && problems.is_empty());

    for source in [
        "{ // note\n}",
        "{\n  \"debug\": [ /* none */ ], // note\n}",
        "{\"debug\": [\n  {\"name\": \"main file\", \"type\": \"go\"}, // note\n]}",
    ] {
        std::fs::write(&path, source).unwrap();
        let name = add_debug_config(&root, &draft).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        let (debug, problems) = parse_debug_configs(&path, &text);
        assert!(text.contains("// note") && problems.is_empty(), "{text}");
        assert_eq!(debug.last().unwrap().name, name);
        assert_eq!(debug.len(), 1 + usize::from(source.contains("go")));
    }

    for source in ["{ \"debug\": {} }", "{ \"debug\": ["] {
        std::fs::write(&path, source).unwrap();
        assert!(add_debug_config(&root, &draft).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), source);
    }
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn legacy_commands_are_ignored_and_debug_editing_preserves_them() {
    let root = temporary("legacy-commands");
    let path = run_configs_path(&root);
    assert!(create_debug_configs(&root).unwrap());
    assert!(
        !std::fs::read_to_string(&path)
            .unwrap()
            .contains("configurations")
    );
    let source = r#"{"configurations":[{"name":"legacy","dependsOn":"missing"}],"debug":[{"name":"go","type":"go"}]}"#;
    std::fs::write(&path, source).unwrap();
    assert!(!create_debug_configs(&root).unwrap());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), source);
    let (entries, problems) = load_debug_configs(&root);
    assert!(problems.is_empty());
    assert_eq!(entries.len(), 1);
    let draft = debug_draft(&root, &root.join("test.c"), false, |_| true).unwrap();
    add_debug_config(&root, &draft).unwrap();
    assert!(std::fs::read_to_string(&path).unwrap().contains("legacy"));
    std::fs::remove_dir_all(root).unwrap();
}
