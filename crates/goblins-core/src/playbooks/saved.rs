use super::{
    MAX_TITLE_BYTES, Playbook, PlaybookError, PlaybookSummary, graph::playbook_of, load_builtin,
    parse,
};
use crate::{
    portfolio_queue::{CHANGED_SINCE_SHOWN, load_proposal},
    shows::is_hidden,
    state::{Result, Schema, StateError, StateStore},
};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;
use uuid::Uuid;

pub(crate) const SCHEMA: Schema = Schema {
    module: "playbooks",
    migrations: &["CREATE TABLE IF NOT EXISTS saved_playbooks_v1(
            id TEXT PRIMARY KEY, name_key TEXT NOT NULL UNIQUE,
            document TEXT NOT NULL CHECK(json_valid(document)),
            created_at_ms INTEGER NOT NULL, updated_at_ms INTEGER NOT NULL);
        CREATE TABLE IF NOT EXISTS portfolio_proposal_edits_v1(
            proposal_id TEXT PRIMARY KEY,
            proposed TEXT NOT NULL CHECK(json_valid(proposed)),
            edited_at_ms INTEGER NOT NULL);"],
};

pub const MAX_SAVED_PLAYBOOKS: usize = 64;
const BUILT_IN: &str = "a built-in playbook cannot be renamed, removed or overwritten";
const UNKNOWN: &str = "unknown playbook";

pub struct SavedPlaybooks(StateStore);

fn invalid(reason: impl Into<String>) -> StateError {
    StateError::InvalidInput(reason.into())
}

fn reason(error: PlaybookError) -> StateError {
    match error {
        PlaybookError::Invalid { reason, .. } => invalid(reason),
        other => invalid(other.to_string()),
    }
}

fn quoted(text: &str) -> String {
    Value::String(text.to_owned()).to_string()
}

fn named(name: &str) -> Result<String> {
    let name = name.trim();
    if name.is_empty() || name.len() > MAX_TITLE_BYTES || name.chars().any(is_hidden) {
        return Err(invalid(format!(
            "a playbook name is one line of 1 to {MAX_TITLE_BYTES} bytes with no hidden characters"
        )));
    }
    Ok(name.to_owned())
}

fn key(name: &str) -> String {
    name.to_lowercase()
}

fn builtin() -> Result<Vec<Playbook>> {
    load_builtin().map_err(reason)
}

fn is_builtin(builtin: &[Playbook], id: &str) -> bool {
    builtin.iter().any(|playbook| playbook.id == id)
}

fn refuse_a_builtin_name(builtin: &[Playbook], name: &str) -> Result<()> {
    if builtin
        .iter()
        .any(|playbook| key(&playbook.title) == key(name) || key(&playbook.id) == key(name))
    {
        return Err(invalid(BUILT_IN));
    }
    Ok(())
}

fn read(db: &Connection, column: &str, value: &str) -> Result<Option<Playbook>> {
    db.query_row(
        &format!("SELECT document FROM saved_playbooks_v1 WHERE {column}=?1"),
        [value],
        |row| row.get::<_, String>(0),
    )
    .optional()?
    .map(|document| parse(&document).map_err(reason))
    .transpose()
}

fn taken(existing: &Playbook) -> StateError {
    invalid(format!(
        "a playbook named {} already exists; rename or remove it first",
        quoted(&existing.title)
    ))
}

impl SavedPlaybooks {
    pub async fn open(store: StateStore) -> Result<Self> {
        Ok(Self(store))
    }

    pub async fn list(&self) -> Result<Vec<PlaybookSummary>> {
        let saved: Vec<String> = self
            .0
            .call(|db, _| {
                Ok(db
                    .prepare("SELECT document FROM saved_playbooks_v1 ORDER BY name_key")?
                    .query_map([], |row| row.get(0))?
                    .collect::<rusqlite::Result<_>>()?)
            })
            .await?;
        let mut listed: Vec<PlaybookSummary> = builtin()?
            .iter()
            .map(|playbook| playbook.summary(true))
            .collect();
        for document in saved {
            listed.push(parse(&document).map_err(reason)?.summary(false));
        }
        Ok(listed)
    }

