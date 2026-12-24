//! The drawn page in a real browser: a row that is not fresh gets a grey ground, a fresh
//! row a white one. Screenshots are compared with a blank page by the test library. This
//! proves how many rows are grey, not which ones: that is the page model tests' part. Run by
//! hand, with the built program and the built page (the canvas's text and the tab's title are
//! compared with a feed the test fetches itself, not with the pixels):
//! `BOARD_BIN=.. BOARD_PAGE=.. cargo test --locked --test browser -- --ignored`
#![cfg(not(target_arch = "wasm32"))]

// The package aprender-test-lib names its library jugar_probar.
use forjar_arbiter::feed::{parse, Feed, DEMO};
use forjar_arbiter::serve::demo_body;
use forjar_arbiter_web::live::View;
use forjar_arbiter_web::model::{rows, Row, NOT_MEASURED, NO_AGE, UNKNOWN_AGE};
use forjar_arbiter_web::page::{mirror, DEMO_TITLE, TITLE};
use jugar_probar::playbook::ChromiumExecutor;
use jugar_probar::{ActionExecutor, DriverConfig, VisualRegressionConfig, VisualRegressionTester};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// The pixels of one row's ground that a screenshot shows: it is 800 wide and the canvas starts
/// 8 in, so 792 of the 880, by 24. It is also only as high as the window, so rows below about the
/// twentieth are not in it: what is counted here is a demo of six.
const ROW: usize = 792 * 24;

/// The browser library gives every browser the same profile folder, so one test at a time.
static ONE_BROWSER: Mutex<()> = Mutex::new(());

fn alone() -> MutexGuard<'static, ()> {
    ONE_BROWSER.lock().unwrap_or_else(PoisonError::into_inner)
}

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

/// Starts the demo on a port of its choice and returns the page's address.
fn serve() -> (Board, String) {
    serve_from(&["--demo"], "0")
}

/// Starts the program on `port` with the given source and returns the page's address.
fn serve_from(source: &[&str], port: &str) -> (Board, String) {
    let child = Command::new(required("BOARD_BIN"))
        .arg("board")
        .args(source)
        .args(["--port", port, "--page"])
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
    let _alone = alone();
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

/// What the board at `url` answers for `path`.
fn get(url: &str, path: &str) -> String {
    let host = url.trim_start_matches("http://").trim_end_matches('/');
    let mut stream = TcpStream::connect(host).expect("the board answers");
    let ask = format!("GET {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n");
    stream.write_all(ask.as_bytes()).expect("a request");
    let mut answer = String::new();
    stream.read_to_string(&mut answer).expect("an answer");
    let (_, body) = answer.split_once("\r\n\r\n").expect("a body");
    body.to_string()
}

/// The feed as the test itself reads it from the board at `url`.
fn feed_at(url: &str) -> Feed {
    parse(&get(url, "/feed.json")).expect("a feed")
}

fn now() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.expect("a clock after 1970").as_secs()
}

/// An age as its form only: the second it is read at is not compared.
fn form(age: &str) -> &str {
    let timed = age.starts_with(|c: char| c.is_ascii_digit())
        && age
            .chars()
            .all(|c| c.is_ascii_digit() || "smhd ".contains(c));
    if timed {
        "a time"
    } else {
        assert!([NO_AGE, UNKNOWN_AGE, "Age"].contains(&age), "age {age}");
        age
    }
}

/// The lines under the title, each with its age as a form.
fn body(text: &str) -> Vec<String> {
    let line = |line: &str| {
        let (cells, age) = line.rsplit_once('\t').expect("four cells");
        format!("{cells}\t{}", form(age))
    };
    text.lines().skip(1).map(line).collect()
}

