//! 对可克隆的本机文件映射独立快照。外部编辑器截短原文件不会使映射失效。

use std::sync::Arc;

use crow_backend::fs::Handle;
use memmap2::Mmap;

pub(super) fn snapshot(file: &Handle, size: u64) -> Option<Arc<Mmap>> {
    // 小规模文档和不支持块克隆的卷直接通过已有的位置读取接口工作。
    if size < 8 << 20 {
        return None;
    }
    map_clone(file.local_file()?, size)
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn map_clone(file: &std::fs::File, size: u64) -> Option<Arc<Mmap>> {
    let clone = private_clone(file).ok()?;
    if clone.metadata().ok()?.len() != size {
        return None;
    }
    // SAFETY: private_clone 返回已取消目录链接的独立 inode；唯一的句柄在此函数
    // 中持有，映射后立即关闭。源文件的写入和截断由文件系统的写时复制机制隔离。
    #[allow(unsafe_code)]
    let map = unsafe { Mmap::map(&clone) }.ok()?;
    Some(Arc::new(map))
}

#[cfg(target_os = "macos")]
#[allow(clippy::disallowed_methods, reason = "私有映射快照位于本机临时目录")]
fn private_clone(file: &std::fs::File) -> std::io::Result<std::fs::File> {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::Builder::new()
        .prefix("crow-map-")
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir()?;
    let directory = std::fs::File::open(dir.path())?;
    rustix::fs::fclonefileat(file, directory, "snapshot", rustix::fs::CloneFlags::empty())?;
    let path = dir.path().join("snapshot");
    let copy = std::fs::File::open(&path)?;
    std::fs::remove_file(path)?;
    Ok(copy)
}

#[cfg(target_os = "linux")]
fn private_clone(file: &std::fs::File) -> std::io::Result<std::fs::File> {
    let copy = tempfile::tempfile()?;
    rustix::fs::ioctl_ficlone(&copy, file)?;
    Ok(copy)
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn map_clone(_: &std::fs::File, _: u64) -> Option<Arc<Mmap>> {
    None
}

#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
mod tests {
    use std::io::{Seek, Write};

    #[test]
    fn mapping_survives_in_place_writes_and_truncation() {
        let named = tempfile::NamedTempFile::new().unwrap();
        let mut source = named.reopen().unwrap();
        source.write_all(b"original").unwrap();
        let mapping = match super::private_clone(&source) {
            Ok(_) => super::map_clone(&source, 8).expect("map the private clone"),
            Err(e)
                if matches!(
                    e.raw_os_error(),
                    Some(libc::EOPNOTSUPP | libc::ENOTTY | libc::EXDEV)
                ) =>
            {
                return;
            }
            Err(e) => panic!("cannot create private clone: {e}"),
        };
        source.rewind().unwrap();
        source.write_all(b"mutated!").unwrap();
        source.set_len(0).unwrap();
        assert_eq!(&mapping[..], b"original");
    }
}
