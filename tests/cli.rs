//! `sakka` の CLI の統合テスト。本物のエージェントは起動しない（偽のエージェントのシェルスクリプトを差す）。
//!
//! 見本は `tests/fixtures/example-v2`（Daihon の `examples/v2` の写し）。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_sakka");

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/example-v2")
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for e in fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let dest = to.join(e.file_name());
        if e.path().is_dir() {
            copy_dir(&e.path(), &dest);
        } else {
            fs::copy(e.path(), &dest).unwrap();
        }
    }
}

/// 見本の写しを一時ディレクトリに作る。
fn example_copy() -> (tempfile::TempDir, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("repo");
    copy_dir(&fixture(), &root);
    (tmp, root)
}

/// 一時ディレクトリの外の git リポジトリ（親の Gekidan など）を拾わないための境目。
fn ceiling(root: &Path) -> String {
    root.parent().unwrap().to_string_lossy().into_owned()
}

/// テスト用の git の設定（名義だけ）。使う人の `~/.gitconfig`（名義・署名など）を拾わないように、
/// `sakka` はいつもこれを `GIT_CONFIG_GLOBAL` にして動かす（名義なしを試すときは `/dev/null` で上書きする）。
///
/// 全部のテストで共有するので、並列に走るほかのテストが書きかけ（空）を読まないように、
/// 書くのは最初の 1 回だけにし、さらに別の名前で書き終えてから名前を変えて置く
/// （同じ target を使う別の `cargo test` が同時に走っても、空のファイルは見えない）。
fn test_gitconfig() -> PathBuf {
    static PATH: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    PATH.get_or_init(|| {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"));
        let path = dir.join("sakka-test.gitconfig");
        let tmp = dir.join(format!("sakka-test.gitconfig.{}.tmp", std::process::id()));
        fs::write(&tmp, "[user]\n\tname = sakka-test\n\temail = sakka-test@example.invalid\n[commit]\n\tgpgsign = false\n").unwrap();
        fs::rename(&tmp, &path).unwrap();
        path
    })
    .clone()
}

fn sakka(root: &Path, args: &[&str], env: &[(&str, &str)]) -> Output {
    let mut cmd = Command::new(BIN);
    cmd.arg("--root").arg(root).args(args);
    cmd.env_remove("SAKKA_AGENT_CMD").env_remove("SAKKA_AGENT_ONESHOT_CMD").env_remove("SAKKA_AGENT");
    for k in ["GIT_AUTHOR_NAME", "GIT_AUTHOR_EMAIL", "GIT_COMMITTER_NAME", "GIT_COMMITTER_EMAIL", "EMAIL", "GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE"] {
        cmd.env_remove(k);
    }
    cmd.env("GIT_CONFIG_GLOBAL", test_gitconfig()).env("GIT_CONFIG_NOSYSTEM", "1");
    cmd.env("GIT_CEILING_DIRECTORIES", ceiling(root));
    for (k, v) in env {
        cmd.env(k, v);
    }
    cmd.output().unwrap()
}

fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

fn git(root: &Path, args: &[&str]) {
    let st = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["-c", "user.name=sakka-test", "-c", "user.email=", "-c", "commit.gpgsign=false"])
        .args(args)
        .env("GIT_CEILING_DIRECTORIES", ceiling(root))
        .output()
        .unwrap();
    assert!(st.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&st.stderr));
}

/// git を打って標準出力を返す（失敗したら落とす）。
fn git_out(dir: &Path, args: &[&str]) -> String {
    let o = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_CONFIG_GLOBAL", test_gitconfig())
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CEILING_DIRECTORIES", dir.parent().unwrap())
        .output()
        .unwrap();
    assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8_lossy(&o.stdout).trim_end().to_string()
}

fn write_script(dir: &Path, name: &str, body: &str) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, body).unwrap();
    path
}

const SESSION_RENAME_ROW: &str = "+ session-rename [P3] @solo-dev: セッションの名前を後から変える";

/// 偽のエージェント: プロンプトが渡ったことを確かめ、見本の一覧に 1 行足すだけ。
const FAKE_ADD_ONE_ROW: &str = r#"#!/bin/sh
set -e
test -f "$SAKKA_PROMPT_FILE"
grep -q '# 1. Sakka のスキル' "$SAKKA_PROMPT_FILE"
grep -q 'session-start' "$SAKKA_PROMPT_FILE"
echo "$SAKKA_MODE" > "$FAKE_AGENT_LOG"
pwd >> "$FAKE_AGENT_LOG"
perl -0pi -e 's/\n## 見送り/\n- `session-rename` [P3] \@solo-dev: セッションの名前を後から変える\n\n## 見送り/' daihon/scenarios.md
"#;

#[test]
fn prompt_for_example_has_skill_spec_personas_and_rows() {
    let o = sakka(&fixture(), &["prompt"], &[]);
    assert!(o.status.success(), "{}", stderr(&o));
    let p = stdout(&o);
    // スキル
    assert!(p.contains("# Sakka（台本を書く作家）"));
    assert!(p.contains("skills/sakka/reference/consult.md"));
    // 仕様の本文（第 2 部）
    assert!(p.contains("# 4. 形式の仕様"));
    assert!(p.contains("## 14. `scenarios.md`（シナリオ一覧）"));
    assert!(!p.contains("# 第 1 部 v1"));
    // ペルソナと承認の状態
    assert!(p.contains("`@solo-dev` ひとりで開発する人（承認済み）"), "{p}");
    assert!(p.contains("`@two-machine-dev`"));
    assert!(p.contains("承認後に変更あり"));
    // 一覧の行（仕様 14.2 の形）と見送り
    assert!(p.contains("- `session-start` [P0] @solo-dev: 作業セッションを作り、一覧で確かめる"));
    assert!(p.contains("- `session-archive` [P3] @solo-dev @two-machine-dev:"));
    assert!(p.contains("  - after: spike:global-hotkey"));
    assert!(p.contains("- `cloud-sync` [P2] @two-machine-dev:"));
    // 未仕分けの発見と、相談が要る先行調査
    let untriaged = p.split("### 未仕分けの発見").nth(1).unwrap().split("==========").next().unwrap();
    assert!(untriaged.contains("`f-20261202-session-handoff-1` [virtual-gap] session-handoff"), "{untriaged}");
    assert!(!untriaged.contains("f-20261202-session-start-1"), "仕分け済みの発見は未仕分けに出さない");
    assert!(p.contains("`spike:notify-permission` 条件つき可"));
    // モード
    assert!(p.contains("**追加・変更**"));
}

#[test]
fn prompt_for_gekidan_own_script() {
    // Gekidan の worktree の中で動かしたときだけ（~/Gekidan/.worktrees/Sakka/<branch>）。
    let gekidan = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    if !gekidan.join("docs/daihon/spec.md").is_file() {
        eprintln!("Gekidan の台本が見つからないので飛ばす");
        return;
    }
    let o = sakka(&gekidan, &["prompt"], &[]);
    assert!(o.status.success(), "{}", stderr(&o));
    let p = stdout(&o);
    assert!(p.contains("台本ディレクトリ: `docs/daihon/`（v2）"));
    assert!(p.contains("- `write-script` [P1] @solo-dev:"));
    assert!(p.contains("`@solo-dev`"));
    assert!(p.contains("## 21. 一覧レベルの差分"));
}

#[test]
fn prompt_for_repo_without_script_is_new_creation() {
    let tmp = tempfile::tempdir().unwrap();
    let o = sakka(tmp.path(), &["prompt"], &[]);
    assert!(o.status.success(), "{}", stderr(&o));
    let p = stdout(&o);
    assert!(p.contains("**新規作成**"));
    assert!(p.contains("台本はまだありません"));
    assert!(p.contains("daihon init --v2"));
    assert!(p.contains("## 13. `personas/<persona-id>.md`（ペルソナ）"));
}

#[test]
fn prompt_detail_and_consult_modes() {
    let o = sakka(&fixture(), &["prompt", "--mode", "detail", "--scenario", "session-archive"], &[]);
    assert!(o.status.success(), "{}", stderr(&o));
    let p = stdout(&o);
    assert!(p.contains("**詳細**"));
    assert!(p.contains("詳細はまだありません（`daihon/scenarios/session-archive.md` に作る）"));

    let o = sakka(&fixture(), &["prompt", "--mode", "detail", "--scenario", "session-start"], &[]);
    assert!(stdout(&o).contains("`daihon/scenarios/session-start.md`:"));

    let o = sakka(&fixture(), &["prompt", "--finding", "f-20261202-session-handoff-1"], &[]);
    assert!(o.status.success(), "{}", stderr(&o));
    let p = stdout(&o);
    assert!(p.contains("**相談**"));
    assert!(p.contains("対象: 発見 `f-20261202-session-handoff-1`（未仕分け）"));
    assert!(p.contains("\"kind\""));

    let o = sakka(&fixture(), &["prompt", "--spike", "notify-permission"], &[]);
    assert!(stdout(&o).contains("端末アプリごとに 1 回ずつ通知の許可が要る"));

    let o = sakka(&fixture(), &["prompt", "--spike", "no-such-spike"], &[]);
    assert_eq!(o.status.code(), Some(2));
    assert!(stderr(&o).contains("先行調査 `no-such-spike` はありません"));
}

#[test]
fn install_claude_is_idempotent_and_keeps_other_files() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::create_dir_all(root.join(".claude/skills/other")).unwrap();
    fs::write(root.join(".claude/skills/other/SKILL.md"), "ほかのスキル\n").unwrap();
    fs::write(root.join("CLAUDE.md"), "# 決まり\n").unwrap();

    let first = sakka(root, &["install", "--target", "claude"], &[]);
    assert!(first.status.success(), "{}", stderr(&first));
    assert!(stdout(&first).contains("作成: .claude/skills/sakka/SKILL.md"));
    let skill = fs::read_to_string(root.join(".claude/skills/sakka/SKILL.md")).unwrap();
    assert!(skill.starts_with("---\nname: sakka\n"));
    assert!(root.join(".claude/skills/sakka/reference/consult.md").is_file());
    let snapshot = |root: &Path| {
        let mut v = Vec::new();
        for rel in ["SKILL.md", "reference/questions.md", "reference/consult.md", "reference/migrate.md"] {
            v.push(fs::read(root.join(".claude/skills/sakka").join(rel)).unwrap());
        }
        v
    };
    let before = snapshot(root);

    let second = sakka(root, &["install", "--target", "claude"], &[]);
    assert!(second.status.success());
    assert!(stdout(&second).contains("変更なし: .claude/skills/sakka/SKILL.md"));
    assert!(!stdout(&second).contains("作成:"));
    assert_eq!(before, snapshot(root));
    assert_eq!(fs::read_to_string(root.join(".claude/skills/other/SKILL.md")).unwrap(), "ほかのスキル\n");
    assert_eq!(fs::read_to_string(root.join("CLAUDE.md")).unwrap(), "# 決まり\n");

    // 手で書き換えられていたら入れ直す。
    fs::write(root.join(".claude/skills/sakka/SKILL.md"), "古い\n").unwrap();
    let third = sakka(root, &["install", "--target", "claude"], &[]);
    assert!(stdout(&third).contains("更新: .claude/skills/sakka/SKILL.md"));
    assert_eq!(fs::read_to_string(root.join(".claude/skills/sakka/SKILL.md")).unwrap(), skill);

    // Codex と agy は .agents/skills/sakka/
    let o = sakka(root, &["install", "--target", "codex"], &[]);
    assert!(o.status.success());
    assert!(root.join(".agents/skills/sakka/SKILL.md").is_file());
    let o = sakka(root, &["install", "--target", "agy"], &[]);
    assert!(stdout(&o).contains("変更なし: .agents/skills/sakka/SKILL.md"));
}

