//! 「今回足した・変えたシナリオ」（仕様 21 章）と、形式チェックの結果の表示。
//!
//! 比べる相手は 2 通り。`sakka write` は起動の前に台本ディレクトリを写しておき（スナップショット）、
//! `sakka summary --since <ref>` は git の過去の時点を読む。どちらもファイルを集めて daihon-core に渡すだけで、
//! 差分は daihon-core の `diff` が出す。

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, bail};
use daihon_core::{CoreConfig, DiffEntry, DiffKind, MemSource, Project, Version, diff, render_diff};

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

/// git の `rev` の時点の台本ディレクトリと `.daihon.toml` を読む。
///
/// daihon-core には git の過去の時点を読む口がない（`daihon diff` の CLI 側にある）ので、
/// 同じやり方の薄い関数をここに置く（ファイルを集めるだけで、形式は解釈しない）。
pub fn git_source_at(root: &Path, rev: &str, script_dir: &str) -> Result<MemSource> {
    let ls = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["ls-tree", "-r", "--name-only", rev, "--", script_dir, daihon_core::config::CONFIG_FILE])
        .output()
        .context("git を実行できません")?;
    if !ls.status.success() {
        bail!("git ls-tree {rev} に失敗しました: {}", String::from_utf8_lossy(&ls.stderr).trim());
    }
    let mut mem = MemSource::default();
    for path in String::from_utf8_lossy(&ls.stdout).lines() {
        let show = Command::new("git").arg("-C").arg(root).args(["show", &format!("{rev}:./{path}")]).output()?;
        if show.status.success() {
            mem.insert(path.to_string(), String::from_utf8_lossy(&show.stdout).into_owned());
        }
    }
    Ok(mem)
}

/// 中身のない v2 の台本（比べる相手に台本がなかったとき）。
pub fn empty_project(dir: &str) -> Project {
    let mut mem = MemSource::default();
    mem.insert(format!("{dir}/spec.md"), "---\ndaihon: 2\nproject: empty\n---\n\n## 目的\n-\n");
    mem.insert(format!("{dir}/scenarios.md"), "## シナリオ\n");
    Project::load_v2(&mem, &CoreConfig { script_dir: dir.to_string(), ..CoreConfig::default() }, dir)
}

/// 写しから比べる相手の台本を作る（v2 でなければ空の台本）。
pub fn old_project(mem: &MemSource, dir: &str) -> Project {
    match Project::load(mem) {
        Ok(p) if p.version() == Version::V2 => p,
        _ => empty_project(dir),
    }
}

/// 差分のまとめ。
#[derive(Debug)]
pub struct Summary {
    pub entries: Vec<DiffEntry>,
    /// 足した・変えたペルソナ（承認が要る）。
    pub personas: Vec<String>,
}

impl Summary {
    pub fn new(old: &Project, new: &Project) -> Self {
        let entries = diff(&old.script, &new.script);
        let personas = entries
            .iter()
            .filter(|e| matches!(e.kind, DiffKind::PersonaAdded | DiffKind::PersonaChanged))
            .map(|e| e.id.clone())
            .collect();
        Self { entries, personas }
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
            let _ = writeln!(out, "ペルソナ {p} を足した・変えたので、読んで問題なければ `daihon approve persona {p}` で承認してください。");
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