/// Waits until the canvas holds the lines of `rows` and the tab's title, which is the first
/// line, begins with `title` and, without an `after`, ends there.
fn await_text(browser: &mut ChromiumExecutor, rows: Vec<Row>, title: &str, after: &str) {
    let want = body(&mirror(&View { status: None, rows }));
    let until = Instant::now() + Duration::from_secs(30);
    loop {
        let text = browser.get_text("#board").unwrap_or_default();
        let tab = browser.get_text("title").unwrap_or_default();
        let titled = if after.is_empty() {
            tab == title
        } else {
            tab.starts_with(&format!("{title} - {after}"))
        };
        if titled && text.lines().next() == Some(tab.as_str()) && body(&text) == want {
            println!("title: {tab}\n{text}");
            return;
        }
        assert!(Instant::now() < until, "title {tab:?}, text {text:?}");
        thread::sleep(Duration::from_millis(500));
    }
}

fn launch() -> ChromiumExecutor {
    ChromiumExecutor::launch(DriverConfig::default(), env!("CARGO_TARGET_TMPDIR"))
        .expect("a browser")
}

#[test]
#[ignore = "needs Chrome, a built board and its page; run with --ignored"]
fn the_canvas_and_the_tab_say_what_the_feed_holds() {
    let _alone = alone();
    let (board, url) = serve();
    let port = url
        .trim_end_matches('/')
        .rsplit(':')
        .next()
        .expect("a port");
    let mut browser = launch();
    browser.navigate(&url).expect("the page loads");
    let up = rows(&feed_at(&url), now());
    await_text(&mut browser, up.clone(), DEMO_TITLE, "");
    drop(board);
    let mut gone = up;
    for row in &mut gone {
        if row.word != NOT_MEASURED {
            row.word = "stale";
        }
    }
    await_text(&mut browser, gone, DEMO_TITLE, "no answer, last answer ");
    // The same page, not reloaded, recovers when the board is back.
    let (_board, again) = serve_from(&["--demo"], port);
    assert_eq!(again, url);
    let back = rows(&feed_at(&url), now());
    await_text(&mut browser, back, DEMO_TITLE, "");
}

/// A state folder with invented counts: the runners are of now and one of their counts is
/// missing, the pull requests are of 2023.
fn state_folder() -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("demo-state");
    fs::create_dir_all(&dir).expect("a folder");
    let date = Command::new("date")
        .args(["-u", "+%Y-%m-%dT%H:%M:%SZ"])
        .output()
        .expect("date");
    let as_of = String::from_utf8(date.stdout).expect("text");
    let runners = format!(
        r#"{{"schema":"arbiter/latest-v1","as_of":"{}","entity":{{"schema":"arbiter/runners-v1",
        "runners_busy":3,"runners_declared":7,"unassigned_queued_jobs":2,"pools":{{}}}}}}"#,
        as_of.trim_end()
    );
    let prs = r#"{"schema":"arbiter/latest-v1","as_of":"2023-11-14T22:13:20Z",
        "entity":{"schema":"arbiter/prs-v1","repos":[{"repo":"demo-repo"}],
        "summary":{"repos_unmeasured":0},"prs":[]}}"#;
    fs::write(dir.join("runners.json"), runners).expect("write");
    fs::write(dir.join("prs.json"), prs).expect("write");
    dir
}

#[test]
#[ignore = "needs Chrome, a built board and its page; run with --ignored"]
fn real_rows_are_said_as_the_feed_holds_them() {
    let _alone = alone();
    let dir = state_folder();
    let dir = dir.to_str().expect("a path");
    let (_board, url) = serve_from(&["--arbiter-state", dir], "0");
    let want = rows(&feed_at(&url), now());
    let words: Vec<&str> = want.iter().map(|r| r.word).collect();
    for word in ["fresh", "stale", NOT_MEASURED] {
        assert!(words.contains(&word), "{words:?}");
    }
    let mut browser = launch();
    browser.navigate(&url).expect("the page loads");
    await_text(&mut browser, want, TITLE, "");
}

/// Longer than one tick of the page, shorter than the time after which it gives up a fetch.
const HOLD: Duration = Duration::from_millis(2500);
/// The title and the header line of a page that has no feed yet.
const HEADER: &str = "Name\tValue\tState\tAge";

