//! One `git cat-file --batch` for every blob, asked one object at a time.

use super::shell_shebang;
use crate::core::error::ForjarError;
use crate::core::gitenv::git_in;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Error, ErrorKind, Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Stdio};

/// Of a blob only this much is kept to look for a shebang; Linux reads 256 bytes.
const START: u64 = 4096;

/// What is kept of a blob; a last line without a newline counts as a line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Blob {
    pub shebang: bool,
    pub lines: usize,
}

/// The reader process and what it has read.
pub struct Blobs {
    child: Child,
    ask: Option<ChildStdin>,
    answer: BufReader<ChildStdout>,
    seen: HashMap<String, Blob>,
}

impl Blobs {
    pub fn open(repo: &Path) -> Result<Self, ForjarError> {
        let mut child = git_in(repo)
            .args(["--no-replace-objects", "cat-file", "--batch"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|e| ForjarError::partial(format!("git cat-file could not be run: {e}")))?;
        let ask = child.stdin.take();
        let Some(out) = child.stdout.take() else {
            return Err(ForjarError::partial("git cat-file has no pipes"));
        };
        Ok(Self {
            child,
            ask,
            answer: BufReader::new(out),
            seen: HashMap::new(),
        })
    }

    pub fn get(&mut self, oid: &str) -> Result<Blob, ForjarError> {
        if let Some(blob) = self.seen.get(oid) {
            return Ok(*blob);
        }
        if !oid.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(ForjarError::partial(format!("{oid:?} is not an object id")));
        }
        let blob = self
            .read(oid)
            .map_err(|e| ForjarError::partial(format!("object {oid} could not be read: {e}")))?;
        self.seen.insert(oid.to_string(), blob);
        Ok(blob)
    }

    /// The answer is `<oid> blob <size>`, the bytes, and one newline.
    fn read(&mut self, oid: &str) -> std::io::Result<Blob> {
        let ask = self.ask.as_mut().ok_or(ErrorKind::BrokenPipe)?;
        writeln!(ask, "{oid}")?;
        ask.flush()?;
        let mut header = String::new();
        self.answer.read_line(&mut header)?;
        let size = header
            .trim_end()
            .split_once(" blob ")
            .and_then(|(_, size)| size.parse::<u64>().ok())
            .ok_or_else(|| Error::other(format!("answer {:?}", header.trim_end())))?;
        let mut start = Vec::new();
        let head = START.min(size);
        self.answer.by_ref().take(head).read_to_end(&mut start)?;
        let (mut lines, mut last) = count(&start, 0, b'\n');
        let mut rest = self.answer.by_ref().take(size - head);
        loop {
            let part = rest.fill_buf()?;
            if part.is_empty() {
                break;
            }
            (lines, last) = count(part, lines, last);
            let read = part.len();
            rest.consume(read);
        }
        let mut end = [0];
        self.answer.read_exact(&mut end)?;
        if end != *b"\n" {
            return Err(Error::other("the answer is longer than its size"));
        }
        Ok(Blob {
            shebang: shell_shebang(&start),
            lines: lines + usize::from(last != b'\n'),
        })
    }

    pub fn close(mut self) -> Result<(), ForjarError> {
        drop(self.ask.take());
        let status = self
            .child
            .wait()
            .map_err(|e| ForjarError::partial(format!("git cat-file: {e}")))?;
        status
            .success()
            .then_some(())
            .ok_or_else(|| ForjarError::partial(format!("git cat-file ended with {status}")))
    }
}

/// The newlines up to the end of `part`, and its last byte.
fn count(part: &[u8], lines: usize, last: u8) -> (usize, u8) {
    let ends = part.iter().filter(|b| **b == b'\n').count();
    (lines + ends, part.last().copied().unwrap_or(last))
}

/// A reader that is dropped early must not stay behind as a process.
impl Drop for Blobs {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
#[path = "blobs_tests.rs"]
mod tests;
