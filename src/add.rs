//! `sakka add "<自然言語>"`: 1 回の非対話の呼び出しで、一覧に 1 行足す案を出し、重複を検出して、確認のうえ書く。
//!
//! Daihon の `register`（登録）と `togaki`（ト書き）の後継。v2 では詳細を書かず、一覧の 1 行だけを足す。
//! 重複の検出は、エージェントの申告に、決め打ちの検出（id の一致と、説明の似かた）を足す。
//! 足したあとの台本は daihon-core で形式チェックし、新しいエラーが出る案は書かない。

use std::collections::{BTreeSet, HashSet};
use std::fmt::Write as _;
use std::fs;

use anyhow::{Context, Result, bail};
use daihon_core::Project;
use serde::Deserialize;

use crate::context::{Workspace, render_summary};
use crate::summary::{Summary, snapshot};

/// エージェントが返す案。
#[derive(Debug, Clone, Deserialize)]
pub struct Draft {
    pub id: String,
    #[serde(default)]
    pub priority: Option<String>,
    #[serde(default)]
    pub personas: Vec<String>,
    pub summary: String,
    #[serde(default)]
    pub group: Option<String>,
    #[serde(default)]
    pub risk: Vec<String>,
    #[serde(default)]
    pub after: Vec<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub declined: bool,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub priority_rationale: Option<String>,
    #[serde(default)]
    pub overlaps: Vec<Overlap>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Overlap {
    pub existing_id: String,
    pub reason: String,
}

/// 書く前の案（表示と書き込みに使う）。
#[derive(Debug, Clone)]
pub struct Proposal {
    pub draft: Draft,
    /// 一覧に足す行（補助行を含む）。
    pub block: String,
    /// 重なりのある既存の行（id、理由）。
    pub overlaps: Vec<(String, String)>,
    /// 足したあとの `scenarios.md` の全文。
    pub new_list: String,
    pub list_path: String,
}

fn spec_chapter_14() -> &'static str {
    let spec = daihon_core::SPEC_MARKDOWN;
    match (spec.find("\n## 14. "), spec.find("\n## 15. ")) {
        (Some(a), Some(b)) if a < b => &spec[a + 1..b],
        _ => crate::prompt::spec_part2(),
    }
}

/// エージェントに渡すプロンプト（決まり・今の台本・一覧の形式・要望を、章の区切りで分ける。指示のファイルもここで分ける）。
pub fn build_prompt(ws: &Workspace, request: &str) -> String {
    format!(
        r#"あなたは Sakka（Daihon v2 の台本を書く作家）の、シナリオを 1 行足す係です。
ユーザーの要望を、`scenarios.md` の 1 行（仕様 14.2）にする案を作り、**JSON のオブジェクトを 1 つだけ**返してください。説明の文やコードフェンスは付けないでください。ファイルは書かないでください。

決まり:
1. `summary` は、ペルソナがすること・できることを、ユーザーから見える言葉で 1 行（80 文字以内）。実装の言葉を使わない。
2. `personas` は今の台本にいるペルソナの id だけ。どのペルソナがどの場面で使うかを答えられないときは、`declined: true` にして `reason` に理由を書く（使う人のいない機能は稼働中の一覧に入れない）。
3. `priority` は P0〜P3。既存の行との相対的な大事さで決め、`priority_rationale` に 1 行の理由を書く。
4. `risk` は仕様 14.4 の条件に 1 つずつ当てはめて、当たるものだけ（見立てで足したり外したりしない）。リスクがあれば、先行調査が要ることを `priority_rationale` に一言添える。
5. `after` は、前提になる既存のシナリオの id（あれば）。
6. `group` は、今の一覧のグループ見出しのどれか（合うものがなければ新しい短い名前、グループのない一覧なら null）。
7. `id` は kebab-case の英小文字。既存の id と重ならないこと。
8. 既存の行と同じこと・重なることを言っていれば、`overlaps` に既存の id と理由を書く。

返す JSON の形:
{{"id": "...", "priority": "P2", "personas": ["..."], "summary": "...", "group": "..." , "risk": [], "after": [], "tags": [], "declined": false, "reason": null, "priority_rationale": "...", "overlaps": [{{"existing_id": "...", "reason": "..."}}]}}{sep}{summary}{sep}## 一覧の形式（仕様 14 章）

{spec14}{sep}## ユーザーの要望

{request}
"#,
        summary = render_summary(ws).trim_end(),
        spec14 = spec_chapter_14().trim_end(),
        sep = crate::prompt::SECTION_SEP,
    )
}

