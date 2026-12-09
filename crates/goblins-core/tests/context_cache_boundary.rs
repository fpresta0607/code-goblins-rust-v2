use std::path::{Path, PathBuf};

const REDIS_WRITES: [&str; 30] = [
    "SET",
    "SETEX",
    "PSETEX",
    "SETNX",
    "SETRANGE",
    "MSET",
    "APPEND",
    "HSET",
    "HMSET",
    "HSETNX",
    "EVAL",
    "EVALSHA",
    "FCALL",
    "EXPIRE",
    "PEXPIRE",
    "PERSIST",
    "DEL",
    "UNLINK",
    "COPY",
    "RENAME",
    "RESTORE",
    "INCR",
    "LPUSH",
    "RPUSH",
    "SADD",
    "ZADD",
    "FT.CREATE",
    "FT.ALTER",
    "FT.DROPINDEX",
    "FLUSHALL",
];

const AUTHORITY_MODULES: [&str; 8] = [
    "gates.rs",
    "gates",
    "controller.rs",
    "resources.rs",
    "portfolio_queue.rs",
    "away.rs",
    "away",
    "harness/permission.rs",
];

const WORKER_LEDGER: [&str; 2] = ["worker_ledger.rs", "worker_ledger"];

const CACHE_OR_PACK: [&str; 7] = [
    "redis",
    "context::",
    "ContextPack",
    "ContextService",
    "context_packs_v1",
    "Orchestration",
    "semantic_index",
];

fn sources(root: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(directory) = pending.pop() {
        for entry in std::fs::read_dir(&directory).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

fn production_text(path: &Path) -> String {
    let text = std::fs::read_to_string(path).unwrap();
    let end = ["#[cfg(test)]", "#[cfg(all(test"]
        .iter()
        .filter_map(|marker| text.find(marker))
        .min()
        .unwrap_or(text.len());
    text[..end].to_owned()
}

fn named_commands(text: &str) -> Vec<String> {
    let mut names = Vec::new();
    for opening in ["cmd(\"", "Cmd::new().arg(\""] {
        let mut rest = text;
        while let Some(start) = rest.find(opening) {
            let after = &rest[start + opening.len()..];
            let end = after.find('"').unwrap();
            names.push(after[..end].to_ascii_uppercase());
            rest = &after[end..];
        }
    }
    names
}

fn crate_sources() -> Vec<PathBuf> {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut all = sources(&manifest.join("src"));
    all.extend(sources(&manifest.join("../goblinsd/src")));
    all
}

#[test]
fn only_redis_cache_writes_redis() {
    let mut writers = Vec::new();
    for path in crate_sources() {
        if path.ends_with("redis_cache.rs") {
            continue;
        }
        let text = production_text(&path);
        for name in named_commands(&text) {
            if REDIS_WRITES.contains(&name.as_str()) {
                writers.push(format!("{} sends {name}", path.display()));
            }
        }
        for builder in ["redis::pipe", "redis::Script", "Script::new"] {
            if text.contains(builder) {
                writers.push(format!("{} builds {builder}", path.display()));
            }
        }
    }
    assert!(
        writers.is_empty(),
        "only redis_cache.rs writes to Redis, through put_value, put_vectors and ensure_index, each with a TTL or a record: {writers:#?}"
    );
}

#[test]
fn only_redis_cache_builds_a_redis_command() {
    let mut builders = Vec::new();
    for path in crate_sources() {
        if path.ends_with("redis_cache.rs") {
            continue;
        }
        let text = production_text(&path);
        for builder in [
            "redis::cmd",
            "Cmd::new",
            "redis::Cmd",
            ".request::<",
            "query_async",
        ] {
            if text.contains(builder) {
                builders.push(format!("{} uses {builder}", path.display()));
            }
        }
    }
    assert!(
        builders.is_empty(),
        "only redis_cache.rs talks to Redis; every other module calls its typed reads and writes: {builders:#?}"
    );
}

#[test]
fn no_authority_module_reads_the_cache() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut readers = Vec::new();
    for module in AUTHORITY_MODULES.iter().chain(WORKER_LEDGER.iter()) {
        let path = source.join(module);
        let files = if path.is_dir() {
            sources(&path)
        } else {
            vec![path]
        };
        assert!(!files.is_empty(), "{module} has no source to check");
        for file in files {
            let text = std::fs::read_to_string(&file).unwrap();
            let lowered = text.to_ascii_lowercase();
            for word in CACHE_OR_PACK {
                let found = if word == "redis" {
                    lowered.contains(word)
                } else {
                    text.contains(word)
                };
                if found {
                    readers.push(format!("{} names {word}", file.display()));
                }
            }
        }
    }
    assert!(
        readers.is_empty(),
        "approvals, permissions and writer leases are decided from SQLite alone, never from the cache or a context pack: {readers:#?}"
    );
}
