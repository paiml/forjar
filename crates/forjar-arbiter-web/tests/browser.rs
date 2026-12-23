//! The drawn page in a real browser: a row that is not fresh gets a grey ground, a fresh
//! row a white one. Screenshots are compared with a blank page by the test library. This
//! proves how many rows are grey, not which ones: that is the page model tests' part. Run by
//! hand, with the built program and the built page:
//! `BOARD_BIN=.. BOARD_PAGE=.. cargo test --locked --test browser -- --ignored`
#![cfg(not(target_arch = "wasm32"))]

// The package aprender-test-lib names its library jugar_probar.
use jugar_probar::playbook::ChromiumExecutor;
use jugar_probar::{ActionExecutor, DriverConfig, VisualRegressionConfig, VisualRegressionTester};
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

/// The pixels of one row's ground that a screenshot shows: it is 800 wide and the canvas starts
/// 8 in, so 792 of the 880, by 24.
const ROW: usize = 792 * 24;

/// The served board, stopped when dropped.
struct Board(Child);

impl Drop for Board {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn required(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("set {name}"))
}

/// Starts the program on a port of its choice and returns the page's address.
fn serve() -> (Board, String) {
    let child = Command::new(required("BOARD_BIN"))
        .args(["board", "--demo", "--port", "0", "--page"])
        .arg(required("BOARD_PAGE"))
        .stdout(Stdio::piped())
        .spawn()
        .expect("the program starts");
    let mut board = Board(child);
    let out = board.0.stdout.take().expect("stdout");
    let mut lines = BufReader::new(out).lines();
    // The first line names the feed, the second the page.
    let url = lines.nth(1).expect("a second line").expect("text");
    assert!(url.starts_with("http://127.0.0.1:"), "{url}");
    (board, url)
}

/// A screenshot, kept as `name` in the test's folder.
fn picture(browser: &mut ChromiumExecutor, name: &str) -> (PathBuf, Vec<u8>) {
    browser.screenshot(name).expect("a picture");
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}.png"));
    let png = std::fs::read(&path).expect("the picture's file");
    (path, png)
}

/// How many pixels of `shot` differ from `blank` by more than `above`, summed over R, G, B.
fn differing(shot: &[u8], blank: &[u8], above: u8) -> usize {
    let config = VisualRegressionConfig::default().with_color_threshold(above);
    let diff = VisualRegressionTester::new(config).compare_images(shot, blank);
    diff.expect("two pictures of one size").diff_pixel_count
}

/// The pixels of a light grey: not white, but far nearer to it than any text.
fn grey_ground(shot: &[u8], blank: &[u8]) -> usize {
    differing(shot, blank, 0) - differing(shot, blank, 70)
}

/// Waits until the grey ground is that of `rows` rows, then prints the receipt: the
/// picture's path and its hash.
fn await_grey_rows(browser: &mut ChromiumExecutor, blank: &[u8], rows: usize, name: &str) {
    let until = Instant::now() + Duration::from_secs(30);
    let path = loop {
        let (path, shot) = picture(browser, name);
        let grey = grey_ground(&shot, blank);
        if grey.abs_diff(rows * ROW) < ROW / 2 {
            break path;
        }
        assert!(
            Instant::now() < until,
            "{grey} grey pixels, not {rows} rows"
        );
        thread::sleep(Duration::from_millis(500));
    };
    let sum = Command::new("sha256sum")
        .arg(&path)
        .output()
        .expect("sha256sum");
    assert!(sum.status.success(), "{}", path.display());
    println!(
        "receipt: {}",
        String::from_utf8_lossy(&sum.stdout).trim_end()
    );
}

#[test]
#[ignore = "needs Chrome, a built board and its page; run with --ignored"]
fn only_the_rows_that_are_not_fresh_are_drawn_grey() {
    let (board, url) = serve();
    let mut browser =
        ChromiumExecutor::launch(DriverConfig::default(), env!("CARGO_TARGET_TMPDIR"))
            .expect("a browser");
    browser.navigate("about:blank").expect("a blank page");
    let (_, blank) = picture(&mut browser, "blank");
    browser.navigate(&url).expect("the page loads");
    // Of the demo's six facts, one is stale and one not measured.
    await_grey_rows(&mut browser, &blank, 2, "fresh");
    // With the server gone, every row turns grey.
    drop(board);
    await_grey_rows(&mut browser, &blank, 6, "stale");
}
