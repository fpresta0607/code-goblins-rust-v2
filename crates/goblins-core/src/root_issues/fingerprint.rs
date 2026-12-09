use crate::agents::plain;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::Path;

const VERSION: &str = "goblins-root-issue-v1";
const MAX_CHECK_CHARS: usize = 160;
const MAX_ERROR_CHARS: usize = 320;
const MAX_PATH_CHARS: usize = 200;
const MAX_EXTENSION_CHARS: usize = 8;
const MIN_HASH_CHARS: usize = 7;
const LINES_READ_FOR_THE_PATH: usize = 6;
const ERROR_WORDS: [&str; 9] = [
    "error",
    "fail",
    "panic",
    "fatal",
    "exception",
    "traceback",
    "assert",
    "denied",
    "not found",
];
const WORDS_THAT_COUNT_NOTHING: [&str; 3] = ["0", "no", "zero"];
const WRAPPING: [char; 12] = ['(', ')', '[', ']', '<', '>', '"', '\'', '`', ',', ';', '='];

#[derive(Debug, Clone, Copy, Default)]
pub struct Place<'a> {
    pub worktree: Option<&'a Path>,
    pub quest: Option<&'a str>,
    pub machine: Option<&'a str>,
}

#[derive(Debug, Clone, Copy)]
pub struct Failure<'a> {
    pub check: &'a [String],
    pub output: &'a str,
    pub place: Place<'a>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fingerprint {
    pub key: String,
    pub check: String,
    pub error: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

impl Place<'_> {
    fn without_local_names(&self, text: &str) -> String {
        let mut text = text.to_owned();
        if let Some(worktree) = self.worktree.map(|path| path.to_string_lossy())
            && worktree.len() > 1
        {
            let root = worktree.trim_end_matches('/');
            text = text.replace(&format!("{root}/"), "").replace(root, ".");
        }
        let quest = self
            .quest
            .filter(|quest| quest.contains(|c: char| c.is_ascii_digit() || c == '-' || c == '_'));
        let machine = self
            .machine
            .and_then(|machine| machine.split('.').next())
            .filter(|machine| !machine.is_empty());
        if quest.is_none() && machine.is_none() {
            return text;
        }
        let mut named = String::with_capacity(text.len());
        let mut word = String::new();
        for character in text.chars().chain([' ']) {
            if character.is_ascii_alphanumeric() || character == '-' || character == '_' {
                word.push(character);
                continue;
            }
            if quest == Some(word.as_str()) {
                named.push_str("<quest>");
            } else if machine.is_some_and(|machine| machine.eq_ignore_ascii_case(&word)) {
                named.push_str("<machine>");
            } else {
                named.push_str(&word);
            }
            word.clear();
            named.push(character);
        }
        named.pop();
        named
    }
}

fn without_escapes(line: &str) -> String {
    let mut text = String::with_capacity(line.len());
    let mut characters = line.chars().peekable();
    while let Some(character) = characters.next() {
        if character != '\u{1b}' {
            text.push(character);
        } else if characters.next_if_eq(&'[').is_some() {
            for parameter in characters.by_ref() {
                if ('\u{40}'..='\u{7e}').contains(&parameter) {
                    break;
                }
            }
        }
    }
    text
}

fn clip(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((end, _)) => format!("{}...", &text[..end]),
        None => text.to_owned(),
    }
}

fn names_an_error(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    let words = lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .count();
    if words < 2 || lower.trim_start().starts_with("warning") {
        return false;
    }
    ERROR_WORDS.iter().any(|word| {
        lower.match_indices(word).any(|(at, _)| {
            let before = &line[..at];
            let follows_a_word = before
                .chars()
                .next_back()
                .is_some_and(|previous| previous.is_ascii_alphanumeric() || previous == '_');
            let starts_a_capital = before
                .chars()
                .next_back()
                .is_some_and(|previous| previous.is_ascii_lowercase())
                && line[at..].starts_with(|c: char| c.is_ascii_uppercase());
            let counted = lower[..at]
                .split_whitespace()
                .next_back()
                .is_some_and(|previous| WORDS_THAT_COUNT_NOTHING.contains(&previous));
            (!follows_a_word || starts_a_capital) && !counted
        })
    })
}

