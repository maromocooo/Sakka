//! プロンプトを組み立てる: スキル ＋ このセッションでやること ＋ 今の台本の要約 ＋ 仕様の本文。

use std::fmt::Write as _;
use std::fs;

use anyhow::{Result, bail};
use daihon_core::{SPEC_MARKDOWN, Status, status_report};

use crate::answer::{AnswerRecord, render_answer_line, render_question_line};
use crate::brief::Question;
use crate::context::{Kind, Workspace, render_summary, row_line, row_sublines};
use crate::skill;

/// 対話のモード。
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum Mode {
    /// 新規作成・追加・変更（台本の有無で自動で切り替える）。
    Write,
    /// 着手が近いシナリオの詳細（要件とチェック）を書く。
    Detail,
    /// 先行調査の結果や発見を相談し、仕分ける。
    Consult,
    /// v1 から移した台本の書き直し。
    Migrate,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Write => "write",
            Mode::Detail => "detail",
            Mode::Consult => "consult",
            Mode::Migrate => "migrate",
        }
    }
}

/// プロンプトの組み立ての指定。
#[derive(Debug, Clone, Default)]
pub struct Request {
    pub mode: Option<Mode>,
    pub scenario: Option<String>,
    pub spike: Option<String>,
    pub finding: Option<String>,
}

impl Request {
    pub fn mode(&self) -> Mode {
        self.mode.unwrap_or(if self.spike.is_some() || self.finding.is_some() { Mode::Consult } else { Mode::Write })
    }
}

/// 仕様の本文のうち、第 2 部（v2）だけ。見つからなければ全文。
pub fn spec_part2() -> &'static str {
    match SPEC_MARKDOWN.find("\n# 第 2 部") {
        Some(pos) => &SPEC_MARKDOWN[pos + 1..],
        None => SPEC_MARKDOWN,
    }
}

/// エージェントに最初に送る短い依頼の 1 文目（このあとに、指示のファイルを読むように言う文が続く）。
pub fn kickoff(req: &Request) -> String {
    let what = match req.mode() {
        Mode::Write => "台本を書く対話",
        Mode::Detail => "着手が近いシナリオの詳細を書く対話",
        Mode::Consult => "先行調査の結果や発見を相談する対話",
        Mode::Migrate => "v1 から移した台本を書き直す対話",
    };
    format!("Sakka として、{what}を始めてください。下の指示のファイルを読んだら、指示どおり、まず今の台本で先に知らせるべきことを短く見せてから、私に問いかけてください。")
}

/// `sakka add` の短い文の 1 文目。
pub const LEAD_ADD: &str = "Sakka の、一覧に 1 行足す係として、下の指示のファイルを読み、指示のとおりに 1 回だけ答えてください。";
/// `sakka brief` の短い文の 1 文目。
pub const LEAD_BRIEF: &str = "Sakka として、下の指示のファイルを読み、指示にある依頼のとおりに、対話なしで 1 回だけ台本を書いてください。";
/// `sakka answer` の短い文の 1 文目。
pub const LEAD_ANSWER: &str = "Sakka として、下の指示のファイルを読み、指示にある答えを受けて、対話なしで 1 回だけ台本の続きを書いてください。";

/// 章（スキル・このセッションでやること・今の台本・形式の仕様）の区切り。指示のファイルはここでも分ける。
pub const SECTION_SEP: &str = "\n\n==========\n\n";

/// プロンプト全体を組み立てる。
pub fn build(ws: &Workspace, req: &Request) -> Result<String> {
    let mode = req.mode();
    let session = session_section(ws, req, mode)?;
    Ok(assemble(ws, &session))
}

/// 依頼のファイルで 1 回だけ書く（`sakka brief`）ときのプロンプト。
/// スキル・今の台本の要約・形式の仕様に、依頼の本文と、聞きたかったことの出し方（`sakka-questions` の囲み）を入れる。
pub fn build_brief(ws: &Workspace, brief: &str) -> String {
    assemble(ws, &brief_section(ws, brief))
}

