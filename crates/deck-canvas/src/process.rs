//! Which Claude Code process this one serves, on Linux and on Windows.

/// A running process. Its id alone can be used again, also by the first processes of a restarted
/// container, so its start time is part of what it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Process {
    pub pid: u32,
    started: u64,
}

/// `<pid>-<start>-<namespace>`, a file name on both systems.
impl std::fmt::Display for Process {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}-{}-{}", self.pid, self.started, system::namespace())
    }
}

/// What the system says of a process that has not ended.
struct About {
    process: Process,
    /// The program's name, in lower case and without `.exe`.
    name: String,
    parent: u32,
}

impl Process {
    pub fn find(pid: u32) -> Option<Self> {
        Some(system::about(pid)?.process)
    }

    pub fn is_running(&self) -> bool {
        Self::find(self.pid).as_ref() == Some(self)
    }

    /// The Claude process that started this one, itself or through a shell.
    pub fn claude() -> Option<Self> {
        const SHELLS: [&str; 9] =
            ["sh", "bash", "dash", "zsh", "ksh", "env", "cmd", "powershell", "pwsh"];
        let mut child = system::about(std::process::id())?;
        loop {
            let parent = system::about(child.parent)?;
            // Windows still tells the id of a parent that has ended, which another may have by now.
            if parent.process.started > child.process.started {
                return None;
            }
            if !SHELLS.contains(&parent.name.as_str()) {
                return Some(parent.process);
            }
            child = parent;
        }
    }

    /// The words of the command that started it, when the system tells them.
    pub(crate) fn args(&self) -> Option<Vec<String>> {
        system::args(self.pid)
    }
}

pub(crate) use system::namespace;

#[cfg(unix)]
mod system {
    use super::{About, Process};

    /// Where this process's ids count: a container that shares the project folder has ids of its own.
    pub(crate) fn namespace() -> String {
        let link = std::fs::read_link("/proc/self/ns/pid").unwrap_or_default();
        link.to_string_lossy().chars().filter(char::is_ascii_digit).collect()
    }

    pub(super) fn about(pid: u32) -> Option<About> {
        let text = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        // The name is in brackets, and may hold spaces and brackets of its own.
        let (name, rest) = text.split_once('(')?.1.rsplit_once(')')?;
        let fields: Vec<&str> = rest.split_whitespace().collect();
        if matches!(*fields.first()?, "Z" | "X") {
            return None;
        }
        let started = fields.get(19)?.parse().ok()?;
        Some(About {
            process: Process { pid, started },
            name: name.to_lowercase(),
            parent: fields.get(1)?.parse().ok()?,
        })
    }

    pub(super) fn args(pid: u32) -> Option<Vec<String>> {
        let bytes = std::fs::read(format!("/proc/{pid}/cmdline")).ok()?;
        let args = bytes.split(|b| *b == 0).filter(|arg| !arg.is_empty());
        Some(args.map(|arg| String::from_utf8_lossy(arg).into_owned()).collect())
    }
}

