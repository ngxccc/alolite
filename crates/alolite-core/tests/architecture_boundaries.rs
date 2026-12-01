use std::fs;
use std::path::Path;

const FORBIDDEN_STORE_BYPASSES: &[&str] = &[
    "MessageStore::open",
    "db_path_for_account",
    "load_threads_cache",
    "save_threads_cache",
    "persist_thread_snapshot(",
    "persist_account_threads_with_poll_state",
    "persist_resolved_thread_names",
    "commit_mobile_backup_to_store",
    "commit_sync_v2_messages_to_store",
    "commit_phone_sync_to_store",
    "preload_account_history(",
    "oldest_message_id(",
    "alolite_core::storage::",
];

fn check_no_direct_storage_bypass(path: &Path, source: &str) -> Vec<String> {
    let mut violations = Vec::new();
    for (idx, line) in source.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.starts_with("//") {
            continue;
        }
        if trimmed.starts_with("#[cfg(test)]") {
            break;
        }
        for forbidden in FORBIDDEN_STORE_BYPASSES {
            if trimmed.contains(forbidden) {
                violations.push(format!(
                    "{}:{}: direct `{forbidden}` bypasses `StoreHandle` (use `self.store` / `StoreHandle` instead)",
                    path.display(),
                    idx + 1
                ));
            }
        }
    }
    violations
}

#[test]
fn core_engine_and_cli_must_not_bypass_store_handle() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let engine_dir = manifest_dir.join("src/core/engine");
    let mut violations = Vec::new();

    for entry in fs::read_dir(&engine_dir).expect("read src/core/engine") {
        let path = entry.expect("dir entry").path();
        if path.extension().and_then(|s| s.to_str()) != Some("rs") {
            continue;
        }
        let fname = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
        if fname == "store_handle.rs" || fname == "tests.rs" {
            continue;
        }
        let src = fs::read_to_string(&path).expect("read engine file");
        violations.extend(check_no_direct_storage_bypass(&path, &src));
    }

    let cli_main = manifest_dir.join("../alolite-cli/src/main.rs");
    let cli_src = fs::read_to_string(&cli_main).expect("read alolite-cli/src/main.rs");
    violations.extend(check_no_direct_storage_bypass(&cli_main, &cli_src));

    assert!(
        violations.is_empty(),
        "StoreHandle boundary violations detected:\n{}",
        violations.join("\n")
    );
}

#[test]
fn boundary_check_catches_historical_threads_bypass() {
    let sample = "let db = db_path_for_account(&uin);\nlet _ = MessageStore::open(&db);\n";
    let hits = check_no_direct_storage_bypass(Path::new("threads.rs"), sample);
    assert_eq!(hits.len(), 2);
}