/// `sakka brief`・`sakka answer` の「このセッションでやること」に入れる、承認済みのペルソナの決まり（スキルの 4.2 と同じ向き）。
pub const KEEP_APPROVED_PERSONAS: &str = "承認済みのペルソナ（「3. 今の台本」で承認済みと出るもの）は、頼みが新しい種類の使い手を求めるときのほかは書き換えない。\
     同じ使い手が使う機能を足すだけなら、ペルソナの目的などに文を足さず、機能はシナリオの行に書く。\
     どうしても変えたいときは、書き換えずに、前と後の文を見せて質問として出す（聞きたかったことの囲みで。おすすめつき）。\
     変えてよいと答えが来たときだけ書き換える（代理の答えで変えてよいとなっても、承認はオーナーが自分の端末で打つ）。\
     未承認・承認後に変更ありのペルソナは今までどおり直してよく、新しい種類の使い手が要るときは今までどおり新しいペルソナを足す。\n";

/// エージェントが聞きたかったことを出す囲みの情報文字列。
pub const QUESTIONS_FENCE: &str = "sakka-questions";

fn brief_section(ws: &Workspace, brief: &str) -> String {
    let mut out = String::new();
    let dir = ws.script_dir();
    out.push_str("- モード: **依頼で 1 回だけ書く**（対話なし。ユーザーに問いかけても、この回のうちに答えは返らない）\n");
    let _ = writeln!(out, "- 台本ディレクトリ: `{dir}/`");
    out.push_str(
        "\n進め方: 下の「依頼の本文」を、ユーザーの依頼として読む。スキルの決まり（書いてよい範囲、ペルソナを先に、使う人のいない機能は入れない、\
         機械的に決めること）に従って、依頼から決められる分だけ台本を書く。決めるのにユーザーの答えが要ることは、推しの案があっても勝手に決めずに、\
         最後に「聞きたかったことの出し方」の形で出す（あとで答えを渡されて続きを書く）。\n\
         承認と人の確認は記録しない（`daihon check`・`daihon approve` は打たない。ペルソナを足した・変えたときの承認の案内は Sakka が出す）。\n\
         台本のメモに依頼や答えを写すときは、個人の情報（名前、連絡先、メールの中身など）を入れない。\n\
         形式チェックと今回の差分は、終わったあとに Sakka が出す。最後の答えは、したことの短い報告と、聞きたかったことの囲みだけでよい。\n",
    );
    out.push_str(KEEP_APPROVED_PERSONAS);
    brief_body(&mut out, "依頼の本文", brief);
    questions_howto(&mut out, "");
    out
}

fn brief_body(out: &mut String, heading: &str, brief: &str) {
    let fence = if brief.contains("````") { "``````" } else { "````" };
    let _ = writeln!(out, "\n## {heading}\n\n{fence}markdown\n{}\n{fence}", brief.trim_end());
}

fn questions_howto(out: &mut String, extra: &str) {
    let _ = writeln!(
        out,
        "\n## 聞きたかったことの出し方\n\n\
         聞きたかったことがあれば、最後の答えの中に、情報文字列が `{QUESTIONS_FENCE}` のコードの囲みを 1 つ置き、JSON の配列で出す。\
         1 つずつ `question`（問い）・`recommend`（推しの答え）・`reason`（推す理由）を書き、選ぶ形の問いなら `choices`（選択肢の配列）も書く。\
         聞きたいことが無ければ、囲みは出さない。{extra}\n\n\
         ```{QUESTIONS_FENCE}\n\
         [\n  {{\"question\": \"…ですか？\", \"recommend\": \"…\", \"reason\": \"…\", \"choices\": [\"…\", \"…\"]}}\n]\n\
         ```"
    );
}

/// `sakka answer` のプロンプトの材料（問答の記録から集めたもの）。
pub struct AnswerInput<'a> {
    /// 前の依頼の本文。
    pub brief: &'a str,
    /// 前に出した質問の全部。
    pub asked: &'a [Question],
    /// 前の回までに受けた答え。
    pub earlier: &'a [AnswerRecord],
    /// 今回の答え。
    pub now: &'a [AnswerRecord],
    /// 答えていない質問。
    pub unanswered: &'a [Question],
}

/// 質問に答えを受けて、続きを 1 回だけ書く（`sakka answer`）ときのプロンプト。
/// エージェントの会話を続ける機能には頼らず、問答の記録（依頼、前の質問、答え）と今の台本をここに全部入れる。
pub fn build_answer(ws: &Workspace, input: &AnswerInput) -> String {
    assemble(ws, &answer_section(ws, input))
}

