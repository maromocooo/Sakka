# Sakka

**English** | [日本語](README.ja.md)

[![CI](https://github.com/maromocooo/Sakka/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/maromocooo/Sakka/actions/workflows/ci.yml)

Sakka (作家, *"playwright"*) is an agent that writes a script in the [Daihon](https://github.com/maromocooo/Daihon) v2 format together with you, in a dialogue.
It is one part of the [Gekidan](https://github.com/maromocooo/Gekidan) ecosystem (Daihon, Sakka, Kantoku and Yakusha).

- In a dialogue, it decides with you what to build (`spec.md`), who uses it (`personas/`) and how they use it (one line in `scenarios.md`), and writes that down as the script.
- Only for scenarios that are about to be worked on, it writes the requirements and the "operation → expectation" checks (`scenarios/<id>.md`).
- When a spike comes back as no-go, or when Kantoku or Yakusha hands over a finding, it talks with you about an alternative approach, narrowing the scope or dropping it, and records what you decided in the script.
- When a person verified on a real device and recorded "passed virtually but failed on the real device" (a virtual-test gap), it talks with you about rewriting the virtual check to be closer to the real device, or keeping it as a human check.
- The owner reads only the persona definitions, the one-line scenarios and their differences. At the end of every session Sakka shows, one line each, the scenarios it added or changed.

For now it is at the stage before being built into an app. It consists of two things: **a skill (prompt) that writes the script in a dialogue**, and **the CLI `sakka` that calls it**.

## What Sakka may write

| Area | Sakka |
| :--- | :--- |
| The script's contents: `spec.md`, `personas/`, `scenarios.md`, `scenarios/`, `spikes/`, `triage.md` | Writes them (only Sakka writes the contents) |
| The script's state: `state/` (check results, spike results, approvals, findings) | Reads, never writes (written by Kantoku, and by people with `daihon check` and `daihon approve`) |
| Code, tests, settings and files outside the script | Never writes |

- The owner approves personas with `daihon approve persona <id>`. Sakka only points the way.
- `sakka write` tells you when `state/` changed during the dialogue.
- Sakka does not parse the format by itself. Loading, validation, diffs and the text of the spec come from Daihon's shared crate `daihon-core`. The only authoritative format spec is Daihon's `docs/scenario-format.md` (part 2); the skill does not copy it.

## Using only the skill

This is how you call Sakka inside the coding agent you already use.

```bash
sakka install --target claude   # install into .claude/skills/sakka/ (Claude Code)
sakka install --target codex    # install into .agents/skills/sakka/ (Codex)
sakka install --target agy      # install into .agents/skills/sakka/ (agy)
```

- It installs only the files of `skills/sakka/`. It never touches other files (`CLAUDE.md` or other skills). Running it again gives the same result (files with the same contents are not rewritten).
- You can also copy `skills/sakka/` of this repository into `.claude/skills/sakka/` or a similar folder without the CLI.
- Ask the agent "I want to write a script" or "I want to add a scenario", and the skill is loaded. The skill first reads the format spec with `daihon spec`, and at the end runs `daihon validate` and `sakka summary --since HEAD` (or `daihon diff --since HEAD`). It expects the `daihon` command to be installed.

## Using the CLI

Requires Rust / Cargo 1.89 or later (`rust-version = "1.89"`, edition 2024).

```bash
cargo install --path .           # install from this repository
```

| Command | What it does |
| :--- | :--- |
| `sakka write [--root <repo>] [--agent claude\|codex\|agy] [--no-commit]` | The default command (`sakka` alone does the same). Starts the agent interactively with the assembled prompt; when it ends, prints the validation result and the scenarios added or changed this time, and commits the script changes (see "Automatic commit" below). Without a script it creates one; with a script it adds to it or changes it |
| `sakka prompt [--mode write\|detail\|consult\|migrate] [--scenario <id>] [--spike <id>] [--finding <id>]` | Prints the assembled prompt (the skill, what to do in this session, a summary of the current script, and the text of the spec) to standard output. The entry point for tests and debugging; you can also paste it into another agent |
| `sakka install --target claude\|codex\|agy` | Installs the skill into a repository |
| `sakka summary [--since <git ref>]` | Prints the scenarios added or changed this time, one line each, in the form of chapter 21 of the Daihon spec. Without `--since` it compares with the commit just before the newest `sakka:` commit (the difference of the last dialogue; `HEAD` if there is no `sakka:` commit). Past states are read with `Project::at_git_rev` of daihon-core |
| `sakka consult --spike <id>` / `sakka consult --finding <id>` | Starts a dialogue in consultation mode with the spike result or the finding in its context |
| `sakka validate` | Prints the validation result (a substitute when `daihon validate` is not available; exit code 1 on errors) |
| `sakka add "<request>" [--yes]` | With one non-interactive call, proposes one line to add to the list. It detects duplicates and writes after you confirm (the successor of the old `daihon register` and `daihon togaki`, which the current `daihon` no longer has and which now point to this command). A proposal without a persona who uses it becomes a declined line |
| `sakka brief <brief file> [--json] [--agent …] [--no-commit]` | Hands a brief file to the agent, starts it once without a dialogue to write the script, and prints the validation result and the difference against the state before the start. It also returns the questions the agent wanted to ask and the commit (see "Running once from another agent" below) |
| `sakka answer <answers file> --session <session id> [--json] [--agent …] [--no-commit]` | Hands answers to the questions returned by `sakka brief` and starts the agent once more to write the rest of the script based on the earlier questions and answers (see "Answering the questions" below). With the agent mark `DAIHON_AGENT` set, answers with `by` set to `owner` are refused |
| `sakka sessions [--json]` | Lists the sessions of the repository (the records of `sakka brief` and `sakka answer`), newest first, with the remaining questions and the lines changed |
| `sakka build-info [--json]` | The commit and source hash the binary was built from, compared with the source now (see "Build information"; `SAKKA_BUILD_SOURCE` points it at another folder) |

Every command accepts `--root <repo>` (the current directory by default). The script directory is `script_dir` in `.daihon.toml` (`daihon/` by default).

### Automatic commit

At the end, `sakka write`, `sakka consult`, `sakka add`, `sakka brief` and `sakka answer` commit only the changes to the script's contents when validation has 0 errors (the message starts with `sakka:` and lists the ids added or changed). The short commit hash is printed at the end.

- When the folder with the script (the folder with `.daihon.toml`) is not under Git, or is ignored by its parent repository, Sakka runs `git init` in that folder. When it is a folder of a parent repository that is not ignored, Sakka commits to the parent repository.
- Only the contents of the script directory are committed. `state/` (written by Kantoku and people) and files outside the script directory are never included, even when they changed or were already added with `git add` (the commit is made with a temporary index, and anything else you added with `git add` stays as it is). `.daihon.toml` is included only when Sakka created it in that session.
- The `.gitignore` in the folder with the script (setting up a script adds `.daihon/` to it) goes into the same commit as the script's changes only when it did not exist before the dialogue, or existed with no uncommitted changes. When it already had uncommitted changes before the dialogue, it is left out so that your own changes are not committed.
- Sakka's skill folder (`.claude/skills/sakka/` or `.agents/skills/sakka/`) is never committed. While Git neither tracks nor ignores it, one line at the end tells you to commit it if your team shares the same skill, or to add it to `.gitignore` if each person installs their own.
- Nothing is committed when validation has errors, the script's contents did not change, the agent did not end normally, or `--no-commit` was given (the reason is printed at the end).
- The author is taken from your Git settings. When the name or the email is not set, Sakka only runs `git init`, does not commit, and prints how to set them. It never pushes.

The "summary of the current script" in the prompt contains: the validation result, the personas and their approval state, the lines of the list (groups, auxiliary lines and derived states), declined scenarios, spike results (no-go and conditional ones are marked as needing a consultation), findings not yet triaged, virtual-test gaps that need triage (records of `daihon check … --fail --gap <virtual check>`: which virtual check passed, and which real-device check failed for what reason), and the remaining `TODO(sakka)` notes.

### While the daemon is running a fix loop

While Kantoku's daemon runs a fix loop in the repository, it leaves the mark `.kantoku/auto-fix-running.json` (`pid`, `scenario`, `started_at`, `ends_by`). When that file exists and the process `pid` is running, the commands that write the script (`sakka write`, `sakka consult`, `sakka add`, `sakka brief` and `sakka answer`) do not start the agent, change neither the script nor the session records, print the scenario being fixed and the expected end time (`ends_by`), and exit with code 75. With `--json`, `sakka brief` and `sakka answer` print one object with `ok: false` and `busy` (`scenario`, `ends_by`, `started_at`, `pid`).

- Sakka only reads the mark; it never runs `kantoku` to find out. When the file is missing, cannot be read, or its `pid` is no longer running (a stale mark), the commands work as usual.
- Read-only commands (`sakka summary`, `sakka sessions`, `sakka validate`, `sakka prompt`) work as usual even while the mark is there. A fix loop you start by hand with `kantoku fix` does not leave the mark, so it does not stop Sakka.

### While Sakka is writing the script

While a command that writes the script (`sakka write`, `sakka consult`, `sakka add`, `sakka brief` or `sakka answer`) is running, it leaves the mark `.kantoku/sakka-writing.json`, a JSON object with `pid` (the process ID of that `sakka`), `command` (`write`, `consult`, `add`, `brief` or `answer`) and `started_at` (RFC 3339). It puts the mark before starting the agent, creating `.kantoku/` if needed, and removes it when it finishes, whatever the exit code (after the automatic commit, when the agent fails, or when it stops on validation errors). Kantoku's daemon reads this mark and waits before starting the next fix loop.

- The mark is written to a temporary file and then renamed, so readers never see a half-written file.
- Sakka removes the mark only when its `pid` is the process ID of that `sakka`; a mark put back by another `sakka` is left alone.
- When Sakka refuses because the daemon is running a fix loop (exit code 75), it does not leave the mark. The mark is never included in Sakka's automatic commit.

### Examples

```bash
sakka prompt --root ~/Gekidan | less                            # see the prompt assembled from Gekidan's own script
sakka prompt --root ~/Gekidan --mode detail                     # candidates to detail (no details yet, dependencies met)
sakka prompt --root ~/Gekidan/Daihon/examples/v2 --spike notify-permission
sakka summary --root ~/Gekidan --since HEAD~3
sakka write --root path/to/product                              # start a dialogue in Claude Code
```

### Running once from another agent (`sakka brief`, `sakka answer`, `sakka sessions`)

When another agent (an orchestrator, for example) wants Sakka to write the script, it writes a brief file and runs `sakka brief`. Sakka starts the agent once without a dialogue, and when it ends, prints the validation result and the difference of this run. With `--json`, standard output holds exactly one JSON object, and the text for people goes to standard error.

The brief file is Markdown. It needs a `## ` heading whose text contains the Japanese phrase for "what I want you to do" (the first heading in the example below; a longer heading that contains it also counts). Other headings (the requester's words, verified facts, answers given on someone's behalf) are optional, and the whole file goes into the prompt as it is. When the file is missing, empty, or has no such heading, Sakka does not start the agent, prints the reason, and exits with code 2.

```markdown
## やってほしいこと
Let people rename a session later. Add one line to the list.

## Verified facts
A name can only be given when the session is created.
```

The prompt holds the skill, a summary of the current script, the spec, the brief, and how to report questions. The agent puts the questions it wanted to ask in a code fence whose info string is `sakka-questions`, as a JSON array (each item has `question`, `recommend` and `reason`, and optionally `choices`). Sakka reads it and gives each question an `id` that is unique within the session (`q1`, `q2`, …). Without the fence there are no questions.

```sakka-questions
[
  {"question": "Limit the characters a name may use?", "recommend": "No", "reason": "Free names are less work for now", "choices": ["Yes", "No"]}
]
```

The shape of the `--json` output:

```json
{
  "ok": true,
  "validate": { "errors": 0, "warnings": 2 },
  "changes": ["+ session-rename [P3] @solo-dev: rename a session later"],
  "changed_ids": { "added": ["session-rename"], "changed": [], "declined": [], "removed": [] },
  "questions": [
    { "id": "q1", "question": "Limit the characters a name may use?", "recommend": "No", "reason": "Free names are less work for now", "choices": ["Yes", "No"] }
  ],
  "approvals": [],
  "approved_personas_changed": [],
  "commit": { "made": true, "id": "<40-digit commit hash>" },
  "session": "20261206-072841-1a2b",
  "session_dir": "<repo>/.daihon/sakka/sessions/20261206-072841-1a2b",
  "agent": { "exit_code": 0, "success": true },
  "notes": [],
  "read": { "checked": true, "ok": true, "missing": [] }
}
```

- `ok` is whether validation has 0 errors and nothing was missed in reading the instruction files (see `read` below). `changes` lists the scenarios and personas added or changed in this run, one line each (the same lines as `sakka summary`). `changed_ids` has the scenario ids of this run apart from those lines, under exactly four keys, each an array of ids in the order of the diff, each id once: `added` (scenarios added to the list), `changed` (a field of the one-line row changed — summary, priority, personas, `risk`, `after` or `tags` — details written, checks added, changed or removed, or brought back from the declined list), `declined` (moved to the declined list) and `removed` (removed from the list without being declined). It is built from the diff entries of `daihon-core`, not by reading the lines of `changes`, and personas and spikes are not in it. When nothing changed, or when validation errors kept the run from being written (`ok` is `false`), the four keys are still there (empty arrays when nothing changed). `approvals` has, for each persona that needs approval, the `daihon approve persona <id>` a person types in their own terminal. `approved_personas_changed` has the ids of personas that were approved before the run and whose contents changed in it (an empty array when there are none). Such a change is also shown on its own line, apart from the usual persona lines; the change is not blocked or undone, and `approvals` still lists the persona. `notes` holds warnings such as a `sakka-questions` fence that could not be read.
- `read` is the reading check of the default commands (see "How the instructions are passed" below): `checked` is whether Sakka checked it (only the default one-shot commands; `false` with your own command), `ok` is whether every mark came back (`true` when not checked), and `missing` lists the names of the instruction files (without the folder) whose mark was missing or wrong. When something was missed, `ok` is `false`, nothing is committed (the files the agent wrote stay in the working tree), the exit code is 1, and one line names the files.
- When validation errors remain, `ok` is `false`, nothing is committed, and the exit code is 1. With 0 errors, the script changes are committed even when questions remain (`--no-commit` stops that), and the exit code is 0. When the agent does not end normally, nothing is committed and the exit code is 1.
- The session record (the brief `brief.md`, the agent's answer `agent-output.md`, and `session.json` with the questions, the changed lines and the commit) is kept under `sakka/sessions/<session id>/` in the runtime directory (`state_dir` in `.daihon.toml`, `.daihon/` by default). The runtime directory gets a `.gitignore` containing `*`, so it never goes into Git.
- It works whether or not the caller's environment has the mark `DAIHON_AGENT`. The started agent gets the mark as with the other commands (the parent's value if any, otherwise `sakka-agent`).

`sakka sessions` lists the sessions of the repository, newest first, with the remaining questions and the changed lines. `--json` prints the same as a `sessions` array (each item has `session`, `at`, `ok`, `questions`, `changes`, `changed_ids` (the same shape as above, for that run), `approvals` and `commit`).

#### Answering the questions (`sakka answer`)

To answer the questions, write an answers file and run `sakka answer <answers file> --session <session id>`. The session id is `session` in the output of `sakka brief` (or an id listed by `sakka sessions`). Sakka adds the answers to the session record and starts the agent once more, without a dialogue. It does not rely on the agent CLI's way of continuing a conversation (`--resume`, `--continue` and the like): the new prompt holds the earlier brief, every question asked so far, the answers (with who gave each one), the questions still unanswered, and a summary of the current script. The command started, the mark, validation, the commit and the shape of the `--json` output are the same as for `sakka brief`.

The answers file is JSON. Each item of the `answers` array has `id` (the question id), `answer` (`yes`, `no` or `other`), `text` (a sentence; required for `other`) and `by` (`owner` when the owner answered in person, `proxy` when someone else, such as the calling agent, answered on their behalf). You may answer only some of the questions.

```json
{
  "answers": [
    { "id": "q1", "answer": "other", "text": "Names may have up to 40 characters", "by": "proxy" },
    { "id": "q2", "answer": "yes", "text": "Go ahead", "by": "owner" }
  ]
}
```

- In the prompt, answers given by `proxy` carry a mark that says so (in Japanese), and answers given by `owner` do not. The skill tells the agent to keep the two apart when it copies answers into the notes of the script.
- When the caller has the agent mark `DAIHON_AGENT` (any non-empty value), an agent cannot pass the owner's own answer: if any answer in the file has `by` set to `owner`, Sakka does not start the agent, changes nothing, prints a reason that names `DAIHON_AGENT`, and exits with code 2. Answers with `by` set to `proxy` are accepted; the value of the mark is shown with the proxy mark on the answer line of the prompt and kept in the session record (`agent` of the answer in `session.json`). Without the mark nothing changes.
- With `--json`, `sakka answer` also prints `answered_by`: `by` (`owner` or `proxy`; `mixed` when the file has both) and `agent` (the value of the mark for proxy answers, or `null` without the mark).
- `questions` in the output holds only the questions still unanswered (with the same `id` and question as before) and the new questions the agent asked this time (with ids that never reuse an earlier one). Answered questions are not listed. When no question remains, `questions` is an empty array, so the caller can tell the session has no open questions.
- `sakka sessions` then shows only the remaining questions. The answers stay in the session record (`answers` in `session.json`, next to the brief and the agent's answers `agent-output-<n>.md`), which never goes into Git.
- When the answers file names an id the session does not have or an id already answered, or has an answer of the wrong shape (`answer` not one of the three, `other` without `text`, `by` not one of the two), or when the session id does not exist, Sakka does not start the agent, changes nothing, prints the id or the reason, and exits with code 2.

```bash
sakka brief brief.md --json --root path/to/product > out.json
sakka answer answers.json --session 20261206-072841-1a2b --json --root path/to/product > out2.json
sakka sessions --root path/to/product
```

## Build information

`sakka build-info [--json]` prints the commit the binary was built from (unknown without git), the source folder it was built from (the whole repository, with the skill texts under `skills/`), the source hash then, the source hash now, and whether the source now is the same, different or cannot be compared (the text output is in Japanese). It has the same shape as `kantoku build-info`, so Kantoku's fix loop can tell a stale binary before its verdict.

- `--json` prints one object with exactly `name` (`sakka`), `version` (the same as `sakka --version`, which stays one line `sakka <version>`), `commit` (40 hex digits or `null`), `source`, `source_hash` (`sha256:` and 64 hex digits), `source_hash_now` (same form or `null`) and `source_check` (`same` / `different` / `unknown`); the exit code is 0.
- The source hash covers the path (relative to the source folder) and the contents of every file in the source folder except `.git`, `target/` and what git ignores (outside git: every file except `.git` and `target/`), `.rs` or not — never file times or permissions — so a merge, a branch switch or a stash that only changes times keeps it `same`. Every rebuild puts the hash of the source it was built from into the binary, also when only non-`.rs` files changed — for example only a skill text under `skills/`, which the binary embeds.
- `SAKKA_BUILD_SOURCE=<folder>` makes `sakka build-info` compare that folder as the source now; `source` shows it. When the folder does not exist, `source_check` is `unknown`, `source_hash_now` is `null` and the exit code stays 0.

## Replacing the agent

| Environment variable | Meaning |
| :--- | :--- |
| `SAKKA_AGENT` | The agent used when `--agent` is omitted (`claude`, `codex` or `agy`; `claude` by default) |
| `SAKKA_AGENT_CMD` | Replaces the whole command started for a dialogue (`write`, `consult`; not used by `brief` or `answer`) |
| `SAKKA_AGENT_ONESHOT_CMD` | Replaces the command of the single non-interactive call (`add`, `brief`, `answer`; it must print its answer to standard output) |

The command is split into arguments with the same rules as a shell, and then these strings inside the arguments are replaced. When neither `{prompt}` nor `{prompt_file}` is present, the short text of `{kickoff}` (which tells the agent to read the instruction files) is added as the last argument, not the full prompt. Such a command never stops, however large the script grows.

| String | Replaced with |
| :--- | :--- |
| `{prompt}` | The full assembled prompt. A command that uses it stops before starting, on every OS, when any argument would be 131072 bytes or more (Linux refuses such an argument): Sakka exits with a non-zero code and prints one line that suggests `{prompt_file}` or `{kickoff}` instead |
| `{prompt_file}` | The path of the file holding the whole prompt in one piece, under `.daihon/sakka/prompts/` (removed at the end) |
| `{kickoff}` | The short text that tells the agent where the split instruction files are and how many there are, to read them one by one in name order, to keep reading when the mark is not on the last line, and to read them again when the rules have dropped out of its context |
| `{root}` | The target repository |

The started process also gets the environment variables `SAKKA_PROMPT_FILE` (the whole prompt in one file, the same path as `{prompt_file}`), `SAKKA_ROOT`, `SAKKA_MODE`, and the agent mark `DAIHON_AGENT` (value `sakka-agent`; if the parent environment already has a non-empty `DAIHON_AGENT`, that value is passed on unchanged), and the inside-run mark `GEKIDAN_INSIDE_RUN` (value `sakka`; a non-empty value in the parent environment is passed on unchanged). Its working directory is the target repository. Because of the mark, `daihon check` and `daihon approve` run by an agent that Sakka started are refused and leave no human record. Human checks and approvals are run by a person in their own terminal. Because of `GEKIDAN_INSIDE_RUN`, `gekidan ask`, `gekidan new`, `gekidan answer` and `kantoku fix --enqueue`/`--dequeue` run by such an agent are refused too, so it cannot add work for itself.

Default commands:

| Agent | Dialogue (`write`, `consult`) | Non-interactive, read-only (`add`) | Write once (`brief`, `answer`) |
| :--- | :--- | :--- | :--- |
| claude | `claude --append-system-prompt {kickoff} {kickoff}` | `claude -p --permission-mode plan --append-system-prompt {kickoff} {kickoff}` | `claude -p --permission-mode acceptEdits --allowedTools "<the list below>" --append-system-prompt {kickoff} {kickoff}` |
| codex | `codex {kickoff}` | `codex exec --sandbox read-only {kickoff}` | `codex exec --sandbox workspace-write {kickoff}` |
| agy | `agy {kickoff}` (provisional) | `agy --output-format text --sandbox {kickoff}` | `agy --output-format text {kickoff}` (provisional) |

The default commands of codex and agy (reading the instruction files from a short first request) are not verified with the real agents yet. If they do not work for you, replace them with `SAKKA_AGENT_CMD` or `SAKKA_AGENT_ONESHOT_CMD`. Claude Code gets the short text twice: through the system prompt (`--append-system-prompt`, so that it survives when a long dialogue is compacted) and as the first request; codex and agy get it only as the first request (the last argument).

The write-once default (`sakka brief`, `sakka answer`) allows editing files, and allows the same commands as the list in "Running without a dialogue" below (in Claude Code: `Read Edit Write Glob Grep` plus the `Bash(…)` entries of that list). It never allows `daihon check` or `daihon approve`, and never uses a form that skips every permission prompt (`bypassPermissions`, `--dangerously-skip-permissions` and the like). The default of `sakka add` (read-only) is unchanged.

### How the instructions are passed

The full instructions (the skill, what to do in this session, a summary of the current script, and the spec) are never put into an argument or an environment variable. Linux refuses a single argument that is too large, and the full instructions exceed that limit even for an empty script. Instead, for each run Sakka writes them as files under `sakka/prompts/` in the runtime directory (`state_dir` in `.daihon.toml`, `.daihon/` by default, so `.daihon/sakka/prompts` by default):

- the whole prompt in one file (`{prompt_file}`, `SAKKA_PROMPT_FILE`), and
- the same text split into files of at most 32768 bytes each, in one folder of their own for that run. They are split at the boundaries of the skill, the session, the summary and the spec, and larger parts are split again before a heading where possible, and always between lines. Reading them in name order gives the reading order.

The last line of every split file is a mark with its position (`n/N`, where N is the number of files in that run) and a value that differs per file and per run. Removing the mark lines and joining the files in name order gives the whole prompt. The arguments carry only the short text of `{kickoff}`, so they stay small (at most 16384 bytes each) however large the script grows; only the number of files grows.

When the agent ends (with any exit code), Sakka removes the files and folders it wrote for that run. In a dialogue they stay while the dialogue lasts, so the agent can read them again. If Sakka is killed and leaves files behind, the next run of Sakka removes them, but never the files of another run of Sakka that is still running. The runtime directory gets a `.gitignore` containing `*`, so these files never go into Git or into the automatic commit, and `sakka sessions` does not list them.

With the default one-shot commands (`sakka add`, `sakka brief`, `sakka answer`), Sakka also checks on its side that nothing was missed: the short text asks the agent to end its answer with a line that starts with `SAKKA-READ:` followed by the mark values of the files it read, in order. When that line is missing, short, or has a wrong value, `brief` and `answer` treat the run like one with validation errors (no automatic commit, exit code 1, `ok: false` in `--json`), and `add` does not write the proposal (exit code 1); each prints one line that names the files whose mark was missing or wrong. Your own commands and the dialogue (`write`, `consult`) are not checked this way.

Examples (a fake agent for tests):

```bash
SAKKA_AGENT_CMD="sh ./fake-agent.sh" sakka write --root /tmp/repo
SAKKA_AGENT_CMD="my-agent --instructions-file {prompt_file}" sakka write
```

### Running without a dialogue (commands to allow)

When you run Sakka once without a dialogue (an agent started with a fixed set of allowed commands), allow the agent the commands below. Without them, the agent asks for permission that nobody is there to give, and stops waiting. These are the commands the skill and the prompt tell the agent to run, plus read-only git:

- `daihon status`
- `daihon validate`
- `daihon diff` (for example `daihon diff --since HEAD`)
- `daihon spec`
- `daihon init` (only when creating a new script)
- `sakka validate`
- `sakka summary` (for example `sakka summary --since HEAD`)
- `sakka prompt`
- `kantoku spike list`
- `kantoku manual`
- `git status`
- `git diff`
- `git log`

Never allow `daihon check` or `daihon approve`. They record human checks and persona approvals, and only a person types them. For the same reason, do not allow every `daihon` command at once.

Example with Claude Code (add file reading and editing for the script directory as you need):

```bash
SAKKA_AGENT_CMD='claude -p
  --allowedTools Read Edit Write
  "Bash(daihon status:*)" "Bash(daihon validate:*)" "Bash(daihon diff:*)" "Bash(daihon spec:*)" "Bash(daihon init:*)"
  "Bash(sakka validate:*)" "Bash(sakka summary:*)" "Bash(sakka prompt:*)"
  "Bash(kantoku spike list:*)" "Bash(kantoku manual:*)"
  "Bash(git status:*)" "Bash(git diff:*)" "Bash(git log:*)"
  --append-system-prompt {kickoff} {kickoff}' sakka write
```

## Layout

```
skills/sakka/SKILL.md              the skill itself (rules of behavior, how to proceed, what is decided mechanically, the end of every session)
skills/sakka/reference/            references per situation: questions.md (questions), consult.md (consultation and triage of findings), migrate.md (moving from v1)
src/context.rs                     reads the script with daihon-core and builds the summary of the current script
src/prompt.rs                      assembles the prompt ("what to do in this session" per mode)
src/agent.rs                       starts the agent (the replacement point, the instruction files, the reading check)
src/summary.rs                     the difference of this session (against a snapshot or a past Git state) and the validation output
src/autocommit.rs                  the automatic commit at the end (script contents only; git init if needed) and finding the newest sakka: commit
src/install.rs                     installs the skill
src/add.rs                         sakka add
src/brief.rs                       sakka brief and sakka sessions (checking the brief file, reading sakka-questions, the session record)
src/answer.rs                      sakka answer (checking the answers file, the answer lines of the prompt)
src/build_info.rs, src/source_hash.rs, build.rs   sakka build-info (the build script puts the commit and source hash into the binary)
tests/arg_size.rs                  the size of each argument of the 9 default commands with a large script (the same on every OS)
tests/cli.rs                       integration tests (with fake agents as shell scripts; no real model is called)
tests/fixtures/example-v2/         a copy of Daihon's examples/v2
```

## Tests

```bash
cargo test
cargo clippy --all-targets -- -D warnings
```

The quality of the dialogue itself is not checked automatically. The tests cover what can be checked deterministically: what goes into the prompt, the result of install, validation and the difference after a fake agent wrote the script, and duplicate detection and writing in `add`.

## Pinned Daihon version

`daihon-core` is pinned to one Daihon commit with `rev = "<40-hex commit>"` in `Cargo.toml` (no `branch` or `tag`), so every way of installing — a clone with `Cargo.lock`, or `cargo install --git` without it — builds the same combination. Sakka, Kantoku and that Daihon commit share one version number. To move to a newer Daihon, change that single `rev` line to the new commit on Daihon's `dev` and run `cargo update -p daihon-core` to update `Cargo.lock`, then commit both.

## License

You may use this project under either of the following licenses, at your option:

- MIT License ([LICENSE-MIT](LICENSE-MIT))
- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))

Unless you explicitly state otherwise, any contribution you intentionally submit for inclusion in this project, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.
