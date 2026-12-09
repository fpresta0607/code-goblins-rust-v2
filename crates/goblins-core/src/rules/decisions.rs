use crate::{
    projects::validate_id,
    state::{StateError, StateStore, migrate},
};
use anyhow::{Result, ensure};
use rusqlite::params;
use serde::Serialize;
use std::collections::BTreeSet;

const MIGRATIONS: [&str; 1] = [
    "CREATE TABLE rule_changes_v1(
        seq INTEGER PRIMARY KEY AUTOINCREMENT,
        project_id TEXT NOT NULL,
        sha256 TEXT NOT NULL CHECK(length(sha256)=64),
        recorded_at_ms INTEGER NOT NULL,
        UNIQUE(project_id,sha256));
     CREATE TRIGGER rule_changes_no_update BEFORE UPDATE ON rule_changes_v1 BEGIN SELECT RAISE(ABORT,'owner rule decisions are append-only'); END;
     CREATE TRIGGER rule_changes_no_delete BEFORE DELETE ON rule_changes_v1 BEGIN SELECT RAISE(ABORT,'owner rule decisions are append-only'); END;",
];

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RuleDecision {
    pub project_id: String,
    pub sha256: String,
    pub recorded_at_ms: i64,
}

pub struct RuleDecisions(StateStore);

impl RuleDecisions {
    pub async fn open(store: StateStore) -> Result<Self> {
        store
            .call(|db, _| {
                let tx = db.transaction()?;
                migrate(&tx, "rule_changes_schema", &MIGRATIONS)?;
                tx.commit()?;
                Ok(())
            })
            .await?;
        Ok(Self(store))
    }

    pub async fn record(&self, project_id: &str, sha256: &str) -> Result<RuleDecision> {
        validate_id(project_id)?;
        ensure!(
            sha256.len() == 64
                && sha256
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)),
            "a rule decision names the sha256 of the exact content as 64 lowercase hex digits"
        );
        let (project_id, sha256) = (project_id.to_owned(), sha256.to_owned());
        Ok(self
            .0
            .call(move |db, clock| {
                let tx = db.transaction()?;
                tx.execute(
                    "INSERT INTO rule_changes_v1(project_id,sha256,recorded_at_ms) VALUES(?1,?2,?3) ON CONFLICT(project_id,sha256) DO NOTHING",
                    params![project_id, sha256, clock.now_ms()],
                )?;
                let recorded_at_ms = tx.query_row(
                    "SELECT recorded_at_ms FROM rule_changes_v1 WHERE project_id=?1 AND sha256=?2",
                    params![project_id, sha256],
                    |row| row.get(0),
                )?;
                tx.commit()?;
                Ok(RuleDecision {
                    project_id,
                    sha256,
                    recorded_at_ms,
                })
            })
            .await?)
    }

    pub async fn approved(&self, project_id: &str) -> Result<BTreeSet<String>> {
        let project_id = project_id.to_owned();
        Ok(self
            .0
            .call(move |db, _| {
                let mut query =
                    db.prepare("SELECT sha256 FROM rule_changes_v1 WHERE project_id=?1")?;
                query
                    .query_map([project_id], |row| row.get(0))?
                    .collect::<rusqlite::Result<_>>()
                    .map_err(StateError::from)
            })
            .await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn an_owner_decision_is_recorded_once_per_project_and_never_changed() {
        let directory = tempfile::tempdir().unwrap();
        let store = StateStore::open(directory.path().join("state.sqlite3")).unwrap();
        let decisions = RuleDecisions::open(store.clone()).await.unwrap();
        let digest = "a".repeat(64);

        let first = decisions.record("site", &digest).await.unwrap();
        let again = RuleDecisions::open(store.clone())
            .await
            .unwrap()
            .record("site", &digest)
            .await
            .unwrap();

        assert_eq!(first, again);
        assert_eq!(
            decisions.approved("site").await.unwrap(),
            BTreeSet::from([digest.clone()])
        );
        assert!(decisions.approved("other").await.unwrap().is_empty());
        for invalid in ["A".repeat(64), "a".repeat(63), "g".repeat(64)] {
            assert!(
                decisions.record("site", &invalid).await.is_err(),
                "{invalid}"
            );
        }
        assert!(decisions.record("not a project", &digest).await.is_err());
        let changed = store
            .call(|db, _| Ok(db.execute("UPDATE rule_changes_v1 SET recorded_at_ms=0", [])?))
            .await;
        assert!(changed.is_err());
        let removed = store
            .call(|db, _| Ok(db.execute("DELETE FROM rule_changes_v1", [])?))
            .await;
        assert!(removed.is_err());
    }
}