fn answer_section(ws: &Workspace, input: &AnswerInput) -> String {
    let mut out = String::new();
    let dir = ws.script_dir();
    out.push_str("- モード: **答えを受けて続きを 1 回だけ書く**（対話なし。前の会話は引き継いでいない。要ることは下に全部ある）\n");
    let _ = writeln!(out, "- 台本ディレクトリ: `{dir}/`");
    out.push_str(
        "\n進め方: 前に、下の「前の依頼の本文」で 1 回書き、決めるのにユーザーの答えが要ることを質問として出した。その答えが「今回の答え」にある。\
         今の台本（3 章）と、依頼・質問・答えを読み、答えで決まった分の続きを書く。スキルの決まり（書いてよい範囲、ペルソナを先に、\
         使う人のいない機能は入れない、機械的に決めること）は今までどおり守る。\n\
         答えの行には、だれの答えかの印がある。【本人の答え】はオーナー本人の答え、【代理の答え】は本人ではなく依頼したエージェントなどが代わりに出した答え。\
         台本のメモに答えを写すときは、本人の答えと代理の答えを書き分ける（代理の答えは、あとで本人が覆すことがある）。\n\
         「答えていない質問」は、まだ答えが無いので勝手に決めない（もう一度出さなくてよい。Sakka が残しておく）。\n\
         承認と人の確認は記録しない（`daihon check`・`daihon approve` は打たない）。台本のメモに依頼や答えを写すときは、個人の情報を入れない。\n\
         形式チェックと今回の差分は、終わったあとに Sakka が出す。最後の答えは、したことの短い報告と、新しく聞きたいことの囲みだけでよい。\n",
    );
    out.push_str(KEEP_APPROVED_PERSONAS);
    brief_body(&mut out, "前の依頼の本文", input.brief);
    out.push_str("\n## 前に出した質問（全部）\n\n");
    if input.asked.is_empty() {
        out.push_str("（なし）\n");
    }
    for q in input.asked {
        let _ = writeln!(out, "{}", render_question_line(q));
    }
    if !input.earlier.is_empty() {
        out.push_str("\n## 前の回までの答え\n\n");
        for a in input.earlier {
            let _ = writeln!(out, "{}", render_answer_line(a));
        }
    }
    out.push_str("\n## 今回の答え\n\n");
    for a in input.now {
        let _ = writeln!(out, "{}", render_answer_line(a));
    }
    out.push_str("\n## 答えていない質問\n\n");
    if input.unanswered.is_empty() {
        out.push_str("（なし）\n");
    }
    for q in input.unanswered {
        let _ = writeln!(out, "{}", render_question_line(q));
    }
    questions_howto(&mut out, "前に出した質問と同じことは、もう一度出さない。");
    out
}

fn assemble(ws: &Workspace, session: &str) -> String {
    let mut out = String::new();
    out.push_str("# Sakka として台本を書く\n\n");
    out.push_str(
        "このプロンプトは `sakka prompt` が組み立てたものです。次の 4 つが順に入っています。\n\n\
         1. Sakka のスキル（ふるまいの決まり。必ず従う）\n\
         2. このセッションでやること（モードと対象）\n\
         3. 今の台本の要約（daihon-core で読んだもの）\n\
         4. 形式の仕様（Daihon の `docs/scenario-format.md` 第 2 部。形式の正本）\n\n\
         スキルの「形式の仕様の読み方」にある `daihon spec` は、4 が入っているので実行しなくてよい。",
    );
    out.push_str(SECTION_SEP);
    out.push_str("# 1. Sakka のスキル\n\n");
    out.push_str(&skill::render_for_prompt());
    out.push_str(SECTION_SEP);
    out.push_str("# 2. このセッションでやること\n\n");
    out.push_str(session);
    out.push_str(SECTION_SEP);
    out.push_str("# 3. 今の台本\n\n");
    out.push_str(&render_summary(ws));
    out.push_str(SECTION_SEP);
    out.push_str("# 4. 形式の仕様（Daihon の docs/scenario-format.md 第 2 部）\n\n");
    out.push_str(spec_part2());
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out
}

fn closing_note(out: &mut String) {
    out.push_str(
        "\n終わる前に、スキルの 7 章の締め（形式チェック → 今回の差分 → 読んでほしい範囲 → ペルソナの承認の案内 → 残したこと）を必ず行う。\n",
    );
}

