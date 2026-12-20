//! Lossless YAML frontmatter reader for `SKILL.md` and Markdown artifacts.

use std::collections::BTreeMap;

/// Parsed subset of YAML frontmatter keys used for catalog indexing and display.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Frontmatter {
    /// Skill or artifact name.
    pub name: Option<String>,
    /// Short description string.
    pub description: Option<String>,
    /// Declared license string, if any.
    pub license: Option<String>,
    /// Optional upstream/source URL or note.
    pub source: Option<String>,
    /// Whether hidden from default discovery (`hide: true`).
    pub hide: bool,
    /// Nested `metadata:` scalar entries (`author`, `version`, `origin`, etc.).
    pub metadata: BTreeMap<String, String>,
    /// Original raw YAML text between `---` delimiters (without the delimiters).
    pub raw_yaml: String,
    /// Markdown body following the closing `---` delimiter.
    pub body: String,
}

/// Parses optional YAML frontmatter from a Markdown file without altering body bytes.
#[must_use]
pub fn parse_frontmatter(content: &str) -> Frontmatter {
    let normalized = content.strip_prefix('\u{feff}').unwrap_or(content);
    let Some(after_open) = normalized
        .strip_prefix("---\n")
        .or_else(|| normalized.strip_prefix("---\r\n"))
    else {
        return Frontmatter {
            body: content.to_owned(),
            ..Default::default()
        };
    };

    let mut close_offset = None;
    let mut body_start = None;
    let mut cursor = 0usize;
    for line in after_open.split_inclusive('\n') {
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed == "---" || trimmed == "..." {
            close_offset = Some(cursor);
            body_start = Some(cursor + line.len());
            break;
        }
        cursor += line.len();
    }

    let (Some(yaml_end), Some(b_start)) = (close_offset, body_start) else {
        return Frontmatter {
            body: content.to_owned(),
            ..Default::default()
        };
    };

    let raw_yaml = after_open[..yaml_end].to_owned();
    let body = after_open[b_start..].to_owned();

    let mut fm = Frontmatter {
        raw_yaml: raw_yaml.clone(),
        body,
        ..Default::default()
    };

    let lines: Vec<&str> = raw_yaml.lines().collect();
    let mut idx = 0usize;
    while idx < lines.len() {
        let line = lines[idx];
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            idx += 1;
            continue;
        }
        if line.starts_with(' ') || line.starts_with('\t') {
            idx += 1;
            continue;
        }
        let Some((key, rest)) = line.split_once(':') else {
            idx += 1;
            continue;
        };
        let key = key.trim();
        let val = rest.trim();

        if key == "metadata" && val.is_empty() {
            idx += 1;
            while idx < lines.len() {
                let sub = lines[idx];
                if sub.trim().is_empty() || sub.trim().starts_with('#') {
                    idx += 1;
                    continue;
                }
                if !sub.starts_with(' ') && !sub.starts_with('\t') {
                    break;
                }
                if let Some((sk, sv)) = sub.trim().split_once(':') {
                    fm.metadata
                        .insert(sk.trim().to_owned(), unquote_yaml(sv.trim()));
                }
                idx += 1;
            }
            continue;
        }

        let parsed_value = if matches!(val, ">" | ">-" | ">+" | "|" | "|-" | "|+") {
            let folded = val.starts_with('>');
            let mut buf = Vec::new();
            idx += 1;
            while idx < lines.len() {
                let sub = lines[idx];
                if sub.trim().is_empty() {
                    buf.push(String::new());
                    idx += 1;
                    continue;
                }
                if !sub.starts_with(' ') && !sub.starts_with('\t') {
                    break;
                }
                buf.push(sub.trim().to_owned());
                idx += 1;
            }
            if folded {
                buf.into_iter()
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join(" ")
            } else {
                buf.join("\n").trim().to_owned()
            }
        } else {
            idx += 1;
            unquote_yaml(val)
        };

        match key {
            "name" if !parsed_value.is_empty() => fm.name = Some(parsed_value),
            "description" if !parsed_value.is_empty() => fm.description = Some(parsed_value),
            "license" if !parsed_value.is_empty() => fm.license = Some(parsed_value),
            "source" if !parsed_value.is_empty() => fm.source = Some(parsed_value),
            "hide" => fm.hide = parsed_value.eq_ignore_ascii_case("true"),
            _ => {}
        }
    }

    fm
}

