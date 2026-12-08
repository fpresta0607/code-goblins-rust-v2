use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

const EXPOSURE: &str = ".reveal_to_store_or_child(";

const PLACES_A_SECRET_IS_HANDED_OVER: [(&str, usize); 4] = [
    ("goblins-core/src/child_process.rs", 1),
    ("goblins-core/src/secrets/encrypted_file.rs", 1),
    ("goblins-core/src/secrets/keychain.rs", 1),
    ("goblins-core/src/secrets/secret_service.rs", 1),
];

fn rust_files(directory: &Path, files: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(directory).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, files);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            files.push(path);
        }
    }
}

#[test]
fn a_secret_value_is_read_only_where_it_enters_a_child_or_the_keychain() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut found = BTreeMap::new();
    for entry in fs::read_dir(crates).unwrap() {
        let source = entry.unwrap().path().join("src");
        if !source.is_dir() {
            continue;
        }
        let mut files = Vec::new();
        rust_files(&source, &mut files);
        for file in files {
            let count = fs::read_to_string(&file)
                .unwrap()
                .matches(EXPOSURE)
                .count();
            if count > 0 {
                let name = file
                    .strip_prefix(crates)
                    .unwrap()
                    .to_str()
                    .unwrap()
                    .replace('\\', "/");
                found.insert(name, count);
            }
        }
    }
    let expected: BTreeMap<String, usize> = PLACES_A_SECRET_IS_HANDED_OVER
        .into_iter()
        .map(|(name, count)| (name.to_owned(), count))
        .collect();

    assert_eq!(
        found, expected,
        "a secret value may be read only where it enters a child environment or a keychain"
    );
}
