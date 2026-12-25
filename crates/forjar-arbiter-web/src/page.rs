//! The widget tree: a title, a header line, then one line for each row.
//!
//! A line is a `Row` of fixed-width cells, each a `Container` with its own ground and a
//! `Text`. Cells are painted left to right, so the next cell's ground covers any text
//! that is wider than its own cell, whatever the font measures. Text is first cut to an
//! estimated width, as the library can neither measure a text nor bound a drawn one.

use crate::live::View;
use crate::model::Row;
use aprender_present_lib::widgets::row::CrossAxisAlignment;
use aprender_present_lib::widgets::{Column, Container, Row as Line, Text};
use aprender_present_lib::{Color, FontWeight, Widget};
use provable_contracts_macros::contract;

/// The canvas width the layout is made for.
pub const WIDTH: f32 = 900.0;
/// The canvas height the layout is made for: the title and header, and a line for each row. A
/// smaller window scrolls.
pub const HEIGHT: f32 = 80.0 + ROWS_THAT_FIT as f32 * (CELL_HEIGHT + COLUMN_GAP);
/// Lines that fit under the title and header: enough for every fact the board can hold.
pub const ROWS_THAT_FIT: usize = 57;
/// The page's title.
pub const TITLE: &str = "Board";
/// The title while every fact shown is from the demo.
pub const DEMO_TITLE: &str = "Board (demo data)";
/// Text of a fresh row.
pub const INK: Color = Color::BLACK;
/// Text of a stale or not measured row.
pub const GREY_INK: Color = grey(0.45);
/// Ground of a stale or not measured row.
pub const GREY_GROUND: Color = grey(0.92);
/// Space between two lines.
pub const COLUMN_GAP: f32 = 2.0;
/// Height of a line, in pixels.
pub const CELL_HEIGHT: f32 = 24.0;
/// Space between a cell's edge and its text.
pub const PAD: f32 = 4.0;
/// Font size of a cell's text, in pixels.
pub const FONT_SIZE: f32 = 14.0;

/// Header and width in pixels of each column.
pub const COLUMNS: [(&str, f32); 4] = [
    ("Name", 260.0),
    ("Value", 340.0),
    ("State", 140.0),
    ("Age", 140.0),
];

const fn grey(v: f32) -> Color {
    Color {
        r: v,
        g: v,
        b: v,
        a: 1.0,
    }
}

/// The whole page for `view`; what is wrong is said on the title line.
pub fn page(view: &View) -> Box<dyn Widget> {
    let mut column = Column::new()
        .cross_axis_alignment(CrossAxisAlignment::Start)
        .gap(COLUMN_GAP)
        .child(Text::new(title_line(view)).font_size(24.0));
    for written in under_title(view) {
        column = column.child(line(written));
    }
    Box::new(column)
}

/// What the page draws, as text: the title line, then one line for each line under it, its four
/// cells cut as they are drawn and held apart by tabs, which no cut cell holds. The canvas
/// carries it for who cannot see the picture.
#[contract("live-board-v1", equation = "page_text")]
pub fn mirror(view: &View) -> String {
    let lines = under_title(view).into_iter().map(|l| l.cells.join("\t"));
    let all: Vec<String> = std::iter::once(title_line(view)).chain(lines).collect();
    all.join("\n")
}

/// The title as it is drawn, with what is wrong.
pub fn title_line(view: &View) -> String {
    let name = title(&view.rows);
    match &view.status {
        Some(status) => format!("{name} - {status}"),
        None => name.to_string(),
    }
}

/// One line under the title: its texts, cut to their columns, and how they are drawn.
struct Written {
    cells: [String; 4],
    ink: Color,
    ground: Color,
    weight: FontWeight,
}

fn written(texts: [&str; 4], ink: Color, ground: Color, weight: FontWeight) -> Written {
    let cells = std::array::from_fn(|i| {
        let cut = if i == 0 { clip_name } else { clip };
        cut(texts[i], COLUMNS[i].1 - 2.0 * PAD)
    });
    Written {
        cells,
        ink,
        ground,
        weight,
    }
}

/// The header, a line for each fact that fits, and the count of those that do not.
fn under_title(view: &View) -> Vec<Written> {
    let head = |texts| written(texts, INK, Color::WHITE, FontWeight::Bold);
    let rows = &view.rows;
    // A fact that does not fit is counted on the last line, never dropped in silence.
    let shown = if rows.len() > ROWS_THAT_FIT {
        ROWS_THAT_FIT - 1
    } else {
        rows.len()
    };
    let mut lines = vec![head(COLUMNS.map(|c| c.0))];
    lines.extend(rows[..shown].iter().map(fact_line));
    if shown < rows.len() {
        let more = format!("{} more facts do not fit", rows.len() - shown);
        lines.push(head(["(more)", more.as_str(), "not shown", "-"]));
    }
    lines
}

