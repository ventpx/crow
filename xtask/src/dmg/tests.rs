//! `dmg` 的测试：`Info.plist` 中的文档类型、「在 crow 中打开」服务和 `crow` 协议的声明，以及
//! 各语言的服务名。

use super::*;

#[test]
fn info_plist_declares_the_open_service_for_text_files_and_folders() {
    let plist = info_plist("1.2.3", &sparkle::UpdateConfig::default(), "arm64");
    let start = plist.find("<key>NSServices</key>").expect("声明了服务");
    let service = &plist[start..];
    let service = &service[..service.find("</array>\n\t<key>").unwrap()];
    for want in [
        "<string>Open in crow</string>",
        "<key>NSMessage</key>\n\t\t\t<string>openInCrow</string>",
        // 声明了 `NSRequiredContext` 的服务安装后即启用。
        "<key>NSRequiredContext</key>\n\t\t\t<dict/>",
        "<string>public.text</string>",
        "<string>public.folder</string>",
    ] {
        assert!(service.contains(want), "{want}\n{service}");
    }
    // 只针对文本文件和文件夹，不出现在图片、压缩包等其他文件上。
    assert!(!service.contains("public.data") && !service.contains("public.item"));

    // 整个文件是合法的属性列表。
    if cfg!(target_os = "macos") {
        let file = std::env::temp_dir().join(format!("crow-info-{}.plist", std::process::id()));
        std::fs::write(&file, &plist).unwrap();
        let lint = Command::new("plutil")
            .arg("-lint")
            .arg(&file)
            .output()
            .unwrap();
        let _ = std::fs::remove_file(&file);
        assert!(
            lint.status.success(),
            "{}",
            String::from_utf8_lossy(&lint.stdout)
        );
    }
}

/// `Info.plist` 声明 `crow` 协议，`crow://` 链接交给 crow 打开。
#[test]
fn info_plist_declares_the_crow_url_scheme() {
    let plist = info_plist("1.2.3", &sparkle::UpdateConfig::default(), "arm64");
    let start = plist
        .find("<key>CFBundleURLTypes</key>")
        .expect("声明了协议");
    let types = &plist[start..];
    let types = &types[..types.find("</array>\n\t<key>").unwrap()];
    assert!(types.contains("<string>crow</string>"), "{types}");
    assert!(
        types.contains(&format!("<string>{BUNDLE_ID}</string>")),
        "{types}"
    );
}

/// 回归：只声明任意文件（`public.data`）时，访达的「打开方式」不列出 crow。
#[test]
fn info_plist_declares_the_types_crow_opens() {
    let plist = info_plist("1.2.3", &sparkle::UpdateConfig::default(), "arm64");
    let start = plist.find("<key>CFBundleDocumentTypes</key>").unwrap();
    let types = &plist[start..];
    let types = &types[..types.find("\t</array>\n\t<key>").unwrap()];
    for kind in ["public.plain-text", "com.adobe.pdf", "public.folder"] {
        assert!(
            types.contains(&format!("<string>{kind}</string>")),
            "{kind}"
        );
    }
    // 扩展名同 Windows 安装包登记的类型，PDF、EPUB 在这里按系统类型声明。
    let mut listed: Vec<String> = (TEXT_EXTENSIONS.iter())
        .map(|kind| kind.to_uppercase())
        .collect();
    listed.extend(["EPUB".to_owned(), "PDF".to_owned()]);
    listed.sort();
    assert_eq!(listed, crate::file_types::nsis_types());
    for kind in TEXT_EXTENSIONS {
        assert!(
            types.contains(&format!("\t<string>{kind}</string>")),
            "{kind}"
        );
    }
    // 只有按扩展名的一项可成为默认的打开方式，crow 的项目文件归 crow 所有，其余都是候选。
    assert_eq!(types.matches("<string>Default</string>").count(), 1);
    assert_eq!(types.matches("<string>Owner</string>").count(), 1);
    assert_eq!(types.matches("<string>Alternate</string>").count(), 4);
    assert!(types.contains("<string>io.github.ventpx.crow.project</string>"));
    let exported = &plist[plist.find("<key>UTExportedTypeDeclarations</key>").unwrap()..];
    assert!(exported.contains("<string>crow-project</string>"));
}

