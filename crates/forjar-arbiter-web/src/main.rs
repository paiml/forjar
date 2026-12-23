//! The browser start: draws the crate's demo feed once, as it is at load time, on
//! `<canvas id="board">`. Nothing redraws it, so a row does not turn grey later.
//! The module does not run `main` by itself, because the canvas library brings its own start
//! function: the page's loader calls the exported `main` after loading
//! (`init().then(w => w.main(0, 0))`). Without that call the canvas stays blank.
//! Run natively, the program prints the same rows as text, one line per row, dated to now.

#![forbid(unsafe_code)]

use forjar_arbiter::{feed::DEMO, serve::demo_body};
use forjar_arbiter_web::live::{Board, View};

/// The demo feed as the board's first answer, dated to `now`.
fn first(now: u64) -> View {
    let mut board = Board::default();
    let body = demo_body(DEMO, now).expect("the demo feed was refused");
    board.answer(now, Ok(&body));
    board.view(now)
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    use std::time::{SystemTime, UNIX_EPOCH};

    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("the clock is before 1970")
        .as_secs();
    for row in first(now).rows {
        println!("{} | {} | {} | {}", row.name, row.value, row.word, row.age);
    }
}

#[cfg(target_arch = "wasm32")]
fn main() {
    use aprender_present_lib::browser::entry::mount;

    let now = (js_sys::Date::now() / 1000.0) as u64;
    // Drawn once. A later timer keeps this handle and calls `update`.
    let page = forjar_arbiter_web::page::page(&first(now));
    mount("board", page, Box::new(|_, _| {}))
        .expect("the page has no canvas named board")
        .leak();
}
