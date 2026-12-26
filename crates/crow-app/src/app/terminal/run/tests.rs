//! `run` 的测试：覆盖 shell 的判断、引号规则和启动参数。

use super::*;

fn config() -> RunConfig {
    RunConfig {
        name: "api".into(),
        command: "cargo run".into(),
        args: vec!["--release".into(), "a b".into(), "it's".into()],
        cwd: Some("crates/api".into()),
        env: vec![("RUST_LOG".into(), "debug info".into())],
        ..RunConfig::default()
    }
}

/// 文件名、选区和输入中的特殊字符不能结束引号或改变参数的个数。
#[test]
fn hostile_arguments_stay_one_argument_in_each_shell() {
    let powershell = |arg| quote(arg, ShellKind::PowerShell);
    assert_eq!(powershell("notes’$(calc)’.md"), "'notes’’$(calc)’’.md'");
    assert_eq!(powershell("‘$(calc)‛"), "'‘‘$(calc)‛‛'");
    for word in ["a,--output=x.md", "@name", "--%", "-x"] {
        assert_eq!(powershell(word), format!("'{word}'"));
    }
    let cmd = |arg| quote(arg, ShellKind::Cmd);
    assert_eq!(cmd(r"C:\"), r#""C:\\""#);
    assert_eq!(cmd(r"C:\out dir\"), r#""C:\out dir\\""#);
    assert_eq!(cmd(r#"a\"b"#), r#""a\\""b""#);
    assert_eq!(cmd(r"a\b"), r#""a\b""#);
    for kind in [ShellKind::Posix, ShellKind::Wsl, ShellKind::Fish] {
        assert_eq!(quote("=foo.txt", kind), "'=foo.txt'");
    }
    assert_eq!(quote(r"\'(id)#.md", ShellKind::Fish), r"'\\\'(id)#.md'");
}

#[test]
fn approval_keys_stay_below_the_run_configs_file() {
    let root = Path::new(if cfg!(windows) { "C:\\work" } else { "/work" });
    let file = run_configs_path(root);
    assert_eq!(trust_key(root, &config()), file.join("api"));
    for name in ["/work", "/", "C:\\work", "../../.."] {
        let key = trust_key(
            root,
            &RunConfig {
                name: name.into(),
                ..config()
            },
        );
        assert!(key.starts_with(&file), "{name}: {}", key.display());
        assert_ne!(key, root);
    }
}
