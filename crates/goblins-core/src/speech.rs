//! Optional local dictation using the maintained sherpa-onnx offline CLI.
//! The owner configures trusted model files and an executable before startup.
//! Audio and history never enter an agent prompt, shared context, or Redis.
use crate::{
    controller::private_dir,
    state::{Schema, StateStore},
};
use anyhow::{Context, Result, ensure};
use rusqlite::params;
use serde::Serialize;
use std::{
    env,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{io::AsyncReadExt, process::Command, sync::Mutex};

pub(crate) const SCHEMA: Schema = Schema {
    module: "speech",
    migrations: &["CREATE TABLE IF NOT EXISTS speech_history_v1 (
              project_id TEXT NOT NULL, id TEXT NOT NULL, text TEXT NOT NULL,
              created_at_ms INTEGER NOT NULL, PRIMARY KEY(project_id,id)
            ); CREATE INDEX IF NOT EXISTS speech_history_order ON speech_history_v1(project_id,created_at_ms DESC,id);"],
};

pub const MAX_WAV_BYTES: usize = 44 + 60 * 16_000 * 2;
const OUTPUT_LIMIT: usize = 64 * 1024;

#[derive(Debug, Clone, Serialize)]
pub struct SpeechEntry {
    pub id: String,
    pub text: String,
    pub created_at_ms: i64,
}

#[derive(Debug, Serialize)]
pub struct SpeechStatus {
    pub configuration_ready: bool,
    pub engine: &'static str,
    pub message: &'static str,
}

struct Engine {
    executable: PathBuf,
    tokens: PathBuf,
    encoder: PathBuf,
    decoder: PathBuf,
    joiner: PathBuf,
}

impl Engine {
    fn from_environment() -> Option<Self> {
        fn path(key: &str) -> Option<PathBuf> {
            let value = PathBuf::from(env::var_os(key)?);
            if !value.is_absolute() {
                return None;
            }
            let value = value.canonicalize().ok()?;
            value.is_file().then_some(value)
        }
        Some(Self {
            executable: path("GOBLINS_SPEECH_EXECUTABLE")?,
            tokens: path("GOBLINS_SPEECH_TOKENS")?,
            encoder: path("GOBLINS_SPEECH_ENCODER")?,
            decoder: path("GOBLINS_SPEECH_DECODER")?,
            joiner: path("GOBLINS_SPEECH_JOINER")?,
        })
    }

    fn ready(&self) -> bool {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if !self
                .executable
                .metadata()
                .is_ok_and(|meta| meta.permissions().mode() & 0o111 != 0)
            {
                return false;
            }
        }
        [
            &self.executable,
            &self.tokens,
            &self.encoder,
            &self.decoder,
            &self.joiner,
        ]
        .into_iter()
        .all(|path| path.is_file())
    }

    async fn recognize(&self, dir: &Path, wav: &[u8]) -> Result<String> {
        ensure!(self.ready(), "local speech configuration is unavailable");
        let sound = dir.join("speech.wav");
        tokio::fs::write(&sound, wav).await?;
        let mut command = Command::new(&self.executable);
        for (name, path) in [
            ("tokens", &self.tokens),
            ("encoder", &self.encoder),
            ("decoder", &self.decoder),
            ("joiner", &self.joiner),
        ] {
            let path = path.to_str().context("speech model paths must be UTF-8")?;
            command.arg(format!("--{name}={path}"));
        }
        command
            .args([
                "--num-threads=1",
                "--provider=cpu",
                "--decoding-method=greedy_search",
                "--debug=false",
            ])
            .arg(&sound)
            .current_dir(dir)
            .env_clear()
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        let mut child = command
            .spawn()
            .context("local speech executable could not start")?;
        let stdout = child
            .stdout
            .take()
            .context("missing speech result stream")?;
        tokio::time::timeout(Duration::from_secs(90), async {
            let mut bytes = Vec::new();
            stdout
                .take((OUTPUT_LIMIT + 1) as u64)
                .read_to_end(&mut bytes)
                .await?;
            ensure!(
                bytes.len() <= OUTPUT_LIMIT,
                "local speech output exceeded limit"
            );
            ensure!(
                child.wait().await?.success(),
                "local speech recognition failed"
            );
            parse_result(&bytes)
        })
        .await
        .context("local speech recognition timed out")?
    }
}

