use crate::error::{LauncherError, Result};
use regex::Regex;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub const NOTES_FILE_NAME: &str = "notes.md";

pub fn notes_file_path(instance_dir: &Path) -> PathBuf {
    instance_dir.join(NOTES_FILE_NAME)
}

pub fn load_notes(instance_dir: &Path) -> String {
    let path = notes_file_path(instance_dir);
    std::fs::read_to_string(path).unwrap_or_default()
}

/// Atomically persists instance notes to `<instance_dir>/notes.md`.
pub fn save_notes(instance_dir: &Path, content: &str) -> Result<()> {
    std::fs::create_dir_all(instance_dir).map_err(|source| LauncherError::Io {
        path: instance_dir.to_path_buf(),
        source,
    })?;
    let target = notes_file_path(instance_dir);
    let tmp = instance_dir.join(".notes.md.tmp");
    std::fs::write(&tmp, content.as_bytes()).map_err(|source| LauncherError::Io {
        path: tmp.clone(),
        source,
    })?;
    std::fs::rename(&tmp, &target).map_err(|source| LauncherError::Io {
        path: target,
        source,
    })?;
    Ok(())
}

/// Safe structured Markdown block for native Slint rendering (no HTML/script execution).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoteMarkdownBlock {
    Heading1(String),
    Heading2(String),
    Heading3(String),
    Paragraph {
        text: String,
        bold: bool,
        italic: bool,
    },
    Bullet(String),
    Ordered {
        marker: String,
        text: String,
    },
    Checklist {
        checked: bool,
        text: String,
    },
    Quote(String),
    CodeBlock(String),
    Link {
        label: String,
        url: String,
    },
    Separator,
}

fn strip_inline_markdown(s: &str) -> String {
    static INLINE_CODE_RE: OnceLock<Regex> = OnceLock::new();
    static BOLD_RE: OnceLock<Regex> = OnceLock::new();
    static ITALIC_RE: OnceLock<Regex> = OnceLock::new();
    static HTML_TAG_RE: OnceLock<Regex> = OnceLock::new();
    static LINK_RE: OnceLock<Regex> = OnceLock::new();

    let html_re = HTML_TAG_RE.get_or_init(|| Regex::new(r"(?s)<[^>]+>").unwrap());
    let link_re =
        LINK_RE.get_or_init(|| Regex::new(r"\[([^\]]+)\]\((https?://[^)\s]+)\)").unwrap());
    let code_re = INLINE_CODE_RE.get_or_init(|| Regex::new(r"`([^`]+)`").unwrap());
    let bold_re = BOLD_RE.get_or_init(|| Regex::new(r"\*\*([^*]+)\*\*|__([^_]+)__").unwrap());
    let italic_re = ITALIC_RE.get_or_init(|| Regex::new(r"\*([^*]+)\*|_([^_]+)_").unwrap());

    let out = html_re.replace_all(s, "");
    let out = link_re.replace_all(&out, "$1 ($2)");
    let out = code_re.replace_all(&out, "$1");
    let out = bold_re.replace_all(&out, "$1$2");
    let out = italic_re.replace_all(&out, "$1$2");
    out.trim().to_string()
}

