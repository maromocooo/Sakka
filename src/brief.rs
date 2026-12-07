//! `sakka brief <依頼のファイル>` と `sakka sessions`: ほかのエージェントが依頼を渡して Sakka を 1 回回し、
//! 書けた分と聞きたかったことを決まった形（JSON）で受け取る（sakka-in-agent）。
//!
//! - 依頼のファイルは Markdown で、見出しの文に `やってほしいこと` を含む `## ` 見出しが要る。中身はそのままプロンプトに入る。
//! - エージェントは、聞きたかったことを、情報文字列が `sakka-questions` のコードの囲みに JSON の配列で出す。
//!   Sakka はそれを読み、問答の中で重ならない `id` を付ける。
//! - 問答の記録（依頼の本文、出した質問、今回の差分の行、commit）は、リポジトリの実行時ディレクトリ
//!   （`.daihon.toml` の `state_dir`、既定 `.daihon/`）の下の `sakka/sessions/<問答の id>/` に置き、git に入れない。
//!
//! 台本の形式は自前で解釈しない（差分と形式チェックは daihon-core が出す）。

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use crate::context::Workspace;
use crate::prompt::QUESTIONS_FENCE;

/// 依頼のファイルに要る見出しの言葉。
pub const BRIEF_HEADING_WORD: &str = "やってほしいこと";

/// 依頼のファイルを読み、形を確かめる（無い・空・`やってほしいこと` を含む `## ` 見出しが無いときはエラー）。
pub fn read_brief(path: &Path) -> Result<String> {
    let text = match fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) => bail!("依頼のファイルを読めません: {}（{e}）。`## {BRIEF_HEADING_WORD}` の見出しのある Markdown を渡してください", path.display()),
    };
    check_brief(&text).with_context(|| format!("依頼のファイル {}", path.display()))?;
    Ok(text)
}

/// 依頼の本文の形を確かめる。
pub fn check_brief(text: &str) -> Result<()> {
    if text.trim().is_empty() {
        bail!("中身が空です。`## {BRIEF_HEADING_WORD}` の見出しと、その下に依頼を書いてください");
    }
    let has_heading = text.lines().any(|l| l.strip_prefix("## ").is_some_and(|h| h.contains(BRIEF_HEADING_WORD)));
    if !has_heading {
        bail!("見出しの文に「{BRIEF_HEADING_WORD}」を含む `## ` 見出しがありません（例: `## {BRIEF_HEADING_WORD}`）");
    }
    Ok(())
}

/// 返す質問の 1 つ。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Question {
    pub id: String,
    pub question: String,
    #[serde(default)]
    pub recommend: String,
    #[serde(default)]
    pub reason: String,
    #[serde(default)]
    pub choices: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct RawQuestion {
    #[serde(default)]
    question: Option<String>,
    #[serde(default)]
    recommend: Option<serde_json::Value>,
    #[serde(default)]
    reason: Option<serde_json::Value>,
    #[serde(default)]
    choices: Vec<serde_json::Value>,
}

