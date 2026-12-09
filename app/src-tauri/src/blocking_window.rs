//! The "封鎖設定" window, where the service library is edited. It is a
//! separate window because the timer window is too small for it.

use serde::Serialize;
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};

use crate::domains::{self, PreviewLine, Rule};
use crate::services::ServiceError;

const LABEL: &str = "blocking";

/// Opens the window, or brings it to the front if it is already open.
/// Async: creating a window from a sync command can deadlock on Windows.
#[tauri::command]
pub async fn open_blocking_window(app: AppHandle) -> Result<(), String> {
    if let Some(w) = app.get_webview_window(LABEL) {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
        return Ok(());
    }
    WebviewWindowBuilder::new(&app, LABEL, WebviewUrl::App("blocking.html".into()))
        .title("封鎖設定")
        .inner_size(760.0, 620.0)
        .min_inner_size(560.0, 460.0)
        .center()
        .build()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Example hosts for one blocked domain of the service being edited.
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewGroup {
    pub domain: String,
    pub lines: Vec<PreviewLine>,
}

fn normalize_all(list: &[String]) -> Result<Vec<String>, ServiceError> {
    list.iter()
        .filter(|s| !s.trim().is_empty())
        .map(|raw| {
            domains::normalize(raw).map_err(|reason| ServiceError::InvalidDomain {
                value: raw.clone(),
                reason,
            })
        })
        .collect()
}

/// What the domain and exception lists, as typed, would block.
pub fn preview(
    domains: &[String],
    exceptions: &[String],
) -> Result<Vec<PreviewGroup>, ServiceError> {
    let blocks = normalize_all(domains)?;
    let allows = normalize_all(exceptions)?;
    let rules: Vec<Rule> = blocks
        .iter()
        .map(|d| Rule::block(d))
        .chain(allows.iter().map(|d| Rule::allow(d)))
        .collect();
    if let Some(domain) = domains::conflicts(&rules).into_iter().next() {
        return Err(ServiceError::BlockedAndAllowed { domain });
    }
    let mut seen = Vec::new();
    Ok(blocks
        .into_iter()
        .filter(|d| {
            let new = !seen.contains(d);
            seen.push(d.clone());
            new
        })
        .map(|d| PreviewGroup {
            lines: domains::preview(&d, &rules),
            domain: d,
        })
        .collect())
}

#[tauri::command]
pub fn service_preview(
    domains: Vec<String>,
    exceptions: Vec<String>,
) -> Result<Vec<PreviewGroup>, ServiceError> {
    preview(&domains, &exceptions)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn preview_lists_each_blocked_domain_with_its_exceptions() {
        let groups = preview(
            &s(&["https://www.youtube.com/", "youtube.com", "youtu.be"]),
            &s(&["music.youtube.com"]),
        )
        .unwrap();
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].domain, "youtube.com");
        let music = groups[0]
            .lines
            .iter()
            .find(|l| l.host == "music.youtube.com")
            .unwrap();
        assert!(!music.blocked);
        assert!(
            groups[0]
                .lines
                .iter()
                .any(|l| l.host == "www.youtube.com" && l.blocked)
        );
    }

    #[test]
    fn preview_reports_invalid_input_and_conflicts() {
        assert!(matches!(
            preview(&s(&["*.example.com"]), &[]),
            Err(ServiceError::InvalidDomain { .. })
        ));
        assert_eq!(
            preview(&s(&["a.com"]), &s(&["www.a.com"])),
            Err(ServiceError::BlockedAndAllowed {
                domain: "a.com".into()
            })
        );
    }
}
