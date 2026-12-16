//! Subprocess runner: one measurement per child process, wall time, timeout,
//! and peak RSS from the `VmHWM:` line that the child prints before exiting.

use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Exited(i32),
    Signaled,
    TimedOut,
}

#[derive(Debug, Clone)]
pub struct RunOutcome {
    pub status: Status,
    pub wall_ms: u128,
    pub peak_rss_kb: Option<u64>,
    pub stdout: String,
}

/// Runs `args[0]` with `args[1..]`; stderr is inherited, stdout is captured.
pub fn run_subprocess(args: &[String], env: &[(String, String)], timeout: Duration) -> RunOutcome {
    let start = Instant::now();
    let mut child = Command::new(&args[0])
        .args(&args[1..])
        .envs(env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .unwrap_or_else(|e| panic!("runner: cannot start {:?}: {e}", args[0]));
    let mut pipe = child.stdout.take().expect("stdout is piped");
    let reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Err(e) = pipe.read_to_end(&mut buf) {
            eprintln!("runner: reading child stdout failed: {e}");
        }
        String::from_utf8_lossy(&buf).into_owned()
    });
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st.code().map_or(Status::Signaled, Status::Exited),
            Ok(None) if start.elapsed() >= timeout => {
                if let Err(e) = child.kill() {
                    eprintln!("runner: kill failed: {e}");
                }
                if let Err(e) = child.wait() {
                    eprintln!("runner: wait after kill failed: {e}");
                }
                break Status::TimedOut;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(2)),
            Err(e) => panic!("runner: waiting for child failed: {e}"),
        }
    };
    let wall_ms = start.elapsed().as_millis();
    let stdout = reader.join().expect("stdout reader thread");
    RunOutcome {
        status,
        wall_ms,
        peak_rss_kb: parse_vmhwm(&stdout),
        stdout,
    }
}

/// Value of the last `VmHWM: <n> kB` line.
pub fn parse_vmhwm(stdout: &str) -> Option<u64> {
    stdout
        .lines()
        .filter_map(|l| l.strip_prefix("VmHWM:"))
        .filter_map(|rest| rest.trim().strip_suffix("kB")?.trim().parse().ok())
        .last()
}

/// Prints this process' `VmHWM:` line (Linux only; prints nothing elsewhere).
pub fn print_vmhwm() {
    if let Ok(status) = std::fs::read_to_string("/proc/self/status") {
        if let Some(line) = status.lines().find(|l| l.starts_with("VmHWM:")) {
            println!("{line}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sh(script: &str) -> Vec<String> {
        vec!["sh".into(), "-c".into(), script.into()]
    }

    #[test]
    fn exit_code_stdout_and_peak_rss() {
        let o = run_subprocess(
            &sh("echo hello; echo \"$SPIKE_X\"; printf 'VmHWM:\t  1234 kB\n'; exit 3"),
            &[("SPIKE_X".into(), "env-ok".into())],
            Duration::from_secs(20),
        );
        assert_eq!(o.status, Status::Exited(3));
        assert!(o.stdout.starts_with("hello\nenv-ok\n"));
        assert_eq!(o.peak_rss_kb, Some(1234));
    }

    #[test]
    fn timeout_kills_the_child_and_signals_are_reported() {
        let o = run_subprocess(&sh("exec sleep 20"), &[], Duration::from_millis(200));
        assert_eq!(o.status, Status::TimedOut);
        assert!(o.wall_ms < 10_000);
        let o = run_subprocess(&sh("kill -9 $$"), &[], Duration::from_secs(20));
        assert_eq!(o.status, Status::Signaled);
        assert_eq!(o.peak_rss_kb, None);
    }
}
