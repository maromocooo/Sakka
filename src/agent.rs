//! エージェントの CLI の起動。コマンドと引数は差し替えられる（`SAKKA_AGENT_CMD` など）。
//!
//! 指示の全文（スキル・このセッションでやること・今の台本の要約・形式の仕様）は、引数には載せない。
//! 実行時ディレクトリ（`.daihon.toml` の `state_dir`、既定 `.daihon/`）の下の `sakka/prompts/` に、
//! 全文を 1 つにしたファイル（全文のファイル）と、1 つが 32768 バイト以下の分けたファイルを置き、
//! 引数には「分けたファイルを名前の順に最後まで読んで従う」ように言う短い文（`{kickoff}`）だけを載せる。
//! 分けたファイルの最後の行には、何番めか（`n/N`）と、ファイルごと・回ごとに違う値の印がある。
//! エージェントが終わったら（失敗の終了コードでも）、その回に置いたファイルとフォルダを全部消す。
//!
//! コマンドは「テンプレート」で持つ。引数の中の次の文字列を置き換える。
//!
//! - `{prompt}`: 組み立てたプロンプトの全文
//! - `{prompt_file}`: 全文のファイルのパス
//! - `{kickoff}`: 指示のファイルを読むように言う短い文
//! - `{root}`: 対象のリポジトリ
//!
//! 自分で決めたテンプレートで `{prompt}` も `{prompt_file}` も含まないものには、最後の引数として短い文を足す。
//! `{prompt}` を使う自分で決めたテンプレートは、引数のどれかが 131072 バイト以上になるとき、起動する前に止める。
//! 起動したプロセスには、環境変数 `SAKKA_PROMPT_FILE`（全文のファイル）・`SAKKA_ROOT`・`SAKKA_MODE` も渡す。
//! エージェントの目印 `DAIHON_AGENT` も付ける（親の環境に空でない値があればそのまま、無ければ `sakka-agent`）。
//! 目印のある所から打った人の記録（`daihon check`・`daihon approve`）は Daihon が断る。
//! 中から呼ばれた印 `GEKIDAN_INSIDE_RUN` も付ける（親の環境に空でない値があればそのまま、無ければ `sakka`）。
//! この印のある所からは、入口（`gekidan ask` など）と `kantoku fix --enqueue`・`--dequeue` が断る。