#[test]
fn write_with_fake_agent_shows_validation_and_added_row() {
    let (tmp, root) = example_copy();
    let agent = write_script(tmp.path(), "fake-agent.sh", FAKE_ADD_ONE_ROW);
    let log = tmp.path().join("agent.log");
    let cmd = format!("sh {}", agent.display());
    let o = sakka(&root, &["write"], &[("SAKKA_AGENT_CMD", &cmd), ("FAKE_AGENT_LOG", log.to_str().unwrap())]);
    let out = stdout(&o);
    assert!(o.status.success(), "stdout: {out}\nstderr: {}", stderr(&o));
    // 偽のエージェントが、対象のリポジトリで write のモードとして起動された
    let ran = fs::read_to_string(&log).unwrap();
    assert!(ran.starts_with("write\n"));
    assert!(ran.trim_end().ends_with("/repo"), "{ran}");
    // 形式チェックの結果と、足した 1 行の差分
    assert!(out.contains("形式チェック（v2）: エラー 0 件、警告 2 件"), "{out}");
    assert!(out.contains("今回足した・変えたシナリオ（対話の前と比べて）:"));
    assert!(out.contains(SESSION_RENAME_ROW), "{out}");
    assert_eq!(out.matches("\n+ ").count() + usize::from(out.starts_with("+ ")), 1, "足したのは 1 行だけ: {out}");
    assert!(out.contains("読んでほしいのは、ペルソナの定義と、上のシナリオの 1 行までです。"));
    assert!(!out.contains("daihon approve persona"));
    assert!(!out.contains("state/）が対話のあいだに変わりました"));
}

#[test]
fn write_without_changes_says_no_change() {
    let (tmp, root) = example_copy();
    let agent = write_script(tmp.path(), "noop.sh", "#!/bin/sh\nexit 0\n");
    let o = sakka(&root, &[], &[("SAKKA_AGENT_CMD", &format!("sh {}", agent.display()))]);
    assert!(o.status.success(), "{}", stderr(&o));
    assert!(stdout(&o).contains("今回足した・変えたシナリオ: 変更なし（対話の前と比べて）"));
}

#[test]
fn write_warns_when_agent_touches_state() {
    let (tmp, root) = example_copy();
    let agent = write_script(
        tmp.path(),
        "bad.sh",
        "#!/bin/sh\nprintf '{\"daihon\": 2, \"personas\": {}}\\n' > daihon/state/approvals.json\n",
    );
    let o = sakka(&root, &["write"], &[("SAKKA_AGENT_CMD", &format!("sh {}", agent.display()))]);
    let out = stdout(&o);
    assert!(out.contains("Sakka が書かない場所（state/）が対話のあいだに変わりました"), "{out}");
    assert!(out.contains("daihon/state/approvals.json"));
}

/// 偽のエージェントの頭に置く、人の口（`daihon check` など）の代わり: ファイルを書いたあとに、
/// daihon-core の `human_log::note_human_write` と同じ形で、人の記録の控えに 1 行足す。
const NOTE_HUMAN: &str = r#"#!/bin/sh
set -e
note() {
  f="$(pwd -P)/$1"
  h=$( (sha256sum "$f" 2>/dev/null || shasum -a 256 "$f") | cut -d' ' -f1)
  g=$(git rev-parse --absolute-git-dir)
  mkdir -p "$g/daihon"
  printf 'sha256:%s\t%s\n' "$h" "$f" >> "$g/daihon/human-records.log"
}
"#;

const STATE_WARN: &str = "注意: Sakka が書かない場所（state/）が対話のあいだに変わりました。意図しない変更なら元に戻してください:";

/// 締めの出力から、`head` を含む行のすぐ後に続く、半角空白 2 つで始まる行（の中身）を集める。
fn block_after(out: &str, head: &str) -> Vec<String> {
    out.lines()
        .skip_while(|l| !l.contains(head))
        .skip(1)
        .take_while(|l| l.starts_with("  "))
        .map(|l| l.trim().to_string())
        .collect()
}

/// 偽のエージェント（`NOTE_HUMAN` の続き）で `sakka write --no-commit` を回す（git の管理下で）。
fn write_with_state_agent(body: &str) -> String {
    let (tmp, root) = example_copy();
    git(&root, &["init", "-q"]);
    let agent = write_script(tmp.path(), "state.sh", &format!("{NOTE_HUMAN}{body}"));
    let o = sakka(&root, &["write", "--no-commit"], &[("SAKKA_AGENT_CMD", &format!("sh {}", agent.display()))]);
    let out = stdout(&o);
    assert!(o.status.success(), "stdout: {out}\nstderr: {}", stderr(&o));
    out
}

const HUMAN_HEAD: &str = "人の記録が対話のあいだにありました";

#[test]
fn write_does_not_warn_about_human_records() {
    let out = write_with_state_agent(
        "echo >> daihon/state/scenarios/done-notify.json\nnote daihon/state/scenarios/done-notify.json\n\
         echo >> daihon/state/approvals.json\nnote daihon/state/approvals.json\n",
    );
    assert!(!out.contains("Sakka が書かない場所"), "{out}");
    assert_eq!(
        block_after(&out, HUMAN_HEAD),
        vec!["daihon/state/approvals.json".to_string(), "daihon/state/scenarios/done-notify.json".to_string()],
        "{out}"
    );
}

#[test]
fn write_warns_only_about_non_human_state_changes() {
    let out = write_with_state_agent(
        "echo >> daihon/state/scenarios/done-notify.json\nnote daihon/state/scenarios/done-notify.json\n\
         echo >> daihon/state/approvals.json\n",
    );
    assert_eq!(block_after(&out, STATE_WARN), vec!["daihon/state/approvals.json".to_string()], "{out}");
    assert_eq!(block_after(&out, HUMAN_HEAD), vec!["daihon/state/scenarios/done-notify.json".to_string()], "{out}");
}

#[test]
fn write_tells_human_records_by_the_log_not_the_content() {
    // 中身に by: human があっても、控えが無ければ人の記録ではない
    let out = write_with_state_agent(
        "sed 's/\"by\": *\"[a-z]*\"/\"by\": \"human\"/' daihon/state/scenarios/done-notify.json > x.tmp\n\
         printf '\\n' >> x.tmp\nmv x.tmp daihon/state/scenarios/done-notify.json\n",
    );
    assert_eq!(block_after(&out, STATE_WARN), vec!["daihon/state/scenarios/done-notify.json".to_string()], "{out}");
    assert!(!out.contains(HUMAN_HEAD), "{out}");
}

#[test]
fn write_warns_when_human_record_is_rewritten_afterwards() {
    let out = write_with_state_agent(
        "echo >> daihon/state/scenarios/done-notify.json\nnote daihon/state/scenarios/done-notify.json\n\
         echo >> daihon/state/scenarios/done-notify.json\n",
    );
    assert_eq!(block_after(&out, STATE_WARN), vec!["daihon/state/scenarios/done-notify.json".to_string()], "{out}");
    assert!(!out.contains(HUMAN_HEAD), "{out}");
}

#[test]
fn write_ignores_human_log_lines_from_before_the_session() {
    // 対話の前に控えた中身と同じものを、対話のあいだに控えなしで置いても人の記録ではない
    let (tmp, root) = example_copy();
    git(&root, &["init", "-q"]);
    let f = root.join("daihon/state/approvals.json");
    let orig = fs::read_to_string(&f).unwrap();
    let pre = write_script(tmp.path(), "pre.sh", &format!("{NOTE_HUMAN}echo >> daihon/state/approvals.json\nnote daihon/state/approvals.json\n"));
    assert!(Command::new("sh").arg(&pre).current_dir(&root).env("GIT_CEILING_DIRECTORIES", ceiling(&root)).status().unwrap().success());
    let noted = fs::read_to_string(&f).unwrap();
    fs::write(&f, &orig).unwrap();
    let copy = tmp.path().join("noted.json");
    fs::write(&copy, &noted).unwrap();
    let agent = write_script(tmp.path(), "agent.sh", &format!("#!/bin/sh\ncp {} daihon/state/approvals.json\n", copy.display()));
    let o = sakka(&root, &["write", "--no-commit"], &[("SAKKA_AGENT_CMD", &format!("sh {}", agent.display()))]);
    let out = stdout(&o);
    assert!(o.status.success(), "{out}");
    assert_eq!(block_after(&out, STATE_WARN), vec!["daihon/state/approvals.json".to_string()], "{out}");
    assert!(!out.contains(HUMAN_HEAD), "{out}");
}

#[test]
fn write_in_empty_repo_creates_script_and_asks_for_persona_approval() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("repo");
    fs::create_dir_all(&root).unwrap();
    let agent = write_script(
        tmp.path(),
        "create.sh",
        r#"#!/bin/sh
set -e
grep -q '新規作成' "$SAKKA_PROMPT_FILE"
mkdir -p daihon/personas
printf -- '---\ndaihon: 2\nproject: memo\n---\n\n# メモ\n\n## 目的\n思いついたことを 1 行で残す。\n' > daihon/spec.md
printf -- '---\nid: writer\nname: メモを書く人\n---\n\n## 人物像\n思いつきを忘れやすい。\n\n## 目的\nすぐ書き留めたい。\n\n## 前提知識\n- シェルは分かる\n' > daihon/personas/writer.md
printf -- '# シナリオ一覧\n\n## シナリオ\n- `memo-add` [P0] @writer: 思いついたことを 1 行でメモする\n' > daihon/scenarios.md
"#,
    );
    let o = sakka(&root, &["write", "--agent", "codex"], &[("SAKKA_AGENT_CMD", &format!("sh {}", agent.display()))]);
    let out = stdout(&o);
    assert!(o.status.success(), "stdout: {out}\nstderr: {}", stderr(&o));
    assert!(out.contains("エラー 0 件"), "{out}");
    assert!(out.contains("+ memo-add [P0] @writer: 思いついたことを 1 行でメモする"));
    assert!(out.contains("+ ペルソナ @writer"));
    assert!(out.contains("`daihon approve persona writer`"));
}