/// エージェントの出力から JSON のオブジェクトを取り出す。
pub fn parse_draft(output: &str) -> Result<Draft> {
    let (Some(start), Some(end)) = (output.find('{'), output.rfind('}')) else {
        bail!("エージェントの出力に JSON がありません: {}", output.chars().take(300).collect::<String>())
    };
    if end < start {
        bail!("エージェントの出力の JSON が壊れています");
    }
    serde_json::from_str(&output[start..=end])
        .with_context(|| format!("エージェントの JSON が想定の形ではありません: {}", output.chars().take(300).collect::<String>()))
}

/// kebab-case にして、既存の id と重ならないようにする（Daihon の register と同じやり方）。
pub fn unique_kebab_id(raw: &str, existing: &HashSet<String>) -> String {
    let mut base = String::new();
    let mut prev_dash = true;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            base.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash {
            base.push('-');
            prev_dash = true;
        }
    }
    let base = base.trim_matches('-').to_string();
    let base = if base.is_empty() { "new-scenario".to_string() } else { base };
    if !existing.contains(&base) {
        return base;
    }
    (2..).map(|n| format!("{base}-{n}")).find(|c| !existing.contains(c)).unwrap_or(base)
}

fn bigrams(text: &str) -> BTreeSet<(char, char)> {
    let chars: Vec<char> = text.chars().filter(|c| !c.is_whitespace() && !"、。・,.：:（）()「」".contains(*c)).collect();
    chars.windows(2).map(|w| (w[0], w[1])).collect()
}

/// 2 つの説明の似かた（文字の 2-gram の Jaccard 係数）。
pub fn similarity(a: &str, b: &str) -> f64 {
    let (x, y) = (bigrams(a), bigrams(b));
    if x.is_empty() || y.is_empty() {
        return 0.0;
    }
    let inter = x.intersection(&y).count() as f64;
    let union = x.union(&y).count() as f64;
    inter / union
}

/// 似ていると見なす境目。
pub const SIMILARITY_THRESHOLD: f64 = 0.45;

fn render_block(d: &Draft) -> String {
    let mut s = format!("- `{}`", d.id);
    if let Some(p) = &d.priority {
        let _ = write!(s, " [{p}]");
    }
    for p in &d.personas {
        let _ = write!(s, " @{p}");
    }
    let _ = writeln!(s, ": {}", d.summary.trim());
    if !d.risk.is_empty() {
        let _ = writeln!(s, "  - risk: {}", d.risk.join(", "));
    }
    if !d.declined && !d.after.is_empty() {
        let _ = writeln!(s, "  - after: {}", d.after.join(", "));
    }
    if !d.tags.is_empty() {
        let _ = writeln!(s, "  - tags: {}", d.tags.join(", "));
    }
    if d.declined {
        let _ = writeln!(s, "  - reason: {}", d.reason.as_deref().unwrap_or("使うペルソナがいない").trim());
    }
    s
}

