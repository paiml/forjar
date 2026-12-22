use super::retry;
use std::io::{Error, ErrorKind};
use std::thread;
use std::time::{Duration, Instant};

fn interrupted() -> Error {
    Error::from(ErrorKind::Interrupted)
}

#[test]
fn an_interrupted_call_is_made_again() {
    let mut calls = 0;
    let got = retry(Instant::now() + Duration::from_secs(5), |_| {
        calls += 1;
        if calls < 3 {
            Err(interrupted())
        } else {
            Ok(7)
        }
    });
    assert_eq!((got, calls), (Some(7), 3));
}

#[test]
fn interrupts_never_extend_the_deadline() {
    let wait = Duration::from_millis(100);
    let mut lefts = Vec::new();
    let got: Option<usize> = retry(Instant::now() + wait, |left| {
        lefts.push(left);
        thread::sleep(Duration::from_millis(10));
        Err(interrupted())
    });
    assert_eq!(got, None);
    assert!(lefts.len() > 1, "{lefts:?}");
    assert!(lefts[0] <= wait, "{lefts:?}");
    assert!(lefts.windows(2).all(|w| w[1] < w[0]), "{lefts:?}");
}

#[test]
fn any_other_error_ends_the_call() {
    let mut calls = 0;
    let got: Option<usize> = retry(Instant::now() + Duration::from_secs(5), |_| {
        calls += 1;
        Err(Error::from(ErrorKind::ConnectionReset))
    });
    assert_eq!((got, calls), (None, 1));
}
