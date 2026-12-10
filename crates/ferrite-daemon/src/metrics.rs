//! CPU / RSS sampling, with process-tree aggregation.
//!
//! Unix reads `ps`. Windows reads the process table and the per-process
//! counters from the Windows API.

use std::collections::HashMap;

#[derive(Debug, Clone, Copy, Default)]
pub struct PsEntry {
    pub ppid: i32,
    pub cpu: f64,
    pub rss: u64,
}

/// Snapshot of all processes: pid -> (ppid, cpu %, rss in bytes).
#[cfg(unix)]
pub async fn read_ps() -> HashMap<u32, PsEntry> {
    let mut out = HashMap::new();
    let output = tokio::process::Command::new("ps")
        .args(["-A", "-o", "pid=,ppid=,pcpu=,rss="])
        .output()
        .await;
    let Ok(output) = output else {
        return out;
    };
    if !output.status.success() {
        return out;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let (Some(pid), Some(ppid), Some(cpu), Some(rss)) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        let (Ok(pid), Ok(ppid), Ok(cpu), Ok(rss)) = (
            pid.parse::<u32>(),
            ppid.parse::<i32>(),
            cpu.parse::<f64>(),
            rss.parse::<u64>(),
        ) else {
            continue;
        };
        out.insert(
            pid,
            PsEntry {
                ppid,
                cpu,
                rss: rss.saturating_mul(1024),
            },
        );
    }
    out
}

/// Snapshot of all processes on Windows, read from the process API.
#[cfg(windows)]
pub async fn read_ps() -> HashMap<u32, PsEntry> {
    tokio::task::spawn_blocking(sample_windows)
        .await
        .unwrap_or_default()
}

/// CPU is the average since process start, like `ps` pcpu, and memory is the
/// working set.
#[cfg(windows)]
fn sample_windows() -> HashMap<u32, PsEntry> {
    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::ProcessStatus::{
        K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
    };
    use windows_sys::Win32::System::Threading::{
        GetProcessTimes, OpenProcess, PROCESS_QUERY_INFORMATION, PROCESS_VM_READ,
    };

    let mut out = HashMap::new();
    let now = now_ticks();
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return out;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(snapshot, &mut entry) != 0;
        while more {
            let mut cpu = 0.0;
            let mut rss = 0u64;
            // Protected processes refuse this handle; they stay in the table
            // with zero use, so the tree still finds their children.
            let handle = OpenProcess(
                PROCESS_QUERY_INFORMATION | PROCESS_VM_READ,
                0,
                entry.th32ProcessID,
            );
            if !handle.is_null() {
                let zero = FILETIME {
                    dwLowDateTime: 0,
                    dwHighDateTime: 0,
                };
                let (mut creation, mut exit, mut kernel, mut user) = (zero, zero, zero, zero);
                if GetProcessTimes(handle, &mut creation, &mut exit, &mut kernel, &mut user) != 0 {
                    let used = ticks(kernel) + ticks(user);
                    if now > ticks(creation) {
                        cpu = used as f64 / (now - ticks(creation)) as f64 * 100.0;
                    }
                }
                let mut counters: PROCESS_MEMORY_COUNTERS = std::mem::zeroed();
                counters.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
                if K32GetProcessMemoryInfo(handle, &mut counters, counters.cb) != 0 {
                    rss = counters.WorkingSetSize as u64;
                }
                CloseHandle(handle);
            }
            out.insert(
                entry.th32ProcessID,
                PsEntry {
                    ppid: entry.th32ParentProcessID as i32,
                    cpu,
                    rss,
                },
            );
            more = Process32NextW(snapshot, &mut entry) != 0;
        }
        CloseHandle(snapshot);
    }
    out
}

/// A `FILETIME` in 100 ns units.
#[cfg(windows)]
fn ticks(time: windows_sys::Win32::Foundation::FILETIME) -> u64 {
    (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime)
}

#[cfg(windows)]
fn now_ticks() -> u64 {
    const EPOCH_OFFSET_SECS: u64 = 11_644_473_600;
    let since = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    (since.as_secs() + EPOCH_OFFSET_SECS) * 10_000_000 + u64::from(since.subsec_nanos() / 100)
}

/// `root` plus every descendant, according to the sampled table.
pub fn tree_pids(root: u32, table: &HashMap<u32, PsEntry>) -> Vec<u32> {
    let mut children: HashMap<i32, Vec<u32>> = HashMap::new();
    for (pid, entry) in table {
        children.entry(entry.ppid).or_default().push(*pid);
    }
    let mut out = Vec::new();
    let mut stack = vec![root];
    while let Some(pid) = stack.pop() {
        out.push(pid);
        if let Some(kids) = children.get(&(pid as i32)) {
            stack.extend(kids.iter().copied());
        }
        if out.len() > 4096 {
            break;
        }
    }
    out
}

pub fn aggregate(roots: &[u32], table: &HashMap<u32, PsEntry>) -> (f64, u64) {
    let mut cpu = 0.0;
    let mut mem = 0;
    let mut seen = std::collections::HashSet::new();
    for root in roots {
        for pid in tree_pids(*root, table) {
            if !seen.insert(pid) {
                continue;
            }
            if let Some(entry) = table.get(&pid) {
                cpu += entry.cpu;
                mem += entry.rss;
            }
        }
    }
    (cpu, mem)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aggregation_sums_descendants() {
        let mut table = HashMap::new();
        table.insert(
            10,
            PsEntry {
                ppid: 1,
                cpu: 1.0,
                rss: 100,
            },
        );
        table.insert(
            11,
            PsEntry {
                ppid: 10,
                cpu: 2.5,
                rss: 200,
            },
        );
        table.insert(
            12,
            PsEntry {
                ppid: 11,
                cpu: 0.5,
                rss: 50,
            },
        );
        table.insert(
            20,
            PsEntry {
                ppid: 1,
                cpu: 9.0,
                rss: 1000,
            },
        );
        let (cpu, mem) = aggregate(&[10], &table);
        assert_eq!(cpu, 4.0);
        assert_eq!(mem, 350);
        let mut pids = tree_pids(10, &table);
        pids.sort();
        assert_eq!(pids, vec![10, 11, 12]);
    }

    #[tokio::test]
    async fn ps_returns_this_process() {
        let table = read_ps().await;
        if table.is_empty() {
            // `ps` unavailable: skip rather than fail the suite.
            return;
        }
        let own = std::process::id();
        assert!(table.contains_key(&own));
    }
}