fn session_section(ws: &Workspace, req: &Request, mode: Mode) -> Result<String> {
    let mut out = String::new();
    let dir = ws.script_dir();
    match mode {
        Mode::Write => match ws.kind {
            Kind::None => {
                let _ = writeln!(out, "- モード: **新規作成**（台本はまだありません）");
                let _ = writeln!(out, "- 台本ディレクトリ: `{dir}/`");
                out.push_str(
                    "\n進め方: スキルの 4 章を最初から。まず何を作りたいかを聞き、ペルソナを先に決め、シナリオを 1 行ずつ広く洗い出す。\n",
                );
                if !ws.has_config_file {
                    out.push_str(
                        "`.daihon.toml` がない。ユーザーの了解を得て `daihon init --v2 --project <id>` で雛形を作るか、`daihon` が無ければ仕様 8.2 と 12〜14 章に従って `spec.md` と `scenarios.md` を直接作る。\
                         リポジトリに `Daihon/` のような名前のフォルダがあるときは、仕様 9.2 の注意（大文字と小文字）に従い `script_dir` を別の名前にする。\n",
                    );
                }
            }
            Kind::V1 => {
                out.push_str("- モード: **移行の案内**（v1 の台本しかありません）\n\n");
                out.push_str("進め方: スキルの `reference/migrate.md` の「v1 のままのとき」に従う。`daihon migrate` は自分では実行しない。\n");
            }
            Kind::V2 => {
                let _ = writeln!(out, "- モード: **追加・変更**（台本があります）");
                let _ = writeln!(out, "- 台本ディレクトリ: `{dir}/`");
                out.push_str(
                    "\n進め方: スキルの 3 章の順で始める（先に知らせるべきことを 1 行ずつ見せ、何をしたいかを聞く）。そのあとは 4 章の該当するところから。\
                     既存の行・ペルソナ・見送りを読み、重複や、見送り済みのものの蒸し返しを避ける。\n",
                );
                if ws.todo_count() > 0 || ws.arrow_error_count() > 0 {
                    let _ = writeln!(
                        out,
                        "\n移行の書き直しが残っている（`TODO(sakka)` {} 件、区切りのないチェック {} 件）。始めに、先にこれを片づけるかを聞く（`reference/migrate.md`）。",
                        ws.todo_count(),
                        ws.arrow_error_count()
                    );
                }
            }
        },
        Mode::Migrate => {
            out.push_str("- モード: **移行**\n\n");
            match ws.kind {
                Kind::V2 => {
                    let _ = writeln!(
                        out,
                        "進め方: スキルの `reference/migrate.md` の「進め方」に従う。残り: `TODO(sakka)` {} 件、区切りのないチェック {} 件。",
                        ws.todo_count(),
                        ws.arrow_error_count()
                    );
                }
                _ => out.push_str("進め方: スキルの `reference/migrate.md` の「v1 のままのとき」に従う。`daihon migrate` は自分では実行しない。\n"),
            }
        }
        Mode::Detail => detail_section(ws, req, &mut out)?,
        Mode::Consult => consult_section(ws, req, &mut out)?,
    }
    closing_note(&mut out);
    Ok(out)
}

fn require_v2<'a>(ws: &'a Workspace, what: &str) -> Result<&'a daihon_core::Project> {
    match ws.v2() {
        Some(p) => Ok(p),
        None => bail!("{what}は v2 の台本があるリポジトリで使います（{} に v2 の台本がありません）", ws.root.display()),
    }
}

fn read_rel(ws: &Workspace, rel: &str) -> Option<String> {
    fs::read_to_string(ws.root.join(rel)).ok()
}

fn fenced(out: &mut String, label: &str, body: &str) {
    let _ = writeln!(out, "\n`{label}`:\n\n````markdown\n{}\n````", body.trim_end());
}

