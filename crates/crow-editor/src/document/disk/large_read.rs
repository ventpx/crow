//! 大文件的后台索引、远端副本和按块解码。

use super::*;

/// 建立大文件的行索引，按所选或检测到的字符编码分块解码。
pub(super) fn load_large(
    path: &Path,
    opened: crow_backend::fs::Opened,
    chosen: Option<Encoding>,
    progress: Option<&ReadProgress>,
) -> Result<Loaded, OpenError> {
    let (len, mtime) = (opened.metadata.len, opened.metadata.modified);
    let (large, encoding) = read_large(path, opened, chosen, progress)?;
    Ok(Loaded {
        line_ending: if large.is_crlf() {
            LineEnding::CrLf
        } else {
            LineEnding::Lf
        },
        text: Content::Large(Box::new(large)),
        encoding,
        mtime,
        len,
        origin: None,
    })
}

pub(super) fn read_large(
    path: &Path,
    opened: crow_backend::fs::Opened,
    chosen: Option<Encoding>,
    progress: Option<&ReadProgress>,
) -> io::Result<(LargeText, Encoding)> {
    let wide = utf16_text(&opened.head);
    let raw = if crow_backend::is_remote(path) {
        open_remote_large(opened, progress)?
    } else {
        LargeText::open_counting(opened.into_handle(), progress)?
    };
    match chosen {
        Some(Encoding::Binary) => Ok((raw, Encoding::Binary)),
        Some(Encoding::Utf8) if raw.has_bom() => raw.decode_file(chosen, progress),
        Some(Encoding::Utf8 | Encoding::Utf8Bom) if !raw.is_utf8() => Ok((raw, Encoding::Lossy)),
        Some(e @ (Encoding::Utf8 | Encoding::Utf8Bom)) => Ok((raw, e)),
        None if !wide && raw.is_utf8() => {
            let e = if raw.has_bom() {
                Encoding::Utf8Bom
            } else {
                Encoding::Utf8
            };
            Ok((raw, e))
        }
        None if raw.has_bom() => Ok((raw, Encoding::Lossy)),
        _ => raw.decode_file(chosen, progress),
    }
}
