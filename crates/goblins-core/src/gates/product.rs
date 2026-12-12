use crate::{
    controller::private_dir,
    projects::{bounded_text, open_entry},
    workspace::framed,
};
use anyhow::{Context, Result, anyhow, ensure};
use cap_std::{ambient_authority, fs::Dir};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs,
    io::{Read, Write},
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::{Component, Path, PathBuf},
    sync::{Arc, Mutex},
};

const MAX_ENTRIES: usize = 100_000;
const MAX_FILE_BYTES: u64 = 128 * 1024 * 1024;
const MAX_SNAPSHOT_BYTES: u64 = 1024 * 1024 * 1024;
const MAX_DEPTH: usize = 64;
const MAX_RUNNING: usize = 4;

#[derive(Default)]
pub(super) struct Runs {
    chats: Arc<Mutex<HashSet<String>>>,
}

pub(super) struct Run {
    chats: Arc<Mutex<HashSet<String>>>,
    chat: String,
}

impl Runs {
    pub(super) fn begin(&self, chat: &str) -> Result<Run> {
        let mut chats = self
            .chats
            .lock()
            .map_err(|_| anyhow!("the product run limit is unusable"))?;
        ensure!(
            !chats.contains(chat),
            "this chat already has a product run in progress; wait for it to finish"
        );
        ensure!(
            chats.len() < MAX_RUNNING,
            "{MAX_RUNNING} product runs are already in progress; try again when one finishes"
        );
        chats.insert(chat.to_owned());
        Ok(Run {
            chats: self.chats.clone(),
            chat: chat.to_owned(),
        })
    }
}

impl Run {
    pub(super) async fn through<T: Send + 'static>(
        self,
        check: impl FnOnce() -> Result<T> + Send + 'static,
    ) -> Result<(Self, T)> {
        tokio::task::spawn_blocking(move || check().map(|value| (self, value))).await?
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        if let Ok(mut chats) = self.chats.lock() {
            chats.remove(&self.chat);
        }
    }
}

pub(super) fn location(state: &Path, project: &str) -> PathBuf {
    state.join("gates").join(project)
}

