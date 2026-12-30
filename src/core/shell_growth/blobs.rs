//! One `git cat-file --batch` for every blob, asked one object at a time.

use super::{line_count, shell_shebang};
use crate::core::error::ForjarError;
use crate::core::gitenv::git_in;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Stdio};

/// What is kept of a blob.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Blob {
    pub shebang: bool,
    pub lines: usize,
}

/// The reader process and what it has read.
pub struct Blobs {
    child: Child,
    ask: ChildStdin,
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
        let (Some(ask), Some(out)) = (child.stdin.take(), child.stdout.take()) else {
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
        let content = self
            .content(oid)
            .map_err(|e| ForjarError::partial(format!("object {oid} could not be read: {e}")))?;
        let blob = Blob {
            shebang: shell_shebang(&content),
            lines: line_count(&content),
        };
        self.seen.insert(oid.to_string(), blob);
        Ok(blob)
    }

    /// The answer is `<oid> blob <size>`, the bytes, and one newline.
    fn content(&mut self, oid: &str) -> std::io::Result<Vec<u8>> {
        writeln!(self.ask, "{oid}")?;
        self.ask.flush()?;
        let mut header = String::new();
        self.answer.read_line(&mut header)?;
        let size = header
            .trim_end()
            .split_once(" blob ")
            .and_then(|(_, size)| size.parse::<usize>().ok())
            .ok_or_else(|| std::io::Error::other(format!("answer {:?}", header.trim_end())))?;
        let mut content = vec![0; size + 1];
        self.answer.read_exact(&mut content)?;
        content.truncate(size);
        Ok(content)
    }

    pub fn close(mut self) -> Result<(), ForjarError> {
        drop(self.ask);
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

#[cfg(test)]
#[path = "blobs_tests.rs"]
mod tests;