#[test]
fn write_reports_errors_with_exit_code_1() {
    let (tmp, root) = example_copy();
    let agent = write_script(
        tmp.path(),
        "broken.sh",
        "#!/bin/sh\nperl -0pi -e 's/\\n## 見送り/\\n- `no-persona` [P1]: 使う人がいない\\n\\n## 見送り/' daihon/scenarios.md\n",
    );
    let o = sakka(&root, &["write"], &[("SAKKA_AGENT_CMD", &format!("sh {}", agent.display()))]);
    assert_eq!(o.status.code(), Some(1), "{}", stdout(&o));
    assert!(stdout(&o).contains("V2-LIST-PERSONA"));
}

#[test]
fn missing_agent_command_is_explained() {
    let (_tmp, root) = example_copy();
    let o = sakka(&root, &["write"], &[("SAKKA_AGENT_CMD", "sakka-no-such-agent-binary")]);
    assert_eq!(o.status.code(), Some(2));
    assert!(stderr(&o).contains("`sakka-no-such-agent-binary` が見つかりません"));
}

#[test]
fn consult_passes_target_to_agent() {
    let (tmp, root) = example_copy();
    let agent = write_script(
        tmp.path(),
        "consult.sh",
        "#!/bin/sh\nset -e\ntest \"$SAKKA_MODE\" = consult\ngrep -q '対象: 先行調査 `spike:notify-permission`' \"$SAKKA_PROMPT_FILE\"\n",
    );
    let o = sakka(&root, &["consult", "--spike", "notify-permission"], &[("SAKKA_AGENT_CMD", &format!("sh {}", agent.display()))]);
    assert!(o.status.success(), "stdout: {}\nstderr: {}", stdout(&o), stderr(&o));
    assert!(stdout(&o).contains("変更なし"));

    let o = sakka(&root, &["consult"], &[]);
    assert_eq!(o.status.code(), Some(2));
}

#[test]
fn summary_since_git_ref() {
    let (_tmp, root) = example_copy();
    git(&root, &["init", "-q"]);
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-qm", "base"]);
    let o = sakka(&root, &["summary"], &[]);
    assert!(o.status.success(), "{}", stderr(&o));
    assert!(stdout(&o).contains("変更なし（HEAD と比べて）"));

    let list = root.join("daihon/scenarios.md");
    let text = fs::read_to_string(&list).unwrap();
    fs::write(&list, text.replace("\n## 見送り", "\n- `session-rename` [P3] @solo-dev: セッションの名前を後から変える\n\n## 見送り")).unwrap();
    let detail = root.join("daihon/scenarios/session-start.md");
    let text = fs::read_to_string(&detail).unwrap();
    fs::write(&detail, text.replace("出力の行に", "出力の 1 行目に")).unwrap();

    let o = sakka(&root, &["summary", "--since", "HEAD"], &[]);
    let out = stdout(&o);
    assert!(o.status.success(), "{}", stderr(&o));
    assert!(out.contains(SESSION_RENAME_ROW), "{out}");
    assert!(out.contains("~ session-start: チェック変更 s1-c2"), "{out}");
}

#[test]
fn summary_without_commits_compares_with_empty() {
    let (_tmp, root) = example_copy();
    git(&root, &["init", "-q"]);
    for args in [&["summary"][..], &["summary", "--since", "HEAD"][..]] {
        let o = sakka(&root, args, &[]);
        let out = stdout(&o);
        assert!(o.status.success(), "{args:?}: {}", stderr(&o));
        assert!(out.contains("commit がまだ無いので、空の台本と比べて"), "{out}");
        assert!(out.lines().any(|l| l.starts_with("+ session-start ")), "{out}");
        assert!(out.lines().any(|l| l.starts_with("+ session-archive ")), "{out}");
    }
    let o = sakka(&root, &["summary", "--since", "no-such-ref"], &[]);
    assert!(!o.status.success());
    assert!(stderr(&o).contains("no-such-ref"));
    assert!(!stdout(&o).lines().any(|l| l.starts_with("+ ")));
}

#[test]
fn validate_reports_counts() {
    let o = sakka(&fixture(), &["validate"], &[]);
    assert!(o.status.success());
    assert!(stdout(&o).contains("形式チェック（v2）: エラー 0 件、警告 2 件"));
    let tmp = tempfile::tempdir().unwrap();
    let o = sakka(tmp.path(), &["validate"], &[]);
    assert!(stdout(&o).contains("台本がありません"));
}

#[test]
fn add_with_fake_oneshot_agent_writes_one_row() {
    let (tmp, root) = example_copy();
    let agent = write_script(
        tmp.path(),
        "oneshot.sh",
        r#"#!/bin/sh
case "$(cat "$SAKKA_PROMPT_FILE")" in *夜は通知を止めたい*) ;; *) echo "要望が渡っていない" >&2; exit 3;; esac
cat <<'JSON'
案はこちらです。
{"id": "quiet-hours", "priority": "P3", "personas": ["solo-dev"], "summary": "夜のあいだは通知を止める", "group": "知らせと呼び出し", "risk": [], "after": ["done-notify"], "tags": [], "declined": false, "reason": null, "priority_rationale": "通知が出せてからでよい", "overlaps": []}
JSON
"#,
    );
    let cmd = format!("sh {}", agent.display());
    let o = sakka(&root, &["add", "夜は通知を止めたい", "--yes"], &[("SAKKA_AGENT_ONESHOT_CMD", &cmd)]);
    let out = stdout(&o);
    assert!(o.status.success(), "stdout: {out}\nstderr: {}", stderr(&o));
    assert!(out.contains("- `quiet-hours` [P3] @solo-dev: 夜のあいだは通知を止める"));
    assert!(out.contains("優先度の理由: 通知が出せてからでよい"));
    assert!(out.contains("+ quiet-hours [P3] @solo-dev: 夜のあいだは通知を止める"), "{out}");
    assert!(out.contains("エラー 0 件"));
    let list = fs::read_to_string(root.join("daihon/scenarios.md")).unwrap();
    assert!(list.contains("  - tags: experimental\n- `quiet-hours` [P3] @solo-dev: 夜のあいだは通知を止める\n  - after: done-notify\n\n## 見送り"), "{list}");
}

#[test]
fn add_detects_duplicates_and_declines_rows_without_persona() {
    let (tmp, root) = example_copy();
    let agent = write_script(
        tmp.path(),
        "dup.sh",
        "#!/bin/sh\necho '{\"id\": \"session-start\", \"priority\": \"P1\", \"personas\": [\"nobody\"], \"summary\": \"作業セッションを作って一覧で確かめる\"}'\n",
    );
    // 確認に「いいえ」と答える（標準入力は空）
    let o = sakka(&root, &["add", "セッションを作る"], &[("SAKKA_AGENT_ONESHOT_CMD", &format!("sh {}", agent.display()))]);
    let out = stdout(&o);
    assert!(o.status.success(), "stdout: {out}\nstderr: {}", stderr(&o));
    assert!(out.contains("足す行（## 見送り）:"), "{out}");
    assert!(out.contains("- `session-start-2` [P1]: 作業セッションを作って一覧で確かめる"), "{out}");
    assert!(out.contains("使うペルソナが台本にいない（@nobody）"));
    assert!(out.contains("  - session-start: 説明が似ている"), "{out}");
    assert!(out.contains("書きませんでした。"));
    let list = fs::read_to_string(root.join("daihon/scenarios.md")).unwrap();
    assert!(!list.contains("session-start-2"));
}

/// `daihon check done-notify s1-c1 --fail --reason '許可したのに通知が出ない' --gap s1-c2` と同じ記録を
/// daihon-core で残す（テストでは daihon の CLI を呼ばない）。
fn record_done_notify_gap(root: &Path) {
    use daihon_core::state::{By, Evidence, GapSide, RecordState, VirtualGap};
    use daihon_core::{CheckRecord, Project};
    let mut p = Project::open(root).unwrap();
    let reason = "許可したのに通知が出ない";
    let ev = Evidence { summary: Some(reason.into()), ..Default::default() };
    p.record_check("done-notify", "s1-c1", CheckRecord { state: RecordState::Failed, by: By::Human, actor: Some("owner".into()), at: None, evidence: ev })
        .unwrap();
    let st = p.script.state.scenarios.get("done-notify").unwrap().clone();
    let vrec = st.result("s1-c2").unwrap().clone();
    assert_eq!(vrec.state, RecordState::Passed, "見本の s1-c2 は仮想で通っている");
    let real_at = st.result("s1-c1").unwrap().at.clone().unwrap();
    let gap = VirtualGap {
        at: real_at.clone(),
        virtual_side: GapSide { check: "s1-c2".into(), by: vrec.by, at: vrec.at.unwrap(), summary: None, extra: Default::default() },
        real: GapSide { check: "s1-c1".into(), by: By::Human, at: real_at, summary: Some(reason.into()), extra: Default::default() },
        finding: None,
        extra: Default::default(),
    };
    p.add_virtual_gap("done-notify", gap).unwrap();
}

/// 偽のエージェント: プロンプトの要約に done-notify の仮想テストの穴が出ていることを確かめるだけ（台本は変えない）。
const FAKE_EXPECT_GAP: &str = r#"#!/bin/sh
set -e
grep -q '### 仮想テストの穴（仕分けが要る）' "$SAKKA_PROMPT_FILE"
grep -q '`done-notify`: 仮想では `s1-c2` が通った（script、.*）のに、実機の `s1-c1` が落ちた（human、.*）: 許可したのに通知が出ない' "$SAKKA_PROMPT_FILE"
echo ok > "$FAKE_AGENT_LOG"
"#;