/// Parses Markdown notes into safe native blocks without executing HTML or scripts.
pub fn parse_notes_markdown(input: &str) -> Vec<NoteMarkdownBlock> {
    static SCRIPT_RE: OnceLock<Regex> = OnceLock::new();
    static ORDERED_RE: OnceLock<Regex> = OnceLock::new();
    static STANDALONE_LINK_RE: OnceLock<Regex> = OnceLock::new();

    let script_re = SCRIPT_RE
        .get_or_init(|| Regex::new(r"(?is)<(script|style)[^>]*>.*?</(script|style)>").unwrap());
    let ordered_re = ORDERED_RE.get_or_init(|| Regex::new(r"^(\d+\.)\s+(.+)$").unwrap());
    let standalone_link_re = STANDALONE_LINK_RE
        .get_or_init(|| Regex::new(r"^\[([^\]]+)\]\((https?://[^)\s]+)\)$").unwrap());

    let sanitized = script_re.replace_all(input, "");
    let mut blocks = Vec::new();
    let mut in_code_block = false;
    let mut code_lines: Vec<String> = Vec::new();

    for raw_line in sanitized.lines() {
        let trimmed = raw_line.trim();

        if trimmed.starts_with("```") {
            if in_code_block {
                blocks.push(NoteMarkdownBlock::CodeBlock(code_lines.join("\n")));
                code_lines.clear();
                in_code_block = false;
            } else {
                in_code_block = true;
            }
            continue;
        }

        if in_code_block {
            code_lines.push(raw_line.to_string());
            continue;
        }

        if trimmed.is_empty() {
            continue;
        }

        if trimmed == "---" || trimmed == "***" || trimmed == "___" {
            blocks.push(NoteMarkdownBlock::Separator);
            continue;
        }

        if let Some(rest) = trimmed.strip_prefix("### ") {
            blocks.push(NoteMarkdownBlock::Heading3(strip_inline_markdown(rest)));
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("## ") {
            blocks.push(NoteMarkdownBlock::Heading2(strip_inline_markdown(rest)));
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("# ") {
            blocks.push(NoteMarkdownBlock::Heading1(strip_inline_markdown(rest)));
            continue;
        }

        if let Some(rest) = trimmed
            .strip_prefix("- [x] ")
            .or_else(|| trimmed.strip_prefix("- [X] "))
            .or_else(|| trimmed.strip_prefix("* [x] "))
            .or_else(|| trimmed.strip_prefix("* [X] "))
        {
            blocks.push(NoteMarkdownBlock::Checklist {
                checked: true,
                text: strip_inline_markdown(rest),
            });
            continue;
        }
        if let Some(rest) = trimmed
            .strip_prefix("- [ ] ")
            .or_else(|| trimmed.strip_prefix("* [ ] "))
        {
            blocks.push(NoteMarkdownBlock::Checklist {
                checked: false,
                text: strip_inline_markdown(rest),
            });
            continue;
        }

        if let Some(rest) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
        {
            blocks.push(NoteMarkdownBlock::Bullet(strip_inline_markdown(rest)));
            continue;
        }

        if let Some(caps) = ordered_re.captures(trimmed) {
            blocks.push(NoteMarkdownBlock::Ordered {
                marker: caps[1].to_string(),
                text: strip_inline_markdown(&caps[2]),
            });
            continue;
        }

        if let Some(rest) = trimmed.strip_prefix("> ") {
            blocks.push(NoteMarkdownBlock::Quote(strip_inline_markdown(rest)));
            continue;
        }
        if trimmed == ">" {
            continue;
        }

        if let Some(caps) = standalone_link_re.captures(trimmed) {
            blocks.push(NoteMarkdownBlock::Link {
                label: strip_inline_markdown(&caps[1]),
                url: caps[2].to_string(),
            });
            continue;
        }

        let is_bold = (trimmed.starts_with("**") && trimmed.ends_with("**") && trimmed.len() > 4)
            || (trimmed.starts_with("__") && trimmed.ends_with("__") && trimmed.len() > 4);
        let is_italic = !is_bold
            && ((trimmed.starts_with('*') && trimmed.ends_with('*') && trimmed.len() > 2)
                || (trimmed.starts_with('_') && trimmed.ends_with('_') && trimmed.len() > 2));

        let clean = strip_inline_markdown(trimmed);
        if !clean.is_empty() {
            blocks.push(NoteMarkdownBlock::Paragraph {
                text: clean,
                bold: is_bold,
                italic: is_italic,
            });
        }
    }

    if in_code_block && !code_lines.is_empty() {
        blocks.push(NoteMarkdownBlock::CodeBlock(code_lines.join("\n")));
    }

    blocks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_markdown_elements_and_strips_scripts() {
        let md = "\
# Main Title
## Subheading
- [x] Done task
- [ ] Open task
- Bullet item
1. First step
> Important quote
```
-XX:+UseG1GC
```
[CrabMC](https://github.com/CrabMCC/CrabMC)
---
<script>alert('xss')</script>
**Bold line**
*Italic line*
";
        let blocks = parse_notes_markdown(md);
        assert!(blocks.contains(&NoteMarkdownBlock::Heading1("Main Title".into())));
        assert!(blocks.contains(&NoteMarkdownBlock::Heading2("Subheading".into())));
        assert!(blocks.contains(&NoteMarkdownBlock::Checklist {
            checked: true,
            text: "Done task".into(),
        }));
        assert!(blocks.contains(&NoteMarkdownBlock::Checklist {
            checked: false,
            text: "Open task".into(),
        }));
        assert!(blocks.contains(&NoteMarkdownBlock::Bullet("Bullet item".into())));
        assert!(blocks.contains(&NoteMarkdownBlock::Ordered {
            marker: "1.".into(),
            text: "First step".into(),
        }));
        assert!(blocks.contains(&NoteMarkdownBlock::Quote("Important quote".into())));
        assert!(blocks.contains(&NoteMarkdownBlock::CodeBlock("-XX:+UseG1GC".into())));
        assert!(blocks.contains(&NoteMarkdownBlock::Link {
            label: "CrabMC".into(),
            url: "https://github.com/CrabMCC/CrabMC".into(),
        }));
        assert!(blocks.contains(&NoteMarkdownBlock::Separator));
        assert!(blocks.contains(&NoteMarkdownBlock::Paragraph {
            text: "Bold line".into(),
            bold: true,
            italic: false,
        }));
        assert!(blocks.contains(&NoteMarkdownBlock::Paragraph {
            text: "Italic line".into(),
            bold: false,
            italic: true,
        }));
        assert!(!blocks.iter().any(|b| format!("{b:?}").contains("alert")));
    }

    #[test]
    fn saves_and_loads_notes_atomically() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(load_notes(tmp.path()), "");
        save_notes(tmp.path(), "# Survival\n- Build base").unwrap();
        assert_eq!(load_notes(tmp.path()), "# Survival\n- Build base");
    }
}
