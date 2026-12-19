//! The system's folder picker and file manager.

use std::path::{Path, PathBuf};

/// Asks for a folder, starting in `start`, and hands the choice (`None` when
/// cancelled) to `done`. Call from the UI thread. On macOS and Windows the
/// dialog is modal and `done` runs before this returns; on Linux the portal's
/// dialog is another process, so it's waited for on a thread of its own and
/// the window keeps drawing (and answering the compositor) meanwhile.
pub fn pick(message: &str, start: &Path, done: impl FnOnce(Option<PathBuf>) + Send + 'static) {
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let dialog = rfd::FileDialog::new().set_title(message).set_directory(start);
        let spawned = std::thread::Builder::new().name("folder-picker".into()).spawn(move || done(dialog.pick_folder()));
        if let Err(e) = spawned {
            tracing::warn!("folder picker: {e}");
        }
    }
    #[cfg(not(all(unix, not(target_os = "macos"))))]
    done(modal(message, start));
}

/// The folder itself, for one that will only be read. In a Flatpak the file
/// chooser asks for write access too, so a folder the sandbox shows read-only
/// (`~/Music`) comes back as a document under `/run/user/<uid>/doc`: slower,
/// and silent when its files change, so it couldn't be watched. The document
/// names the real folder, which is used if it's there to read.
pub fn readable(chosen: PathBuf) -> PathBuf {
    #[cfg(target_os = "linux")]
    if let Some(real) = host_path(&chosen).filter(|real| same_listing(real, &chosen)) {
        return real;
    }
    chosen
}

/// Where the document portal says a document really is.
#[cfg(target_os = "linux")]
fn host_path(document: &Path) -> Option<PathBuf> {
    use std::os::unix::ffi::{OsStrExt, OsStringExt};
    let path = std::ffi::CString::new(document.as_os_str().as_bytes()).ok()?;
    let mut value = vec![0u8; libc::PATH_MAX as usize];
    // SAFETY: both names are NUL-terminated, and the value is written within
    // the buffer whose length is passed.
    let len = unsafe { libc::getxattr(path.as_ptr(), c"user.document-portal.host-path".as_ptr(), value.as_mut_ptr().cast(), value.len()) };
    value.truncate(usize::try_from(len).ok()?);
    if value.last() == Some(&0) {
        value.pop();
    }
    Some(PathBuf::from(std::ffi::OsString::from_vec(value))).filter(|p| p.is_absolute())
}

/// Whether `a` and `b` hold the same names. The sandbox may have another
/// folder of its own at the host's path (`/usr`, `/tmp`), or none.
#[cfg(any(target_os = "linux", test))]
fn same_listing(a: &Path, b: &Path) -> bool {
    let names = |dir: &Path| -> std::io::Result<std::collections::BTreeSet<_>> { std::fs::read_dir(dir)?.map(|e| Ok(e?.file_name())).collect() };
    matches!((names(a), names(b)), (Ok(a), Ok(b)) if a == b)
}

#[cfg(target_os = "macos")]
fn modal(message: &str, start: &Path) -> Option<PathBuf> {
    use objc2::MainThreadMarker;
    use objc2_app_kit::NSOpenPanel;
    use objc2_foundation::{NSString, NSURL};

    let mtm = MainThreadMarker::new()?;
    let panel = NSOpenPanel::openPanel(mtm);
    panel.setCanChooseDirectories(true);
    panel.setCanChooseFiles(false);
    panel.setCanCreateDirectories(true);
    panel.setAllowsMultipleSelection(false);
    panel.setPrompt(Some(&NSString::from_str("Choose")));
    panel.setMessage(Some(&NSString::from_str(message)));
    let start = NSURL::fileURLWithPath(&NSString::from_str(&start.to_string_lossy()));
    panel.setDirectoryURL(Some(&start));
    // NSModalResponseOK
    if panel.runModal() != 1 {
        return None;
    }
    let path = panel.URL()?.path()?;
    Some(PathBuf::from(path.to_string()))
}

/// The common item dialog.
#[cfg(windows)]
fn modal(message: &str, start: &Path) -> Option<PathBuf> {
    rfd::FileDialog::new().set_title(message).set_directory(start).pick_folder()
}

/// What the system's file manager is called, for "Show in ...".
pub const FILE_MANAGER: &str = if cfg!(target_os = "macos") {
    "Finder"
} else if cfg!(windows) {
    "File Explorer"
} else {
    "File Manager"
};