pub(super) fn prepare(
    state: &Path,
    project: &str,
    session: &str,
    cwd: &Path,
    folders: &[String],
) -> Result<Vec<(PathBuf, PathBuf)>> {
    let roots: Vec<&Path> = folders.iter().map(Path::new).collect();
    let builds = location(state, project)
        .join("product-builds")
        .join(session);
    let mut mounts = Vec::new();
    for (index, folder) in roots.iter().enumerate() {
        ensure!(
            !roots
                .iter()
                .enumerate()
                .any(|(other, root)| index != other && folder.starts_with(root)),
            "declared product folders may not overlap"
        );
        let mut target = cwd.to_owned();
        for part in folder.components() {
            let Component::Normal(part) = part else {
                anyhow::bail!(
                    "declared product folder {} is not relative",
                    folder.display()
                );
            };
            target.push(part);
            match fs::symlink_metadata(&target) {
                Ok(entry) => ensure!(
                    entry.is_dir(),
                    "declared product folder {} crosses a link or file",
                    folder.display()
                ),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
        }
        mounts.push((builds.join(folder), target));
    }
    for (source, _) in &mounts {
        private_dir(source)?;
    }
    Ok(mounts)
}

pub(super) fn bounded_build(
    root: &Path,
    session: &str,
    cwd: &Path,
    folders: &[String],
    launch: Vec<String>,
) -> Result<Vec<String>> {
    if folders.is_empty() {
        return Ok(launch);
    }
    let builds = root.join("product-builds").join(session);
    let output = root.join("product-output");
    private_dir(&output)?;
    let home = root.join("home");
    let mut command = vec![
        launch[0].clone(),
        "--die-with-parent".into(),
        "--ro-bind".into(),
        "/".into(),
        "/".into(),
        "--unshare-pid".into(),
        "--proc".into(),
        "/proc".into(),
    ];
    for (source, target) in [
        (cwd, cwd),
        (home.as_path(), home.as_path()),
        (builds.as_path(), output.as_path()),
    ] {
        command.extend([
            "--bind".into(),
            source.to_string_lossy().into_owned(),
            target.to_string_lossy().into_owned(),
        ]);
    }
    command.extend([
        "--size".into(),
        MAX_SNAPSHOT_BYTES.to_string(),
        "--tmpfs".into(),
        builds.to_string_lossy().into_owned(),
        "--".into(),
        "/bin/sh".into(),
        "-ec".into(),
        r#"build=$1 output=$2 count=$3
shift 3
while [ "$count" -gt 0 ]; do
    /bin/mkdir -p -- "$build/$1"
    shift
    count=$((count - 1))
done
"$@"
/bin/cp -a -- "$build/." "$output/""#
            .into(),
        "product-build".into(),
        builds.to_string_lossy().into_owned(),
        output.to_string_lossy().into_owned(),
        folders.len().to_string(),
    ]);
    command.extend_from_slice(folders);
    command.extend(launch);
    Ok(command)
}

struct Capture {
    tree: Sha256,
    entries: usize,
    bytes: u64,
    missing: Vec<PathBuf>,
}

impl Capture {
    fn folder(
        &mut self,
        from: &Dir,
        destination: Option<&Path>,
        relative: &Path,
        depth: usize,
    ) -> Result<()> {
        ensure!(
            depth < MAX_DEPTH,
            "built product has too many nested folders"
        );
        let mut names = Vec::new();
        for entry in from.entries()? {
            let entry = entry?;
            self.entries += 1;
            ensure!(
                self.entries <= MAX_ENTRIES,
                "built product exceeds the snapshot entry limit"
            );
            names.push(entry.file_name());
        }
        names.sort_unstable();
        for name in names {
            let name = Path::new(&name);
            ensure!(
                name != Path::new(".git"),
                "built product contains Git metadata"
            );
            let kind = from.symlink_metadata(name)?.file_type();
            let path = relative.join(name);
            let target = destination.map(|directory| directory.join(name));
            if kind.is_dir() {
                let directory = Dir::from_std_file(open_entry(from, name, true)?);
                if let Some(target) = &target {
                    private_dir(target)?;
                }
                framed(&mut self.tree, b"folder");
                framed(&mut self.tree, path.as_os_str().as_encoded_bytes());
                self.folder(&directory, target.as_deref(), &path, depth + 1)?;
            } else {
                ensure!(
                    kind.is_file(),
                    "built product path {} must be a regular file",
                    path.display()
                );
                self.file(from, name, target.as_deref(), &path)?;
                self.missing.retain(|folder| !path.starts_with(folder));
            }
        }
        Ok(())
    }

    fn file(
        &mut self,
        from: &Dir,
        name: &Path,
        target: Option<&Path>,
        relative: &Path,
    ) -> Result<()> {
        let file = open_entry(from, name, false)?;
        let before = file.metadata()?;
        ensure!(
            before.is_file() && before.len() <= MAX_FILE_BYTES,
            "built product file {} exceeds the snapshot file limit",
            relative.display()
        );
        self.bytes += before.len();
        ensure!(
            self.bytes <= MAX_SNAPSHOT_BYTES,
            "built product exceeds the snapshot byte limit"
        );
        let mut input = (&file).take(before.len() + 1);
        let mut output = target.map(fs::File::create_new).transpose()?;
        let mut digest = Sha256::new();
        let mut buffer = [0; 64 * 1024];
        let mut copied = 0;
        loop {
            let read = input.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            digest.update(&buffer[..read]);
            if let Some(output) = &mut output {
                output.write_all(&buffer[..read])?;
            }
            copied += read as u64;
        }
        let after = file.metadata()?;
        ensure!(
            copied == before.len()
                && before.len() == after.len()
                && before.ctime() == after.ctime()
                && before.ctime_nsec() == after.ctime_nsec(),
            "built product file {} changed while it was captured",
            relative.display()
        );
        let mode = if before.permissions().mode() & 0o111 != 0 {
            0o500
        } else {
            0o400
        };
        if let Some(output) = output {
            output.set_permissions(fs::Permissions::from_mode(mode))?;
        } else {
            ensure!(
                before.permissions().mode() & 0o7777 == mode,
                "product snapshot permissions changed"
            );
        }
        framed(&mut self.tree, b"file");
        framed(&mut self.tree, relative.as_os_str().as_encoded_bytes());
        framed(&mut self.tree, &mode.to_le_bytes());
        framed(&mut self.tree, &digest.finalize());
        Ok(())
    }
}

fn capture_tree(source: &Path, destination: Option<&Path>, folders: &[String]) -> Result<String> {
    ensure!(
        fs::symlink_metadata(source)?.is_dir(),
        "the product snapshot is not a folder"
    );
    let directory = Dir::open_ambient_dir(source, ambient_authority())?;
    let mut capture = Capture {
        tree: Sha256::new(),
        entries: 0,
        bytes: 0,
        missing: folders.iter().map(PathBuf::from).collect(),
    };
    framed(&mut capture.tree, b"goblins-product-v2");
    capture.folder(&directory, destination, Path::new(""), 0)?;
    if let Some(folder) = capture.missing.first() {
        anyhow::bail!(
            "declared product folder {} is missing build output",
            folder.display()
        );
    }
    Ok(hex::encode(capture.tree.finalize()))
}

pub(super) fn verify(snapshot: &Path, expected: &str) -> Result<()> {
    let actual = capture_tree(snapshot, None, &[])
        .context("the product snapshot could not be verified; run the gate again")?;
    ensure!(
        actual == expected,
        "the product snapshot changed after verification; run the gate again"
    );
    Ok(())
}

pub(super) fn seal(root: &Path, session: &str, folders: &[String]) -> Result<String> {
    let products = root.join("products");
    private_dir(&products)?;
    let snapshot = products.join(session);
    let staged = tempfile::tempdir_in(&products)?;
    let builds = root.join("product-builds").join(session);
    let digest = capture_tree(&builds, Some(staged.path()), folders)?;
    if snapshot.try_exists()? {
        verify(&snapshot, &digest)?;
    } else {
        fs::rename(staged.path(), snapshot)?;
    }
    Ok(digest)
}

pub(super) fn command(snapshot: &Path, path: &str, arguments: &[String]) -> Result<Vec<String>> {
    bounded_text(path, 4096, false)?;
    ensure!(
        arguments.len() <= 32,
        "a product command takes at most 32 arguments"
    );
    for argument in arguments {
        bounded_text(argument, 4096, true)?;
    }
    let relative = Path::new(path);
    ensure!(
        relative
            .components()
            .all(|component| matches!(component, Component::Normal(_))),
        "the product command must name a relative file from the gate"
    );
    let executable = snapshot.join(relative);
    let metadata = fs::symlink_metadata(executable)
        .context("the product command is not in the verified output")?;
    ensure!(
        metadata.is_file() && metadata.permissions().mode() & 0o100 != 0,
        "the product command is not an executable file in the verified output"
    );
    Ok(std::iter::once(format!("/product/{path}"))
        .chain(arguments.iter().cloned())
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cancelled_request_keeps_its_slot_until_its_check_ends() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .max_blocking_threads(1)
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let runs = Runs::default();
            let (release, released) = std::sync::mpsc::channel::<()>();
            let (start, started) = tokio::sync::oneshot::channel();
            let mut request = Box::pin(runs.begin("chat").unwrap().through(move || {
                start.send(()).unwrap();
                released.recv_timeout(std::time::Duration::from_secs(30))?;
                Ok(())
            }));
            tokio::select! {
                _ = &mut request => panic!("the check ended before it was released"),
                began = started => began.unwrap(),
            }

            drop(request);
            let while_checking = runs.begin("chat");
            release.send(()).unwrap();
            tokio::task::spawn_blocking(|| ()).await.unwrap();
            let after_the_check = runs.begin("chat");

            assert!(while_checking.is_err());
            assert!(after_the_check.is_ok());
        });
    }

    #[test]
    fn a_chat_runs_one_product_at_a_time_and_the_engine_a_few() {
        let runs = Runs::default();

        let first = runs.begin("chat-0").unwrap();
        let same_chat = runs.begin("chat-0");
        let others: Vec<_> = (1..MAX_RUNNING)
            .map(|chat| runs.begin(&format!("chat-{chat}")).unwrap())
            .collect();
        let over_the_limit = runs.begin("one-too-many");
        drop(first);
        let after_one_finishes = runs.begin("one-too-many");

        assert!(
            same_chat
                .err()
                .unwrap()
                .to_string()
                .contains("already has a product run")
        );
        assert!(
            over_the_limit
                .err()
                .unwrap()
                .to_string()
                .contains("already in progress")
        );
        assert!(after_one_finishes.is_ok());
        drop(others);
    }

    fn build_folder(root: &Path, folder: &str) -> PathBuf {
        let path = root.join("product-builds/session").join(folder);
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn a_link_in_the_built_output_is_refused() {
        let root = tempfile::tempdir().unwrap();
        let build = build_folder(root.path(), "dist");
        fs::write(build.join("app"), "built").unwrap();
        std::os::unix::fs::symlink("/etc/passwd", build.join("source")).unwrap();

        let refused = seal(root.path(), "session", &["dist".into()]);

        assert!(refused.unwrap_err().to_string().contains("regular file"));
        assert!(!root.path().join("products/session").exists());
    }

    #[test]
    fn a_declared_folder_without_output_is_refused() {
        let root = tempfile::tempdir().unwrap();
        build_folder(root.path(), "dist");

        let refused = seal(root.path(), "session", &["dist".into()]);

        assert!(
            refused
                .unwrap_err()
                .to_string()
                .contains("declared product folder dist is missing build output")
        );
    }

    #[test]
    fn the_same_output_has_the_same_digest_and_changed_output_a_new_one() {
        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        let third = tempfile::tempdir().unwrap();
        for (root, text) in [(&first, "built"), (&second, "built"), (&third, "changed")] {
            fs::write(build_folder(root.path(), "dist").join("app"), text).unwrap();
        }

        let digests = [&first, &second, &third]
            .map(|root| seal(root.path(), "session", &["dist".into()]).unwrap());

        assert_eq!(digests[0], digests[1]);
        assert_ne!(digests[0], digests[2]);
    }

    #[test]
    fn a_product_folder_behind_a_link_or_overlapping_another_is_refused() {
        let state = tempfile::tempdir().unwrap();
        let worktree = tempfile::tempdir().unwrap();
        fs::create_dir(worktree.path().join("src")).unwrap();
        std::os::unix::fs::symlink(worktree.path().join("src"), worktree.path().join("dist"))
            .unwrap();

        for folders in [
            vec!["dist".to_owned()],
            vec!["out".to_owned(), "out/app".to_owned()],
            vec!["../escape".to_owned()],
        ] {
            let refused = prepare(
                state.path(),
                "project",
                "session",
                worktree.path(),
                &folders,
            );

            assert!(refused.is_err(), "{folders:?}");
        }
    }

    #[test]
    fn a_product_command_must_be_an_executable_file_of_the_snapshot() {
        let snapshot = tempfile::tempdir().unwrap();
        fs::write(snapshot.path().join("plain"), "text").unwrap();
        fs::write(snapshot.path().join("run"), "#!/bin/sh\n").unwrap();
        fs::set_permissions(
            snapshot.path().join("run"),
            fs::Permissions::from_mode(0o500),
        )
        .unwrap();

        for refused in ["plain", "missing", "../run", "/bin/sh"] {
            assert!(command(snapshot.path(), refused, &[]).is_err(), "{refused}");
        }
        assert_eq!(
            command(snapshot.path(), "run", &["--flag".into()]).unwrap(),
            ["/product/run", "--flag"]
        );
    }
}
