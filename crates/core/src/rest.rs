//! When indexing should rest. Only what Windows itself says is used: whether a full-screen program or a presentation has
//! the screen (`SHQueryUserNotificationState`), whether battery saver is on, and how busy the processor is with work
//! that is not Effodio's own. No window title, program name or file is ever looked at.

/// Why indexing rests. The words are the ones the window and the tray show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    Fullscreen,
    Saver,
    Load,
}

impl Reason {
    pub fn word(self) -> &'static str {
        match self {
            Reason::Fullscreen => "fullscreen",
            Reason::Saver => "saver",
            Reason::Load => "load",
        }
    }
}

/// What one look at the computer found.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Signals {
    /// A full-screen program (a game, a video) or a presentation has the screen.
    pub screen_busy: bool,
    /// Windows battery saver is on.
    pub saver: bool,
    /// Share of the processor used by everything except Effodio's own helper, 0 to 1; None when it could not be told.
    pub other_load: Option<f32>,
}

/// Above this share of the processor, used by others, indexing rests; below `CALM` it goes on again. Two looks in a row
/// each way, so a short burst (a compile, a page loading) does not make it flicker.
pub const BUSY: f32 = 0.80;
pub const CALM: f32 = 0.60;

#[derive(Default, Debug)]
pub struct Rest {
    high: u8,
    low: u8,
    loaded: bool,
}

impl Rest {
    /// The reason to rest now, or None. A full screen and battery saver count at once; load needs two looks.
    pub fn step(&mut self, now: Signals) -> Option<Reason> {
        match now.other_load {
            Some(load) if load >= BUSY => {
                self.high = self.high.saturating_add(1);
                self.low = 0;
                if self.high >= 2 {
                    self.loaded = true;
                }
            }
            Some(load) if load <= CALM => {
                self.low = self.low.saturating_add(1);
                self.high = 0;
                if self.low >= 2 {
                    self.loaded = false;
                }
            }
            _ => {
                self.high = 0;
                self.low = 0;
            }
        }
        if now.screen_busy {
            Some(Reason::Fullscreen)
        } else if now.saver {
            Some(Reason::Saver)
        } else if self.loaded {
            Some(Reason::Load)
        } else {
            None
        }
    }
}

#[cfg(windows)]
mod native {
    use super::Signals;
    use windows::Win32::Foundation::{CloseHandle, FILETIME};
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    use windows::Win32::System::Threading::{
        GetProcessTimes, GetSystemTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::Win32::UI::Shell::{
        SHQueryUserNotificationState, QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN,
    };

    fn ticks(time: FILETIME) -> u64 {
        (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime)
    }

    /// Looks at the computer. Each call is a few system calls; the first one only fills in the starting point of the load.
    #[derive(Default)]
    pub struct Probe {
        last: Option<(u64, u64, u64)>,
        own: Option<(u32, u64)>,
    }

    impl Probe {
        /// `own`: the process id of Effodio's helper, whose share is not counted as the others' load.
        pub fn look(&mut self, own: Option<u32>) -> Signals {
            let screen_busy = unsafe { SHQueryUserNotificationState() }
                .map(|state| {
                    state == QUNS_BUSY || state == QUNS_RUNNING_D3D_FULL_SCREEN || state == QUNS_PRESENTATION_MODE
                })
                .unwrap_or(false);
            let mut power = SYSTEM_POWER_STATUS::default();
            let saver = unsafe { GetSystemPowerStatus(&mut power) }.is_ok() && power.SystemStatusFlag == 1;
            Signals { screen_busy, saver, other_load: self.load(own) }
        }

        fn load(&mut self, own: Option<u32>) -> Option<f32> {
            let (mut idle, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default());
            unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }.ok()?;
            let now = (ticks(idle), ticks(kernel), ticks(user));
            // Kernel time includes idle time.
            let mine = own.and_then(|pid| unsafe {
                let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
                let (mut made, mut gone, mut kernel, mut user) =
                    (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
                let ok = GetProcessTimes(handle, &mut made, &mut gone, &mut kernel, &mut user).is_ok();
                let _ = CloseHandle(handle);
                ok.then(|| (pid, ticks(kernel) + ticks(user)))
            });
            let before = self.last.replace(now);
            let before_own = std::mem::replace(&mut self.own, mine);
            let (idle0, kernel0, user0) = before?;
            let total = (now.1 + now.2).saturating_sub(kernel0 + user0);
            if total == 0 {
                return None;
            }
            let busy = total.saturating_sub(now.0.saturating_sub(idle0));
            let ours = match (before_own, mine) {
                (Some((a, t0)), Some((b, t1))) if a == b => t1.saturating_sub(t0),
                _ => 0,
            };
            Some((busy.saturating_sub(ours) as f64 / total as f64).clamp(0.0, 1.0) as f32)
        }
    }
}

#[cfg(not(windows))]
mod native {
    use super::Signals;
    #[derive(Default)]
    pub struct Probe;
    impl Probe {
        pub fn look(&mut self, _own: Option<u32>) -> Signals {
            Signals::default()
        }
    }
}

pub use native::Probe;

#[cfg(test)]
mod tests {
    use super::*;

    fn load(value: f32) -> Signals {
        Signals { other_load: Some(value), ..Default::default() }
    }

    #[test]
    fn a_full_screen_or_battery_saver_rests_at_once_and_ends_at_once() {
        let mut rest = Rest::default();
        assert_eq!(rest.step(Signals { screen_busy: true, ..Default::default() }), Some(Reason::Fullscreen));
        assert_eq!(rest.step(Signals { saver: true, ..Default::default() }), Some(Reason::Saver));
        assert_eq!(rest.step(Signals::default()), None);
    }

    #[test]
    fn load_needs_two_looks_each_way_so_a_burst_does_not_make_it_flicker() {
        let mut rest = Rest::default();
        assert_eq!(rest.step(load(0.95)), None);
        assert_eq!(rest.step(load(0.30)), None, "one burst");
        assert_eq!(rest.step(load(0.95)), None);
        assert_eq!(rest.step(load(0.90)), Some(Reason::Load));
        assert_eq!(rest.step(load(0.70)), Some(Reason::Load), "between the two limits it stays as it was");
        assert_eq!(rest.step(load(0.40)), Some(Reason::Load));
        assert_eq!(rest.step(load(0.40)), None);
    }

    #[test]
    fn not_knowing_the_load_never_rests() {
        let mut rest = Rest::default();
        for _ in 0..5 {
            assert_eq!(rest.step(Signals::default()), None);
        }
    }

    #[cfg(windows)]
    #[test]
    fn the_probe_answers_on_this_computer() {
        let mut probe = Probe::default();
        let first = probe.look(None);
        assert!(first.other_load.is_none(), "the first look has nothing to compare with");
        std::thread::sleep(std::time::Duration::from_millis(150));
        let second = probe.look(Some(std::process::id()));
        let load = second.other_load.expect("the load is told on the second look");
        assert!((0.0..=1.0).contains(&load));
    }
}
