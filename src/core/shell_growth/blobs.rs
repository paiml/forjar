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

/// Parsed header line from `git cat-file --batch`.
#[derive(Debug, PartialEq, Eq)]
enum Header<'a> {
    Blob(u64),
    Other(&'a str, u64),
    Missing,
    Malformed,
}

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
    answer: Option<BufReader<ChildStdout>>,
    seen: HashMap<String, Blob>,
}

impl Blobs {
    pub fn open(repo: &Path) -> Result<Self, ForjarError> {
        let mut child = git_in(repo)
            .args(["--no-replace-objects", "cat-file", "--batch"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| ForjarError::partial(format!("git cat-file could not be run: {e}")))?;
        match (child.stdin.take(), child.stdout.take()) {
            (Some(ask), Some(out)) => Ok(Self {
                child,
                ask: Some(ask),
                answer: Some(BufReader::new(out)),
                seen: HashMap::new(),
            }),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                Err(ForjarError::partial("git cat-file has no pipes"))
            }
        }
    }

    pub fn get(&mut self, oid: &str) -> Result<Blob, ForjarError> {
        if let Some(blob) = self.seen.get(oid) {
            return Ok(*blob);
        }
        if !is_valid_oid(oid) {
            return Err(ForjarError::partial(format!("{oid:?} is not an object id")));
        }
        let blob = self
            .read(oid)
            .map_err(|e| ForjarError::partial(format!("object {oid} could not be read: {e}")))?;
        self.seen.insert(oid.to_string(), blob);
        Ok(blob)
    }

    /// The answer is `<oid> <type> <size>`, the bytes, and one newline.
    fn read(&mut self, oid: &str) -> std::io::Result<Blob> {
        let header = self.ask_header(oid).inspect_err(|_| self.ask = None)?;
        self.read_body(&header, oid)
    }

    fn read_body(&mut self, header: &str, oid: &str) -> std::io::Result<Blob> {
        let shown = header.trim_end();
        match parse_header(header, oid) {
            Header::Blob(size) => self.read_blob(size).inspect_err(|_| self.ask = None),
            Header::Other(kind, size) => {
                self.drain_object(size).inspect_err(|_| self.ask = None)?;
                Err(Error::other(format!(
                    "answer {shown:?} is {kind}, not blob"
                )))
            }
            Header::Missing => Err(Error::other(format!("answer {shown:?}"))),
            Header::Malformed => {
                self.ask = None;
                Err(Error::other(format!("answer {shown:?}")))
            }
        }
    }

    fn ask_header(&mut self, oid: &str) -> std::io::Result<String> {
        let ask = self.ask.as_mut().ok_or(ErrorKind::BrokenPipe)?;
        let answer = self.answer.as_mut().ok_or(ErrorKind::BrokenPipe)?;
        writeln!(ask, "{oid}")?;
        ask.flush()?;
        let mut header = String::new();
        if answer.read_line(&mut header)? == 0 {
            return Err(Error::from(ErrorKind::UnexpectedEof));
        }
        Ok(header)
    }

    fn read_blob(&mut self, size: u64) -> std::io::Result<Blob> {
        let answer = self.answer.as_mut().ok_or(ErrorKind::BrokenPipe)?;
        let head = START.min(size) as usize;
        let mut start = vec![0u8; head];
        answer.read_exact(&mut start)?;
        let (mut lines, mut last) = count(&start, 0, b'\n');
        drain_exact(answer, size - head as u64, |part| {
            (lines, last) = count(part, lines, last);
        })?;
        read_trailing_newline(answer)?;
        Ok(Blob {
            shebang: shell_shebang(&start),
            lines: lines.saturating_add(usize::from(last != b'\n')),
        })
    }

    fn drain_object(&mut self, size: u64) -> std::io::Result<()> {
        let answer = self.answer.as_mut().ok_or(ErrorKind::BrokenPipe)?;
        drain_exact(answer, size, |_| {})?;
        read_trailing_newline(answer)
    }

    pub fn close(mut self) -> Result<(), ForjarError> {
        let poisoned = self.ask.is_none();
        drop(self.ask.take());
        drop(self.answer.take());
        if poisoned {
            let _ = self.child.kill();
        }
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

/// Full SHA-1 (40) or SHA-256 (64) lowercase ASCII hex object id.
fn is_valid_oid(oid: &str) -> bool {
    matches!(oid.len(), 40 | 64)
        && oid
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
}

fn parse_header<'a>(raw: &'a str, expected_oid: &str) -> Header<'a> {
    let Some(rest) = raw
        .strip_suffix('\n')
        .and_then(|line| line.strip_prefix(expected_oid))
        .and_then(|s| s.strip_prefix(' '))
    else {
        return Header::Malformed;
    };
    if rest == "missing" {
        return Header::Missing;
    }
    parse_typed_header(rest)
}

fn parse_typed_header(rest: &str) -> Header<'_> {
    let Some((kind, size_str)) = rest.split_once(' ') else {
        return Header::Malformed;
    };
    let Ok(size) = size_str.parse::<u64>() else {
        return Header::Malformed;
    };
    match kind {
        "blob" => Header::Blob(size),
        "commit" | "tree" | "tag" => Header::Other(kind, size),
        _ => Header::Malformed,
    }
}

/// Consume one chunk up to `limit` bytes, retrying `EINTR` on `fill_buf`.
fn drain_chunk<R: BufRead>(
    reader: &mut R,
    limit: u64,
    f: &mut impl FnMut(&[u8]),
) -> std::io::Result<u64> {
    let buf = match reader.fill_buf() {
        Ok(buf) => buf,
        Err(e) => return (e.kind() == ErrorKind::Interrupted).then_some(0).ok_or(e),
    };
    if buf.is_empty() {
        return Err(Error::from(ErrorKind::UnexpectedEof));
    }
    let take = (buf.len() as u64).min(limit) as usize;
    f(&buf[..take]);
    reader.consume(take);
    Ok(take as u64)
}

/// Read exactly `remaining` bytes, retrying `EINTR` on `fill_buf`.
fn drain_exact<R: BufRead>(
    reader: &mut R,
    mut remaining: u64,
    mut f: impl FnMut(&[u8]),
) -> std::io::Result<()> {
    while remaining > 0 {
        remaining -= drain_chunk(reader, remaining, &mut f)?;
    }
    Ok(())
}

fn read_trailing_newline<R: BufRead>(reader: &mut R) -> std::io::Result<()> {
    let mut end = [0u8; 1];
    reader.read_exact(&mut end)?;
    if end != *b"\n" {
        return Err(Error::other("the answer is longer than its size"));
    }
    Ok(())
}

/// The newlines up to the end of `part`, and its last byte.
fn count(part: &[u8], lines: usize, last: u8) -> (usize, u8) {
    let ends = part.iter().filter(|b| **b == b'\n').count();
    (
        lines.saturating_add(ends),
        part.last().copied().unwrap_or(last),
    )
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