#[test]
fn virtual_gap_is_passed_to_sakka_for_triage() {
    let (tmp, root) = example_copy();
    // 記録する前は、done-notify の穴は出ない。
    let p = stdout(&sakka(&root, &["prompt"], &[]));
    let gaps = p.split("### 仮想テストの穴（仕分けが要る）").nth(1).unwrap().split("\n### ").next().unwrap().split("==========").next().unwrap();
    assert!(!gaps.contains("`done-notify`"), "{gaps}");

    record_done_notify_gap(&root);
    let o = sakka(&root, &["prompt"], &[]);
    assert!(o.status.success(), "{}", stderr(&o));
    let p = stdout(&o);
    let summary = p.split("## 今の台本の要約").nth(1).unwrap().split("==========").next().unwrap();
    let gaps = summary.split("### 仮想テストの穴（仕分けが要る）").nth(1).unwrap_or_else(|| panic!("{summary}"));
    let line = gaps.lines().find(|l| l.starts_with("- `done-notify`")).unwrap_or_else(|| panic!("{gaps}"));
    assert!(line.contains("仮想では `s1-c2` が通った（script、"), "{line}");
    assert!(line.contains("実機の `s1-c1` が落ちた（human、"), "{line}");
    assert!(line.ends_with(": 許可したのに通知が出ない"), "{line}");
    assert!(gaps.contains("**相談が要る**: 仮想のチェックを実機に近づけて書き直すか、人の確認（`[manual]`）として残すか"), "{gaps}");
    // 見本にもともとある穴（発見は未仕分け）も出る。
    assert!(gaps.contains("- `session-handoff`: 仮想では `s2-c1` が通った"), "{gaps}");

    // sakka write でも、エージェントに渡す要約に同じ穴が出る。
    let agent = write_script(tmp.path(), "fake-gap.sh", FAKE_EXPECT_GAP);
    let log = tmp.path().join("agent.log");
    let cmd = format!("sh {}", agent.display());
    let o = sakka(&root, &["write"], &[("SAKKA_AGENT_CMD", &cmd), ("FAKE_AGENT_LOG", log.to_str().unwrap())]);
    assert!(o.status.success(), "stdout: {}\nstderr: {}", stdout(&o), stderr(&o));
    assert_eq!(fs::read_to_string(&log).unwrap().trim(), "ok");
}

#[test]
fn triaged_virtual_gap_is_not_listed() {
    let (_tmp, root) = example_copy();
    // 見本の session-handoff の穴の発見を triage.md で仕分け済みにする。
    let triage = root.join("daihon/triage.md");
    let mut text = fs::read_to_string(&triage).unwrap();
    text.push_str("- `f-20261202-session-handoff-1` [declined]: 仮想の置き場所の違いは人の確認で見る\n");
    fs::write(&triage, text).unwrap();
    let p = stdout(&sakka(&root, &["prompt"], &[]));
    let gaps = p.split("### 仮想テストの穴（仕分けが要る）").nth(1).unwrap().split("\n### ").next().unwrap().split("==========").next().unwrap();
    assert!(!gaps.contains("session-handoff"), "{gaps}");
    assert!(gaps.contains("- （なし）"), "{gaps}");
}

// ── 自動 commit（sakka-auto-commit） ──

/// 偽のエージェント: 一覧の「## 見送り」の前に `$FAKE_ROW` を 1 行足す。`$FAKE_EXTRA` があれば続けて打つ。
const FAKE_ADD_ROW_ENV: &str = r#"#!/bin/sh
set -e
FAKE_ROW="$FAKE_ROW" perl -0pi -e 's/\n## 見送り/\n$ENV{FAKE_ROW}\n\n## 見送り/' daihon/scenarios.md
if [ -n "$FAKE_EXTRA" ]; then sh -c "$FAKE_EXTRA"; fi
"#;

fn add_row(root: &Path, agent: &Path, row: &str, extra: &str, args: &[&str]) -> Output {
    let cmd = format!("sh {}", agent.display());
    let mut all = vec!["write"];
    all.extend_from_slice(args);
    sakka(root, &all, &[("SAKKA_AGENT_CMD", &cmd), ("FAKE_ROW", row), ("FAKE_EXTRA", extra)])
}

const SESSION_TAG_ROW: &str = "+ session-tag [P3] @solo-dev: セッションに目印を付ける";

#[test]
fn write_starts_git_and_commits_only_script_content() {
    let (tmp, root) = example_copy();
    let agent = write_script(tmp.path(), "row.sh", FAKE_ADD_ROW_ENV);

    // 1 回目: git でないフォルダ → そのフォルダで git を始めて commit する。
    let o = add_row(&root, &agent, "- `session-rename` [P3] @solo-dev: セッションの名前を後から変える", "", &[]);
    let out = stdout(&o);
    assert!(o.status.success(), "stdout: {out}\nstderr: {}", stderr(&o));
    assert!(root.join(".git").is_dir());
    assert_eq!(fs::canonicalize(git_out(&root, &["rev-parse", "--show-toplevel"])).unwrap(), fs::canonicalize(&root).unwrap());
    assert!(out.contains("形式チェック（v2）: エラー 0 件、警告 2 件"), "{out}");
    assert!(out.contains(SESSION_RENAME_ROW), "{out}");
    assert!(out.contains("git を始めました"), "{out}");
    let short = git_out(&root, &["rev-parse", "--short", "HEAD"]);
    assert!(out.contains(&format!("commit しました: {short} ")), "{out}");
    let subject = git_out(&root, &["log", "-1", "--format=%s / %an <%ae>"]);
    assert!(subject.starts_with("sakka: session-rename"), "今回の id が先頭に来る: {subject}");
    assert!(subject.ends_with("/ sakka-test <sakka-test@example.invalid>"), "{subject}");
    let files = git_out(&root, &["ls-tree", "-r", "--name-only", "HEAD"]);
    assert!(files.lines().all(|f| f.starts_with("daihon/") && !f.starts_with("daihon/state/")), "{files}");
    assert!(files.lines().any(|f| f == "daihon/scenarios.md"), "{files}");

    // 2 回目: 状態と設定も書き換えて git add までする → 台本の中身だけが入る。
    let extra = "echo >> daihon/state/approvals.json && echo >> .daihon.toml && git add daihon/state/approvals.json .daihon.toml";
    let o = add_row(&root, &agent, "- `session-tag` [P3] @solo-dev: セッションに目印を付ける", extra, &[]);
    let out = stdout(&o);
    assert!(o.status.success(), "stdout: {out}\nstderr: {}", stderr(&o));
    assert_eq!(git_out(&root, &["rev-list", "--count", "HEAD"]), "2");
    assert_eq!(git_out(&root, &["show", "--name-only", "--format=", "HEAD"]), "daihon/scenarios.md");
    let subject = git_out(&root, &["log", "-1", "--format=%s"]);
    assert!(subject.starts_with("sakka:") && subject.contains("session-tag"), "{subject}");
    let st = git_out(&root, &["status", "--short"]);
    assert!(st.lines().any(|l| l == "A  daihon/state/approvals.json"), "git add 済みのまま残る: {st}");
    assert!(st.lines().any(|l| l == "A  .daihon.toml"), "{st}");
    assert!(!st.contains("daihon/scenarios.md"), "commit したファイルは index もそろう: {st}");

    // あとから: --since なしの summary は、いちばん新しい sakka: の commit の 1 つ前と比べる。
    let o = sakka(&root, &["summary"], &[]);
    let out = stdout(&o);
    assert!(o.status.success(), "{}", stderr(&o));
    assert!(out.contains("いちばん新しい sakka: の commit"), "{out}");
    assert!(out.contains(SESSION_TAG_ROW), "{out}");
    assert!(!out.contains("session-rename"), "{out}");

    // 何も書かない回は commit しない（空の commit を作らない）。
    let noop = write_script(tmp.path(), "noop.sh", "#!/bin/sh\nexit 0\n");
    let o = sakka(&root, &["write"], &[("SAKKA_AGENT_CMD", &format!("sh {}", noop.display()))]);
    assert!(o.status.success(), "{}", stderr(&o));
    assert!(stdout(&o).contains("今回足した・変えたシナリオ: 変更なし"));
    assert!(stdout(&o).contains("commit しませんでした"));
    assert_eq!(git_out(&root, &["rev-list", "--count", "HEAD"]), "2");
}

#[test]
fn write_does_not_commit_with_errors_or_no_commit() {
    let (tmp, root) = example_copy();
    git(&root, &["init", "-q"]);
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-qm", "base"]);

    let broken = write_script(tmp.path(), "broken.sh", "#!/bin/sh\necho '- broken' >> daihon/scenarios.md\n");
    let o = sakka(&root, &["write"], &[("SAKKA_AGENT_CMD", &format!("sh {}", broken.display()))]);
    let out = stdout(&o);
    assert_eq!(o.status.code(), Some(1), "{out}");
    assert!(out.contains("形式チェックにエラーがあるので、commit しませんでした"), "{out}");
    assert_eq!(git_out(&root, &["rev-list", "--count", "HEAD"]), "1");
    git(&root, &["checkout", "-q", "--", "daihon/scenarios.md"]);

    let agent = write_script(tmp.path(), "row.sh", FAKE_ADD_ROW_ENV);
    let o = add_row(&root, &agent, "- `session-color` [P3] @solo-dev: セッションに色を付けて見分ける", "", &["--no-commit"]);
    let out = stdout(&o);
    assert!(o.status.success(), "{out}");
    assert!(out.contains("+ session-color [P3] @solo-dev: セッションに色を付けて見分ける"), "{out}");
    assert!(out.contains("--no-commit が付いているので、commit しませんでした"), "{out}");
    assert_eq!(git_out(&root, &["rev-list", "--count", "HEAD"]), "1");
    assert_eq!(git_out(&root, &["status", "--short", "daihon/scenarios.md"]), " M daihon/scenarios.md");

    // sakka: の commit が無ければ、summary は HEAD と比べる。
    let out = stdout(&sakka(&root, &["summary"], &[]));
    assert!(out.contains("今回足した・変えたシナリオ（HEAD と比べて）:"), "{out}");
}

#[test]
fn write_without_identity_inits_but_does_not_commit() {
    let (tmp, root) = example_copy();
    let agent = write_script(tmp.path(), "row.sh", FAKE_ADD_ROW_ENV);
    let cmd = format!("sh {}", agent.display());
    let o = sakka(
        &root,
        &["write"],
        &[("SAKKA_AGENT_CMD", &cmd), ("FAKE_ROW", "- `session-rename` [P3] @solo-dev: セッションの名前を後から変える"), ("GIT_CONFIG_GLOBAL", "/dev/null")],
    );
    let out = stdout(&o);
    assert!(o.status.success(), "stdout: {out}\nstderr: {}", stderr(&o));
    assert!(out.contains("git の名前とメールが設定されていないので、commit しませんでした"), "{out}");
    assert!(out.contains("git config user.name") && out.contains("git config user.email"), "{out}");
    assert!(root.join(".git").is_dir());
    assert_eq!(git_out(&root, &["rev-list", "--all"]), "");
}