use std::fs::{self, File, OpenOptions};
use std::hash::{BuildHasher, RandomState};
use std::io::{ErrorKind, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use serde::Serialize;

/// 対話で起動するコマンドを丸ごと差し替える環境変数。
pub const ENV_AGENT_CMD: &str = "SAKKA_AGENT_CMD";
/// 1 回だけの非対話の呼び出し（`sakka add`・`sakka brief`）のコマンドを差し替える環境変数。
pub const ENV_ONESHOT_CMD: &str = "SAKKA_AGENT_ONESHOT_CMD";
/// `--agent` を省いたときのエージェント。
pub const ENV_AGENT: &str = "SAKKA_AGENT";
/// エージェントの目印。Daihon は、これが空でない所から打った人の記録を断る。
pub const ENV_DAIHON_AGENT: &str = "DAIHON_AGENT";
/// 親の環境に目印が無いときに付ける値。【仮決め】
pub const DAIHON_AGENT_VALUE: &str = "sakka-agent";

/// 修正ループや Sakka の実行の中から呼ばれたことを示す印。入口と修正ループの順番待ちの口は、これがあると断る。
pub const ENV_INSIDE_RUN: &str = "GEKIDAN_INSIDE_RUN";
/// 親の環境に中から呼ばれた印が無いときに付ける値。
pub const INSIDE_RUN_VALUE: &str = "sakka";

/// 分けたファイル 1 つの大きさの上限（バイト。印の行を含む）。
pub const PART_LIMIT: usize = 32768;
/// `{prompt}` を使う自分で決めたテンプレートで、引数 1 つがこの大きさ（バイト）以上なら起動しない（Linux の引数 1 つの上限）。
pub const PROMPT_ARG_LIMIT: usize = 131072;
/// 1 回きりの既定の起動で、読んだ印の値を並べてもらう行の頭。
pub const READ_TAG: &str = "SAKKA-READ:";
/// 指示のファイルの置き場（実行時ディレクトリからの相対）。
pub const PROMPTS_SUBDIR: &str = "sakka/prompts";

/// 印の行に使う大きさの見込み（分けた中身は `PART_LIMIT` からこれを引いた大きさまで）。
const MARK_LINE_RESERVE: usize = 256;

/// 大きすぎて止めるときの案内（1 行）。
const TOO_LARGE_HINT: &str = "テンプレートの {prompt} の代わりに、全文のファイルの場所の {prompt_file} か、指示のファイルを読むように言う短い文の {kickoff} を使ってください（どちらも引数は大きくなりません）";

/// 起動するエージェントに渡す中から呼ばれた印の値。親の環境に空でない値があれば上書きせずにそれを使う。
pub fn inside_run_mark(parent: Option<&str>) -> String {
    match parent {
        Some(v) if !v.trim().is_empty() => v.to_string(),
        _ => INSIDE_RUN_VALUE.to_string(),
    }
}

/// 起動するエージェントに渡す目印の値。親の環境に空でない値があれば上書きせずにそれを使う（誰が始めたかが残るように）。
pub fn agent_mark(parent: Option<&str>) -> String {
    match parent {
        Some(v) if !v.trim().is_empty() => v.to_string(),
        _ => DAIHON_AGENT_VALUE.to_string(),
    }
}

/// 対応しているエージェント。
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum AgentKind {
    Claude,
    Codex,
    Agy,
}

impl AgentKind {
    /// `--agent` の指定、なければ `SAKKA_AGENT`、なければ claude。
    pub fn resolve(flag: Option<AgentKind>) -> Result<AgentKind> {
        if let Some(a) = flag {
            return Ok(a);
        }
        match std::env::var(ENV_AGENT) {
            Ok(v) if !v.trim().is_empty() => match v.trim().to_ascii_lowercase().as_str() {
                "claude" => Ok(AgentKind::Claude),
                "codex" => Ok(AgentKind::Codex),
                "agy" => Ok(AgentKind::Agy),
                other => bail!("{ENV_AGENT}={other} は使えません（claude・codex・agy のどれか）"),
            },
            _ => Ok(AgentKind::Claude),
        }
    }

    /// 対話で起動するときの既定のテンプレート。
    pub fn interactive_template(self) -> Vec<String> {
        let v: &[&str] = match self {
            // 短い文をシステムの指示にも載せ（まとめ直されても残るように）、最初の発言にも同じ短い文を渡す。
            AgentKind::Claude => &["claude", "--append-system-prompt", "{kickoff}", "{kickoff}"],
            // 最初の発言として短い文を渡す。
            AgentKind::Codex => &["codex", "{kickoff}"],
            // 【仮決め】agy の対話の起動の仕方は確かめていない。合わなければ SAKKA_AGENT_CMD で差し替える。
            AgentKind::Agy => &["agy", "{kickoff}"],
        };
        v.iter().map(ToString::to_string).collect()
    }

    /// 1 回だけの非対話の呼び出しの既定のテンプレート（標準出力に答えが出る）。
    pub fn oneshot_template(self) -> Vec<String> {
        let v: &[&str] = match self {
            // `-p` は値を取らない。短い文はシステムの指示と、最後の引数（頼みの文）の両方に載せる。
            AgentKind::Claude => &["claude", "-p", "--permission-mode", "plan", "--append-system-prompt", "{kickoff}", "{kickoff}"],
            AgentKind::Codex => &["codex", "exec", "--sandbox", "read-only", "{kickoff}"],
            AgentKind::Agy => &["agy", "--output-format", "text", "--sandbox", "{kickoff}"],
        };
        v.iter().map(ToString::to_string).collect()
    }

    /// 書く 1 回きり（`sakka brief`）の既定のテンプレート。
    ///
    /// ファイルの編集は許すが、許すコマンドに人の記録（`daihon check`・`daihon approve`）は入れない。
    /// 許しの確認を全部飛ばす形（`bypassPermissions`・`--dangerously-skip-permissions` など）は使わない。
    /// `sakka add` の既定（読むだけ。[`AgentKind::oneshot_template`]）とは別に持つ。
    pub fn oneshot_write_template(self) -> Vec<String> {
        let v: &[&str] = match self {
            // `--allowedTools` は値を続けて取るので、そのあとに値を 1 つだけ取る `--append-system-prompt` を置いてから、頼みの文を最後に置く。
            AgentKind::Claude => &[
                "claude",
                "-p",
                "--permission-mode",
                "acceptEdits",
                "--allowedTools",
                WRITE_ALLOWED_TOOLS,
                "--append-system-prompt",
                "{kickoff}",
                "{kickoff}",
            ],
            AgentKind::Codex => &["codex", "exec", "--sandbox", "workspace-write", "{kickoff}"],
            // 【仮決め】agy の書く 1 回きりの起動の仕方は確かめていない。合わなければ SAKKA_AGENT_ONESHOT_CMD で差し替える。
            AgentKind::Agy => &["agy", "--output-format", "text", "{kickoff}"],
        };
        v.iter().map(ToString::to_string).collect()
    }
}

/// 書く 1 回きりで Claude Code に許す道具（人の記録の `daihon check`・`daihon approve` は入れない）。
pub const WRITE_ALLOWED_TOOLS: &str = "Read Edit Write Glob Grep Bash(daihon status:*) Bash(daihon validate:*) Bash(daihon diff:*) Bash(daihon spec:*) Bash(daihon init:*) Bash(sakka validate:*) Bash(sakka summary:*) Bash(sakka prompt:*) Bash(kantoku spike list:*) Bash(kantoku manual:*) Bash(git status:*) Bash(git diff:*) Bash(git log:*)";

/// 起動のテンプレートと、それが既定か自分で決めたもの（環境変数）か。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Template {
    pub args: Vec<String>,
    /// `SAKKA_AGENT_CMD`・`SAKKA_AGENT_ONESHOT_CMD` で自分で決めたもの。
    pub custom: bool,
}