#[test]
fn services_menu_titles_are_written_for_each_language() {
    let dir = std::env::temp_dir().join(format!("crow-services-menu-{}", std::process::id()));
    write_services_menu(&dir).unwrap();
    let read = |language: &str| {
        std::fs::read_to_string(dir.join(format!("{language}.lproj/ServicesMenu.strings"))).unwrap()
    };
    assert_eq!(read("en"), "\"Open in crow\" = \"Open in crow\";\n");
    assert_eq!(read("zh-Hans"), "\"Open in crow\" = \"在 crow 中打开\";\n");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[cfg(target_os = "macos")]
fn the_packaged_app_icon_has_a_rounded_tile_at_every_size() {
    let temp = std::env::temp_dir().join(format!("crow-icon-edges-{}", std::process::id()));
    std::fs::create_dir_all(&temp).unwrap();
    let icns = temp.join("crow.icns");
    app_icon(&temp, &icns).unwrap();
    let icons = temp.join("check.iconset");
    assert!(
        Command::new("iconutil")
            .args(["-c", "iconset", "-o"])
            .arg(&icons)
            .arg(icns)
            .status()
            .unwrap()
            .success()
    );
    for (size, scale) in ICON_SIZES {
        let retina = if scale == 2 { "@2x" } else { "" };
        let path = icons.join(format!("icon_{size}x{size}{retina}.png"));
        let input = std::io::BufReader::new(File::open(path).unwrap());
        let mut decoder = png::Decoder::new(input);
        decoder.set_transformations(
            png::Transformations::normalize_to_color8() | png::Transformations::ALPHA,
        );
        let mut reader = decoder.read_info().unwrap();
        let mut data = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut data).unwrap();
        let side = size * scale;
        assert_eq!((info.width, info.height), (side, side));
        assert_eq!(info.color_type, png::ColorType::Rgba);
        let alpha = |x, y| data[4 * (y * side + x) as usize + 3];
        let middle = side / 2;
        let corner = side / 8;
        for (x, y) in [
            (0, middle),
            (side - 1, middle),
            (middle, 0),
            (middle, side - 1),
        ] {
            assert_eq!(alpha(x, y), 0, "{side}px ({x}, {y})");
        }
        assert_eq!(alpha(corner, middle), 255, "{side}px left edge of tile");
        assert!(alpha(corner, corner) < 255, "{side}px rounded corner");
        assert_eq!(alpha(middle, middle), 255, "{side}px tile center");
    }
    std::fs::remove_dir_all(temp).unwrap();
}

/// 项目文件的文档图标合成为 `.icns`，`Info.plist` 中这一类型和导出的类型都指向它。
#[test]
#[cfg(target_os = "macos")]
fn the_project_document_icon_is_built() {
    let work = std::env::temp_dir().join(format!("crow-project-icon-{}", std::process::id()));
    std::fs::create_dir_all(&work).unwrap();
    let icns = work.join(format!("{PROJECT_ICON}.icns"));
    project_icon(&work, &icns).unwrap();
    assert!(std::fs::metadata(&icns).unwrap().len() > 1000);
    let _ = std::fs::remove_dir_all(&work);
    let plist = info_plist("1.2.3", &sparkle::UpdateConfig::default(), "arm64");
    for key in ["CFBundleTypeIconFile", "UTTypeIconFile"] {
        let entry = format!("<key>{key}</key>\n\t\t\t<string>{PROJECT_ICON}</string>");
        assert!(plist.contains(&entry), "{key}");
    }
}