#[test]
fn write_commits_config_only_when_sakka_created_it() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("repo");
    fs::create_dir_all(&root).unwrap();
    let agent = write_script(
        tmp.path(),
        "create.sh",
        &format!("#!/bin/sh\nset -e\ncp -R {}/. .\nrm -rf daihon/state\n", fixture().display()),
    );
    let o = sakka(&root, &["write"], &[("SAKKA_AGENT_CMD", &format!("sh {}", agent.display()))]);
    let out = stdout(&o);
    assert!(o.status.success(), "stdout: {out}\nstderr: {}", stderr(&o));
    let files = git_out(&root, &["ls-tree", "-r", "--name-only", "HEAD"]);
    for f in [".daihon.toml", "daihon/spec.md", "daihon/scenarios.md"] {
        assert!(files.lines().any(|l| l == f), "{f} が無い: {files}");
    }
    assert_eq!(git_out(&root, &["status", "--short"]), "");
}

#[test]
fn ignored_folder_gets_its_own_repo_and_tracked_subfolder_commits_to_parent() {
    let tmp = tempfile::tempdir().unwrap();
    let parent = tmp.path().join("parent");
    fs::create_dir_all(&parent).unwrap();
    git(&parent, &["init", "-q"]);
    fs::write(parent.join(".gitignore"), "ignored/\n").unwrap();
    git(&parent, &["add", "-A"]);
    git(&parent, &["commit", "-qm", "parent-base"]);
    let agent = write_script(tmp.path(), "row.sh", FAKE_ADD_ROW_ENV);
    let cmd = format!("sh {}", agent.display());
    let ceiling = tmp.path().to_string_lossy().into_owned();
    let row = "- `session-rename` [P3] @solo-dev: セッションの名前を後から変える";

    // 親で無視されたフォルダ → そのフォルダで git を始める（親には commit しない）。
    let ignored = parent.join("ignored/repo");
    copy_dir(&fixture(), &ignored);
    let o = sakka(&ignored, &["write"], &[("SAKKA_AGENT_CMD", &cmd), ("FAKE_ROW", row), ("GIT_CEILING_DIRECTORIES", &ceiling)]);
    assert!(o.status.success(), "stdout: {}\nstderr: {}", stdout(&o), stderr(&o));
    assert!(ignored.join(".git").is_dir());
    assert_eq!(git_out(&parent, &["log", "-1", "--format=%s"]), "parent-base");

    // 親で無視されていないフォルダ → 親のリポジトリに、そのフォルダの台本の中身だけを commit する。
    let sub = parent.join("sub");
    copy_dir(&fixture(), &sub);
    let o = sakka(&sub, &["write"], &[("SAKKA_AGENT_CMD", &cmd), ("FAKE_ROW", row), ("GIT_CEILING_DIRECTORIES", &ceiling)]);
    assert!(o.status.success(), "stdout: {}\nstderr: {}", stdout(&o), stderr(&o));
    assert!(!sub.join(".git").exists());
    assert!(git_out(&parent, &["log", "-1", "--format=%s"]).starts_with("sakka: session-rename"));
    let files = git_out(&parent, &["show", "--name-only", "--format=", "HEAD"]);
    assert!(files.lines().all(|f| f.starts_with("sub/daihon/") && !f.starts_with("sub/daihon/state/")), "{files}");
}

#[test]
fn add_and_consult_commit_too() {
    let (tmp, root) = example_copy();
    let row = write_script(tmp.path(), "row.sh", FAKE_ADD_ROW_ENV);
    let o = sakka(
        &root,
        &["consult", "--spike", "notify-permission"],
        &[("SAKKA_AGENT_CMD", &format!("sh {}", row.display())), ("FAKE_ROW", "- `session-pin` [P3] @solo-dev: よく使うセッションを一覧の上に留める")],
    );
    let out = stdout(&o);
    assert!(o.status.success(), "stdout: {out}\nstderr: {}", stderr(&o));
    let short = git_out(&root, &["rev-parse", "--short", "HEAD"]);
    assert!(out.contains(&short), "{out}");
    assert!(git_out(&root, &["log", "-1", "--format=%s"]).contains("session-pin"));

    let oneshot = write_script(
        tmp.path(),
        "oneshot.sh",
        "#!/bin/sh\necho '{\"id\": \"session-note\", \"priority\": \"P3\", \"personas\": [\"solo-dev\"], \"summary\": \"セッションにひとことメモを残す\", \"group\": \"セッション\"}'\n",
    );
    let o = sakka(&root, &["add", "メモを残したい", "--yes"], &[("SAKKA_AGENT_ONESHOT_CMD", &format!("sh {}", oneshot.display()))]);
    let out = stdout(&o);
    assert!(o.status.success(), "stdout: {out}\nstderr: {}", stderr(&o));
    assert!(out.contains("+ session-note [P3] @solo-dev: セッションにひとことメモを残す"), "{out}");
    let short = git_out(&root, &["rev-parse", "--short", "HEAD"]);
    assert!(out.contains(&format!("commit しました: {short} ")), "{out}");
    let subject = git_out(&root, &["log", "-1", "--format=%s"]);
    assert!(subject.starts_with("sakka: session-note"), "{subject}");
    assert_eq!(git_out(&root, &["rev-list", "--count", "HEAD"]), "2");
}

/// 偽のエージェント: 台本の準備（`.daihon.toml`・`.gitignore` への `.daihon/`）をしてから、見本の台本を写す。
fn setup_agent(dir: &Path) -> PathBuf {
    write_script(
        dir,
        "setup.sh",
        &format!(
            "#!/bin/sh\nset -e\n[ -f .daihon.toml ] || cp {fx}/.daihon.toml .\nprintf '.daihon/\\n' >> .gitignore\nmkdir -p daihon\ncp -R {fx}/daihon/. daihon/\nrm -rf daihon/state\n",
            fx = fixture().display()
        ),
    )
}

const SKILL_NOTICE: &str = "Sakka のスキルのフォルダ .claude/skills/sakka/";

#[test]
fn write_in_empty_repo_commits_gitignore_and_tells_about_skill_dir() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("app");
    fs::create_dir_all(&root).unwrap();
    git(&root, &["init", "-q"]);
    assert!(sakka(&root, &["install", "--target", "claude"], &[]).status.success());
    let agent = setup_agent(tmp.path());
    let o = sakka(&root, &["write"], &[("SAKKA_AGENT_CMD", &format!("sh {}", agent.display()))]);
    let out = stdout(&o);
    assert!(o.status.success(), "stdout: {out}\nstderr: {}", stderr(&o));
    let files = git_out(&root, &["ls-tree", "-r", "--name-only", "HEAD"]);
    for f in [".gitignore", ".daihon.toml", "daihon/spec.md"] {
        assert!(files.lines().any(|l| l == f), "{f} が無い: {files}");
    }
    assert!(!files.lines().any(|l| l.starts_with(".claude/") || l.starts_with("daihon/state/")), "{files}");
    let st = git_out(&root, &["status", "--short", "--untracked-files=all"]);
    assert!(st.lines().all(|l| l.starts_with("?? .claude/")), "{st}");
    let notice = out.lines().find(|l| l.contains(SKILL_NOTICE)).unwrap_or_else(|| panic!("{out}"));
    assert!(notice.contains("commit") && notice.contains(".gitignore"), "{notice}");

    // スキルのフォルダを無視したら、知らせは出ない。対話のコマンドには最後の引数にプロンプトが足されるので、`sh -c '...'` で包む（足された引数は `$0` になる）。
    fs::write(root.join(".gitignore"), ".daihon/\n.claude/\n").unwrap();
    git(&root, &["add", ".gitignore"]);
    git(&root, &["commit", "-qm", "ignore-skill"]);
    let scenarios = fs::read_to_string(root.join("daihon/scenarios.md")).unwrap();
    let new = tmp.path().join("new.md");
    fs::write(&new, scenarios.replace("\n## 見送り", "\n- `session-rename` [P3] @solo-dev: セッションの名前を後から変える\n\n## 見送り")).unwrap();
    let o = sakka(&root, &["write"], &[("SAKKA_AGENT_CMD", &format!("sh -c 'cp {} daihon/scenarios.md'", new.display()))]);
    let out = stdout(&o);
    assert!(o.status.success(), "stdout: {out}\nstderr: {}", stderr(&o));
    assert!(!out.contains(".claude/skills/sakka"), "{out}");
    let subject = git_out(&root, &["log", "-1", "--format=%s"]);
    assert!(subject.starts_with("sakka:") && subject.contains("session-rename"), "{subject}");
}

#[test]
fn gitignore_with_uncommitted_changes_is_left_out_and_clean_one_goes_in() {
    for dirty in [true, false] {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("app");
        fs::create_dir_all(&root).unwrap();
        git(&root, &["init", "-q"]);
        fs::write(root.join(".gitignore"), "target/\n").unwrap();
        git(&root, &["add", ".gitignore"]);
        git(&root, &["commit", "-qm", "base"]);
        if dirty {
            fs::write(root.join(".gitignore"), "target/\n*.log\n").unwrap();
        }
        let agent = setup_agent(tmp.path());
        let o = sakka(&root, &["write"], &[("SAKKA_AGENT_CMD", &format!("sh {}", agent.display()))]);
        assert!(o.status.success(), "stdout: {}\nstderr: {}", stdout(&o), stderr(&o));
        let files = git_out(&root, &["show", "--name-only", "--format=", "HEAD"]);
        assert!(files.lines().any(|l| l == "daihon/spec.md"), "{files}");
        if dirty {
            assert!(!files.lines().any(|l| l == ".gitignore"), "{files}");
            assert!(git_out(&root, &["diff", ".gitignore"]).lines().any(|l| l == "+*.log"));
        } else {
            assert!(files.lines().any(|l| l == ".gitignore"), "{files}");
            assert_eq!(git_out(&root, &["show", "HEAD:.gitignore"]), "target/\n.daihon/");
            assert_eq!(git_out(&root, &["status", "--short", ".gitignore"]), "");
        }
    }
}