fn is_machine_path(word: &str) -> bool {
    let bare = word.trim_start_matches(WRAPPING);
    let bare = bare.rsplit_once('=').map_or(bare, |(_, value)| value);
    let mut characters = bare.chars();
    let (first, second, third) = (characters.next(), characters.next(), characters.next());
    let names_a_file =
        |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '.' || c == '_');
    if word.contains("://") {
        return false;
    }
    match (first, second) {
        (Some('/'), second) => names_a_file(second),
        (Some('~'), Some('/')) => true,
        (Some('\\'), Some('\\')) => true,
        (Some(drive), Some(':')) => {
            drive.is_ascii_alphabetic() && matches!(third, Some('\\' | '/'))
        }
        _ => false,
    }
}

fn is_hash(piece: &str) -> bool {
    let digits = piece.chars().filter(|c| *c != '-').count();
    digits >= MIN_HASH_CHARS
        && piece.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
        && piece.chars().any(|c| c.is_ascii_digit())
}

fn without_numbers(piece: &str) -> String {
    let mut text = String::with_capacity(piece.len());
    let mut was_digit = false;
    for character in piece.chars() {
        if !character.is_ascii_digit() {
            text.push(character);
        } else if !was_digit {
            text.push('N');
        }
        was_digit = character.is_ascii_digit();
    }
    text
}

fn settled(run: &str) -> String {
    let core = run.trim_matches('-');
    if is_hash(core) {
        return run.replace(core, "<hash>");
    }
    run.split('-')
        .map(|piece| {
            if is_hash(piece) {
                "<hash>".to_owned()
            } else {
                without_numbers(piece)
            }
        })
        .collect::<Vec<_>>()
        .join("-")
}

fn without_what_changes(word: &str) -> String {
    if is_machine_path(word) {
        return "<path>".to_owned();
    }
    let mut text = String::with_capacity(word.len());
    let mut run = String::new();
    for character in word.chars().chain([' ']) {
        if character.is_ascii_alphanumeric() || character == '-' {
            run.push(character);
            continue;
        }
        text.push_str(&settled(&run));
        run.clear();
        text.push(character);
    }
    text.pop();
    text
}

fn normalised(line: &str) -> String {
    let words: Vec<String> = plain(&crate::shows::visible(line))
        .split(' ')
        .map(without_what_changes)
        .collect();
    clip(&words.join(" "), MAX_ERROR_CHARS)
}

fn is_file_name(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(stem, extension)| {
        !stem.is_empty()
            && (1..=MAX_EXTENSION_CHARS).contains(&extension.len())
            && extension.starts_with(|c: char| c.is_ascii_alphabetic())
            && extension.chars().all(|c| c.is_ascii_alphanumeric())
    })
}

fn path_in(word: &str) -> Option<String> {
    let mut bare = word.trim_matches(WRAPPING);
    bare = bare.split_once("::").map_or(bare, |(path, _)| path);
    if let Some((path, rest)) = bare.split_once('(')
        && rest.starts_with(|c: char| c.is_ascii_digit())
    {
        bare = path;
    }
    let mut has_position = false;
    loop {
        bare = bare.trim_end_matches(':');
        match bare.rsplit_once(':') {
            Some((path, position))
                if !position.is_empty() && position.chars().all(|c| c.is_ascii_digit()) =>
            {
                has_position = true;
                bare = path;
            }
            _ => break,
        }
    }
    let is_relative = !bare.starts_with(['/', '~', '-', '.'])
        && !bare.contains("://")
        && bare
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_./@+-".contains(c))
        && bare.split('/').all(|part| !part.is_empty() && part != "..");
    let is_a_file = bare.rsplit('/').next().is_some_and(is_file_name);
    (is_relative
        && is_a_file
        && (has_position || bare.contains('/'))
        && bare.chars().count() <= MAX_PATH_CHARS)
        .then(|| bare.to_owned())
}

fn check_label(argv: &[String], place: &Place) -> String {
    let words: Vec<String> = argv
        .iter()
        .enumerate()
        .map(|(position, word)| {
            let word = place.without_local_names(word);
            match position {
                0 => word
                    .rsplit(['/', '\\'])
                    .next()
                    .unwrap_or_default()
                    .to_owned(),
                _ if is_machine_path(&word) => "<path>".to_owned(),
                _ => word,
            }
        })
        .collect();
    clip(
        &plain(&crate::shows::visible(&words.join(" "))),
        MAX_CHECK_CHARS,
    )
}

