//! Domain rules shared by profiles and the service library (SPEC "網域規則").
//!
//! - `example.com` covers the domain and all its subdomains.
//! - The most specific matching rule wins; at equal specificity an exception
//!   (allow) beats a block. So block `youtube.com` + exception
//!   `music.youtube.com` lets `music.youtube.com` through and blocks the rest.
//! - The same domain in both lists is a conflict, reported before saving.
//! - Input is normalized (scheme, credentials, path, query, port, `www.`
//!   stripped; lowercased; international names to punycode) or rejected with
//!   a reason the UI can show.

use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum DomainError {
    Empty,
    /// `*.example.com`: not needed, `example.com` already covers subdomains.
    Wildcard,
    IpAddress,
    /// No top-level domain, e.g. `localhost` or `youtube`.
    MissingTld,
    InvalidCharacters,
    TooLong,
}

/// `"https://www.YouTube.com/watch?v=1"` -> `"youtube.com"`;
/// `"例子.台灣"` -> `"xn--fsqu00a.xn--kpry57d"`.
pub fn normalize(input: &str) -> Result<String, DomainError> {
    let mut s = input.trim();
    if let Some(i) = s.find("://") {
        s = &s[i + 3..];
    }
    let s = s.split(['/', '?', '#']).next().unwrap_or("");
    let s = s.rsplit('@').next().unwrap_or(""); // drop user:pass@
    let host = match s.rsplit_once(':') {
        Some((h, port)) if port.bytes().all(|b| b.is_ascii_digit()) => h,
        _ => s,
    };
    let host = host.trim_end_matches('.');
    if host.is_empty() {
        return Err(DomainError::Empty);
    }
    if host.contains('*') {
        return Err(DomainError::Wildcard);
    }
    if host.starts_with('[') || host.parse::<std::net::Ipv4Addr>().is_ok() {
        return Err(DomainError::IpAddress);
    }
    let ascii = idna::domain_to_ascii(host).map_err(|_| DomainError::InvalidCharacters)?;
    let ascii = ascii.strip_prefix("www.").unwrap_or(&ascii).to_string();
    validate_ascii(&ascii)?;
    Ok(ascii)
}

fn validate_ascii(host: &str) -> Result<(), DomainError> {
    if host.len() > 253 {
        return Err(DomainError::TooLong);
    }
    let labels: Vec<&str> = host.split('.').collect();
    if labels.len() < 2 {
        return Err(DomainError::MissingTld);
    }
    let label_ok = |l: &&str| {
        !l.is_empty()
            && l.len() <= 63
            && !l.starts_with('-')
            && !l.ends_with('-')
            && l.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    };
    if !labels.iter().all(label_ok) {
        return Err(DomainError::InvalidCharacters);
    }
    // Real top-level domains are letters only, or punycode (`xn--...`).
    let tld = labels[labels.len() - 1];
    let tld_ok =
        (tld.len() >= 2 && tld.bytes().all(|b| b.is_ascii_lowercase())) || tld.starts_with("xn--");
    if !tld_ok {
        return Err(DomainError::MissingTld);
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum RuleKind {
    Block,
    /// An exception: allowed even if a less specific rule blocks it.
    Allow,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Rule {
    pub domain: String,
    pub kind: RuleKind,
}

impl Rule {
    pub fn block(d: &str) -> Self {
        Self {
            domain: d.into(),
            kind: RuleKind::Block,
        }
    }
    pub fn allow(d: &str) -> Self {
        Self {
            domain: d.into(),
            kind: RuleKind::Allow,
        }
    }
}

/// True if `host` is `domain` or one of its subdomains (label-aligned, so
/// `notyoutube.com` does not match `youtube.com`).
pub fn covers(domain: &str, host: &str) -> bool {
    host == domain
        || host
            .strip_suffix(domain)
            .is_some_and(|rest| rest.ends_with('.'))
}

fn specificity(domain: &str) -> usize {
    domain.split('.').count()
}

/// The rule that decides `host`, if any: the most specific covering rule,
/// with Allow winning ties.
pub fn decide<'a>(host: &str, rules: &'a [Rule]) -> Option<&'a Rule> {
    rules
        .iter()
        .filter(|r| covers(&r.domain, host))
        .max_by_key(|r| (specificity(&r.domain), r.kind == RuleKind::Allow))
}

pub fn is_blocked(host: &str, rules: &[Rule]) -> bool {
    decide(host, rules).is_some_and(|r| r.kind == RuleKind::Block)
}

/// Domains listed as both blocked and allowed.
pub fn conflicts(rules: &[Rule]) -> Vec<String> {
    let mut out: Vec<String> = rules
        .iter()
        .filter(|r| r.kind == RuleKind::Block)
        .filter(|b| {
            rules
                .iter()
                .any(|a| a.kind == RuleKind::Allow && a.domain == b.domain)
        })
        .map(|r| r.domain.clone())
        .collect();
    out.dedup();
    out
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewLine {
    pub host: String,
    pub blocked: bool,
}

/// Example hosts for one rule and whether the whole rule set blocks them:
/// the domain itself, `www.` and another subdomain, every exception under it,
/// and two look-alikes that must not match.
pub fn preview(domain: &str, rules: &[Rule]) -> Vec<PreviewLine> {
    let mut hosts = vec![
        domain.to_string(),
        format!("www.{domain}"),
        format!("m.{domain}"),
    ];
    hosts.extend(
        rules
            .iter()
            .filter(|r| r.domain != domain && covers(domain, &r.domain))
            .map(|r| r.domain.clone()),
    );
    hosts.push(format!("not{domain}"));
    hosts.push(format!("{domain}.example.net"));
    hosts
        .into_iter()
        .map(|h| PreviewLine {
            blocked: is_blocked(&h, rules),
            host: h,
        })
        .collect()
}

#[cfg(test)]
#[path = "domains_tests.rs"]
mod tests;
