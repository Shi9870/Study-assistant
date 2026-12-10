//! F10 weekly stats: per day, the time focused, rounds completed and ended
//! early, and the interceptions and unlocks. Weeks start on Monday. Everything
//! comes from the local database; nothing leaves the machine.

use chrono::{Datelike, Days, Local, NaiveDate};
use serde::Serialize;
use tauri::State;

use crate::block_log;
use crate::storage::{Db, Result};
use crate::timer::Millis;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DayStats {
    /// Local date, `YYYY-MM-DD`.
    pub date: String,
    /// Time focused, including the focused part of rounds ended early or cut
    /// short by sleep.
    pub focus_ms: Millis,
    pub completed: u32,
    pub ended_early: u32,
    /// Rounds logged before focus time was recorded: counted, time unknown.
    pub untimed: u32,
    pub interceptions: u32,
    pub unlocks: u32,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Week {
    /// The Monday, `YYYY-MM-DD`.
    pub start: String,
    /// Monday to Sunday, always seven.
    pub days: Vec<DayStats>,
}

/// The Monday of the week `weeks_ago` weeks before the one holding `today`.
pub fn week_start(today: NaiveDate, weeks_ago: u32) -> NaiveDate {
    let back = u64::from(today.weekday().num_days_from_monday()) + 7 * u64::from(weeks_ago);
    today - Days::new(back)
}

fn ymd(d: NaiveDate) -> String {
    d.format("%Y-%m-%d").to_string()
}

pub fn week(db: &Db, start: NaiveDate) -> Result<Week> {
    let dates: Vec<String> = (0..7).map(|i| ymd(start + Days::new(i))).collect();
    let (from, to) = (&dates[0], &dates[6]);
    let mut days: Vec<DayStats> = dates
        .iter()
        .map(|d| DayStats {
            date: d.clone(),
            ..DayStats::default()
        })
        .collect();
    let rounds = db.with(|c| {
        let mut stmt = c.prepare(
            "SELECT local_date,
                    COALESCE(SUM(focused_ms), 0),
                    SUM(kind = 'focusCompleted'),
                    SUM(kind = 'focusEndedEarly'),
                    SUM(kind <> 'breakSkipped' AND focused_ms IS NULL)
             FROM sessions WHERE local_date BETWEEN ?1 AND ?2
             GROUP BY local_date",
        )?;
        let rows = stmt.query_map([from, to], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, Millis>(1)?,
                r.get::<_, u32>(2)?,
                r.get::<_, u32>(3)?,
                r.get::<_, u32>(4)?,
            ))
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    })?;
    for (date, focus_ms, completed, ended_early, untimed) in rounds {
        if let Some(d) = days.iter_mut().find(|d| d.date == date) {
            d.focus_ms = focus_ms;
            d.completed = completed;
            d.ended_early = ended_early;
            d.untimed = untimed;
        }
    }
    for c in block_log::counts_between(db, from, to)? {
        if let Some(d) = days.iter_mut().find(|d| d.date == c.date) {
            d.interceptions = c.interceptions;
            d.unlocks = c.unlocks;
        }
    }
    Ok(Week {
        start: from.clone(),
        days,
    })
}

/// This week (`weeksAgo` 0) or an earlier one.
#[tauri::command]
pub fn stats_week(db: State<Db>, weeks_ago: u32) -> std::result::Result<Week, String> {
    let start = week_start(Local::now().date_naive(), weeks_ago);
    week(&db, start).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sessions;
    use crate::timer::{Event, Phase};
    use chrono::{NaiveDateTime, TimeZone};

    fn date(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    /// Local noon of a date, as a timestamp.
    fn noon(s: &str) -> Millis {
        let t = NaiveDateTime::parse_from_str(&format!("{s} 12:00"), "%Y-%m-%d %H:%M").unwrap();
        Local.from_local_datetime(&t).unwrap().timestamp_millis()
    }

    const MIN: Millis = 60_000;

    #[test]
    fn weeks_start_on_monday() {
        // 2026-12-10 is a Thursday.
        assert_eq!(week_start(date("2026-12-10"), 0), date("2026-12-07"));
        assert_eq!(week_start(date("2026-12-07"), 0), date("2026-12-07"));
        assert_eq!(week_start(date("2026-12-13"), 0), date("2026-12-07"));
        assert_eq!(week_start(date("2026-12-10"), 1), date("2026-11-30"));
    }

    #[test]
    fn a_week_adds_up_focus_time_including_rounds_ended_early() {
        let db = Db::open_in_memory().unwrap();
        let mon = noon("2026-12-07");
        let wed = noon("2026-12-09");
        sessions::record(
            &db,
            &[
                Event::PhaseCompleted {
                    phase: Phase::Focus,
                    at: mon,
                    length_ms: 50 * MIN,
                },
                Event::FocusEndedEarly {
                    at: mon + MIN,
                    remaining_ms: 30 * MIN,
                    focused_ms: 20 * MIN,
                },
                Event::BreakSkipped {
                    phase: Phase::ShortBreak,
                    at: mon + 2 * MIN,
                    remaining_ms: 5 * MIN,
                },
                Event::FocusInterrupted {
                    at: wed,
                    slept_ms: 60 * MIN,
                    focused_ms: 10 * MIN,
                },
                // The Sunday before: not this week.
                Event::PhaseCompleted {
                    phase: Phase::Focus,
                    at: noon("2026-12-06"),
                    length_ms: 50 * MIN,
                },
            ],
        )
        .unwrap();
        let w = week(&db, date("2026-12-07")).unwrap();
        assert_eq!(w.start, "2026-12-07");
        assert_eq!(w.days.len(), 7);
        assert_eq!(w.days[6].date, "2026-12-13");
        let m = &w.days[0];
        assert_eq!((m.focus_ms, m.completed, m.ended_early), (70 * MIN, 1, 1));
        assert_eq!(m.untimed, 0);
        assert_eq!(w.days[2].focus_ms, 10 * MIN);
        assert_eq!(
            w.days[1],
            DayStats {
                date: "2026-12-08".into(),
                ..DayStats::default()
            }
        );
        let total: Millis = w.days.iter().map(|d| d.focus_ms).sum();
        assert_eq!(total, 80 * MIN);
    }

    #[test]
    fn rounds_from_before_the_time_was_logged_count_without_time() {
        let db = Db::open_in_memory().unwrap();
        let tue = noon("2026-12-08");
        db.with(|c| {
            c.execute(
                "INSERT INTO sessions (at_ms, local_date, kind, amount_ms)
                 VALUES (?1, '2026-12-08', 'focusCompleted', 0)",
                [tue],
            )?;
            Ok(())
        })
        .unwrap();
        let d = &week(&db, date("2026-12-07")).unwrap().days[1];
        assert_eq!((d.completed, d.untimed, d.focus_ms), (1, 1, 0));
    }

    #[test]
    fn interceptions_and_unlocks_land_on_their_day() {
        let db = Db::open_in_memory().unwrap();
        let fri = noon("2026-12-11");
        let why = crate::open_hours::Verdict {
            focus: true,
            hours: false,
        };
        block_log::record_interception(&db, fri, None, "測試", &why, true).unwrap();
        let d = &week(&db, date("2026-12-07")).unwrap().days[4];
        assert_eq!((d.interceptions, d.unlocks), (1, 0));
    }
}
