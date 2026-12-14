//! Moving one named file to the Recycle Bin, and nothing else.
//!
//! Windows deletes for good, without asking, when a place has no Recycle Bin (a network drive, a stick, a drive with the
//! bin switched off) or when the file is too large for it. So the move is made as an operation whose every step is
//! watched: the file is only touched when the shell says it will be recycled, and it counts as recycled only when
//! there is a new item in the bin. In every other case the file stays exactly where it is.
//!
//! Two layers, so that no one thing has to be right: a place that is not a local fixed drive is refused before the shell
//! is asked at all, and the shell is then stopped by the watcher before it deletes anything that cannot be recycled.
//! The shell's own question ("delete for good?") is switched off, because a window waiting for an answer on a screen
//! nobody looks at is as bad as a deleted file: the watcher is what makes that safe.

use std::fmt;

/// The file's place has no Recycle Bin, so nothing was done.
#[derive(Debug)]
pub struct NoRecycleBin;

impl fmt::Display for NoRecycleBin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("this place has no Recycle Bin, so the file was left where it is")
    }
}

impl std::error::Error for NoRecycleBin {}

#[cfg(windows)]
pub use imp::{recycle_bin, recycle_bin_item};

#[cfg(not(windows))]
pub fn recycle_bin(_path: &std::path::Path) -> anyhow::Result<()> {
    anyhow::bail!("the Recycle Bin is only used on Windows")
}

