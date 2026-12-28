//! Site blocking rules for the browser extension (SPEC F4).
//!
//! The extension only applies what it is sent; every decision is made here,
//! with the same rules as program blocking: a service's sites are blocked
//! during focus if the active profile ticks it, and outside its open hours
//! unless unlocked. The profile's "other domains" are blocked during focus.
//!
//! Each blocked domain becomes one rule: the domain with all its subdomains,
//! minus the service's exceptions under it. Applying the rules of every
//! service side by side gives exactly `domains::is_blocked` per service
//! ("the most specific rule wins"), joined with "blocked if any service
//! blocks it". Tested against `is_blocked` below.

use serde::Serialize;

use crate::domains::covers;
use crate::open_hours::{Context, verdict};
use crate::services::Service;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SiteRule {
    /// Blocked, with all its subdomains.
    pub domain: String,
    /// Subdomains of `domain` that stay open (the service's exceptions).
    pub except: Vec<String>,
    /// The service it comes from; `None` for the profile's other domains.
    pub service_id: Option<i64>,
    /// Blocked because a focus round runs.
    pub focus: bool,
    /// Blocked because it is outside the service's open hours.
    pub hours: bool,
}

/// One rule per blocked domain of `s`.
fn rules_of(s: &Service, focus: bool, hours: bool) -> impl Iterator<Item = SiteRule> + '_ {
    s.domains.iter().map(move |d| SiteRule {
        domain: d.clone(),
        except: s
            .exceptions
            .iter()
            .filter(|e| *e != d && covers(d, e))
            .cloned()
            .collect(),
        service_id: s.id,
        focus,
        hours,
    })
}

/// The rules in force for `ctx`.
pub fn compute(services: &[Service], other_domains: &[String], ctx: &Context) -> Vec<SiteRule> {
    let mut out: Vec<SiteRule> = services
        .iter()
        .filter(|s| !s.domains.is_empty())
        .flat_map(|s| {
            let v = verdict(s, ctx);
            let rules: Vec<SiteRule> = if v.blocked() {
                rules_of(s, v.focus, v.hours).collect()
            } else {
                Vec::new()
            };
            rules
        })
        .collect();
    if ctx.focus_active {
        out.extend(other_domains.iter().map(|d| SiteRule {
            domain: d.clone(),
            except: Vec::new(),
            service_id: None,
            focus: true,
            hours: false,
        }));
    }
    out
}

/// What the browser does with `rules` (mirrors the extension; used to check
/// the rules against `domains::is_blocked`): blocked if some rule covers the host
/// and none of that rule's exceptions do.
#[cfg(test)]
pub fn blocks(rules: &[SiteRule], host: &str) -> bool {
    rules
        .iter()
        .any(|r| covers(&r.domain, host) && !r.except.iter().any(|e| covers(e, host)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domains::is_blocked;
    use crate::open_hours::{EarlyOpen, NO_HOLIDAYS, Unlock};
    use crate::services::{DayRule, OpenHours, ServiceKind, Window};
    use chrono::{NaiveDate, NaiveDateTime};

    fn at(h: u32) -> NaiveDateTime {
        // 2025-01-03 is a Friday.
        NaiveDate::from_ymd_opt(2025, 1, 3)
            .unwrap()
            .and_hms_opt(h, 0, 0)
            .unwrap()
    }

    fn service(id: i64, domains: &[&str], exceptions: &[&str], hours: OpenHours) -> Service {
        Service {
            id: Some(id),
            name: format!("s{id}"),
            template_key: None,
            kind: ServiceKind::Web,
            apps: vec![],
            domains: domains.iter().map(|d| d.to_string()).collect(),
            exceptions: exceptions.iter().map(|d| d.to_string()).collect(),
            hours,
        }
    }

    fn evenings() -> OpenHours {
        let d = DayRule::Windows(vec![Window {
            start_min: 18 * 60,
            end_min: 24 * 60,
        }]);
        OpenHours {
            weekday: d.clone(),
            weekend: d,
        }
    }

    fn ctx<'a>(
        now: NaiveDateTime,
        focus: bool,
        ticked: &'a [i64],
        unlocks: &'a [Unlock],
    ) -> Context<'a> {
        Context {
            now,
            focus_active: focus,
            ticked,
            unlocks,
            rounds_today: 0,
            early_open: EarlyOpen::default(),
            holidays: &NO_HOLIDAYS,
        }
    }

    const HOSTS: &[&str] = &[
        "youtube.com",
        "www.youtube.com",
        "m.youtube.com",
        "music.youtube.com",
        "a.music.youtube.com",
        "x.a.music.youtube.com",
        "notyoutube.com",
        "youtube.com.evil.net",
        "instagram.com",
        "help.instagram.com",
        "example.org",
    ];

    #[test]
    fn rules_match_the_backend_decision_for_every_host() {
        let services = [
            service(
                1,
                &["youtube.com", "a.music.youtube.com"],
                &["music.youtube.com", "x.a.music.youtube.com"],
                OpenHours::default(),
            ),
            service(2, &["instagram.com"], &["help.instagram.com"], evenings()),
        ];
        let rules = compute(&services, &[], &ctx(at(10), true, &[1, 2], &[]));
        for host in HOSTS {
            let expected = services.iter().any(|s| is_blocked(host, &s.rules()));
            assert_eq!(blocks(&rules, host), expected, "{host}");
        }
        assert!(blocks(&rules, "a.music.youtube.com"));
        assert!(!blocks(&rules, "music.youtube.com"));
        assert!(!blocks(&rules, "x.a.music.youtube.com"));
    }

    #[test]
    fn one_service_s_exception_does_not_open_another_s_block() {
        let services = [
            service(
                1,
                &["youtube.com"],
                &["music.youtube.com"],
                OpenHours::default(),
            ),
            service(2, &["music.youtube.com"], &[], OpenHours::default()),
        ];
        let rules = compute(&services, &[], &ctx(at(10), true, &[1, 2], &[]));
        assert!(blocks(&rules, "music.youtube.com"));
    }

    #[test]
    fn focus_blocks_only_ticked_services_and_other_domains() {
        let services = [
            service(1, &["youtube.com"], &[], OpenHours::default()),
            service(2, &["reddit.com"], &[], OpenHours::default()),
        ];
        let other = ["news.example.com".to_string()];
        let rules = compute(&services, &other, &ctx(at(10), true, &[1], &[]));
        assert!(blocks(&rules, "youtube.com"));
        assert!(!blocks(&rules, "reddit.com"));
        assert!(blocks(&rules, "news.example.com"));
        let r = rules
            .iter()
            .find(|r| r.domain == "news.example.com")
            .unwrap();
        assert_eq!((r.service_id, r.focus, r.hours), (None, true, false));
        // Not focusing: nothing (these services have no hours limit).
        assert!(compute(&services, &other, &ctx(at(10), false, &[1], &[])).is_empty());
    }

    #[test]
    fn open_hours_apply_without_focus_until_unlocked() {
        let services = [service(2, &["instagram.com"], &[], evenings())];
        let rules = compute(&services, &[], &ctx(at(10), false, &[], &[]));
        assert_eq!(rules.len(), 1);
        assert!(rules[0].hours && !rules[0].focus);
        assert!(compute(&services, &[], &ctx(at(19), false, &[], &[])).is_empty());
        let unlocks = [Unlock {
            service_id: 2,
            at: at(9),
            valid_until: at(18),
        }];
        assert!(compute(&services, &[], &ctx(at(10), false, &[], &unlocks)).is_empty());
    }
}
