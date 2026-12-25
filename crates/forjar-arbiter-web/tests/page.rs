//! What the page draws, read from the draw commands of a mounted tree (no browser).

use aprender_present_lib::browser::{Frame, Mounted};
use aprender_present_lib::{Color, DrawCommand, Rect};
use forjar_arbiter::arbiter::{facts, prs_facts};
use forjar_arbiter::feed::{demo_feed, Fact, Feed, Reading, FEED_STALE_S, SCHEMA};
use forjar_arbiter::github::{repos, HeldAll, Main, MAX_REPOS};
use forjar_arbiter_web::live::{Board, View};
use forjar_arbiter_web::model::{rows, Row};
use forjar_arbiter_web::page::{
    clip, clip_name, page, text_width, CELL_HEIGHT, COLUMNS, COLUMN_GAP, DEMO_TITLE, GREY_GROUND,
    GREY_INK, HEIGHT, INK, PAD, ROWS_THAT_FIT, TITLE, WIDTH,
};
use serde_json::json;

/// A drawn text: what, where, in which colour, and the ground painted right after it.
struct Drawn {
    text: String,
    x: f32,
    y: f32,
    ink: Color,
    ground: Option<(Rect, Color)>,
    next: Option<(Rect, Color)>,
}

fn filled(command: Option<&DrawCommand>) -> Option<(Rect, Color)> {
    match command? {
        DrawCommand::Rect { bounds, style, .. } => Some((*bounds, style.fill?)),
        _ => None,
    }
}

fn drawn(feed: &Feed, now: u64) -> Vec<Drawn> {
    drawn_view(&View {
        status: None,
        rows: rows(feed, now),
    })
}

fn drawn_view(view: &View) -> Vec<Drawn> {
    let mut mounted = Mounted::new(page(view), WIDTH, HEIGHT);
    let Frame::Painted(commands) = mounted.frame() else {
        panic!("the page did not paint");
    };
    let mut out = Vec::new();
    for (at, command) in commands.iter().enumerate() {
        if let DrawCommand::Text {
            content,
            position,
            style,
        } = command
        {
            out.push(Drawn {
                text: content.clone(),
                x: position.x,
                y: position.y,
                ink: style.color,
                ground: filled(at.checked_sub(1).and_then(|i| commands.get(i))),
                next: filled(commands.get(at + 1)),
            });
        }
    }
    out
}

/// The four cells drawn for `row`, which must share one line.
fn line<'a>(texts: &'a [Drawn], row: &Row) -> &'a [Drawn] {
    let at = texts.iter().position(|t| t.text == row.name);
    let cells = &texts[at.expect("row drawn")..][..4];
    assert!(cells.iter().all(|c| c.y == cells[0].y), "{}", row.name);
    cells
}

/// `count` facts, each with the given name and measured string.
fn feed_of(count: usize, name: &str, value: &str) -> Feed {
    let fact = Fact {
        value: Reading::Measured(json!(value)),
        measured_at: 100,
        source: "demo-src".into(),
        max_age_s: 30,
    };
    Feed {
        schema: SCHEMA.into(),
        generated_at: 100,
        facts: (0..count)
            .map(|i| (format!("{name}{i:02}"), fact.clone()))
            .collect(),
    }
}

#[test]
fn every_row_is_drawn_with_its_word_on_its_own_line_and_colour() {
    let feed = demo_feed().expect("demo feed");
    let texts = drawn(&feed, 1000);
    let mut last_y = 0.0;
    for row in rows(&feed, 1000) {
        let cells = line(&texts, &row);
        let words: Vec<&str> = cells.iter().map(|c| c.text.as_str()).collect();
        let (name, value) = (row.name.as_str(), row.value.as_str());
        assert_eq!(words, [name, value, row.word, row.age.as_str()]);
        let (ink, ground) = if row.grey {
            (GREY_INK, GREY_GROUND)
        } else {
            (INK, Color::WHITE)
        };
        for cell in cells {
            assert_eq!(cell.ink, ink, "{}", cell.text);
            assert_eq!(cell.ground.expect("ground").1, ground, "{}", cell.text);
        }
        assert!(cells[0].y > last_y && cells[0].y < HEIGHT, "{}", row.name);
        last_y = cells[0].y;
    }
}