/// How long after a request arrived the page is looked at again: more than one tick.
const SECOND_LOOK: Duration = Duration::from_millis(1500);

/// What a small server was asked for its feed.
#[derive(Default)]
struct Seen {
    /// When each feed request arrived.
    arrived: Mutex<Vec<Instant>>,
    answered: AtomicUsize,
    /// The most feed requests that were unanswered at one time.
    most: AtomicUsize,
}

impl Seen {
    fn arrivals(&self) -> MutexGuard<'_, Vec<Instant>> {
        self.arrived.lock().unwrap_or_else(PoisonError::into_inner)
    }
    /// Notes a request and gives back how many have arrived.
    fn arrive(&self) -> usize {
        let mut arrivals = self.arrivals();
        arrivals.push(Instant::now());
        arrivals.len()
    }
    fn asked(&self) -> usize {
        self.arrivals().len()
    }
    fn answered(&self) -> usize {
        self.answered.load(Ordering::SeqCst)
    }
}

/// The page as the running board serves it, with its two files from the page's folder.
struct Files {
    page: String,
    script: Vec<u8>,
    wasm: Vec<u8>,
}

fn files() -> Files {
    let (_board, url) = serve();
    let read = |name: &str| {
        let path = PathBuf::from(required("BOARD_PAGE")).join(name);
        fs::read(path).expect("a file of the page")
    };
    Files {
        page: get(&url, "/"),
        script: read("board.js"),
        wasm: read("board_bg.wasm"),
    }
}

/// Answers one request: the page, its files, or the demo feed after [`HOLD`]. It sends no
/// content security policy: the board's own would stop what one of the tests puts in the page.
fn answer(mut stream: TcpStream, files: &Files, seen: &Seen) {
    let mut head = Vec::new();
    let mut part = [0; 1024];
    while !head.windows(4).any(|w| w == b"\r\n\r\n") {
        match stream.read(&mut part) {
            // A browser also opens connections that it never uses.
            Ok(0) | Err(_) => return,
            Ok(n) => head.extend_from_slice(&part[..n]),
        }
    }
    let head = String::from_utf8_lossy(&head);
    let path = head.split(' ').nth(1).unwrap_or("");
    let (kind, body) = match path {
        "/" => ("text/html; charset=utf-8", files.page.clone().into_bytes()),
        "/board.js" => ("text/javascript; charset=utf-8", files.script.clone()),
        "/board_bg.wasm" => ("application/wasm", files.wasm.clone()),
        "/feed.json" => {
            let open = seen.arrive() - seen.answered();
            seen.most.fetch_max(open, Ordering::SeqCst);
            thread::sleep(HOLD);
            seen.answered.fetch_add(1, Ordering::SeqCst);
            let feed = demo_body(DEMO, now()).expect("the demo feed");
            ("application/json", feed.into_bytes())
        }
        _ => return,
    };
    let length = body.len();
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {length}\r\n\
         Connection: close\r\nCache-Control: no-store\r\n\r\n"
    );
    // The browser may be gone by now.
    let _ = stream
        .write_all(head.as_bytes())
        .and_then(|()| stream.write_all(&body));
}

/// Serves `files`, changed by `change` once the address is known, until the test ends.
fn small_server(change: impl FnOnce(&mut Files, &str)) -> (String, Arc<Seen>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    let url = format!("http://{}/", listener.local_addr().expect("an address"));
    let mut files = files();
    change(&mut files, &url);
    let (files, seen) = (Arc::new(files), Arc::new(Seen::default()));
    let counted = Arc::clone(&seen);
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let (files, seen) = (Arc::clone(&files), Arc::clone(&counted));
            thread::spawn(move || answer(stream, &files, &seen));
        }
    });
    (url, seen)
}

fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let until = Instant::now() + Duration::from_secs(30);
    while !done() {
        assert!(Instant::now() < until, "{what}");
        thread::sleep(Duration::from_millis(100));
    }
}