#[cfg(windows)]
mod system {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};

    use windows_sys::Wdk::System::Threading::{
        NtQueryInformationProcess, ProcessCommandLineInformation,
    };
    use windows_sys::Win32::Foundation::{
        FILETIME, INVALID_HANDLE_VALUE, LocalFree, UNICODE_STRING, WAIT_TIMEOUT,
    };
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Threading::{
        GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
        WaitForSingleObject,
    };
    use windows_sys::Win32::UI::Shell::CommandLineToArgvW;

    use super::{About, Process};

    /// All of Windows counts its processes together. WSL, which can share the project folder, has
    /// ids of its own, and its namespaces are numbers.
    pub(crate) fn namespace() -> String {
        "windows".into()
    }

    pub(super) fn about(pid: u32) -> Option<About> {
        let process = open(pid)?;
        let mut times = [FILETIME::default(); 4];
        let [started, ended, kernel, user] = &mut times;
        // SAFETY: the handle is open, and the four times are there to be written. A process that has
        // ended is there while anyone holds it, but waiting for it is over.
        let running = unsafe {
            GetProcessTimes(process.as_raw_handle(), started, ended, kernel, user) != 0
                && WaitForSingleObject(process.as_raw_handle(), 0) == WAIT_TIMEOUT
        };
        if !running {
            return None;
        }
        let started = u64::from(started.dwHighDateTime) << 32 | u64::from(started.dwLowDateTime);
        let (name, parent) = entry(pid)?;
        Some(About { process: Process { pid, started }, name, parent })
    }

    /// The name and the parent of a process, from the system's list of them.
    fn entry(pid: u32) -> Option<(String, u32)> {
        // SAFETY: the snapshot is ours to close once it is valid, and the entry says its own size.
        unsafe {
            let list = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if list == INVALID_HANDLE_VALUE {
                return None;
            }
            let list = OwnedHandle::from_raw_handle(list);
            let mut entry = PROCESSENTRY32W {
                dwSize: size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };
            let mut more = Process32FirstW(list.as_raw_handle(), &raw mut entry);
            while more != 0 {
                if entry.th32ProcessID == pid {
                    let end = entry.szExeFile.iter().position(|c| *c == 0).unwrap_or(0);
                    let name = String::from_utf16_lossy(&entry.szExeFile[..end]).to_lowercase();
                    let name = name.strip_suffix(".exe").unwrap_or(&name).to_string();
                    return Some((name, entry.th32ParentProcessID));
                }
                more = Process32NextW(list.as_raw_handle(), &raw mut entry);
            }
            None
        }
    }

    pub(super) fn args(pid: u32) -> Option<Vec<String>> {
        let process = open(pid)?;
        // A command has at most 32,767 characters, after the UNICODE_STRING that points to them. The
        // numbers are eight bytes wide, so that it is aligned.
        let mut answer = vec![0_u64; (size_of::<UNICODE_STRING>() + 2 * 32_768).div_ceil(8)];
        // SAFETY: the system writes at most the size it is given. The text it points to is inside
        // `answer`, and is copied with a zero at its end. The list is freed once it is copied.
        unsafe {
            let done = NtQueryInformationProcess(
                process.as_raw_handle(),
                ProcessCommandLineInformation,
                answer.as_mut_ptr().cast(),
                size_of_val(answer.as_slice()) as u32,
                std::ptr::null_mut(),
            );
            if done < 0 {
                return None;
            }
            let text = answer.as_ptr().cast::<UNICODE_STRING>().read();
            if text.Buffer.is_null() || text.Length == 0 {
                return None;
            }
            let line = std::slice::from_raw_parts(text.Buffer, usize::from(text.Length) / 2);
            let line: Vec<u16> = line.iter().copied().chain([0]).collect();
            let mut count = 0;
            let list = CommandLineToArgvW(line.as_ptr(), &raw mut count);
            if list.is_null() {
                return None;
            }
            let args = (0..count as usize).map(|at| {
                let arg = *list.add(at);
                let length = (0..).take_while(|&c| *arg.add(c) != 0).count();
                String::from_utf16_lossy(std::slice::from_raw_parts(arg, length))
            });
            let args = args.collect();
            LocalFree(list.cast());
            Some(args)
        }
    }

    fn open(pid: u32) -> Option<OwnedHandle> {
        // SAFETY: the call takes no pointers. A handle that is not null is ours to close.
        unsafe {
            let rights = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE;
            let handle = OpenProcess(rights, 0, pid);
            (!handle.is_null()).then(|| OwnedHandle::from_raw_handle(handle))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_process_is_known_by_its_id_and_start_until_it_ends() {
        let me = Process::find(std::process::id()).unwrap();
        assert!(me.is_running());
        assert!(!Process { started: me.started + 1, ..me.clone() }.is_running());
        assert!(me.to_string().starts_with(&format!("{}-{}-", me.pid, me.started)));

        // This test program, started again to list its tests.
        let program = std::env::current_exe().unwrap();
        let mut child = std::process::Command::new(program)
            .args(["--list", "two words"])
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let other = Process::find(child.id());
        child.wait().unwrap();
        assert!(other.is_none_or(|other| !other.is_running()));
    }

    #[test]
    fn a_process_tells_its_parent_and_its_words() {
        let me = system::about(std::process::id()).unwrap();
        #[cfg(unix)]
        assert_eq!(me.parent, std::os::unix::process::parent_id());
        assert!(me.name.starts_with("deck_canvas"), "{}", me.name);
        let args = me.process.args().unwrap();
        assert_eq!(args, std::env::args().collect::<Vec<_>>());
    }
}
