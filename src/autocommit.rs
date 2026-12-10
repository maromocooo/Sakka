//! 書き終えたあとに、台本の中身の変更だけを自動で commit する（sakka-auto-commit）。
//!
//! - 台本のあるフォルダ（`.daihon.toml` のあるフォルダ）が git の管理下にない、または親のリポジトリで
//!   無視されているときは、そのフォルダで `git init` する。
//! - commit に入るのは台本ディレクトリの中身だけ（`state/` は入れない）。`.daihon.toml` は、その回に
//!   Sakka が新しく作ったときだけ入れる。
//! - 台本のあるフォルダの `.gitignore`（台本の準備で `.daihon/` が足される）は、対話の前に無かったか、
//!   あっても commit していない変更が無かったときだけ入れる（利用者の変更は commit しない。write-no-leftovers）。
//! - エージェントが `git add` していても、ほかのファイルは入らないように、一時的な index で commit を作る。
//!   ふだんの index は、commit したファイルだけを HEAD にそろえる（ほかの `git add` 済みのものはそのまま）。
//! - 名義は git の設定のまま。名前かメールがなければ commit しない。push はしない。
//!
//! git は外部コマンドで呼ぶ。台本の形式は自前で解釈せず、差分は daihon-core の `diff` を使う。

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use anyhow::{Context, Result, bail};
use daihon_core::{DiffKind, MemSource, Project, diff, render_diff};

/// commit の 1 行目の頭。`sakka summary` はこれで Sakka の commit を見分ける。
pub const SUBJECT_PREFIX: &str = "sakka:";

/// 1 行目に並べる id の数の上限。
const MAX_IDS: usize = 8;

/// 対話の前に覚えておくこと。
#[derive(Debug)]
pub struct Before {
    /// 対話の前から `.daihon.toml` があったか（なかったのに対話のあとにあれば、Sakka が作ったもの。r10）。
    pub config_existed: bool,
    /// 台本ディレクトリと `.daihon.toml` の写し（今回足した・変えたものを出す・commit の 1 行目の並びに使う）。
    pub snapshot: MemSource,
    /// `.gitignore` を commit に入れてよいか（対話の前に無かったか、commit していない変更が無かった）。
    pub gitignore_clean: bool,
}

impl Before {
    pub fn capture(root: &Path, script_dir: &str) -> Self {
        Self {
            config_existed: root.join(daihon_core::config::CONFIG_FILE).exists(),
            snapshot: crate::summary::snapshot(root, script_dir),
            gitignore_clean: gitignore_clean(root),
        }
    }
}

/// 無視の設定のファイルの名前。
pub const GITIGNORE: &str = ".gitignore";

/// `root` の `.gitignore` に、commit していない変更が無いか（ファイルが無ければ `true`）。
///
/// 追跡していない `.gitignore`・HEAD や index と違う `.gitignore`・git の管理下にないフォルダの `.gitignore` は、
/// 利用者の変更とみなして `false`。
fn gitignore_clean(root: &Path) -> bool {
    if !root.join(GITIGNORE).exists() {
        return true;
    }
    let Ok(RepoState::Tracked { .. }) = find_repo(root) else { return false };
    let Ok(out) = git(root).args(["status", "--porcelain", "--untracked-files=all", "--", GITIGNORE]).output() else {
        return false;
    };
    out.status.success() && out.stdout.is_empty() && is_tracked(root, GITIGNORE)
}

/// `rel`（`root` からの相対）が index で追跡されているか。
fn is_tracked(root: &Path, rel: &str) -> bool {
    git(root)
        .args(["ls-files", "--error-unmatch", "--"])
        .arg(rel)
        .output()
        .is_ok_and(|o| o.status.success())
}

/// `rel`（`root` からの相対）が git で無視されているか。
fn is_ignored(root: &Path, rel: &str) -> bool {
    git(root).args(["check-ignore", "-q", "--"]).arg(rel).status().is_ok_and(|s| s.success())
}