/// エージェントの目印（Gekidan の Issue #60）: どの口で起動したエージェントにも `DAIHON_AGENT` が付く。
/// 親に目印が無いときは `sakka-agent`、あるときはその値のまま。
#[test]
fn agent_mark_is_passed_on_every_entry() {
    let (tmp, root) = example_copy();
    let log = tmp.path().join("mark.log");
    let cmd = format!("sh -c 'printf \"%s\\n\" \"${{DAIHON_AGENT:-}}\" >> {}'", log.display());
    // 親の目印が空のとき（テストを走らせる環境の目印は持ち込まない）
    let none = [("SAKKA_AGENT_CMD", cmd.as_str()), ("SAKKA_AGENT_ONESHOT_CMD", cmd.as_str()), ("DAIHON_AGENT", "")];
    let _ = sakka(&root, &["write", "--no-commit"], &none);
    let _ = sakka(&root, &["consult", "--spike", "notify-permission", "--no-commit"], &none);
    let _ = sakka(&root, &["add", "終わったセッションを片づける", "--yes", "--no-commit"], &none);
    // 親にもう目印があるとき
    let outer = [("SAKKA_AGENT_CMD", cmd.as_str()), ("DAIHON_AGENT", "outer-test")];
    let _ = sakka(&root, &["write", "--no-commit"], &outer);
    let got = fs::read_to_string(&log).unwrap();
    assert_eq!(got.lines().collect::<Vec<_>>(), vec!["sakka-agent", "sakka-agent", "sakka-agent", "outer-test"], "{got}");
}

/// `sakka brief` の偽のエージェント: プロンプトと目印を控え、一覧に 1 行足し、聞きたかったことを 2 つ出す。
const FAKE_BRIEF: &str = r#"#!/bin/sh
set -e
cp "$SAKKA_PROMPT_FILE" "$FAKE_DIR/prompt.txt"
printf '%s\n' "${DAIHON_AGENT:-}" > "$FAKE_DIR/mark.txt"
echo "$SAKKA_MODE" > "$FAKE_DIR/mode.txt"
perl -0pi -e 's/\n## 見送り/\n- `session-rename` [P3] \@solo-dev: セッションの名前を後から変える\n\n## 見送り/' daihon/scenarios.md
cat <<'OUT'
足しました。

```sakka-questions
[
  {"question": "名前に使える文字を絞りますか？", "recommend": "絞らない", "reason": "手間が少ない", "choices": ["絞る", "絞らない"]},
  {"question": "一覧に古い名前も出しますか？", "recommend": "出さない", "reason": "一覧が長くなる"}
]
```
OUT
"#;

fn brief_setup(brief: &str) -> (tempfile::TempDir, PathBuf, PathBuf, String) {
    let (tmp, root) = example_copy();
    git(&root, &["init", "-q"]);
    git(&root, &["add", "-A"]);
    git(&root, &["-c", "user.email=sakka-test@example.invalid", "commit", "-qm", "base"]);
    let file = write_script(tmp.path(), "brief.md", brief);
    let agent = write_script(tmp.path(), "agent.sh", FAKE_BRIEF);
    (tmp, root, file, format!("sh {}", agent.display()))
}

fn json(o: &Output) -> serde_json::Value {
    serde_json::from_slice(&o.stdout).unwrap_or_else(|e| panic!("JSON でない（{e}）: {}\nstderr: {}", stdout(o), stderr(o)))
}

#[test]
fn brief_writes_once_and_returns_the_fixed_shape() {
    let (tmp, root, file, cmd) = brief_setup("## やってほしいこと\n目印の依頼: rename-7d3\n");
    let dir = tmp.path().to_str().unwrap();
    let o = sakka(&root, &["brief", file.to_str().unwrap(), "--json"], &[("SAKKA_AGENT_ONESHOT_CMD", &cmd), ("FAKE_DIR", dir)]);
    assert!(o.status.success(), "stderr: {}", stderr(&o));
    let j = json(&o);
    assert_eq!(j["ok"], true);
    assert_eq!(j["validate"]["errors"], 0);
    assert!(j["changes"].as_array().unwrap().iter().any(|c| c.as_str().unwrap().starts_with("+ session-rename")));
    let qs = j["questions"].as_array().unwrap();
    assert_eq!(qs.len(), 2);
    assert_eq!(qs[0]["question"], "名前に使える文字を絞りますか？");
    assert_eq!(qs[0]["recommend"], "絞らない");
    assert_eq!(qs[0]["choices"][1], "絞らない");
    assert_ne!(qs[0]["id"], qs[1]["id"]);
    assert_eq!(j["approvals"].as_array().unwrap().len(), 0);
    // commit と問答の記録
    assert_eq!(j["commit"]["made"], true);
    assert_eq!(j["commit"]["id"].as_str().unwrap(), git_out(&root, &["rev-parse", "HEAD"]));
    assert!(git_out(&root, &["log", "-1", "--format=%s"]).starts_with("sakka:"));
    assert!(git_out(&root, &["ls-files", ".daihon"]).is_empty());
    let sdir = PathBuf::from(j["session_dir"].as_str().unwrap());
    assert!(sdir.starts_with(root.canonicalize().unwrap().join(".daihon")), "{}", sdir.display());
    assert!(fs::read_to_string(sdir.join("brief.md")).unwrap().contains("目印の依頼: rename-7d3"));
    assert!(fs::read_to_string(sdir.join("session.json")).unwrap().contains("名前に使える文字を絞りますか？"));
    // プロンプト・目印・モード
    let prompt = fs::read_to_string(tmp.path().join("prompt.txt")).unwrap();
    assert!(prompt.contains("目印の依頼: rename-7d3") && prompt.contains("sakka-questions") && prompt.contains("# 1. Sakka のスキル"));
    // 目印は、テストを走らせた環境に目印があればその値、無ければ sakka-agent。
    let expected = std::env::var("DAIHON_AGENT").ok().filter(|v| !v.trim().is_empty()).unwrap_or_else(|| "sakka-agent".into());
    assert_eq!(fs::read_to_string(tmp.path().join("mark.txt")).unwrap().trim(), expected);
    assert_eq!(fs::read_to_string(tmp.path().join("mode.txt")).unwrap().trim(), "brief");
    // 人が読む文は標準エラーに出る
    assert!(stderr(&o).contains("形式チェック（v2）"));

    // sakka sessions
    let s = sakka(&root, &["sessions", "--json"], &[]);
    let sj = json(&s);
    let list = sj["sessions"].as_array().unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["session"], j["session"]);
    assert_eq!(list[0]["questions"].as_array().unwrap().len(), 2);
    let text = stdout(&sakka(&root, &["sessions"], &[]));
    assert!(text.contains("名前に使える文字を絞りますか？") && text.contains("session-rename"), "{text}");
}

/// 偽のエージェント: 一覧に 1 行足し、`$FAKE_PERSONA`（空でなければ）の `## 目的` の次の行の末尾に 1 文を足す。
const FAKE_PERSONA_EDIT: &str = r#"#!/bin/sh
set -e
cp "$SAKKA_PROMPT_FILE" "$FAKE_DIR/prompt.txt"
perl -0pi -e 's/\n## 見送り/\n- `session-english` [P3] \@solo-dev: 出力を英語に切り替える\n\n## 見送り/' daihon/scenarios.md
if [ -n "${FAKE_PERSONA:-}" ]; then
  perl -0pi -e 's/(## 目的\n[^\n]*)/$1追記の一文。/' "daihon/personas/$FAKE_PERSONA.md"
fi
echo "書きました。"
"#;

fn persona_edit_run(persona: &str) -> (tempfile::TempDir, PathBuf, Output) {
    let (tmp, root, file, _) = brief_setup("## やってほしいこと\n出力を英語に切り替えたい\n");
    let agent = write_script(tmp.path(), "persona-agent.sh", FAKE_PERSONA_EDIT);
    let cmd = format!("sh {}", agent.display());
    let dir = tmp.path().to_str().unwrap().to_string();
    let o = sakka(&root, &["brief", file.to_str().unwrap(), "--json"], &[("SAKKA_AGENT_ONESHOT_CMD", &cmd), ("FAKE_DIR", &dir), ("FAKE_PERSONA", persona)]);
    (tmp, root, o)
}

#[test]
fn changing_an_approved_persona_is_reported_apart_but_not_blocked() {
    let (tmp, root, o) = persona_edit_run("solo-dev");
    assert!(o.status.success(), "stderr: {}", stderr(&o));
    let j = json(&o);
    assert_eq!(j["ok"], true);
    assert_eq!(j["approved_personas_changed"], serde_json::json!(["solo-dev"]));
    assert!(j["changes"].as_array().unwrap().iter().any(|c| c.as_str().unwrap().starts_with("~ ペルソナ @solo-dev")), "{j}");
    assert!(j["approvals"].as_array().unwrap().iter().any(|a| a.as_str().unwrap().contains("daihon approve persona solo-dev")));
    assert_eq!(j["commit"]["made"], true);
    let err = stderr(&o);
    assert!(err.lines().any(|l| l.contains("承認済みのペルソナを変えた") && l.contains("solo-dev")), "{err}");
    // 書き換えは止めも戻しもしない（commit に入っている）
    assert!(git_out(&root, &["show", "HEAD:daihon/personas/solo-dev.md"]).contains("追記の一文。"));
    // 問答の記録にも残る
    let sdir = PathBuf::from(j["session_dir"].as_str().unwrap());
    let rec: serde_json::Value = serde_json::from_str(&fs::read_to_string(sdir.join("session.json")).unwrap()).unwrap();
    assert_eq!(rec["approved_personas_changed"], serde_json::json!(["solo-dev"]));
    // sakka summary でも、比べる相手の時点で承認済みだったものは分けて出る
    let sum = stdout(&sakka(&root, &["summary", "--since", "HEAD~1"], &[]));
    assert!(sum.lines().any(|l| l.contains("承認済みのペルソナを変えた") && l.contains("solo-dev")), "{sum}");
    assert!(sum.contains("daihon approve persona solo-dev"), "{sum}");
    // 始めの文に決まりがある（2 章）と、3 章に承認の状態が出る
    let prompt = fs::read_to_string(tmp.path().join("prompt.txt")).unwrap();
    let s2 = &prompt[prompt.find("\n# 2.").unwrap()..prompt.find("\n# 3.").unwrap()];
    assert!(s2.lines().any(|l| l.contains("承認済みのペルソナ") && l.contains("新しい種類の使い手") && l.contains("質問")), "{s2}");
    let s3 = &prompt[prompt.find("\n# 3.").unwrap()..prompt.find("\n# 4.").unwrap()];
    assert!(s3.lines().any(|l| l.contains("@solo-dev") && l.contains("承認済み") && !l.contains("承認後に変更あり")), "{s3}");
    assert!(s3.lines().any(|l| l.contains("@two-machine-dev") && l.contains("承認後に変更あり")), "{s3}");
}