impl Template {
    /// 既定のテンプレート。
    pub fn default_of(args: Vec<String>) -> Self {
        Self { args, custom: false }
    }

    /// 自分で決めたテンプレート。
    pub fn custom_of(args: Vec<String>) -> Self {
        Self { args, custom: true }
    }

    /// 起動するプログラムの名前（表示用）。
    pub fn program(&self) -> &str {
        self.args.first().map(String::as_str).unwrap_or("")
    }

    fn uses(&self, name: &str) -> bool {
        self.args.iter().any(|a| has_placeholder(a, name))
    }
}

/// 環境変数のテンプレート（あれば）を引数に分ける。
fn template_from_env(var: &str) -> Result<Option<Vec<String>>> {
    match std::env::var(var) {
        Ok(v) if !v.trim().is_empty() => {
            let parts = shell_words::split(&v).with_context(|| format!("{var} を引数に分けられません: {v}"))?;
            Ok(Some(parts))
        }
        _ => Ok(None),
    }
}

fn pick(var: &str, fallback: Vec<String>) -> Result<Template> {
    Ok(match template_from_env(var)? {
        Some(args) => Template::custom_of(args),
        None => Template::default_of(fallback),
    })
}

/// 対話で起動するテンプレート（`SAKKA_AGENT_CMD` があればそれ）。
pub fn interactive_command(kind: AgentKind) -> Result<Template> {
    pick(ENV_AGENT_CMD, kind.interactive_template())
}

/// 非対話のテンプレート（`SAKKA_AGENT_ONESHOT_CMD` があればそれ）。
pub fn oneshot_command(kind: AgentKind) -> Result<Template> {
    pick(ENV_ONESHOT_CMD, kind.oneshot_template())
}

/// 書く 1 回きりのテンプレート（`SAKKA_AGENT_ONESHOT_CMD` があればそれ。`SAKKA_AGENT_CMD` は使わない）。
pub fn oneshot_write_command(kind: AgentKind) -> Result<Template> {
    pick(ENV_ONESHOT_CMD, kind.oneshot_write_template())
}

/// 置き換えに使う値。
#[derive(Debug, Clone)]
pub struct Vars<'a> {
    pub prompt: &'a str,
    pub prompt_file: &'a Path,
    pub kickoff: &'a str,
    pub root: &'a Path,
}

/// 置き換える名前（波かっこの中）。長い名前を先に見る。
const NAMES: [&str; 4] = ["prompt_file", "prompt", "kickoff", "root"];

fn has_placeholder(arg: &str, name: &str) -> bool {
    let mut rest = arg;
    while let Some(i) = rest.find('{') {
        let tail = &rest[i + 1..];
        if tail.strip_prefix(name).is_some_and(|t| t.starts_with('}')) {
            return true;
        }
        rest = tail;
    }
    false
}

/// 引数 1 つの置き換え（1 回だけ前から読む。置き換えた値の中の波かっこは置き換えない）。
fn substitute(arg: &str, vars: &Vars) -> String {
    let prompt_file = vars.prompt_file.to_string_lossy();
    let root = vars.root.to_string_lossy();
    let mut out = String::with_capacity(arg.len());
    let mut rest = arg;
    while let Some(i) = rest.find('{') {
        out.push_str(&rest[..i]);
        let tail = &rest[i + 1..];
        let hit = NAMES.iter().find(|n| tail.strip_prefix(**n).is_some_and(|t| t.starts_with('}')));
        match hit {
            Some(name) => {
                let value: &str = match *name {
                    "prompt_file" => &prompt_file,
                    "prompt" => vars.prompt,
                    "kickoff" => vars.kickoff,
                    _ => &root,
                };
                out.push_str(value);
                rest = &tail[name.len() + 1..];
            }
            None => {
                out.push('{');
                rest = tail;
            }
        }
    }
    out.push_str(rest);
    out
}

/// テンプレートの置き換え。自分で決めたテンプレートで `{prompt}` も `{prompt_file}` も無いときは、最後の引数に短い文を足す。
pub fn expand(template: &Template, vars: &Vars) -> Vec<String> {
    let mut out: Vec<String> = template.args.iter().map(|a| substitute(a, vars)).collect();
    if template.custom && !template.uses("prompt") && !template.uses("prompt_file") {
        out.push(vars.kickoff.to_string());
    }
    out
}

