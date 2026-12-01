//! 対象のリポジトリの台本を daihon-core で読み、プロンプトに入れる「今の台本の要約」を作る。
//!
//! 台本の形式は自前で解釈しない。読み込み・形式チェック・状態の導出はすべて daihon-core に任せる。

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use daihon_core::{
    CoreConfig, Detected, FsSource, Project, ScenarioEntry, SpikeStatus, Status, status_report, untriaged_findings,
};

/// 台本の有無と版。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// 台本がない。
    None,
    /// v1 の台本（`scenarios/*.md`）。
    V1,
    /// v2 の台本。
    V2,
}

/// 対象のリポジトリと、読み込んだ台本。
#[derive(Debug)]
pub struct Workspace {
    pub root: PathBuf,
    pub config: CoreConfig,
    pub has_config_file: bool,
    pub kind: Kind,
    pub project: Option<Project>,
}

impl Workspace {
    /// `root` の台本を、daihon-core の版の判定（仕様 9.2）に従って読む。
    pub fn open(root: &Path) -> Result<Self> {
        let root = root.canonicalize().with_context(|| format!("リポジトリが見つかりません: {}", root.display()))?;
        let src = FsSource::new(&root);
        let config = CoreConfig::load(&src);
        let has_config_file = root.join(daihon_core::config::CONFIG_FILE).is_file();
        let kind = match daihon_core::detect(&src, &config) {
            Detected::None => Kind::None,
            Detected::V1 { .. } => Kind::V1,
            Detected::V2 { .. } => Kind::V2,
        };
        let project = match kind {
            Kind::None => None,
            _ => Some(Project::open(&root).with_context(|| format!("台本を読めません: {}", root.display()))?),
        };
        Ok(Self { root, config, has_config_file, kind, project })
    }

    /// 台本ディレクトリ（v2）。台本がなければ、作る場所（`.daihon.toml` の `script_dir`）。
    pub fn script_dir(&self) -> String {
        match (&self.kind, &self.project) {
            (Kind::V2, Some(p)) => p.script.dir.clone(),
            _ => self.config.script_dir.clone(),
        }
    }

    /// v2 の台本（なければ `None`）。
    pub fn v2(&self) -> Option<&Project> {
        match self.kind {
            Kind::V2 => self.project.as_ref(),
            _ => None,
        }
    }

    /// `TODO(sakka)` の残り（形式チェックの `V2-CONTENT-TODO`）の数。
    pub fn todo_count(&self) -> usize {
        self.v2().map_or(0, |p| p.report.count("V2-CONTENT-TODO"))
    }

    /// 区切りのないチェック（`V2-CHECK-ARROW`。移行の直後に多い）の数。
    pub fn arrow_error_count(&self) -> usize {
        self.v2().map_or(0, |p| p.report.count("V2-CHECK-ARROW"))
    }
}

/// 一覧の行を仕様 14.2 の形で 1 行にする（表示用。読み込みは daihon-core が済ませている）。
pub fn row_line(e: &ScenarioEntry) -> String {
    let mut s = format!("- `{}`", e.id);
    if let Some(p) = e.priority {
        let _ = write!(s, " [{p}]");
    }
    for p in &e.personas {
        let _ = write!(s, " @{p}");
    }
    let _ = write!(s, ": {}", e.summary);
    s
}