fn parse_result(bytes: &[u8]) -> Result<String> {
    // Pinned upstream sherpa-onnx-offline emits one result JSON per WAV
    // on stdout; model configuration and diagnostics go to stderr.
    let value: serde_json::Value =
        serde_json::from_slice(bytes).context("invalid local speech result")?;
    let text = value["text"]
        .as_str()
        .context("speech result contains no text")?
        .trim();
    ensure!(!text.is_empty(), "no speech was recognized");
    ensure!(text.len() <= 32 * 1024, "speech transcript exceeded limit");
    Ok(text.to_owned())
}

/// Admit only the exact PCM shape generated by the browser. No compressed,
/// multipart, arbitrary RIFF chunks or user-supplied filenames reach the CLI.
fn validate_wav(bytes: &[u8]) -> Result<()> {
    ensure!(
        (46..=MAX_WAV_BYTES).contains(&bytes.len()),
        "dictation audio must be between one sample and 60 seconds"
    );
    let u16_at = |n| u16::from_le_bytes([bytes[n], bytes[n + 1]]);
    let u32_at = |n| u32::from_le_bytes([bytes[n], bytes[n + 1], bytes[n + 2], bytes[n + 3]]);
    ensure!(
        &bytes[..4] == b"RIFF"
            && u32_at(4) as usize == bytes.len() - 8
            && &bytes[8..16] == b"WAVEfmt "
            && u32_at(16) == 16
            && u16_at(20) == 1
            && u16_at(22) == 1
            && u32_at(24) == 16_000
            && u32_at(28) == 32_000
            && u16_at(32) == 2
            && u16_at(34) == 16
            && &bytes[36..40] == b"data"
            && u32_at(40) as usize == bytes.len() - 44
            && (bytes.len() - 44).is_multiple_of(2),
        "expected canonical 16 kHz mono PCM WAV"
    );
    Ok(())
}

pub struct SpeechService {
    store: StateStore,
    engine: Option<Engine>,
    work: Mutex<()>,
    scratch: PathBuf,
}

impl SpeechService {
    pub async fn open(store: StateStore, state_dir: &Path) -> Result<Self> {
        let scratch = state_dir.join("speech-tmp");
        private_dir(&scratch)?;
        Ok(Self {
            store,
            engine: Engine::from_environment(),
            work: Mutex::new(()),
            scratch,
        })
    }

    pub fn status(&self) -> SpeechStatus {
        let ready = self.engine.as_ref().is_some_and(Engine::ready);
        SpeechStatus {
            configuration_ready: ready,
            engine: "sherpa-onnx-offline",
            message: if ready {
                "Local executable and model files configured; recognition not yet qualified."
            } else {
                "Set up the trusted local sherpa-onnx speech executable and transducer model (see Help)."
            },
        }
    }

    pub async fn recognize(&self, project_id: String, wav: &[u8]) -> Result<SpeechEntry> {
        validate_wav(wav)?;
        let engine = self
            .engine
            .as_ref()
            .context("local speech engine is not configured")?;
        let _guard = self
            .work
            .try_lock()
            .map_err(|_| anyhow::anyhow!("another dictation is being transcribed"))?;
        let dir = tempfile::Builder::new()
            .prefix("recording-")
            .tempdir_in(&self.scratch)?;
        let text = engine.recognize(dir.path(), wav).await?;
        drop(dir);
        self.remember(project_id, text).await
    }

