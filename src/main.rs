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
use sakka::autocommit::{self, Outcome, RepoState, Skip};
use sakka::brief;
use sakka::busy;
use sakka::writing;
use sakka::answer;
use daihon_core::Project;

mod build_info;
mod source_hash;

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
    ///
    /// `--since` を省くと、いちばん新しい `sakka:` の commit の 1 つ前と比べる（直前の対話の差分）。
    /// `sakka:` の commit が 1 つもなければ HEAD と比べる。
    Summary {
        /// 比べる相手（git の ref）。
        #[arg(long)]
        since: Option<String>,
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
    /// 依頼のファイルを渡して、対話なしで 1 回だけエージェントに台本を書かせる。終わったら形式チェックと今回の差分を出す。
    ///
    /// 依頼のファイルは Markdown で、見出しの文に「やってほしいこと」を含む `## ` 見出しが要る。
    /// エージェントの聞きたかったことは `sakka-questions` の囲みから読み、問答の記録（`.daihon/` の下。git に入れない）に残す。
    /// 起動するコマンドは SAKKA_AGENT_ONESHOT_CMD で差し替えられる（SAKKA_AGENT_CMD は使わない）。
    Brief {
        /// 依頼のファイル（Markdown）。
        file: PathBuf,
        /// 標準出力に 1 つの JSON のオブジェクトだけを出す（人が読む文は標準エラーに出す）。
        #[arg(long)]
        json: bool,
        #[command(flatten)]
        agent: AgentArg,
    },
    /// `sakka brief` が返した質問に答えを渡して、前の問答を踏まえて台本の続きを 1 回だけ書かせる。
    ///
    /// 答えのファイルは JSON で、`answers` の配列に、1 つずつ `id`（質問の id）・`answer`（yes・no・other）・
    /// `text`（文。other のときは必須）・`by`（owner＝本人・proxy＝代理）を持つ。
    /// エージェントの会話を続ける機能は使わず、問答の記録（依頼・前の質問・答え）と今の台本を材料に新しく 1 回起動する。
    /// 起動の口・目印・形式チェック・commit・`--json` の出力の形は `sakka brief` と同じ。
    Answer {
        /// 答えのファイル（JSON）。
        file: PathBuf,
        /// 問答の id（`sakka brief` の出力の `session`、または `sakka sessions` に出る id）。
        #[arg(long)]
        session: String,
        /// 標準出力に 1 つの JSON のオブジェクトだけを出す（人が読む文は標準エラーに出す）。
        #[arg(long)]
        json: bool,
        #[command(flatten)]
        agent: AgentArg,
    },
    /// そのリポジトリの問答（`sakka brief`・`sakka answer` の記録）を、新しい順に、残っている質問と今回の差分の行つきで出す。
    Sessions {
        /// 1 つの JSON のオブジェクト（`sessions` の配列）で出す。
        #[arg(long)]
        json: bool,
    },
    /// 実行ファイルを作ったときの commit とソースのハッシュを出し、いまのソースと同じかを比べる（SAKKA_BUILD_SOURCE で比べる場所を差し替えられる）。
    BuildInfo {
        /// 1 つの JSON のオブジェクトで出す（name・version・commit・source・source_hash・source_hash_now・source_check）。
        #[arg(long)]
        json: bool,
    },
}

