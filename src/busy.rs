//! デーモン（`kantoku daemon`）が修正ループを回しているかを、リポジトリに置かれた印で知る。
//!
//! 印は `.kantoku/auto-fix-running.json`（`pid`・`scenario`・`started_at`・`ends_by`）。
//! Sakka は `kantoku` を呼ばず、このファイルを読み、`pid` のプロセスが動いているかだけを確かめる。
//! ファイルが無い・読めない・`pid` のプロセスが動いていない（古い印）ときは、回していないとみなす。

use std::path::Path;
use std::process::{Command, Stdio};

use serde::{Deserialize, Serialize};

/// 印のファイル（リポジトリのルートからの相対パス）。
pub const RUNNING_FILE: &str = ".kantoku/auto-fix-running.json";

/// 回しているあいだに台本を書くコマンドを断るときの終了コード（EX_TEMPFAIL）。
pub const EXIT_BUSY: u8 = 75;

/// 印の中身。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Running {
    pub pid: u32,
    #[serde(default)]
    pub scenario: String,
    #[serde(default)]
    pub started_at: String,
    #[serde(default)]
    pub ends_by: String,
}

impl Running {
    /// 断るときの理由（人が読む 1 行）。
    pub fn message(&self) -> String {
        let scenario = if self.scenario.is_empty() { "（不明）" } else { &self.scenario };
        let ends_by = if self.ends_by.is_empty() { "（不明）" } else { &self.ends_by };
        format!(
            "デーモンが修正ループを回しているので、台本を書き始めません（シナリオ: {scenario}、終わる見込み: {ends_by}、印: {RUNNING_FILE}）。終わってから打ち直してください"
        )
    }

    /// `--json` の `busy` に入れる形。
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "scenario": self.scenario,
            "ends_by": self.ends_by,
            "started_at": self.started_at,
            "pid": self.pid,
        })
    }
}

/// 印を読み、`pid` のプロセスが動いていれば中身を返す。
pub fn running(root: &Path) -> Option<Running> {
    running_with(root, pid_alive)
}

/// `running` の、プロセスが動いているかの確かめ方を差し替えられる形（テスト用）。
pub fn running_with(root: &Path, alive: impl Fn(u32) -> bool) -> Option<Running> {
    let text = std::fs::read_to_string(root.join(RUNNING_FILE)).ok()?;
    let mark: Running = serde_json::from_str(&text).ok()?;
    if mark.pid == 0 || !alive(mark.pid) {
        return None;
    }
    Some(mark)
}

/// `kill -0 <pid>` でプロセスが動いているかを確かめる。
fn pid_alive(pid: u32) -> bool {
    Command::new("kill")
        .args(["-0", &pid.to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(dir: &Path, body: &str) {
        std::fs::create_dir_all(dir.join(".kantoku")).unwrap();
        std::fs::write(dir.join(RUNNING_FILE), body).unwrap();
    }

    const MARK: &str = r#"{"pid":4242,"scenario":"session-handoff","started_at":"2026-12-06T23:00:00+09:00","ends_by":"2026-12-06T23:59:00+09:00"}"#;

    #[test]
    fn no_file_is_not_busy() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(running_with(d.path(), |_| true), None);
    }

    #[test]
    fn unreadable_file_is_not_busy() {
        let d = tempfile::tempdir().unwrap();
        put(d.path(), "not json");
        assert_eq!(running_with(d.path(), |_| true), None);
    }

    #[test]
    fn dead_pid_is_not_busy() {
        let d = tempfile::tempdir().unwrap();
        put(d.path(), MARK);
        assert_eq!(running_with(d.path(), |_| false), None);
    }

    #[test]
    fn live_pid_is_busy() {
        let d = tempfile::tempdir().unwrap();
        put(d.path(), MARK);
        let r = running_with(d.path(), |p| p == 4242).unwrap();
        assert_eq!(r.scenario, "session-handoff");
        assert!(r.message().contains("session-handoff"));
        assert!(r.message().contains("23:59"));
        assert_eq!(r.to_json()["ends_by"], "2026-12-06T23:59:00+09:00");
    }

    #[test]
    fn own_process_is_alive() {
        assert!(pid_alive(std::process::id()));
    }
}
