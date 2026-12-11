use crate::{
    controller::private_dir,
    projects::{bounded_text, open_entry},
    workspace::framed,
};
use anyhow::{Context, Result, ensure};
use cap_std::{ambient_authority, fs::Dir};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::{Component, Path, PathBuf},
};

const MAX_ENTRIES: usize = 100_000;
const MAX_FILE_BYTES: u64 = 128 * 1024 * 1024;
const MAX_SNAPSHOT_BYTES: u64 = 1024 * 1024 * 1024;
const MAX_DEPTH: usize = 64;
const DIGEST_FILE: &str = ".goblins-product-digest";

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
        let source = builds.join(folder);
        private_dir(&source)?;
        mounts.push((source, target));
    }
    Ok(mounts)
}

struct Capture {
    tree: Sha256,
    entries: usize,
    bytes: u64,
}

impl Capture {
    fn folder(
        &mut self,
        from: &Dir,
        destination: &Path,
        relative: &Path,
        depth: usize,
    ) -> Result<usize> {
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
        let mut files = 0;
        for name in names {
            let name = Path::new(&name);
            ensure!(
                name != Path::new(".git"),
                "built product contains Git metadata"
            );
            let kind = from.symlink_metadata(name)?.file_type();
            let path = relative.join(name);
            let target = destination.join(name);
            if kind.is_dir() {
                let directory = Dir::from_std_file(open_entry(from, name, true)?);
                private_dir(&target)?;
                framed(&mut self.tree, b"folder");
                framed(&mut self.tree, path.as_os_str().as_encoded_bytes());
                files += self.folder(&directory, &target, &path, depth + 1)?;
            } else {
                ensure!(
                    kind.is_file(),
                    "built product path {} must be a regular file",
                    path.display()
                );
                self.file(from, name, &target, &path)?;
                files += 1;
            }
        }
        Ok(files)
    }

    fn file(&mut self, from: &Dir, name: &Path, target: &Path, relative: &Path) -> Result<()> {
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
        let mut output = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(target)?;
        let mut digest = Sha256::new();
        let mut buffer = [0; 64 * 1024];
        let mut copied = 0;
        loop {
            let read = input.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            digest.update(&buffer[..read]);
            output.write_all(&buffer[..read])?;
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
        output.set_permissions(fs::Permissions::from_mode(mode))?;
        framed(&mut self.tree, b"file");
        framed(&mut self.tree, relative.as_os_str().as_encoded_bytes());
        framed(&mut self.tree, &mode.to_le_bytes());
        framed(&mut self.tree, &digest.finalize());
        Ok(())
    }
}

pub(super) fn seal(root: &Path, session: &str, folders: &[String]) -> Result<String> {
    let products = root.join("products");
    private_dir(&products)?;
    let snapshot = products.join(session);
    if snapshot.is_dir() {
        return Ok(fs::read_to_string(snapshot.join(DIGEST_FILE))?);
    }
    let staged = tempfile::tempdir_in(&products)?;
    let builds = root.join("product-builds").join(session);
    let builds = Dir::open_ambient_dir(&builds, ambient_authority())?;
    let mut folders = folders.to_vec();
    folders.sort_unstable();
    let mut capture = Capture {
        tree: Sha256::new(),
        entries: 0,
        bytes: 0,
    };
    framed(&mut capture.tree, b"goblins-product-v1");
    for folder in folders {
        let relative = Path::new(&folder);
        let mut directory = builds.try_clone()?;
        for part in relative.components() {
            directory =
                Dir::from_std_file(open_entry(&directory, Path::new(part.as_os_str()), true)?);
        }
        let destination = staged.path().join(relative);
        private_dir(&destination)?;
        framed(&mut capture.tree, b"product");
        framed(&mut capture.tree, folder.as_bytes());
        ensure!(
            capture.folder(&directory, &destination, relative, 0)? != 0,
            "declared product folder {folder} is missing build output"
        );
    }
    let digest = hex::encode(capture.tree.finalize());
    fs::write(staged.path().join(DIGEST_FILE), &digest)?;
    fs::rename(staged.path(), snapshot)?;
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
