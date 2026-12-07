//! エージェントの CLI の起動。コマンドと引数は差し替えられる（`SAKKA_AGENT_CMD` など）。
//!
//! コマンドは「テンプレート」で持つ。引数の中の次の文字列を置き換える。
//!
//! - `{prompt}`: 組み立てたプロンプトの全文
//! - `{prompt_file}`: プロンプトを書いた一時ファイルのパス
//! - `{kickoff}`: 最初に送る短い依頼
//! - `{root}`: 対象のリポジトリ
//!
//! `{prompt}` も `{prompt_file}` も含まないテンプレートには、最後の引数としてプロンプトの全文を足す。
//! 起動したプロセスには、環境変数 `SAKKA_PROMPT_FILE`・`SAKKA_ROOT`・`SAKKA_MODE` も渡す。
//! エージェントの目印 `DAIHON_AGENT` も付ける（親の環境に空でない値があればそのまま、無ければ `sakka-agent`）。
//! 目印のある所から打った人の記録（`daihon check`・`daihon approve`）は Daihon が断る。
//! 中から呼ばれた印 `GEKIDAN_INSIDE_RUN` も付ける（親の環境に空でない値があればそのまま、無ければ `sakka`）。
//! この印のある所からは、入口（`gekidan ask` など）と `kantoku fix --enqueue`・`--dequeue` が断る。

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};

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
            // スキルと仕様はシステムプロンプトに足し、最初の発言は短い依頼にする。
            AgentKind::Claude => &["claude", "--append-system-prompt", "{prompt}", "{kickoff}"],
            // 最初の発言としてプロンプトの全文を渡す。
            AgentKind::Codex => &["codex", "{prompt}"],
            // 【仮決め】agy の対話の起動の仕方は確かめていない。合わなければ SAKKA_AGENT_CMD で差し替える。
            AgentKind::Agy => &["agy", "{prompt}"],
        };
        v.iter().map(ToString::to_string).collect()
    }

    /// 1 回だけの非対話の呼び出しの既定のテンプレート（標準出力に答えが出る）。
    pub fn oneshot_template(self) -> Vec<String> {
        let v: &[&str] = match self {
            AgentKind::Claude => &["claude", "-p", "--permission-mode", "plan", "{prompt}"],
            AgentKind::Codex => &["codex", "exec", "--sandbox", "read-only", "{prompt}"],
            AgentKind::Agy => &["agy", "--output-format", "text", "--sandbox", "{prompt}"],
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
            // `--allowedTools` は値を続けて取るので、プロンプトはその前に置く。
            AgentKind::Claude => &["claude", "-p", "{prompt}", "--permission-mode", "acceptEdits", "--allowedTools", WRITE_ALLOWED_TOOLS],
            AgentKind::Codex => &["codex", "exec", "--sandbox", "workspace-write", "{prompt}"],
            // 【仮決め】agy の書く 1 回きりの起動の仕方は確かめていない。合わなければ SAKKA_AGENT_ONESHOT_CMD で差し替える。
            AgentKind::Agy => &["agy", "--output-format", "text", "{prompt}"],
        };
        v.iter().map(ToString::to_string).collect()
    }
}

/// 書く 1 回きりで Claude Code に許す道具（人の記録の `daihon check`・`daihon approve` は入れない）。
pub const WRITE_ALLOWED_TOOLS: &str = "Read Edit Write Glob Grep Bash(daihon status:*) Bash(daihon validate:*) Bash(daihon diff:*) Bash(daihon spec:*) Bash(daihon init:*) Bash(sakka validate:*) Bash(sakka summary:*) Bash(sakka prompt:*) Bash(kantoku spike list:*) Bash(kantoku manual:*) Bash(git status:*) Bash(git diff:*) Bash(git log:*)";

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

/// 対話で起動するテンプレート（`SAKKA_AGENT_CMD` があればそれ）。
pub fn interactive_command(kind: AgentKind) -> Result<Vec<String>> {
    Ok(template_from_env(ENV_AGENT_CMD)?.unwrap_or_else(|| kind.interactive_template()))
}

/// 非対話のテンプレート（`SAKKA_AGENT_ONESHOT_CMD` があればそれ）。
pub fn oneshot_command(kind: AgentKind) -> Result<Vec<String>> {
    Ok(template_from_env(ENV_ONESHOT_CMD)?.unwrap_or_else(|| kind.oneshot_template()))
}

/// 書く 1 回きりのテンプレート（`SAKKA_AGENT_ONESHOT_CMD` があればそれ。`SAKKA_AGENT_CMD` は使わない）。
pub fn oneshot_write_command(kind: AgentKind) -> Result<Vec<String>> {
    Ok(template_from_env(ENV_ONESHOT_CMD)?.unwrap_or_else(|| kind.oneshot_write_template()))
}

/// 置き換えに使う値。
#[derive(Debug, Clone)]
pub struct Vars<'a> {
    pub prompt: &'a str,
    pub prompt_file: &'a Path,
    pub kickoff: &'a str,
    pub root: &'a Path,
}

