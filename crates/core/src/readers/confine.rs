//! Windows only: starts the reader process in an AppContainer (no network, no files but its own program), inside a job
//! that holds its memory, lets it have no child process, takes away the desktop and ends it when the job is closed.
//!
//! Every call into Windows is in this file. The way of working is the one Pellicula confines FFmpeg with: an
//! AppContainer identity of its own for the run, rights given to the program's own files with `icacls` and taken away
//! again afterwards. The reader is never given a right to any file of the person: the bytes of a file are sent to it
//! through a pipe.

use std::ffi::c_void;
use std::fs::File;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{FromRawHandle, RawHandle};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{
    CloseHandle, SetHandleInformation, FALSE, HANDLE, HANDLE_FLAG_INHERIT, TRUE, WAIT_OBJECT_0,
};
use windows_sys::Win32::Foundation::{LocalFree, HLOCAL};
use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows_sys::Win32::Security::Isolation::{
    CreateAppContainerProfile, DeleteAppContainerProfile, DeriveAppContainerSidFromAppContainerName,
};
use windows_sys::Win32::Security::{FreeSid, PSID, SECURITY_ATTRIBUTES, SECURITY_CAPABILITIES};
use windows_sys::Win32::System::JobObjects::{
    CreateJobObjectW, JobObjectBasicUIRestrictions, JobObjectExtendedLimitInformation, SetInformationJobObject,
    TerminateJobObject, JOBOBJECT_BASIC_UI_RESTRICTIONS, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JOB_OBJECT_LIMIT_ACTIVE_PROCESS, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOB_OBJECT_LIMIT_PROCESS_MEMORY,
};
use windows_sys::Win32::System::Pipes::CreatePipe;
use windows_sys::Win32::System::Threading::{
    CreateMutexW, CreateProcessW, DeleteProcThreadAttributeList, GetExitCodeProcess, GetProcessId,
    InitializeProcThreadAttributeList, ReleaseMutex, UpdateProcThreadAttribute, WaitForSingleObject,
    CREATE_UNICODE_ENVIRONMENT, DETACHED_PROCESS, EXTENDED_STARTUPINFO_PRESENT, PROCESS_INFORMATION,
    PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY, PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROC_THREAD_ATTRIBUTE_JOB_LIST,
    PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, STARTF_USESTDHANDLES, STARTUPINFOEXW,
};

/// `PROCESS_CREATION_CHILD_PROCESS_RESTRICTED`: the program may not start another process.
const NO_CHILD_PROCESSES: u32 = 1;
/// Every interface limit of a job: handles, clipboard, system settings, display, atoms, desktops, exit.
const UI_LIMIT_ALL: u32 = 0xFF;
/// `HRESULT_FROM_WIN32(ERROR_ALREADY_EXISTS)`.
const ALREADY_EXISTS: i32 = i32::from_ne_bytes(0x8007_00B7_u32.to_ne_bytes());

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

struct Owned(HANDLE);

impl Owned {
    fn new(handle: HANDLE) -> io::Result<Owned> {
        if handle.is_null() {
            Err(io::Error::last_os_error())
        } else {
            Ok(Owned(handle))
        }
    }
}

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: the handle came from Windows, belongs to this value alone and is closed only here.
        unsafe { CloseHandle(self.0) };
    }
}

/// The name of the container's identity. One for the program, not one for each run: every helper process that starts a
/// reader uses the same, so none of them can take it away from another, and the rights it was given are always the
/// same ones. `forget` takes both away (the uninstaller does).
const NAME: &str = "effodio.reader";

/// The identity the reader runs as.
pub struct Container {
    name: Vec<u16>,
    sid: PSID,
    text: String,
}

// SAFETY: the identity is plain read-only memory owned by this value.
unsafe impl Send for Container {}
// SAFETY: as above; nothing is changed through a shared reference.
unsafe impl Sync for Container {}

fn icacls(target: &str, args: &[&str]) -> io::Result<()> {
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    let status = Command::new(Path::new(&root).join("System32").join("icacls.exe"))
        .arg(target)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!("icacls failed on {target} ({status})")))
    }
}

/// Making the container and giving it its rights is done by one program at a time on the whole computer (a named lock),
/// and by one thread at a time within it: two of them making the same profile and changing the same file's rights at the
/// same moment make Windows answer "file not found" or "catastrophic failure".
static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());

