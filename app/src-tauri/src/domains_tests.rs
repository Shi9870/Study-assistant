use super::*;

#[test]
fn normalizes_urls_to_bare_domains() {
    let ok =
        |input: &str, want: &str| assert_eq!(normalize(input).as_deref(), Ok(want), "{input:?}");
    ok("https://www.YouTube.com/watch?v=1", "youtube.com");
    ok("http://user:pw@Example.COM:8080/path#x", "example.com");
    ok(" m.youtube.com ", "m.youtube.com");
    ok("example.com.", "example.com");
    ok("youtu.be", "youtu.be");
}

#[test]
fn converts_international_domains_to_punycode() {
    assert_eq!(
        normalize("例子.台灣").as_deref(),
        Ok("xn--fsqu00a.xn--kpry57d")
    );
    assert_eq!(
        normalize("https://www.Bücher.de/").as_deref(),
        Ok("xn--bcher-kva.de")
    );
}

#[test]
fn rejects_invalid_input_with_a_reason() {
    let err = |input: &str, want: DomainError| assert_eq!(normalize(input), Err(want), "{input:?}");
    err("", DomainError::Empty);
    err("https://", DomainError::Empty);
    err("*.youtube.com", DomainError::Wildcard);
    err("192.168.0.1", DomainError::IpAddress);
    err("[::1]", DomainError::IpAddress);
    err("localhost", DomainError::MissingTld);
    err("a.b.123", DomainError::MissingTld);
    err("a.b.c1", DomainError::MissingTld);
    err("exa mple.com", DomainError::InvalidCharacters);
    err("-bad.com", DomainError::InvalidCharacters);
    err(
        &format!("{}.com", "a".repeat(64)),
        DomainError::InvalidCharacters,
    );
}

#[test]
fn a_domain_covers_its_subdomains_only() {
    assert!(covers("youtube.com", "youtube.com"));
    assert!(covers("youtube.com", "www.youtube.com"));
    assert!(covers("youtube.com", "a.b.youtube.com"));
    assert!(!covers("youtube.com", "notyoutube.com"));
    assert!(!covers("youtube.com", "youtube.com.evil.net"));
    assert!(!covers("m.youtube.com", "youtube.com"));
}

#[test]
fn exception_beats_a_less_specific_block() {
    let rules = [Rule::block("youtube.com"), Rule::allow("music.youtube.com")];
    assert!(is_blocked("www.youtube.com", &rules));
    assert!(!is_blocked("music.youtube.com", &rules));
    assert!(!is_blocked("x.music.youtube.com", &rules));
    assert!(!is_blocked("example.com", &rules));
}

#[test]
fn more_specific_block_beats_a_broader_exception() {
    let rules = [Rule::allow("google.com"), Rule::block("news.google.com")];
    assert!(is_blocked("news.google.com", &rules));
    assert!(!is_blocked("docs.google.com", &rules));
}

#[test]
fn equal_specificity_prefers_the_exception() {
    // Can only come from two different sources (e.g. two services), since a
    // conflict inside one list is rejected before saving.
    let rules = [Rule::block("a.com"), Rule::allow("a.com")];
    assert!(!is_blocked("a.com", &rules));
}

#[test]
fn detects_conflicts() {
    let rules = [
        Rule::block("a.com"),
        Rule::allow("a.com"),
        Rule::block("b.com"),
        Rule::allow("c.b.com"),
    ];
    assert_eq!(conflicts(&rules), ["a.com"]);
}

#[test]
fn preview_lists_blocked_and_allowed_examples() {
    let rules = [Rule::block("youtube.com"), Rule::allow("music.youtube.com")];
    let lines = preview("youtube.com", &rules);
    let get = |h: &str| lines.iter().find(|l| l.host == h).unwrap().blocked;
    assert!(get("youtube.com"));
    assert!(get("www.youtube.com"));
    assert!(get("m.youtube.com"));
    assert!(!get("music.youtube.com"));
    assert!(!get("notyoutube.com"));
    assert!(!get("youtube.com.example.net"));
}