#[test]
fn changing_a_not_yet_approved_persona_or_none_has_no_mark() {
    let (_tmp, _root, o) = persona_edit_run("two-machine-dev");
    assert!(o.status.success(), "stderr: {}", stderr(&o));
    let j = json(&o);
    assert_eq!(j["approved_personas_changed"], serde_json::json!([]));
    assert!(j["approvals"].as_array().unwrap().iter().any(|a| a.as_str().unwrap().contains("daihon approve persona two-machine-dev")));
    assert!(!stderr(&o).contains("承認済みのペルソナを変えた"));

    let (_tmp, root, o) = persona_edit_run("");
    assert!(o.status.success(), "stderr: {}", stderr(&o));
    let j = json(&o);
    assert_eq!(j["approved_personas_changed"], serde_json::json!([]));
    assert_eq!(j["approvals"], serde_json::json!([]));
    assert!(!j["changes"].as_array().unwrap().iter().any(|c| c.as_str().unwrap().contains("ペルソナ")), "{j}");
    let err = stderr(&o);
    assert!(!err.contains("承認済みのペルソナを変えた") && !err.contains("daihon approve persona"), "{err}");
    assert!(git_out(&root, &["status", "--porcelain", "daihon/state"]).is_empty());
}

#[test]
fn skill_in_the_prompt_keeps_approved_personas() {
    let (_tmp, root) = example_copy();
    let p = stdout(&sakka(&root, &["prompt"], &[]));
    for words in [
        &["承認済みのペルソナ", "新しい種類の使い手", "書き換えない"][..],
        &["承認済みのペルソナ", "目的", "シナリオの行"],
        &["承認済みのペルソナ", "質問", "変えてよい"],
        &["まだ承認されていないペルソナ", "直してよい"],
        &["代理", "承認", "自分の端末", "ペルソナ"],
    ] {
        assert!(p.lines().any(|l| words.iter().all(|w| l.contains(w))), "{words:?}");
    }
}

#[test]
fn brief_keeps_the_callers_mark_and_does_not_use_the_dialogue_command() {
    let (tmp, root, file, cmd) = brief_setup("## 今回やってほしいこと\n1 行足す\n");
    let dir = tmp.path().to_str().unwrap();
    let o = sakka(
        &root,
        &["brief", file.to_str().unwrap(), "--json"],
        &[("SAKKA_AGENT_ONESHOT_CMD", &cmd), ("SAKKA_AGENT_CMD", "false"), ("FAKE_DIR", dir), ("DAIHON_AGENT", "caller-x")],
    );
    assert!(o.status.success(), "stderr: {}", stderr(&o));
    assert_eq!(fs::read_to_string(tmp.path().join("mark.txt")).unwrap().trim(), "caller-x");
}

#[test]
fn brief_with_errors_does_not_commit() {
    let (tmp, root, file, _) = brief_setup("## やってほしいこと\n壊す\n");
    let agent = write_script(
        tmp.path(),
        "broken.sh",
        "#!/bin/sh\nperl -0pi -e 's/\\n## 見送り/\\n- `session-broken` P1 solo-dev セッションを壊す\\n\\n## 見送り/' daihon/scenarios.md\n",
    );
    let head = git_out(&root, &["rev-parse", "HEAD"]);
    let cmd = format!("sh {}", agent.display());
    let o = sakka(&root, &["brief", file.to_str().unwrap(), "--json"], &[("SAKKA_AGENT_ONESHOT_CMD", &cmd)]);
    assert_eq!(o.status.code(), Some(1), "stderr: {}", stderr(&o));
    let j = json(&o);
    assert_eq!(j["ok"], false);
    assert!(j["validate"]["errors"].as_u64().unwrap() >= 1);
    assert_eq!(j["commit"]["made"], false);
    assert_eq!(j["questions"].as_array().unwrap().len(), 0);
    assert_eq!(git_out(&root, &["rev-parse", "HEAD"]), head);
}

#[test]
fn brief_refuses_a_bad_brief_without_starting_the_agent() {
    let (tmp, root, file, cmd) = brief_setup("## メモ\n1 行\n");
    let dir = tmp.path().to_str().unwrap();
    let o = sakka(&root, &["brief", file.to_str().unwrap()], &[("SAKKA_AGENT_ONESHOT_CMD", &cmd), ("FAKE_DIR", dir)]);
    assert_ne!(o.status.code(), Some(0));
    assert!(stderr(&o).contains("やってほしいこと"), "{}", stderr(&o));
    let missing = tmp.path().join("nothing.md");
    let o = sakka(&root, &["brief", missing.to_str().unwrap(), "--json"], &[("SAKKA_AGENT_ONESHOT_CMD", &cmd), ("FAKE_DIR", dir)]);
    assert_ne!(o.status.code(), Some(0));
    assert_eq!(json(&o)["ok"], false);
    assert!(!tmp.path().join("mark.txt").exists() && !tmp.path().join("prompt.txt").exists());
}