/// 行の補助行（`risk`・`after`・`tags`・`reason`）。
pub fn row_sublines(e: &ScenarioEntry) -> Vec<String> {
    let join = |v: &[String]| v.join(", ");
    let mut out = Vec::new();
    if !e.risk.is_empty() {
        out.push(format!("  - risk: {}", join(&e.risk)));
    }
    if !e.after.is_empty() {
        out.push(format!("  - after: {}", e.after.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ")));
    }
    if !e.tags.is_empty() {
        out.push(format!("  - tags: {}", join(&e.tags)));
    }
    if let Some(r) = &e.reason {
        out.push(format!("  - reason: {r}"));
    }
    out
}

fn first_lines(text: &str, n: usize) -> String {
    text.lines().map(str::trim_end).filter(|l| !l.trim().is_empty()).take(n).collect::<Vec<_>>().join("\n  ")
}

const MAX_ISSUES: usize = 30;

/// プロンプトに入れる「今の台本の要約」（Markdown）。
pub fn render_summary(ws: &Workspace) -> String {
    let mut out = String::new();
    out.push_str("## 今の台本の要約\n\n");
    let _ = writeln!(out, "- リポジトリ: `{}`", ws.root.display());
    match ws.kind {
        Kind::None => {
            let _ = writeln!(
                out,
                "- 台本はまだありません。作る場所は `{}/`（{}）。",
                ws.script_dir(),
                if ws.has_config_file {
                    "`.daihon.toml` の `script_dir`"
                } else {
                    "`.daihon.toml` がないので既定の場所。`daihon init --v2` で `.daihon.toml` と雛形を作れる"
                }
            );
            return out;
        }
        Kind::V1 => {
            render_v1(ws, &mut out);
            return out;
        }
        Kind::V2 => {}
    }
    let Some(project) = ws.v2() else { return out };
    let script = &project.script;
    let report = status_report(script);

    let _ = writeln!(out, "- 台本ディレクトリ: `{}/`（v2）", script.dir);
    let _ = writeln!(out, "- 題名: {}", script.title());
    if let Some(spec) = &script.spec {
        let _ = writeln!(out, "- 目的: {}", first_lines(&spec.purpose, 4));
    }
    let _ = writeln!(
        out,
        "- 形式チェック: エラー {} 件、警告 {} 件",
        project.report.errors(),
        project.report.warnings()
    );
    for issue in project.report.issues.iter().take(MAX_ISSUES) {
        let _ = writeln!(out, "  - {issue}");
    }
    if project.report.issues.len() > MAX_ISSUES {
        let _ = writeln!(out, "  - ほか {} 件（`daihon validate` で全部見られる）", project.report.issues.len() - MAX_ISSUES);
    }

    out.push_str("\n### ペルソナ\n\n");
    if report.personas.is_empty() {
        out.push_str("- （まだいない）\n");
    }
    for p in &report.personas {
        let _ = writeln!(out, "- `@{}` {}（{}）", p.id, p.name, p.approval.label());
    }

    let active: Vec<&ScenarioEntry> = script.active_scenarios().collect();
    let declined: Vec<&ScenarioEntry> = script.scenarios.iter().filter(|s| s.declined).collect();
    let _ = writeln!(out, "\n### シナリオ一覧（稼働中 {} 本、見送り {} 本）\n", active.len(), declined.len());
    out.push_str("各行の下の「状態」は daihon-core が状態から導いたもの（台本には書かない）。\n\n");
    if active.is_empty() {
        out.push_str("- （稼働中のシナリオはまだない）\n");
    }
    let mut group: Option<&str> = None;
    for e in &active {
        if e.group.as_deref() != group {
            group = e.group.as_deref();
            if let Some(g) = group {
                let _ = writeln!(out, "\n#### {g}");
            }
        }
        let _ = writeln!(out, "{}", row_line(e));
        for l in row_sublines(e) {
            let _ = writeln!(out, "{l}");
        }
        let view = report.scenarios.iter().find(|v| v.id == e.id);
        let status = view.map_or(Status::Undetailed, |v| v.status);
        let mut note = format!("  - 状態: {}", status.label());
        if let Some(d) = &e.detail {
            let checks: usize = d.steps.iter().map(|s| s.checks.len()).sum();
            let _ = write!(note, "（詳細あり: 要件 {} 個、チェック {} 個）", d.requirements.len(), checks);
        }
        if let Some(v) = view
            && !v.blocked_by.is_empty()
        {
            let _ = write!(
                note,
                "、待ち: {}",
                v.blocked_by.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ")
            );
        }
        let _ = writeln!(out, "{note}");
    }
    if !declined.is_empty() {
        out.push_str("\n### 見送り\n\n");
        for e in &declined {
            let _ = writeln!(out, "{}", row_line(e));
            for l in row_sublines(e) {
                let _ = writeln!(out, "{l}");
            }
        }
    }

    out.push_str("\n### 先行調査\n\n");
    if report.spikes.is_empty() {
        out.push_str("- （なし）\n");
    }
    for s in &report.spikes {
        let mut line = format!("- `spike:{}` {}", s.id, s.status.label());
        if let Some(d) = &s.deadline {
            let _ = write!(line, "（期限 {d}{}）", if s.overdue { "、期限切れ" } else { "" });
        }
        if s.stale {
            line.push_str("（結果は定義の変更前のもの）");
        }
        let _ = write!(line, ": {}", s.question);
        let _ = writeln!(out, "{line}");
        if matches!(s.status, SpikeStatus::NoGo | SpikeStatus::Conditional) {
            out.push_str("  - **相談が要る**（代替案・範囲を縮める・見送りのどれにするか）\n");
            if let Some(c) = &s.conditions {
                let _ = writeln!(out, "  - 条件: {c}");
            }
            if let Some(st) = script.state.spikes.get(&s.id)
                && let Some(ev) = &st.current.evidence.summary
            {
                let _ = writeln!(out, "  - 根拠: {ev}");
            }
        }
        if !s.scenarios.is_empty() {
            let _ = writeln!(out, "  - 依存するシナリオ: {}", s.scenarios.join(", "));
        }
    }

    out.push_str("\n### 未仕分けの発見\n\n");
    let untriaged = untriaged_findings(script);
    if untriaged.is_empty() {
        out.push_str("- （なし）\n");
    }
    for f in untriaged {
        let target = f.scenario.as_deref().or(f.spike.as_deref()).unwrap_or("-");
        let from = serde_json::to_value(f.from).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default();
        let _ = writeln!(out, "- `{}` [{}] {}（from {from}）: {}", f.id, f.kind, target, f.summary);
    }

    render_virtual_gaps(script, &mut out);

    let todos: Vec<_> = project.report.issues.iter().filter(|i| i.code == "V2-CONTENT-TODO").collect();
    if !todos.is_empty() {
        out.push_str("\n### 残っている TODO(sakka)\n\n");
        for i in todos {
            let _ = writeln!(out, "- {}{}", i.path.as_deref().unwrap_or("?"), i.line.map(|l| format!(":{l}")).unwrap_or_default());
        }
    }
    out
}

/// 仮想テストの穴（仮想で通ったのに実機で落ちた記録。状態の `virtual_gaps`）のうち、仕分けの要るもの。
///
/// 穴は直したあとも消えないので、Sakka に渡した発見（`finding`）が `triage.md` で仕分け済みのものだけを除く。
fn render_virtual_gaps(script: &daihon_core::Script, out: &mut String) {
    out.push_str("\n### 仮想テストの穴（仕分けが要る）\n\n");
    let mut any = false;
    for (id, st) in &script.state.scenarios {
        for g in &st.virtual_gaps {
            let triaged = g.finding.as_ref().is_some_and(|f| script.triage.iter().any(|t| &t.finding == f));
            if triaged {
                continue;
            }
            any = true;
            let by = |b: daihon_core::state::By| serde_json::to_value(b).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default();
            let reason = g.real.summary.as_deref().unwrap_or("理由の記録なし");
            let _ = writeln!(
                out,
                "- `{id}`: 仮想では `{}` が通った（{}、{}）のに、実機の `{}` が落ちた（{}、{}）: {reason}",
                g.virtual_side.check,
                by(g.virtual_side.by),
                g.virtual_side.at,
                g.real.check,
                by(g.real.by),
                g.real.at,
            );
        }
    }
    if any {
        out.push_str("  - **相談が要る**: 仮想のチェックを実機に近づけて書き直すか、人の確認（`[manual]`）として残すか\n");
    } else {
        out.push_str("- （なし）\n");
    }
}

fn render_v1(ws: &Workspace, out: &mut String) {
    let Some(project) = &ws.project else { return };
    let _ = writeln!(out, "- v1 の台本があります: `{}/`（{} 本）", project.script.dir, project.script.scenarios.len());
    let _ = writeln!(out, "- v2 の台本はまだありません（v2 にするなら `daihon migrate`。人が実行する）。");
    out.push_str("\n### v1 のシナリオ\n\n");
    for e in &project.script.scenarios {
        let _ = writeln!(out, "{}", row_line(e));
    }
}
