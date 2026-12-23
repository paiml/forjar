#[test]
fn the_default_port_is_8787() {
    let args = ["board".to_string(), "--demo".to_string()];
    assert_eq!(super::parse(&args), Ok((None, 8787)));
}

fn port(n: &str) -> Result<u16, String> {
    let args = ["board", "--demo", "--port", n].map(String::from);
    super::parse(&args).map(|board| board.1)
}

#[test]
fn ports_below_1024_are_refused() {
    for n in ["1", "80", "1023"] {
        let said = port(n).expect_err(n);
        assert!(said.contains("0 or 1024 and up"), "{said}");
    }
    assert_eq!(port("0"), Ok(0));
    assert_eq!(port("1024"), Ok(1024));
}
