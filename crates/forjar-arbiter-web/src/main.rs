//! The program's start: prints the demo feed's rows as text, one line per row, dated to now.
//! The next part draws the same rows on a page.

#![forbid(unsafe_code)]

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    use forjar_arbiter::{feed::demo_feed, serve::shift};
    use forjar_arbiter_web::model::rows;
    use std::time::{SystemTime, UNIX_EPOCH};

    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("the clock is before 1970")
        .as_secs();
    let feed = demo_feed()
        .ok()
        .and_then(|feed| shift(&feed, now))
        .expect("the demo feed was refused");
    for row in rows(&feed, now) {
        println!("{} | {} | {} | {}", row.name, row.value, row.word, row.age);
    }
}

/// There is no clock to read in a browser yet; the page's start comes with the next part.
#[cfg(target_arch = "wasm32")]
fn main() {}
