//! Which helper process left a mark in the index, and whether it still runs: its number, and when it began (Windows
//! gives the number of an ended process to the next one).

/// This process, as it signs a mark.
pub fn me() -> (i64, i64) {
    let pid = std::process::id();
    (i64::from(pid), born(pid).unwrap_or(0))
}

/// Whether the process that signed a mark with these two still runs.
pub fn runs(pid: i64, began: i64) -> bool {
    u32::try_from(pid).ok().filter(|pid| *pid != 0).and_then(born) == Some(began)
}

/// When a running process began; `None` when there is none with this number (or it isn't this person's).
#[cfg(windows)]
fn born(pid: u32) -> Option<i64> {
    use windows_sys::Win32::Foundation::{CloseHandle, FALSE, FILETIME, STILL_ACTIVE};
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    // SAFETY: asks for a handle to a process by its number; null when it can't be had.
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, pid) };
    if process.is_null() {
        return None;
    }
    let nothing = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
    let (mut began, mut ended, mut kernel, mut user) = (nothing, nothing, nothing, nothing);
    let mut code = 0u32;
    // SAFETY: the handle is live and every out-pointer is a live local.
    let known = unsafe {
        GetProcessTimes(process, &raw mut began, &raw mut ended, &raw mut kernel, &raw mut user) != FALSE
            && GetExitCodeProcess(process, &raw mut code) != FALSE
    };
    // SAFETY: the handle is ours and closed once.
    unsafe { CloseHandle(process) };
    (known && code == STILL_ACTIVE as u32)
        .then(|| (i64::from(began.dwHighDateTime) << 32) | i64::from(began.dwLowDateTime))
}

#[cfg(not(windows))]
fn born(pid: u32) -> Option<i64> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // The name of the program stands in brackets and may hold spaces; what follows it is counted from there.
    stat.rsplit_once(')')?.1.split_whitespace().nth(19)?.parse().ok()
}

#[cfg(test)]
mod tests {
    #[test]
    fn this_process_runs_and_one_that_began_at_another_time_does_not() {
        let (pid, began) = super::me();
        assert!(super::runs(pid, began));
        assert!(!super::runs(pid, began + 1));
        assert!(!super::runs(0, 0));
    }

    #[test]
    #[cfg(windows)]
    fn a_process_that_ended_does_not_run_even_while_someone_still_holds_it() {
        let mut child = std::process::Command::new("cmd.exe").args(["/c", "exit 0"]).spawn().unwrap();
        let pid = child.id();
        child.wait().unwrap();
        assert_eq!(super::born(pid), None);
    }
}
