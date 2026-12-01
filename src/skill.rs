//! Sakka のスキル（`skills/sakka/`）の本文。バイナリに埋め込み、`install` と `prompt` で使う。

/// スキルのファイル 1 つ。`rel` はスキルのディレクトリ（`skills/sakka/`）からの相対パス。
#[derive(Debug, Clone, Copy)]
pub struct SkillFile {
    pub rel: &'static str,
    pub contents: &'static str,
}

/// スキルのファイル一式（先頭が `SKILL.md`）。
pub const FILES: &[SkillFile] = &[
    SkillFile { rel: "SKILL.md", contents: include_str!("../skills/sakka/SKILL.md") },
    SkillFile { rel: "reference/questions.md", contents: include_str!("../skills/sakka/reference/questions.md") },
    SkillFile { rel: "reference/consult.md", contents: include_str!("../skills/sakka/reference/consult.md") },
    SkillFile { rel: "reference/migrate.md", contents: include_str!("../skills/sakka/reference/migrate.md") },
];

/// `SKILL.md` の本文。
pub fn skill_md() -> &'static str {
    FILES[0].contents
}

/// 先頭の front matter（`---` から次の `---` まで）を除いた本文。
pub fn strip_front_matter(text: &str) -> &str {
    let Some(rest) = text.strip_prefix("---\n") else { return text };
    match rest.find("\n---\n") {
        Some(end) => rest[end + 5..].trim_start_matches('\n'),
        None => text,
    }
}

/// プロンプトに差し込むスキルの本文（SKILL.md と参照ファイルを順につなげたもの）。
pub fn render_for_prompt() -> String {
    let mut out = String::new();
    for f in FILES {
        out.push_str(&format!("<<<<< skills/sakka/{} >>>>>\n\n", f.rel));
        out.push_str(strip_front_matter(f.contents).trim_end());
        out.push_str("\n\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skill_md_has_front_matter_for_agents() {
        let md = skill_md();
        assert!(md.starts_with("---\nname: sakka\n"));
        assert!(md.contains("description:"));
    }

    #[test]
    fn strip_front_matter_removes_header_only() {
        let body = strip_front_matter(skill_md());
        assert!(body.starts_with("# Sakka"));
        assert_eq!(strip_front_matter("本文だけ\n"), "本文だけ\n");
    }

    #[test]
    fn prompt_body_includes_every_file() {
        let body = render_for_prompt();
        for f in FILES {
            assert!(body.contains(&format!("skills/sakka/{}", f.rel)));
        }
        assert!(!body.contains("name: sakka"));
    }
}
