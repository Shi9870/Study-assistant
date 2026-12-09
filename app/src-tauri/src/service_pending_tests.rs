use super::*;
use crate::services::{DayRule, OpenHours, Window};

const WIN: &str = r"C:\Windows";

fn day(d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2025, 1, d).unwrap()
}

fn db() -> Db {
    let db = Db::open_in_memory().unwrap();
    crate::profiles::seed_builtins(&db).unwrap();
    db
}

fn by_key(db: &Db, key: &str) -> Service {
    service_store::list(db)
        .unwrap()
        .into_iter()
        .find(|s| s.template_key.as_deref() == Some(key))
        .unwrap()
}

fn from_hour(h: u16) -> OpenHours {
    let rule = DayRule::Windows(vec![Window {
        start_min: h * 60,
        end_min: 24 * 60,
    }]);
    OpenHours {
        weekday: rule.clone(),
        weekend: rule,
    }
}

#[test]
fn a_looser_edit_waits_until_tomorrow() {
    let db = db();
    let steam = by_key(&db, "steam");
    let id = steam.id.unwrap();
    let longer = Service {
        hours: from_hour(15),
        ..steam.clone()
    };
    assert_eq!(
        edit(&db, longer.clone(), WIN, day(3)).unwrap(),
        Outcome::Scheduled {
            from: "2025-01-04".into()
        }
    );
    assert_eq!(get(&db, id).unwrap(), steam); // unchanged today
    let p = pending(&db, id).unwrap().unwrap();
    assert_eq!(p.service.as_ref(), Some(&longer));

    apply_due(&db, WIN, day(3)).unwrap();
    assert_eq!(get(&db, id).unwrap(), steam);
    apply_due(&db, WIN, day(4)).unwrap();
    assert_eq!(get(&db, id).unwrap(), longer);
    assert_eq!(pending(&db, id).unwrap(), None);
}

#[test]
fn a_stricter_edit_applies_now_and_drops_the_waiting_one() {
    let db = db();
    let steam = by_key(&db, "steam");
    let id = steam.id.unwrap();
    let longer = Service {
        hours: from_hour(15),
        ..steam.clone()
    };
    edit(&db, longer, WIN, day(3)).unwrap();
    let shorter = Service {
        hours: from_hour(20),
        ..steam
    };
    let out = edit(&db, shorter.clone(), WIN, day(3)).unwrap();
    assert_eq!(
        out,
        Outcome::Applied {
            service: Some(shorter.clone())
        }
    );
    assert_eq!(pending(&db, id).unwrap(), None);
    apply_due(&db, WIN, day(9)).unwrap();
    assert_eq!(get(&db, id).unwrap(), shorter);
}

#[test]
fn services_without_open_hours_change_and_delete_at_once() {
    let db = db();
    let yt = by_key(&db, "youtube");
    let emptied = Service {
        domains: vec![],
        ..yt.clone()
    };
    assert!(matches!(
        edit(&db, emptied, WIN, day(3)).unwrap(),
        Outcome::Applied { .. }
    ));
    assert_eq!(
        remove(&db, yt.id.unwrap(), day(3)).unwrap(),
        Outcome::Applied { service: None }
    );
    assert_eq!(get(&db, yt.id.unwrap()), Err(ServiceError::NotFound));
}

#[test]
fn deleting_a_time_limited_service_waits_and_then_unticks_it() {
    let db = db();
    let id = by_key(&db, "genshin").id.unwrap();
    let mut study = crate::profiles::list(&db).unwrap().remove(0);
    study.data.blocked_services.push(id);
    crate::profiles::save(&db, study.clone()).unwrap();

    assert!(matches!(
        remove(&db, id, day(3)).unwrap(),
        Outcome::Scheduled { .. }
    ));
    let entry = entries(&db)
        .unwrap()
        .into_iter()
        .find(|e| e.service.id == Some(id))
        .unwrap();
    assert_eq!(entry.pending.unwrap().service, None);

    apply_due(&db, WIN, day(4)).unwrap();
    assert_eq!(get(&db, id), Err(ServiceError::NotFound));
    let study = crate::profiles::get(&db, study.id.unwrap()).unwrap();
    assert!(!study.data.blocked_services.contains(&id));
}

#[test]
fn a_waiting_change_can_be_cancelled() {
    let db = db();
    let id = by_key(&db, "genshin").id.unwrap();
    remove(&db, id, day(3)).unwrap();
    cancel(&db, id).unwrap();
    apply_due(&db, WIN, day(9)).unwrap();
    assert!(get(&db, id).is_ok());
}

#[test]
fn a_waiting_rename_cannot_take_a_used_name() {
    let db = db();
    let steam = by_key(&db, "steam");
    let clash = Service {
        name: "Discord".into(),
        hours: OpenHours::default(),
        ..steam
    };
    assert_eq!(edit(&db, clash, WIN, day(3)), Err(ServiceError::NameTaken));
}

#[test]
fn new_services_are_created_at_once() {
    let db = db();
    let new = Service {
        id: None,
        name: "NIKKE".into(),
        template_key: None,
        kind: crate::services::ServiceKind::Both,
        apps: vec![],
        domains: vec!["nikke-en.com".into()],
        exceptions: vec![],
        hours: from_hour(18),
    };
    let Outcome::Applied { service: Some(s) } = edit(&db, new, WIN, day(3)).unwrap() else {
        panic!("should apply at once")
    };
    assert_eq!(s.name, "NIKKE");
}

#[test]
fn invalid_edits_are_rejected_before_scheduling() {
    let db = db();
    let steam = by_key(&db, "steam");
    let bad = Service {
        kind: crate::services::ServiceKind::Both,
        domains: vec!["not a domain".into()],
        ..steam.clone()
    };
    assert!(matches!(
        edit(&db, bad, WIN, day(3)),
        Err(ServiceError::InvalidDomain { .. })
    ));
    assert_eq!(pending(&db, steam.id.unwrap()).unwrap(), None);
}

#[test]
fn narrowing_the_kind_of_a_time_limited_service_waits() {
    let db = db();
    let discord = by_key(&db, "discord");
    let limited = Service {
        hours: from_hour(18),
        ..discord
    };
    let Outcome::Applied {
        service: Some(limited),
    } = edit(&db, limited, WIN, day(3)).unwrap()
    else {
        panic!("adding hours is stricter")
    };
    let app_only = Service {
        kind: crate::services::ServiceKind::App,
        ..limited.clone()
    };
    assert!(matches!(
        edit(&db, app_only, WIN, day(3)).unwrap(),
        Outcome::Scheduled { .. }
    ));
    assert_eq!(get(&db, limited.id.unwrap()).unwrap(), limited);
}