/// Demo data is what every name says it is; no fact at all is not the demo.
fn title(rows: &[Row]) -> &'static str {
    let demo = !rows.is_empty() && rows.iter().all(|r| r.name.starts_with("demo-"));
    if demo {
        DEMO_TITLE
    } else {
        TITLE
    }
}

/// One row, grey in text and ground unless fresh.
fn fact_line(row: &Row) -> Written {
    let (ink, ground) = if row.grey {
        (GREY_INK, GREY_GROUND)
    } else {
        (INK, Color::WHITE)
    };
    let (name, value, age) = (row.name.as_str(), row.value.as_str(), row.age.as_str());
    written(
        [name, value, row.word, age],
        ink,
        ground,
        FontWeight::Normal,
    )
}

fn line(written: Written) -> Line {
    let mut line = Line::new().cross_axis_alignment(CrossAxisAlignment::Start);
    for (&(_, width), text) in COLUMNS.iter().zip(written.cells) {
        let text = Text::new(text)
            .font_size(FONT_SIZE)
            .font_weight(written.weight)
            .color(written.ink);
        line = line.child(cell(text, width, written.ground));
    }
    line
}

/// A box of exactly `width` by [`CELL_HEIGHT`].
fn cell(text: Text, width: f32, ground: Color) -> Container {
    Container::new()
        .background(ground)
        .padding(PAD)
        .min_width(width)
        .max_width(width)
        .min_height(CELL_HEIGHT)
        .max_height(CELL_HEIGHT)
        .child(text)
}

/// Whether `c` is drawn as it is: only characters whose width was checked in the fonts.
fn checked(c: char) -> bool {
    matches!(c, ' '..='~' | '\u{a0}'..='\u{ac}' | '\u{ae}'..='\u{17f}' | '–' | '—' | '…'
        | '\u{3041}'..='\u{3096}' | '\u{309b}'..='\u{30ff}'
        | '\u{4e00}'..='\u{9fef}' | '\u{ac00}'..='\u{d7a3}')
}

/// The width of `c` in em. Never less than what is drawn for printable ASCII in DejaVu Sans,
/// Verdana and Arial; every other checked character is at most 1.07 em in those and Noto Sans
/// CJK, and U+FFFD at most 1.03 em in DejaVu Sans. Normal weight; other fonts are not checked.
fn em(c: char) -> f32 {
    match c {
        '%' | '@' => 1.1,
        'm' | 'w' | 'M' | 'W' => 1.0,
        'A'..='Z' => 0.80,
        'a'..='z' | '0'..='9' => 0.65,
        c if c.is_ascii() => 0.84,
        _ => 1.5,
    }
}

/// The estimated width of a cell's `text`, in pixels.
pub fn text_width(text: &str) -> f32 {
    text.chars().map(|c| em(c) * FONT_SIZE).sum()
}

/// `text` if it fits in `room` pixels, else its start and `…`. A character that is not `checked`
/// is drawn, and measured, as U+FFFD. Never blank: an empty `Text`
/// fails the library's check and stops the whole page from painting.
pub fn clip(text: &str, room: f32) -> String {
    if text.trim().is_empty() {
        return "(empty)".to_string();
    }
    let text: String = text
        .chars()
        .map(|c| if checked(c) { c } else { '\u{fffd}' })
        .collect();
    if text_width(&text) <= room {
        return text;
    }
    let mut left = room - text_width("…");
    let fits = |c: &char| {
        left -= em(*c) * FONT_SIZE;
        left >= 0.0
    };
    let head: String = text.chars().take_while(fits).collect();
    format!("{head}…")
}

/// As [`clip`], but a name that is cut keeps what follows its last dot, where that leaves room:
/// the facts of one repository differ only there.
pub fn clip_name(name: &str, room: f32) -> String {
    let whole = clip(name, f32::INFINITY);
    let (start, end) = whole.split_at(whole.rfind('.').unwrap_or(whole.len()));
    let left = room - text_width(end);
    if text_width(&whole) <= room || left < text_width("…") {
        return clip(&whole, room);
    }
    clip(start, left) + end
}
