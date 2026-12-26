// Copyright (c) 2026 the Sarita project authors

//! Spawning a command line, per platform: the one place that chooses the shell and puts the program into a new
//! process group, and the asynchronous end of the pipe a UUT's output is read from.
//!
//! - Unix: `/bin/sh -c command` (`exec command` for a UUT, so the node keeps the shell's pid), as the leader of a
//!   new process group (`process_group(0)`); the output pipe is read with Tokio's Unix pipe.
//! - Windows: `cmd.exe /D /S /C "command"` (`/D`: no AutoRun commands; `/S /C "…"`: cmd strips the outer quotes and
//!   runs the rest exactly as written, so the command line is passed unescaped), with `CREATE_NEW_PROCESS_GROUP`.
//!   cmd has no `exec`: the node runs as cmd's child, and the Job Object holds both. The output pipe is read on a
//!   thread of its own (an anonymous pipe has no asynchronous reads on Windows) and handed over in chunks.

use std::process::Command;

/// A command that runs `command` through the platform's shell in a new process group; `exec`: the program
/// replaces the shell where the platform can do that (Unix). The caller adds the environment, directory and stdio.
#[cfg(unix)]
pub(crate) fn shell(command: &str, exec: bool) -> Command {
    use std::os::unix::process::CommandExt;
    let mut shell = Command::new("/bin/sh");
    shell.arg("-c");
    if exec {
        shell.arg(format!("exec {command}"));
    } else {
        shell.arg(command);
    }
    shell.process_group(0);
    shell
}

/// A command that runs `command` through the platform's shell in a new process group (see the module).
#[cfg(windows)]
pub(crate) fn shell(command: &str, exec: bool) -> Command {
    use std::os::windows::process::CommandExt;
    // cmd has no `exec`: the program stays cmd's child, in the same job.
    let _ = exec;
    let mut shell = Command::new("cmd.exe");
    shell
        .args(["/D", "/S", "/C"])
        .raw_arg(format!("\"{command}\""))
        .creation_flags(crate::win32::CREATE_NEW_PROCESS_GROUP);
    shell
}

/// The reading end of a UUT's output pipe, for [`super::output::read_lines`].
#[cfg(unix)]
pub(crate) type OutputPipe = tokio::net::unix::pipe::Receiver;

/// The reading end of a UUT's output pipe as Tokio's Unix pipe (call inside the live runtime).
#[cfg(unix)]
pub(crate) fn output_pipe(reader: std::io::PipeReader) -> std::io::Result<OutputPipe> {
    tokio::net::unix::pipe::Receiver::from_owned_fd(reader.into())
}

#[cfg(windows)]
pub(crate) use self::windows_pipe::output_pipe;

#[cfg(windows)]
mod windows_pipe {
    use std::io::Read;
    use std::pin::Pin;
    use std::task::{Context, Poll};

    use tokio::io::{AsyncRead, ReadBuf};
    use tokio::sync::mpsc;

    /// The reading end of a UUT's output pipe: chunks read by a thread of its own. Dropping it ends that thread at
    /// its next read (a thread blocked on a pipe that a process outside the job still holds stays until it closes).
    #[derive(Debug)]
    pub(crate) struct OutputPipe {
        chunks: mpsc::Receiver<std::io::Result<Vec<u8>>>,
        chunk: Vec<u8>,
        at: usize,
    }

    /// Starts the reading thread (a plain thread, not Tokio's blocking pool, so a pipe held open never delays the
    /// runtime's shutdown).
    pub(crate) fn output_pipe(reader: std::io::PipeReader) -> std::io::Result<OutputPipe> {
        let (sender, chunks) = mpsc::channel(16);
        std::thread::Builder::new()
            .name("arena-output".into())
            .spawn(move || {
                let mut reader = reader;
                let mut buffer = vec![0u8; 16 * 1024];
                loop {
                    let item = match reader.read(&mut buffer) {
                        Ok(0) => return,
                        Ok(n) => Ok(buffer.get(..n).unwrap_or_default().to_vec()),
                        Err(error) => Err(error),
                    };
                    let failed = item.is_err();
                    if sender.blocking_send(item).is_err() || failed {
                        return;
                    }
                }
            })?;
        Ok(OutputPipe {
            chunks,
            chunk: Vec::new(),
            at: 0,
        })
    }

    impl AsyncRead for OutputPipe {
        fn poll_read(
            self: Pin<&mut Self>,
            cx: &mut Context<'_>,
            buf: &mut ReadBuf<'_>,
        ) -> Poll<std::io::Result<()>> {
            let this = self.get_mut();
            if this.at >= this.chunk.len() {
                match this.chunks.poll_recv(cx) {
                    Poll::Pending => return Poll::Pending,
                    // The thread ended: end of file (nothing put into `buf`).
                    Poll::Ready(None) => return Poll::Ready(Ok(())),
                    Poll::Ready(Some(Err(error))) => return Poll::Ready(Err(error)),
                    Poll::Ready(Some(Ok(chunk))) => {
                        this.chunk = chunk;
                        this.at = 0;
                    }
                }
            }
            let rest = this.chunk.get(this.at..).unwrap_or_default();
            let n = rest.len().min(buf.remaining());
            buf.put_slice(rest.get(..n).unwrap_or_default());
            this.at = this.at.saturating_add(n);
            Poll::Ready(Ok(()))
        }
    }
}
