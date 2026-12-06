//! `sakka answer <答えのファイル> --session <問答の id>`: `sakka brief` が返した質問に答えを渡して、
//! 前の問答を踏まえて台本の続きを書かせる（sakka-answer）。
//!
//! - 答えのファイルは JSON で、`answers` の配列に、1 つずつ `id`（質問の id）・`answer`（`yes`・`no`・`other`）・
//!   `text`（文。`other` のときは必須）・`by`（`owner`＝本人・`proxy`＝代理）を持つ。
//! - 続けるときは、エージェントの CLI の会話を続ける機能（`--resume`・`--continue` など）に頼らない。
//!   問答の記録（依頼、前の質問、答え）と今の台本を材料に、新しく 1 回だけ起動する。
//! - 答えの形と id は、起動の前に全部確かめる。合わなければ起動せず、何も書き換えない。

use std::collections::HashSet;
use std::fs;
use std::path::Path;

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};

use crate::brief::{Question, SessionRecord};

/// 答えの種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Yes,
    No,
    Other,
}

impl Kind {
    fn parse(s: &str) -> Option<Self> {
        match s {
            "yes" => Some(Kind::Yes),
            "no" => Some(Kind::No),
            "other" => Some(Kind::Other),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Yes => "yes",
            Kind::No => "no",
            Kind::Other => "other",
        }
    }

    /// プロンプトでの言い方。
    pub fn label(self) -> &'static str {
        match self {
            Kind::Yes => "はい",
            Kind::No => "いいえ",
            Kind::Other => "別の形",
        }
    }
}

/// だれの答えか。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum By {
    Owner,
    Proxy,
}

impl By {
    fn parse(s: &str) -> Option<Self> {
        match s {
            "owner" => Some(By::Owner),
            "proxy" => Some(By::Proxy),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            By::Owner => "owner",
            By::Proxy => "proxy",
        }
    }
}

/// 確かめた答えの 1 つ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    pub id: String,
    pub kind: Kind,
    pub text: String,
    pub by: By,
}

/// 問答の記録に残す答え（`session.json` の `answers`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnswerRecord {
    pub id: String,
    /// 答えた問い（記録を読むだけで分かるように写す）。
    #[serde(default)]
    pub question: String,
    /// `yes`・`no`・`other`。
    pub answer: String,
    #[serde(default)]
    pub text: String,
    /// `owner`・`proxy`。
    pub by: String,
    /// 受けた時刻（UTC、RFC 3339）。
    #[serde(default)]
    pub at: String,
    /// 何回目の起動で渡した答えか（`sakka brief` が 1 回目なので、最初の答えは 2）。
    #[serde(default)]
    pub round: u32,
}

impl AnswerRecord {
    pub fn kind(&self) -> Option<Kind> {
        Kind::parse(&self.answer)
    }

    pub fn by(&self) -> Option<By> {
        By::parse(&self.by)
    }
}

#[derive(Debug, Deserialize)]
struct RawFile {
    answers: Option<Vec<serde_json::Value>>,
}

/// 答えのファイルを読んで形を確かめ、問答の残っている質問と照らす。合わないところは全部まとめてエラーにする。
pub fn read_answers(path: &Path, record: &SessionRecord) -> Result<Vec<Answer>> {
    let text = match fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) => bail!("答えのファイルを読めません: {}（{e}）", path.display()),
    };
    parse_answers(&text, record).map_err(|e| anyhow::anyhow!("答えのファイル {}: {e:#}", path.display()))
}

