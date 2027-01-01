//! What a verb recorded of its remote requests: the store `ONEVCS_USAGE_DIR` names, read back.

use std::path::{Path, PathBuf};

use serde_json::Value;

/// Every record the store at `root` holds, in the order it was written.
pub fn records(root: &Path) -> Vec<Value> {
    fn files(directory: &Path, into: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(directory) else {
            return;
        };
        for entry in entries {
            let path = entry.expect("an entry").path();
            if path.is_dir() {
                files(&path, into);
            } else {
                into.push(path);
            }
        }
    }
    let mut paths = Vec::new();
    files(&root.join("records"), &mut paths);
    paths.sort();
    paths
        .iter()
        .flat_map(|path| {
            std::fs::read_to_string(path)
                .expect("a plain record file")
                .lines()
                .map(|line| serde_json::from_str::<Value>(line).expect("a JSON record"))
                .collect::<Vec<_>>()
        })
        .collect()
}