/// テンプレートの置き換え。
pub fn expand(template: &[String], vars: &Vars) -> Vec<String> {
    let has_prompt = template.iter().any(|a| a.contains("{prompt}") || a.contains("{prompt_file}"));
    let mut out: Vec<String> = template
        .iter()
        .map(|a| {
            a.replace("{prompt_file}", &vars.prompt_file.to_string_lossy())
                .replace("{kickoff}", vars.kickoff)
                .replace("{root}", &vars.root.to_string_lossy())
                .replace("{prompt}", vars.prompt)
        })
        .collect();
    if !has_prompt {
        out.push(vars.prompt.to_string());
    }
    out
}

/// プロンプトを書いた一時ファイル。落とすと消える。
pub struct PromptFile {
    pub path: PathBuf,
}

impl PromptFile {
    pub fn create(prompt: &str) -> Result<Self> {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let path = std::env::temp_dir().join(format!("sakka-prompt-{}-{nanos}.md", std::process::id()));
        fs::write(&path, prompt).with_context(|| format!("プロンプトの一時ファイルを書けません: {}", path.display()))?;
        Ok(Self { path })
    }
}

impl Drop for PromptFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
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

/// エージェントを対話で起動し、終わるまで待つ（標準入出力はそのまま渡す）。
pub fn run_interactive(template: &[String], prompt: &str, kickoff: &str, root: &Path, mode: &str) -> Result<ExitStatus> {
    let file = PromptFile::create(prompt)?;
    let args = expand(template, &Vars { prompt, prompt_file: &file.path, kickoff, root });
    let mut cmd = command_for(&args, root, &file.path, mode)?;
    cmd.stdin(Stdio::inherit()).stdout(Stdio::inherit()).stderr(Stdio::inherit());
    cmd.status().map_err(|e| spawn_error(&args[0], e))
}

/// エージェントを 1 回だけ非対話で呼び、標準出力を返す。
pub fn run_oneshot(template: &[String], prompt: &str, root: &Path) -> Result<String> {
    let file = PromptFile::create(prompt)?;
    let args = expand(template, &Vars { prompt, prompt_file: &file.path, kickoff: "", root });
    let mut cmd = command_for(&args, root, &file.path, "add")?;
    cmd.stdin(Stdio::null());
    let out = cmd.output().map_err(|e| spawn_error(&args[0], e))?;
    if !out.status.success() {
        bail!(
            "エージェントが失敗しました（終了コード {:?}）: {}",
            out.status.code(),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// 1 回きりの呼び出しの結果（終了の状態と標準出力）。
#[derive(Debug)]
pub struct OneshotOutput {
    pub status: ExitStatus,
    pub stdout: String,
}

/// エージェントを 1 回だけ非対話で呼ぶ（`mode` は `SAKKA_MODE` に渡す）。標準出力を集め、標準エラーはそのまま流す。
/// 失敗の終了コードでもエラーにせず、呼んだ側が決める。
pub fn run_oneshot_capture(template: &[String], prompt: &str, root: &Path, mode: &str) -> Result<OneshotOutput> {
    let file = PromptFile::create(prompt)?;
    let args = expand(template, &Vars { prompt, prompt_file: &file.path, kickoff: "", root });
    let mut cmd = command_for(&args, root, &file.path, mode)?;
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::inherit());
    let out = cmd.output().map_err(|e| spawn_error(&args[0], e))?;
    Ok(OneshotOutput { status: out.status, stdout: String::from_utf8_lossy(&out.stdout).into_owned() })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars<'a>(file: &'a Path, root: &'a Path) -> Vars<'a> {
        Vars { prompt: "全文 with spaces", prompt_file: file, kickoff: "始めて", root }
    }

    #[test]
    fn expand_replaces_placeholders_without_resplitting() {
        let t: Vec<String> = ["claude", "--append-system-prompt", "{prompt}", "{kickoff}"].map(String::from).to_vec();
        let args = expand(&t, &vars(Path::new("/t/p.md"), Path::new("/r")));
        assert_eq!(args, vec!["claude", "--append-system-prompt", "全文 with spaces", "始めて"]);
    }

    #[test]
    fn expand_appends_prompt_when_template_has_none() {
        let t = shell_words::split("sh ./fake.sh --root {root}").unwrap();
        let args = expand(&t, &vars(Path::new("/t/p.md"), Path::new("/r")));
        assert_eq!(args, vec!["sh", "./fake.sh", "--root", "/r", "全文 with spaces"]);
    }

    #[test]
    fn expand_prompt_file_only() {
        let t = shell_words::split("agent --file {prompt_file}").unwrap();
        let args = expand(&t, &vars(Path::new("/t/p.md"), Path::new("/r")));
        assert_eq!(args, vec!["agent", "--file", "/t/p.md"]);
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
    fn default_templates_carry_the_prompt() {
        for k in [AgentKind::Claude, AgentKind::Codex, AgentKind::Agy] {
            assert!(k.interactive_template().iter().any(|a| a == "{prompt}"));
            assert!(k.oneshot_template().iter().any(|a| a == "{prompt}"));
            assert!(k.oneshot_write_template().iter().any(|a| a == "{prompt}"));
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
}
