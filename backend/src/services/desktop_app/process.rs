use std::time::{Duration, Instant};

/// 等应用自己退出的上限，超过才结束它。macOS 上空闲的 Codex 桌面版退出要 5 秒多。
#[cfg(not(windows))]
pub(super) const GRACEFUL_STOP_TIMEOUT: Duration = Duration::from_secs(15);
/// Windows 只能请窗口关闭。关窗后留在托盘里的应用不会退出，每次重启都要等满这段时间。
#[cfg(windows)]
pub(super) const GRACEFUL_STOP_TIMEOUT: Duration = Duration::from_secs(5);
const PROCESS_POLL_INTERVAL: Duration = Duration::from_millis(100);

/// 等待期间只看最初那几个进程；它们都没了（辅助进程可能又拉起一个）或要强制结束之前，
/// 再重新扫一遍确认。
pub(super) trait ProcessTracker {
    type Pid: Copy;

    fn matching_pids(&mut self) -> Result<Vec<Self::Pid>, String>;
    fn matches_pid(&mut self, pid: Self::Pid) -> bool;

    fn wait_for_exit(
        &mut self,
        tracked: &mut Vec<Self::Pid>,
        timeout: Duration,
    ) -> Result<(), String> {
        let deadline = Instant::now() + timeout;
        loop {
            tracked.retain(|&pid| self.matches_pid(pid));
            if tracked.is_empty() || Instant::now() >= deadline {
                *tracked = self.matching_pids()?;
                if tracked.is_empty() || Instant::now() >= deadline {
                    return Ok(());
                }
            }
            std::thread::sleep(
                PROCESS_POLL_INTERVAL.min(deadline.saturating_duration_since(Instant::now())),
            );
        }
    }
}

// Electron 应用能把自己的主程序当普通 Node 用（Antigravity 在 PATH 上放了 `agy-node`：
// `ELECTRON_RUN_AS_NODE=1 exec ".../Antigravity Helper" script.js`），光看程序路径分不出这种脚本
// 和桌面版。桌面版自己拉起的 Node 子进程会跟着它退出，也不用另外跟踪。

/// 进程的环境变量是否让 Electron 以 Node 方式运行。Electron 自己看的就是它；参数不可靠，
/// `process.title` 会改写参数。
#[cfg(any(target_os = "macos", target_os = "linux", test))]
pub(super) fn env_selects_node_mode<'a>(entries: impl IntoIterator<Item = &'a [u8]>) -> bool {
    entries.into_iter().any(|entry| {
        entry
            .strip_prefix(b"ELECTRON_RUN_AS_NODE=")
            .is_some_and(|value| !value.is_empty())
    })
}

/// Windows 没有读别的进程环境变量的正式办法，改认命令行里的脚本。桌面版和 Chromium
/// 辅助进程的命令行里没有脚本。
#[cfg(any(windows, test))]
pub(super) fn args_run_node_script(args: &[String]) -> bool {
    args.iter().skip(1).any(|arg| {
        let arg = arg.to_ascii_lowercase();
        arg == "--expose-internals"
            || (!arg.starts_with('-')
                && [".js", ".mjs", ".cjs"].iter().any(|ext| arg.ends_with(ext)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    #[test]
    fn node_mode_is_read_from_the_environment() {
        let env = |entries: &[&'static str]| {
            env_selects_node_mode(entries.iter().map(|entry| entry.as_bytes()))
        };
        assert!(env(&["PATH=/usr/bin", "ELECTRON_RUN_AS_NODE=1"]));
        // 空值 Electron 不认
        assert!(!env(&["ELECTRON_RUN_AS_NODE="]));
        assert!(!env(&["PATH=/usr/bin", "NOT_ELECTRON_RUN_AS_NODE=1"]));
    }

    #[test]
    fn node_scripts_are_told_apart_from_desktop_command_lines() {
        const EXE: &str = r"C:\Programs\Antigravity\Antigravity.exe";
        let runs_script = |args: &[&str]| {
            let args: Vec<String> = std::iter::once(&EXE)
                .chain(args)
                .map(|arg| arg.to_string())
                .collect();
            args_run_node_script(&args)
        };
        assert!(runs_script(&[
            "--expose-internals",
            r"C:\work\server.js",
            "--port=3000",
        ]));
        assert!(runs_script(&[r"C:\app.asar\subprocess\Runner.MJS"]));

        assert!(!runs_script(&[]));
        assert!(!runs_script(&["--hidden", "antigravity://open/session"]));
        assert!(!runs_script(&[
            "--type=renderer",
            r"--user-data-dir=C:\Data\Antigravity",
            "--js-flags=--max-old-space-size=4096",
        ]));
        // 程序自己的路径不算
        assert!(!args_run_node_script(&[r"C:\tools\node.js".to_string()]));
    }

    #[derive(Default)]
    struct Tracker {
        scans: VecDeque<Result<Vec<u32>, String>>,
        checks: Vec<u32>,
    }

    impl ProcessTracker for Tracker {
        type Pid = u32;

        fn matching_pids(&mut self) -> Result<Vec<u32>, String> {
            self.scans.pop_front().expect("unexpected full scan")
        }

        fn matches_pid(&mut self, pid: u32) -> bool {
            self.checks.push(pid);
            self.checks.len() == 1
        }
    }

    #[test]
    fn only_rescans_when_tracked_pids_exit_and_follows_replacements() {
        let mut tracker = Tracker::default();
        tracker.scans.extend([Ok(vec![25]), Ok(vec![])]);
        let mut pids = vec![21, 22];
        tracker
            .wait_for_exit(&mut pids, GRACEFUL_STOP_TIMEOUT)
            .unwrap();
        assert!(pids.is_empty());
        assert_eq!(tracker.checks, [21, 22, 21, 25]);
        assert!(tracker.scans.is_empty());
    }

    #[test]
    fn timeout_returns_only_freshly_matched_pids_and_propagates_scan_errors() {
        let mut tracker = Tracker::default();
        tracker
            .scans
            .extend([Ok(vec![32]), Err("scan failed".into())]);
        let mut pids = vec![31];
        tracker.wait_for_exit(&mut pids, Duration::ZERO).unwrap();
        assert_eq!(pids, [32]);
        assert_eq!(
            tracker.wait_for_exit(&mut pids, Duration::ZERO),
            Err("scan failed".into())
        );
    }
}