fn put_running_mark(root: &Path, pid: u32) {
    std::fs::create_dir_all(root.join(".kantoku")).unwrap();
    std::fs::write(
        root.join(".kantoku/auto-fix-running.json"),
        format!(r#"{{"pid":{pid},"scenario":"session-handoff","started_at":"2026-12-06T23:00:00+09:00","ends_by":"2026-12-06T23:59:00+09:00"}}"#),
    )
    .unwrap();
}

#[test]
fn writing_commands_refuse_with_75_while_the_daemon_runs_a_fix_loop() {
    let (tmp, root, file, cmd) = brief_setup("## やってほしいこと\n1 行足す\n");
    let dir = tmp.path().to_str().unwrap();
    let mut sleeper = std::process::Command::new("sleep").arg("60").spawn().unwrap();
    put_running_mark(&root, sleeper.id());
    let head = git_out(&root, &["rev-parse", "HEAD"]);
    let env = [("SAKKA_AGENT_ONESHOT_CMD", cmd.as_str()), ("SAKKA_AGENT_CMD", cmd.as_str()), ("FAKE_DIR", dir)];

    let o = sakka(&root, &["brief", file.to_str().unwrap(), "--json"], &env);
    assert_eq!(o.status.code(), Some(75), "stderr: {}", stderr(&o));
    let j = json(&o);
    assert_eq!(j["ok"], false);
    assert_eq!(j["busy"]["scenario"], "session-handoff");
    assert!(j["busy"]["ends_by"].as_str().unwrap().contains("23:59"));

    for args in [vec!["write"], vec!["add", "何か足す", "--yes"], vec!["consult", "--spike", "x"]] {
        let o = sakka(&root, &args, &env);
        assert_eq!(o.status.code(), Some(75), "{args:?}: {}", stderr(&o));
        assert!(stderr(&o).contains("session-handoff") && stderr(&o).contains("23:59"), "{}", stderr(&o));
    }
    let o = sakka(&root, &["answer", file.to_str().unwrap(), "--session", "none", "--json"], &env);
    assert_eq!(o.status.code(), Some(75));
    assert_eq!(json(&o)["busy"]["scenario"], "session-handoff");

    for args in [vec!["summary"], vec!["sessions", "--json"], vec!["validate"], vec!["prompt"]] {
        let o = sakka(&root, &args, &env);
        assert_eq!(o.status.code(), Some(0), "{args:?}: {}", stderr(&o));
    }

    assert!(!tmp.path().join("mark.txt").exists() && !tmp.path().join("prompt.txt").exists());
    assert!(!root.join(".daihon").exists(), "問答の記録を作らない");
    assert_eq!(git_out(&root, &["rev-parse", "HEAD"]), head);

    let _ = sleeper.kill();
    let _ = sleeper.wait();
    // 古い印（pid のプロセスが終わっている）では断らない。
    let o = sakka(&root, &["brief", file.to_str().unwrap(), "--json"], &env);
    assert_ne!(o.status.code(), Some(75), "stderr: {}", stderr(&o));
    assert!(json(&o).get("busy").is_none());
}

/// `sakka answer` の偽のエージェント: プロンプトを控え、起動の数を数え、一覧に 1 行足し、新しい質問を 1 つ出す。
const FAKE_ANSWER: &str = r#"#!/bin/sh
set -e
cp "$SAKKA_PROMPT_FILE" "$FAKE_DIR/prompt2.txt"
echo called >> "$FAKE_DIR/calls2"
echo "$SAKKA_MODE" > "$FAKE_DIR/mode2.txt"
perl -0pi -e 's/\n## 見送り/\n- `session-tag` [P3] \@solo-dev: セッションにタグを付けて探す\n\n## 見送り/' daihon/scenarios.md
cat <<'OUT'
足しました。

```sakka-questions
[{"question": "タグの色を選べるようにしますか？", "recommend": "選べない", "reason": "まずは 1 色で足りる"}]
```
OUT
"#;

/// brief まで済ませる。戻り値は（一時ディレクトリ、リポジトリ、問答の id、Q1、Q2）。
fn answer_setup() -> (tempfile::TempDir, PathBuf, String, String, String) {
    let (tmp, root, file, cmd) = brief_setup("## やってほしいこと\n目印の依頼: rename-7d3\n");
    let dir = tmp.path().to_str().unwrap().to_string();
    let o = sakka(&root, &["brief", file.to_str().unwrap(), "--json"], &[("SAKKA_AGENT_ONESHOT_CMD", &cmd), ("FAKE_DIR", &dir)]);
    assert!(o.status.success(), "stderr: {}", stderr(&o));
    let j = json(&o);
    let s = j["session"].as_str().unwrap().to_string();
    let q1 = j["questions"][0]["id"].as_str().unwrap().to_string();
    let q2 = j["questions"][1]["id"].as_str().unwrap().to_string();
    (tmp, root, s, q1, q2)
}

#[test]
fn answer_writes_the_rest_and_keeps_only_open_questions() {
    let (tmp, root, s, q1, q2) = answer_setup();
    let dir = tmp.path().to_str().unwrap();
    let agent = write_script(tmp.path(), "agent2.sh", FAKE_ANSWER);
    let cmd = format!("sh {}", agent.display());
    let answers = write_script(
        tmp.path(),
        "answers.json",
        &format!(r#"{{"answers": [{{"id": "{q1}", "answer": "other", "text": "名前は 40 文字までにする", "by": "proxy"}}]}}"#),
    );
    let o = sakka(&root, &["answer", answers.to_str().unwrap(), "--session", &s, "--json"], &[("SAKKA_AGENT_ONESHOT_CMD", &cmd), ("FAKE_DIR", dir)]);
    assert!(o.status.success(), "stderr: {}", stderr(&o));
    let j = json(&o);
    assert_eq!(j["ok"], true);
    assert_eq!(j["session"], s.as_str());
    assert_eq!(j["commit"]["made"], true);
    assert!(j["changes"].as_array().unwrap().iter().any(|c| c.as_str().unwrap().starts_with("+ session-tag")));
    let qs = j["questions"].as_array().unwrap();
    assert_eq!(qs.len(), 2, "{j}");
    assert_eq!(qs[0]["id"], q2.as_str());
    assert_eq!(qs[0]["question"], "一覧に古い名前も出しますか？");
    assert_eq!(qs[1]["question"], "タグの色を選べるようにしますか？");
    assert!(qs[1]["id"] != q1.as_str() && qs[1]["id"] != q2.as_str());
    assert_eq!(fs::read_to_string(tmp.path().join("calls2")).unwrap().lines().count(), 1);
    assert_eq!(fs::read_to_string(tmp.path().join("mode2.txt")).unwrap().trim(), "answer");
    let prompt = fs::read_to_string(tmp.path().join("prompt2.txt")).unwrap();
    assert!(prompt.contains("目印の依頼: rename-7d3") && prompt.contains("名前に使える文字を絞りますか？") && prompt.contains("一覧に古い名前も出しますか？"));
    assert!(prompt.lines().filter(|l| l.contains("名前は 40 文字までにする")).all(|l| l.contains("代理")));

    // 残った 2 つに本人として答えると、質問が残らない。
    let ids: Vec<String> = qs.iter().map(|q| q["id"].as_str().unwrap().to_string()).collect();
    let body = ids
        .iter()
        .map(|id| format!(r#"{{"id": "{id}", "answer": "yes", "text": "それで進めてください", "by": "owner"}}"#))
        .collect::<Vec<_>>()
        .join(", ");
    let answers2 = write_script(tmp.path(), "answers2.json", &format!(r#"{{"answers": [{body}]}}"#));
    let agent3 = write_script(tmp.path(), "agent3.sh", "#!/bin/sh\ncp \"$SAKKA_PROMPT_FILE\" \"$FAKE_DIR/prompt3.txt\"\necho 続きを書きました。\n");
    let cmd3 = format!("sh {}", agent3.display());
    // 本人の答えは、目印の無い呼び手から渡す（テストを走らせた環境の目印は空にする）。
    let o = sakka(
        &root,
        &["answer", answers2.to_str().unwrap(), "--session", &s, "--json"],
        &[("SAKKA_AGENT_ONESHOT_CMD", &cmd3), ("FAKE_DIR", dir), ("DAIHON_AGENT", "")],
    );
    assert!(o.status.success(), "stderr: {}", stderr(&o));
    let j = json(&o);
    assert_eq!(j["questions"].as_array().unwrap().len(), 0);
    let prompt3 = fs::read_to_string(tmp.path().join("prompt3.txt")).unwrap();
    assert!(prompt3.contains("それで進めてください"));
    assert!(prompt3.lines().filter(|l| l.contains("それで進めてください")).all(|l| !l.contains("代理")));
    let record = fs::read_to_string(PathBuf::from(j["session_dir"].as_str().unwrap()).join("session.json")).unwrap();
    assert!(record.contains("名前は 40 文字までにする") && record.contains("それで進めてください"));
    let sj = json(&sakka(&root, &["sessions", "--json"], &[]));
    assert_eq!(sj["sessions"][0]["session"], s.as_str());
    assert_eq!(sj["sessions"][0]["questions"].as_array().unwrap().len(), 0);
    assert!(git_out(&root, &["ls-files", ".daihon"]).is_empty());
}

#[test]
fn answer_refuses_bad_answers_without_starting_the_agent() {
    let (tmp, root, s, q1, _) = answer_setup();
    let dir = tmp.path().to_str().unwrap();
    let agent = write_script(tmp.path(), "bad.sh", "#!/bin/sh\necho called >> \"$FAKE_DIR/calls-bad\"\n");
    let cmd = format!("sh {}", agent.display());
    let head = git_out(&root, &["rev-parse", "HEAD"]);
    let before = stdout(&sakka(&root, &["sessions", "--json"], &[]));
    let cases = [
        (r#"{"answers": [{"id": "q-nope", "answer": "yes", "by": "owner"}]}"#.to_string(), s.clone(), Some("q-nope")),
        (format!(r#"{{"answers": [{{"id": "{q1}", "answer": "maybe", "by": "owner"}}]}}"#), s.clone(), None),
        (format!(r#"{{"answers": [{{"id": "{q1}", "answer": "other", "by": "owner"}}]}}"#), s.clone(), None),
        (format!(r#"{{"answers": [{{"id": "{q1}", "answer": "yes", "by": "owner"}}]}}"#), "no-such-session".to_string(), None),
    ];
    for (i, (body, session, needle)) in cases.iter().enumerate() {
        let f = write_script(tmp.path(), &format!("bad{i}.json"), body);
        let o = sakka(&root, &["answer", f.to_str().unwrap(), "--session", session, "--json"], &[("SAKKA_AGENT_ONESHOT_CMD", &cmd), ("FAKE_DIR", dir)]);
        assert_ne!(o.status.code(), Some(0), "{i}");
        assert_eq!(json(&o)["ok"], false);
        if let Some(n) = needle {
            assert!(stdout(&o).contains(n) || stderr(&o).contains(n), "{i}: {}", stderr(&o));
        }
    }
    assert!(!tmp.path().join("calls-bad").exists());
    assert_eq!(git_out(&root, &["rev-parse", "HEAD"]), head);
    assert_eq!(stdout(&sakka(&root, &["sessions", "--json"], &[])), before);
}

/// 目印のある呼び手（Gekidan の Issue #64）: 本人の答えは断り、代理の答えは目印の値つきで残す。
#[test]
fn a_marked_caller_passes_only_proxy_answers_with_its_mark() {
    let (tmp, root, s, q1, _) = answer_setup();
    let dir = tmp.path().to_str().unwrap();
    let bad = write_script(tmp.path(), "bad.sh", "#!/bin/sh\necho called >> \"$FAKE_DIR/calls-bad\"\n");
    let bad_cmd = format!("sh {}", bad.display());
    let head = git_out(&root, &["rev-parse", "HEAD"]);
    let before = stdout(&sakka(&root, &["sessions", "--json"], &[]));
    let owner = write_script(tmp.path(), "a-owner.json", &format!(r#"{{"answers": [{{"id": "{q1}", "answer": "yes", "by": "owner"}}]}}"#));
    let o = sakka(
        &root,
        &["answer", owner.to_str().unwrap(), "--session", &s, "--json"],
        &[("SAKKA_AGENT_ONESHOT_CMD", &bad_cmd), ("FAKE_DIR", dir), ("DAIHON_AGENT", "secretary-x")],
    );
    assert_ne!(o.status.code(), Some(0));
    assert!(stdout(&o).contains("DAIHON_AGENT") || stderr(&o).contains("DAIHON_AGENT"), "{}", stderr(&o));
    assert!(!tmp.path().join("calls-bad").exists());
    assert_eq!(git_out(&root, &["rev-parse", "HEAD"]), head);
    assert_eq!(stdout(&sakka(&root, &["sessions", "--json"], &[])), before);

    let agent = write_script(tmp.path(), "agent2.sh", FAKE_ANSWER);
    let cmd = format!("sh {}", agent.display());
    let proxy = write_script(
        tmp.path(),
        "a-proxy.json",
        &format!(r#"{{"answers": [{{"id": "{q1}", "answer": "other", "text": "名前は 40 文字までにする", "by": "proxy"}}]}}"#),
    );
    let o = sakka(
        &root,
        &["answer", proxy.to_str().unwrap(), "--session", &s, "--json"],
        &[("SAKKA_AGENT_ONESHOT_CMD", &cmd), ("FAKE_DIR", dir), ("DAIHON_AGENT", "secretary-x")],
    );
    assert!(o.status.success(), "stderr: {}", stderr(&o));
    let j = json(&o);
    assert_eq!(j["answered_by"], serde_json::json!({"by": "proxy", "agent": "secretary-x"}));
    let prompt = fs::read_to_string(tmp.path().join("prompt2.txt")).unwrap();
    let lines: Vec<&str> = prompt.lines().filter(|l| l.contains("名前は 40 文字までにする")).collect();
    assert!(!lines.is_empty() && lines.iter().all(|l| l.contains("代理") && l.contains("secretary-x")), "{lines:?}");
    let record = fs::read_to_string(PathBuf::from(j["session_dir"].as_str().unwrap()).join("session.json")).unwrap();
    assert!(record.contains("secretary-x"), "{record}");
}

#[test]
fn an_unmarked_caller_gets_answered_by_without_an_agent() {
    let (tmp, root, s, q1, _) = answer_setup();
    let dir = tmp.path().to_str().unwrap();
    let agent = write_script(tmp.path(), "agent2.sh", FAKE_ANSWER);
    let cmd = format!("sh {}", agent.display());
    let owner = write_script(tmp.path(), "a-owner.json", &format!(r#"{{"answers": [{{"id": "{q1}", "answer": "yes", "by": "owner"}}]}}"#));
    let o = sakka(
        &root,
        &["answer", owner.to_str().unwrap(), "--session", &s, "--json"],
        &[("SAKKA_AGENT_ONESHOT_CMD", &cmd), ("FAKE_DIR", dir), ("DAIHON_AGENT", "")],
    );
    assert!(o.status.success(), "stderr: {}", stderr(&o));
    assert_eq!(json(&o)["answered_by"], serde_json::json!({"by": "owner", "agent": null}));
}

#[test]
fn answer_never_asks_the_agent_to_resume_a_conversation() {
    let (tmp, root, s, q1, _) = answer_setup();
    let bin = tmp.path().join("bin");
    fs::create_dir_all(&bin).unwrap();
    let log = tmp.path().join("claude-args.txt");
    fs::write(bin.join("claude"), format!("#!/bin/sh\nfor a in \"$@\"; do printf '%s\\n' \"$a\" >> '{}'; done\nexit 0\n", log.display())).unwrap();
    std::process::Command::new("chmod").arg("+x").arg(bin.join("claude")).status().unwrap();
    let answers = write_script(tmp.path(), "answers.json", &format!(r#"{{"answers": [{{"id": "{q1}", "answer": "no", "by": "owner"}}]}}"#));
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default());
    let _ = sakka(&root, &["answer", answers.to_str().unwrap(), "--session", &s, "--agent", "claude", "--json", "--no-commit"], &[("PATH", &path), ("DAIHON_AGENT", "")]);
    let args = fs::read_to_string(&log).expect("偽の claude が起動していない");
    for bad in ["--resume", "--continue", "-c", "-r"] {
        assert!(!args.lines().any(|l| l == bad), "{bad} がある: {args}");
    }
}