/// The tab's title and the canvas's text, as they are now.
fn said(browser: &mut ChromiumExecutor) -> (String, String) {
    let tab = browser.get_text("title").unwrap_or_default();
    (tab, browser.get_text("#board").unwrap_or_default())
}

fn demo_rows() -> Vec<Row> {
    let feed = demo_body(DEMO, now()).expect("the demo feed");
    rows(&parse(&feed).expect("a feed"), now())
}

/// Looks at the page twice while the answer to feed request `nth` is held, at once and
/// [`SECOND_LOOK`] after the request arrived, and has `check` judge each look. Whether the
/// answer was still held is asked after the look. A slow machine may end a look only after
/// [`HOLD`]: the test then fails with "the answer went before the page was read", and what
/// the look saw is not judged.
fn look_while_held(
    browser: &mut ChromiumExecutor,
    seen: &Seen,
    nth: usize,
    check: impl Fn(&str, &str, &str),
) {
    wait_until("the feed is not asked for", || seen.asked() >= nth);
    let arrived = seen.arrivals()[nth - 1];
    for (look, after) in [("first look", Duration::ZERO), ("second look", SECOND_LOOK)] {
        thread::sleep((arrived + after).saturating_duration_since(Instant::now()));
        let (tab, text) = said(browser);
        let answered = seen.answered();
        assert_eq!(
            answered,
            nth - 1,
            "{look}: the answer went before the page was read"
        );
        check(look, &tab, &text);
    }
}

#[test]
#[ignore = "needs Chrome, a built board and its page; run with --ignored"]
fn a_slow_answer_greys_nothing_and_no_second_fetch_is_open() {
    let _alone = alone();
    let (url, seen) = small_server(|_, _| {});
    let mut browser = launch();
    browser.navigate(&url).expect("the page loads");
    // While the first answer is held: the title and the header, no row.
    look_while_held(&mut browser, &seen, 1, |look, tab, text| {
        assert_eq!(tab, format!("{TITLE} - waiting for the feed"), "{look}");
        assert_eq!(text, format!("{tab}\n{HEADER}"), "{look}");
    });
    await_text(&mut browser, demo_rows(), DEMO_TITLE, "");
    // While the second is held: the rows of the first stay, and nothing is said to be wrong.
    let up = View {
        status: None,
        rows: demo_rows(),
    };
    let up = body(&mirror(&up));
    look_while_held(&mut browser, &seen, 2, |look, tab, text| {
        assert_eq!(tab, DEMO_TITLE, "{look}");
        assert_eq!(body(text), up, "{look}");
    });
    wait_until("the second answer never went", || seen.answered() >= 2);
    // This cannot fail through the page's "one fetch open" rule alone: it gives up a fetch
    // before the next one is due. It guards those two times.
    let most = seen.most.load(Ordering::SeqCst);
    assert_eq!(most, 1, "two fetches were open at once");
}

#[test]
#[ignore = "needs Chrome, a built board and its page; run with --ignored"]
fn a_fetch_that_the_browser_refuses_is_said_as_no_answer() {
    let _alone = alone();
    // Nothing relative can be resolved against this base, so the browser refuses to open the
    // fetch of the feed. The loader's own relative address is given in full for that reason.
    let (url, seen) = small_server(|files, url| {
        for part in ["<meta charset=\"utf-8\">", "\"./board.js\""] {
            assert!(files.page.contains(part), "{part} is not in the page");
        }
        let meta = "<meta charset=\"utf-8\"><base href=\"mailto:demo\">";
        let page = files.page.replace("<meta charset=\"utf-8\">", meta);
        files.page = page.replace("\"./board.js\"", &format!("\"{url}board.js\""));
    });
    let mut browser = launch();
    browser.navigate(&url).expect("the page loads");
    let want = format!("{TITLE} - no answer");
    wait_until("the page does not say that there is no answer", || {
        said(&mut browser) == (want.clone(), format!("{want}\n{HEADER}"))
    });
    assert_eq!(seen.asked(), 0, "a request was sent");
}
