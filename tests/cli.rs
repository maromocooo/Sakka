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

fn sakka(root: &Path, args: &[&str], env: &[(&str, &str)]) -> Output {
    let mut cmd = Command::new(BIN);
    cmd.arg("--root").arg(root).args(args);
    cmd.env_remove("SAKKA_AGENT_CMD").env_remove("SAKKA_AGENT_ONESHOT_CMD").env_remove("SAKKA_AGENT");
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
case "$1" in *夜は通知を止めたい*) ;; *) echo "要望が渡っていない" >&2; exit 3;; esac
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