/// Sakka のスキルのフォルダ（`sakka install` の置き場所）。
pub const SKILL_DIRS: [&str; 2] = [".claude/skills/sakka", ".agents/skills/sakka"];

/// 締めの 1 行: Sakka のスキルのフォルダが、git で追跡も無視もされていなければ、どうするかを知らせる。
///
/// 追跡していない（無視もされていない）ファイルが 1 つでもあるフォルダだけを出す。
/// commit 済みか、`.gitignore` で無視されていれば出さない。台本のフォルダが git の管理下になければ出さない。
pub fn skill_dir_notices(root: &Path) -> Vec<String> {
    if !matches!(find_repo(root), Ok(RepoState::Tracked { .. })) {
        return Vec::new();
    }
    let mut out = Vec::new();
    for dir in SKILL_DIRS {
        if !root.join(dir).is_dir() {
            continue;
        }
        let Ok(st) = git(root).args(["status", "--porcelain", "--untracked-files=all", "--"]).arg(dir).output() else {
            continue;
        };
        if st.status.success() && String::from_utf8_lossy(&st.stdout).lines().any(|l| l.starts_with("??")) {
            out.push(format!(
                "Sakka のスキルのフォルダ {dir}/ は、まだ git で追跡も無視もされていません。チームで同じスキルを使うなら commit し、各自で入れるなら .gitignore に足してください。"
            ));
        }
    }
    out
}

/// commit しなかった理由（commit の前に分かるもの）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Skip {
    /// `--no-commit` が付いていた。
    NoCommitFlag,
    /// 形式チェックにエラーがある。
    ValidationErrors,
    /// エージェントが正常に終わらなかった。
    AgentFailed,
    /// 1 回きりの既定の起動で、エージェントが指示のファイルを読み落とした（印がそろわない）。
    ReadMissed,
}

impl Skip {
    pub fn message(self) -> &'static str {
        match self {
            Skip::NoCommitFlag => "--no-commit が付いているので、commit しませんでした。",
            Skip::ValidationErrors => {
                "形式チェックにエラーがあるので、commit しませんでした（直してから、もう一度 Sakka で書くと commit されます）。"
            }
            Skip::AgentFailed => "エージェントが正常に終わらなかったので、commit しませんでした（変更はファイルに残っています）。",
            Skip::ReadMissed => "エージェントが指示のファイルを読み落としたので、commit しませんでした（変更はファイルに残っています）。",
        }
    }
}

/// commit を試した結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Committed { short: String, subject: String },
    /// 台本の中身が HEAD から変わっていない（空の commit は作らない）。
    Unchanged,
    /// git の名前かメールが設定されていない。
    NoIdentity { missing: Vec<&'static str> },
}

/// commit したリポジトリと結果。
#[derive(Debug, Clone)]
pub struct Report {
    /// このフォルダで `git init` したか。
    pub initialized: bool,
    pub repo_top: PathBuf,
    pub outcome: Outcome,
}

impl Report {
    /// 締めに出す文。
    pub fn render(&self) -> String {
        let mut out = String::new();
        if self.initialized {
            let _ = writeln!(out, "台本のフォルダが git の管理下になかったので、そこで git を始めました（git init）。");
        }
        match &self.outcome {
            Outcome::Committed { short, subject } => {
                let _ = writeln!(out, "台本の変更を commit しました: {short} {subject}（push はしていません）");
            }
            Outcome::Unchanged => {
                out.push_str("台本の中身が前の commit から変わっていないので、commit しませんでした。\n");
            }
            Outcome::NoIdentity { missing } => {
                let _ = writeln!(
                    out,
                    "git の{}が設定されていないので、commit しませんでした。次のように設定してから、もう一度 Sakka で書くと commit されます:",
                    missing.join("と")
                );
                out.push_str("  git config user.name \"あなたの名前\"\n");
                out.push_str("  git config user.email \"you@example.com\"\n");
                out.push_str("  （ほかのリポジトリでも使うなら --global を付けます）\n");
            }
        }
        out
    }
}