    async fn remember(&self, project: String, text: String) -> Result<SpeechEntry> {
        Ok(self.store.call(move |db, clock| {
            let entry = SpeechEntry { id: uuid::Uuid::new_v4().to_string(), text, created_at_ms: clock.now_ms() };
            let tx = db.transaction()?;
            tx.execute("INSERT INTO speech_history_v1(project_id,id,text,created_at_ms) VALUES(?1,?2,?3,?4)",
                params![project, entry.id, entry.text, entry.created_at_ms])?;
            tx.execute("DELETE FROM speech_history_v1 WHERE project_id=?1 AND id NOT IN
                (SELECT id FROM speech_history_v1 WHERE project_id=?1 ORDER BY created_at_ms DESC,id DESC LIMIT 100)",
                params![project])?;
            tx.commit()?;
            Ok(entry)
        }).await?)
    }

    pub async fn history(&self, project: String) -> Result<Vec<SpeechEntry>> {
        Ok(self.store.call(move |db, _| {
            let mut stmt = db.prepare("SELECT id,text,created_at_ms FROM speech_history_v1 WHERE project_id=?1 ORDER BY created_at_ms DESC,id DESC LIMIT 100")?;
            let rows = stmt.query_map(params![project], |row| Ok(SpeechEntry {
                id: row.get(0)?, text: row.get(1)?, created_at_ms: row.get(2)?,
            }))?;
            let entries = rows.collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(entries)
        }).await?)
    }

    pub async fn delete(&self, project: String, id: String) -> Result<()> {
        ensure!(
            uuid::Uuid::parse_str(&id).is_ok(),
            "invalid speech history ID"
        );
        self.store
            .call(move |db, _| {
                db.execute(
                    "DELETE FROM speech_history_v1 WHERE project_id=?1 AND id=?2",
                    params![project, id],
                )?;
                Ok(())
            })
            .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_audio_and_result_shapes() {
        let mut wav = vec![0; 46];
        wav[..4].copy_from_slice(b"RIFF");
        wav[4..8].copy_from_slice(&38u32.to_le_bytes());
        wav[8..16].copy_from_slice(b"WAVEfmt ");
        wav[16..20].copy_from_slice(&16u32.to_le_bytes());
        wav[20..22].copy_from_slice(&1u16.to_le_bytes());
        wav[22..24].copy_from_slice(&1u16.to_le_bytes());
        wav[24..28].copy_from_slice(&16_000u32.to_le_bytes());
        wav[28..32].copy_from_slice(&32_000u32.to_le_bytes());
        wav[32..34].copy_from_slice(&2u16.to_le_bytes());
        wav[34..36].copy_from_slice(&16u16.to_le_bytes());
        wav[36..40].copy_from_slice(b"data");
        wav[40..44].copy_from_slice(&2u32.to_le_bytes());
        assert!(validate_wav(&wav).is_ok());
        wav[22] = 2;
        assert!(validate_wav(&wav).is_err());
        assert!(validate_wav(&wav[..32]).is_err());
        assert_eq!(
            parse_result(br#"{"text":" check the tests "}"#).unwrap(),
            "check the tests"
        );
        assert!(parse_result(br#"{"text":""}"#).is_err());
        assert!(parse_result(b"not JSON").is_err());
    }

    #[tokio::test]
    async fn history_persists_and_never_crosses_project_scope() {
        let root = tempfile::tempdir().unwrap();
        let db = root.path().join("speech.sqlite");
        let service = SpeechService::open(StateStore::open(&db).unwrap(), root.path())
            .await
            .unwrap();
        let entry = service
            .remember("alpha".into(), "test the compiler".into())
            .await
            .unwrap();
        assert!(service.history("beta".into()).await.unwrap().is_empty());
        service
            .delete("beta".into(), entry.id.clone())
            .await
            .unwrap();
        drop(service);
        let reopened = SpeechService::open(StateStore::open(&db).unwrap(), root.path())
            .await
            .unwrap();
        assert_eq!(
            reopened.history("alpha".into()).await.unwrap()[0].text,
            "test the compiler"
        );
        reopened.delete("alpha".into(), entry.id).await.unwrap();
        assert!(reopened.history("alpha".into()).await.unwrap().is_empty());
    }
}
