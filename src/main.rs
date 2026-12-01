use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Result, bail};
use clap::{Args, Parser, Subcommand};

use sakka::agent::{self, AgentKind};
use sakka::context::Workspace;
use sakka::install::{self, Target};
use sakka::prompt::{self, Mode, Request};
use sakka::summary::{self, Summary};
use sakka::add;

/// Sakka: ユーザーと対話しながら Daihon v2 の台本を書く。
///
/// サブコマンドを省くと `write` になる。
#[derive(Debug, Parser)]
#[command(name = "sakka", version, about, long_about = None)]
struct Cli {
    /// 対象のリポジトリのルート（`.daihon.toml` のあるディレクトリ）。
    #[arg(long, global = true, default_value = ".")]
    root: PathBuf,

    #[command(subcommand)]
    command: Option<Cmd>,
}

#[derive(Debug, Subcommand)]
enum Cmd {
    /// エージェントを対話で起動して台本を書く（既定のコマンド）。終わったら形式チェックと今回の差分を出す。
    Write(AgentArg),
    /// 組み立てたプロンプト（スキル＋このセッションでやること＋今の台本の要約＋仕様の本文）を出す。
    Prompt(PromptArgs),
    /// スキルをリポジトリに入れる（Claude Code は .claude/skills/sakka/、Codex と agy は .agents/skills/sakka/）。
    Install {
        #[arg(long, value_enum)]
        target: Target,
    },
    /// 今回足した・変えたシナリオを 1 行ずつ出す（仕様 21 章）。
    Summary {
        /// 比べる相手（git の ref）。
        #[arg(long, default_value = "HEAD")]
        since: String,
    },
    /// 先行調査の結果や発見を文脈に入れて、相談のモードで対話を起動する。
    Consult {
        /// 先行調査の id。
        #[arg(long, conflicts_with = "finding")]
        spike: Option<String>,
        /// 発見の id（state/findings/<id>.json）。
        #[arg(long)]
        finding: Option<String>,
        #[command(flatten)]
        agent: AgentArg,
    },
    /// 形式チェックの結果を出す（daihon-core で読む。`daihon validate` が無いときの代わり）。
    Validate,
    /// 自然言語の要望から、一覧に 1 行足す案を出し、確認のうえ書く（非対話で 1 回だけエージェントを呼ぶ）。
    Add {
        /// 足したいシナリオの要望。
        request: String,
        /// 確認を求めずに書く。
        #[arg(long)]
        yes: bool,
        #[command(flatten)]
        agent: AgentArg,
    },
}

#[derive(Debug, Args, Default)]
struct AgentArg {
    /// 使うエージェント（省くと SAKKA_AGENT、なければ claude）。コマンドは SAKKA_AGENT_CMD で丸ごと差し替えられる。
    #[arg(long, value_enum)]
    agent: Option<AgentKind>,
}

#[derive(Debug, Args)]
struct PromptArgs {
    /// モード（省くと write。--spike・--finding があれば consult）。
    #[arg(long, value_enum)]
    mode: Option<Mode>,
    /// 詳細のモードで対象にするシナリオ。
    #[arg(long)]
    scenario: Option<String>,
    /// 相談のモードで対象にする先行調査。
    #[arg(long)]
    spike: Option<String>,
    /// 相談のモードで対象にする発見。
    #[arg(long)]
    finding: Option<String>,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("エラー: {e:#}");
            ExitCode::from(2)
        }
    }
}

fn run(cli: Cli) -> Result<ExitCode> {
    let root = cli.root;
    match cli.command.unwrap_or(Cmd::Write(AgentArg::default())) {
        Cmd::Write(a) => cmd_session(&root, a.agent, Request::default()),
        Cmd::Consult { spike, finding, agent } => {
            if spike.is_none() && finding.is_none() {
                bail!("--spike <id> か --finding <id> を指定してください");
            }
            cmd_session(&root, agent.agent, Request { mode: Some(Mode::Consult), scenario: None, spike, finding })
        }
        Cmd::Prompt(p) => {
            let ws = Workspace::open(&root)?;
            let req = Request { mode: p.mode, scenario: p.scenario, spike: p.spike, finding: p.finding };
            print!("{}", prompt::build(&ws, &req)?);
            Ok(ExitCode::SUCCESS)
        }
        Cmd::Install { target } => cmd_install(&root, target),
        Cmd::Summary { since } => cmd_summary(&root, &since),
        Cmd::Validate => {
            let ws = Workspace::open(&root)?;
            print!("{}", summary::render_validation(&ws));
            Ok(exit_for(&ws))
        }
        Cmd::Add { request, yes, agent } => cmd_add(&root, &request, yes, agent.agent),
    }
}

