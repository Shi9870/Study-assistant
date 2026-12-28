//! Sorting calendar events into a fixed set of categories.
//!
//! The categories are fixed on purpose (no user-defined ones): the planner
//! and the reminders depend on what each one means. Users sort imported
//! events with keyword rules: case-insensitive "title contains", first match
//! wins. Events they add themselves carry their category directly.

use rusqlite::params;
use serde::{Deserialize, Serialize};
use tauri::State;

use crate::calendar_store::is_stripped;
use crate::storage::{Db, StorageError};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Category {
    /// Takes up time: classes, meetings, outings.
    Busy,
    /// Takes up time and matters: shown prominently.
    Exam,
    /// A moment to remember, not time taken.
    Deadline,
    /// A day off.
    Holiday,
    /// Anything else; does not take up time.
    Other,
    /// Not shown.
    Hidden,
}

impl Category {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Busy => "busy",
            Self::Exam => "exam",
            Self::Deadline => "deadline",
            Self::Holiday => "holiday",
            Self::Other => "other",
            Self::Hidden => "hidden",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "busy" => Self::Busy,
            "exam" => Self::Exam,
            "deadline" => Self::Deadline,
            "holiday" => Self::Holiday,
            "other" => Self::Other,
            "hidden" => Self::Hidden,
            _ => return None,
        })
    }

    /// Whether the time of an event in this category is taken.
    pub fn takes_time(self) -> bool {
        matches!(self, Self::Busy | Self::Exam)
    }

    /// The category of an event no rule matches.
    pub fn default_for(all_day: bool) -> Self {
        if all_day { Self::Other } else { Self::Busy }
    }
}

pub const MAX_RULES: usize = 100;
pub const MAX_KEYWORD: usize = 50;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rule {
    pub keyword: String,
    pub category: Category,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum RuleError {
    TooMany { max: usize },
    EmptyKeyword { index: usize },
    KeywordTooLong { index: usize, max: usize },
    Storage { message: String },
}

impl From<StorageError> for RuleError {
    fn from(e: StorageError) -> Self {
        Self::Storage {
            message: e.to_string(),
        }
    }
}

/// Trims keywords and drops control characters; refuses empty or long ones.
pub fn validate(rules: Vec<Rule>) -> Result<Vec<Rule>, RuleError> {
    if rules.len() > MAX_RULES {
        return Err(RuleError::TooMany { max: MAX_RULES });
    }
    rules
        .into_iter()
        .enumerate()
        .map(|(index, r)| {
            let keyword: String = r.keyword.chars().filter(|&c| !is_stripped(c)).collect();
            let keyword = keyword.trim().to_string();
            if keyword.is_empty() {
                return Err(RuleError::EmptyKeyword { index });
            }
            if keyword.chars().count() > MAX_KEYWORD {
                return Err(RuleError::KeywordTooLong {
                    index,
                    max: MAX_KEYWORD,
                });
            }
            Ok(Rule {
                keyword,
                category: r.category,
            })
        })
        .collect()
}

/// The index of the first rule whose keyword the title contains, ignoring case.
pub fn matching_rule(title: &str, rules: &[Rule]) -> Option<usize> {
    let title = title.to_lowercase();
    rules
        .iter()
        .position(|r| !r.keyword.is_empty() && title.contains(&r.keyword.to_lowercase()))
}

pub fn classify(title: &str, all_day: bool, rules: &[Rule]) -> Category {
    matching_rule(title, rules)
        .map(|i| rules[i].category)
        .unwrap_or_else(|| Category::default_for(all_day))
}

pub fn load(db: &Db) -> Result<Vec<Rule>, StorageError> {
    db.with(|c| {
        let mut stmt =
            c.prepare("SELECT keyword, category FROM calendar_rules ORDER BY position")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        let mut rules = Vec::new();
        for row in rows {
            let (keyword, category) = row?;
            // A category this version does not know is skipped, not guessed.
            if let Some(category) = Category::parse(&category) {
                rules.push(Rule { keyword, category });
            }
        }
        Ok(rules)
    })
}

/// Replaces all rules, in order.
pub fn save(db: &Db, rules: &[Rule]) -> Result<(), StorageError> {
    db.with(|c| {
        let tx = c.transaction()?;
        tx.execute("DELETE FROM calendar_rules", [])?;
        for (i, r) in rules.iter().enumerate() {
            tx.execute(
                "INSERT INTO calendar_rules (position, keyword, category) VALUES (?1, ?2, ?3)",
                params![i as i64, r.keyword, r.category.as_str()],
            )?;
        }
        tx.commit()?;
        Ok(())
    })
}

/// One distinct title of the imported events, and where rules put it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TitleGroup {
    pub title: String,
    pub all_day: bool,
    pub count: u32,
    pub category: Category,
    /// The rule that decided it; `None` when the default applied.
    pub rule: Option<usize>,
}

/// Every distinct title of the imported events (not the user's own ones),
/// most frequent first, sorted with `rules`.
pub fn preview(db: &Db, rules: &[Rule]) -> Result<Vec<TitleGroup>, StorageError> {
    let groups: Vec<(String, bool, u32)> = db.with(|c| {
        let mut stmt = c.prepare(
            "SELECT e.title, e.start_date IS NOT NULL, COUNT(*)
             FROM calendar_events e JOIN calendars k ON k.id = e.calendar_id
             WHERE k.manual = 0
             GROUP BY e.title, e.start_date IS NOT NULL
             ORDER BY COUNT(*) DESC, e.title",
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    })?;
    Ok(groups
        .into_iter()
        .map(|(title, all_day, count)| {
            let rule = matching_rule(&title, rules);
            TitleGroup {
                category: rule
                    .map(|i| rules[i].category)
                    .unwrap_or_else(|| Category::default_for(all_day)),
                rule,
                title,
                all_day,
                count,
            }
        })
        .collect())
}

#[tauri::command]
pub fn calendar_rules_get(db: State<Db>) -> Result<Vec<Rule>, RuleError> {
    Ok(load(&db)?)
}

#[tauri::command]
pub fn calendar_rules_set(db: State<Db>, rules: Vec<Rule>) -> Result<Vec<Rule>, RuleError> {
    let rules = validate(rules)?;
    save(&db, &rules)?;
    crate::holiday_eligibility::sync_now(&db);
    Ok(rules)
}

/// How `rules` (not yet saved, perhaps still being typed) would sort the
/// imported titles. Empty keywords match nothing instead of being refused,
/// and rule indexes stay those of the list given.
#[tauri::command]
pub fn calendar_rules_preview(
    db: State<Db>,
    rules: Vec<Rule>,
) -> Result<Vec<TitleGroup>, RuleError> {
    if rules.len() > MAX_RULES {
        return Err(RuleError::TooMany { max: MAX_RULES });
    }
    let rules: Vec<Rule> = rules
        .into_iter()
        .map(|r| Rule {
            keyword: r
                .keyword
                .chars()
                .filter(|&c| !is_stripped(c))
                .take(MAX_KEYWORD)
                .collect::<String>()
                .trim()
                .to_string(),
            category: r.category,
        })
        .collect();
    Ok(preview(&db, &rules)?)
}

#[cfg(test)]
#[path = "calendar_rules_tests.rs"]
mod tests;
