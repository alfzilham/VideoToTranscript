//! Run a media tool so that it can be cancelled and cannot hang forever.
use std::{
    io::{BufRead, BufReader, Read},
    process::{Child, Command, ExitStatus, Stdio},
    sync::mpsc,
    time::{Duration, Instant},
};

use super::engine::CancelToken;

#[derive(Debug)]
pub enum RunError {
    NotFound,
    Cancelled,
    TimedOut,
    Io(std::io::Error),
}

pub struct Finished {
    pub status: ExitStatus,
    /// The last part of stderr, for error messages.
    pub errors: String,
}

const ERROR_TAIL: usize = 700;

/// Both pipes are drained on their own threads, so a chatty child never blocks.
pub fn run(
    mut command: Command,
    cancel: &CancelToken,
    timeout: Duration,
    on_line: &mut dyn FnMut(&str),
) -> Result<Finished, RunError> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000); // no console window
    let mut child = command.spawn().map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => RunError::NotFound,
        _ => RunError::Io(e),
    })?;

    let (lines, received) = mpsc::channel::<String>();
    let stdout = child.stdout.take().expect("piped stdout");
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).split(b'\n').map_while(Result::ok) {
            if lines
                .send(String::from_utf8_lossy(&line).trim_end().to_string())
                .is_err()
            {
                break;
            }
        }
    });
    let mut stderr = child.stderr.take().expect("piped stderr");
    let errors = std::thread::spawn(move || {
        let (mut tail, mut buffer) = (Vec::new(), [0u8; 4096]);
        while let Ok(read @ 1..) = stderr.read(&mut buffer) {
            tail.extend_from_slice(&buffer[..read]);
            let excess = tail.len().saturating_sub(ERROR_TAIL);
            tail.drain(..excess);
        }
        String::from_utf8_lossy(&tail).trim().to_string()
    });

    let deadline = Instant::now() + timeout;
    let status = loop {
        if let Ok(line) = received.recv_timeout(Duration::from_millis(100)) {
            on_line(&line);
        }
        if cancel.is_cancelled() {
            kill_tree(&mut child);
            return Err(RunError::Cancelled);
        }
        if Instant::now() >= deadline {
            kill_tree(&mut child);
            return Err(RunError::TimedOut);
        }
        if let Some(status) = child.try_wait().map_err(RunError::Io)? {
            break status;
        }
        // stdout may close before the process exits; do not spin.
        std::thread::sleep(Duration::from_millis(5));
    };
    while let Ok(line) = received.recv_timeout(Duration::from_secs(2)) {
        on_line(&line);
    }
    Ok(Finished {
        status,
        errors: errors.join().unwrap_or_default(),
    })
}

/// Some tools (the packaged yt-dlp) do their work in a child of their own.
fn kill_tree(child: &mut Child) {
    #[cfg(windows)]
    {
        let mut taskkill = Command::new("taskkill");
        taskkill
            .args(["/T", "/F", "/PID", &child.id().to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        std::os::windows::process::CommandExt::creation_flags(&mut taskkill, 0x0800_0000);
        let _ = taskkill.status();
    }
    // Already gone is fine.
    let _ = child.kill();
    let _ = child.wait();
}
