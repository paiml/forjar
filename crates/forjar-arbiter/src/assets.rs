//! The page: HTML written here, and its script and wasm read once from a folder.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::Path;

macro_rules! loader {
    () => {
        "import init from \"./board.js\"; init().then(w => w.main(0, 0));"
    };
}
macro_rules! csp {
    () => {
        "default-src 'none'; \
         script-src 'self' 'sha256-bNN870iVVdDM+FwpCjhlAccvDgvV/3nbkqvSMRinR2I=' 'wasm-unsafe-eval'; \
         connect-src 'self'; img-src data:; base-uri 'none'; form-action 'none'; frame-ancestors 'none'"
    };
}
/// The page's only script of its own. It calls `main`: the module does not run it by itself.
pub const LOADER: &str = loader!();
/// What the page may load and run; the hash is that of `LOADER`.
pub const CSP: &str = csp!();
/// The page. The canvas has the size the page crate lays out for; a test there holds them equal.
pub const HTML: &str = concat!(
    "<!doctype html><meta charset=\"utf-8\"><title>Board</title>",
    // The empty icon keeps the browser from asking for /favicon.ico, which the policy refuses.
    "<link rel=\"icon\" href=\"data:,\">",
    "<canvas id=\"board\" width=\"900\" height=\"600\"></canvas>",
    "<script type=\"module\">",
    loader!(),
    "</script>"
);
pub(crate) const HTML_HEADERS: &str = concat!(
    "Content-Type: text/html; charset=utf-8\r\nContent-Security-Policy: ",
    csp!(),
    "\r\n"
);
/// The largest script that is served.
pub const MAX_SCRIPT: u64 = 1 << 20;
/// The largest wasm file that is served.
pub const MAX_WASM: u64 = 16 << 20;

/// The two built files, held in memory.
#[derive(Debug, Clone)]
pub struct Assets {
    /// Served as /board.js.
    pub script: Vec<u8>,
    /// Served as /board_bg.wasm.
    pub wasm: Vec<u8>,
}
/// Reads `board.js` and `board_bg.wasm` of `dir`. No other name is read.
pub fn load(dir: &Path) -> io::Result<Assets> {
    Ok(Assets {
        script: read_file(&dir.join("board.js"), MAX_SCRIPT)?,
        wasm: read_file(&dir.join("board_bg.wasm"), MAX_WASM)?,
    })
}
/// At most `max` + 1 bytes of `from`: enough to see that it is over `max`.
pub fn read_bounded(from: impl Read, max: u64) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    from.take(max.saturating_add(1))
        .read_to_end(&mut bytes)
        .map(|_| bytes)
}
/// A regular file of 1 to `max` bytes. The error names the path.
fn read_file(path: &Path, max: u64) -> io::Result<Vec<u8>> {
    let refuse =
        |why: String| io::Error::new(io::ErrorKind::InvalidData, format!("{path:?}: {why}"));
    // Asked before opening: opening a pipe would wait for a writer.
    let meta = fs::metadata(path).map_err(|e| refuse(e.to_string()))?;
    if !meta.is_file() {
        return Err(refuse("not a file".into()));
    }
    let bytes = File::open(path)
        .and_then(|f| read_bounded(f, max))
        .map_err(|e| refuse(e.to_string()))?;
    match bytes.len() as u64 {
        0 => Err(refuse("empty".into())),
        n if n > max => Err(refuse(format!("over {max} bytes"))),
        _ => Ok(bytes),
    }
}