/// 答えのファイルの本文を確かめる。
pub fn parse_answers(text: &str, record: &SessionRecord) -> Result<Vec<Answer>> {
    let raw: RawFile = match serde_json::from_str(text) {
        Ok(v) => v,
        Err(e) => bail!("JSON のオブジェクトとして読めません（{e}）。`{{\"answers\": [{{\"id\": …, \"answer\": …, \"text\": …, \"by\": …}}]}}` の形で書いてください"),
    };
    let Some(items) = raw.answers else { bail!("`answers` の配列がありません") };
    if items.is_empty() {
        bail!("`answers` の配列が空です。答える質問を 1 つ以上書いてください");
    }
    let remaining: HashSet<&str> = record.questions.iter().map(|q| q.id.as_str()).collect();
    let answered: HashSet<&str> = record.answers.iter().map(|a| a.id.as_str()).collect();
    let mut problems: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    for (i, item) in items.iter().enumerate() {
        let n = i + 1;
        let Some(obj) = item.as_object() else {
            problems.push(format!("{n} 個目: オブジェクトではありません"));
            continue;
        };
        let field = |k: &str| obj.get(k).and_then(|v| v.as_str()).map(str::to_string);
        let Some(id) = field("id").filter(|s| !s.trim().is_empty()) else {
            problems.push(format!("{n} 個目: `id` がありません"));
            continue;
        };
        let at = format!("{n} 個目（id {id}）");
        if answered.contains(id.as_str()) && !remaining.contains(id.as_str()) {
            problems.push(format!("{at}: もう答えた質問の id です: {id}"));
            continue;
        }
        if !remaining.contains(id.as_str()) {
            problems.push(format!("{at}: 問答 {} に無い質問の id です: {id}", record.session));
            continue;
        }
        if !seen.insert(id.clone()) {
            problems.push(format!("{at}: 同じ id への答えが 2 つ以上あります: {id}"));
            continue;
        }
        let kind = match obj.get("answer") {
            None => {
                problems.push(format!("{at}: `answer` がありません（yes・no・other のどれか）"));
                None
            }
            Some(v) => match v.as_str().and_then(Kind::parse) {
                Some(k) => Some(k),
                None => {
                    problems.push(format!("{at}: `answer` が yes・no・other のどれでもありません: {v}"));
                    None
                }
            },
        };
        let text = match obj.get("text") {
            None | Some(serde_json::Value::Null) => String::new(),
            Some(serde_json::Value::String(s)) => s.trim().to_string(),
            Some(v) => {
                problems.push(format!("{at}: `text` が文字列ではありません: {v}"));
                String::new()
            }
        };
        if kind == Some(Kind::Other) && text.is_empty() {
            problems.push(format!("{at}: `answer` が other なのに `text` がありません"));
        }
        let by = match obj.get("by") {
            None => {
                problems.push(format!("{at}: `by` がありません（owner・proxy のどちらか）"));
                None
            }
            Some(v) => match v.as_str().and_then(By::parse) {
                Some(b) => Some(b),
                None => {
                    problems.push(format!("{at}: `by` が owner・proxy のどちらでもありません: {v}"));
                    None
                }
            },
        };
        if let (Some(kind), Some(by)) = (kind, by) {
            out.push(Answer { id, kind, text, by });
        }
    }
    if !problems.is_empty() {
        bail!("答えを受けられません（エージェントは起動せず、何も書き換えていません）:\n  {}", problems.join("\n  "));
    }
    Ok(out)
}

/// 答えを、問答の記録に残す形にする。
pub fn to_records(answers: &[Answer], record: &SessionRecord, at: &str, round: u32) -> Vec<AnswerRecord> {
    let asked = record.all_asked();
    answers
        .iter()
        .map(|a| AnswerRecord {
            id: a.id.clone(),
            question: asked.iter().find(|q| q.id == a.id).map(|q| q.question.clone()).unwrap_or_default(),
            answer: a.kind.as_str().to_string(),
            text: a.text.clone(),
            by: a.by.as_str().to_string(),
            at: at.to_string(),
            round,
        })
        .collect()
}

/// 答えていない質問（前に出した順のまま）。
pub fn unanswered(record: &SessionRecord, answers: &[Answer]) -> Vec<Question> {
    record.questions.iter().filter(|q| !answers.iter().any(|a| a.id == q.id)).cloned().collect()
}

/// プロンプトの 1 行に収めるため、改行を空白にする。
fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// 答えの 1 行（プロンプト用）。代理の答えには `代理` の印を付け、本人の答えには付けない。
pub fn render_answer_line(r: &AnswerRecord) -> String {
    let kind = r.kind().map(Kind::label).unwrap_or("別の形");
    let who = match r.by() {
        Some(By::Proxy) => "【代理の答え】",
        _ => "【本人の答え】",
    };
    let mut line = format!("- [{}] {} → {who} {kind}", r.id, one_line(&r.question));
    if !r.text.is_empty() {
        line.push_str(&format!("。{}", one_line(&r.text)));
    }
    line
}

