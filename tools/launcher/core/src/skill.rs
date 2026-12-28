//! `x86sim skill`: the skill file for coding agents (skills/x86sim/SKILL.md), printed or installed where agents look.
//! `.agents/skills` is the folder Codex, Cursor, Gemini CLI, OpenClaw and pi share; Claude Code and Hermes read only
//! their own.
use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

pub const TEXT: &str = include_str!("../../../../skills/x86sim/SKILL.md");

/// Agents that read `.agents/skills`: the folder of one of them under the base calls for it
const SHARED: &[&str] = &[".agents", ".codex", ".cursor", ".gemini", ".openclaw", ".pi"];

/// The skills folders under `base` (a home or a project) of the agents found there; `.agents/skills` when none is
pub fn folders(base: &Path) -> Vec<PathBuf> {
    let mut v: Vec<&str> = [".claude", ".hermes"].into_iter().filter(|d| base.join(d).is_dir()).collect();
    if v.is_empty() || SHARED.iter().any(|d| base.join(d).is_dir()) {
        v.push(".agents");
    }
    v.into_iter().map(|d| base.join(d).join("skills")).collect()
}

/// Writes `<folder>/x86sim/SKILL.md` and says what it did. A link there (to a checkout's skill, a dotfiles repo) is
/// left alone: writing through it would change the file it points to.
pub fn install(folder: &Path) -> Result<String> {
    let dir = folder.join("x86sim");
    let file = dir.join("SKILL.md");
    if let Some(link) = [&dir, &file].into_iter().find(|p| p.is_symlink()) {
        return Ok(format!("{}: a link to {}, left alone", link.display(), std::fs::read_link(link)?.display()));
    }
    let did = match crate::fsx::text(&file) {
        Some(t) if t == TEXT => return Ok(format!("{}: up to date", file.display())),
        Some(_) => "updated",
        None => "installed",
    };
    std::fs::create_dir_all(&dir).with_context(|| dir.display().to_string())?;
    std::fs::write(&file, TEXT).with_context(|| file.display().to_string())?;
    Ok(format!("{}: {did}", file.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installs_where_agents_look_and_not_through_links() {
        let t = crate::dev::testutil::tmp("skill");
        let base = t.join("home");
        std::fs::create_dir_all(&base).unwrap();
        assert_eq!(folders(&base), [base.join(".agents/skills")]);
        std::fs::create_dir_all(base.join(".claude/skills")).unwrap();
        assert_eq!(folders(&base), [base.join(".claude/skills")]);
        std::fs::create_dir_all(base.join(".codex")).unwrap();
        assert_eq!(folders(&base), [base.join(".claude/skills"), base.join(".agents/skills")]);

        let theirs = t.join("checkout");
        std::fs::create_dir_all(&theirs).unwrap();
        std::fs::write(theirs.join("SKILL.md"), "theirs").unwrap();
        std::os::unix::fs::symlink(&theirs, base.join(".claude/skills/x86sim")).unwrap();
        assert!(install(&base.join(".claude/skills")).unwrap().ends_with("left alone"));
        assert_eq!(std::fs::read_to_string(theirs.join("SKILL.md")).unwrap(), "theirs");

        let agents = base.join(".agents/skills");
        assert!(install(&agents).unwrap().ends_with(": installed"));
        assert!(install(&agents).unwrap().ends_with(": up to date"));
        std::fs::write(agents.join("x86sim/SKILL.md"), "an older release's").unwrap();
        assert!(install(&agents).unwrap().ends_with(": updated"));
        assert_eq!(std::fs::read_to_string(agents.join("x86sim/SKILL.md")).unwrap(), TEXT);
    }
}