fn value_text(v: &serde_json::Value) -> String {
    match v {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// 出力の中の `sakka-questions` の囲みの中身（いくつあっても順に）。
fn question_blocks(output: &str) -> Vec<String> {
    let mut blocks = Vec::new();
    let mut cur: Option<(char, usize, String)> = None;
    for line in output.lines() {
        let t = line.trim_start();
        match cur.as_mut() {
            None => {
                let Some(ch) = t.chars().next().filter(|c| *c == '`' || *c == '~') else { continue };
                let n = t.chars().take_while(|c| *c == ch).count();
                if n < 3 {
                    continue;
                }
                let info = t[n * ch.len_utf8()..].trim();
                if info.split_whitespace().next() == Some(QUESTIONS_FENCE) {
                    cur = Some((ch, n, String::new()));
                }
            }
            Some((ch, n, body)) => {
                let tt = t.trim_end();
                if tt.len() >= *n && tt.chars().all(|c| c == *ch) {
                    blocks.push(std::mem::take(body));
                    cur = None;
                } else {
                    body.push_str(line);
                    body.push('\n');
                }
            }
        }
    }
    // 閉じていない囲みも、最後まで読む。
    if let Some((_, _, body)) = cur {
        blocks.push(body);
    }
    blocks
}

/// エージェントの出力から質問を読み、`q1`・`q2`… の id を付ける。囲みが無ければ 0 個。
/// 読めなかった囲みは、理由を 2 つ目に返す。
pub fn parse_questions(output: &str) -> (Vec<Question>, Vec<String>) {
    let mut questions = Vec::new();
    let mut notes = Vec::new();
    for (i, block) in question_blocks(output).iter().enumerate() {
        if block.trim().is_empty() {
            continue;
        }
        let raws: Vec<RawQuestion> = match serde_json::from_str::<Vec<RawQuestion>>(block.trim()) {
            Ok(v) => v,
            Err(_) => match serde_json::from_str::<RawQuestion>(block.trim()) {
                Ok(one) => vec![one],
                Err(e) => {
                    notes.push(format!("{} 個目の `{QUESTIONS_FENCE}` の囲みを JSON の配列として読めませんでした: {e}", i + 1));
                    continue;
                }
            },
        };
        for r in raws {
            let Some(q) = r.question.map(|q| q.trim().to_string()).filter(|q| !q.is_empty()) else {
                notes.push(format!("{} 個目の `{QUESTIONS_FENCE}` の囲みに、question の無い要素がありました（飛ばしました）", i + 1));
                continue;
            };
            questions.push(Question {
                id: format!("q{}", questions.len() + 1),
                question: q,
                recommend: r.recommend.as_ref().map(value_text).unwrap_or_default(),
                reason: r.reason.as_ref().map(value_text).unwrap_or_default(),
                choices: r.choices.iter().map(value_text).collect(),
            });
        }
    }
    (questions, notes)
}

/// 形式チェックの件数。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValidateCounts {
    pub errors: usize,
    pub warnings: usize,
}

/// commit の結果。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitInfo {
    pub made: bool,
    pub id: Option<String>,
}

/// 問答の記録（`session.json`）。`sakka sessions` はこれを読む。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionRecord {
    pub session: String,
    /// 始めた時刻（UTC、RFC 3339）。
    pub at: String,
    pub ok: bool,
    #[serde(default)]
    pub validate: ValidateCounts,
    #[serde(default)]
    pub questions: Vec<Question>,
    #[serde(default)]
    pub changes: Vec<String>,
    #[serde(default)]
    pub approvals: Vec<String>,
    /// その回の起動の前に承認済みだったのに、中身が変わったペルソナ。
    #[serde(default)]
    pub approved_personas_changed: Vec<String>,
    #[serde(default)]
    pub commit: CommitInfo,
    /// これまでに出した質問の全部（答えたものも含む。`sakka answer` が id を重ねないために使う）。
    /// 古い記録に無いときは `questions` と同じとみなす。
    #[serde(default)]
    pub asked: Vec<Question>,
    /// これまでに受けた答え（`sakka answer`）。
    #[serde(default)]
    pub answers: Vec<crate::answer::AnswerRecord>,
    /// 何回目の起動まで済んだか（`sakka brief` が 1 回目）。
    #[serde(default = "first_round")]
    pub round: u32,
    /// いちばん新しい起動の時刻（UTC、RFC 3339）。
    #[serde(default)]
    pub updated: Option<String>,
}

fn first_round() -> u32 {
    1
}

impl SessionRecord {
    /// これまでに出した質問の全部（古い記録では `questions`）。
    pub fn all_asked(&self) -> Vec<Question> {
        if self.asked.is_empty() { self.questions.clone() } else { self.asked.clone() }
    }
}

/// 問答の id として受けてよい形か（英数字・`-`・`_` だけ。フォルダの外を指させない）。
pub fn valid_session_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 128 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// 問答の記録を読む（無い・読めないときはエラー。何も書かない）。
pub fn load_session(ws: &Workspace, id: &str) -> Result<(SessionRecord, PathBuf)> {
    if !valid_session_id(id) {
        bail!("問答の id の形が合いません: {id}（`sakka sessions` に出る id を渡してください）");
    }
    let dir = sessions_dir(ws).join(id);
    let path = dir.join(RECORD_FILE);
    let text = match fs::read_to_string(&path) {
        Ok(t) => t,
        Err(_) => bail!("問答 {id} がありません（`sakka sessions` に出る id を渡してください）"),
    };
    let record: SessionRecord =
        serde_json::from_str(&text).with_context(|| format!("問答の記録を読めません: {}", path.display()))?;
    Ok((record, dir))
}