fn detail_section(ws: &Workspace, req: &Request, out: &mut String) -> Result<()> {
    let project = require_v2(ws, "詳細のモード")?;
    let script = &project.script;
    out.push_str("- モード: **詳細**（着手が近いシナリオだけ、要件と「操作 → 期待」のチェックを書く）\n\n");
    out.push_str("進め方: スキルの 5 章と 6 章。操作の対象（画面・コマンド）が決まっていない部分は、質問して決めるか先に送る。\n");
    match &req.scenario {
        Some(id) => {
            let Some(e) = script.scenario(id) else { bail!("シナリオ `{id}` は一覧にありません") };
            if e.declined {
                bail!("シナリオ `{id}` は見送りにあります（詳細を書く前に、復活させるかを決めてください）");
            }
            let _ = writeln!(out, "\n対象のシナリオ:\n\n{}", row_line(e));
            for l in row_sublines(e) {
                let _ = writeln!(out, "{l}");
            }
            match e.detail.as_ref().and_then(|d| read_rel(ws, &d.path).map(|t| (d.path.clone(), t))) {
                Some((path, text)) => fenced(out, &path, &text),
                None => {
                    let _ = writeln!(out, "\n詳細はまだありません（`{}` に作る）。", script.rel(&format!("scenarios/{id}.md")));
                }
            }
        }
        None => {
            let report = status_report(script);
            let mut cands: Vec<_> = report
                .scenarios
                .iter()
                .filter(|v| v.status == Status::Undetailed && v.blocked_by.is_empty())
                .collect();
            cands.sort_by_key(|v| v.priority.map(|p| p.to_string()).unwrap_or_else(|| "P9".into()));
            out.push_str("\n対象はユーザーに選んでもらう。候補（詳細がなく、依存を満たしているもの。優先度の高い順）:\n\n");
            if cands.is_empty() {
                out.push_str("- （候補なし。詳細のあるシナリオの見直しか、依存先から片づけるかを聞く）\n");
            }
            for v in cands.iter().take(5) {
                if let Some(e) = script.scenario(&v.id) {
                    let _ = writeln!(out, "{}", row_line(e));
                }
            }
        }
    }
    Ok(())
}

fn consult_section(ws: &Workspace, req: &Request, out: &mut String) -> Result<()> {
    let project = require_v2(ws, "相談のモード")?;
    let script = &project.script;
    out.push_str("- モード: **相談**\n\n");
    out.push_str("進め方: スキルの `reference/consult.md` の「流れ」に従う。決めるのはユーザー。決めた内容は台本に書き、発見から来たときは `triage.md` に 1 行書く。\n");
    let dependents = |id: &str| {
        script
            .active_scenarios()
            .filter(|e| e.after.iter().any(|d| matches!(d, daihon_core::Dependency::Spike(s) if s == id)))
            .map(row_line)
            .collect::<Vec<_>>()
    };
    if let Some(id) = &req.spike {
        let Some(spike) = script.spike(id) else { bail!("先行調査 `{id}` はありません（`{}`）", script.rel("spikes/")) };
        let status = daihon_core::spike_status(script, id);
        let _ = writeln!(out, "\n対象: 先行調査 `spike:{id}`（結果: {}）", status.label());
        if let Some(text) = read_rel(ws, &spike.path) {
            fenced(out, &spike.path, &text);
        }
        match script.state.spikes.get(id) {
            Some(st) => {
                let json = serde_json::to_string_pretty(st)?;
                let _ = writeln!(out, "\n結果（`{}`。読むだけ）:\n\n```json\n{json}\n```", script.rel(&format!("state/spikes/{id}.json")));
            }
            None => out.push_str("\n結果はまだ記録されていません（期限切れなら「続ける・方式を変える・縮める」を相談する）。\n"),
        }
        let deps = dependents(id);
        out.push_str("\nこの先行調査に依存するシナリオ:\n\n");
        if deps.is_empty() {
            out.push_str("- （なし）\n");
        }
        for d in deps {
            let _ = writeln!(out, "{d}");
        }
    }
    if let Some(id) = &req.finding {
        let Some(f) = script.state.findings.iter().find(|f| &f.id == id) else {
            bail!("発見 `{id}` はありません（`{}`）", script.rel("state/findings/"))
        };
        let triaged = script.triage.iter().any(|t| &t.finding == id);
        let _ = writeln!(out, "\n対象: 発見 `{id}`（{}）", if triaged { "仕分け済み。仕分けを見直す相談" } else { "未仕分け" });
        let json = serde_json::to_string_pretty(f)?;
        let _ = writeln!(out, "\n```json\n{json}\n```");
        if let Some(sid) = &f.scenario
            && let Some(e) = script.scenario(sid)
        {
            let _ = writeln!(out, "\n関係するシナリオ:\n\n{}", row_line(e));
            if let Some(d) = &e.detail
                && let Some(text) = read_rel(ws, &d.path)
            {
                fenced(out, &d.path, &text);
            }
        }
        if let Some(sp) = &f.spike
            && let Some(s) = script.spike(sp)
            && let Some(text) = read_rel(ws, &s.path)
        {
            fenced(out, &s.path, &text);
        }
    }
    if req.spike.is_none() && req.finding.is_none() {
        out.push_str("\n対象が指定されていない。「3. 今の台本」の未仕分けの発見、仕分けの要る仮想テストの穴、相談が要る先行調査を 1 行ずつ見せ、どれから扱うかを聞く。\n");
    }
    Ok(())
}