/// 実行時ディレクトリを作り、git に入れないための `.gitignore` を置く（無いときだけ）。
pub fn ensure_state_dir(state: &Path) -> Result<()> {
    fs::create_dir_all(state).with_context(|| format!("実行時ディレクトリを作れません: {}", state.display()))?;
    let ignore = state.join(".gitignore");
    if !ignore.exists() {
        fs::write(&ignore, "# daihon・sakka の手元の記録（git には載せない）\n*\n").with_context(|| format!("{} を書けません", ignore.display()))?;
    }
    Ok(())
}

/// 分けたファイル 1 つ（名前と、最後の行の印の値）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub name: String,
    pub mark: String,
}

/// その回の指示のファイル（全文のファイルと分けたファイル）。落とすと全部消える。
///
/// 全文のファイルには、回が続くあいだ共有のロックを掛けておく。ほかの回の Sakka は、ロックを取れたファイルだけを
/// 止められた回の残りとして消す（動いている回のファイルは消さない）。
#[derive(Debug)]
pub struct PromptFiles {
    /// 全文のファイル（`{prompt_file}`・`SAKKA_PROMPT_FILE`）。
    pub full: PathBuf,
    /// 分けたファイルを入れたフォルダ（その回だけのもの）。
    pub parts_dir: PathBuf,
    pub parts: Vec<Part>,
    lock: Option<File>,
}

impl PromptFiles {
    /// `state` は実行時ディレクトリ（絶対パス）。止められた回の残りを片づけてから、この回のファイルを置く。
    pub fn create(state: &Path, prompt: &str) -> Result<Self> {
        ensure_state_dir(state)?;
        let dir = state.join(PROMPTS_SUBDIR);
        fs::create_dir_all(&dir).with_context(|| format!("指示のファイルの置き場を作れません: {}", dir.display()))?;
        sweep_stale(&dir);

        let (id, full, lock) = create_full(&dir)?;
        let parts_dir = dir.join(&id);
        let mut files = Self { full, parts_dir, parts: Vec::new(), lock: Some(lock) };
        if let Some(f) = files.lock.as_mut() {
            f.write_all(prompt.as_bytes())
                .and_then(|_| f.flush())
                .with_context(|| format!("指示のファイルを書けません: {}", files.full.display()))?;
        }
        fs::create_dir(&files.parts_dir).with_context(|| format!("指示のファイルのフォルダを作れません: {}", files.parts_dir.display()))?;

        let chunks = split_prompt(prompt, PART_LIMIT - MARK_LINE_RESERVE);
        let n = chunks.len();
        let width = n.to_string().len().max(4);
        let names: Vec<String> = (1..=n).map(|k| format!("{k:0width$}.md")).collect();
        let marks = fresh_marks(n, prompt);
        for (k, chunk) in chunks.iter().enumerate() {
            let hint = match names.get(k + 1) {
                Some(next) => format!("続きは次のファイル {next}"),
                None => "これで全部".to_string(),
            };
            let mut body = String::with_capacity(chunk.len() + MARK_LINE_RESERVE);
            body.push_str(chunk);
            if !body.ends_with('\n') {
                body.push('\n');
            }
            body.push_str(&format!("[Sakka の指示 {}/{n} ここまで。{hint}] 印 {}\n", k + 1, marks[k]));
            let path = files.parts_dir.join(&names[k]);
            fs::write(&path, body).with_context(|| format!("指示のファイルを書けません: {}", path.display()))?;
            files.parts.push(Part { name: names[k].clone(), mark: marks[k].clone() });
        }
        Ok(files)
    }
}

impl Drop for PromptFiles {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.parts_dir);
        self.lock.take();
        let _ = fs::remove_file(&self.full);
    }
}

/// 全文のファイルを、ほかと重ならない名前で作り、共有のロックを掛ける（名前は `<プロセス番号>-<時刻>`）。
fn create_full(dir: &Path) -> Result<(String, PathBuf, File)> {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    for _ in 0..100 {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let id = format!("{}-{nanos}{}", std::process::id(), SEQ.fetch_add(1, Ordering::Relaxed));
        let path = dir.join(format!("{id}.md"));
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(f) => {
                f.lock_shared().with_context(|| format!("指示のファイルにロックを掛けられません: {}", path.display()))?;
                return Ok((id, path, f));
            }
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e).with_context(|| format!("指示のファイルを作れません: {}", path.display())),
        }
    }
    bail!("指示のファイルの名前を決められません: {}", dir.display())
}

/// Sakka が置く名前（`<数字>-<数字>`）か。
fn is_run_id(s: &str) -> bool {
    let mut it = s.splitn(2, '-');
    let (Some(a), Some(b)) = (it.next(), it.next()) else { return false };
    !a.is_empty() && !b.is_empty() && a.bytes().all(|c| c.is_ascii_digit()) && b.bytes().all(|c| c.is_ascii_digit())
}

