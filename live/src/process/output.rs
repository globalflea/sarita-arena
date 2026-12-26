// Copyright (c) 2026 the Sarita project authors

//! A process's output (stdout and stderr through one pipe, so their lines keep their order), read line by line
//! on a task of the live runtime. The reader ends at end of file, after the last line (also one without a
//! newline); it never spins. Very long lines are cut into pieces of [`MAX_LINE`] bytes; invalid UTF-8 is replaced.

use std::collections::VecDeque;

use sarita_arena::run::Inbound;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::sync::mpsc::UnboundedSender;
use tokio::sync::watch;

/// The longest line kept in one piece (64 KiB).
pub const MAX_LINE: usize = 64 * 1024;
/// How many last lines are kept for errors.
pub const TAIL: usize = 20;

/// Turns chunks into lines.
#[derive(Debug, Default)]
pub struct LineSplitter {
    buffer: Vec<u8>,
}

impl LineSplitter {
    /// The complete lines in `chunk` (with what was buffered before).
    pub fn feed(&mut self, chunk: &[u8]) -> Vec<String> {
        self.buffer.extend_from_slice(chunk);
        let mut lines = Vec::new();
        loop {
            match self.buffer.iter().position(|b| *b == b'\n') {
                Some(end) if end <= MAX_LINE => {
                    let line: Vec<u8> = self.buffer.drain(..=end).collect();
                    let text = line.get(..end).unwrap_or_default();
                    lines.push(String::from_utf8_lossy(text).into_owned());
                }
                _ if self.buffer.len() > MAX_LINE => {
                    let piece: Vec<u8> = self.buffer.drain(..MAX_LINE).collect();
                    lines.push(String::from_utf8_lossy(&piece).into_owned());
                }
                _ => return lines,
            }
        }
    }

    /// End of output: the last line, if it had no newline.
    pub fn finish(&mut self) -> Option<String> {
        if self.buffer.is_empty() {
            return None;
        }
        let rest = std::mem::take(&mut self.buffer);
        Some(String::from_utf8_lossy(&rest).into_owned())
    }
}

/// Where lines go besides the tail: the inbox of the run attached now (`None` between the scenarios of a suite).
pub type LogTarget = watch::Receiver<Option<UnboundedSender<Inbound>>>;

/// Reads `pipe` to its end: every line goes into `tail` (the last [`TAIL`]) and, when `capture`, to the attached
/// run as a `UUT_LOG` of `node`.
pub async fn read_lines(
    mut pipe: impl AsyncRead + Unpin,
    node: String,
    capture: bool,
    tail: std::sync::Arc<watch::Sender<VecDeque<String>>>,
    target: LogTarget,
) {
    let mut splitter = LineSplitter::default();
    let mut chunk = vec![0u8; 16 * 1024];
    loop {
        let read = pipe.read(&mut chunk).await;
        let lines = match read {
            Ok(0) | Err(_) => splitter.finish().into_iter().collect(),
            Ok(n) => splitter.feed(chunk.get(..n).unwrap_or_default()),
        };
        for line in lines {
            emit(&node, capture, &tail, &target, line);
        }
        if matches!(read, Ok(0) | Err(_)) {
            return;
        }
    }
}

fn emit(
    node: &str,
    capture: bool,
    tail: &watch::Sender<VecDeque<String>>,
    target: &LogTarget,
    line: String,
) {
    let inbox = if capture {
        target.borrow().clone()
    } else {
        None
    };
    tail.send_modify(|lines| {
        lines.push_back(line.clone());
        while lines.len() > TAIL {
            lines.pop_front();
        }
    });
    if let Some(inbox) = inbox {
        let source = node.to_owned();
        let _ = inbox.send(Inbound::Log { source, line });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_keep_the_last_one_without_newline_and_long_ones_are_cut() {
        let mut s = LineSplitter::default();
        assert_eq!(s.feed(b"one\ntw"), vec!["one".to_owned()]);
        assert_eq!(s.feed(b"o\nlast"), vec!["two".to_owned()]);
        assert_eq!(s.finish().as_deref(), Some("last"));
        assert_eq!(s.finish(), None);
        let long = vec![b'x'; MAX_LINE * 2 + 3];
        let lines = s.feed(&long);
        assert_eq!(lines.len(), 2);
        assert_eq!(s.finish().map(|l| l.len()), Some(3));
    }
}
