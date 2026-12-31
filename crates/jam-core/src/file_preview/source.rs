//! Structure for the same bounded excerpt both desktop clients send to Prism.
//! Offsets are UTF-16 code units, like Prism and NSTextStorage. Neither client
//! needs to reparse the document or insert characters into the selectable text.

#[derive(Default, Debug)]
pub struct Layout {
    /// Each pair is a line start and a bit set of leading whitespace positions.
    /// The client uses its own glyph positions, including for tab stops.
    pub guides: Vec<(usize, u64)>,
    /// Start and length of a parent key or section heading.
    pub headings: Vec<(usize, usize)>,
}

pub fn layout(language: &str, source: &str) -> Layout {
    let sections = matches!(language, "yaml" | "json" | "toml" | "ini");
    let guides = matches!(
        language,
        "yaml"
            | "json"
            | "markup"
            | "python"
            | "ruby"
            | "rust"
            | "swift"
            | "go"
            | "javascript"
            | "typescript"
            | "jsx"
            | "tsx"
            | "java"
            | "c"
            | "cpp"
            | "css"
            | "bash"
            | "sql"
            | "toml"
    );
    let mut result = Layout::default();
    if !guides && !sections {
        return result;
    }

    let mut offset = 0;
    let mut parents = 0u64;
    let mut previous = 0;
    let mut blanks = Vec::new();
    for line in source.split_inclusive('\n') {
        let start = offset;
        offset += line.encode_utf16().count();
        let body = line.trim_end();
        if body.is_empty() {
            if parents != 0 {
                blanks.push(start);
            }
            continue;
        }
        let content = body.trim_start_matches([' ', '\t']);
        let indent = body.len() - content.len();
        if guides {
            // Each increase opens at most one level, even for aligned arguments.
            // Cap the guide rail at 64 characters for pathological indentation.
            let prior = parents;
            if indent > previous && previous < 64 {
                parents |= 1 << previous;
            } else if indent < 64 {
                parents &= (1 << indent) - 1;
            }
            previous = indent;
            let shared = prior & parents;
            if shared != 0 {
                result.guides.extend(blanks.iter().map(|&at| (at, shared)));
            }
            blanks.clear();
            if parents != 0 {
                result.guides.push((start, parents));
            }
        }
        if sections && let Some((skip, name)) = heading(language, content) {
            result
                .headings
                .push((start + indent + skip, name.encode_utf16().count()));
        }
    }
    result
}

fn heading<'a>(language: &str, line: &'a str) -> Option<(usize, &'a str)> {
    match language {
        "json" if line.starts_with('"') => {
            let key = line
                .strip_suffix(['{', '['])?
                .trim_end()
                .strip_suffix(':')?
                .trim_end();
            // The first unescaped closing quote must end this key, not a previous value.
            let mut escaped = false;
            for (i, c) in key.char_indices().skip(1) {
                if c == '"' && !escaped {
                    return (i + 1 == key.len()).then_some((0, key));
                }
                escaped = c == '\\' && !escaped;
            }
            None
        }
        "yaml" if !line.starts_with('#') => {
            let name = line.strip_prefix("- ").unwrap_or(line);
            let skip = line.len() - name.len();
            let key = name
                .split_once(" #")
                .map_or(name, |(k, _)| k)
                .trim_end()
                .strip_suffix(':')?;
            (!key.is_empty() && !key.starts_with('#') && !key.contains(": ")).then_some((skip, key))
        }
        "toml" | "ini" if line.starts_with('[') => {
            let (name, rest) = line.rsplit_once(']')?;
            let rest = rest.trim_start();
            (rest.is_empty() || rest.starts_with(['#', ';'])).then_some((0, &line[..=name.len()]))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_guide_per_parent_including_tabs_and_blank_lines() {
        let source = "a\n    b\n        c\n\n    d\n\ne";
        assert_eq!(
            layout("python", source).guides,
            [(2, 1), (8, 17), (18, 1), (19, 1)]
        );
        assert_eq!(layout("go", "a\n\tb\n\t\tc").guides, [(2, 1), (5, 3)]);
        assert_eq!(layout("swift", "a\n  b\n    c").guides, [(2, 1), (6, 5)]);
        assert_eq!(
            layout("rust", &format!("a\n{}b", " ".repeat(120))).guides,
            [(2, 1)]
        );
        assert!(layout("", source).guides.is_empty());
        assert!(layout("markdown", source).guides.is_empty());
    }

    #[test]
    fn parent_key_ranges_use_utf16_and_skip_values_and_comments() {
        let yaml = "# top:\r\n- 📦: # box\r\n    label: jam\n    name:";
        let result = layout("yaml", yaml);
        assert_eq!(result.headings, [(10, 2), (40, 4)]);
        assert_eq!(result.guides, [(21, 1), (36, 1)]);
        let json = "{\n  \"a:b\":{\n    \"a\\\"b\": [\n";
        assert_eq!(layout("json", json).headings, [(4, 5), (16, 6)]);
        assert!(layout("json", r#""a": 42, "b": {"#).headings.is_empty());
        assert_eq!(
            layout("toml", "[[bin]] # tools\na = [1]").headings,
            [(0, 7)]
        );
        assert_eq!(layout("ini", "[core]\n  key = x").headings, [(0, 6)]);
    }
}