/// 止められた回が残した指示のファイルを消す。動いている回（全文のファイルにロックがある）のものは消さない。
fn sweep_stale(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    let mut ids: Vec<String> = entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let id = name.strip_suffix(".md").unwrap_or(&name).to_string();
            is_run_id(&id).then_some(id)
        })
        .collect();
    ids.sort();
    ids.dedup();
    for id in ids {
        let full = dir.join(format!("{id}.md"));
        let stale = match File::open(&full) {
            Ok(f) => {
                // 作ったばかりで、まだロックを掛ける前かもしれない空のファイルは、古いときだけ残りとみなす。
                let young_empty = f.metadata().is_ok_and(|m| {
                    m.len() == 0 && m.modified().ok().and_then(|t| t.elapsed().ok()).is_none_or(|d| d.as_secs() < 3600)
                });
                !young_empty && f.try_lock().is_ok()
            }
            Err(e) => e.kind() == ErrorKind::NotFound,
        };
        if stale {
            let _ = fs::remove_dir_all(dir.join(&id));
            let _ = fs::remove_file(&full);
        }
    }
}

/// 回ごと・ファイルごとに違う印の値（16 進 12 桁）。全文の中に出てこないものにする。
fn fresh_marks(n: usize, prompt: &str) -> Vec<String> {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let mut out: Vec<String> = Vec::with_capacity(n);
    while out.len() < n {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let v = RandomState::new().hash_one((nanos, std::process::id(), SEQ.fetch_add(1, Ordering::Relaxed)));
        let mark = format!("{v:016x}")[..12].to_string();
        if !out.contains(&mark) && !prompt.contains(&mark) {
            out.push(mark);
        }
    }
    out
}

/// 区切りの前で切る位置（行の頭）。大きな区切り（プロンプトの章の区切り）の直後。
fn section_starts(text: &str) -> Vec<usize> {
    let sep = crate::prompt::SECTION_SEP;
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(i) = text[from..].find(sep) {
        let at = from + i + sep.len();
        if at < text.len() {
            out.push(at);
        }
        from = at;
    }
    out
}

/// 指示の全文を、1 つが `limit` バイト以下になるように分ける。
///
/// まず章（スキル・このセッションでやること・今の台本の要約・形式の仕様）の区切りで分け、`limit` を超える章は、
/// できるだけ見出しの行の前で、少なくとも行の区切りで分ける（1 行が `limit` を超えるときだけ、文字の区切りで切る）。
/// つなぐと元の全文と同じになる。
pub fn split_prompt(text: &str, limit: usize) -> Vec<&str> {
    let limit = limit.max(16);
    let mut bounds = vec![0];
    bounds.extend(section_starts(text));
    bounds.push(text.len());
    let mut out = Vec::new();
    for w in bounds.windows(2) {
        let mut rest = &text[w[0]..w[1]];
        while rest.len() > limit {
            let cut = cut_point(rest, limit);
            out.push(&rest[..cut]);
            rest = &rest[cut..];
        }
        if !rest.is_empty() {
            out.push(rest);
        }
    }
    if out.is_empty() {
        out.push(text);
    }
    out
}

/// `s` を前から `limit` バイト以下で切る位置。見出しの行の頭（後ろ半分にあれば）、なければ最後の行の頭、なければ文字の区切り。
fn cut_point(s: &str, limit: usize) -> usize {
    let mut last_line = 0;
    let mut last_heading = 0;
    for (i, _) in s.match_indices('\n') {
        let start = i + 1;
        if start > limit {
            break;
        }
        if start < s.len() {
            last_line = start;
            let rest = &s[start..];
            if rest.starts_with('#') && rest.trim_start_matches('#').starts_with(' ') {
                last_heading = start;
            }
        }
    }
    if last_heading >= limit / 2 {
        return last_heading;
    }
    if last_line > 0 {
        return last_line;
    }
    let mut cut = limit.min(s.len());
    while !s.is_char_boundary(cut) {
        cut -= 1;
    }
    cut.max(s.chars().next().map(char::len_utf8).unwrap_or(1))
}

