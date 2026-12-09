//! Whether an edit to a service loosens it (SPEC "開放時段規則"): for a
//! service with open hours, a loosening edit only takes effect the next day,
//! so editing cannot be used to skip the unlock friction and its log.
//!
//! Loosening: longer open hours, a removed program or domain, an added
//! exception. Renaming and stricter edits apply at once.

use crate::domains::covers;
use crate::services::{DayRule, MIDNIGHT, OpenHours, Service};

/// True if the service has any open-hours limit at all.
pub fn is_time_limited(hours: &OpenHours) -> bool {
    hours != &OpenHours::default()
}

/// Open minutes of one day type over 48 hours: `[0, 1440)` is the day
/// itself, `[1440, 2880)` the part of its windows that runs past midnight.
fn open_minutes(rule: &DayRule) -> Vec<bool> {
    let day = MIDNIGHT as usize;
    let mut open = vec![false; 2 * day];
    match rule {
        DayRule::Unrestricted => open[..day].fill(true),
        DayRule::Windows(ws) => {
            for w in ws {
                let (start, end) = (w.start_min as usize, w.end_min as usize);
                let end = if end <= start { end + day } else { end };
                open[start..end].fill(true);
            }
        }
    }
    open
}

/// Every minute open under `new` was already open under `old`. Compared
/// per day type, including the part after midnight, so it errs on the side
/// of "looser" (which only delays the edit by a day).
fn hours_not_longer(old: &OpenHours, new: &OpenHours) -> bool {
    let within = |o: &DayRule, n: &DayRule| {
        let (o, n) = (open_minutes(o), open_minutes(n));
        n.iter().zip(&o).all(|(n, o)| !n || *o)
    };
    within(&old.weekday, &new.weekday) && within(&old.weekend, &new.weekend)
}

/// True if `new` blocks at least everything `old` blocks.
pub fn is_not_looser(old: &Service, new: &Service) -> bool {
    let apps_kept = old.apps.iter().all(|a| new.apps.contains(a));
    let domains_kept = old
        .domains
        .iter()
        .all(|d| new.domains.iter().any(|n| covers(n, d)));
    let no_new_exceptions = new.exceptions.iter().all(|e| old.exceptions.contains(e));
    apps_kept && domains_kept && no_new_exceptions && hours_not_longer(&old.hours, &new.hours)
}

/// Whether an edit from `old` to `new` has to wait until tomorrow.
pub fn edit_waits(old: &Service, new: &Service) -> bool {
    is_time_limited(&old.hours) && !is_not_looser(old, new)
}

/// Whether deleting `s` has to wait until tomorrow.
pub fn delete_waits(s: &Service) -> bool {
    is_time_limited(&s.hours)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::{AppMatcher, Window, builtin_templates};

    fn genshin() -> Service {
        builtin_templates()
            .into_iter()
            .find(|s| s.template_key.as_deref() == Some("genshin"))
            .unwrap()
    }

    fn both(rule: DayRule) -> OpenHours {
        OpenHours {
            weekday: rule.clone(),
            weekend: rule,
        }
    }

    fn from(h: u16, to: u16) -> DayRule {
        DayRule::Windows(vec![Window {
            start_min: h * 60,
            end_min: to * 60,
        }])
    }

    #[test]
    fn unchanged_or_renamed_is_not_looser() {
        let old = genshin();
        assert!(!edit_waits(&old, &old));
        let renamed = Service {
            name: "原神（本體）".into(),
            ..old.clone()
        };
        assert!(!edit_waits(&old, &renamed));
    }

    #[test]
    fn longer_hours_wait_shorter_hours_do_not() {
        let old = genshin(); // 18:00–24:00 every day
        let with = |hours| Service {
            hours,
            ..old.clone()
        };
        assert!(edit_waits(&old, &with(both(from(17, 24)))));
        assert!(edit_waits(&old, &with(both(from(18, 1))))); // past midnight
        assert!(edit_waits(&old, &with(OpenHours::default())));
        assert!(!edit_waits(&old, &with(both(from(19, 24)))));
        assert!(!edit_waits(&old, &with(both(from(20, 22)))));
        assert!(!edit_waits(&old, &with(both(DayRule::Windows(vec![])))));
        let weekend_longer = OpenHours {
            weekday: from(18, 24),
            weekend: from(10, 24),
        };
        assert!(edit_waits(&old, &with(weekend_longer)));
    }

    #[test]
    fn removing_programs_or_domains_waits_adding_them_does_not() {
        let old = Service {
            domains: vec!["hoyolab.com".into()],
            ..genshin()
        };
        let fewer_apps = Service {
            apps: old.apps[..2].to_vec(),
            ..old.clone()
        };
        assert!(edit_waits(&old, &fewer_apps));

        let mut more_apps = old.clone();
        more_apps.apps.push(AppMatcher::Win32 {
            exe: "YuanShen.exe".into(),
            path: None,
            publisher: Some("Someone".into()),
        });
        assert!(!edit_waits(&old, &more_apps));

        let no_domains = Service {
            domains: vec![],
            ..old.clone()
        };
        assert!(edit_waits(&old, &no_domains));
        let broader = Service {
            domains: vec!["com".into()], // covers hoyolab.com
            ..old.clone()
        };
        assert!(!edit_waits(&old, &broader));
    }

    #[test]
    fn adding_an_exception_waits_removing_one_does_not() {
        let old = Service {
            domains: vec!["hoyolab.com".into()],
            exceptions: vec!["wiki.hoyolab.com".into()],
            ..genshin()
        };
        let added = Service {
            exceptions: vec!["wiki.hoyolab.com".into(), "act.hoyolab.com".into()],
            ..old.clone()
        };
        assert!(edit_waits(&old, &added));
        let removed = Service {
            exceptions: vec![],
            ..old.clone()
        };
        assert!(!edit_waits(&old, &removed));
    }

    #[test]
    fn services_without_open_hours_change_at_once() {
        let yt = builtin_templates().remove(0);
        assert!(!is_time_limited(&yt.hours));
        let emptied = Service {
            domains: vec![],
            ..yt.clone()
        };
        assert!(!edit_waits(&yt, &emptied));
        assert!(!delete_waits(&yt));
        assert!(delete_waits(&genshin()));
    }
}