#[test]
fn stale_and_not_measured_rows_are_drawn_unlike_a_fresh_one() {
    let fact = |value, measured_at| Fact {
        value,
        measured_at,
        source: "demo-src".into(),
        max_age_s: 30,
    };
    let feed = Feed {
        schema: SCHEMA.into(),
        generated_at: 200,
        facts: [
            (
                "demo-fresh".to_string(),
                fact(Reading::Measured(json!(1)), 200),
            ),
            (
                "demo-stale".to_string(),
                fact(Reading::Measured(json!(2)), 100),
            ),
            (
                "demo-unmeasured".to_string(),
                fact(Reading::NotMeasured, 200),
            ),
        ]
        .into(),
    };
    let texts = drawn(&feed, 200);
    let rows = rows(&feed, 200);
    let look = |at: usize| {
        let cell = &line(&texts, &rows[at])[0];
        (cell.ink, cell.ground.expect("ground").1)
    };
    let fresh = look(0);
    for at in [1, 2] {
        assert_ne!(look(at).0, fresh.0, "{}: text colour", rows[at].name);
        assert_ne!(look(at).1, fresh.1, "{}: ground colour", rows[at].name);
    }
}

#[test]
fn the_title_and_the_headers_are_drawn() {
    let texts = drawn(&demo_feed().expect("demo feed"), 1000);
    let heads = COLUMNS.map(|c| c.0);
    for want in heads.into_iter().chain([DEMO_TITLE]) {
        assert!(texts.iter().any(|t| t.text == want), "{want}");
    }
}

#[test]
fn what_is_wrong_is_said_on_the_title_line() {
    let texts = drawn_view(&View {
        status: Some("no answer".to_string()),
        rows: Vec::new(),
    });
    let want = format!("{TITLE} - no answer");
    assert!(texts.iter().any(|t| t.text == want), "{want}");
}

#[test]
fn a_tree_built_after_the_feed_stopped_draws_every_row_grey() {
    let now = 1000 + FEED_STALE_S + 1;
    let feed = demo_feed().expect("demo feed");
    let texts = drawn(&feed, now);
    for row in rows(&feed, now) {
        assert!(row.grey, "{}", row.name);
        assert!(line(&texts, &row).iter().all(|c| c.ink == GREY_INK));
    }
}

#[test]
fn the_next_cell_ground_covers_what_a_cell_overflows() {
    let feed = feed_of(1, &"W".repeat(80), &"W".repeat(80));
    let texts = drawn(&feed, 100);
    let shown = clip_name(&rows(&feed, 100)[0].name, COLUMNS[0].1 - 2.0 * PAD);
    let at = texts
        .iter()
        .position(|t| t.text == shown)
        .expect("row drawn");
    for (cell, column) in texts[at..at + 3].iter().zip(COLUMNS) {
        let (next, fill) = cell.next.expect("the next cell's ground comes right after");
        assert_eq!(next.x, cell.x - PAD + column.1, "{}", cell.text);
        assert_eq!((next.y, next.height), (cell.y - PAD, CELL_HEIGHT));
        assert_eq!(fill.a, 1.0, "the ground must hide what is under it");
    }
}

#[test]
fn facts_that_do_not_fit_are_counted_on_the_last_line() {
    for (count, more) in [
        (ROWS_THAT_FIT, None),
        (ROWS_THAT_FIT + 1, Some("2 more facts do not fit")),
        (ROWS_THAT_FIT + 5, Some("6 more facts do not fit")),
    ] {
        let texts = drawn(&feed_of(count, "demo-", "v"), 100);
        let bottom = texts.iter().map(|t| t.y).fold(0.0, f32::max) - PAD + CELL_HEIGHT;
        assert!(bottom <= HEIGHT, "{count} facts end at {bottom}");
        assert!(
            bottom + COLUMN_GAP + CELL_HEIGHT > HEIGHT,
            "one more line would fit"
        );
        let names = texts.iter().filter(|t| t.text.starts_with("demo-")).count();
        let hidden = texts.iter().find(|t| t.text.ends_with("do not fit"));
        assert_eq!(hidden.map(|t| t.text.as_str()), more);
        let expected = if more.is_some() {
            ROWS_THAT_FIT - 1
        } else {
            count
        };
        assert_eq!(names, expected);
    }
}