    pub async fn find(&self, id: String) -> Result<Option<Playbook>> {
        if let Some(found) = builtin()?.into_iter().find(|playbook| playbook.id == id) {
            return Ok(Some(found));
        }
        self.0.call(move |db, _| read(db, "id", &id)).await
    }

    pub async fn save(
        &self,
        name: String,
        proposal_id: String,
        shown_revision: u32,
    ) -> Result<PlaybookSummary> {
        let name = named(&name)?;
        refuse_a_builtin_name(&builtin()?, &name)?;
        self.0
            .call(move |db, clock| {
                let tx = db.transaction()?;
                let proposal = load_proposal(&tx, &proposal_id)?
                    .ok_or_else(|| invalid("unknown portfolio proposal"))?;
                if proposal.revision != shown_revision {
                    return Err(StateError::Conflict(CHANGED_SINCE_SHOWN.into()));
                }
                let playbook = playbook_of(
                    &proposal.spec,
                    format!("saved-{}", Uuid::new_v4().simple()),
                    name.clone(),
                    format!(
                        "The owner saved this playbook from the plan {}.",
                        quoted(&proposal.spec.title)
                    ),
                )
                .map_err(reason)?;
                if let Some(existing) = read(&tx, "name_key", &key(&name))? {
                    let same = Playbook {
                        id: existing.id.clone(),
                        title: existing.title.clone(),
                        ..playbook
                    };
                    return if same == existing {
                        Ok(existing.summary(false))
                    } else {
                        Err(taken(&existing))
                    };
                }
                let saved: i64 =
                    tx.query_row("SELECT count(*) FROM saved_playbooks_v1", [], |row| {
                        row.get(0)
                    })?;
                if saved >= MAX_SAVED_PLAYBOOKS as i64 {
                    return Err(invalid(format!(
                        "{MAX_SAVED_PLAYBOOKS} playbooks are saved already; remove one first"
                    )));
                }
                tx.execute(
                    "INSERT INTO saved_playbooks_v1(id,name_key,document,created_at_ms,updated_at_ms) VALUES(?1,?2,?3,?4,?4)",
                    params![
                        playbook.id,
                        key(&name),
                        serde_json::to_string(&playbook)?,
                        clock.now_ms()
                    ],
                )?;
                tx.commit()?;
                Ok(playbook.summary(false))
            })
            .await
    }

    pub async fn rename(&self, id: String, name: String) -> Result<PlaybookSummary> {
        let name = named(&name)?;
        let builtin = builtin()?;
        if is_builtin(&builtin, &id) {
            return Err(invalid(BUILT_IN));
        }
        refuse_a_builtin_name(&builtin, &name)?;
        self.0
            .call(move |db, clock| {
                let tx = db.transaction()?;
                let mut playbook = read(&tx, "id", &id)?.ok_or_else(|| invalid(UNKNOWN))?;
                if let Some(existing) = read(&tx, "name_key", &key(&name))?
                    && existing.id != id
                {
                    return Err(taken(&existing));
                }
                playbook.title = name;
                tx.execute(
                    "UPDATE saved_playbooks_v1 SET name_key=?2,document=?3,updated_at_ms=?4 WHERE id=?1",
                    params![
                        id,
                        key(&playbook.title),
                        serde_json::to_string(&playbook)?,
                        clock.now_ms()
                    ],
                )?;
                tx.commit()?;
                Ok(playbook.summary(false))
            })
            .await
    }

    pub async fn remove(&self, id: String) -> Result<()> {
        if is_builtin(&builtin()?, &id) {
            return Err(invalid(BUILT_IN));
        }
        self.0
            .call(move |db, _| {
                let removed = db.execute("DELETE FROM saved_playbooks_v1 WHERE id=?1", [&id])?;
                if removed == 0 {
                    return Err(invalid(UNKNOWN));
                }
                Ok(())
            })
            .await
    }
}