/// `scenarios.md` の全文に行を差し込む（見出しの行を目印にするだけで、行の文法は解釈しない）。
pub fn insert_block(list: &str, block: &str, declined: bool, group: Option<&str>) -> String {
    let lines: Vec<&str> = list.lines().collect();
    let section = if declined { "## 見送り" } else { "## シナリオ" };
    let block_lines: Vec<&str> = block.trim_end().lines().collect();
    let Some(start) = lines.iter().position(|l| l.trim_end() == section) else {
        let mut out = list.trim_end().to_string();
        let _ = write!(out, "\n\n{section}\n\n");
        if let (false, Some(g)) = (declined, group) {
            let _ = writeln!(out, "### {g}");
        }
        out.push_str(block.trim_end());
        out.push('\n');
        return out;
    };
    let end = lines[start + 1..].iter().position(|l| l.starts_with("## ")).map_or(lines.len(), |i| start + 1 + i);
    let last_content = |from: usize, to: usize| (from..to).rev().find(|&i| !lines[i].trim().is_empty());
    let mut insert: Vec<String> = Vec::new();
    let at = match (declined, group) {
        (false, Some(g)) => match (start + 1..end).find(|&i| lines[i].trim_end() == format!("### {g}")) {
            Some(h) => {
                let gend = (h + 1..end).find(|&i| lines[i].starts_with("### ")).unwrap_or(end);
                last_content(h, gend).unwrap_or(h) + 1
            }
            None => {
                insert.push(String::new());
                insert.push(format!("### {g}"));
                last_content(start, end).unwrap_or(start) + 1
            }
        },
        _ => last_content(start, end).unwrap_or(start) + 1,
    };
    if at == start + 1 && insert.is_empty() {
        insert.push(String::new());
    }
    insert.extend(block_lines.iter().map(|l| l.to_string()));
    let mut out: Vec<String> = lines[..at].iter().map(|l| l.to_string()).collect();
    out.extend(insert);
    out.extend(lines[at..].iter().map(|l| l.to_string()));
    let mut text = out.join("\n");
    text.push('\n');
    text
}

/// 案を作る（書かない）。
pub fn propose(ws: &Workspace, project: &Project, output: &str) -> Result<Proposal> {
    let script = &project.script;
    let mut draft = parse_draft(output)?;
    let existing: HashSet<String> =
        script.scenarios.iter().map(|s| s.id.clone()).chain(script.spikes.iter().map(|s| s.id.clone())).collect();
    draft.id = unique_kebab_id(&draft.id, &existing);
    draft.summary = draft.summary.trim().to_string();
    draft.personas.dedup();
    if !draft.declined {
        let unknown: Vec<&String> = draft.personas.iter().filter(|p| script.persona(p).is_none()).collect();
        if draft.personas.is_empty() || !unknown.is_empty() {
            // 使う人のいない機能は稼働中に入れない（ペルソナを足すのは対話で、承認つきで）。
            draft.declined = true;
            draft.reason = Some(format!(
                "使うペルソナが台本にいない（{}）。使う人をペルソナに足すなら `sakka write` で相談する",
                if unknown.is_empty() { "指定なし".to_string() } else { unknown.iter().map(|p| format!("@{p}")).collect::<Vec<_>>().join(" ") }
            ));
            draft.personas.retain(|p| script.persona(p).is_some());
        }
    }
    let mut overlaps: Vec<(String, String)> = Vec::new();
    for o in &draft.overlaps {
        if script.scenario(&o.existing_id).is_some() && !overlaps.iter().any(|(id, _)| id == &o.existing_id) {
            overlaps.push((o.existing_id.clone(), o.reason.clone()));
        }
    }
    for s in &script.scenarios {
        let sim = similarity(&draft.summary, &s.summary);
        if sim >= SIMILARITY_THRESHOLD && !overlaps.iter().any(|(id, _)| id == &s.id) {
            overlaps.push((s.id.clone(), format!("説明が似ている（一致度 {:.0}%）: {}", sim * 100.0, s.summary)));
        }
    }
    let block = render_block(&draft);
    let list_path = script.rel("scenarios.md");
    let current = fs::read_to_string(ws.root.join(&list_path)).with_context(|| format!("{list_path} を読めません"))?;
    let new_list = insert_block(&current, &block, draft.declined, draft.group.as_deref());
    Ok(Proposal { draft, block, overlaps, new_list, list_path })
}