#[cfg(windows)]
mod imp {
    use super::NoRecycleBin;
    use anyhow::{anyhow, bail, Result};
    use std::cell::RefCell;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use std::rc::Rc;
    use windows::core::{implement, PCWSTR};
    use windows::Win32::Foundation::E_ABORT;
    use windows::Win32::Storage::FileSystem::GetDriveTypeW;
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
    };

    /// What `GetDriveTypeW` answers for a local fixed drive.
    const DRIVE_FIXED: u32 = 3;

    use windows::Win32::UI::Shell::{
        FileOperation, IFileOperation, IFileOperationProgressSink, IFileOperationProgressSink_Impl, IShellItem,
        SHCreateItemFromParsingName, FILEOPERATION_FLAGS, FOFX_EARLYFAILURE, FOFX_RECYCLEONDELETE, FOF_ALLOWUNDO,
        FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, SIGDN_FILESYSPATH, TSF_DELETE_RECYCLE_IF_POSSIBLE,
    };

    #[derive(Default)]
    struct State {
        /// The shell did not say that the file would be recycled: it was stopped before it was touched.
        refused: bool,
        /// Where the file now is in the bin, once the shell has made the new item.
        in_bin: Option<String>,
    }

    #[implement(IFileOperationProgressSink)]
    struct Watch(Rc<RefCell<State>>);

    #[allow(non_snake_case)]
    impl IFileOperationProgressSink_Impl for Watch_Impl {
        fn StartOperations(&self) -> windows::core::Result<()> {
            Ok(())
        }
        fn FinishOperations(&self, _result: windows::core::HRESULT) -> windows::core::Result<()> {
            Ok(())
        }
        fn PreRenameItem(&self, _: u32, _: Option<&IShellItem>, _: &PCWSTR) -> windows::core::Result<()> {
            Err(E_ABORT.into())
        }
        fn PostRenameItem(
            &self, _: u32, _: Option<&IShellItem>, _: &PCWSTR, _: windows::core::HRESULT, _: Option<&IShellItem>,
        ) -> windows::core::Result<()> {
            Ok(())
        }
        fn PreMoveItem(
            &self, _: u32, _: Option<&IShellItem>, _: Option<&IShellItem>, _: &PCWSTR,
        ) -> windows::core::Result<()> {
            Err(E_ABORT.into())
        }
        fn PostMoveItem(
            &self, _: u32, _: Option<&IShellItem>, _: Option<&IShellItem>, _: &PCWSTR, _: windows::core::HRESULT,
            _: Option<&IShellItem>,
        ) -> windows::core::Result<()> {
            Ok(())
        }
        fn PreCopyItem(
            &self, _: u32, _: Option<&IShellItem>, _: Option<&IShellItem>, _: &PCWSTR,
        ) -> windows::core::Result<()> {
            Err(E_ABORT.into())
        }
        fn PostCopyItem(
            &self, _: u32, _: Option<&IShellItem>, _: Option<&IShellItem>, _: &PCWSTR, _: windows::core::HRESULT,
            _: Option<&IShellItem>,
        ) -> windows::core::Result<()> {
            Ok(())
        }
        fn PreDeleteItem(&self, flags: u32, _item: Option<&IShellItem>) -> windows::core::Result<()> {
            if flags & TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32 == 0 {
                self.0.borrow_mut().refused = true;
                return Err(E_ABORT.into());
            }
            Ok(())
        }
        fn PostDeleteItem(
            &self, _flags: u32, _item: Option<&IShellItem>, result: windows::core::HRESULT, new: Option<&IShellItem>,
        ) -> windows::core::Result<()> {
            if result.is_ok() {
                if let Some(new) = new {
                    // SAFETY: `new` is a live item handed to us by the shell for this call.
                    if let Ok(name) = unsafe { new.GetDisplayName(SIGDN_FILESYSPATH) } {
                        // SAFETY: the shell allocated the string with the COM allocator; it is read once and freed.
                        let text = unsafe { name.to_string().unwrap_or_default() };
                        unsafe { CoTaskMemFree(Some(name.0 as *const _)) };
                        self.0.borrow_mut().in_bin = Some(text);
                    } else {
                        self.0.borrow_mut().in_bin = Some(String::new());
                    }
                }
            }
            Ok(())
        }
        fn PreNewItem(&self, _: u32, _: Option<&IShellItem>, _: &PCWSTR) -> windows::core::Result<()> {
            Err(E_ABORT.into())
        }
        fn PostNewItem(
            &self, _: u32, _: Option<&IShellItem>, _: &PCWSTR, _: &PCWSTR, _: u32, _: windows::core::HRESULT,
            _: Option<&IShellItem>,
        ) -> windows::core::Result<()> {
            Ok(())
        }
        fn UpdateProgress(&self, _: u32, _: u32) -> windows::core::Result<()> {
            Ok(())
        }
        fn ResetTimer(&self) -> windows::core::Result<()> {
            Ok(())
        }
        fn PauseTimer(&self) -> windows::core::Result<()> {
            Ok(())
        }
        fn ResumeTimer(&self) -> windows::core::Result<()> {
            Ok(())
        }
    }

    /// The Windows Recycle Bin, for one named file. Fails with [`NoRecycleBin`] (and touches nothing) where there is none.
    pub fn recycle_bin(path: &Path) -> Result<()> {
        recycle_bin_item(path).map(|_| ())
    }

    /// Like [`recycle_bin`], and says where the file now is in the bin.
    pub fn recycle_bin_item(path: &Path) -> Result<String> {
        if !on_a_fixed_drive(path) {
            return Err(NoRecycleBin.into());
        }
        shell_move(path)
    }

    /// Whether `path` is on a local fixed drive: a network path, a mapped network drive, a stick, a disc or a RAM disk
    /// has no Recycle Bin the shell can be trusted to use. A path with no drive in it is left to the watcher.
    fn on_a_fixed_drive(path: &Path) -> bool {
        use std::path::{Component, Prefix};
        let Some(Component::Prefix(prefix)) = path.components().next() else { return true };
        let letter = match prefix.kind() {
            Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => letter,
            _ => return false,
        };
        let root: Vec<u16> = format!("{}:\\", letter as char).encode_utf16().chain([0]).collect();
        // SAFETY: `root` ends with a zero and lives through the call.
        unsafe { GetDriveTypeW(PCWSTR(root.as_ptr())) == DRIVE_FIXED }
    }

    /// The move itself, with the watcher; no check of the place is made before it.
    pub(super) fn shell_move(path: &Path) -> Result<String> {
        let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
        wide.push(0);
        // A thread of its own, so the shell gets the apartment it wants whatever the caller's thread was set up for.
        std::thread::spawn(move || {
            // SAFETY: balanced with CoUninitialize below; nothing created here outlives `run`.
            let init = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            let done = run(&wide);
            if init.is_ok() {
                unsafe { CoUninitialize() };
            }
            done
        })
        .join()
        .map_err(|_| anyhow!("the move to the Recycle Bin stopped unexpectedly"))?
    }

    fn run(wide: &[u16]) -> Result<String> {
        // SAFETY: `wide` ends with a zero; every interface below is owned and released at the end of this function.
        unsafe {
            let item: IShellItem = SHCreateItemFromParsingName(PCWSTR(wide.as_ptr()), None)
                .map_err(|e| anyhow!("the file could not be found by the shell ({e})"))?;
            let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_INPROC_SERVER)?;
            // The shell's question is switched off; the watcher stops anything that is not a move to the bin.
            op.SetOperationFlags(FILEOPERATION_FLAGS(
                FOF_ALLOWUNDO.0
                    | FOF_NOCONFIRMATION.0
                    | FOF_NOERRORUI.0
                    | FOF_SILENT.0
                    | FOFX_RECYCLEONDELETE.0
                    | FOFX_EARLYFAILURE.0,
            ))?;
            let state = Rc::new(RefCell::new(State::default()));
            let sink: IFileOperationProgressSink = Watch(state.clone()).into();
            op.DeleteItem(&item, &sink)?;
            let performed = op.PerformOperations();
            if state.borrow().refused {
                return Err(NoRecycleBin.into());
            }
            if let Err(e) = performed {
                bail!("the file could not be moved to the Recycle Bin ({e})");
            }
            if op.GetAnyOperationsAborted()?.as_bool() {
                bail!("the move to the Recycle Bin was stopped");
            }
            let in_bin = state.borrow().in_bin.clone();
            match in_bin {
                Some(place) => Ok(place),
                None => bail!("the shell did not report the file in the Recycle Bin"),
            }
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::os::windows::ffi::OsStrExt;
    use std::path::{Path, PathBuf};
    use windows::core::PCWSTR;
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::UI::Shell::{
        FileOperation, IFileOperation, IShellItem, SHCreateItemFromParsingName, FILEOPERATION_FLAGS,
        FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT,
    };

    fn unique(name: &str) -> String {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        format!("effodio-bin-test-{}-{t}-{name}", std::process::id())
    }

    fn wide(path: &Path) -> Vec<u16> {
        let mut text: Vec<u16> = path.as_os_str().encode_wide().collect();
        text.push(0);
        text
    }

    /// Takes one item out of the bin again (what "Restore" does), so a test leaves nothing in the person's bin.
    fn take_back(in_bin: &str, folder: &Path, name: &str) {
        let (from, to, name) = (wide(Path::new(in_bin)), wide(folder), wide(Path::new(name)));
        std::thread::spawn(move || unsafe {
            let init = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let item: IShellItem = SHCreateItemFromParsingName(PCWSTR(from.as_ptr()), None).unwrap();
            let dest: IShellItem = SHCreateItemFromParsingName(PCWSTR(to.as_ptr()), None).unwrap();
            let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_INPROC_SERVER).unwrap();
            op.SetOperationFlags(FILEOPERATION_FLAGS(FOF_NOCONFIRMATION.0 | FOF_NOERRORUI.0 | FOF_SILENT.0)).unwrap();
            op.MoveItem(&item, &dest, PCWSTR(name.as_ptr()), None).unwrap();
            op.PerformOperations().unwrap();
            if init.is_ok() {
                CoUninitialize();
            }
        })
        .join()
        .unwrap();
    }

    /// A folder on a network path of this PC (the Linux side of WSL), or `None` where there is none.
    fn network_folder() -> Option<PathBuf> {
        let dir = PathBuf::from(r"\\wsl.localhost\Ubuntu\tmp").join(unique("net"));
        std::fs::create_dir_all(&dir).ok()?;
        Some(dir)
    }

    #[test]
    fn a_file_on_a_drive_without_a_bin_is_left_where_it_is() {
        let Some(dir) = network_folder() else { return };
        let file = dir.join("keep.txt");
        std::fs::write(&file, b"the only copy").unwrap();
        // The place is refused before the shell is asked at all.
        let answer = recycle_bin(&file);
        let still_there = std::fs::read(&file).ok();
        let _ = std::fs::remove_file(&file);
        let _ = std::fs::remove_dir(&dir);
        assert_eq!(
            still_there.as_deref(),
            Some(&b"the only copy"[..]),
            "the file must still be there, untouched (the move answered {answer:?})"
        );
        let error = answer.expect_err("the move must say that it could not be done");
        assert!(error.downcast_ref::<NoRecycleBin>().is_some(), "and say why: {error:#}");
    }

    /// The watcher alone, with the check of the place left out: the shell is asked to delete a file on a network path
    /// and must be stopped before it does.
    #[test]
    fn the_watcher_alone_stops_a_delete_that_cannot_be_recycled() {
        let Some(dir) = network_folder() else { return };
        let file = dir.join("keep.txt");
        std::fs::write(&file, b"the only copy").unwrap();
        let answer = super::imp::shell_move(&file);
        let still_there = std::fs::read(&file).ok();
        let _ = std::fs::remove_file(&file);
        let _ = std::fs::remove_dir(&dir);
        assert_eq!(
            still_there.as_deref(),
            Some(&b"the only copy"[..]),
            "the file must still be there (the shell answered {answer:?})"
        );
        assert!(answer.unwrap_err().downcast_ref::<NoRecycleBin>().is_some());
    }

    #[test]
    fn a_file_on_an_ordinary_drive_goes_to_the_bin_and_can_be_taken_back() {
        let dir = tempfile::tempdir().unwrap();
        let name = unique("local.txt");
        let file = dir.path().join(&name);
        std::fs::write(&file, b"a made-up file").unwrap();
        let in_bin = recycle_bin_item(&file).expect("an ordinary drive has a bin");
        assert!(!file.exists(), "the file must have left its place");
        assert!(Path::new(&in_bin).exists(), "and be in the bin at {in_bin}");
        take_back(&in_bin, dir.path(), &name);
        assert_eq!(std::fs::read(&file).unwrap(), b"a made-up file", "taken back, it is the same file");
        assert!(!Path::new(&in_bin).exists(), "and nothing of it is left in the bin");
    }

    #[test]
    fn a_file_that_is_not_there_is_not_a_reason_to_touch_anything() {
        let dir = tempfile::tempdir().unwrap();
        assert!(recycle_bin(&dir.path().join("nothing.txt")).is_err());
    }
}
