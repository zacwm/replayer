//! Finding the processes that belong to a program.

use crate::winutil::from_wide;
use std::collections::HashMap;
use windows::core::PWSTR;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};

/// Full path of a running program. `None` if Windows won't let us see it.
pub fn path(pid: u32) -> Option<String> {
    let mut buf = [0u16; 1024];
    let mut len = buf.len() as u32;
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let found = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len);
        let _ = CloseHandle(h);
        found.ok()?;
    }
    Some(from_wide(&buf))
}

pub struct Processes(HashMap<u32, (u32, String)>);

impl Processes {
    pub fn snapshot() -> Self {
        let mut map = HashMap::new();
        unsafe {
            if let Ok(h) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) {
                let mut e = PROCESSENTRY32W {
                    dwSize: size_of::<PROCESSENTRY32W>() as u32,
                    ..Default::default()
                };
                let mut more = Process32FirstW(h, &mut e).is_ok();
                while more {
                    map.insert(e.th32ProcessID, (e.th32ParentProcessID, from_wide(&e.szExeFile)));
                    more = Process32NextW(h, &mut e).is_ok();
                }
                let _ = CloseHandle(h);
            }
        }
        Self(map)
    }

    pub fn name(&self, pid: u32) -> Option<&str> {
        self.0.get(&pid).map(|p| p.1.as_str())
    }

    pub fn is(&self, pid: u32, exes: &[String]) -> bool {
        self.name(pid).is_some_and(|n| exes.iter().any(|e| e.eq_ignore_ascii_case(n)))
    }

    /// The top process of each running copy of these programs. Capturing a process
    /// covers its children, so Discord's nine processes come down to one.
    pub fn roots(&self, exes: &[String]) -> Vec<u32> {
        let mut out: Vec<u32> = self
            .0
            .keys()
            .copied()
            .filter(|&pid| self.is(pid, exes) && !self.ancestors(pid).any(|a| self.is(a, exes)))
            .collect();
        out.sort();
        out
    }

    pub fn ancestors(&self, pid: u32) -> impl Iterator<Item = u32> + '_ {
        let mut cur = pid;
        // Bounded, because recycled ids can make parent links loop.
        (0..32).map_while(move |_| {
            let parent = self.0.get(&cur)?.0;
            if parent == 0 || parent == cur || !self.0.contains_key(&parent) {
                return None;
            }
            cur = parent;
            Some(parent)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_only_the_top_process() {
        let p = |a: u32, n: &str| (a, n.to_string());
        let ps = Processes(HashMap::from([
            (1, p(0, "explorer.exe")),
            (2, p(1, "Discord.exe")),
            (3, p(2, "Discord.exe")),
            (4, p(3, "Discord.exe")),
            (5, p(99, "discord.exe")),
        ]));
        assert_eq!(ps.roots(&["Discord.exe".into()]), [2, 5]);
        assert!(ps.roots(&["game.exe".into()]).is_empty());
    }
}
