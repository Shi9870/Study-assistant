//! A small iCalendar (RFC 5545) reader for importing calendars.
//!
//! It reads only VEVENTs and keeps only what the app shows: a stable id,
//! the first line of the title, the location and the start and end. Other
//! fields (descriptions, URLs, attendees) are dropped on purpose: they often
//! hold names and links the app has no use for.
//!
//! Not supported yet, and reported back instead of being guessed:
//! recurring events (RRULE, RDATE, RECURRENCE-ID) and times in a named
//! zone (TZID). Pure: no clock, no time zone of the machine.

use chrono::{Duration, NaiveDate, NaiveDateTime};

/// Files larger than this are refused.
pub const MAX_BYTES: usize = 5 * 1024 * 1024;
/// Titles and locations are cut to this many characters.
pub const MAX_TEXT: usize = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum When {
    /// An exact instant ("Z" suffix), in ms since the Unix epoch.
    Utc(i64),
    /// A wall-clock time with no zone: the user's own local time.
    Floating(NaiveDateTime),
    /// An all-day date.
    Date(NaiveDate),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    pub uid: String,
    pub title: String,
    pub location: String,
    pub start: When,
    /// Exclusive end, never before `start`; for all-day events at least
    /// one day after it.
    pub end: When,
}

/// How many events were left out, and why.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Skipped {
    pub recurring: usize,
    pub time_zone: usize,
    pub cancelled: usize,
    pub invalid: usize,
}