/// Asks where to save an exported `.m3u` playlist (`suggested_name`, starting in
/// `start`) and hands the chosen path (`None` when cancelled) to `done`.
pub fn save_m3u(suggested_name: &str, start: &Path, done: impl FnOnce(Option<PathBuf>) + Send + 'static) {
    let file_name =
        if suggested_name.ends_with(".m3u") || suggested_name.ends_with(".m3u8") { suggested_name.to_owned() } else { format!("{suggested_name}.m3u") };
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let dialog =
            rfd::FileDialog::new().set_title("Export playlist").set_directory(start).set_file_name(&file_name).add_filter("M3U playlist", &["m3u", "m3u8"]);
        let spawned = std::thread::Builder::new().name("m3u-save".into()).spawn(move || done(dialog.save_file()));
        if let Err(e) = spawned {
            tracing::warn!("save dialog: {e}");
        }
    }
    #[cfg(not(all(unix, not(target_os = "macos"))))]
    done(modal_save(&file_name, start));
}

#[cfg(target_os = "macos")]
fn modal_save(file_name: &str, start: &Path) -> Option<PathBuf> {
    use objc2::MainThreadMarker;
    use objc2_app_kit::NSSavePanel;
    use objc2_foundation::{NSString, NSURL};

    let mtm = MainThreadMarker::new()?;
    let panel = NSSavePanel::savePanel(mtm);
    panel.setCanCreateDirectories(true);
    panel.setPrompt(Some(&NSString::from_str("Export")));
    panel.setMessage(Some(&NSString::from_str("Export playlist as M3U")));
    panel.setNameFieldStringValue(&NSString::from_str(file_name));
    let start = NSURL::fileURLWithPath(&NSString::from_str(&start.to_string_lossy()));
    panel.setDirectoryURL(Some(&start));
    if panel.runModal() != 1 {
        return None;
    }
    let path = panel.URL()?.path()?;
    Some(PathBuf::from(path.to_string()))
}

#[cfg(windows)]
fn modal_save(file_name: &str, start: &Path) -> Option<PathBuf> {
    rfd::FileDialog::new().set_title("Export playlist").set_directory(start).set_file_name(file_name).add_filter("M3U playlist", &["m3u", "m3u8"]).save_file()
}

/// Opens `dir` in the file manager.
pub fn reveal(dir: &Path) -> std::io::Result<()> {
    let opener = if cfg!(target_os = "macos") {
        "open"
    } else if cfg!(windows) {
        "explorer"
    } else {
        "xdg-open"
    };
    std::process::Command::new(opener).arg(dir).spawn().map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_that_is_no_document_is_used_as_chosen() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(readable(dir.path().to_owned()), dir.path());
        let gone = dir.path().join("gone");
        assert_eq!(readable(gone.clone()), gone);
    }

    #[test]
    fn a_folder_stands_in_for_another_only_with_the_same_contents() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("a"), dir.path().join("b"));
        for d in [&a, &b] {
            std::fs::create_dir_all(d.join("Album")).unwrap();
        }
        assert!(same_listing(&a, &b));
        std::fs::write(b.join("song.flac"), b"").unwrap();
        assert!(!same_listing(&a, &b));
        assert!(!same_listing(&a, &dir.path().join("gone")), "the sandbox doesn't have it");
    }

    /// A document as the portal shows it: the attribute names the real folder.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_document_gives_way_to_the_real_folder_when_that_can_be_read() {
        use std::os::unix::ffi::OsStrExt;
        let dir = tempfile::tempdir().unwrap();
        let (music, document) = (dir.path().join("Music"), dir.path().join("doc"));
        for d in [&music, &document] {
            std::fs::create_dir_all(d.join("Album")).unwrap();
        }
        let path = std::ffi::CString::new(document.as_os_str().as_bytes()).unwrap();
        let value = music.as_os_str().as_bytes();
        let set = unsafe { libc::setxattr(path.as_ptr(), c"user.document-portal.host-path".as_ptr(), value.as_ptr().cast(), value.len(), 0) };
        if set != 0 {
            return eprintln!("skipped: no user attributes on this filesystem");
        }
        assert_eq!(readable(document.clone()), music);
        std::fs::remove_dir_all(&music).unwrap();
        assert_eq!(readable(document.clone()), document, "outside the sandbox, the document is the way in");
    }
}
