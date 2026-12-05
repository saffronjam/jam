//! Resolve the UTF-16 offsets in a terminal hit, including quoted shell paths.
#[derive(Clone, Debug, PartialEq)]
pub struct Location {
    pub path: String,
    pub line: Option<u64>,
    pub column: Option<u64>,
}

pub fn token_at(line: &str, offset: usize) -> Option<&str> {
    let mut count = 0;
    let index = line.char_indices().find_map(|(i, c)| {
        count += c.len_utf16();
        (count > offset).then_some(i)
    })?;
    let mut chars = line.char_indices().peekable();
    while let Some((start, c)) = chars.next() {
        if c.is_whitespace() || matches!(c, '<' | '>' | '`') {
            continue;
        }
        if matches!(c, '"' | '\'') {
            let mut closed = false;
            for (_, v) in chars.by_ref() {
                if v == c {
                    closed = true;
                    break;
                }
            }
            if !closed {
                return None;
            }
            while chars
                .peek()
                .is_some_and(|(_, v)| *v == ':' || v.is_ascii_digit())
            {
                chars.next();
            }
        } else {
            let mut last = c;
            while let Some(&(_, v)) = chars.peek() {
                if (v.is_whitespace() && !(v == ' ' && last == '\\'))
                    || matches!(v, '"' | '\'' | '<' | '>' | '`')
                {
                    break;
                }
                chars.next();
                last = v;
            }
        }
        let end = chars.peek().map_or(line.len(), |(i, _)| *i);
        if (start..end).contains(&index) {
            return Some(
                line[start..end]
                    .trim_start_matches(['(', '[', '{'])
                    .trim_end_matches([')', ']', '}', ',', ';', ':']),
            );
        }
    }
    None
}

pub fn file(token: &str) -> Option<Location> {
    fn suffix(value: &str) -> Option<(&str, u64)> {
        let (prefix, n) = value.rsplit_once(':')?;
        if n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        Some((prefix, n.parse().ok().filter(|n| *n > 0)?))
    }
    let (mut path, mut line, mut column) = (token, None, None);
    if let Some((prefix, n)) = suffix(path) {
        path = prefix;
        line = Some(n);
        if let Some((prefix, n)) = suffix(path) {
            path = prefix;
            column = line;
            line = Some(n);
        }
    }
    if let Some(quote) = path.chars().next().filter(|c| matches!(c, '"' | '\'')) {
        path = path.strip_prefix(quote)?.strip_suffix(quote)?;
    }
    if path.is_empty() || matches!(path, "." | "..") || path.contains("://") {
        return None;
    }
    Some(Location {
        path: path.replace("\\ ", " "),
        line,
        column,
    })
}

/// Map a Unicode word boundary in the logical line to terminal cells, including wide continuations.
pub fn word_cells(hit: &serde_json::Value) -> Option<(usize, usize)> {
    use unicode_segmentation::UnicodeSegmentation;
    let line = hit["line"].as_str()?;
    let offset = hit["offset"].as_u64()?;
    let offsets = hit["offsets"].as_array()?;
    let base = hit["start"].as_u64()? as usize;
    let mut start = 0;
    for segment in line.split_word_bounds() {
        let end = start + segment.encode_utf16().count() as u64;
        if offset < end {
            let first = offsets
                .iter()
                .position(|v| v.as_u64().is_some_and(|i| i >= start))?;
            let last = offsets
                .iter()
                .rposition(|v| v.as_u64().is_some_and(|i| i < end))?;
            return Some((base + first, base + last));
        }
        start = end;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn word_selection_includes_wide_cells_and_counts_utf16() {
        let mut hit =
            serde_json::json!({"line":"🦀 café","start":80,"offset":0,"offsets":[0,0,2,3,4,5,6]});
        assert_eq!(word_cells(&hit), Some((80, 81)));
        hit["offset"] = 5.into();
        assert_eq!(word_cells(&hit), Some((83, 86)));
    }
    #[test]
    fn matches_utf16_inside_quoted_and_escaped_paths() {
        let row = "🦀 \"some file.md\":12:3 another\\ file";
        let target = file(token_at(row, 9).unwrap()).unwrap();
        assert_eq!(
            target,
            Location {
                path: "some file.md".into(),
                line: Some(12),
                column: Some(3)
            }
        );
        assert_eq!(
            file(token_at(row, 27).unwrap()).unwrap().path,
            "another file"
        );
        assert!(token_at(row, 2).is_none());
    }
}
