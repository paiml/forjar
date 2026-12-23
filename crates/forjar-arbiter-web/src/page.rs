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

/// The canvas width the layout is made for.
pub const WIDTH: f32 = 900.0;
/// The canvas height the layout is made for.
pub const HEIGHT: f32 = 600.0;
/// Lines that fit under the title and header.
pub const ROWS_THAT_FIT: usize = 20;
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
    let name = title(&view.rows);
    let title = match &view.status {
        Some(status) => format!("{name} - {status}"),
        None => name.to_string(),
    };
    let heads = COLUMNS.map(|c| c.0);
    let mut column = Column::new()
        .cross_axis_alignment(CrossAxisAlignment::Start)
        .gap(COLUMN_GAP)
        .child(Text::new(title).font_size(24.0))
        .child(line(heads, INK, Color::WHITE, FontWeight::Bold));
    let rows = &view.rows;
    // A fact that does not fit is counted on the last line, never dropped in silence.
    let shown = if rows.len() > ROWS_THAT_FIT {
        ROWS_THAT_FIT - 1
    } else {
        rows.len()
    };
    for row in &rows[..shown] {
        column = column.child(fact_line(row));
    }
    if shown < rows.len() {
        let more = format!("{} more facts do not fit", rows.len() - shown);
        let texts = ["(more)", more.as_str(), "not shown", "-"];
        column = column.child(line(texts, INK, Color::WHITE, FontWeight::Bold));
    }
    Box::new(column)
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
fn fact_line(row: &Row) -> Line {
    let (ink, ground) = if row.grey {
        (GREY_INK, GREY_GROUND)
    } else {
        (INK, Color::WHITE)
    };
    let (name, value, age) = (row.name.as_str(), row.value.as_str(), row.age.as_str());
    line(
        [name, value, row.word, age],
        ink,
        ground,
        FontWeight::Normal,
    )
}

fn line(texts: [&str; 4], ink: Color, ground: Color, weight: FontWeight) -> Line {
    let mut line = Line::new().cross_axis_alignment(CrossAxisAlignment::Start);
    for (&(_, width), text) in COLUMNS.iter().zip(texts) {
        let text = Text::new(clip(text, width - 2.0 * PAD))
            .font_size(FONT_SIZE)
            .font_weight(weight)
            .color(ink);
        line = line.child(cell(text, width, ground));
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
