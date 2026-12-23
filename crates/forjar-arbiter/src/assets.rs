//! The page's two built files, read once from a folder, with a size limit each.
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::Path;

/// The largest script that is read.
pub const MAX_SCRIPT: u64 = 1 << 20;
/// The largest wasm file that is read.
pub const MAX_WASM: u64 = 16 << 20;

/// The two built files, held in memory.
#[derive(Debug, Clone)]
pub struct Assets {
    /// The bytes of board.js.
    pub script: Vec<u8>,
    /// The bytes of board_bg.wasm.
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
    from.take(max + 1).read_to_end(&mut bytes).map(|_| bytes)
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