/// 短い文（`{kickoff}`）。`lead` は最初の 1 文、`ask_read` は読んだ印の値を答えの最後の行に並べてもらうか。
pub fn kickoff_text(lead: &str, files: &PromptFiles, ask_read: bool) -> String {
    let n = files.parts.len();
    let first = files.parts.first().map(|p| p.name.as_str()).unwrap_or("");
    let last = files.parts.last().map(|p| p.name.as_str()).unwrap_or("");
    let mut s = String::new();
    s.push_str(lead.trim_end());
    s.push('\n');
    s.push_str(&format!(
        "Sakka の指示（ふるまいの決まり・このセッションでやること・今の台本の要約・形式の仕様）は、次のフォルダに {n} 個のファイルに分けて置いてあります: {}\n",
        files.parts_dir.display()
    ));
    s.push_str(&format!(
        "名前の順に（{first} から {last} まで）1 つずつ、どれも最後まで読んで、書いてあることに従ってください。\
         各ファイルの最後の行には、何番めのファイルかを示す n/N の形の印（N は {n}）があります。\
         読んだ中身の最後の行にその印が見えなければ、そのファイルは途中で切れているので、続きを読んでください。\n"
    ));
    s.push_str("長い対話でまとめ直されたあとなど、読んだ決まりが文脈から消えたときは、同じフォルダの指示のファイルを名前の順に読み直してください。\n");
    if ask_read {
        s.push_str(&format!(
            "終わったら、答えの空でない最後の行に、{READ_TAG} に続けて、読んだ各ファイルの印の値（最後の行の、空白で区切った最後の語）を、\
             読んだ順に半角空白で区切って並べてください（ほかの出力のあとに、この 1 行を置く）。\n"
        ));
    }
    s
}

/// 起動の準備ができたもの（置いた指示のファイルと、置き換えたあとの引数）。落とすと指示のファイルが消える。
#[derive(Debug)]
pub struct Launch {
    pub args: Vec<String>,
    pub files: PromptFiles,
    /// 終わったあとに、道具の側で読み落としを確かめるか（1 回きりの既定の起動だけ）。
    pub check_read: bool,
}

/// 指示のファイルを置き、テンプレートを置き換える。`oneshot` は 1 回きりの起動か。
/// `{prompt}` を使う自分で決めたテンプレートで、引数のどれかが 131072 バイト以上なら、起動する前に止める（ファイルは消える）。
pub fn prepare(template: &Template, prompt: &str, lead: &str, root: &Path, state: &Path, oneshot: bool) -> Result<Launch> {
    if template.args.is_empty() {
        bail!("エージェントのコマンドが空です");
    }
    let files = PromptFiles::create(state, prompt)?;
    let check_read = oneshot && !template.custom;
    let kickoff = kickoff_text(lead, &files, check_read);
    let args = expand(template, &Vars { prompt, prompt_file: &files.full, kickoff: &kickoff, root });
    if template.custom && template.uses("prompt")
        && let Some(big) = args.iter().map(String::len).max().filter(|n| *n >= PROMPT_ARG_LIMIT)
    {
        bail!(
            "指示の全文が大きすぎるので、エージェントを起動しません（全文を差し込んだ引数が {big} バイトで、{PROMPT_ARG_LIMIT} バイト以上。Linux では起動できない大きさ）。{TOO_LARGE_HINT}"
        );
    }
    Ok(Launch { args, files, check_read })
}

fn command_for(args: &[String], root: &Path, prompt_file: &Path, mode: &str) -> Result<Command> {
    let Some((program, rest)) = args.split_first() else { bail!("エージェントのコマンドが空です") };
    let mut cmd = Command::new(program);
    cmd.args(rest)
        .current_dir(root)
        .env("SAKKA_PROMPT_FILE", prompt_file)
        .env("SAKKA_ROOT", root)
        .env("SAKKA_MODE", mode)
        .env(ENV_DAIHON_AGENT, agent_mark(std::env::var(ENV_DAIHON_AGENT).ok().as_deref()))
        .env(ENV_INSIDE_RUN, inside_run_mark(std::env::var(ENV_INSIDE_RUN).ok().as_deref()));
    Ok(cmd)
}

fn spawn_error(program: &str, e: std::io::Error) -> anyhow::Error {
    if e.kind() == ErrorKind::NotFound {
        anyhow::anyhow!(
            "エージェントのコマンド `{program}` が見つかりません。--agent で別のエージェントを選ぶか、{ENV_AGENT_CMD} でコマンドを指定してください"
        )
    } else {
        anyhow::anyhow!("エージェントのコマンド `{program}` を起動できません: {e}")
    }
}

/// エージェントを対話で起動し、終わるまで待つ（標準入出力はそのまま渡す）。対話が続くあいだは指示のファイルを消さない。
pub fn run_interactive(launch: Launch, root: &Path, mode: &str) -> Result<ExitStatus> {
    let mut cmd = command_for(&launch.args, root, &launch.files.full, mode)?;
    cmd.stdin(Stdio::inherit()).stdout(Stdio::inherit()).stderr(Stdio::inherit());
    let status = cmd.status().map_err(|e| spawn_error(&launch.args[0], e));
    drop(launch);
    status
}

/// 読み落としの確かめの結果（`--json` の `read`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReadCheck {
    /// 道具の側で確かめたか（1 回きりの既定の起動だけ）。
    pub checked: bool,
    /// 印がそろったか（確かめなかったときは true）。
    pub ok: bool,
    /// 印が無かった・違ったファイルの名前（フォルダを除いた名前）。
    pub missing: Vec<String>,
}

