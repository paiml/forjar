//! The text the canvas holds for who cannot see it: the same as the page draws, cut alike.
//! That the pixels show these words is not proven here.

use aprender_present_lib::browser::{Frame, Mounted};
use aprender_present_lib::DrawCommand;
use forjar_arbiter::feed::{demo_feed, Fact, Feed, Reading, FEED_STALE_S, SCHEMA};
use forjar_arbiter_web::live::View;
use forjar_arbiter_web::model::rows;
use forjar_arbiter_web::page::{mirror, page, HEIGHT, ROWS_THAT_FIT, WIDTH};
use serde_json::json;

/// Every text the page draws for `view`, in drawing order.
fn drawn(view: &View) -> Vec<String> {
    let mut mounted = Mounted::new(page(view), WIDTH, HEIGHT);
    let Frame::Painted(commands) = mounted.frame() else {
        panic!("the page did not paint");
    };
    let text = |command: &DrawCommand| match command {
        DrawCommand::Text { content, .. } => Some(content.clone()),
        _ => None,
    };
    commands.iter().filter_map(text).collect()
}

fn view(feed: &Feed, now: u64, status: Option<&str>) -> View {
    View {
        status: status.map(str::to_string),
        rows: rows(feed, now),
    }
}

/// `count` facts that all hold `value`.
fn feed_of(count: usize, value: &str) -> Feed {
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
            .map(|i| (format!("demo-{i:02}"), fact.clone()))
            .collect(),
    }
}

#[test]
fn the_mirror_says_what_is_drawn_line_by_line() {
    let demo = demo_feed().expect("demo feed");
    let long = "W\t".repeat(80);
    let views = [
        view(&demo, 1000, None),
        view(&demo, 1000 + FEED_STALE_S + 1, Some("no answer")),
        view(&feed_of(1, &long), 100, None),
        view(&feed_of(ROWS_THAT_FIT + 3, " "), 100, None),
        View {
            status: Some("waiting for the feed".into()),
            rows: Vec::new(),
        },
    ];
    for view in views {
        let text = mirror(&view);
        let mut lines = text.lines();
        let mut said = vec![lines.next().unwrap_or_default().to_string()];
        for line in lines {
            let cells: Vec<&str> = line.split('\t').collect();
            assert_eq!(cells.len(), 4, "{line}");
            said.extend(cells.into_iter().map(str::to_string));
        }
        assert_eq!(said, drawn(&view));
    }
}

#[test]
fn the_mirror_of_a_board_without_an_answer_is_its_title_and_header() {
    let waiting = View {
        status: Some("no answer".into()),
        rows: Vec::new(),
    };
    assert_eq!(
        mirror(&waiting),
        "Board - no answer\nName\tValue\tState\tAge"
    );
}
