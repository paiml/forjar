//! The browser part: a one-second timer that fetches the feed and draws. What to do and
//! what to show is decided by `live`.
//! Known limit: if the module itself traps, the canvas keeps its last picture, and nothing
//! in the page can turn it grey then.

use crate::live::{fetched, Board, Failure, View};
use crate::page::{mirror, page, title_line};
use aprender_present_lib::browser::entry::mount;
use js_sys::wasm_bindgen::{closure::Closure, JsCast, JsValue};
use web_sys::{Document, XmlHttpRequest};

/// The feed, on the page's own origin.
const FEED: &str = "/feed.json";
/// A fetch with no answer after this long has failed.
const TIMEOUT_MS: u32 = 4000;
const TICK_MS: i32 = 1000;

fn now() -> u64 {
    (js_sys::Date::now() / 1000.0) as u64
}

fn send() -> Result<XmlHttpRequest, JsValue> {
    let request = XmlHttpRequest::new()?;
    request.open_with_async("GET", FEED, true)?;
    request.set_timeout(TIMEOUT_MS);
    request.send()?;
    Ok(request)
}

/// What a fetch brought, once it has ended.
fn ended(request: &XmlHttpRequest) -> Option<Result<String, Failure>> {
    if request.ready_state() != XmlHttpRequest::DONE {
        return None;
    }
    let status = request.status().unwrap_or(0);
    let body = request.response_text().ok().flatten();
    Some(fetched(status, body))
}

/// Says what is drawn: as the tab's title, and as the text of the canvas, which a screen reader
/// gets in place of the picture. Only a change is written.
fn say(document: &Document, view: &View) {
    let title = title_line(view);
    if document.title() != title {
        document.set_title(&title);
    }
    if let Some(canvas) = document.get_element_by_id("board") {
        let text = mirror(view);
        if canvas.text_content().as_deref() != Some(text.as_str()) {
            canvas.set_text_content(Some(&text));
        }
    }
}

/// Mounts the page on the canvas named board and keeps it up to date while it is open.
pub fn start() {
    let mut board = Board::default();
    let view = board.view(now());
    let first = page(&view);
    let handle = mount("board", first, Box::new(|_, _| {})).expect("no canvas named board");
    let window = web_sys::window().expect("no window");
    let document = window.document().expect("no document");
    say(&document, &view);
    let mut pending: Option<XmlHttpRequest> = None;
    let mut tick = move || {
        let now = now();
        if let Some(got) = pending.as_ref().and_then(ended) {
            board.answer(now, got.as_deref().map_err(|&why| why));
            pending = None;
        }
        if board.due(now) {
            board.sent(now);
            match send() {
                Ok(request) => pending = Some(request),
                Err(_) => board.answer(now, Err(Failure::NoAnswer)),
            }
        }
        // Nothing is drawn while the page is hidden; the first tick after that draws from
        // the state at that time.
        if !document.hidden() {
            let view = board.view(now);
            handle.update(|mounted| mounted.set_root(page(&view)));
            say(&document, &view);
        }
    };
    tick();
    let tick = Closure::<dyn FnMut()>::new(tick);
    window
        .set_interval_with_callback_and_timeout_and_arguments_0(
            tick.as_ref().unchecked_ref(),
            TICK_MS,
        )
        .expect("no timer");
    tick.forget();
}
