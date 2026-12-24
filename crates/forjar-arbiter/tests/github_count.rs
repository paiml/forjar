//! The two counts of red ones, `main.red` and `main.full_red`, while a repository is unknown:
//! the count can only rise and says `at least`. Every name is invented.

use forjar_arbiter::feed::Reading;
use forjar_arbiter::github::{repos, Full, FullRead, HeldAll, Main, Repo};
use serde_json::{json, Value};

fn two() -> Vec<Repo> {
    let named = |name: &str| format!("demo-org/{name}=full.yml#all tests");
    repos(&[named("demo-a"), named("demo-b")]).expect("names")
}

/// One round in which each of the two reads red, green or, as `None`, unknown.
fn round(held: &mut HeldAll, reds: [Option<bool>; 2], sent: u64) {
    let said = "demo".to_string();
    let main = |red: Option<bool>| {
        red.map(|_| Main {
            red,
            said: said.clone(),
        })
    };
    let full = |red: Option<bool>| match red {
        None => FullRead::Unread,
        Some(_) => FullRead::Said(Full {
            red,
            said: said.clone(),
        }),
    };
    held.mains.renew(&reds.map(main), sent);
    held.full.renew(&two(), &reds.map(full), sent);
}

/// `main.red` and `main.full_red`, each with its time.
fn counts(held: &HeldAll, now: u64) -> [(Value, u64); 2] {
    let facts = held.facts(&two(), now);
    ["main.red", "main.full_red"].map(|name| {
        let fact = &facts[name];
        let value = match &fact.value {
            Reading::Measured(v) => v.clone(),
            Reading::NotMeasured => Value::Null,
        };
        (value, fact.measured_at)
    })
}

/// The same value and time for both counts.
fn both(value: Value, at: u64) -> [(Value, u64); 2] {
    [(value.clone(), at), (value, at)]
}

const RED: Option<bool> = Some(true);
const GREEN: Option<bool> = Some(false);

#[test]
fn a_red_beside_an_unknown_one_raises_a_count_of_zero() {
    let mut held = HeldAll::new(2);
    round(&mut held, [GREEN, GREEN], 1000);
    assert_eq!(counts(&held, 1000), both(json!(0), 1000));
    round(&mut held, [RED, None], 1300);
    assert_eq!(counts(&held, 1300), both(json!("at least 1"), 1300));
    // All known again: the number.
    round(&mut held, [RED, GREEN], 1600);
    assert_eq!(counts(&held, 1600), both(json!(1), 1600));
}

#[test]
fn a_red_beside_an_unknown_one_is_counted_when_no_count_is_held() {
    let mut held = HeldAll::new(2);
    round(&mut held, [RED, None], 1000);
    assert_eq!(counts(&held, 1000), both(json!("at least 1"), 1000));
}

#[test]
fn a_raised_lower_bound_stays_at_least_until_a_full_round() {
    let mut held = HeldAll::new(2);
    round(&mut held, [RED, None], 1000);
    for (reds, sent) in [([RED, None], 1300), ([GREEN, None], 1600)] {
        round(&mut held, reds, sent);
        assert_eq!(counts(&held, sent), both(json!("at least 1"), 1000));
    }
    round(&mut held, [RED, RED], 1900);
    assert_eq!(counts(&held, 1900), both(json!(2), 1900));
}

#[test]
fn a_green_beside_an_unknown_one_measures_no_count() {
    let mut held = HeldAll::new(2);
    round(&mut held, [GREEN, None], 1000);
    assert_eq!(counts(&held, 1300), both(Value::Null, 1300));
}

#[test]
fn a_part_of_a_round_never_lowers_a_count_nor_renews_it() {
    let mut held = HeldAll::new(2);
    round(&mut held, [RED, RED], 1000);
    round(&mut held, [RED, None], 1300);
    assert_eq!(counts(&held, 1300), both(json!(2), 1000));
    // All known again: exact, also when lower.
    round(&mut held, [GREEN, RED], 1600);
    assert_eq!(counts(&held, 1600), both(json!(1), 1600));
    // As high as the held one is no news: the time stays.
    round(&mut held, [None, RED], 1900);
    assert_eq!(counts(&held, 1900), both(json!(1), 1600));
}