impl ReadCheck {
    pub fn unchecked() -> Self {
        Self { checked: false, ok: true, missing: Vec::new() }
    }

    /// 読み落としを知らせる 1 行（読み落としが無ければ `None`）。
    pub fn message(&self) -> Option<String> {
        if self.ok {
            return None;
        }
        Some(format!(
            "読み落とし: エージェントの答えの最後の行（{READ_TAG}）に、指示のファイルを読みきった印がそろっていません（印が無い・違うファイル: {}）",
            self.missing.join(", ")
        ))
    }
}

/// エージェントの答えの空でない最後の行を、置いた印の値と名前の順に比べる。
pub fn check_read(stdout: &str, parts: &[Part]) -> ReadCheck {
    let last = stdout.lines().map(str::trim).rfind(|l| !l.is_empty()).unwrap_or("");
    let values: Option<Vec<&str>> = last.find(READ_TAG).map(|i| {
        last[i + READ_TAG.len()..]
            .split_whitespace()
            .map(|v| v.trim_matches(|c: char| c == '`' || c == '*' || c == ','))
            .filter(|v| !v.is_empty())
            .collect()
    });
    let missing: Vec<String> = match values {
        None => parts.iter().map(|p| p.name.clone()).collect(),
        Some(vals) => parts
            .iter()
            .enumerate()
            .filter(|(i, p)| vals.get(*i).copied() != Some(p.mark.as_str()))
            .map(|(_, p)| p.name.clone())
            .collect(),
    };
    ReadCheck { checked: true, ok: missing.is_empty(), missing }
}