/// 新しく出た質問に、前に出した質問と重ならない id（`q<N>`、続きの番号）を付け直す。
pub fn renumber_after(new: Vec<Question>, asked: &[Question]) -> Vec<Question> {
    let mut next = asked
        .iter()
        .filter_map(|q| q.id.strip_prefix('q').and_then(|n| n.parse::<u64>().ok()))
        .max()
        .unwrap_or(0);
    new.into_iter()
        .map(|mut q| {
            loop {
                next += 1;
                let id = format!("q{next}");
                if !asked.iter().any(|a| a.id == id) {
                    q.id = id;
                    break;
                }
            }
            q
        })
        .collect()
}

/// 問答の記録の置き場所（`<state_dir>/sakka/sessions`）。
pub fn sessions_dir(ws: &Workspace) -> PathBuf {
    ws.root.join(&ws.config.state_dir).join("sakka").join("sessions")
}

/// 依頼の本文の写しのファイル名。
pub const BRIEF_FILE: &str = "brief.md";
/// エージェントの答え（標準出力）の写しのファイル名。
pub const OUTPUT_FILE: &str = "agent-output.md";
/// 問答の記録のファイル名。
pub const RECORD_FILE: &str = "session.json";

/// 新しい問答を始める: id と時刻を決め、記録のフォルダを作って依頼の本文を写す。
pub fn start_session(ws: &Workspace, brief: &str) -> Result<(String, String, PathBuf)> {
    let (id, at) = new_session_id();
    let state = ws.root.join(&ws.config.state_dir);
    fs::create_dir_all(&state).with_context(|| format!("実行時ディレクトリを作れません: {}", state.display()))?;
    // 実行時ディレクトリは git に入れない（daihon の手元の記録と同じやり方）。
    let ignore = state.join(".gitignore");
    if !ignore.exists() {
        fs::write(&ignore, "# daihon・sakka の手元の記録（git には載せない）\n*\n")
            .with_context(|| format!("{} を書けません", ignore.display()))?;
    }
    let dir = sessions_dir(ws).join(&id);
    fs::create_dir_all(&dir).with_context(|| format!("問答の記録のフォルダを作れません: {}", dir.display()))?;
    fs::write(dir.join(BRIEF_FILE), brief).with_context(|| format!("依頼の本文を写せません: {}", dir.display()))?;
    Ok((id, at, dir))
}

/// 問答の記録を書く（エージェントの答えは、1 回目は `agent-output.md`、2 回目からは `agent-output-<回>.md`）。
pub fn save_session(dir: &Path, record: &SessionRecord, agent_output: &str) -> Result<()> {
    let out_name = if record.round <= 1 { OUTPUT_FILE.to_string() } else { format!("agent-output-{}.md", record.round) };
    fs::write(dir.join(out_name), agent_output).with_context(|| format!("エージェントの答えを写せません: {}", dir.display()))?;
    let json = serde_json::to_string_pretty(record)?;
    fs::write(dir.join(RECORD_FILE), json + "\n").with_context(|| format!("問答の記録を書けません: {}", dir.display()))?;
    Ok(())
}

/// そのリポジトリの問答を、新しい順に読む（読めない記録は飛ばす）。
pub fn list_sessions(ws: &Workspace) -> Vec<SessionRecord> {
    let Ok(entries) = fs::read_dir(sessions_dir(ws)) else { return Vec::new() };
    let mut out: Vec<SessionRecord> = entries
        .flatten()
        .filter(|e| e.path().is_dir())
        .filter_map(|e| fs::read_to_string(e.path().join(RECORD_FILE)).ok())
        .filter_map(|t| serde_json::from_str::<SessionRecord>(&t).ok())
        .collect();
    out.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| b.session.cmp(&a.session)));
    out
}

/// `sakka sessions` の表示用の文。
pub fn render_sessions(records: &[SessionRecord]) -> String {
    let mut out = String::new();
    if records.is_empty() {
        out.push_str("問答はまだありません（`sakka brief <依頼のファイル>` で始まります）。\n");
        return out;
    }
    for r in records {
        let commit = match (&r.commit.made, &r.commit.id) {
            (true, Some(id)) => format!("commit {}", id.chars().take(7).collect::<String>()),
            _ => "commit なし".to_string(),
        };
        let _ = writeln!(out, "問答 {}（{}、{}、形式チェックのエラー {} 件）", r.session, r.at, commit, r.validate.errors);
        if r.changes.is_empty() {
            out.push_str("  今回の差分: なし\n");
        } else {
            out.push_str("  今回の差分:\n");
            for c in &r.changes {
                let _ = writeln!(out, "    {c}");
            }
        }
        if r.questions.is_empty() {
            out.push_str("  残っている質問: なし\n");
        } else {
            out.push_str("  残っている質問:\n");
            for q in &r.questions {
                let _ = write!(out, "    [{}] {}", q.id, q.question);
                if !q.recommend.is_empty() {
                    let _ = write!(out, "（推し: {}", q.recommend);
                    if !q.reason.is_empty() {
                        let _ = write!(out, "。理由: {}", q.reason);
                    }
                    out.push('）');
                }
                out.push('\n');
                if !q.choices.is_empty() {
                    let _ = writeln!(out, "      選択肢: {}", q.choices.join(" / "));
                }
            }
        }
        for a in &r.approvals {
            let _ = writeln!(out, "  承認が要る（人が自分の端末で）: {a}");
        }
    }
    out
}

