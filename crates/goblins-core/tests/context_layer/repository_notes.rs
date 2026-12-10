use crate::fixture::{StageFixture, git};
use goblins_core::projects::NotesSkipped;
use std::{ffi::OsStr, fs, os::unix::ffi::OsStrExt, os::unix::fs::symlink};

#[tokio::test]
async fn a_notes_folder_with_bad_names_still_starts_the_stage() {
    let f = StageFixture::new(
        &[
            ("README.md", "fixture\n"),
            (
                ".goblins/notes/build.md",
                "Run make check before the gate.\n",
            ),
        ],
        &[("README.md", "other\n")],
    )
    .await;
    let notes = f.source.join(".goblins/notes");
    fs::write(
        notes.join(OsStr::from_bytes(b"bad-\xff.md")),
        "Not UTF-8 named.\n",
    )
    .unwrap();
    symlink("build.md", notes.join("linked.md")).unwrap();
    fs::create_dir(notes.join("nested.md")).unwrap();
    fs::write(
        notes.join("nested.md/inner.md"),
        "A folder named like a note.\n",
    )
    .unwrap();
    git(&f.source, &["add", "--", ".goblins"]);
    git(&f.source, &["commit", "-qm", "awkward notes"]);

    let task = f
        .planning("awkward", "Build the project", "Build it and check it.")
        .await;
    let prompt = f.prompt("awkward", 0);

    assert_eq!(task.steps.len(), 1);
    assert!(
        prompt.contains("[note .goblins/notes/build.md from the repository at "),
        "{prompt}"
    );
    assert!(!prompt.contains("linked.md"));
    assert!(!prompt.contains("A folder named like a note."));
}

#[tokio::test]
async fn thousands_of_repository_notes_are_left_out_with_the_reason() {
    let f = StageFixture::new(&[("README.md", "fixture\n")], &[("README.md", "other\n")]).await;
    let notes = f.source.join(".goblins/notes");
    fs::create_dir_all(&notes).unwrap();
    for index in 0..3000 {
        fs::write(
            notes.join(format!("note-{index:04}.md")),
            "Build the project.\n",
        )
        .unwrap();
    }
    git(&f.source, &["add", "--", ".goblins"]);
    git(&f.source, &["commit", "-qm", "a crowded notes folder"]);

    f.planning("crowded", "Build the project", "Build it and check it.")
        .await;
    let prompt = f.prompt("crowded", 0);
    let reply = serde_json::to_value(f.tasks.context_packs("crowded").await.unwrap()).unwrap();

    assert!(
        prompt.contains(
            "The repository's notes were left out: its notes folder holds too many entries."
        ),
        "{prompt}"
    );
    assert!(!prompt.contains("note-0000.md"));
    assert_eq!(
        reply["packs"][0]["pack"]["repository_notes_skipped"],
        "too_many"
    );
}

#[tokio::test]
async fn a_notes_folder_past_sixty_four_notes_says_some_were_left_out() {
    let notes: Vec<(String, String)> = (0..65)
        .map(|index| {
            (
                format!(".goblins/notes/note-{index:02}.md"),
                format!("Note {index}.\n"),
            )
        })
        .collect();
    let mut files: Vec<(&str, &str)> = notes
        .iter()
        .map(|(path, text)| (path.as_str(), text.as_str()))
        .collect();
    files.push(("README.md", "fixture\n"));
    let f = StageFixture::new(&files, &[("README.md", "other\n")]).await;
    let head = f.projects.committed_head("source").await.unwrap().unwrap();

    let read = f.projects.repository_notes("source", &head).await.unwrap();

    assert_eq!(read.notes.len(), 64);
    assert_eq!(read.skipped, Some(NotesSkipped::TooMany));
}
