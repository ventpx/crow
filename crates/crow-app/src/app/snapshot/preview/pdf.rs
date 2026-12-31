//! PDF 预览的测试：翻页、缩放、查找和位置的记录。

#[cfg(any(target_os = "macos", windows))]
use super::*;

/// 预览中的 PDF 可以被其他程序改写，例如 LaTeX、Typst 重新编译：预览不占用文件，改写后按新的
/// 内容重新打开。回归：Windows 上按路径打开时系统映射着整个文件，改写失败（#609）。
#[cfg(any(target_os = "macos", windows))]
#[test]
fn a_previewed_pdf_can_be_rewritten_by_other_programs() {
    // Windows.Data.Pdf 的驱动卸载可能使整个测试进程在退出时崩溃。只让这个用例
    // 在子进程中加载它，验证后走与应用相同的清理和退出路径。
    #[cfg(windows)]
    {
        let module = module_path!().split_once("::").unwrap().1;
        let name = format!("{module}::a_previewed_pdf_can_be_rewritten_by_other_programs");
        let args = ["--exact", &name, "--no-capture"];
        if !std::env::args().skip(1).eq(args) {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(args)
                .output()
                .unwrap();
            // 过滤器没有匹配到测试时也会返回成功，必须确认执行到了最后一个断言。
            assert!(
                output.status.success()
                    && String::from_utf8_lossy(&output.stdout).contains("PDF rewrite verified"),
                "{output:?}"
            );
            return;
        }
    }
    let dir = sample_folder("pdf-rewrite");
    let path = dir.join("论文.pdf");
    std::fs::write(&path, sample_pdf(3)).unwrap();
    let mut app = open_pdf(&path, false);
    let count = |app: &App| {
        let pages = app.preview.pdf.pages.as_ref().unwrap();
        pages.as_ref().unwrap().len()
    };
    assert_eq!(count(&app), 3);

    // 渲染线程仍持有文档时改写文件。
    std::fs::write(&path, sample_pdf(5)).unwrap();
    app.check_disk();
    for _ in 0..3 {
        paint(&mut app);
        app.wait_for_pdf();
    }
    assert_eq!(count(&app), 5);
    drop(app);
    let _ = std::fs::remove_dir_all(&dir);
    #[cfg(windows)]
    {
        crow_preview::pdf::remove_temporary_files();
        println!("PDF rewrite verified");
        crate::exit_after_cleanup(0);
    }
}