/// 案を表示用の文にする。
pub fn render_proposal(p: &Proposal) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "足す行（{}）:", if p.draft.declined { "## 見送り" } else { "## シナリオ" });
    out.push_str(&p.block);
    if let Some(r) = &p.draft.priority_rationale {
        let _ = writeln!(out, "優先度の理由: {r}");
    }
    if p.overlaps.is_empty() {
        out.push_str("重なる既存の行: なし\n");
    } else {
        out.push_str("重なる既存の行:\n");
        for (id, why) in &p.overlaps {
            let _ = writeln!(out, "  - {id}: {why}");
        }
    }
    out
}

/// 案を足した台本を daihon-core で読み、新しく増えたエラーを返す。
pub fn new_errors(ws: &Workspace, project: &Project, p: &Proposal) -> Vec<String> {
    let mut mem = snapshot(&ws.root, &project.script.dir);
    mem.insert(p.list_path.clone(), p.new_list.clone());
    let after = Project::load_v2_or_empty(&mem, &project.script.dir);
    let before: HashSet<String> = project.report.issues.iter().filter(|i| i.is_error()).map(|i| i.to_string()).collect();
    after.report.issues.iter().filter(|i| i.is_error()).map(|i| i.to_string()).filter(|s| !before.contains(s)).collect()
}

/// 書いて、差分の 1 行を返す。
pub fn write(ws: &Workspace, project: &Project, p: &Proposal) -> Result<String> {
    let before = snapshot(&ws.root, &project.script.dir);
    fs::write(ws.root.join(&p.list_path), &p.new_list).with_context(|| format!("{} を書けません", p.list_path))?;
    let now = Workspace::open(&ws.root)?;
    let Some(new) = now.v2() else { bail!("書いたあとの台本を読めません") };
    let old = Project::load_v2_or_empty(&before, &project.script.dir);
    Ok(Summary::new(&old, new).render("書く前と比べて"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = "# シナリオ一覧\n\n## シナリオ\n\n### A\n- `a` [P0] @p: いち\n  - after: b\n\n### B\n- `b` [P1] @p: に\n\n## 見送り\n- `c`: さん\n  - reason: なし\n";

    #[test]
    fn insert_into_existing_group() {
        let out = insert_block(LIST, "- `n` [P2] @p: よん\n", false, Some("A"));
        assert!(out.contains("  - after: b\n- `n` [P2] @p: よん\n\n### B"));
    }

    #[test]
    fn insert_new_group_at_end_of_section() {
        let out = insert_block(LIST, "- `n` [P2] @p: よん\n", false, Some("C"));
        assert!(out.contains("- `b` [P1] @p: に\n\n### C\n- `n` [P2] @p: よん\n\n## 見送り"));
    }

    #[test]
    fn insert_declined_and_missing_section() {
        let out = insert_block(LIST, "- `n`: よん\n  - reason: 要らない\n", true, None);
        assert!(out.ends_with("  - reason: なし\n- `n`: よん\n  - reason: 要らない\n"));
        let no_declined = "## シナリオ\n- `a` [P0] @p: いち\n";
        let out = insert_block(no_declined, "- `n`: よん\n  - reason: 要らない\n", true, None);
        assert!(out.ends_with("## 見送り\n\n- `n`: よん\n  - reason: 要らない\n"));
    }

    #[test]
    fn unique_ids_and_similarity() {
        let ex: HashSet<String> = ["session-start".to_string()].into();
        assert_eq!(unique_kebab_id("Session Start", &ex), "session-start-2");
        assert_eq!(unique_kebab_id("session rename", &ex), "session-rename");
        assert!(similarity("作業セッションを作り、一覧で確かめる", "作業セッションを作って一覧で確かめる") > SIMILARITY_THRESHOLD);
        assert!(similarity("夜は通知を止める", "作業セッションを作り、一覧で確かめる") < SIMILARITY_THRESHOLD);
    }

    #[test]
    fn parse_draft_tolerates_surrounding_text() {
        let d = parse_draft("案です:\n{\"id\": \"x\", \"summary\": \"する\", \"personas\": [\"p\"]}\n").unwrap();
        assert_eq!(d.id, "x");
        assert!(!d.declined);
    }
}