fn unquote_yaml(s: &str) -> String {
    let s = s.trim();
    if s.len() >= 2 && s.starts_with('"') && s.ends_with('"') {
        s[1..s.len() - 1]
            .replace("\\\"", "\"")
            .replace("\\\\", "\\")
            .replace("\\n", "\n")
    } else if s.len() >= 2 && s.starts_with('\'') && s.ends_with('\'') {
        s[1..s.len() - 1].replace("''", "'")
    } else {
        s.to_owned()
    }
}

/// Replaces or inserts the `description` or `name` field in frontmatter while preserving other keys.
#[must_use]
pub fn upsert_frontmatter_scalar(content: &str, key: &str, value: &str) -> String {
    let quoted = format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""));
    let normalized = content.strip_prefix('\u{feff}').unwrap_or(content);
    let Some(after_open) = normalized
        .strip_prefix("---\n")
        .or_else(|| normalized.strip_prefix("---\r\n"))
    else {
        return format!("---\n{key}: {quoted}\n---\n\n{content}");
    };

    let mut close_offset = None;
    let mut body_start = None;
    let mut cursor = 0usize;
    for line in after_open.split_inclusive('\n') {
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed == "---" || trimmed == "..." {
            close_offset = Some(cursor);
            body_start = Some(cursor + line.len());
            break;
        }
        cursor += line.len();
    }
    let (Some(yaml_end), Some(b_start)) = (close_offset, body_start) else {
        return format!("---\n{key}: {quoted}\n---\n\n{content}");
    };

    let yaml = &after_open[..yaml_end];
    let body = &after_open[b_start..];
    let lines: Vec<&str> = yaml.lines().collect();
    let mut out = Vec::with_capacity(lines.len() + 1);
    let mut replaced = false;
    let mut i = 0usize;
    while i < lines.len() {
        let line = lines[i];
        let is_top = !line.starts_with(' ') && !line.starts_with('\t');
        if is_top
            && let Some((k, rest)) = line.split_once(':')
            && k.trim() == key
        {
            out.push(format!("{key}: {quoted}"));
            replaced = true;
            let val = rest.trim();
            i += 1;
            if matches!(val, ">" | ">-" | ">+" | "|" | "|-" | "|+") {
                while i < lines.len()
                    && (lines[i].starts_with(' ')
                        || lines[i].starts_with('\t')
                        || lines[i].trim().is_empty())
                {
                    i += 1;
                }
            }
            continue;
        }
        out.push(line.to_owned());
        i += 1;
    }
    if !replaced {
        out.push(format!("{key}: {quoted}"));
    }
    format!("---\n{}\n---\n{}", out.join("\n"), body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_folded_description_and_metadata() {
        let doc = r#"---
name: sample-skill
description: >-
  Does something useful
  across multiple lines.
hide: true
license: Apache-2.0
metadata:
  author: Alcure
  version: "1.2.3"
custom_key: preserve-me
---

# Body
Hello world.
"#;
        let fm = parse_frontmatter(doc);
        assert_eq!(fm.name.as_deref(), Some("sample-skill"));
        assert_eq!(
            fm.description.as_deref(),
            Some("Does something useful across multiple lines.")
        );
        assert!(fm.hide);
        assert_eq!(fm.license.as_deref(), Some("Apache-2.0"));
        assert_eq!(
            fm.metadata.get("version").map(String::as_str),
            Some("1.2.3")
        );
        assert!(fm.raw_yaml.contains("custom_key: preserve-me"));
        assert!(fm.body.contains("# Body"));
    }

    #[test]
    fn upsert_preserves_unknown_keys() {
        let doc = "---\nname: demo\nhide: true\n---\n\n# Hi\n";
        let updated = upsert_frontmatter_scalar(doc, "description", "New desc");
        assert!(updated.contains("hide: true"));
        assert!(updated.contains("description: \"New desc\""));
        assert!(updated.contains("# Hi"));
    }
}