impl Container {
    /// The container for this program, with the right to read and run `program` and the libraries beside it.
    pub fn new(program: &Path) -> io::Result<Container> {
        let _inside = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let name = wide("Local\\effodio.reader.container");
        // SAFETY: a NUL-terminated name and no security attributes: a lock any program of this user can take.
        let lock = Owned::new(unsafe { CreateMutexW(null(), FALSE, name.as_ptr()) })?;
        // SAFETY: the handle is live; waiting at most a minute, the end of an abandoned lock counts as taken.
        unsafe { WaitForSingleObject(lock.0, 60_000) };
        let mut last = None;
        for _ in 0..5 {
            match Container::make(program) {
                Ok(container) => {
                    // SAFETY: this thread took the lock above.
                    unsafe { ReleaseMutex(lock.0) };
                    return Ok(container);
                }
                Err(error) => {
                    last = Some(error);
                    std::thread::sleep(std::time::Duration::from_millis(200));
                }
            }
        }
        // SAFETY: as above.
        unsafe { ReleaseMutex(lock.0) };
        Err(last.unwrap_or_else(|| io::Error::other("the container could not be made")))
    }

    fn make(program: &Path) -> io::Result<Container> {
        let name = wide(NAME);
        let mut sid: PSID = null_mut();
        // SAFETY: `name` is NUL-terminated and outlives the call; no capability is asked for (null, 0), so the
        // container has no network; `sid` receives an identity that `Drop` frees.
        let made =
            unsafe { CreateAppContainerProfile(name.as_ptr(), name.as_ptr(), name.as_ptr(), null(), 0, &raw mut sid) };
        if made == ALREADY_EXISTS {
            // SAFETY: as above, for a profile that exists already.
            let derived = unsafe { DeriveAppContainerSidFromAppContainerName(name.as_ptr(), &raw mut sid) };
            if derived < 0 {
                return Err(io::Error::from_raw_os_error(derived));
            }
        } else if made < 0 {
            return Err(io::Error::from_raw_os_error(made));
        }
        let mut text: *mut u16 = null_mut();
        // SAFETY: `sid` is a valid identity; `text` receives a string freed below with `LocalFree`.
        if unsafe { ConvertSidToStringSidW(sid, &raw mut text) } == FALSE {
            let error = io::Error::last_os_error();
            // SAFETY: `sid` came from the calls above and is not used again.
            unsafe { FreeSid(sid) };
            return Err(error);
        }
        let mut len = 0usize;
        // SAFETY: Windows returned a NUL-terminated string, so reading up to the end stays inside it.
        while unsafe { *text.add(len) } != 0 {
            len += 1;
        }
        // SAFETY: `len` characters were just seen to be readable.
        let text_form = String::from_utf16(unsafe { std::slice::from_raw_parts(text, len) }).unwrap_or_default();
        // SAFETY: allocated by `ConvertSidToStringSidW`, freed once, here.
        unsafe { LocalFree(text as HLOCAL) };
        let container = Container { name, sid, text: text_form };
        // The program and its libraries, and nothing else: the exact files, never the folder with all it holds.
        let folder = program.parent().ok_or_else(|| io::Error::other("the program has no folder"))?;
        let rights = format!("*{}:(RX)", container.text);
        let exe = program.to_string_lossy().into_owned();
        // Often the program's folder is readable by every container already (Program Files), and changing it then needs
        // rights nobody has: the reader then starts, or fails to start, and either is honest.
        let _ = icacls(&exe, &["/grant", &rights]);
        let libraries = folder.join("*.dll").to_string_lossy().into_owned();
        let _ = icacls(&libraries, &["/grant", &rights]);
        Ok(container)
    }