fn exit_for(ws: &Workspace) -> ExitCode {
    match &ws.project {
        Some(p) if p.report.errors() > 0 => ExitCode::from(1),
        _ => ExitCode::SUCCESS,
    }
}

/// エージェントを対話で起動し、終わったら形式チェックと差分を出す（write・consult）。
fn cmd_session(root: &Path, flag: Option<AgentKind>, req: Request) -> Result<ExitCode> {
    let kind = AgentKind::resolve(flag)?;
    let ws = Workspace::open(root)?;
    let dir = ws.script_dir();
    let before = summary::snapshot(&ws.root, &dir);
    let text = prompt::build(&ws, &req)?;
    let template = agent::interactive_command(kind)?;
    eprintln!("Sakka: `{}` を起動します（モード: {}）。終わったら形式チェックと今回の差分を出します。", template[0], req.mode().as_str());
    let status = agent::run_interactive(&template, &text, &prompt::kickoff(&req), &ws.root, req.mode().as_str())?;
    if !status.success() {
        eprintln!("注意: エージェントが終了コード {:?} で終わりました。", status.code());
    }

    let after = Workspace::open(&ws.root)?;
    println!();
    println!("── Sakka の締め ──");
    print!("{}", summary::render_validation(&after));
    if let Some(project) = after.v2() {
        let old = summary::old_project(&before, &project.script.dir);
        print!("{}", Summary::new(&old, project).render("対話の前と比べて"));
        let changed = summary::state_changes(&before, &summary::snapshot(&after.root, &project.script.dir), &project.script.dir);
        if !changed.is_empty() {
            println!("注意: Sakka が書かない場所（state/）が対話のあいだに変わりました。意図しない変更なら元に戻してください:");
            for c in changed {
                println!("  {c}");
            }
        }
    }
    Ok(exit_for(&after))
}

fn cmd_install(root: &Path, target: Target) -> Result<ExitCode> {
    let root = root.canonicalize().map_err(|e| anyhow::anyhow!("リポジトリが見つかりません: {} ({e})", root.display()))?;
    for (rel, status) in install::install(target, &root)? {
        println!("{}: {}", status.label(), rel.display());
    }
    println!(
        "Sakka のスキルを {} に入れました。エージェントで「台本を書きたい」と頼むと使われます（形式の仕様は `daihon spec` で読みます）。",
        target.skill_dir()
    );
    Ok(ExitCode::SUCCESS)
}

fn cmd_summary(root: &Path, since: &str) -> Result<ExitCode> {
    let ws = Workspace::open(root)?;
    let Some(project) = ws.v2() else { bail!("`sakka summary` は v2 の台本があるリポジトリで使います") };
    let mem = summary::git_source_at(&ws.root, since, &project.script.dir)?;
    let old = summary::old_project(&mem, &project.script.dir);
    print!("{}", Summary::new(&old, project).render(&format!("{since} と比べて")));
    Ok(ExitCode::SUCCESS)
}

fn confirm(question: &str) -> bool {
    print!("{question} [y/N]: ");
    let _ = io::stdout().flush();
    // 端末でなくても 1 行だけ読む（pipe から答えを渡せる）。入力がなければ「いいえ」。
    let mut line = String::new();
    if io::stdin().lock().read_line(&mut line).is_err() {
        return false;
    }
    matches!(line.trim().to_ascii_lowercase().as_str(), "y" | "yes" | "はい")
}

fn cmd_add(root: &Path, request: &str, yes: bool, flag: Option<AgentKind>) -> Result<ExitCode> {
    let kind = AgentKind::resolve(flag)?;
    let ws = Workspace::open(root)?;
    let Some(project) = ws.v2() else { bail!("`sakka add` は v2 の台本があるリポジトリで使います（新しく作るなら `sakka write`）") };
    let template = agent::oneshot_command(kind)?;
    let output = agent::run_oneshot(&template, &add::build_prompt(&ws, request), &ws.root)?;
    let proposal = add::propose(&ws, project, &output)?;
    print!("{}", add::render_proposal(&proposal));
    let errors = add::new_errors(&ws, project, &proposal);
    if !errors.is_empty() {
        println!("この案は形式チェックを通らないので書きません:");
        for e in errors {
            println!("  {e}");
        }
        return Ok(ExitCode::from(1));
    }
    if !yes && !confirm(&format!("{} に書きますか？", proposal.list_path)) {
        println!("書きませんでした。");
        return Ok(ExitCode::SUCCESS);
    }
    print!("{}", add::write(&ws, project, &proposal)?);
    let after = Workspace::open(&ws.root)?;
    print!("{}", summary::render_validation(&after));
    Ok(exit_for(&after))
}