/// 台本のフォルダから見た git のリポジトリ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RepoState {
    /// git の管理下（`top` はリポジトリのルート、`prefix` は台本のフォルダの `top` からの相対。`""` か `a/b/`）。
    Tracked { top: PathBuf, prefix: String },
    /// git の管理下にない。
    NotARepo,
    /// 親のリポジトリ（`parent`）で無視されている。
    IgnoredByParent { parent: PathBuf },
}

fn git(dir: &Path) -> Command {
    let mut c = Command::new("git");
    c.arg("-C").arg(dir);
    c
}

fn run(mut cmd: Command, what: &str) -> Result<Output> {
    let out = cmd.output().with_context(|| format!("git を実行できません（{what}）"))?;
    if !out.status.success() {
        bail!("{what} に失敗しました: {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(out)
}

fn stdout_line(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// `root`（正規化済み）が属するリポジトリを調べる（何も作らない）。
pub fn find_repo(root: &Path) -> Result<RepoState> {
    let out = git(root)
        .args(["rev-parse", "--show-toplevel"])
        .output()
        .context("git を実行できません（git rev-parse）")?;
    if !out.status.success() {
        return Ok(RepoState::NotARepo);
    }
    let top = PathBuf::from(stdout_line(&out));
    let top = top.canonicalize().unwrap_or(top);
    let Ok(rel) = root.strip_prefix(&top) else {
        return Ok(RepoState::NotARepo);
    };
    if rel.as_os_str().is_empty() {
        return Ok(RepoState::Tracked { top, prefix: String::new() });
    }
    let rel = rel.to_string_lossy().replace('\\', "/");
    let ignored = git(&top)
        .args(["check-ignore", "-q", "--"])
        .arg(format!("{rel}/"))
        .status()
        .context("git を実行できません（git check-ignore）")?;
    if ignored.success() {
        return Ok(RepoState::IgnoredByParent { parent: top });
    }
    Ok(RepoState::Tracked { top, prefix: format!("{rel}/") })
}

/// 台本のフォルダのリポジトリ。なければ（親で無視されていれば）そのフォルダで `git init` する。
/// 戻り値は（ルート、台本のフォルダの相対、init したか）。
fn ensure_repo(root: &Path) -> Result<(PathBuf, String, bool)> {
    match find_repo(root)? {
        RepoState::Tracked { top, prefix } => Ok((top, prefix, false)),
        RepoState::NotARepo | RepoState::IgnoredByParent { .. } => {
            let mut c = git(root);
            c.args(["init", "-q"]);
            run(c, "git init")?;
            Ok((root.to_path_buf(), String::new(), true))
        }
    }
}

fn config_value(top: &Path, key: &str) -> Option<String> {
    let out = git(top).args(["config", "--get", key]).output().ok()?;
    let v = stdout_line(&out);
    (out.status.success() && !v.is_empty()).then_some(v)
}

fn env_set(key: &str) -> bool {
    std::env::var_os(key).is_some_and(|v| !v.is_empty())
}

/// git の名義のうち、足りないもの（「名前」「メール」）。
fn missing_identity(top: &Path) -> Vec<&'static str> {
    let mut missing = Vec::new();
    if config_value(top, "user.name").is_none() && !(env_set("GIT_AUTHOR_NAME") && env_set("GIT_COMMITTER_NAME")) {
        missing.push("名前");
    }
    if config_value(top, "user.email").is_none()
        && !(env_set("GIT_AUTHOR_EMAIL") && env_set("GIT_COMMITTER_EMAIL"))
        && !env_set("EMAIL")
    {
        missing.push("メール");
    }
    missing
}

fn entry_id(e: &daihon_core::DiffEntry) -> String {
    match e.kind {
        DiffKind::PersonaAdded | DiffKind::PersonaChanged => format!("@{}", e.id),
        DiffKind::SpikeAdded | DiffKind::SpikeChanged => format!("spike:{}", e.id),
        _ => e.id.clone(),
    }
}

/// commit のメッセージ（1 行目と本文）。HEAD の台本（`old`）と今の台本を比べて作る。
///
/// `session_old` は対話の前の台本。1 行目には、この回に足した・変えた id を先に並べる
/// （はじめての commit では台本の全部が「足した」になるので、上限で切れても今回の id が残るように）。
pub fn message(old: &Project, new: &Project, session_old: Option<&Project>, mode: &str) -> (String, String) {
    let entries = diff(&old.script, &new.script);
    let mut ids: Vec<String> = Vec::new();
    let session: Vec<String> = session_old.map(|s| diff(&s.script, &new.script).iter().map(entry_id).collect()).unwrap_or_default();
    for id in session.into_iter().chain(entries.iter().map(entry_id)) {
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    let subject = if ids.is_empty() {
        format!("{SUBJECT_PREFIX} 台本の中身を更新（{mode}）")
    } else {
        let mut list = ids.iter().take(MAX_IDS).cloned().collect::<Vec<_>>().join(", ");
        if ids.len() > MAX_IDS {
            let _ = write!(list, " ほか {} 件", ids.len() - MAX_IDS);
        }
        format!("{SUBJECT_PREFIX} {list}（{mode}）")
    };
    (subject, render_diff(&entries))
}

/// 一時的な index のファイル。終わったら消す。
struct TempIndex(PathBuf);

impl Drop for TempIndex {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// 台本の中身の変更だけを commit する。
///
/// `root` は台本のあるフォルダ（正規化済み）、`script_dir` は台本ディレクトリ（`root` からの相対）、
/// `new` は今の台本、`session_old` は対話の前の台本（メッセージの id の並びに使う）、
/// `include_config` は `.daihon.toml` を入れるか（その回に Sakka が作ったときだけ）、
/// `include_gitignore` は `.gitignore` を入れるか（対話の前に、commit していない変更が無かったときだけ）。
pub fn commit(
    root: &Path,
    script_dir: &str,
    new: &Project,
    session_old: Option<&Project>,
    include_config: bool,
    include_gitignore: bool,
    mode: &str,
) -> Result<Report> {
    let (top, prefix, initialized) = ensure_repo(root)?;
    let report = |outcome| Report { initialized, repo_top: top.clone(), outcome };

    let missing = missing_identity(&top);
    if !missing.is_empty() {
        return Ok(report(Outcome::NoIdentity { missing }));
    }

    let has_head = git(&top)
        .args(["rev-parse", "-q", "--verify", "HEAD^{commit}"])
        .output()
        .context("git を実行できません（git rev-parse HEAD）")?
        .status
        .success();

    let git_dir = PathBuf::from(stdout_line(&run(
        {
            let mut c = git(&top);
            c.args(["rev-parse", "--absolute-git-dir"]);
            c
        },
        "git rev-parse --absolute-git-dir",
    )?));
    let index = TempIndex(git_dir.join(format!("sakka-index-{}", std::process::id())));
    let with_index = |args: &[&str]| {
        let mut c = git(&top);
        c.env("GIT_INDEX_FILE", &index.0);
        for a in args {
            c.arg(a);
        }
        c
    };

    // HEAD の中身から始めて（なければ空）、台本の中身だけを今のファイルにそろえる。
    if has_head {
        run(with_index(&["read-tree", "HEAD"]), "git read-tree HEAD")?;
    } else {
        run(with_index(&["read-tree", "--empty"]), "git read-tree --empty")?;
    }
    let dir = format!("{prefix}{}", script_dir.trim_end_matches('/'));
    let mut specs = vec![format!(":(top,literal){dir}"), format!(":(top,literal,exclude){dir}/state")];
    if include_config && root.join(daihon_core::config::CONFIG_FILE).is_file() {
        specs.push(format!(":(top,literal){prefix}{}", daihon_core::config::CONFIG_FILE));
    }
    if include_gitignore && root.join(GITIGNORE).is_file() && !is_ignored(root, GITIGNORE) {
        specs.push(format!(":(top,literal){prefix}{GITIGNORE}"));
    }
    let mut add = with_index(&["add", "-A", "--"]);
    add.args(&specs);
    run(add, "git add（一時的な index）")?;

    let changed = if has_head {
        let st = with_index(&["diff", "--cached", "--quiet", "HEAD", "--"])
            .status()
            .context("git を実行できません（git diff --cached）")?;
        match st.code() {
            Some(0) => false,
            Some(1) => true,
            _ => bail!("git diff --cached に失敗しました"),
        }
    } else {
        !run(with_index(&["ls-files"]), "git ls-files")?.stdout.is_empty()
    };
    if !changed {
        return Ok(report(Outcome::Unchanged));
    }

    let old = if has_head {
        Project::at_git_rev(root, "HEAD", script_dir).unwrap_or_else(|_| Project::empty_v2(script_dir))
    } else {
        Project::empty_v2(script_dir)
    };
    let (subject, body) = message(&old, new, session_old, mode);
    let mut c = with_index(&["commit", "-q", "-m", &subject]);
    if !body.trim().is_empty() {
        c.args(["-m", body.trim_end()]);
    }
    run(c, "git commit")?;
    drop(index);

    // ふだんの index を、commit したファイルだけ HEAD にそろえる（ほかの `git add` 済みのものはそのまま）。
    let names = run(
        {
            let mut c = git(&top);
            c.args(["diff-tree", "-r", "--root", "--no-commit-id", "--name-only", "-z", "HEAD"]);
            c
        },
        "git diff-tree",
    )?;
    let files: Vec<String> = String::from_utf8_lossy(&names.stdout)
        .split('\0')
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    if !files.is_empty() {
        let mut c = git(&top);
        c.args(["--literal-pathspecs", "reset", "-q", "HEAD", "--"]).args(&files);
        // index をそろえられなくても commit はできているので、注意だけにする。
        if let Err(e) = run(c, "git reset（index をそろえる）") {
            eprintln!("注意: {e:#}");
        }
    }

    let short = stdout_line(&run(
        {
            let mut c = git(&top);
            c.args(["rev-parse", "--short", "HEAD"]);
            c
        },
        "git rev-parse --short HEAD",
    )?);
    Ok(report(Outcome::Committed { short, subject }))
}

/// いちばん新しい `sakka:` の commit（HEAD からたどる）。（commit、親があるか）。
pub fn last_sakka_commit(root: &Path) -> Result<Option<(String, bool)>> {
    let out = git(root).args(["log", "--format=%H%x09%P%x09%s", "HEAD"]).output().context("git を実行できません（git log）")?;
    if !out.status.success() {
        return Ok(None);
    }
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        let mut parts = line.splitn(3, '\t');
        let (Some(hash), Some(parents), Some(subject)) = (parts.next(), parts.next(), parts.next()) else { continue };
        if subject.starts_with(SUBJECT_PREFIX) {
            return Ok(Some((hash.to_string(), !parents.trim().is_empty())));
        }
    }
    Ok(None)
}

/// `root` が git の作業ツリーの中にあって、commit がまだ 1 つも無い（HEAD が指す先が無い）か。
///
/// git の管理下にない・git を実行できない、のときは `false`。
pub fn head_is_unborn(root: &Path) -> bool {
    let inside = git(root)
        .args(["rev-parse", "--is-inside-work-tree"])
        .output()
        .is_ok_and(|o| o.status.success() && stdout_line(&o) == "true");
    if !inside {
        return false;
    }
    git(root)
        .args(["rev-parse", "-q", "--verify", "HEAD^{commit}"])
        .output()
        .is_ok_and(|o| !o.status.success())
}

/// 短い commit の番号。
pub fn short(root: &Path, rev: &str) -> String {
    git(root)
        .args(["rev-parse", "--short", rev])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| stdout_line(&o))
        .unwrap_or_else(|| rev.chars().take(7).collect())
}

/// HEAD の commit の番号（全桁）。commit が無い・git の管理下にないときは `None`。
pub fn head_id(root: &Path) -> Option<String> {
    git(root)
        .args(["rev-parse", "-q", "--verify", "HEAD^{commit}"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| stdout_line(&o))
        .filter(|s| !s.is_empty())
}
