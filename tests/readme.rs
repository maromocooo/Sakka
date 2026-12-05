//! README の「対話なしで回すとき許すコマンド」の一覧が、スキル（`SKILL.md`）の 2 章と 7 章が
//! エージェントに打たせるコマンドとずれていないこと（Gekidan の Issue #29）。

use std::path::Path;

fn read(rel: &str) -> String {
    std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(rel)).unwrap()
}

/// `## <head>` で始まる節（下の `###` を含み、次の `## ` の前まで）。
fn section(text: &str, head: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for line in text.lines() {
        if line.starts_with("## ") {
            inside = line.starts_with(&format!("## {head}"));
        }
        if inside {
            out.push_str(line);
            out.push('\n');
        }
    }
    assert!(!out.is_empty(), "節 `## {head}` が無い");
    out
}

/// コードブロックの外のインラインコード。
fn inline_codes(text: &str) -> Vec<String> {
    let mut codes = Vec::new();
    let mut fenced = false;
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
            continue;
        }
        if fenced {
            continue;
        }
        codes.extend(line.split('`').skip(1).step_by(2).map(str::to_string));
    }
    codes
}

/// コードブロックの中身（1 つずつ）。
fn code_blocks(text: &str) -> Vec<String> {
    let mut blocks = Vec::new();
    let mut cur: Option<String> = None;
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            match cur.take() {
                Some(b) => blocks.push(b),
                None => cur = Some(String::new()),
            }
        } else if let Some(b) = cur.as_mut() {
            b.push_str(line);
            b.push('\n');
        }
    }
    blocks
}

fn readme_sections() -> Vec<(&'static str, String)> {
    vec![
        ("README.md", section(&read("README.md"), "Replacing the agent")),
        ("README.ja.md", section(&read("README.ja.md"), "エージェントの差し替え")),
    ]
}

#[test]
fn readme_allows_every_command_the_skill_runs() {
    let skill = read("skills/sakka/SKILL.md");
    let mut wanted: Vec<String> = ["2.", "7."]
        .iter()
        .flat_map(|h| inline_codes(&section(&skill, h)))
        .filter(|c| ["daihon ", "sakka ", "kantoku "].iter().any(|p| c.starts_with(p)))
        .filter(|c| !c.contains("approve") && !c.contains("check"))
        .map(|c| c.split_whitespace().take(2).collect::<Vec<_>>().join(" "))
        .collect();
    wanted.sort();
    wanted.dedup();
    assert!(!wanted.is_empty());
    for (name, sec) in readme_sections() {
        let codes = inline_codes(&sec);
        for w in &wanted {
            assert!(codes.iter().any(|c| c.starts_with(w.as_str())), "{name} の一覧に `{w}` が無い（スキルが打たせる）");
        }
        for w in ["git status", "git diff", "git log", "daihon init", "daihon check", "daihon approve"] {
            assert!(codes.iter().any(|c| c.starts_with(w)), "{name} に `{w}` が無い");
        }
    }
}

#[test]
fn readme_example_never_allows_human_records() {
    for (name, sec) in readme_sections() {
        let blocks: Vec<String> = code_blocks(&sec).into_iter().filter(|b| b.contains("--allowedTools")).collect();
        assert!(!blocks.is_empty(), "{name} に --allowedTools の例が無い");
        for b in blocks {
            for bad in ["daihon check", "daihon approve", "Bash(daihon:*)", "Bash(daihon *)", "Bash(daihon)"] {
                assert!(!b.contains(bad), "{name} の例に {bad} がある");
            }
        }
    }
}
