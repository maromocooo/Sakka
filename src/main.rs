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
    /// そのリポジトリの問答（`sakka brief` の記録）を、新しい順に、残っている質問と今回の差分の行つきで出す。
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
    match cli.command.unwrap_or(Cmd::Write(AgentArg::default())) {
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
        Cmd::Sessions { json } => cmd_sessions(&root, json),
        Cmd::BuildInfo { json } => {
            build_info::run(json);
            Ok(ExitCode::SUCCESS)
        }
    }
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
        Err(e) => {
            if json {
                print_json(&serde_json::json!({ "ok": false, "error": format!("{e:#}") }));
            }
            eprintln!("エラー: {e:#}");
            return Ok(ExitCode::from(2));
        }
    };

    let start = autocommit::Before::capture(&ws.root, &ws.script_dir());
    let human_mark = summary::HumanLogMark::capture(&ws.root);
    let (session, at, session_dir) = brief::start_session(&ws, &text)?;
    let prompt_text = prompt::build_brief(&ws, &text);
    say.line(&format!("Sakka: `{}` を対話なしで 1 回だけ起動します（問答 {session}）。終わったら形式チェックと今回の差分を出します。", template[0]));
    let run = agent::run_oneshot_capture(&template, &prompt_text, &ws.root, "brief")?;
    let agent_ok = run.status.success();
    if !agent_ok {
        say.line(&format!("注意: エージェントが終了コード {:?} で終わりました。", run.status.code()));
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
    let mut approvals: Vec<String> = Vec::new();
    if let Some(project) = after.v2() {
        let old = Project::load_v2_or_empty(&start.snapshot, &project.script.dir);
        let diff = Summary::new(&old, project);
        say.text(&diff.render("起動の前と比べて"));
        changes = daihon_core::render_diff(&diff.entries).lines().map(str::to_string).filter(|l| !l.trim().is_empty()).collect();
        approvals = diff.personas.iter().map(|p| format!("daihon approve persona {p}")).collect();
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
            match autocommit::commit(&after.root, &project.script.dir, project, Some(&session_old), include_config, start.gitignore_clean, "brief") {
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
    let ok = counts.errors == 0;
    let record = brief::SessionRecord {
        session: session.clone(),
        at,
        ok,
        validate: counts,
        questions: questions.clone(),
        changes: changes.clone(),
        approvals: approvals.clone(),
        commit: commit.clone(),
    };
    brief::save_session(&session_dir, &record, &run.stdout)?;

    if questions.is_empty() {
        say.line("聞きたかったこと: なし");
    } else {
        say.line("聞きたかったこと:");
        for q in &questions {
            say.line(&format!("  [{}] {}（推し: {}。理由: {}）", q.id, q.question, q.recommend, q.reason));
        }
    }
    say.line(&format!("問答の記録: {}", session_dir.display()));

    if json {
        print_json(&serde_json::json!({
            "ok": ok,
            "validate": { "errors": counts.errors, "warnings": counts.warnings },
            "changes": changes,
            "questions": questions,
            "approvals": approvals,
            "commit": { "made": commit.made, "id": commit.id },
            "session": session,
            "session_dir": session_dir.display().to_string(),
            "agent": { "exit_code": run.status.code(), "success": agent_ok },
            "notes": notes,
        }));
    }
    Ok(if ok && agent_ok && !commit_failed { ExitCode::SUCCESS } else { ExitCode::from(1) })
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