impl Skipped {
    pub fn total(&self) -> usize {
        self.recurring + self.time_zone + self.cancelled + self.invalid
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Parsed {
    /// The calendar's own name (`X-WR-CALNAME`), if it has one.
    pub name: Option<String>,
    pub events: Vec<Event>,
    pub skipped: Skipped,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IcsError {
    TooLarge,
    NotCalendar,
}

pub fn parse(text: &str) -> Result<Parsed, IcsError> {
    if text.len() > MAX_BYTES {
        return Err(IcsError::TooLarge);
    }
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let lines = unfold(text);
    if !lines
        .iter()
        .any(|l| l.trim_end().eq_ignore_ascii_case("BEGIN:VCALENDAR"))
    {
        return Err(IcsError::NotCalendar);
    }

    let mut out = Parsed::default();
    // Components are nested (VCALENDAR > VEVENT > VALARM); only properties
    // directly inside a VEVENT count.
    let mut stack: Vec<String> = Vec::new();
    let mut raw = RawEvent::default();
    for line in &lines {
        let Some(prop) = Prop::parse(line) else {
            continue;
        };
        match prop.name.as_str() {
            "BEGIN" => {
                let kind = prop.value.trim().to_ascii_uppercase();
                if kind == "VEVENT" {
                    raw = RawEvent::default();
                }
                stack.push(kind);
            }
            "END" => {
                let kind = prop.value.trim().to_ascii_uppercase();
                if stack.last() == Some(&kind) {
                    stack.pop();
                    if kind == "VEVENT" {
                        match std::mem::take(&mut raw).finish() {
                            Ok(event) => out.events.push(event),
                            Err(Skip::Recurring) => out.skipped.recurring += 1,
                            Err(Skip::TimeZone) => out.skipped.time_zone += 1,
                            Err(Skip::Cancelled) => out.skipped.cancelled += 1,
                            Err(Skip::Invalid) => out.skipped.invalid += 1,
                        }
                    }
                }
            }
            _ if stack.last().map(String::as_str) == Some("VEVENT") => raw.take(prop),
            "X-WR-CALNAME" if stack.last().map(String::as_str) == Some("VCALENDAR") => {
                let name = first_line(&unescape(&prop.value));
                out.name = (!name.is_empty()).then_some(name);
            }
            _ => {}
        }
    }
    Ok(out)
}

/// Joins folded lines: a line starting with a space or tab continues the
/// previous one, without that first character.
fn unfold(text: &str) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for line in text.split('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line);
        match line.chars().next() {
            Some(' ' | '\t') if !lines.is_empty() => {
                lines.last_mut().unwrap().push_str(&line[1..]);
            }
            _ => lines.push(line.to_string()),
        }
    }
    lines
}

struct Prop {
    name: String,
    /// Parameter names upper-cased, values as written (quotes removed).
    params: Vec<(String, String)>,
    value: String,
}

impl Prop {
    fn parse(line: &str) -> Option<Prop> {
        // The value starts at the first ':' outside double quotes.
        let mut in_quotes = false;
        let mut colon = None;
        for (i, c) in line.char_indices() {
            match c {
                '"' => in_quotes = !in_quotes,
                ':' if !in_quotes => {
                    colon = Some(i);
                    break;
                }
                _ => {}
            }
        }
        let colon = colon?;
        let (head, value) = (&line[..colon], &line[colon + 1..]);
        let mut parts = head.split(';');
        let name = parts.next()?.trim().to_ascii_uppercase();
        if name.is_empty() {
            return None;
        }
        let params = parts
            .filter_map(|p| {
                let (k, v) = p.split_once('=')?;
                Some((
                    k.trim().to_ascii_uppercase(),
                    v.trim().trim_matches('"').to_string(),
                ))
            })
            .collect();
        Some(Prop {
            name,
            params,
            value: value.to_string(),
        })
    }

    fn param(&self, name: &str) -> Option<&str> {
        self.params
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }
}

#[derive(Default)]
struct RawEvent {
    uid: Option<String>,
    summary: Option<String>,
    location: Option<String>,
    start: Option<Prop>,
    end: Option<Prop>,
    duration: Option<String>,
    recurring: bool,
    cancelled: bool,
}

enum Skip {
    Recurring,
    TimeZone,
    Cancelled,
    Invalid,
}

impl RawEvent {
    fn take(&mut self, prop: Prop) {
        match prop.name.as_str() {
            "UID" => self.uid = Some(prop.value.trim().to_string()),
            "SUMMARY" => self.summary = Some(prop.value),
            "LOCATION" => self.location = Some(prop.value),
            "DTSTART" => self.start = Some(prop),
            "DTEND" => self.end = Some(prop),
            "DURATION" => self.duration = Some(prop.value.trim().to_string()),
            "RRULE" | "RDATE" | "RECURRENCE-ID" => self.recurring = true,
            "STATUS" => self.cancelled = prop.value.trim().eq_ignore_ascii_case("CANCELLED"),
            _ => {}
        }
    }

    fn finish(self) -> Result<Event, Skip> {
        if self.recurring {
            return Err(Skip::Recurring);
        }
        if self.cancelled {
            return Err(Skip::Cancelled);
        }
        let start_prop = self.start.ok_or(Skip::Invalid)?;
        let start = when(&start_prop)?;
        let end = match &self.end {
            Some(p) => Some(when(p)?),
            None => match &self.duration {
                Some(d) => Some(add(start, parse_duration(d).ok_or(Skip::Invalid)?)?),
                None => None,
            },
        };
        let end = match (start, end) {
            // A date without an end lasts that day. Some exporters write the
            // end equal to the start for a one-day event; read it the same way.
            (When::Date(s), None) => When::Date(s + Duration::days(1)),
            (When::Date(s), Some(When::Date(e))) if e <= s => When::Date(s + Duration::days(1)),
            (When::Date(_), Some(e @ When::Date(_))) => e,
            (When::Date(_), Some(_)) => return Err(Skip::Invalid),
            (s, None) => s,
            (When::Utc(s), Some(When::Utc(e))) if e >= s => When::Utc(e),
            (When::Floating(s), Some(When::Floating(e))) if e >= s => When::Floating(e),
            _ => return Err(Skip::Invalid),
        };
        let title = first_line(&unescape(self.summary.as_deref().unwrap_or("")));
        let location = first_line(&unescape(self.location.as_deref().unwrap_or("")));
        // The id must stay the same across imports so that a re-import
        // updates the event; without one, derive it from what is shown.
        let uid = match self.uid {
            Some(u) if !u.is_empty() => u,
            _ => format!("no-uid:{start:?}:{title}"),
        };
        Ok(Event {
            uid,
            title,
            location,
            start,
            end,
        })
    }
}

fn when(prop: &Prop) -> Result<When, Skip> {
    if prop.param("TZID").is_some() {
        return Err(Skip::TimeZone);
    }
    let v = prop.value.trim();
    if prop
        .param("VALUE")
        .is_some_and(|t| t.eq_ignore_ascii_case("DATE"))
        || v.len() == 8
    {
        return NaiveDate::parse_from_str(v, "%Y%m%d")
            .map(When::Date)
            .map_err(|_| Skip::Invalid);
    }
    let (local, utc) = match v.strip_suffix('Z').or_else(|| v.strip_suffix('z')) {
        Some(rest) => (rest, true),
        None => (v, false),
    };
    let dt = NaiveDateTime::parse_from_str(local, "%Y%m%dT%H%M%S").map_err(|_| Skip::Invalid)?;
    Ok(if utc {
        When::Utc(dt.and_utc().timestamp_millis())
    } else {
        When::Floating(dt)
    })
}

fn add(start: When, d: Duration) -> Result<When, Skip> {
    match start {
        When::Utc(ms) => Ok(When::Utc(ms + d.num_milliseconds())),
        When::Floating(dt) => dt
            .checked_add_signed(d)
            .map(When::Floating)
            .ok_or(Skip::Invalid),
        When::Date(day) => day
            .checked_add_signed(d)
            .map(When::Date)
            .ok_or(Skip::Invalid),
    }
}

/// `P1W`, `P2D`, `PT1H30M`, `P1DT2H`, `PT45S`; no sign, no months or years
/// (RFC 5545 allows neither).
fn parse_duration(s: &str) -> Option<Duration> {
    let rest = s.strip_prefix('P')?;
    let mut total = Duration::zero();
    let mut in_time = false;
    let mut num = String::new();
    let mut any = false;
    for c in rest.chars() {
        match c {
            'T' if !in_time && num.is_empty() => in_time = true,
            '0'..='9' => num.push(c),
            _ => {
                let n: i64 = num.parse().ok()?;
                num.clear();
                total += match (c, in_time) {
                    ('W', false) => Duration::weeks(n),
                    ('D', false) => Duration::days(n),
                    ('H', true) => Duration::hours(n),
                    ('M', true) => Duration::minutes(n),
                    ('S', true) => Duration::seconds(n),
                    _ => return None,
                };
                any = true;
            }
        }
    }
    (any && num.is_empty()).then_some(total)
}

/// TEXT escapes: `\\`, `\;`, `\,`, `\n` / `\N`.
fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n' | 'N') => out.push('\n'),
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}

/// Some exporters put a note under the title ("Holiday\nView this schedule:
/// https://..."): keep the first line only, trimmed and cut to `MAX_TEXT`.
fn first_line(s: &str) -> String {
    s.lines()
        .next()
        .unwrap_or("")
        .trim()
        .chars()
        .filter(|&c| !crate::calendar_store::is_stripped(c))
        .take(MAX_TEXT)
        .collect()
}

#[cfg(test)]
#[path = "ics_tests.rs"]
mod tests;