    /// Starts `program` with `arguments` in this container and the job. Its standard input and output are the two
    /// pipe ends returned; its error output goes nowhere.
    pub fn start(&self, program: &Path, arguments: &[String], memory: usize) -> io::Result<Confined> {
        let job = Owned::new(
            // SAFETY: no security attributes and no name: a private job.
            unsafe { CreateJobObjectW(null(), null()) },
        )?;
        // SAFETY: an all-zero value is a valid, empty limit record.
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
        limits.BasicLimitInformation.LimitFlags =
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_ACTIVE_PROCESS | JOB_OBJECT_LIMIT_PROCESS_MEMORY;
        limits.BasicLimitInformation.ActiveProcessLimit = 1;
        limits.ProcessMemoryLimit = memory;
        // SAFETY: `limits` is a live record of the size given, of the kind the class names.
        let set = unsafe {
            SetInformationJobObject(
                job.0,
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast::<c_void>(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        };
        if set == FALSE {
            return Err(io::Error::last_os_error());
        }
        let ui = JOBOBJECT_BASIC_UI_RESTRICTIONS { UIRestrictionsClass: UI_LIMIT_ALL };
        // SAFETY: as above, for the interface limits.
        let set = unsafe {
            SetInformationJobObject(
                job.0,
                JobObjectBasicUIRestrictions,
                (&raw const ui).cast::<c_void>(),
                size_of::<JOBOBJECT_BASIC_UI_RESTRICTIONS>() as u32,
            )
        };
        if set == FALSE {
            return Err(io::Error::last_os_error());
        }

        let (child_in, parent_out) = pipe()?; // what the child reads / what we write
        let (parent_in, child_out) = pipe()?; // what we read / what the child writes
        let nothing = std::fs::OpenOptions::new().write(true).open("NUL")?;
        let child_err = nothing.as_raw_handle_value();
        for handle in [child_in.0, child_out.0, child_err] {
            // SAFETY: the handle is ours and live; only its inheritable flag changes.
            if unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) } == FALSE {
                return Err(io::Error::last_os_error());
            }
        }
        for handle in [parent_out.0, parent_in.0] {
            // SAFETY: as above, taking the flag away from our own ends.
            if unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0) } == FALSE {
                return Err(io::Error::last_os_error());
            }
        }
        let inherit = [child_in.0, child_out.0, child_err];

        let mut bytes = 0usize;
        // SAFETY: the documented first call with a null list asks for the size; it fails by design.
        unsafe { InitializeProcThreadAttributeList(null_mut(), 4, 0, &raw mut bytes) };
        if bytes == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut storage = vec![0u64; bytes.div_ceil(8)];
        let list = storage.as_mut_ptr().cast::<c_void>();
        // SAFETY: `list` points at `bytes` writable, pointer-aligned bytes.
        if unsafe { InitializeProcThreadAttributeList(list, 4, 0, &raw mut bytes) } == FALSE {
            return Err(io::Error::last_os_error());
        }
        struct Attributes(*mut c_void);
        impl Drop for Attributes {
            fn drop(&mut self) {
                // SAFETY: initialised above, deleted once; its storage outlives this value.
                unsafe { DeleteProcThreadAttributeList(self.0) };
            }
        }
        let attributes = Attributes(list);
        let mut capabilities = SECURITY_CAPABILITIES {
            AppContainerSid: self.sid,
            Capabilities: null_mut(),
            CapabilityCount: 0,
            Reserved: 0,
        };
        let mut policy = NO_CHILD_PROCESSES;
        let attribute = |id: u32, value: *const c_void, len: usize| -> io::Result<()> {
            // SAFETY: `list` was initialised for four attributes; `value` points at `len` bytes that live until
            // the process is made, because every value is a local of the enclosing function.
            let done = unsafe { UpdateProcThreadAttribute(list, 0, id as usize, value, len, null_mut(), null()) };
            if done == FALSE {
                Err(io::Error::last_os_error())
            } else {
                Ok(())
            }
        };
        attribute(
            PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES,
            (&raw mut capabilities).cast::<c_void>(),
            size_of::<SECURITY_CAPABILITIES>(),
        )?;
        attribute(PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY, (&raw mut policy).cast::<c_void>(), size_of::<u32>())?;
        // In the job from its first moment: put into it afterwards, a reader would be left behind for good whenever this
        // program ends between the two.
        let jobs = [job.0];
        attribute(PROC_THREAD_ATTRIBUTE_JOB_LIST, jobs.as_ptr().cast::<c_void>(), size_of_val(&jobs))?;
        attribute(PROC_THREAD_ATTRIBUTE_HANDLE_LIST, inherit.as_ptr().cast::<c_void>(), size_of_val(&inherit))?;

        // SAFETY: an all-zero start-up record is valid; the fields that matter are set next.
        let mut startup: STARTUPINFOEXW = unsafe { std::mem::zeroed() };
        startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        startup.StartupInfo.hStdInput = child_in.0;
        startup.StartupInfo.hStdOutput = child_out.0;
        startup.StartupInfo.hStdError = child_err;
        startup.lpAttributeList = list;

        let application: Vec<u16> = program.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
        // A folder every container can open.
        let system = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| "C:\\Windows".into());
        let folder: Vec<u16> = system.join("System32").as_os_str().encode_wide().chain(std::iter::once(0)).collect();
        let mut line: Vec<u16> = Vec::new();
        for (index, argument) in
            std::iter::once(program.to_string_lossy().into_owned()).chain(arguments.iter().cloned()).enumerate()
        {
            if index > 0 {
                line.push(u16::from(b' '));
            }
            line.push(u16::from(b'"'));
            line.extend(argument.encode_utf16());
            line.push(u16::from(b'"'));
        }
        line.push(0);
        // The reader gets none of the helper's surroundings (a key or a secret may stand there): only where Windows is,
        // and the one name Windows asks for to put the container's own folder in its place.
        let mut surroundings: Vec<u16> = Vec::new();
        for name in ["LOCALAPPDATA", "SystemRoot", "windir"] {
            surroundings.extend(format!("{name}={}", system.display()).encode_utf16().chain(std::iter::once(0)));
        }
        surroundings.push(0);
        // SAFETY: an all-zero record is valid and is filled in by the call.
        let mut created: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: both strings are NUL-terminated and `line` is writable; the surroundings end with two NULs; `startup`,
        // its list and what the list points at are live.
        let started = unsafe {
            CreateProcessW(
                application.as_ptr(),
                line.as_mut_ptr(),
                null(),
                null(),
                TRUE,
                EXTENDED_STARTUPINFO_PRESENT | DETACHED_PROCESS | CREATE_UNICODE_ENVIRONMENT,
                surroundings.as_ptr().cast::<c_void>(),
                folder.as_ptr(),
                &raw const startup.StartupInfo,
                &raw mut created,
            )
        };
        drop(attributes);
        if started == FALSE {
            return Err(io::Error::last_os_error());
        }
        let process = Owned(created.hProcess);
        drop(Owned(created.hThread));
        drop(child_in);
        drop(child_out);
        drop(nothing);
        // SAFETY: the ends are ours, live and no one else owns them; `File` closes them.
        let (stdin, stdout) = unsafe {
            (
                File::from_raw_handle(parent_out.release() as RawHandle),
                File::from_raw_handle(parent_in.release() as RawHandle),
            )
        };
        Ok(Confined { process, job, stdin: Some(stdin), stdout: Some(stdout) })
    }
}

