use super::{APP_ID, Kind, Part, PendingUpdate, UpdateState, UpdatesReport, is_newer};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex, PoisonError};

pub const MAX_REASON_BYTES: usize = 1024;
const MAX_VERSION_BYTES: usize = 64;
const APP_NAME: &str = "Goblins";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppOutcome {
    Switched,
    Returned,
    Refused,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AppReport {
    pub version: String,
    pub previous_version: String,
    pub outcome: AppOutcome,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AppReportRefused {
    #[error("{0}")]
    Invalid(String),
    #[error("{0}")]
    OtherEngine(String),
}

fn plain_version(field: &str, version: &str) -> Result<(), AppReportRefused> {
    let is_plain = !version.is_empty()
        && version.len() <= MAX_VERSION_BYTES
        && version
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'.' || byte == b'-')
        && !version.ends_with(['.', '-'])
        && version
            .split('-')
            .next()
            .is_some_and(|core| core.split('.').count() == 3)
        && is_newer(version, version).is_some();
    if is_plain {
        Ok(())
    } else {
        Err(AppReportRefused::Invalid(format!(
            "{field} is not a release version such as 2.0.0 or 2.0.0-1"
        )))
    }
}

fn plain_reason(reason: &str) -> Result<(), AppReportRefused> {
    let refusal = if reason.trim().is_empty() {
        Some("the reason is empty".to_owned())
    } else if reason.len() > MAX_REASON_BYTES {
        Some(format!(
            "the reason is longer than {MAX_REASON_BYTES} bytes"
        ))
    } else if reason.chars().any(char::is_control) {
        Some("the reason is not one line of text".to_owned())
    } else {
        None
    };
    refusal.map_or(Ok(()), |refusal| Err(AppReportRefused::Invalid(refusal)))
}

impl AppReport {
    pub fn check(&self, engine_version: &str) -> Result<(), AppReportRefused> {
        plain_version("version", &self.version)?;
        plain_version("previous_version", &self.previous_version)?;
        if is_newer(&self.version, &self.previous_version) != Some(true) {
            return Err(AppReportRefused::Invalid(format!(
                "version {} is not higher than previous_version {}",
                self.version, self.previous_version
            )));
        }
        match (self.outcome, &self.reason) {
            (AppOutcome::Switched, Some(_)) => {
                return Err(AppReportRefused::Invalid(
                    "a switched update carries no reason".into(),
                ));
            }
            (AppOutcome::Returned | AppOutcome::Refused, None) => {
                return Err(AppReportRefused::Invalid(
                    "a returned or refused update says why in reason".into(),
                ));
            }
            (_, Some(reason)) => plain_reason(reason)?,
            (AppOutcome::Switched, None) => {}
        }
        let running = self.running();
        if running != engine_version {
            return Err(AppReportRefused::OtherEngine(format!(
                "this engine is version {engine_version}, and the report says {running} runs after the update"
            )));
        }
        Ok(())
    }

    fn running(&self) -> &str {
        match self.outcome {
            AppOutcome::Switched => &self.version,
            AppOutcome::Returned | AppOutcome::Refused => &self.previous_version,
        }
    }

    fn says(&self) -> String {
        let (from, to) = (&self.previous_version, &self.version);
        match (self.outcome, &self.reason) {
            (AppOutcome::Switched, _) => {
                format!("the last app update, from {from} to {to}, switched to the new version")
            }
            (AppOutcome::Returned, reason) => format!(
                "the update to {to} returned to {from}: {}",
                reason.as_deref().unwrap_or_default()
            ),
            (AppOutcome::Refused, reason) => format!(
                "the update to {to} was refused: {}",
                reason.as_deref().unwrap_or_default()
            ),
        }
    }
}

#[derive(Clone, Default)]
pub struct LastAppUpdate(Arc<Mutex<Option<AppReport>>>);

impl LastAppUpdate {
    pub fn record(&self, report: AppReport) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(report);
    }

    pub fn last(&self) -> Option<AppReport> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub fn note(&self, report: &mut UpdatesReport) {
        let Some(last) = self.last() else {
            return;
        };
        if last.running() != report.app_version {
            return;
        }
        let is_app = |kind: Kind, id: &str| kind == Kind::App && id == APP_ID;
        if last.outcome == AppOutcome::Switched {
            if let Some(row) = report
                .unchecked
                .iter_mut()
                .find(|row| is_app(row.kind, &row.id))
            {
                row.reason = format!("{}; {}", row.reason, last.says());
            }
            return;
        }
        report.unchecked.retain(|row| !is_app(row.kind, &row.id));
        report.updates.retain(|row| !is_app(row.kind, &row.id));
        report.updates.push(PendingUpdate {
            kind: Kind::App,
            id: APP_ID.to_owned(),
            part: Part::Release,
            name: APP_NAME.to_owned(),
            installed_version: last.previous_version.clone(),
            available_version: last.version.clone(),
            summary: String::new(),
            state: UpdateState::Failed,
            reason: Some(last.says()),
            is_restart_required: true,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::updates::{Sources, TerminalService, check};
    use serde_json::json;

    fn report(value: serde_json::Value) -> AppReport {
        serde_json::from_value(value).expect("a well formed report")
    }

    fn switched() -> AppReport {
        report(json!({"version": "2.1.0", "previous_version": "2.0.0", "outcome": "switched"}))
    }

    fn returned() -> AppReport {
        report(json!({
            "version": "2.1.0", "previous_version": "2.0.0", "outcome": "returned",
            "reason": "the new engine did not start: it exited before it answered"
        }))
    }

    fn checked(app_version: &str) -> UpdatesReport {
        check(Sources {
            app_version,
            agents: &[],
            programs: &[],
            registry_source: "live",
            terminal_service: TerminalService::Pinned,
            checked_at_ms: 42,
        })
    }

    fn invalid(value: serde_json::Value) -> String {
        match report(value).check("2.0.0") {
            Err(AppReportRefused::Invalid(reason)) => reason,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_report_names_only_the_fields_the_shell_keeps() {
        let extra = serde_json::from_value::<AppReport>(json!({
            "version": "2.1.0", "previous_version": "2.0.0", "outcome": "switched",
            "installed_by": "someone"
        }));
        let unknown_outcome = serde_json::from_value::<AppReport>(json!({
            "version": "2.1.0", "previous_version": "2.0.0", "outcome": "skipped"
        }));

        assert!(extra.is_err());
        assert!(unknown_outcome.is_err());
        assert_eq!(switched().check("2.1.0"), Ok(()));
        assert_eq!(returned().check("2.0.0"), Ok(()));
    }

    #[test]
    fn versions_reasons_and_their_pairing_with_the_outcome_are_checked() {
        let cases = [
            (
                json!({"version": "2.1.0 ", "previous_version": "2.0.0", "outcome": "refused", "reason": "x"}),
                "version is not",
            ),
            (
                json!({"version": "2.1.0", "previous_version": "two", "outcome": "refused", "reason": "x"}),
                "previous_version is not",
            ),
            (
                json!({"version": "2.0.0", "previous_version": "2.0.0", "outcome": "refused", "reason": "x"}),
                "not higher",
            ),
            (
                json!({"version": "2.1.0", "previous_version": "2.0.0", "outcome": "switched", "reason": "x"}),
                "carries no reason",
            ),
            (
                json!({"version": "2.1.0", "previous_version": "2.0.0", "outcome": "returned"}),
                "says why",
            ),
            (
                json!({"version": "2.1.0", "previous_version": "2.0.0", "outcome": "refused", "reason": " "}),
                "empty",
            ),
            (
                json!({"version": "2.1.0", "previous_version": "2.0.0", "outcome": "refused", "reason": "a\nb"}),
                "one line",
            ),
            (
                json!({"version": "2.1.0", "previous_version": "2.0.0", "outcome": "refused",
                       "reason": "x".repeat(MAX_REASON_BYTES + 1)}),
                "longer than",
            ),
        ];

        for (value, expected) in cases {
            let reason = invalid(value.clone());

            assert!(reason.contains(expected), "{value}: {reason}");
        }
    }

    #[test]
    fn a_report_about_another_engine_version_is_refused() {
        assert!(matches!(
            switched().check("2.0.0"),
            Err(AppReportRefused::OtherEngine(_))
        ));
        assert!(matches!(
            returned().check("2.1.0"),
            Err(AppReportRefused::OtherEngine(_))
        ));
    }

    #[test]
    fn a_return_or_refusal_replaces_the_app_part_with_a_failed_row_and_its_reason() {
        let last = LastAppUpdate::default();
        last.record(returned());
        let mut report = checked("2.0.0");

        last.note(&mut report);

        assert!(report.unchecked.iter().all(|part| part.kind != Kind::App));
        let row = report
            .updates
            .iter()
            .find(|row| row.kind == Kind::App)
            .unwrap();
        assert_eq!(row.state, UpdateState::Failed);
        assert_eq!(
            (
                row.installed_version.as_str(),
                row.available_version.as_str()
            ),
            ("2.0.0", "2.1.0")
        );
        assert!(
            row.reason
                .as_deref()
                .is_some_and(|reason| reason.contains("returned to 2.0.0")
                    && reason.contains("exited before it answered")),
            "{row:?}"
        );
    }

    #[test]
    fn a_switch_is_said_on_the_app_part_and_adds_no_row() {
        let last = LastAppUpdate::default();
        last.record(switched());
        let mut report = checked("2.1.0");

        last.note(&mut report);

        assert!(report.updates.is_empty());
        let app = report
            .unchecked
            .iter()
            .find(|part| part.kind == Kind::App)
            .unwrap();
        assert!(app.reason.contains("from 2.0.0 to 2.1.0"), "{app:?}");
    }

    #[test]
    fn no_report_or_one_about_another_running_version_leaves_the_report_as_checked() {
        let last = LastAppUpdate::default();
        let untouched = checked("2.2.0");
        let mut report = untouched.clone();

        last.note(&mut report);
        last.record(returned());
        last.note(&mut report);

        assert_eq!(report, untouched);
    }
}
