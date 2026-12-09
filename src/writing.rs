//! Sakka が台本を書いているあいだ、リポジトリに「書いている」印を置き、終わったら消す。
//!
//! 印は `.kantoku/sakka-writing.json`（`pid`・`command`・`started_at`）。
//! 台本を書くコマンド（`write`・`add`・`consult`・`brief`・`answer`）が、エージェントを起動する前に置き、
//! 終わるときに終了コードによらず消す。デーモン（`kantoku daemon`）はこれを読んで、次の修正ループを待つ。
//!
//! - 印は一時ファイルに書いてから名前を変えて置く（読む側が書きかけを読まない）。
//! - 消すのは、印の `pid` が自分のプロセス番号のときだけ（ほかの `sakka` が置き直した印は消さない）。
//! - 印のファイルは Sakka の自動の commit に入らない（commit は台本のフォルダだけを入れる）。

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

/// 印のファイル（リポジトリのルートからの相対パス）。
pub const WRITING_FILE: &str = ".kantoku/sakka-writing.json";

/// 印の中身。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Writing {
    pub pid: u32,
    pub command: String,
    pub started_at: String,
}

/// 置いた印。落とす（drop する）と、印の `pid` が自分のときだけ消す。
#[derive(Debug)]
pub struct Guard {
    path: PathBuf,
    pid: u32,
}

/// `root` に印を置く（`command` は `write`・`add`・`consult`・`brief`・`answer` のどれか）。
pub fn begin(root: &Path, command: &str) -> Result<Guard> {
    let mark = Writing { pid: std::process::id(), command: command.to_string(), started_at: crate::brief::now_rfc3339() };
    put(root, &mark)
}

fn put(root: &Path, mark: &Writing) -> Result<Guard> {
    let path = root.join(WRITING_FILE);
    let dir = path.parent().expect("印のファイルには親のフォルダがある");
    std::fs::create_dir_all(dir).with_context(|| format!("{} を作れません", dir.display()))?;
    let tmp = dir.join(format!(".sakka-writing.json.{}.tmp", mark.pid));
    let body = serde_json::to_string(mark)? + "\n";
    std::fs::write(&tmp, body).with_context(|| format!("{} に書けません", tmp.display()))?;
    if let Err(e) = std::fs::rename(&tmp, &path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e).with_context(|| format!("{} を置けません", path.display()));
    }
    Ok(Guard { path, pid: mark.pid })
}

/// `root` の印を読む（無い・読めないときは `None`）。
pub fn read(root: &Path) -> Option<Writing> {
    let text = std::fs::read_to_string(root.join(WRITING_FILE)).ok()?;
    serde_json::from_str(&text).ok()
}

impl Drop for Guard {
    fn drop(&mut self) {
        let Ok(text) = std::fs::read_to_string(&self.path) else { return };
        let Ok(mark) = serde_json::from_str::<Writing>(&text) else { return };
        if mark.pid == self.pid {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn begin_puts_mark_and_drop_removes_it() {
        let d = tempfile::tempdir().unwrap();
        let g = begin(d.path(), "brief").unwrap();
        let m = read(d.path()).unwrap();
        assert_eq!(m.pid, std::process::id());
        assert_eq!(m.command, "brief");
        assert!(!m.started_at.is_empty());
        // 一時ファイルは残らない。
        let names: Vec<_> = std::fs::read_dir(d.path().join(".kantoku")).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(names, vec![std::ffi::OsString::from("sakka-writing.json")]);
        drop(g);
        assert!(!d.path().join(WRITING_FILE).exists());
    }

    #[test]
    fn drop_keeps_mark_replaced_by_another_process() {
        let d = tempfile::tempdir().unwrap();
        let g = begin(d.path(), "write").unwrap();
        let other = r#"{"pid":4242,"command":"brief","started_at":"2026-12-09T10:00:00+09:00"}"#;
        std::fs::write(d.path().join(WRITING_FILE), other).unwrap();
        drop(g);
        assert_eq!(std::fs::read_to_string(d.path().join(WRITING_FILE)).unwrap(), other);
    }

    #[test]
    fn drop_without_file_is_fine() {
        let d = tempfile::tempdir().unwrap();
        let g = begin(d.path(), "add").unwrap();
        std::fs::remove_file(d.path().join(WRITING_FILE)).unwrap();
        drop(g);
        assert!(!d.path().join(WRITING_FILE).exists());
    }
}
