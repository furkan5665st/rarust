use std::process::Command;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WhenDoneAction {
    DoNothing,
    ExitRaRust,
    TurnOffPc,
    Hibernate,
    Sleep,
    RestartPc,
}

impl WhenDoneAction {
    pub fn as_index(self) -> usize {
        match self {
            Self::DoNothing => 0,
            Self::ExitRaRust => 1,
            Self::TurnOffPc => 2,
            Self::Hibernate => 3,
            Self::Sleep => 4,
            Self::RestartPc => 5,
        }
    }

    pub fn from_index(idx: usize) -> Self {
        match idx {
            1 => Self::ExitRaRust,
            2 => Self::TurnOffPc,
            3 => Self::Hibernate,
            4 => Self::Sleep,
            5 => Self::RestartPc,
            _ => Self::DoNothing,
        }
    }
}

pub fn execute_power_action(action: WhenDoneAction) -> anyhow::Result<()> {
    match action {
        WhenDoneAction::DoNothing | WhenDoneAction::ExitRaRust => Ok(()),
        #[cfg(windows)]
        WhenDoneAction::TurnOffPc => {
            Command::new("shutdown").args(["/s", "/t", "0"]).spawn()?;
            Ok(())
        }
        #[cfg(windows)]
        WhenDoneAction::RestartPc => {
            Command::new("shutdown").args(["/r", "/t", "0"]).spawn()?;
            Ok(())
        }
        #[cfg(windows)]
        WhenDoneAction::Hibernate => {
            let ok = unsafe { windows_sys::Win32::System::Power::SetSuspendState(true, false, false) };
            if !ok {
                Command::new("shutdown").args(["/h"]).spawn()?;
            }
            Ok(())
        }
        #[cfg(windows)]
        WhenDoneAction::Sleep => {
            let ok = unsafe { windows_sys::Win32::System::Power::SetSuspendState(false, false, false) };
            if !ok {
                anyhow::bail!("Sleep request failed");
            }
            Ok(())
        }
        #[cfg(not(windows))]
        WhenDoneAction::TurnOffPc => run_unix_power_candidates(&[
            ("systemctl", &["poweroff"]),
            ("loginctl", &["poweroff"]),
            ("shutdown", &["-h", "now"]),
            ("poweroff", &[]),
        ]),
        #[cfg(not(windows))]
        WhenDoneAction::RestartPc => run_unix_power_candidates(&[
            ("systemctl", &["reboot"]),
            ("loginctl", &["reboot"]),
            ("shutdown", &["-r", "now"]),
            ("reboot", &[]),
        ]),
        #[cfg(not(windows))]
        WhenDoneAction::Hibernate => run_unix_power_candidates(&[
            ("systemctl", &["hibernate"]),
            ("loginctl", &["hibernate"]),
        ]),
        #[cfg(not(windows))]
        WhenDoneAction::Sleep => run_unix_power_candidates(&[
            ("systemctl", &["suspend"]),
            ("loginctl", &["suspend"]),
            ("pmset", &["sleepnow"]),
        ]),
    }
}

#[cfg(not(windows))]
fn run_unix_power_candidates(candidates: &[(&str, &[&str])]) -> anyhow::Result<()> {
    let mut last_err = String::new();
    for (prog, args) in candidates {
        match Command::new(prog).args(*args).status() {
            Ok(status) if status.success() => return Ok(()),
            Ok(status) => {
                last_err = format!("{prog} exited with {status}");
            }
            Err(e) => {
                last_err = format!("{prog}: {e}");
            }
        }
    }
    anyhow::bail!("Power action failed ({last_err})")
}
