use crate::{Report, Status, Tool};
use process_wrap::tokio::{ChildWrapper, CommandWrap, KillOnDrop};
use std::{
    io,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt},
    time::timeout,
};

const OUTPUT_LIMIT: u64 = 4 << 20;

// A cancelled LSP request drops the future. Terminate the process group/job as
// well as the immediate child in that case, including compiler helper processes.
struct Running(Box<dyn ChildWrapper>, bool);
impl Drop for Running {
    fn drop(&mut self) {
        if self.1 {
            let _ = self.0.start_kill();
        }
    }
}

async fn capture(stream: impl AsyncRead + Unpin) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    stream
        .take(OUTPUT_LIMIT + 1)
        .read_to_end(&mut bytes)
        .await?;
    if bytes.len() as u64 > OUTPUT_LIMIT {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    Ok(bytes)
}

pub(super) async fn execute(
    report: &mut Report,
    program: &Path,
    dir: &Path,
    paths: &[PathBuf],
    limit: Duration,
) -> io::Result<()> {
    report.exit_code = None;
    let mut command = CommandWrap::with_new(program, |cmd| {
        cmd.current_dir(dir)
            .args(report.tool.flags())
            .args(paths)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .env("NO_COLOR", "1");
    });
    command.wrap(KillOnDrop);
    #[cfg(unix)]
    command.wrap(process_wrap::tokio::ProcessGroup::leader());
    #[cfg(windows)]
    command.wrap(process_wrap::tokio::JobObject);
    let child = match command.spawn() {
        Ok(child) => child,
        Err(e) => {
            report.status = Status::LaunchError;
            report.stderr.push_str(&e.to_string());
            return Ok(());
        }
    };
    let mut running = Running(child, true);
    let stdout = running.0.stdout().take().unwrap();
    let stderr = running.0.stderr().take().unwrap();
    let result = timeout(limit, async {
        tokio::try_join!(running.0.wait(), capture(stdout), capture(stderr))
    })
    .await
    .unwrap_or_else(|_| Err(io::ErrorKind::TimedOut.into()));
    let (status, out, err) = match result {
        Ok(output) => output,
        Err(error) => {
            report.status = match error.kind() {
                io::ErrorKind::TimedOut => Status::Timeout,
                io::ErrorKind::FileTooLarge => Status::OutputLimit,
                _ => return Err(error),
            };
            let _ = running.0.start_kill();
            running.0.wait().await?;
            running.1 = false;
            return Ok(());
        }
    };
    running.1 = false;
    report.exit_code = status.code();
    report.status = if status.success() {
        Status::Success
    } else {
        Status::Failed
    };
    if (report.stderr.len() + err.len()).max(report.stdout.len() + out.len())
        > OUTPUT_LIMIT as usize
    {
        report.status = Status::OutputLimit;
        report.exit_code = None;
        return Ok(());
    }
    report.stderr.push_str(&String::from_utf8_lossy(&err));
    if report.tool == Tool::VeribleFormat {
        // A failing formatter can echo the original input to stdout.
        if status.success() {
            report.formatted_text = Some(
                String::from_utf8(out)
                    .map_err(|_| io::Error::other("Formatter returned non-UTF-8 text"))?,
            );
        }
    } else {
        report.stdout.push_str(&String::from_utf8_lossy(&out));
    }
    Ok(())
}