/// エージェントを 1 回だけ非対話で呼び、標準出力と読み落としの確かめを返す（失敗の終了コードはエラー）。
pub fn run_oneshot(launch: Launch, root: &Path, mode: &str) -> Result<(String, ReadCheck)> {
    let mut cmd = command_for(&launch.args, root, &launch.files.full, mode)?;
    cmd.stdin(Stdio::null());
    let out = cmd.output().map_err(|e| spawn_error(&launch.args[0], e));
    let read_parts = launch.check_read.then(|| launch.files.parts.clone());
    drop(launch);
    let out = out?;
    if !out.status.success() {
        bail!(
            "エージェントが失敗しました（終了コード {:?}）: {}",
            out.status.code(),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let read = read_parts.map(|p| check_read(&stdout, &p)).unwrap_or_else(ReadCheck::unchecked);
    Ok((stdout, read))
}

/// 1 回きりの呼び出しの結果（終了の状態と標準出力と読み落としの確かめ）。
#[derive(Debug)]
pub struct OneshotOutput {
    pub status: ExitStatus,
    pub stdout: String,
    pub read: ReadCheck,
}

/// エージェントを 1 回だけ非対話で呼ぶ（`mode` は `SAKKA_MODE` に渡す）。標準出力を集め、標準エラーはそのまま流す。
/// 失敗の終了コードでもエラーにせず、呼んだ側が決める。
pub fn run_oneshot_capture(launch: Launch, root: &Path, mode: &str) -> Result<OneshotOutput> {
    let mut cmd = command_for(&launch.args, root, &launch.files.full, mode)?;
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::inherit());
    let out = cmd.output().map_err(|e| spawn_error(&launch.args[0], e));
    let read_parts = launch.check_read.then(|| launch.files.parts.clone());
    drop(launch);
    let out = out?;
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let read = read_parts.map(|p| check_read(&stdout, &p)).unwrap_or_else(ReadCheck::unchecked);
    Ok(OneshotOutput { status: out.status, stdout, read })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars<'a>(file: &'a Path, root: &'a Path) -> Vars<'a> {
        Vars { prompt: "全文 with spaces", prompt_file: file, kickoff: "始めて", root }
    }

    fn custom(s: &str) -> Template {
        Template::custom_of(shell_words::split(s).unwrap())
    }

    #[test]
    fn expand_replaces_placeholders_without_resplitting() {
        let t = Template::custom_of(["claude", "--append-system-prompt", "{prompt}", "{kickoff}"].map(String::from).to_vec());
        let args = expand(&t, &vars(Path::new("/t/p.md"), Path::new("/r")));
        assert_eq!(args, vec!["claude", "--append-system-prompt", "全文 with spaces", "始めて"]);
    }

    #[test]
    fn expand_appends_kickoff_when_template_has_none() {
        let args = expand(&custom("sh ./fake.sh --root {root}"), &vars(Path::new("/t/p.md"), Path::new("/r")));
        assert_eq!(args, vec!["sh", "./fake.sh", "--root", "/r", "始めて"]);
    }

    #[test]
    fn expand_prompt_file_only() {
        let args = expand(&custom("agent --file {prompt_file}"), &vars(Path::new("/t/p.md"), Path::new("/r")));
        assert_eq!(args, vec!["agent", "--file", "/t/p.md"]);
    }

    #[test]
    fn expand_does_not_replace_inside_values() {
        let v = Vars { prompt: "a {kickoff} b", prompt_file: Path::new("/t/p.md"), kickoff: "K", root: Path::new("/r") };
        let args = expand(&custom("x {prompt}"), &v);
        assert_eq!(args, vec!["x", "a {kickoff} b"]);
    }

    #[test]
    fn agent_mark_defaults_and_keeps_parent() {
        assert_eq!(agent_mark(None), "sakka-agent");
        assert_eq!(agent_mark(Some("")), "sakka-agent");
        assert_eq!(agent_mark(Some("  ")), "sakka-agent");
        assert_eq!(agent_mark(Some("outer-test")), "outer-test");
    }

    #[test]
    fn command_carries_agent_mark() {
        let args: Vec<String> = ["sh", "-c", "true"].map(String::from).to_vec();
        let cmd = command_for(&args, Path::new("."), Path::new("/t/p.md"), "write").unwrap();
        let mark = cmd
            .get_envs()
            .find(|(k, _)| *k == std::ffi::OsStr::new(ENV_DAIHON_AGENT))
            .and_then(|(_, v)| v.map(|v| v.to_string_lossy().into_owned()));
        let m = mark.expect("DAIHON_AGENT が付いていない");
        assert!(!m.trim().is_empty());
        let inside = cmd
            .get_envs()
            .find(|(k, _)| *k == std::ffi::OsStr::new(ENV_INSIDE_RUN))
            .and_then(|(_, v)| v.map(|v| v.to_string_lossy().into_owned()));
        assert!(!inside.expect("GEKIDAN_INSIDE_RUN が付いていない").trim().is_empty());
    }

    #[test]
    fn inside_run_mark_defaults_and_keeps_parent() {
        assert_eq!(inside_run_mark(None), "sakka");
        assert_eq!(inside_run_mark(Some("")), "sakka");
        assert_eq!(inside_run_mark(Some(" ")), "sakka");
        assert_eq!(inside_run_mark(Some("outer-x")), "outer-x");
    }

    #[test]
    fn default_templates_carry_the_kickoff_not_the_prompt() {
        for k in [AgentKind::Claude, AgentKind::Codex, AgentKind::Agy] {
            for t in [k.interactive_template(), k.oneshot_template(), k.oneshot_write_template()] {
                let t = Template::default_of(t);
                assert!(t.uses("kickoff"), "{k:?}: {:?}", t.args);
                assert!(!t.uses("prompt") && !t.uses("prompt_file"), "{k:?}: {:?}", t.args);
            }
        }
    }

    #[test]
    fn write_template_never_allows_human_records_or_skips_permissions() {
        for k in [AgentKind::Claude, AgentKind::Codex, AgentKind::Agy] {
            for a in k.oneshot_write_template() {
                for bad in ["plan", "bypassPermissions", "dangerously", "daihon check", "daihon approve", "danger-full-access"] {
                    assert!(!a.contains(bad), "{k:?} の書く 1 回きりの引数に {bad} がある: {a}");
                }
            }
        }
        let claude = AgentKind::Claude.oneshot_write_template();
        assert!(claude.iter().any(|a| a == "-p") && claude.iter().any(|a| a == "acceptEdits"));
        // sakka add の既定は読むだけのまま。
        assert!(AgentKind::Claude.oneshot_template().iter().any(|a| a == "plan"));
    }

    #[test]
    fn split_keeps_lines_and_joins_back() {
        let mut text = String::from("# 頭\n\n");
        for i in 0..400 {
            text.push_str(&format!("## 見出し {i}\n本文の行 {i} です。\n\n"));
        }
        let parts = split_prompt(&text, 1000);
        assert!(parts.len() > 5);
        assert_eq!(parts.concat(), text);
        for p in &parts {
            assert!(p.len() <= 1000);
            assert!(p.ends_with('\n'));
        }
    }

    #[test]
    fn check_read_compares_in_order() {
        let parts: Vec<Part> = ["a1", "b2", "c3"]
            .iter()
            .enumerate()
            .map(|(i, m)| Part { name: format!("000{}.md", i + 1), mark: m.to_string() })
            .collect();
        assert!(check_read("x\nSAKKA-READ: a1 b2 c3\n\n", &parts).ok);
        assert_eq!(check_read("SAKKA-READ: a1 b2", &parts).missing, vec!["0003.md"]);
        assert_eq!(check_read("SAKKA-READ: zz b2 c3", &parts).missing, vec!["0001.md"]);
        assert_eq!(check_read("done", &parts).missing.len(), 3);
    }
}