/// 質問の 1 行（プロンプト用）。
pub fn render_question_line(q: &Question) -> String {
    let mut line = format!("- [{}] {}", q.id, one_line(&q.question));
    if !q.recommend.is_empty() {
        line.push_str(&format!("（推し: {}", one_line(&q.recommend)));
        if !q.reason.is_empty() {
            line.push_str(&format!("。理由: {}", one_line(&q.reason)));
        }
        line.push('）');
    }
    if !q.choices.is_empty() {
        line.push_str(&format!(" 選択肢: {}", q.choices.iter().map(|c| one_line(c)).collect::<Vec<_>>().join(" / ")));
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brief::{CommitInfo, ValidateCounts};

    fn q(id: &str, text: &str) -> Question {
        Question { id: id.into(), question: text.into(), recommend: String::new(), reason: String::new(), choices: vec![] }
    }

    fn record() -> SessionRecord {
        SessionRecord {
            session: "s1".into(),
            at: "2026-12-06T00:00:00.000Z".into(),
            ok: true,
            validate: ValidateCounts::default(),
            questions: vec![q("q2", "B？"), q("q3", "C？")],
            changes: vec![],
            approvals: vec![],
            commit: CommitInfo::default(),
            asked: vec![q("q1", "A？"), q("q2", "B？"), q("q3", "C？")],
            answers: vec![AnswerRecord {
                id: "q1".into(),
                question: "A？".into(),
                answer: "yes".into(),
                text: String::new(),
                by: "owner".into(),
                at: String::new(),
                round: 2,
            }],
            round: 2,
            updated: None,
        }
    }

    #[test]
    fn good_answers_pass() {
        let a = parse_answers(
            r#"{"answers": [{"id": "q2", "answer": "other", "text": "40 文字まで", "by": "proxy"}, {"id": "q3", "answer": "no", "by": "owner"}]}"#,
            &record(),
        )
        .unwrap();
        assert_eq!(a.len(), 2);
        assert_eq!((a[0].kind, a[0].by), (Kind::Other, By::Proxy));
        assert_eq!((a[1].kind, a[1].by, a[1].text.as_str()), (Kind::No, By::Owner, ""));
        assert_eq!(unanswered(&record(), &a[..1]).iter().map(|q| q.id.as_str()).collect::<Vec<_>>(), vec!["q3"]);
    }

    #[test]
    fn bad_answers_name_the_id_or_reason() {
        let r = record();
        let e = |t: &str| parse_answers(t, &r).unwrap_err().to_string();
        assert!(e(r#"{"answers": [{"id": "q-nope", "answer": "yes", "by": "owner"}]}"#).contains("q-nope"));
        assert!(e(r#"{"answers": [{"id": "q1", "answer": "yes", "by": "owner"}]}"#).contains("もう答えた"));
        assert!(e(r#"{"answers": [{"id": "q2", "answer": "maybe", "by": "owner"}]}"#).contains("maybe"));
        assert!(e(r#"{"answers": [{"id": "q2", "answer": "other", "by": "owner"}]}"#).contains("text"));
        assert!(e(r#"{"answers": [{"id": "q2", "answer": "yes", "by": "someone"}]}"#).contains("someone"));
        assert!(e(r#"{"answers": [{"id": "q2", "answer": "yes"}]}"#).contains("by"));
        assert!(e(r#"{"answers": []}"#).contains("空"));
        assert!(e(r#"[1]"#).contains("JSON"));
        assert!(e(r#"{"answers": [{"id": "q2", "answer": "yes", "by": "owner"}, {"id": "q2", "answer": "no", "by": "owner"}]}"#).contains("2 つ以上"));
    }

    #[test]
    fn proxy_lines_carry_the_mark_and_owner_lines_do_not() {
        let mut r = record().answers[0].clone();
        r.text = "それで進めて\nください".into();
        let owner = render_answer_line(&r);
        assert!(!owner.contains("代理") && owner.contains("それで進めて ください"), "{owner}");
        r.by = "proxy".into();
        assert!(render_answer_line(&r).contains("代理"));
    }
}
