//! 「今回足した・変えたシナリオ」（仕様 21 章）と、形式チェックの結果の表示。
//!
//! 比べる相手は 2 通り。`sakka write` は起動の前に台本ディレクトリを写しておき（スナップショット）、
//! `sakka summary --since <ref>` は git の過去の時点を読む（daihon-core の `Project::at_git_rev`）。
//! 写しからの台本は `Project::load_v2_or_empty`（v2 でなければ空の台本）で読み、差分は daihon-core の `diff` が出す。

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use daihon_core::{ApprovalStatus, DiffEntry, DiffKind, MemSource, Project, approval_status, diff, render_diff};

use crate::context::{Kind, Workspace};

/// `root` の台本ディレクトリ（と `.daihon.toml`）のファイルをメモリに写す。
pub fn snapshot(root: &Path, script_dir: &str) -> MemSource {
    let mut mem = MemSource::default();
    let cfg = daihon_core::config::CONFIG_FILE;
    if let Ok(text) = fs::read_to_string(root.join(cfg)) {
        mem.insert(cfg, text);
    }
    collect(root, script_dir, &mut mem);
    mem
}

fn collect(root: &Path, rel_dir: &str, mem: &mut MemSource) {
    let Ok(entries) = fs::read_dir(root.join(rel_dir)) else { return };
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let rel = format!("{}/{name}", rel_dir.trim_end_matches('/'));
        let path = e.path();
        if path.is_dir() {
            collect(root, &rel, mem);
        } else if let Ok(text) = fs::read_to_string(&path) {
            mem.insert(rel, text);
        } else {
            // 文字列として読めないファイルも、変わったかどうかは分かるようにする。
            let bytes = fs::read(&path).unwrap_or_default();
            mem.insert(rel, format!("<binary {} bytes>", bytes.len()));
        }
    }
}

/// 差分のまとめ。
#[derive(Debug)]
pub struct Summary {
    pub entries: Vec<DiffEntry>,
    /// 足した・変えたペルソナ（承認が要る）。
    pub personas: Vec<String>,
    /// 比べる相手の時点で承認済みだったのに、中身が変わったペルソナ（`personas` の一部）。
    /// 知らせるだけで、書き換えを止めたり戻したりはしない。
    pub approved_changed: Vec<String>,
}

/// 今回の差分で足した・変えた・見送った・消したシナリオの id（`--json` の `changed_ids`）。
///
/// 差分の項目（daihon-core の [`DiffEntry`]）から作り、差分の文（`changes`）は読み解かない。
/// 並びは差分の項目の順で、同じ id は 1 回だけ。ペルソナと先行調査は入れない。
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ChangedIds {
    /// 今回の回で一覧に足したシナリオ。
    #[serde(default)]
    pub added: Vec<String>,
    /// 1 行の欄を変えた・詳細を書いた・チェックを足した／変えた／消した・見送りから戻したシナリオ。
    #[serde(default)]
    pub changed: Vec<String>,
    /// 見送りに移したシナリオ。
    #[serde(default)]
    pub declined: Vec<String>,
    /// 見送りを通さずに一覧から消したシナリオ。
    #[serde(default)]
    pub removed: Vec<String>,
}

impl ChangedIds {
    pub fn from_entries(entries: &[DiffEntry]) -> Self {
        let mut out = Self::default();
        for e in entries {
            let list = match e.kind {
                DiffKind::Added => &mut out.added,
                DiffKind::Changed | DiffKind::Detailed | DiffKind::StepsChanged | DiffKind::Revived => &mut out.changed,
                DiffKind::Declined => &mut out.declined,
                DiffKind::Removed => &mut out.removed,
                DiffKind::PersonaAdded | DiffKind::PersonaChanged | DiffKind::SpikeAdded | DiffKind::SpikeChanged => continue,
            };
            if !list.contains(&e.id) {
                list.push(e.id.clone());
            }
        }
        out
    }
}

/// 承認済みのペルソナが変わったことを知らせる行の印。
pub const APPROVED_CHANGED_MARK: &str = "承認済みのペルソナを変えた";

