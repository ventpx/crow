//! 工具自动选择的测试：总是使用的预设、最近的迹象优先、只按声明的依赖判断、项目内程序的查找，
//! 以及 Rust 版次的判定。

use super::*;
use crate::test_util::scratch;
use crate::tools::format::tests::fake_tool;

#[test]
fn finds_an_extensionless_formatter_on_a_unix_ssh_host() {
    let target = crate::test_util::loopback("unix-project-formatter");
    let root = scratch("remote-project-bin");
    let project = root.join("project");
    let src = project.join("src");
    fake_tool(&src.join("node_modules/.bin"), "prettier.cmd", "exit 1");
    let tool = fake_tool(&project.join("node_modules/.bin"), "prettier", "cat");
    let remote =
        |path: &Path| crow_backend::virtual_path(&target, &crow_backend::host_path::wire(path));
    assert_eq!(
        find_in_project("prettier", &remote(&src)),
        Some(remote(&tool))
    );
    crow_backend::remote::disconnect(&target);
}