/// 今の時刻（UTC、RFC 3339、ミリ秒まで）。
pub fn now_rfc3339() -> String {
    new_session_id().1
}

/// 問答の id（`YYYYMMDD-HHMMSS-<4 桁>`、UTC）と、時刻（RFC 3339、ミリ秒まで）。
fn new_session_id() -> (String, String) {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    let secs = now.as_secs();
    let millis = now.subsec_millis();
    let (y, mo, d) = civil_from_days((secs / 86_400) as i64);
    let rem = secs % 86_400;
    let (h, mi, s) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    let tag = (now.subsec_nanos() ^ std::process::id().wrapping_mul(2_654_435_761)) & 0xffff;
    let id = format!("{y:04}{mo:02}{d:02}-{h:02}{mi:02}{s:02}-{tag:04x}");
    let at = format!("{y:04}-{mo:02}-{d:02}T{h:02}:{mi:02}:{s:02}.{millis:03}Z");
    (id, at)
}

/// 1970-01-01 からの日数を（年、月、日）にする。
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brief_needs_the_heading() {
        assert!(check_brief("## やってほしいこと\n直す\n").is_ok());
        assert!(check_brief("## 今回やってほしいこと\n直す\n").is_ok());
        let e = check_brief("## メモ\n1 行\n").unwrap_err().to_string();
        assert!(e.contains("やってほしいこと"));
        assert!(check_brief("  \n").is_err());
        assert!(check_brief("### やってほしいこと\n").is_err());
    }

    #[test]
    fn questions_get_unique_ids() {
        let out = "足しました。\n\n```sakka-questions\n[\n {\"question\": \"A？\", \"recommend\": \"a\", \"reason\": \"r\"},\n {\"question\": \"B？\", \"recommend\": \"b\", \"reason\": \"s\", \"choices\": [\"x\", \"y\"]}\n]\n```\n";
        let (qs, notes) = parse_questions(out);
        assert!(notes.is_empty());
        assert_eq!(qs.len(), 2);
        assert_eq!((qs[0].id.as_str(), qs[1].id.as_str()), ("q1", "q2"));
        assert_eq!(qs[1].choices, vec!["x", "y"]);
        assert_eq!(qs[0].recommend, "a");
    }

    #[test]
    fn no_fence_no_questions_and_broken_fence_is_noted() {
        assert!(parse_questions("```json\n[{\"question\": \"x\"}]\n```\n").0.is_empty());
        let (qs, notes) = parse_questions("````sakka-questions\nnot json\n````\n");
        assert!(qs.is_empty());
        assert_eq!(notes.len(), 1);
    }

    fn q(id: &str, text: &str) -> Question {
        Question { id: id.into(), question: text.into(), recommend: String::new(), reason: String::new(), choices: vec![] }
    }

    #[test]
    fn new_questions_never_reuse_old_ids() {
        let asked = vec![q("q1", "A"), q("q2", "B")];
        let got = renumber_after(vec![q("q1", "C"), q("q2", "D")], &asked);
        assert_eq!(got.iter().map(|q| q.id.as_str()).collect::<Vec<_>>(), vec!["q3", "q4"]);
        assert_eq!(renumber_after(vec![q("q1", "C")], &[])[0].id, "q1");
    }

    #[test]
    fn session_ids_cannot_leave_the_folder() {
        assert!(valid_session_id("20261206-072841-1a2b"));
        assert!(!valid_session_id("../x"));
        assert!(!valid_session_id(""));
        assert!(!valid_session_id("a/b"));
    }

    #[test]
    fn civil_dates() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(20_793), (2026, 12, 6));
        assert_eq!(civil_from_days(11_016), (2000, 2, 29));
    }
}
