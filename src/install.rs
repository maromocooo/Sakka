//! スキルをプロダクトのリポジトリに入れる。
//!
//! 置き場所は Daihon の integrations のやり方に合わせる（Claude Code は `.claude/skills/<名前>/`、
//! Codex と agy は `.agents/skills/<名前>/`）。Sakka のスキルのファイルだけを書き、ほかのファイルには触らない。
//! 中身が同じファイルは書き直さないので、何度流しても同じ結果になる。

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::skill;

/// スキルを入れる先。
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum Target {
    Claude,
    Codex,
    Agy,
}

impl Target {
    /// リポジトリのルートからのスキルのディレクトリ。
    pub fn skill_dir(self) -> &'static str {
        match self {
            Target::Claude => ".claude/skills/sakka",
            Target::Codex | Target::Agy => ".agents/skills/sakka",
        }
    }
}

/// 1 ファイルの結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileStatus {
    Created,
    Updated,
    Unchanged,
}

impl FileStatus {
    pub fn label(self) -> &'static str {
        match self {
            FileStatus::Created => "作成",
            FileStatus::Updated => "更新",
            FileStatus::Unchanged => "変更なし",
        }
    }
}

/// スキルを `root` に入れる。戻り値は（ルートからの相対パス、結果）。
pub fn install(target: Target, root: &Path) -> Result<Vec<(PathBuf, FileStatus)>> {
    let mut out = Vec::new();
    for f in skill::FILES {
        let rel = Path::new(target.skill_dir()).join(f.rel);
        let dest = root.join(&rel);
        let status = match fs::read_to_string(&dest) {
            Ok(existing) if existing == f.contents => FileStatus::Unchanged,
            Ok(_) => FileStatus::Updated,
            Err(_) => FileStatus::Created,
        };
        if status != FileStatus::Unchanged {
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent).with_context(|| format!("ディレクトリを作れません: {}", parent.display()))?;
            }
            fs::write(&dest, f.contents).with_context(|| format!("書き込めません: {}", dest.display()))?;
        }
        out.push((rel, status));
    }
    Ok(out)
}
