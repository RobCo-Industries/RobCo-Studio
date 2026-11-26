// SPDX-License-Identifier: GPL-3.0-or-later

//! The one way to open a file that Studio did not write: a file of an
//! installed package, of the cache, or of a templates package.
//!
//! [`open`] opens the path without following a link at its last component
//! and without waiting on a named pipe. Every check is then made on the
//! open handle: that it is a regular file, and that it is within the
//! limit. Nothing is looked at before the open, so no check made on the
//! path can be trusted by the open that follows. A file swapped for a link
//! or a pipe between a look and the open is not read: there is no look.
//!
//! ## What stays open
//!
//! - The folders above the file are still followed. A process that can
//!   write in the cache can swap a folder for a link. Closing that needs
//!   each folder opened in turn without following a link, as `openat`
//!   does on Unix.
//! - On Windows, the open passes `FILE_FLAG_OPEN_REPARSE_POINT`, so a
//!   symbolic link or another reparse point opens as itself, and the
//!   handle's attributes then refuse it. A Windows named pipe lives under
//!   `\\.\pipe\`, never in a folder, so no pipe can stand in for a file.
//!   This path is not proven on a Windows machine.

use std::fs::{File, OpenOptions};
use std::io::{self, Read};
use std::path::Path;

/// Why [`open`] or [`read`] gave no file.
#[derive(Debug)]
pub enum ReadError {
    /// The last component is a link, or another reparse point on Windows.
    Link,
    /// The open handle is not a regular file: a folder, a pipe or a device.
    NotFile,
    /// The file holds more bytes than the limit.
    TooLarge,
    /// The host refused the open or the read. A missing file is here, with
    /// [`io::ErrorKind::NotFound`].
    Io(io::Error),
}

/// Opens `path` to read: no link followed, no wait on a pipe, a regular
/// file of at most `limit` bytes by its open handle. Returns the file and
/// its size.
pub fn open(path: &Path, limit: u64) -> Result<(File, u64), ReadError> {
    let file = match open_no_follow(path) {
        Ok(f) => f,
        Err(e) if is_link_refused(&e) => return Err(ReadError::Link),
        Err(e) => return Err(ReadError::Io(e)),
    };
    let md = file.metadata().map_err(ReadError::Io)?;
    if is_reparse(&md) {
        return Err(ReadError::Link);
    }
    if !md.is_file() {
        return Err(ReadError::NotFile);
    }
    if md.len() > limit {
        return Err(ReadError::TooLarge);
    }
    Ok((file, md.len()))
}

/// Reads `path` by [`open`], from the open handle. The read stops one byte
/// past the limit, so a file that grows after the open is still refused
/// without being read whole.
pub fn read(path: &Path, limit: u64) -> Result<Vec<u8>, ReadError> {
    let (file, size) = open(path, limit)?;
    let mut bytes = Vec::with_capacity(usize::try_from(size).unwrap_or(0));
    file.take(limit.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(ReadError::Io)?;
    if bytes.len() as u64 > limit {
        return Err(ReadError::TooLarge);
    }
    Ok(bytes)
}

/// On Unix: `O_NOFOLLOW`, so a link fails the open with `ELOOP`, and
/// `O_NONBLOCK`, so a named pipe opens at once instead of waiting for a
/// writer. The pipe is then refused by its type.
#[cfg(unix)]
fn open_no_follow(path: &Path) -> io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
}

/// On Windows: `FILE_FLAG_OPEN_REPARSE_POINT`, so a link opens as itself,
/// not as its target. It is then refused by its attributes.
/// `FILE_FLAG_BACKUP_SEMANTICS` lets a folder, or a junction, open at all,
/// so the handle can say what it is. Without it a folder fails the open
/// with an error that reads as a failed read, not as "no file".
#[cfg(windows)]
fn open_no_follow(path: &Path) -> io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    /// `FILE_FLAG_OPEN_REPARSE_POINT` of the Windows API.
    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    /// `FILE_FLAG_BACKUP_SEMANTICS` of the Windows API.
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)
}

/// Whether the open failed because the last component is a link.
#[cfg(unix)]
fn is_link_refused(e: &io::Error) -> bool {
    e.raw_os_error() == Some(libc::ELOOP)
}

/// On Windows a link opens as itself, so no open fails for it.
#[cfg(windows)]
fn is_link_refused(_: &io::Error) -> bool {
    false
}

/// On Unix the open never returns a link: `O_NOFOLLOW` refused it.
#[cfg(unix)]
fn is_reparse(_: &std::fs::Metadata) -> bool {
    false
}

/// Whether the handle is a reparse point: a symbolic link, a junction, or
/// any other kind, by `FILE_ATTRIBUTE_REPARSE_POINT`.
#[cfg(windows)]
fn is_reparse(md: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    /// `FILE_ATTRIBUTE_REPARSE_POINT` of the Windows API.
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
    md.file_type().is_symlink() || md.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    /// A folder of the test's own, removed on drop, so a failing test
    /// cleans up too. The name holds the process and a counter.
    struct Scratch(PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    impl std::ops::Deref for Scratch {
        type Target = Path;
        fn deref(&self) -> &Path {
            &self.0
        }
    }

    fn scratch(name: &str) -> Scratch {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static N: AtomicUsize = AtomicUsize::new(0);
        let d = std::env::temp_dir().join(format!(
            "studio-untrusted-{name}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        Scratch(d)
    }

    #[test]
    fn a_regular_file_within_the_limit_is_read() {
        let d = scratch("ok");
        fs::write(d.join("f"), b"four").unwrap();
        assert_eq!(read(&d.join("f"), 4).unwrap(), b"four");
    }

    #[test]
    fn a_file_over_the_limit_is_refused_by_its_handle() {
        let d = scratch("big");
        fs::write(d.join("f"), b"five!").unwrap();
        assert!(matches!(read(&d.join("f"), 4), Err(ReadError::TooLarge)));
        // The open refuses it before a byte is read.
        assert!(matches!(open(&d.join("f"), 4), Err(ReadError::TooLarge)));
    }

    #[test]
    fn a_folder_and_a_missing_file_are_refused() {
        let d = scratch("dir");
        assert!(matches!(
            read(&d.join("gone"), 4),
            Err(ReadError::Io(e)) if e.kind() == io::ErrorKind::NotFound
        ));
        fs::create_dir(d.join("sub")).unwrap();
        assert!(read(&d.join("sub"), 4).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_link_in_place_of_the_file_is_refused() {
        let d = scratch("link");
        fs::write(d.join("real"), b"outside").unwrap();
        std::os::unix::fs::symlink(d.join("real"), d.join("link")).unwrap();
        assert!(File::open(d.join("link")).is_ok());
        assert!(matches!(read(&d.join("link"), 64), Err(ReadError::Link)));
    }

    #[cfg(unix)]
    #[test]
    fn a_pipe_in_place_of_the_file_is_refused_without_blocking() {
        use std::os::unix::fs::OpenOptionsExt;
        let d = scratch("fifo");
        let fifo = d.join("pipe");
        let made = std::process::Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .unwrap();
        assert!(made.success());
        let (tx, rx) = std::sync::mpsc::channel();
        let at = fifo.clone();
        std::thread::spawn(move || {
            let _ = tx.send(read(&at, 64).map(|_| ()));
        });
        let got = rx.recv_timeout(std::time::Duration::from_secs(5));
        // Unblock a thread still in the open, so the test process can end.
        let _ = OpenOptions::new()
            .write(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(&fifo);
        assert!(matches!(got, Ok(Err(ReadError::NotFile))), "{got:?}");
    }
}