#[test]
fn an_empty_name_still_paints() {
    let mut feed = feed_of(1, "demo-", "v");
    let fact = feed.facts.values().next().expect("a fact").clone();
    feed.facts = [(String::new(), fact)].into();
    assert!(drawn(&feed, 100).iter().any(|t| t.text == "(empty)"));
}

/// Texts that count few characters and are still wider than the value cell.
fn wide() -> [String; 4] {
    [
        "DEGRADED-STANDBY-WAITING-FOR-REPLICA-007".to_string(),
        "0".repeat(40),
        "W".repeat(40),
        "界".repeat(30),
    ]
}

#[test]
fn wide_values_are_drawn_cut_and_marked() {
    for value in wide() {
        let feed = feed_of(1, "demo-", &value);
        let texts = drawn(&feed, 100);
        let shown = &line(&texts, &rows(&feed, 100)[0])[1].text;
        assert!(shown.ends_with('…'), "{shown}");
        assert!(value.starts_with(shown.trim_end_matches('…')), "{shown}");
    }
}

#[test]
fn a_name_of_only_spaces_reads_empty() {
    let mut feed = feed_of(1, "demo-", "v");
    let fact = feed.facts.values().next().expect("a fact").clone();
    feed.facts = [("   ".to_string(), fact)].into();
    assert!(drawn(&feed, 100).iter().any(|t| t.text == "(empty)"));
}

#[test]
fn a_cut_text_fits_with_its_mark() {
    let room = COLUMNS[1].1 - 2.0 * PAD;
    for text in wide() {
        let shown = clip(&text, room);
        assert!(shown.ends_with('…'), "{shown}");
        assert!(text_width(&shown) <= room + 0.01, "{shown}");
    }
    for text in ["abcdefgh", "ééééé"] {
        let start: String = text.chars().take(3).chain(['…']).collect();
        assert_eq!(clip(text, text_width(&start) + 0.1), start);
    }
}

#[test]
fn a_cut_name_keeps_its_last_part() {
    // Two facts of one repository differ only there: cut at the end, they read the same.
    let room = COLUMNS[0].1 - 2.0 * PAD;
    let mut feed = feed_of(1, "demo-", "v");
    let fact = feed.facts.values().next().expect("a fact").clone();
    let names = [".state", ".full"].map(|end| format!("main.demo-{}{end}", "long-name-".repeat(5)));
    feed.facts = names.clone().map(|name| (name, fact.clone())).into();
    let texts = drawn(&feed, 100);
    for (name, end) in names.iter().zip(["….state", "….full"]) {
        let shown = clip_name(name, room);
        assert!(
            shown.starts_with("main.demo-long") && shown.ends_with(end),
            "{shown}"
        );
        assert!(text_width(&shown) <= room + 0.01, "{shown}");
        assert!(texts.iter().any(|t| t.text == shown), "not drawn: {shown}");
    }
}

#[test]
fn a_name_that_fits_or_has_no_short_last_part_is_cut_as_any_text() {
    let room = COLUMNS[0].1 - 2.0 * PAD;
    assert_eq!(clip_name("main.demo-a.state", room), "main.demo-a.state");
    assert_eq!(clip_name("", room), "(empty)");
    for name in ["W".repeat(80), format!("main.{}", "W".repeat(80))] {
        assert_eq!(clip_name(&name, room), clip(&name, room));
    }
}

#[test]
fn a_text_that_just_fits_and_every_demo_row_stay_uncut() {
    let text = "a text that fits";
    assert_eq!(clip(text, text_width(text)), text);
    assert!(clip(text, text_width(text) - 0.5).ends_with('…'));
    for row in rows(&demo_feed().expect("demo feed"), 1000) {
        let cells = [row.name.as_str(), &row.value, row.word, &row.age];
        for (cell, column) in cells.into_iter().zip(COLUMNS) {
            assert_eq!(clip(cell, column.1 - 2.0 * PAD), cell);
        }
    }
    assert_eq!(clip("", 100.0), "(empty)");
    assert_eq!(clip("   ", 100.0), "(empty)");
}

#[test]
fn the_served_canvas_has_the_size_the_page_lays_out_for() {
    let want = format!("<canvas id=\"board\" width=\"{WIDTH}\" height=\"{HEIGHT}\"></canvas>");
    assert!(forjar_arbiter::assets::HTML.contains(&want), "{want}");
}

