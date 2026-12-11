use super::{AgentService, Result, failure::plain};
use crate::decision_model::{Gh, GhReader};
use anyhow::{Context, ensure};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::Arc};

const READ_AGAIN_AFTER_MS: i64 = 10 * 60 * 1000;
const ACTIONS_ITEMS: &str = r#"[.usageItems[] | select((.product | ascii_downcase) == "actions") | {repositoryName, unitType, quantity, netAmount}]"#;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RepositoryMinutes {
    pub repository: String,
    pub minutes: f64,
    pub cost: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActionsUsage {
    pub currency: String,
    pub repositories: Vec<RepositoryMinutes>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ActionsReading {
    pub usage: Option<ActionsUsage>,
    pub read_at_ms: Option<i64>,
    pub failure: Option<String>,
}

struct Kept {
    usage: Option<String>,
    read_at_ms: Option<i64>,
    failure: Option<String>,
    asked_at_ms: i64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Item {
    repository_name: Option<String>,
    unit_type: String,
    quantity: f64,
    net_amount: f64,
}

pub fn actions_by_repository(items: &[u8]) -> anyhow::Result<ActionsUsage> {
    let items: Vec<Item> =
        serde_json::from_slice(items).context("GitHub's usage report is not the expected list")?;
    let mut totals: BTreeMap<String, (f64, f64)> = BTreeMap::new();
    for item in items {
        ensure!(
            item.quantity.is_finite() && item.net_amount.is_finite(),
            "GitHub's usage report has a figure that is not a number"
        );
        let Some(repository) = item.repository_name.filter(|name| !name.is_empty()) else {
            continue;
        };
        let total = totals.entry(repository).or_default();
        if item.unit_type.eq_ignore_ascii_case("minutes") {
            total.0 += item.quantity;
        }
        total.1 += item.net_amount;
    }
    let mut repositories: Vec<RepositoryMinutes> = totals
        .into_iter()
        .map(|(repository, (minutes, cost))| RepositoryMinutes {
            repository,
            minutes,
            cost: (cost * 100.0).round() / 100.0,
        })
        .collect();
    repositories.sort_by(|a, b| b.minutes.total_cmp(&a.minutes));
    Ok(ActionsUsage {
        currency: "USD".into(),
        repositories,
    })
}

fn is_login(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 39
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

pub(super) fn default_gh() -> Arc<dyn GhReader> {
    Arc::new(Gh)
}

impl AgentService {
    async fn read_github(&self, month: &str) -> anyhow::Result<ActionsUsage> {
        let cwd = &self.sessions.state_dir;
        let gh = &self.config.gh;
        let login = gh
            .read(
                cwd,
                ["api", "user", "--jq", ".login"].map(String::from).to_vec(),
            )
            .await?;
        let login = String::from_utf8(login)?.trim().to_owned();
        ensure!(is_login(&login), "gh did not name a GitHub account");
        let (year, number) = month.split_once('-').context("a month is YYYY-MM")?;
        let path = format!(
            "/users/{login}/settings/billing/usage?year={year}&month={}",
            number.trim_start_matches('0')
        );
        let items = gh
            .read(
                cwd,
                ["api", &path, "--jq", ACTIONS_ITEMS]
                    .map(String::from)
                    .to_vec(),
            )
            .await?;
        actions_by_repository(&items)
    }

    pub async fn actions_usage(&self, month: &str, is_this_month: bool) -> Result<ActionsReading> {
        let key = month.to_owned();
        let kept: Option<Kept> = self
            .store
            .call(move |connection, _| {
                Ok(connection
                    .query_row(
                        "SELECT usage,read_at_ms,failure,asked_at_ms FROM actions_usage_v1 WHERE month=?1",
                        [&key],
                        |row| {
                            Ok(Kept {
                                usage: row.get(0)?,
                                read_at_ms: row.get(1)?,
                                failure: row.get(2)?,
                                asked_at_ms: row.get(3)?,
                            })
                        },
                    )
                    .optional()?)
            })
            .await?;
        let now = self.store.now_ms();
        let is_fresh = kept
            .as_ref()
            .is_some_and(|kept| now - kept.asked_at_ms < READ_AGAIN_AFTER_MS);
        if !is_this_month || is_fresh {
            let Some(kept) = kept else {
                return Ok(ActionsReading::default());
            };
            return Ok(ActionsReading {
                usage: kept
                    .usage
                    .map(|usage| serde_json::from_str(&usage))
                    .transpose()?,
                read_at_ms: kept.read_at_ms,
                failure: kept.failure,
            });
        }
        let (usage, read_at_ms, failure) = match self.read_github(month).await {
            Ok(usage) => (Some(serde_json::to_string(&usage)?), Some(now), None),
            Err(error) => (
                kept.as_ref().and_then(|kept| kept.usage.clone()),
                kept.as_ref().and_then(|kept| kept.read_at_ms),
                Some(format!(
                    "GitHub Actions usage could not be read: {}",
                    plain(&format!("{error:#}"))
                )),
            ),
        };
        let (key, stored) = (month.to_owned(), usage.clone());
        let kept_failure = failure.clone();
        self.store
            .call(move |connection, _| {
                connection.execute(
                    "INSERT INTO actions_usage_v1(month,usage,read_at_ms,failure,asked_at_ms) VALUES(?1,?2,?3,?4,?5)
                     ON CONFLICT(month) DO UPDATE SET usage=excluded.usage,read_at_ms=excluded.read_at_ms,failure=excluded.failure,asked_at_ms=excluded.asked_at_ms",
                    params![key, stored, read_at_ms, kept_failure, now],
                )?;
                Ok(())
            })
            .await?;
        Ok(ActionsReading {
            usage: usage
                .map(|usage| serde_json::from_str(&usage))
                .transpose()?,
            read_at_ms,
            failure,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn minutes_and_cost_are_added_up_by_repository_with_the_most_minutes_first() {
        let items = json!([
            {"repositoryName": "owner/small", "unitType": "Minutes", "quantity": 12, "netAmount": 0},
            {"repositoryName": "owner/big", "unitType": "Minutes", "quantity": 300, "netAmount": 1.2},
            {"repositoryName": "owner/big", "unitType": "minutes", "quantity": 150.5, "netAmount": 0.6},
            {"repositoryName": "owner/big", "unitType": "GigabyteHours", "quantity": 3, "netAmount": 0.1},
            {"unitType": "Minutes", "quantity": 99, "netAmount": 9}
        ]);

        let usage = actions_by_repository(items.to_string().as_bytes()).unwrap();

        assert_eq!(
            usage,
            ActionsUsage {
                currency: "USD".into(),
                repositories: vec![
                    RepositoryMinutes {
                        repository: "owner/big".into(),
                        minutes: 450.5,
                        cost: 1.9
                    },
                    RepositoryMinutes {
                        repository: "owner/small".into(),
                        minutes: 12.0,
                        cost: 0.0
                    },
                ]
            }
        );
    }

    #[test]
    fn a_report_that_is_not_the_expected_list_is_refused() {
        for items in ["{}", "[{\"unitType\": \"Minutes\"}]", "not json"] {
            assert!(actions_by_repository(items.as_bytes()).is_err(), "{items}");
        }
    }

    #[test]
    fn only_a_plain_account_name_is_put_in_the_address() {
        for (login, is_plain) in [
            ("octo-cat", true),
            ("", false),
            ("../orgs/x", false),
            ("a?b", false),
            ("a".repeat(40).as_str(), false),
        ] {
            assert_eq!(is_login(login), is_plain, "{login}");
        }
    }
}