#[derive(Debug, Args, Default)]
struct AgentArg {
    /// 使うエージェント（省くと SAKKA_AGENT、なければ claude）。コマンドは SAKKA_AGENT_CMD で丸ごと差し替えられる。
    #[arg(long, value_enum)]
    agent: Option<AgentKind>,
    /// この回は台本の変更を commit しない（既定では、形式チェックが通ると台本の中身の変更だけを commit する）。
    #[arg(long)]
    no_commit: bool,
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
    let command = cli.command.unwrap_or(Cmd::Write(AgentArg::default()));
    // デーモンが修正ループを回しているあいだは、台本を書くコマンドを起動の前に断る（読むだけのコマンドは断らない）。
    if let Some((json, _)) = writes_script(&command)
        && let Some(mark) = busy::running(&root)
    {
        return Ok(refuse_busy(json, &mark));
    }
    // 台本を書くコマンドは、エージェントを起動する前に「書いている」印を置き、終わるとき（終了コードによらず）に消す。
    let _writing = writes_script(&command).and_then(|(_, name)| begin_writing(&root, name));
    match command {
        Cmd::Write(a) => cmd_session(&root, &a, Request::default()),
        Cmd::Consult { spike, finding, agent } => {
            if spike.is_none() && finding.is_none() {
                bail!("--spike <id> か --finding <id> を指定してください");
            }
            cmd_session(&root, &agent, Request { mode: Some(Mode::Consult), scenario: None, spike, finding })
        }
        Cmd::Prompt(p) => {
            let ws = Workspace::open(&root)?;
            let req = Request { mode: p.mode, scenario: p.scenario, spike: p.spike, finding: p.finding };
            print!("{}", prompt::build(&ws, &req)?);
            Ok(ExitCode::SUCCESS)
        }
        Cmd::Install { target } => cmd_install(&root, target),
        Cmd::Summary { since } => cmd_summary(&root, since.as_deref()),
        Cmd::Validate => {
            let ws = Workspace::open(&root)?;
            print!("{}", summary::render_validation(&ws));
            Ok(exit_for(&ws))
        }
        Cmd::Add { request, yes, agent } => cmd_add(&root, &request, yes, &agent),
        Cmd::Brief { file, json, agent } => cmd_brief(&root, &file, json, &agent),
        Cmd::Answer { file, session, json, agent } => cmd_answer(&root, &file, &session, json, &agent),
        Cmd::Sessions { json } => cmd_sessions(&root, json),
        Cmd::BuildInfo { json } => {
            build_info::run(json);
            Ok(ExitCode::SUCCESS)
        }
    }
}

/// 台本を書くコマンドなら `Some((--json の有無, 印に書くコマンドの名前))`、読むだけのコマンドなら `None`。
fn writes_script(cmd: &Cmd) -> Option<(bool, &'static str)> {
    match cmd {
        Cmd::Write(_) => Some((false, "write")),
        Cmd::Consult { .. } => Some((false, "consult")),
        Cmd::Add { .. } => Some((false, "add")),
        Cmd::Brief { json, .. } => Some((*json, "brief")),
        Cmd::Answer { json, .. } => Some((*json, "answer")),
        Cmd::Prompt(_) | Cmd::Install { .. } | Cmd::Summary { .. } | Cmd::Validate | Cmd::Sessions { .. } | Cmd::BuildInfo { .. } => None,
    }
}

/// 「書いている」印を置く。リポジトリのフォルダが無いときは置かない（あとの読み込みがエラーを出す）。
/// 置けないときは、知らせるだけで書くのは止めない。
fn begin_writing(root: &Path, command: &str) -> Option<writing::Guard> {
    if !root.is_dir() {
        return None;
    }
    match writing::begin(root, command) {
        Ok(g) => Some(g),
        Err(e) => {
            eprintln!("注意: 書いている印（{}）を置けませんでした: {e:#}", writing::WRITING_FILE);
            None
        }
    }
}

/// 回しているあいだの断り（エージェントを起動せず、何も書き換えずに終了コード 75 で終わる）。
fn refuse_busy(json: bool, mark: &busy::Running) -> ExitCode {
    let message = mark.message();
    if json {
        print_json(&serde_json::json!({ "ok": false, "busy": mark.to_json(), "error": message }));
    }
    eprintln!("{message}");
    ExitCode::from(busy::EXIT_BUSY)
}

/// 実行時ディレクトリ（`.daihon.toml` の `state_dir`。指示のファイルと問答の記録の置き場）。
fn state_dir(ws: &Workspace) -> PathBuf {
    ws.root.join(&ws.config.state_dir)
}

fn exit_for(ws: &Workspace) -> ExitCode {
    match &ws.project {
        Some(p) if p.report.errors() > 0 => ExitCode::from(1),
        _ => ExitCode::SUCCESS,
    }
}