impl Summary {
    pub fn new(old: &Project, new: &Project) -> Self {
        let entries = diff(&old.script, &new.script);
        let personas = entries
            .iter()
            .filter(|e| matches!(e.kind, DiffKind::PersonaAdded | DiffKind::PersonaChanged))
            .map(|e| e.id.clone())
            .collect();
        // 承認済みかは、比べる相手の時点の台本（承認の記録を含む）で決める（daihon-core の approval_status）。
        let approved_changed = entries
            .iter()
            .filter(|e| e.kind == DiffKind::PersonaChanged)
            .filter(|e| approval_status(&old.script, &e.id) == ApprovalStatus::Approved)
            .map(|e| e.id.clone())
            .collect();
        Self { entries, personas, approved_changed }
    }

    /// 表示用の文（`label` は比べた相手。例: 「HEAD と比べて」）。
    pub fn render(&self, label: &str) -> String {
        let mut out = String::new();
        if self.entries.is_empty() {
            let _ = writeln!(out, "今回足した・変えたシナリオ: 変更なし（{label}）");
            return out;
        }
        let _ = writeln!(out, "今回足した・変えたシナリオ（{label}）:");
        out.push_str(&render_diff(&self.entries));
        out.push_str("読んでほしいのは、ペルソナの定義と、上のシナリオの 1 行までです。\n");
        for p in &self.personas {
            if self.approved_changed.contains(p) {
                let _ = writeln!(
                    out,
                    "{APPROVED_CHANGED_MARK}: {p}（承認済みだったペルソナの中身が変わり、承認が外れました。意図した変更か確かめ、読んで問題なければ `daihon approve persona {p}` で承認し直してください）"
                );
            } else {
                let _ = writeln!(out, "ペルソナ {p} を足した・変えたので、読んで問題なければ `daihon approve persona {p}` で承認してください。");
            }
        }
        out
    }
}

/// 形式チェックの結果を表示用の文にする。
pub fn render_validation(ws: &Workspace) -> String {
    let mut out = String::new();
    match (&ws.kind, &ws.project) {
        (Kind::None, _) | (_, None) => {
            let _ = writeln!(out, "形式チェック: 台本がありません（{}）", ws.root.display());
        }
        (kind, Some(p)) => {
            for issue in &p.report.issues {
                let _ = writeln!(out, "{issue}");
            }
            let _ = writeln!(
                out,
                "形式チェック（{}）: エラー {} 件、警告 {} 件",
                if *kind == Kind::V2 { "v2" } else { "v1" },
                p.report.errors(),
                p.report.warnings()
            );
        }
    }
    out
}

/// 写しと今を比べて、`state/` の中で変わったファイル（Sakka は書かない場所）。
pub fn state_changes(before: &MemSource, after: &MemSource, script_dir: &str) -> Vec<String> {
    let prefix = format!("{}/state/", script_dir.trim_end_matches('/'));
    let keys: BTreeSet<&String> = before.files.keys().chain(after.files.keys()).filter(|k| k.starts_with(&prefix)).collect();
    keys.into_iter().filter(|k| before.files.get(*k) != after.files.get(*k)).cloned().collect()
}

/// 人の記録の控え（daihon-core の [`daihon_core::human_log`]）の場所と、対話の前の長さ。
/// `sakka write` は対話の前にこれを控え、締めで [`split_human_records`] に渡す。
#[derive(Debug, Clone, Default)]
pub struct HumanLogMark {
    log: Option<std::path::PathBuf>,
    since: u64,
}

impl HumanLogMark {
    /// `root` を含む git の管理フォルダの控えの、いまの長さを控える（git の管理下にないときは控えなし）。
    pub fn capture(root: &Path) -> Self {
        let log = human_log_file(root);
        let since = log.as_deref().map(daihon_core::human_log::human_log_len).unwrap_or(0);
        Self { log, since }
    }
}

fn human_log_file(root: &Path) -> Option<std::path::PathBuf> {
    daihon_core::human_log::git_dir_for(root).map(|g| g.join(daihon_core::human_log::HUMAN_LOG_NAME))
}