impl Drop for Container {
    fn drop(&mut self) {
        // SAFETY: `sid` came from Windows and is freed once. The profile itself stays: other helper processes use it.
        unsafe { FreeSid(self.sid) };
    }
}

/// Takes the container and the rights it was given away: the program's own files lose its entry and the profile is
/// deleted. Nothing of the person's is touched.
pub fn forget(program: &Path) -> io::Result<()> {
    let container = Container::new(program)?;
    let rights = format!("*{}", container.text);
    let folder = program.parent().ok_or_else(|| io::Error::other("the program has no folder"))?;
    let _ = icacls(&program.to_string_lossy(), &["/remove", &rights]);
    let _ = icacls(&folder.join("*.dll").to_string_lossy(), &["/remove", &rights]);
    // SAFETY: `name` is NUL-terminated.
    let deleted = unsafe { DeleteAppContainerProfile(container.name.as_ptr()) };
    if deleted < 0 {
        return Err(io::Error::from_raw_os_error(deleted));
    }
    Ok(())
}

trait RawValue {
    fn as_raw_handle_value(&self) -> HANDLE;
}

impl RawValue for File {
    fn as_raw_handle_value(&self) -> HANDLE {
        use std::os::windows::io::AsRawHandle;
        self.as_raw_handle() as HANDLE
    }
}

struct End(HANDLE);

impl End {
    fn release(self) -> HANDLE {
        let handle = self.0;
        std::mem::forget(self);
        handle
    }
}

impl Drop for End {
    fn drop(&mut self) {
        // SAFETY: the handle is owned by this value and closed once.
        unsafe { CloseHandle(self.0) };
    }
}

/// An anonymous pipe: (read end, write end).
fn pipe() -> io::Result<(End, End)> {
    let attributes = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: null_mut(),
        bInheritHandle: TRUE,
    };
    let (mut read, mut write): (HANDLE, HANDLE) = (null_mut(), null_mut());
    // SAFETY: both out-pointers are live locals; the attributes are a live record.
    if unsafe { CreatePipe(&raw mut read, &raw mut write, &raw const attributes, 1 << 16) } == FALSE {
        return Err(io::Error::last_os_error());
    }
    Ok((End(read), End(write)))
}

/// A running confined reader. Dropping it ends it.
pub struct Confined {
    process: Owned,
    job: Owned,
    pub stdin: Option<File>,
    pub stdout: Option<File>,
}

// SAFETY: the handles are used from one thread at a time (the pool's lock) and ending a job is thread-safe.
unsafe impl Send for Confined {}

impl Confined {
    /// Ends the reader and everything in its job, at once.
    pub fn kill(&self) {
        // SAFETY: the job handle is live.
        unsafe { TerminateJobObject(self.job.0, 0xE0DE_0001) };
    }

    pub fn pid(&self) -> Option<u32> {
        // SAFETY: the process handle is live.
        let pid = unsafe { GetProcessId(self.process.0) };
        (pid != 0).then_some(pid)
    }

    /// How the process ended, if it has: its exit code.
    pub fn exit_code(&self) -> Option<u32> {
        // SAFETY: the process handle is live; a zero wait only asks whether it is over.
        if unsafe { WaitForSingleObject(self.process.0, 2000) } != WAIT_OBJECT_0 {
            return None;
        }
        let mut code = 0u32;
        // SAFETY: the process has ended; `code` is a live u32.
        (unsafe { GetExitCodeProcess(self.process.0, &raw mut code) } != FALSE).then_some(code)
    }
}

impl Drop for Confined {
    fn drop(&mut self) {
        self.kill();
    }
}
