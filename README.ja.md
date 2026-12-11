# Sakka

[English](README.md) | **日本語**

[![CI](https://github.com/maromocooo/Sakka/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/maromocooo/Sakka/actions/workflows/ci.yml)

Sakka（作家）は、ユーザーと対話しながら [Daihon](https://github.com/maromocooo/Daihon) v2 形式の台本を書き上げるエージェントです。
[Gekidan](https://github.com/maromocooo/Gekidan) エコシステム（Daihon・Sakka・Kantoku・Yakusha）の一部です。

- 何を作るか（`spec.md`）、誰が使うか（`personas/`）、どう使うか（`scenarios.md` の 1 行）を、対話で決めて台本にします。
- 着手が近いシナリオだけ、要件と「操作 → 期待」のチェック（`scenarios/<id>.md`）を書きます。
- 先行調査が不可だったときや、Kantoku・Yakusha から発見が渡されたときは、代替案・範囲を縮める・見送るをユーザーと相談し、決めたことを台本に残します。
- 人が実機で確かめて「仮想で通ったのに実機で落ちた」と記録した穴（仮想テストの穴）は、仮想のチェックを実機に近づけて書き直すか、人の確認として残すかを相談します。
- オーナーが読むのは、ペルソナの定義とシナリオの 1 行と、その差分までです。Sakka は毎回の締めで、今回足した・変えたシナリオを 1 行ずつ見せます。

今は、アプリとして作り込む前の段階です。中身は **対話で台本を書くスキル（プロンプト）** と、**それを呼ぶ CLI `sakka`** の 2 つです。

## 書ける範囲の決まり

| 範囲 | Sakka |
| :--- | :--- |
| 台本の中身: `spec.md`・`personas/`・`scenarios.md`・`scenarios/`・`spikes/`・`triage.md` | 書く（中身を書くのは Sakka だけ） |
| 台本の状態: `state/`（チェックの結果、先行調査の結果、承認、発見） | 読むが、書かない（書くのは Kantoku と、人が使う `daihon check`・`daihon approve`） |
| コード、テスト、設定、台本の外のファイル | 書かない |

- ペルソナの承認はオーナーが `daihon approve persona <id>` で行います。Sakka は案内だけします。
- `sakka write` は、対話のあいだに `state/` が変わっていたら知らせます。
- 台本の形式は自前で解釈しません。読み込み・形式チェック・差分・仕様の本文は、Daihon の共通クレート `daihon-core` を使います。形式の仕様は Daihon の `docs/scenario-format.md`（第 2 部）だけが正本で、スキルには書き写していません。

## スキルだけ入れて使う

いつものコーディングエージェントの中で Sakka を呼ぶ使い方です。

```bash
sakka install --target claude   # .claude/skills/sakka/ に入れる（Claude Code）
sakka install --target codex    # .agents/skills/sakka/ に入れる（Codex）
sakka install --target agy      # .agents/skills/sakka/ に入れる（agy）
```

- 入れるのは `skills/sakka/` のファイルだけです。ほかのファイル（`CLAUDE.md` やほかのスキル）には触りません。何度流しても同じ結果になります（中身が同じファイルは書き直しません）。
- CLI を使わずに、このリポジトリの `skills/sakka/` をそのまま `.claude/skills/sakka/` などに写しても使えます。
- エージェントに「台本を書きたい」「シナリオを足したい」と頼むと、スキルが読み込まれます。スキルは最初に `daihon spec` で形式の仕様を読み、締めで `daihon validate` と `sakka summary --since HEAD`（または `daihon diff --since HEAD`）を実行します。`daihon` コマンドが入っていることが前提です。

## CLI の使い方

Rust / Cargo の 1.89 以上が要ります（`rust-version = "1.89"`、edition 2024）。

```bash
cargo install --path .           # このリポジトリから入れる
```

| コマンド | すること |
| :--- | :--- |
| `sakka write [--root <リポジトリ>] [--agent claude\|codex\|agy] [--no-commit]` | 既定のコマンド（`sakka` だけでもよい）。組み立てたプロンプトを付けてエージェントを対話で起動し、終わったら形式チェックの結果と、今回足した・変えたシナリオを出し、台本の変更を commit する（下の「自動 commit」）。台本が無ければ新規作成、あれば追加・変更の流れになる |
| `sakka prompt [--mode write\|detail\|consult\|migrate] [--scenario <id>] [--spike <id>] [--finding <id>]` | 組み立てたプロンプト（スキル＋このセッションでやること＋今の台本の要約＋仕様の本文）を標準出力に出す。テストとデバッグの入口。ほかのエージェントに貼り付けて使うこともできる |
| `sakka install --target claude\|codex\|agy` | スキルをリポジトリに入れる |
| `sakka summary [--since <git の ref>]` | 今回足した・変えたシナリオを、Daihon の仕様 21 章の形で 1 行ずつ出す。`--since` を省くと、いちばん新しい `sakka:` の commit の 1 つ前と比べる（直前の対話の差分。`sakka:` の commit が無ければ `HEAD`）。過去の時点は daihon-core の `Project::at_git_rev` で読む |
| `sakka consult --spike <id>`／`sakka consult --finding <id>` | 先行調査の結果や発見を文脈に入れて、相談のモードで対話を起動する |
| `sakka validate` | 形式チェックの結果を出す（`daihon validate` が無いときの代わり。エラーがあれば終了コード 1） |
| `sakka add "<要望>" [--yes]` | 1 回の非対話の呼び出しで、一覧に 1 行足す案を出す。重複を検出し、確認のうえ書く（以前の `daihon register`・`daihon togaki` の後継。今の `daihon` からは外れ、代わりにこのコマンドを案内する）。使うペルソナがいない案は見送りの行にする |
| `sakka brief <依頼のファイル> [--json] [--agent …] [--no-commit]` | 依頼のファイルを渡して、対話なしで 1 回だけエージェントに台本を書かせ、形式チェックと今回の差分（起動の前と比べる）を出す。聞きたかったことと commit も返す（下の「ほかのエージェントから 1 回回す」） |
| `sakka answer <答えのファイル> --session <問答の id> [--json] [--agent …] [--no-commit]` | `sakka brief` が返した質問に答えを渡し、前の問答を踏まえて、もう 1 回だけエージェントに台本の続きを書かせる（下の「質問に答える」）。目印 `DAIHON_AGENT` があるときは、`by` が `owner` の答えを断る |
| `sakka sessions [--json]` | そのリポジトリの問答（`sakka brief`・`sakka answer` の記録）を新しい順に、残っている質問と今回の差分の行つきで出す |
| `sakka build-info [--json]` | 実行ファイルを作ったときの commit とソースのハッシュを出し、いまのソースと比べる（下の「ビルドの情報」。`SAKKA_BUILD_SOURCE` で比べる場所を差し替えられる） |

すべてのコマンドは `--root <リポジトリ>`（既定は今のディレクトリ）を受け付けます。台本ディレクトリは `.daihon.toml` の `script_dir`（既定 `daihon/`）です。

### 自動 commit

`sakka write`・`sakka consult`・`sakka add`・`sakka brief`・`sakka answer` は、締めで形式チェックのエラーが 0 件なら、台本の中身の変更だけを commit します（`sakka:` で始まるメッセージに、足した・変えた id が入る）。締めに commit の短い番号が出ます。

- 台本のあるフォルダ（`.daihon.toml` のあるフォルダ）が git の管理下にない、または親のリポジトリで無視されているときは、そのフォルダで `git init` します。親のリポジトリの中の無視されていないフォルダなら、親のリポジトリに commit します。
- 入るのは台本ディレクトリの中身だけです。`state/`（Kantoku と人が書く所）と台本ディレクトリの外のファイルは、変わっていても `git add` 済みでも入りません（一時的な index で commit を作り、ほかの `git add` 済みのものはそのまま残します）。`.daihon.toml` は、その回に Sakka が新しく作ったときだけ入ります。
- 台本のあるフォルダの `.gitignore`（台本の準備で `.daihon/` が足されます）は、対話の前に無かったか、あっても commit していない変更が無かったときだけ、台本の変更と同じ commit に入ります。対話の前から commit していない変更があったときは、利用者の変更まで commit しないように入れません。
- Sakka のスキルのフォルダ（`.claude/skills/sakka/` か `.agents/skills/sakka/`）は commit に入れません。git で追跡も無視もされていないあいだは、締めに 1 行で、チームで同じスキルを使うなら commit し、各自で入れるなら `.gitignore` に足すよう知らせます。
- 形式チェックにエラーがある・台本の中身が変わっていない・エージェントが正常に終わらなかった・`--no-commit` を付けた、のどれかなら commit しません（理由を締めに出します）。
- 名義は git の設定のままです。名前かメールが設定されていなければ、`git init` だけをして commit せず、設定のしかたを出します。push はしません。

プロンプトに入る「今の台本の要約」: 形式チェックの結果、ペルソナと承認の状態、一覧の行（グループ・補助行・導いた状態）、見送り、先行調査の結果（不可・条件つき可は相談が要ると示す）、未仕分けの発見、仕分けの要る仮想テストの穴（`daihon check … --fail --gap <仮想のチェック>` の記録。どの仮想のチェックが通り、実機のどのチェックが何の理由で落ちたか）、残っている `TODO(sakka)`。

### デーモンが修正ループを回しているあいだ

Kantoku のデーモンがリポジトリで修正ループを回しているあいだは、印のファイル `.kantoku/auto-fix-running.json`（`pid`・`scenario`・`started_at`・`ends_by`）が置かれます。このファイルがあり、その `pid` のプロセスが動いているとき、台本を書くコマンド（`sakka write`・`sakka consult`・`sakka add`・`sakka brief`・`sakka answer`）は、エージェントを起動せず、台本も問答の記録も変えずに、回しているシナリオと終わる見込み（`ends_by`）を出して、終了コード 75 で終わります。`--json` を付けた `sakka brief`・`sakka answer` は、`ok` が `false` で `busy`（`scenario`・`ends_by`・`started_at`・`pid`）を持つ 1 つのオブジェクトを出します。

- Sakka は印のファイルを読むだけで、確かめるのに `kantoku` を呼びません。ファイルが無い・読めない・`pid` のプロセスが動いていない（古い印）ときは、今までどおり動きます。
- 読むだけのコマンド（`sakka summary`・`sakka sessions`・`sakka validate`・`sakka prompt`）は、印があっても今までどおり動きます。とりまとめ役が手で打つ `kantoku fix` は印を置かないので、Sakka を止めません。

### Sakka が台本を書いているあいだ

台本を書くコマンド（`sakka write`・`sakka consult`・`sakka add`・`sakka brief`・`sakka answer`）は、書いているあいだ、印のファイル `.kantoku/sakka-writing.json` を置きます。中身は `pid`（その `sakka` のプロセス番号）・`command`（`write`・`consult`・`add`・`brief`・`answer` のどれか）・`started_at`（始めた時刻。RFC 3339）の JSON のオブジェクトです。印はエージェントを起動する前に置き（`.kantoku/` が無ければ作ります）、終わるとき（自動の commit のあと、エージェントが失敗したとき、形式チェックで止まったとき）に終了コードによらず消します。Kantoku のデーモンはこの印を見て、次の修正ループを始めるのを待ちます。

- 印は一時ファイルに書いてから名前を変えて置くので、読む側が書きかけを読むことはありません。
- 印を消すのは、印の `pid` がその `sakka` 自身のプロセス番号のときだけです。ほかの `sakka` が置き直した印は消しません。
- デーモンが修正ループを回していて断るとき（終了コード 75）は、印を置きません。印のファイルは Sakka の自動の commit に入りません。

### 例

```bash
sakka prompt --root ~/Gekidan | less                            # Gekidan 自身の台本で組み立てたプロンプトを見る
sakka prompt --root ~/Gekidan --mode detail                     # 詳細を書く候補（詳細がなく、依存を満たした行）
sakka prompt --root ~/Gekidan/Daihon/examples/v2 --spike notify-permission
sakka summary --root ~/Gekidan --since HEAD~3
sakka write --root path/to/product                              # Claude Code で対話を始める
```

### ほかのエージェントから 1 回回す（`sakka brief`・`sakka answer`・`sakka sessions`）

ほかのエージェント（とりまとめ役など）が Sakka に台本を書かせたいときは、依頼のファイルを渡して `sakka brief` を打ちます。Sakka は対話なしで 1 回だけエージェントを起動し、終わったら形式チェックと今回の差分を出します。`--json` を付けると、標準出力は 1 つの JSON のオブジェクトだけになり、人が読む文は標準エラーに出ます。

依頼のファイルは Markdown で、見出しの文に `やってほしいこと` を含む `## ` 見出しが要ります（「今回やってほしいこと」もこれに当たります）。ほかの見出し（頼んだ人の言葉、確かめた事実、代理の答えなど）は任意で、ファイルの中身はそのままプロンプトに入ります。ファイルが無い・空・その見出しが無いときは、エージェントを起動せずに理由を出し、終了コード 2 で終わります。

```markdown
## 今回やってほしいこと
セッションの名前を後から変えられるようにしたい。一覧に 1 行足してほしい。

## 確かめた事実
いまは名前を作るときにしか付けられない。
```

プロンプトには、Sakka のスキル・今の台本の要約・形式の仕様と、依頼の本文と、聞きたかったことの出し方が入ります。エージェントは聞きたかったことを、最後の答えの中の、情報文字列が `sakka-questions` のコードの囲みに JSON の配列で出します（1 つずつ `question`・`recommend`・`reason`、任意で `choices`）。Sakka はそれを読み、問答の中で重ならない `id`（`q1`・`q2`…）を付けて返します。囲みが無ければ質問は 0 個です。

```sakka-questions
[
  {"question": "名前に使える文字を絞りますか？", "recommend": "絞らない", "reason": "まずは自由に付けられるほうが手間が少ない", "choices": ["絞る", "絞らない"]}
]
```

`--json` の出力の形:

```json
{
  "ok": true,
  "validate": { "errors": 0, "warnings": 2 },
  "changes": ["+ session-rename [P3] @solo-dev: セッションの名前を後から変える"],
  "changed_ids": { "added": ["session-rename"], "changed": [], "declined": [], "removed": [] },
  "questions": [
    { "id": "q1", "question": "名前に使える文字を絞りますか？", "recommend": "絞らない", "reason": "まずは自由に付けられるほうが手間が少ない", "choices": ["絞る", "絞らない"] }
  ],
  "approvals": [],
  "approved_personas_changed": [],
  "commit": { "made": true, "id": "<40 桁の commit の番号>" },
  "session": "20261206-072841-1a2b",
  "session_dir": "<リポジトリ>/.daihon/sakka/sessions/20261206-072841-1a2b",
  "agent": { "exit_code": 0, "success": true },
  "notes": [],
  "read": { "checked": true, "ok": true, "missing": [] }
}
```

- `ok` は形式チェックのエラーが 0 で、指示のファイルの読み落としも無いか（下の `read`）。`changes` は今回足した・変えたシナリオとペルソナの 1 行ずつ（`sakka summary` と同じ形の行）。`changed_ids` は、その行とは別に並べた今回のシナリオの id で、キーはちょうど 4 つ、どれも id の配列（差分の行の順、同じ id は 1 回だけ）です。`added` は一覧に足したシナリオ、`changed` は 1 行の欄（説明・優先度・ペルソナ・`risk`・`after`・`tags`）を変えた・詳細を書いた・チェックを足した／変えた／消した・見送りから戻したシナリオ、`declined` は見送りに移したシナリオ、`removed` は見送りを通さずに一覧から消したシナリオ。`daihon-core` の差分の項目から作り、`changes` の文は読み解きません。ペルソナと先行調査は入りません。何も変えなかった回も、形式チェックのエラーで書けなかった回（`ok` が `false`）も、4 つのキーはそろって出ます（何も変えなければどれも空の配列）。`approvals` は、承認が要るペルソナごとに、人が自分の端末で打つ `daihon approve persona <id>`。`approved_personas_changed` は、起動の前に承認済みだったのに、今回中身が変わったペルソナの id の配列（無ければ空の配列）。締めでも、ふつうの「ペルソナを変えた」とは分けて、`承認済みのペルソナを変えた` の行に出ます。書き換えは止めも戻しもせず、`approvals` にも今までどおり出ます。`notes` は、読めなかった `sakka-questions` の囲みなどの注意。
- `read` は既定の起動での読み落としの確かめ（下の「指示の渡し方」）。`checked` は確かめたか（1 回きりの既定のコマンドだけ。自分で決めたコマンドでは `false`）、`ok` は印がそろったか（確かめなかったときは `true`）、`missing` は印が無かった・違った指示のファイルの名前（フォルダを除いた名前）の並びです。読み落としがあれば、`ok` が `false` で、commit せず（書かれたファイルは作業中のフォルダに残る）、終了コードは 1 で、`読み落とし` とファイルの名前を 1 行で出します。
- 形式チェックのエラーが残ったら、`ok` が `false` で、commit せず、終了コードは 1 です。エラーが 0 なら、質問が残っていても台本の変更を commit し（`--no-commit` で止められる）、終了コードは 0 です。エージェントが正常に終わらなかったときも commit せず、終了コードは 1 です。
- 問答の記録（依頼の本文 `brief.md`、エージェントの答え `agent-output.md`、出した質問・今回の差分の行・commit の `session.json`）は、実行時ディレクトリ（`.daihon.toml` の `state_dir`、既定 `.daihon/`）の下の `sakka/sessions/<問答の id>/` に置きます。実行時ディレクトリには中身が `*` の `.gitignore` を置くので、git には入りません。
- 呼ぶ側の環境に目印 `DAIHON_AGENT` があってもなくても動きます。起動したエージェントには、ほかのコマンドと同じく目印が付きます（親にあればその値、無ければ `sakka-agent`）。

`sakka sessions` は、そのリポジトリの問答を新しい順に、残っている質問と今回の差分の行つきで出します。`--json` では `sessions` の配列（1 つずつ `session`・`at`・`ok`・`questions`・`changes`・`changed_ids`（上と同じ形で、その回の分）・`approvals`・`commit`）を出します。

#### 質問に答える（`sakka answer`）

質問に答えるときは、答えのファイルを書いて `sakka answer <答えのファイル> --session <問答の id>` を打ちます。問答の id は `sakka brief` の出力の `session`（か、`sakka sessions` に出る id）です。Sakka は答えを問答の記録に足し、対話なしで新しく 1 回だけエージェントを起動します。エージェントの CLI の会話を続ける機能（`--resume`・`--continue` など）には頼らず、前の依頼の本文、これまでに出した質問の全部、答え（だれの答えかつき）、答えていない質問、今の台本の要約を、新しいプロンプトに入れます。起動するコマンド・目印・形式チェック・commit・`--json` の出力の形は `sakka brief` と同じです。

答えのファイルは JSON で、`answers` の配列に、1 つずつ `id`（質問の id）・`answer`（`yes`＝はい／`no`＝いいえ／`other`＝別の形）・`text`（文。`other` のときは必須）・`by`（`owner`＝本人／`proxy`＝代理。呼んだエージェントなどが本人に代わって答えたとき）を持ちます。一部の質問にだけ答えてもかまいません。

```json
{
  "answers": [
    { "id": "q1", "answer": "other", "text": "名前は 40 文字までにする", "by": "proxy" },
    { "id": "q2", "answer": "yes", "text": "それで進めてください", "by": "owner" }
  ]
}
```

- プロンプトでは、`proxy` の答えに代理と分かる印（`【代理の答え】`）が付き、`owner` の答えには付きません（`【本人の答え】`）。スキルには、台本のメモに答えを写すとき、本人の答えと代理の答えを書き分ける決まりがあります。
- 呼ぶ側の環境に目印 `DAIHON_AGENT`（空でない値）があるときは、エージェントは本人の答えを渡せません。答えのファイルに `by` が `owner` の答えが 1 つでもあれば、エージェントを起動せず、何も書き換えずに、`DAIHON_AGENT` を含む理由を出して終了コード 2 で終わります。`by` が `proxy` の答えは受け付け、プロンプトの代理の答えの行に目印の値が出て（`【代理の答え（目印 secretary-x）】` のように）、問答の記録（`session.json` の答えの `agent`）にも目印の値が残ります。目印が無いときは今までどおりです。
- `--json` の出力には `answered_by`（`by` は `owner`・`proxy`。両方が混ざっていれば `mixed`。`agent` は代理の答えに添えた目印の値で、目印が無ければ `null`）も出ます。
- 出力の `questions` には、答えていない前の質問（前と同じ `id` と問い）と、今回エージェントが出した新しい質問（前の id と重ならない id）だけが出ます。答えた質問は出ません。質問が残らなければ `questions` は空の配列になるので、問答に残っている質問が無いことが決まった形で分かります。
- そのあとの `sakka sessions` にも、残っている質問だけが出ます。答えは問答の記録（`session.json` の `answers`。依頼の本文や、2 回目からのエージェントの答え `agent-output-<回>.md` と同じフォルダ）に残り、git には入りません。
- 答えのファイルに、その問答に無い id・もう答えた id・形の合わない答え（`answer` が 3 つのどれでもない、`other` に `text` が無い、`by` が 2 つのどれでもない）があるとき、また無い問答の id を渡したときは、エージェントを起動せず、何も書き換えずに、その id か理由を出して終了コード 2 で終わります。

```bash
sakka brief brief.md --json --root path/to/product > out.json
sakka answer answers.json --session 20261206-072841-1a2b --json --root path/to/product > out2.json
sakka sessions --root path/to/product
```

## ビルドの情報

`sakka build-info [--json]` は、実行ファイルを作ったときの commit（git が無ければ分からないと出す）、作ったときのソースの場所（スキルの文（`skills/`）を含むリポジトリ全体）、作ったときのソースのハッシュ、いまのソースのハッシュ、いまのソースと同じか（同じ／違う／比べられない）を出します。`kantoku build-info` と同じ形なので、Kantoku の修正ループが判定の前に、実行ファイルが古くないかを確かめられます。

- `--json` では、キーがちょうど `name`（`sakka`）・`version`（`sakka --version` の版と同じ。`--version` は今までどおり `sakka <版>` の 1 行）・`commit`（40 桁の 16 進数か `null`）・`source`・`source_hash`（`sha256:` と 64 桁の 16 進数）・`source_hash_now`（同じ形か `null`）・`source_check`（`same`・`different`・`unknown`）の 1 つのオブジェクトを出します。終了コードは 0 です。
- ソースのハッシュは、ソースの場所の中のファイルのうち、`.git` と `target/` と git が無視するものを除いた全部（`.rs` 以外も。git の管理下にないときは `.git` と `target/` を除いた全部）の、場所（ソースの場所からの相対）と中身から作ります。ファイルの時刻と権限は入らないので、merge・ブランチの切り替え・stash で時刻だけが変わっても `same` のままです。作り直すたびに、そのときのソースのハッシュが実行ファイルに入ります（`.rs` 以外のファイルだけが変わったときも。たとえば実行ファイルに入れている `skills/` のスキルの文だけが変わったとき）。
- 環境変数 `SAKKA_BUILD_SOURCE` に場所を渡すと、`sakka build-info` はそこをいまのソースとして比べ、`source` にもその場所が出ます。その場所が無いときは `source_check` が `unknown`、`source_hash_now` が `null` で、終了コードは 0 のままです。

## エージェントの差し替え

| 環境変数 | 意味 |
| :--- | :--- |
| `SAKKA_AGENT` | `--agent` を省いたときのエージェント（`claude`・`codex`・`agy`。既定 `claude`） |
| `SAKKA_AGENT_CMD` | 対話で起動するコマンドを丸ごと差し替える（`write`・`consult`。`brief`・`answer` では使わない） |
| `SAKKA_AGENT_ONESHOT_CMD` | 非対話の 1 回の呼び出しのコマンドを差し替える（`add`・`brief`・`answer`。標準出力に答えを出すこと） |

コマンドはシェルと同じ規則で引数に分けてから、引数の中の次の文字列を置き換えます。`{prompt}` も `{prompt_file}` も無いときは、最後の引数に、全文ではなく、指示のファイルを読むように言う短い文（`{kickoff}` と同じ文）を足します。この形のコマンドは、台本が大きくなっても止まりません。

| 置き換える文字列 | 中身 |
| :--- | :--- |
| `{prompt}` | 組み立てたプロンプトの全文。これを使うコマンドは、引数のどれかが 131072 バイト以上になるとき（Linux はその大きさの引数を断る）、どの OS でも起動する前に止め、0 でない終了コードで終わり、`{prompt_file}` か `{kickoff}` を使う書き方を 1 行で案内します |
| `{prompt_file}` | 全文を 1 つにしたファイルのパス（`.daihon/sakka/prompts/` の下。終わったら消す） |
| `{kickoff}` | 分けた指示のファイルの置き場と数を示し、名前の順に 1 つずつ読むこと、最後の行に印が見えなければ続きを読むこと、読んだ決まりが文脈から消えたら読み直すことを言う短い文 |
| `{root}` | 対象のリポジトリ |

起動したプロセスには、環境変数 `SAKKA_PROMPT_FILE`（全文を 1 つにしたファイル。`{prompt_file}` と同じ場所）・`SAKKA_ROOT`・`SAKKA_MODE` と、エージェントの目印 `DAIHON_AGENT`（値は `sakka-agent`。親の環境にもう空でない `DAIHON_AGENT` があれば、その値のまま渡す）と、中から呼ばれた印 `GEKIDAN_INSIDE_RUN`（値は `sakka`。親の環境にもう空でない値があれば、その値のまま渡す）も渡します。作業ディレクトリは対象のリポジトリです。目印があるので、Sakka が起動したエージェントが打った `daihon check`・`daihon approve` は断られ、人の記録になりません。人の確認と承認は、人が自分の端末で打ちます。`GEKIDAN_INSIDE_RUN` があるので、そのエージェントが打った `gekidan ask`・`gekidan new`・`gekidan answer` と `kantoku fix --enqueue`・`--dequeue` も断られ、自分で次の仕事を増やせません。

既定のコマンド:

| エージェント | 対話（`write`・`consult`） | 非対話・読むだけ（`add`） | 書く 1 回きり（`brief`・`answer`） |
| :--- | :--- | :--- | :--- |
| claude | `claude --append-system-prompt {kickoff} {kickoff}` | `claude -p --permission-mode plan --append-system-prompt {kickoff} {kickoff}` | `claude -p --permission-mode acceptEdits --allowedTools "<下の一覧>" --append-system-prompt {kickoff} {kickoff}` |
| codex | `codex {kickoff}` | `codex exec --sandbox read-only {kickoff}` | `codex exec --sandbox workspace-write {kickoff}` |
| agy | `agy {kickoff}`（仮） | `agy --output-format text --sandbox {kickoff}` | `agy --output-format text {kickoff}`（仮） |

codex と agy の既定の起動（短い最初の頼みから指示のファイルを読ませる形）は、本物のエージェントではまだ確かめていない。合わなければ `SAKKA_AGENT_CMD`・`SAKKA_AGENT_ONESHOT_CMD` で差し替えてください。Claude Code には、短い文を、システムの指示（`--append-system-prompt`。長い対話でまとめ直されても残るように）と最初の頼みの両方で渡します。codex と agy には、最初の頼み（最後の引数）としてだけ渡します。

書く 1 回きり（`sakka brief`・`sakka answer`）の既定は、ファイルの編集を許し、許すコマンドは下の「対話なしで回すとき」の一覧と同じです（Claude Code では `Read Edit Write Glob Grep` と、その一覧の `Bash(…)`）。`daihon check`・`daihon approve` は許さず、許しの確認を全部飛ばす形（`bypassPermissions`・`--dangerously-skip-permissions` など）も使いません。`sakka add` の既定（読むだけ）は変えていません。

### 指示の渡し方

指示の全文（スキル・このセッションでやること・今の台本の要約・形式の仕様）は、引数にも環境変数にも載せません。Linux は大きすぎる引数 1 つを断り、指示の全文は台本が空でもその上限を超えるためです。代わりに、回ごとに、実行時ディレクトリ（`.daihon.toml` の `state_dir`、既定 `.daihon/`）の下の `sakka/prompts/`（既定では `.daihon/sakka/prompts`）に、次のファイルを置きます。

- 全文を 1 つにしたファイル（`{prompt_file}`・`SAKKA_PROMPT_FILE`）
- 同じ中身を、1 つが 32768 バイト以下になるように分けたファイル（その回だけのフォルダにまとめる）。スキル・このセッションでやること・今の台本の要約・形式の仕様の区切りで分け、大きいものは、できるだけ見出しの前で、少なくとも行の区切りでさらに分けます。名前の順が読む順です。

分けたファイルの最後の行には、何番めか（`n/N`。N はその回のファイルの数）と、ファイルごと・回ごとに違う値の印があります。印の行を除いて名前の順につなぐと、全文と同じになります。引数には `{kickoff}` の短い文だけを載せるので、台本が大きくなっても引数は大きくならず（1 つが 16384 バイト以下）、ファイルの数が増えるだけです。

エージェントが終わったら（終了コードによらず）、その回に置いたファイルとフォルダを全部消します。対話では、対話が続くあいだは消しません（読み直せるように）。Sakka が途中で止められてファイルが残っても、次の回の Sakka が消します（動いている別の回の Sakka のファイルは消しません）。実行時ディレクトリには中身が `*` の `.gitignore` を置くので、これらのファイルは git にも自動の commit にも入らず、`sakka sessions` にも出ません。

1 回きりの既定のコマンド（`sakka add`・`sakka brief`・`sakka answer`）では、Sakka が道具の側でも読み落としを確かめます。短い文で、答えの最後の行に `SAKKA-READ:` に続けて、読んだファイルの印の値を読んだ順に並べるように頼み、その行が無い・値が足りない・違うときは、`brief`・`answer` は形式チェックのエラーがあるときと同じ扱い（自動の commit をしない、終了コード 1、`--json` の `ok` が `false`）、`add` は案を書かずに終了コード 1 で終わり、どれも `読み落とし` と、印が無かった・違ったファイルの名前を 1 行で出します。自分で決めたコマンドと対話（`write`・`consult`）では、この確かめはしません。

例（テスト用の偽のエージェント）:

```bash
SAKKA_AGENT_CMD="sh ./fake-agent.sh" sakka write --root /tmp/repo
SAKKA_AGENT_CMD="my-agent --instructions-file {prompt_file}" sakka write
```

### 対話なしで回すとき（許しておくコマンド）

Sakka を対話なしで 1 回だけ回すとき（許すコマンドを決めて起動するエージェント）は、次のコマンドをエージェントに許しておきます。許しが無いと、エージェントは来ない承認を待って止まります。スキルとプロンプトがエージェントに打たせるコマンドと、読むだけの git です。

- `daihon status`
- `daihon validate`
- `daihon diff`（例: `daihon diff --since HEAD`）
- `daihon spec`
- `daihon init`（台本を新しく作るときだけ）
- `sakka validate`
- `sakka summary`（例: `sakka summary --since HEAD`）
- `sakka prompt`
- `kantoku spike list`
- `kantoku manual`
- `git status`
- `git diff`
- `git log`

`daihon check` と `daihon approve` は、エージェントに許しません。人の確認とペルソナの承認を記録するコマンドで、人だけが打ちます。同じ理由で、`daihon` のコマンドをまとめて全部許す書き方もしません。

Claude Code での例（台本ディレクトリを読み書きする許しは、必要に応じて足します）:

```bash
SAKKA_AGENT_CMD='claude -p
  --allowedTools Read Edit Write
  "Bash(daihon status:*)" "Bash(daihon validate:*)" "Bash(daihon diff:*)" "Bash(daihon spec:*)" "Bash(daihon init:*)"
  "Bash(sakka validate:*)" "Bash(sakka summary:*)" "Bash(sakka prompt:*)"
  "Bash(kantoku spike list:*)" "Bash(kantoku manual:*)"
  "Bash(git status:*)" "Bash(git diff:*)" "Bash(git log:*)"
  --append-system-prompt {kickoff} {kickoff}' sakka write
```

## 構成

```
skills/sakka/SKILL.md              スキルの本体（ふるまいの決まり、進め方、機械的に決めること、毎回の締め）
skills/sakka/reference/            場面ごとの参照: questions.md（問いかけ）・consult.md（相談と発見の仕分け）・migrate.md（v1 からの移行）
src/context.rs                     daihon-core で台本を読み、今の台本の要約を作る
src/prompt.rs                      プロンプトを組み立てる（モードごとの「このセッションでやること」）
src/agent.rs                       エージェントの起動（差し替え口、指示のファイル、読み落としの確かめ）
src/summary.rs                     今回の差分（スナップショットか git の過去の時点と比べる）と形式チェックの表示
src/autocommit.rs                  締めの自動 commit（台本の中身だけ。必要なら git init）と、いちばん新しい sakka: の commit を探す
src/install.rs                     スキルを入れる
src/add.rs                         sakka add
src/brief.rs                       sakka brief・sakka sessions（依頼のファイルの確かめ、sakka-questions の読み取り、問答の記録）
src/answer.rs                      sakka answer（答えのファイルの確かめ、プロンプトの答えの行）
src/build_info.rs, src/source_hash.rs, build.rs   sakka build-info（ビルドスクリプトが commit とソースのハッシュを実行ファイルに入れる）
tests/arg_size.rs                  大きな台本で、既定のコマンド 9 つの引数 1 つずつの大きさ（どの OS でも同じに回る）
tests/cli.rs                       統合テスト（偽のエージェントのシェルスクリプトを差す。本物のモデルは呼ばない）
tests/fixtures/example-v2/         Daihon の examples/v2 の写し
```

## テスト

```bash
cargo test
cargo clippy --all-targets -- -D warnings
```

対話そのものの質は自動では確かめません。決定的に確かめられること（プロンプトに何が入るか、install の結果、偽のエージェントが台本を書いたあとの形式チェックと差分、`add` の重複の検出と書き込み）をテストしています。

## Daihon の版の固定

`daihon-core` は、`Cargo.toml` で Daihon の 1 つの commit を `rev = "<40 桁の commit>"` で指して固定しています（`branch` も `tag` も書きません）。`Cargo.lock` ごと clone しても、`Cargo.lock` を使わずに `cargo install --git` で入れても、同じ組み合わせになります。Sakka・Kantoku・その Daihon の commit の版の番号はそろえます。Daihon を上げるときは、`Cargo.toml` の `rev` の 1 行を Daihon の `dev` の新しい commit に直し、`cargo update -p daihon-core` で `Cargo.lock` を更新して、2 つを一緒に commit します。

## ライセンス

次のどちらかのライセンスを選んで使えます。

- MIT License（[LICENSE-MIT](LICENSE-MIT)）
- Apache License, Version 2.0（[LICENSE-APACHE](LICENSE-APACHE)）

とくに断りがない限り、このプロジェクトに取り込まれることを意図して送られた貢献（Apache-2.0 のライセンスで定めるもの）は、追加の条件なしに、上の 2 つのライセンスの両方で提供されるものとします。
