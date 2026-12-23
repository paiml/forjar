//! The browser start: draws the live board on `<canvas id="board">` and keeps it up to date.
//! The module does not run `main` by itself, because the canvas library brings its own start
//! function: the page's loader calls the exported `main` after loading
//! (`init().then(w => w.main(0, 0))`). Without that call the canvas stays blank.
//! Run natively, the program prints the demo feed's rows as text, one line per row.

#![forbid(unsafe_code)]

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    use forjar_arbiter::{feed::DEMO, serve::demo_body};
    use forjar_arbiter_web::live::Board;
    use std::time::{SystemTime, UNIX_EPOCH};

    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("the clock is before 1970")
        .as_secs();
    let mut board = Board::default();
    let body = demo_body(DEMO, now).expect("the demo feed was refused");
    board.answer(now, Ok(&body));
    for row in board.view(now).rows {
        println!("{} | {} | {} | {}", row.name, row.value, row.word, row.age);
    }
}

#[cfg(target_arch = "wasm32")]
fn main() {
    forjar_arbiter_web::browser::start();
}