pub fn fingerprint(failure: &Failure) -> Option<Fingerprint> {
    let lines: Vec<String> = failure
        .output
        .lines()
        .map(|line| failure.place.without_local_names(&without_escapes(line)))
        .collect();
    let first = lines.iter().position(|line| names_an_error(line))?;
    let error = normalised(&lines[first]);
    let check = check_label(failure.check, &failure.place);
    if error.is_empty() || check.is_empty() {
        return None;
    }
    let path = lines[first..]
        .iter()
        .take(LINES_READ_FOR_THE_PATH)
        .find_map(|line| {
            plain(&crate::shows::visible(line))
                .split(' ')
                .find_map(path_in)
        });
    let key = hex::encode(Sha256::digest(
        serde_json::to_vec(&(VERSION, &check, &error, &path)).ok()?,
    ));
    Some(Fingerprint {
        key,
        check,
        error,
        path,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::made_up_value;
    use std::path::PathBuf;

    fn cargo_test() -> Vec<String> {
        ["/usr/bin/cargo", "test", "--workspace"]
            .map(String::from)
            .to_vec()
    }

    fn worktree(home: &str, task: u64) -> PathBuf {
        PathBuf::from(format!(
            "{home}/goblins/worktrees/source/task-{}",
            made_up_value(task, 32).to_lowercase()
        ))
    }

    fn panic_output(worktree: &Path, test: &str, line: u32, seconds: &str, host: &str) -> String {
        let root = worktree.display();
        format!(
            "\u{1b}[32m   Compiling\u{1b}[0m thiserror v1.0.{line}\n\
             \u{1b}[32m   Compiling\u{1b}[0m app v0.1.0 ({root})\n\
             2026-12-0{line}T10:1{line}:00Z runner@{host} started\n\
             test result: ok. {line} passed; 0 failed; 0 ignored; finished in {seconds}s\n\
             failures:\n\
             thread '{test}' panicked at {root}/src/auth.rs:{line}:9:\n\
             assertion failed: session.is_none()\n\
             error: test failed, to rerun pass `--lib`\n"
        )
    }

    fn of(check: &[String], output: &str, place: Place) -> Fingerprint {
        fingerprint(&Failure {
            check,
            output,
            place,
        })
        .expect("the output names an error")
    }

    #[test]
    fn two_quests_failing_the_same_way_share_a_fingerprint_and_a_different_failure_does_not() {
        let (first_tree, second_tree) = (
            worktree("/home/one/.local/state", 1),
            worktree("/Users/two/Library", 2),
        );
        let test = "tests::login_rejects_an_empty_password";
        let first = of(
            &cargo_test(),
            &panic_output(&first_tree, test, 4, "0.52", "machine-one"),
            Place {
                worktree: Some(&first_tree),
                quest: Some("fix-login-1"),
                machine: Some("machine-one"),
            },
        );
        let second = of(
            &[
                "/opt/homebrew/bin/cargo".into(),
                "test".into(),
                "--workspace".into(),
            ],
            &panic_output(&second_tree, test, 7, "12.08", "Machine-Two"),
            Place {
                worktree: Some(&second_tree),
                quest: Some("retry-signup-2"),
                machine: Some("machine-two.local"),
            },
        );
        let another_test = of(
            &cargo_test(),
            &panic_output(
                &first_tree,
                "tests::logout_clears_the_session",
                4,
                "0.52",
                "machine-one",
            ),
            Place {
                worktree: Some(&first_tree),
                quest: Some("fix-login-1"),
                machine: Some("machine-one"),
            },
        );
        let another_check = of(
            &["npm".into(), "test".into()],
            &panic_output(&first_tree, test, 4, "0.52", "machine-one"),
            Place {
                worktree: Some(&first_tree),
                quest: Some("fix-login-1"),
                machine: Some("machine-one"),
            },
        );

        assert_eq!(first, second);
        assert_eq!(first.check, "cargo test --workspace");
        assert_eq!(
            first.error,
            "thread 'tests::login_rejects_an_empty_password' panicked at src/auth.rs:N:N:"
        );
        assert_eq!(first.path.as_deref(), Some("src/auth.rs"));
        assert_eq!(first.key.len(), 64);
        assert_ne!(first.key, another_test.key);
        assert_ne!(first.key, another_check.key);
    }

    #[test]
    fn the_same_line_in_another_file_is_another_failure() {
        let output =
            |path: &str| format!("error: expected one of `;` or `}}`\n  --> {path}:12:5\n");

        let first = of(&cargo_test(), &output("src/lib.rs"), Place::default());
        let second = of(&cargo_test(), &output("src/main.rs"), Place::default());

        assert_eq!(first.error, second.error);
        assert_eq!(first.path.as_deref(), Some("src/lib.rs"));
        assert_ne!(first.key, second.key);
    }

    #[test]
    fn nothing_of_the_quest_the_clock_the_worktree_or_the_machine_reaches_the_fingerprint() {
        let tree = worktree("/home/one/.local/state", 3);
        let quest = "quest-0042";
        let output = format!(
            "[2026-12-09T08:15:42.123Z] ci@Build-Box pid 48213 quest {quest}\n\
             Error: connect refused in {}/services/api.ts(88,13) after 1532ms for {quest} on build-box\n\
             at /home/one/.cache/node/lib/net.js:1187:16 with id 9f8e7d6c5b4a\n",
            tree.display()
        );

        let found = of(
            &[
                "npm".into(),
                "run".into(),
                format!("--prefix={}", tree.display()),
                "test".into(),
            ],
            &output,
            Place {
                worktree: Some(&tree),
                quest: Some(quest),
                machine: Some("build-box.internal"),
            },
        );

        assert_eq!(
            found.error,
            "Error: connect refused in services/api.ts(N,N) after Nms for <quest> on <machine>"
        );
        assert_eq!(found.check, "npm run --prefix=. test");
        assert_eq!(found.path.as_deref(), Some("services/api.ts"));
        let kept = serde_json::to_string(&found).unwrap().to_lowercase();
        for local in [
            quest,
            "2026",
            "48213",
            "build-box",
            "/home/one",
            "task-",
            "1532",
        ] {
            assert!(!kept.contains(local), "{local} was kept in {kept}");
        }
    }

    #[test]
    fn a_path_outside_the_project_is_named_as_a_path_and_never_kept() {
        let found = of(
            &cargo_test(),
            "fatal: cannot open /home/one/.ssh/config and C:\\Users\\one\\notes.txt: permission denied\n",
            Place::default(),
        );

        assert_eq!(
            found.error,
            "fatal: cannot open <path> and <path> permission denied"
        );
        assert_eq!(found.path, None);
    }

    #[test]
    fn someone_elses_words_are_cleaned_and_clipped_before_they_are_kept() {
        let secret = made_up_value(7, 40);
        let output = format!(
            "error: the\u{202e} host\u{7} said password={secret} {}\n",
            "and more ".repeat(200)
        );

        let found = of(&cargo_test(), &output, Place::default());

        assert!(
            found
                .error
                .starts_with("error: the host said password=[redacted] and more")
        );
        assert!(!found.error.contains(&secret));
        assert!(found.error.contains("[redacted]"));
        assert!(found.error.chars().all(|c| !c.is_control()));
        assert!(found.error.chars().count() <= MAX_ERROR_CHARS + 3);
        assert!(found.error.ends_with("..."));
    }

    #[test]
    fn output_that_names_no_error_gives_no_fingerprint() {
        for output in [
            "",
            "test result: ok. 12 passed; 0 failed; 0 ignored\n",
            "   Compiling thiserror v1.0.50\n    Finished in 2.1s with no errors\n",
            "warning: unused variable `error`\n",
            "=========== FAILURES ===========\nfailures:\n",
        ] {
            assert_eq!(
                fingerprint(&Failure {
                    check: &cargo_test(),
                    output,
                    place: Place::default(),
                }),
                None,
                "{output:?}"
            );
        }
    }

    #[test]
    fn the_first_line_that_names_an_error_is_the_one_kept() {
        let cases = [
            (
                "running 3 tests\n--- FAIL: TestLogin (0.02s)\n    auth_test.go:41: got 200\nFAIL\n",
                "--- FAIL: TestLogin (N.Ns)",
                Some("auth_test.go"),
            ),
            (
                "collected 4 items\n>       assert login('a') is None\nE       AssertionError\ntests/test_api.py:12: AssertionError\n",
                "> assert login('a') is None",
                Some("tests/test_api.py"),
            ),
            (
                "FAILED tests/test_api.py::test_login - TypeError: bad operand\n",
                "FAILED tests/test_api.py::test_login - TypeError: bad operand",
                Some("tests/test_api.py"),
            ),
            (
                "ok\nUncaught TypeError: reader.read is not a function\n",
                "Uncaught TypeError: reader.read is not a function",
                None,
            ),
        ];

        for (output, error, path) in cases {
            let found = of(&cargo_test(), output, Place::default());
            assert_eq!(found.error, error);
            assert_eq!(found.path.as_deref(), path, "{output:?}");
        }
    }
}
