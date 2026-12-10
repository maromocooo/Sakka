//! 既定のテンプレート 9 つで、大きな台本の指示を渡しても、引数 1 つずつが小さいままであること（Gekidan の Issue #91）。
//! Linux は大きすぎる引数 1 つを断る。macOS には上限が無いので、ここで大きさを線と比べる（どの OS でも同じに回る）。

use std::fs;
use std::path::Path;

use sakka::agent::{self, AgentKind, Template};
use sakka::prompt::SECTION_SEP;

/// 引数 1 つの大きさの線（バイト）。
const ARG_LINE: usize = 16384;
/// 大きな台本の中身の目印（どの引数にも入ってはいけない）。
const BIG_ROW: &str = "big-script-row-";

/// 指示の全文が 131072 バイトを大きく超える、大きな台本の指示（章の区切りは本物と同じ）。
fn big_prompt() -> String {
    let mut s = String::from("# Sakka として台本を書く\n\n前置き。");
    s.push_str(SECTION_SEP);
    s.push_str("# 1. Sakka のスキル\n\n");
    for i in 0..300 {
        s.push_str(&format!("## 決まり {i}\n\nスキルの本文の行 {i}。\n\n"));
    }
    s.push_str(SECTION_SEP);
    s.push_str("# 2. このセッションでやること\n\n- モード: 追加・変更\n");
    s.push_str(SECTION_SEP);
    s.push_str("# 3. 今の台本\n\n### セッション\n\n");
    for i in 1..=4000 {
        s.push_str(&format!("- `{BIG_ROW}{i:04}` [P3] @solo-dev: ふくらませるための行 {i:04}\n"));
    }
    s.push_str(SECTION_SEP);
    s.push_str("# 4. 形式の仕様\n\n");
    for i in 0..300 {
        s.push_str(&format!("### {i}. 節\n\n仕様の本文 {i}。\n\n"));
    }
    s
}

fn nine_templates() -> Vec<(String, Template, bool)> {
    let mut out = Vec::new();
    for k in [AgentKind::Claude, AgentKind::Codex, AgentKind::Agy] {
        out.push((format!("{k:?} interactive"), Template::default_of(k.interactive_template()), false));
        out.push((format!("{k:?} oneshot"), Template::default_of(k.oneshot_template()), true));
        out.push((format!("{k:?} oneshot_write"), Template::default_of(k.oneshot_write_template()), true));
    }
    out
}

#[test]
fn arg_size_default_templates_stay_small_with_a_big_script() {
    let prompt = big_prompt();
    assert!(prompt.len() > 2 * 131072, "大きな台本の指示が小さすぎる: {}", prompt.len());
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let state = root.join(".daihon");
    let templates = nine_templates();
    assert_eq!(templates.len(), 9);
    for (name, t, oneshot) in templates {
        let launch = agent::prepare(&t, &prompt, "Sakka として始めてください。", &root, &state, oneshot).unwrap();
        assert!(launch.args.len() > 1, "{name}: 引数が無い");
        for (i, a) in launch.args.iter().enumerate() {
            assert!(a.len() <= ARG_LINE, "{name} の引数 {i} が {} バイトで、線の {ARG_LINE} を超える", a.len());
            assert!(!a.contains(BIG_ROW), "{name} の引数 {i} に大きな台本の中身がある");
            assert!(!a.contains("# 1. Sakka のスキル") && !a.contains("# 4. 形式の仕様"), "{name} の引数 {i} に指示の本文がある");
        }
        // 引数には、分けたファイルの置き場がある。
        let dir = launch.files.parts_dir.to_string_lossy().into_owned();
        assert!(launch.args.iter().any(|a| a.contains(&dir)), "{name}: 引数に指示のファイルの置き場が無い");
        // 全文はファイルにある。
        assert_eq!(fs::read_to_string(&launch.files.full).unwrap(), prompt, "{name}: 全文のファイルが全文と違う");
    }
    // 終わったら（落とすと）消える。
    let left: Vec<_> = fs::read_dir(state.join("sakka/prompts")).unwrap().flatten().collect();
    assert!(left.is_empty(), "指示のファイルが残っている: {left:?}");
}

#[test]
fn arg_size_split_files_are_small_marked_and_join_back() {
    let prompt = big_prompt();
    let tmp = tempfile::tempdir().unwrap();
    let state = tmp.path().join(".daihon");
    let t = Template::default_of(AgentKind::Claude.oneshot_write_template());
    let launch = agent::prepare(&t, &prompt, "始めて", tmp.path(), &state, true).unwrap();
    let n = launch.files.parts.len();
    assert!(n >= 5, "分けたファイルが {n} 個");
    let mut joined = String::new();
    for (k, p) in launch.files.parts.iter().enumerate() {
        let body = fs::read_to_string(launch.files.parts_dir.join(&p.name)).unwrap();
        assert!(body.len() <= agent::PART_LIMIT, "{} が {} バイト", p.name, body.len());
        let (head, last) = body.trim_end_matches('\n').rsplit_once('\n').unwrap();
        assert!(last.contains(&format!("{}/{n}", k + 1)), "{} の最後の行: {last}", p.name);
        assert_eq!(last.split_whitespace().last(), Some(p.mark.as_str()));
        joined.push_str(head);
        joined.push('\n');
    }
    assert_eq!(joined, prompt);
    let kickoff = launch.args.last().unwrap();
    assert!(kickoff.contains("SAKKA-READ:") && kickoff.contains("読み直"));
    for p in &launch.files.parts {
        assert!(!kickoff.contains(&p.mark), "短い文に印の値がある");
    }
}

#[test]
fn arg_size_custom_prompt_template_stops_before_starting_when_too_large() {
    let prompt = big_prompt();
    let tmp = tempfile::tempdir().unwrap();
    let state = tmp.path().join(".daihon");
    let t = Template::custom_of(vec!["sh".into(), "-c".into(), "exit 0".into(), "{prompt}".into()]);
    let e = agent::prepare(&t, &prompt, "始めて", tmp.path(), &state, true).unwrap_err().to_string();
    assert!(e.contains("{prompt_file}") && e.contains("{kickoff}") && !e.contains('\n'), "{e}");
    // 止めたときも、置いたファイルは残らない。
    assert!(fs::read_dir(state.join("sakka/prompts")).unwrap().next().is_none());
    // 差し込みの無いテンプレートは止まらず、最後の引数に短い文を受け取る。
    let t = Template::custom_of(vec!["sh".into(), "agent.sh".into()]);
    let launch = agent::prepare(&t, &prompt, "始めて", tmp.path(), &state, true).unwrap();
    assert_eq!(launch.args.len(), 3);
    assert!(launch.args[2].len() <= ARG_LINE && launch.args[2].contains("読み直") && !launch.args[2].contains("SAKKA-READ"));
    assert!(Path::new(&launch.files.full).is_file());
}