/// エージェントを対話で起動し、終わったら形式チェックと差分を出す（write・consult）。
fn cmd_session(root: &Path, args: &AgentArg, req: Request) -> Result<ExitCode> {
    let kind = AgentKind::resolve(args.agent)?;
    let ws = Workspace::open(root)?;
    let start = autocommit::Before::capture(&ws.root, &ws.script_dir());
    let before = &start.snapshot;
    let human_mark = summary::HumanLogMark::capture(&ws.root);
    let text = prompt::build(&ws, &req)?;
    let template = agent::interactive_command(kind)?;
    let launch = agent::prepare(&template, &text, &prompt::kickoff(&req), &ws.root, &state_dir(&ws), false)?;
    eprintln!("Sakka: `{}` を起動します（モード: {}）。終わったら形式チェックと今回の差分を出します。", template.program(), req.mode().as_str());
    let status = agent::run_interactive(launch, &ws.root, req.mode().as_str())?;
    if !status.success() {
        eprintln!("注意: エージェントが終了コード {:?} で終わりました。", status.code());
    }

    let after = Workspace::open(&ws.root)?;
    println!();
    println!("── Sakka の締め ──");
    print!("{}", summary::render_validation(&after));
    if let Some(project) = after.v2() {
        let old = Project::load_v2_or_empty(before, &project.script.dir);
        print!("{}", Summary::new(&old, project).render("対話の前と比べて"));
        let changed = summary::state_changes(before, &summary::snapshot(&after.root, &project.script.dir), &project.script.dir);
        let (human, other) = summary::split_human_records(&after.root, &human_mark, changed);
        if !other.is_empty() {
            println!("注意: Sakka が書かない場所（state/）が対話のあいだに変わりました。意図しない変更なら元に戻してください:");
            for c in other {
                println!("  {c}");
            }
        }
        if !human.is_empty() {
            println!("人の記録が対話のあいだにありました（daihon check・daihon approve・ページのボタン。戻さなくてかまいません）:");
            for c in human {
                println!("  {c}");
            }
        }
    }
    let skip = if args.no_commit {
        Some(Skip::NoCommitFlag)
    } else if !status.success() {
        Some(Skip::AgentFailed)
    } else {
        None
    };
    let committed = commit_script(&after, &start, skip, req.mode().as_str());
    print_skill_dir_notices(&after);
    Ok(if committed { exit_for(&after) } else { ExitCode::from(1) })
}

/// 締めの最後に、台本の中身の変更だけを commit する（`skip` があれば理由を出すだけ）。
/// 戻り値は、commit を試して git が失敗したときだけ `false`。
fn commit_script(after: &Workspace, start: &autocommit::Before, skip: Option<Skip>, mode: &str) -> bool {
    let has_errors = after.project.as_ref().is_some_and(|p| p.report.errors() > 0);
    let skip = skip.or(has_errors.then_some(Skip::ValidationErrors));
    if let Some(skip) = skip {
        println!("{}", skip.message());
        return true;
    }
    // v2 の台本がない（書かなかった・v1 のまま）ときは、commit するものがない。
    let Some(project) = after.v2() else { return true };
    let include_config = !start.config_existed && after.has_config_file;
    let session_old = Project::load_v2_or_empty(&start.snapshot, &project.script.dir);
    match autocommit::commit(&after.root, &project.script.dir, project, Some(&session_old), include_config, start.gitignore_clean, mode) {
        Ok(report) => {
            print!("{}", report.render());
            true
        }
        Err(e) => {
            println!("台本の変更を commit できませんでした: {e:#}");
            false
        }
    }
}