#[test]
fn an_unchecked_character_is_drawn_as_the_replacement_mark() {
    let room = COLUMNS[1].1 - 2.0 * PAD;
    // U+2031 is 1.74 em wide, more than any character is taken to be.
    for count in [20, 15] {
        let shown = clip(&"\u{2031}".repeat(count), room);
        assert!(shown.starts_with('\u{fffd}'), "{shown}");
        assert!(
            shown.chars().all(|c| c == '\u{fffd}' || c == '…'),
            "{shown}"
        );
        assert!(text_width(&shown) <= room + 0.01, "{shown}");
        assert_eq!(shown.ends_with('…'), count == 20, "{shown}");
    }
    assert_eq!(clip("a\nb\u{200b}c", room), "a\u{fffd}b\u{fffd}c");
    for same in ["é", "界", "かカ", "한", "– — …"] {
        assert_eq!(clip(same, room), same);
    }
    assert_eq!(clip("\u{200b}\u{200d}", room), "\u{fffd}\u{fffd}");
}

/// A feed of one fresh value per name.
fn named(names: &[&str]) -> String {
    let fact = |name: &&str| {
        format!(
            r#""{name}": {{"value": {{"measured": 1}}, "measured_at": 1000, "source": "demo-probe", "max_age_s": 600}}"#
        )
    };
    let facts: Vec<String> = names.iter().map(fact).collect();
    let facts = facts.join(",");
    format!(r#"{{"schema": "board/feed-v1", "generated_at": 1000, "facts": {{{facts}}}}}"#)
}

#[test]
fn a_live_page_says_demo_data_only_while_every_fact_is_from_the_demo() {
    let mut board = Board::default();
    let steps: [(&[&str], &str); 6] = [
        (&["demo-a", "demo-b"], DEMO_TITLE),
        (&["demo-a", "runners.busy"], TITLE),
        (&["prs.red", "runners.busy"], TITLE),
        (&["demo-a"], DEMO_TITLE),
        (&[], TITLE),
        (&["demo-a"], DEMO_TITLE),
    ];
    for (names, want) in steps {
        board.answer(1000, Ok(&named(names)));
        let texts = drawn_view(&board.view(1000));
        assert!(texts.iter().any(|t| t.text == want), "{names:?}");
    }
}

#[test]
fn a_percent_and_an_at_sign_are_wider_than_the_widest_letter() {
    let widest = text_width("%");
    assert_eq!(text_width("@"), widest);
    assert!(widest > text_width("M"), "wider than the widest letter");
}

/// Every fact the board builds with `n` repositories: the arbiter's and GitHub's.
fn board_facts(n: usize) -> usize {
    let names: Vec<String> = (0..n).map(|i| format!("demo-org/demo-{i}")).collect();
    let github = HeldAll::new(n).facts(&repos(&names).expect("names"), 0);
    facts("", 0).len() + prs_facts("", 0).len() + github.len()
}

/// The facts of no repository, and what each one adds, up to the cap. Raising the cap or
/// adding a row without the page turns this red.
#[test]
fn the_page_has_a_line_for_every_fact_the_board_can_hold() {
    let per_repository = board_facts(1) - board_facts(0);
    assert_eq!(ROWS_THAT_FIT, board_facts(0) + per_repository * MAX_REPOS);
}

/// The same, built with as many repositories as the board takes.
#[test]
fn a_full_board_has_no_fact_left_over() {
    assert_eq!(board_facts(MAX_REPOS), ROWS_THAT_FIT);
}

#[test]
fn a_count_from_a_part_of_a_round_is_drawn_as_words() {
    let two = ["demo-org/demo-a".to_string(), "demo-org/demo-b".to_string()];
    let mut held = HeldAll::new(2);
    let red = Main {
        red: Some(true),
        said: "red".to_string(),
    };
    held.mains.renew(&[Some(red), None], 1000);
    let feed = Feed {
        schema: SCHEMA.to_string(),
        generated_at: 1000,
        facts: held.facts(&repos(&two).expect("names"), 1000),
    };
    let texts = drawn(&feed, 1000);
    assert!(texts.iter().any(|t| t.text == "at least 1"));
}
