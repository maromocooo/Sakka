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
| `sakka build-info [--json]` | The commit and source hash the binary was built from, compared with the source now (see "Build information"; `SAKKA_BUILD_SOURCE` points it at another folder) |

Every command accepts `--root <repo>` (the current directory by default). The script directory is `script_dir` in `.daihon.toml` (`daihon/` by default).

### Automatic commit

At the end, `sakka write`, `sakka consult` and `sakka add` commit only the changes to the script's contents when validation has 0 errors (the message starts with `sakka:` and lists the ids added or changed). The short commit hash is printed at the end.

- When the folder with the script (the folder with `.daihon.toml`) is not under Git, or is ignored by its parent repository, Sakka runs `git init` in that folder. When it is a folder of a parent repository that is not ignored, Sakka commits to the parent repository.
- Only the contents of the script directory are committed. `state/` (written by Kantoku and people) and files outside the script directory are never included, even when they changed or were already added with `git add` (the commit is made with a temporary index, and anything else you added with `git add` stays as it is). `.daihon.toml` is included only when Sakka created it in that session.
- The `.gitignore` in the folder with the script (setting up a script adds `.daihon/` to it) goes into the same commit as the script's changes only when it did not exist before the dialogue, or existed with no uncommitted changes. When it already had uncommitted changes before the dialogue, it is left out so that your own changes are not committed.
- Sakka's skill folder (`.claude/skills/sakka/` or `.agents/skills/sakka/`) is never committed. While Git neither tracks nor ignores it, one line at the end tells you to commit it if your team shares the same skill, or to add it to `.gitignore` if each person installs their own.
- Nothing is committed when validation has errors, the script's contents did not change, the agent did not end normally, or `--no-commit` was given (the reason is printed at the end).
- The author is taken from your Git settings. When the name or the email is not set, Sakka only runs `git init`, does not commit, and prints how to set them. It never pushes.

The "summary of the current script" in the prompt contains: the validation result, the personas and their approval state, the lines of the list (groups, auxiliary lines and derived states), declined scenarios, spike results (no-go and conditional ones are marked as needing a consultation), findings not yet triaged, virtual-test gaps that need triage (records of `daihon check … --fail --gap <virtual check>`: which virtual check passed, and which real-device check failed for what reason), and the remaining `TODO(sakka)` notes.

### Examples

```bash
sakka prompt --root ~/Gekidan | less                            # see the prompt assembled from Gekidan's own script
sakka prompt --root ~/Gekidan --mode detail                     # candidates to detail (no details yet, dependencies met)
sakka prompt --root ~/Gekidan/Daihon/examples/v2 --spike notify-permission
sakka summary --root ~/Gekidan --since HEAD~3
sakka write --root path/to/product                              # start a dialogue in Claude Code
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
| `SAKKA_AGENT_CMD` | Replaces the whole command started for a dialogue (`write`, `consult`) |
| `SAKKA_AGENT_ONESHOT_CMD` | Replaces the command of the single non-interactive call (`add`; it must print its answer to standard output) |

The command is split into arguments with the same rules as a shell, and then these strings inside the arguments are replaced. When neither `{prompt}` nor `{prompt_file}` is present, the full prompt is added as the last argument.

| String | Replaced with |
| :--- | :--- |
| `{prompt}` | The full assembled prompt |
| `{prompt_file}` | The path of a temporary file holding the prompt (removed at the end) |
| `{kickoff}` | The short first request |
| `{root}` | The target repository |

The started process also gets the environment variables `SAKKA_PROMPT_FILE` (the prompt file), `SAKKA_ROOT`, `SAKKA_MODE`, and the agent mark `DAIHON_AGENT` (value `sakka-agent`; if the parent environment already has a non-empty `DAIHON_AGENT`, that value is passed on unchanged). Its working directory is the target repository. Because of the mark, `daihon check` and `daihon approve` run by an agent that Sakka started are refused and leave no human record. Human checks and approvals are run by a person in their own terminal.

Default commands:

| Agent | Dialogue (`write`, `consult`) | Non-interactive (`add`) |
| :--- | :--- | :--- |
| claude | `claude --append-system-prompt {prompt} {kickoff}` | `claude -p --permission-mode plan {prompt}` |
| codex | `codex {prompt}` | `codex exec --sandbox read-only {prompt}` |
| agy | `agy {prompt}` (provisional, not verified) | `agy --output-format text --sandbox {prompt}` |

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
  --append-system-prompt {prompt} {kickoff}' sakka write
```

## Layout

```
skills/sakka/SKILL.md              the skill itself (rules of behavior, how to proceed, what is decided mechanically, the end of every session)
skills/sakka/reference/            references per situation: questions.md (questions), consult.md (consultation and triage of findings), migrate.md (moving from v1)
src/context.rs                     reads the script with daihon-core and builds the summary of the current script
src/prompt.rs                      assembles the prompt ("what to do in this session" per mode)
src/agent.rs                       starts the agent (the replacement point)
src/summary.rs                     the difference of this session (against a snapshot or a past Git state) and the validation output
src/autocommit.rs                  the automatic commit at the end (script contents only; git init if needed) and finding the newest sakka: commit
src/install.rs                     installs the skill
src/add.rs                         sakka add
src/build_info.rs, src/source_hash.rs, build.rs   sakka build-info (the build script puts the commit and source hash into the binary)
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