/// 対話のあいだに変わった `state/` のファイル（`root` からの相対パス）を、人の記録（人の口が対話の
/// あいだに控えに足し、そのあと誰も書き換えていないもの）と、それ以外に分ける。見分けは控えだけで行い、
/// 記録の中身（`by: human` など）は見ない。戻り値は `(人の記録, それ以外)`。
pub fn split_human_records(root: &Path, mark: &HumanLogMark, changed: Vec<String>) -> (Vec<String>, Vec<String>) {
    // 対話の前は git の管理下になかったときは、控えの頭から数える。
    let (log, since) = match &mark.log {
        Some(log) => (Some(log.clone()), mark.since),
        None => (human_log_file(root), 0),
    };
    let Some(log) = log else { return (Vec::new(), changed) };
    let abs: Vec<std::path::PathBuf> = changed.iter().map(|c| root.join(c)).collect();
    let human: BTreeSet<std::path::PathBuf> = daihon_core::human_log::human_written(&log, since, &abs).into_iter().collect();
    changed.into_iter().zip(abs).fold((Vec::new(), Vec::new()), |(mut h, mut o), (rel, abs)| {
        if human.contains(&abs) { h.push(rel) } else { o.push(rel) }
        (h, o)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn summary_with(approved_changed: &[&str], personas: &[&str]) -> Summary {
        Summary {
            entries: vec![DiffEntry { kind: DiffKind::PersonaChanged, id: "x".into(), fields: vec![], checks: vec![], row: None, reason: None }],
            personas: personas.iter().map(|s| s.to_string()).collect(),
            approved_changed: approved_changed.iter().map(|s| s.to_string()).collect(),
        }
    }

    fn entry(kind: DiffKind, id: &str) -> DiffEntry {
        DiffEntry { kind, id: id.into(), fields: vec![], checks: vec![], row: None, reason: None }
    }

    #[test]
    fn changed_ids_sort_entries_by_kind_once_each_in_order() {
        let ids = ChangedIds::from_entries(&[
            entry(DiffKind::Added, "a2"),
            entry(DiffKind::Added, "a1"),
            entry(DiffKind::Changed, "c1"),
            entry(DiffKind::Detailed, "c1"),
            entry(DiffKind::StepsChanged, "c2"),
            entry(DiffKind::Revived, "c3"),
            entry(DiffKind::Declined, "d1"),
            entry(DiffKind::Removed, "r1"),
            entry(DiffKind::PersonaAdded, "solo-dev"),
            entry(DiffKind::PersonaChanged, "other-dev"),
            entry(DiffKind::SpikeAdded, "sp1"),
            entry(DiffKind::SpikeChanged, "sp2"),
        ]);
        assert_eq!(ids.added, ["a2", "a1"]);
        assert_eq!(ids.changed, ["c1", "c2", "c3"]);
        assert_eq!(ids.declined, ["d1"]);
        assert_eq!(ids.removed, ["r1"]);
        let json = serde_json::to_string(&ChangedIds::from_entries(&[])).unwrap();
        assert_eq!(json, r#"{"added":[],"changed":[],"declined":[],"removed":[]}"#);
    }

    #[test]
    fn approved_changed_gets_its_own_line_with_the_approve_command() {
        let out = summary_with(&["solo-dev"], &["solo-dev", "two-machine-dev"]).render("HEAD と比べて");
        let line = out.lines().find(|l| l.contains(APPROVED_CHANGED_MARK)).unwrap();
        assert!(line.contains("solo-dev") && line.contains("daihon approve persona solo-dev"), "{line}");
        assert!(!out.lines().any(|l| l.contains(APPROVED_CHANGED_MARK) && l.contains("two-machine-dev")), "{out}");
        assert!(out.contains("ペルソナ two-machine-dev を足した・変えた"), "{out}");
        assert!(!summary_with(&[], &["two-machine-dev"]).render("x").contains(APPROVED_CHANGED_MARK));
    }
}