/// 締めの最後に、Sakka のスキルのフォルダが追跡も無視もされていなければ、どうするかを 1 行で出す。
fn print_skill_dir_notices(after: &Workspace) {
    for line in autocommit::skill_dir_notices(&after.root) {
        println!("{line}");
    }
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

fn cmd_summary(root: &Path, since: Option<&str>) -> Result<ExitCode> {
    let ws = Workspace::open(root)?;
    let Some(project) = ws.v2() else { bail!("`sakka summary` は v2 の台本があるリポジトリで使います") };
    let dir = &project.script.dir;
    // commit がまだ無いリポジトリの HEAD は、空の台本とみなす（無い名前の比べる相手は今までどおりエラー）。
    let unborn_label = "commit がまだ無いので、空の台本と比べて";
    if let Some(since) = since {
        if since == "HEAD" && autocommit::head_is_unborn(&ws.root) {
            print!("{}", Summary::new(&Project::empty_v2(dir), project).render(unborn_label));
            return Ok(ExitCode::SUCCESS);
        }
        let old = Project::at_git_rev(&ws.root, since, dir)?;
        print!("{}", Summary::new(&old, project).render(&format!("{since} と比べて")));
        return Ok(ExitCode::SUCCESS);
    }
    match autocommit::find_repo(&ws.root)? {
        RepoState::Tracked { .. } => {}
        RepoState::NotARepo => bail!("台本のフォルダが git の管理下にないので、比べる相手がありません（Sakka で書くと git を始めて commit します）"),
        RepoState::IgnoredByParent { .. } => {
            bail!("台本のフォルダは親のリポジトリで無視されていて、自分の git もないので、比べる相手がありません（Sakka で書くと git を始めて commit します）")
        }
    }
    let (old, label) = match autocommit::last_sakka_commit(&ws.root)? {
        Some((hash, true)) => {
            let short = autocommit::short(&ws.root, &hash);
            (Project::at_git_rev(&ws.root, &format!("{hash}^"), dir)?, format!("いちばん新しい sakka: の commit {short} の 1 つ前と比べて"))
        }
        Some((hash, false)) => {
            let short = autocommit::short(&ws.root, &hash);
            (Project::empty_v2(dir), format!("いちばん新しい sakka: の commit {short} より前は無いので、空の台本と比べて"))
        }
        None if autocommit::head_is_unborn(&ws.root) => (Project::empty_v2(dir), unborn_label.to_string()),
        None => (Project::at_git_rev(&ws.root, "HEAD", dir)?, "HEAD と比べて".to_string()),
    };
    print!("{}", Summary::new(&old, project).render(&label));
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

fn cmd_add(root: &Path, request: &str, yes: bool, args: &AgentArg) -> Result<ExitCode> {
    let kind = AgentKind::resolve(args.agent)?;
    let ws = Workspace::open(root)?;
    let start = autocommit::Before::capture(&ws.root, &ws.script_dir());
    let Some(project) = ws.v2() else { bail!("`sakka add` は v2 の台本があるリポジトリで使います（新しく作るなら `sakka write`）") };
    let template = agent::oneshot_command(kind)?;
    let launch = agent::prepare(&template, &add::build_prompt(&ws, request), prompt::LEAD_ADD, &ws.root, &state_dir(&ws), true)?;
    let (output, read) = agent::run_oneshot(launch, &ws.root, "add")?;
    // 読み落としがあれば、形式チェックを通らない案と同じに、案を書かない。
    if let Some(line) = read.message() {
        println!("{line}");
        println!("指示のファイルを読みきっていない答えなので、案を書きません。");
        return Ok(ExitCode::from(1));
    }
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
    let committed = commit_script(&after, &start, args.no_commit.then_some(Skip::NoCommitFlag), "add");
    print_skill_dir_notices(&after);
    Ok(if committed { exit_for(&after) } else { ExitCode::from(1) })
}

/// 人が読む文の出し先（`--json` のときは標準エラー）。
struct Say {
    to_stderr: bool,
}

impl Say {
    fn text(&self, s: &str) {
        if self.to_stderr {
            eprint!("{s}");
        } else {
            print!("{s}");
        }
    }

    fn line(&self, s: &str) {
        self.text(&format!("{s}\n"));
    }
}

fn print_json(v: &serde_json::Value) {
    println!("{}", serde_json::to_string_pretty(v).unwrap_or_else(|_| v.to_string()));
}

/// `sakka brief`・`sakka answer` の 1 回の起動の結果（締めまで済んだもの）。
struct Round {
    counts: brief::ValidateCounts,
    changes: Vec<String>,
    /// 今回の差分で足した・変えた・見送った・消したシナリオの id（差分の項目から作る）。
    changed_ids: summary::ChangedIds,
    approvals: Vec<String>,
    /// 起動の前に承認済みだったのに、中身が変わったペルソナ（知らせるだけ）。
    approved_personas_changed: Vec<String>,
    commit: brief::CommitInfo,
    commit_failed: bool,
    agent_ok: bool,
    exit_code: Option<i32>,
    stdout: String,
    /// 今回エージェントが出した質問（id は `q1` からの仮の番号）。
    questions: Vec<brief::Question>,
    notes: Vec<String>,
    /// 読み落としの確かめ（1 回きりの既定の起動だけ確かめる）。
    read: agent::ReadCheck,
}

impl Round {
    /// 形式チェックのエラーが無く、読み落としも無い。
    fn ok(&self) -> bool {
        self.counts.errors == 0 && self.read.ok
    }
}

/// エージェントを対話なしで 1 回だけ起動し、形式チェック・今回の差分・commit まで済ませる（`brief`・`answer` で同じ）。
fn run_round(ws: &Workspace, launch: agent::Launch, args: &AgentArg, say: &Say, mode: &str, session: &str) -> Result<Round> {
    let start = autocommit::Before::capture(&ws.root, &ws.script_dir());
    let human_mark = summary::HumanLogMark::capture(&ws.root);
    let program = launch.args.first().cloned().unwrap_or_default();
    say.line(&format!("Sakka: `{program}` を対話なしで 1 回だけ起動します（問答 {session}）。終わったら形式チェックと今回の差分を出します。"));
    let run = agent::run_oneshot_capture(launch, &ws.root, mode)?;
    let agent_ok = run.status.success();
    if !agent_ok {
        say.line(&format!("注意: エージェントが終了コード {:?} で終わりました。", run.status.code()));
    }
    if let Some(line) = run.read.message() {
        say.line(&line);
    }

    let after = Workspace::open(&ws.root)?;
    say.line("── Sakka の締め ──");
    say.text(&summary::render_validation(&after));
    let counts = after
        .project
        .as_ref()
        .map(|p| brief::ValidateCounts { errors: p.report.errors(), warnings: p.report.warnings() })
        .unwrap_or_default();
    let mut changes: Vec<String> = Vec::new();
    let mut changed_ids = summary::ChangedIds::default();
    let mut approvals: Vec<String> = Vec::new();
    let mut approved_personas_changed: Vec<String> = Vec::new();
    if let Some(project) = after.v2() {
        let old = Project::load_v2_or_empty(&start.snapshot, &project.script.dir);
        let diff = Summary::new(&old, project);
        say.text(&diff.render("起動の前と比べて"));
        changes = daihon_core::render_diff(&diff.entries).lines().map(str::to_string).filter(|l| !l.trim().is_empty()).collect();
        changed_ids = summary::ChangedIds::from_entries(&diff.entries);
        approvals = diff.personas.iter().map(|p| format!("daihon approve persona {p}")).collect();
        approved_personas_changed = diff.approved_changed.clone();
        let changed = summary::state_changes(&start.snapshot, &summary::snapshot(&after.root, &project.script.dir), &project.script.dir);
        let (human, other) = summary::split_human_records(&after.root, &human_mark, changed);
        if !other.is_empty() {
            say.line("注意: Sakka が書かない場所（state/）が起動のあいだに変わりました。意図しない変更なら元に戻してください:");
            for c in other {
                say.line(&format!("  {c}"));
            }
        }
        if !human.is_empty() {
            say.line("人の記録が起動のあいだにありました（daihon check・daihon approve・ページのボタン。戻さなくてかまいません）:");
            for c in human {
                say.line(&format!("  {c}"));
            }
        }
    }

    // 形式チェックのエラーが残ったら commit しない。エラーが 0 なら、質問が残っていても commit する。
    let skip = if args.no_commit {
        Some(Skip::NoCommitFlag)
    } else if !agent_ok {
        Some(Skip::AgentFailed)
    } else if counts.errors > 0 {
        Some(Skip::ValidationErrors)
    } else if !run.read.ok {
        Some(Skip::ReadMissed)
    } else {
        None
    };
    let mut commit = brief::CommitInfo::default();
    let mut commit_failed = false;
    match (skip, after.v2()) {
        (Some(skip), _) => say.line(skip.message()),
        (None, None) => {}
        (None, Some(project)) => {
            let include_config = !start.config_existed && after.has_config_file;
            let session_old = Project::load_v2_or_empty(&start.snapshot, &project.script.dir);
            match autocommit::commit(&after.root, &project.script.dir, project, Some(&session_old), include_config, start.gitignore_clean, mode) {
                Ok(report) => {
                    say.text(&report.render());
                    if matches!(report.outcome, Outcome::Committed { .. }) {
                        commit = brief::CommitInfo { made: true, id: autocommit::head_id(&after.root) };
                    }
                }
                Err(e) => {
                    say.line(&format!("台本の変更を commit できませんでした: {e:#}"));
                    commit_failed = true;
                }
            }
        }
    }
    for line in autocommit::skill_dir_notices(&after.root) {
        say.line(&line);
    }

    let (questions, notes) = brief::parse_questions(&run.stdout);
    for n in &notes {
        say.line(&format!("注意: {n}"));
    }
    Ok(Round {
        counts,
        changes,
        changed_ids,
        approvals,
        approved_personas_changed,
        commit,
        commit_failed,
        agent_ok,
        exit_code: run.status.code(),
        stdout: run.stdout,
        questions,
        notes,
        read: run.read,
    })
}

/// 起動の前に断るとき（`--json` なら `ok: false` の JSON も出す）。終了コードは 2。
fn refuse(json: bool, e: &anyhow::Error) -> ExitCode {
    if json {
        print_json(&serde_json::json!({ "ok": false, "error": format!("{e:#}") }));
    }
    eprintln!("エラー: {e:#}");
    ExitCode::from(2)
}

/// 締めの最後の、残っている質問と記録の場所の表示と、`--json` の出力（`brief`・`answer` で同じ形）。
/// `answered_by` は `answer` のときだけ（答えた側と、代理の答えに添えた目印の値）。
#[allow(clippy::too_many_arguments)]
fn finish_round(
    say: &Say,
    json: bool,
    round: &Round,
    questions: &[brief::Question],
    session: &str,
    session_dir: &Path,
    heading: &str,
    answered_by: Option<serde_json::Value>,
) -> ExitCode {
    if questions.is_empty() {
        say.line(&format!("{heading}: なし"));
    } else {
        say.line(&format!("{heading}:"));
        for q in questions {
            say.line(&format!("  [{}] {}（推し: {}。理由: {}）", q.id, q.question, q.recommend, q.reason));
        }
    }
    say.line(&format!("問答の記録: {}", session_dir.display()));
    let ok = round.ok();
    if json {
        let mut out = serde_json::json!({
            "ok": ok,
            "validate": { "errors": round.counts.errors, "warnings": round.counts.warnings },
            "changes": round.changes,
            "changed_ids": round.changed_ids,
            "questions": questions,
            "approvals": round.approvals,
            "approved_personas_changed": round.approved_personas_changed,
            "commit": { "made": round.commit.made, "id": round.commit.id },
            "session": session,
            "session_dir": session_dir.display().to_string(),
            "agent": { "exit_code": round.exit_code, "success": round.agent_ok },
            "notes": round.notes,
            "read": round.read,
        });
        if let (Some(by), Some(o)) = (answered_by, out.as_object_mut()) {
            o.insert("answered_by".into(), by);
        }
        print_json(&out);
    }
    if ok && round.agent_ok && !round.commit_failed { ExitCode::SUCCESS } else { ExitCode::from(1) }
}

fn cmd_brief(root: &Path, file: &Path, json: bool, args: &AgentArg) -> Result<ExitCode> {
    let say = Say { to_stderr: json };
    // 依頼のファイルの形を確かめてから起動する（無い・空・見出しが無ければ起動しない）。
    let prepared = (|| -> Result<_> {
        let text = brief::read_brief(file)?;
        let kind = AgentKind::resolve(args.agent)?;
        let template = agent::oneshot_write_command(kind)?;
        let ws = Workspace::open(root)?;
        Ok((text, template, ws))
    })();
    let (text, template, ws) = match prepared {
        Ok(v) => v,
        Err(e) => return Ok(refuse(json, &e)),
    };

    // 指示のファイルを置いてから問答を始める（全文を差し込むテンプレートが大きすぎて止めるときは、問答を残さない）。
    let prompt_text = prompt::build_brief(&ws, &text);
    let launch = match agent::prepare(&template, &prompt_text, prompt::LEAD_BRIEF, &ws.root, &state_dir(&ws), true) {
        Ok(l) => l,
        Err(e) => return Ok(refuse(json, &e)),
    };
    let (session, at, session_dir) = brief::start_session(&ws, &text)?;
    let round = run_round(&ws, launch, args, &say, "brief", &session)?;
    let questions = round.questions.clone();
    let record = brief::SessionRecord {
        session: session.clone(),
        at: at.clone(),
        ok: round.ok(),
        validate: round.counts,
        questions: questions.clone(),
        changes: round.changes.clone(),
        changed_ids: round.changed_ids.clone(),
        approvals: round.approvals.clone(),
        approved_personas_changed: round.approved_personas_changed.clone(),
        commit: round.commit.clone(),
        asked: questions.clone(),
        answers: Vec::new(),
        round: 1,
        updated: Some(at),
    };
    brief::save_session(&session_dir, &record, &round.stdout)?;
    Ok(finish_round(&say, json, &round, &questions, &session, &session_dir, "聞きたかったこと", None))
}

fn cmd_answer(root: &Path, file: &Path, session: &str, json: bool, args: &AgentArg) -> Result<ExitCode> {
    let say = Say { to_stderr: json };
    // 呼び手の目印。あれば、本人の答え（by が owner）は渡せず、代理の答えに目印の値を添える。
    let mark = answer::caller_mark(std::env::var(agent::ENV_DAIHON_AGENT).ok().as_deref());
    // 答えのファイルと問答を、起動の前に全部確かめる（合わなければ起動せず、何も書き換えない）。
    let prepared = (|| -> Result<_> {
        let ws = Workspace::open(root)?;
        let (record, dir) = brief::load_session(&ws, session)?;
        let answers = answer::read_answers(file, &record)?;
        if let Some(why) = answer::owner_refusal(&answers, mark.as_deref()) {
            bail!("{why}");
        }
        let brief_text = std::fs::read_to_string(dir.join(brief::BRIEF_FILE))
            .map_err(|e| anyhow::anyhow!("問答 {session} の依頼の本文を読めません: {}（{e}）", dir.join(brief::BRIEF_FILE).display()))?;
        let kind = AgentKind::resolve(args.agent)?;
        let template = agent::oneshot_write_command(kind)?;
        Ok((ws, record, dir, answers, brief_text, template))
    })();
    let (ws, record, session_dir, answers, brief_text, template) = match prepared {
        Ok(v) => v,
        Err(e) => return Ok(refuse(json, &e)),
    };

    let now = brief::now_rfc3339();
    let this_round = record.round.max(1) + 1;
    let asked = record.all_asked();
    let new_answers = answer::to_records(&answers, &record, &now, this_round, mark.as_deref());
    let answered_by = answer::answered_by(&new_answers);
    let unanswered = answer::unanswered(&record, &answers);
    let prompt_text = prompt::build_answer(
        &ws,
        &prompt::AnswerInput { brief: &brief_text, asked: &asked, earlier: &record.answers, now: &new_answers, unanswered: &unanswered },
    );
    let launch = match agent::prepare(&template, &prompt_text, prompt::LEAD_ANSWER, &ws.root, &state_dir(&ws), true) {
        Ok(l) => l,
        Err(e) => return Ok(refuse(json, &e)),
    };
    let round = run_round(&ws, launch, args, &say, "answer", session)?;

    // 残る質問: 答えていない前の質問（前と同じ id）と、今回出た新しい質問（前の id と重ならない id）。
    let fresh = brief::renumber_after(round.questions.clone(), &asked);
    let mut questions = unanswered;
    questions.extend(fresh.iter().cloned());
    let mut all_asked = asked;
    all_asked.extend(fresh);
    let mut all_answers = record.answers.clone();
    all_answers.extend(new_answers);
    let updated = brief::SessionRecord {
        session: record.session.clone(),
        at: record.at.clone(),
        ok: round.ok(),
        validate: round.counts,
        questions: questions.clone(),
        changes: round.changes.clone(),
        changed_ids: round.changed_ids.clone(),
        approvals: round.approvals.clone(),
        approved_personas_changed: round.approved_personas_changed.clone(),
        commit: round.commit.clone(),
        asked: all_asked,
        answers: all_answers,
        round: this_round,
        updated: Some(now),
    };
    brief::save_session(&session_dir, &updated, &round.stdout)?;
    Ok(finish_round(&say, json, &round, &questions, session, &session_dir, "残っている質問", Some(answered_by)))
}

fn cmd_sessions(root: &Path, json: bool) -> Result<ExitCode> {
    let ws = Workspace::open(root)?;
    let records = brief::list_sessions(&ws);
    if json {
        let sessions: Vec<serde_json::Value> = records
            .iter()
            .map(|r| {
                serde_json::json!({
                    "session": r.session,
                    "at": r.at,
                    "ok": r.ok,
                    "questions": r.questions,
                    "changes": r.changes,
                    "changed_ids": r.changed_ids,
                    "approvals": r.approvals,
                    "commit": { "made": r.commit.made, "id": r.commit.id },
                })
            })
            .collect();
        print_json(&serde_json::json!({ "sessions": sessions }));
    } else {
        print!("{}", brief::render_sessions(&records));
    }
    Ok(ExitCode::SUCCESS)
}
