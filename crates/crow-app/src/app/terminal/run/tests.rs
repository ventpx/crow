//! `run` 的测试：覆盖 shell 的判断、引号规则和启动参数。

use super::*;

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
