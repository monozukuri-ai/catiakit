//! Display only the observed CATIA text subset. Unknown controls, broken
//! groups or unsupported destinations leave the entire raw entry available.
fn group<'a>(input: &mut &'a str) -> Option<&'a str> {
    let rest = input.strip_prefix('{')?;
    let mut depth = 1usize;
    let mut escaped = false;
    for (i, b) in rest.bytes().enumerate() {
        if escaped {
            escaped = false;
            continue;
        }
        match b {
            b'\\' => escaped = true,
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    *input = &rest[i + 1..];
                    return Some(&rest[..i]);
                }
            }
            _ => {}
        }
    }
    None
}

fn number<'a>(s: &'a str, control: &str) -> Option<&'a str> {
    let n = s.strip_prefix(control)?;
    let rest = n.trim_start_matches(|ch: char| ch.is_ascii_digit());
    (rest.len() != n.len()).then_some(rest)
}

fn run(mut s: &str, out: &mut String) -> Option<()> {
    s = s
        .strip_prefix("\\ql")
        .or_else(|| s.strip_prefix("\\qr"))
        .or_else(|| s.strip_prefix("\\qc"))?;
    for control in ["\\fs", "\\f", "\\cf"] {
        s = number(s, control)?;
    }
    s = s.strip_prefix("\\b").unwrap_or(s);
    // Only the delimiter space belongs to the control word.
    s = s.strip_prefix("\\expnd0 ")?;
    while !s.is_empty() {
        if let Some(rest) = s.strip_prefix("\\par") {
            if rest.starts_with(|c: char| c.is_ascii_alphanumeric()) {
                return None;
            }
            out.push('\n');
            s = rest.strip_prefix(' ').unwrap_or(rest);
        } else if let Some(rest) = s.strip_prefix('\\') {
            let c = rest.chars().next()?;
            if !matches!(c, '{' | '}' | '\\') {
                return None;
            }
            out.push(c);
            s = &rest[1..];
        } else {
            let end = s.find(['{', '}', '\\']).unwrap_or(s.len());
            if end == 0 || s[..end].chars().any(char::is_control) {
                return None;
            }
            out.push_str(&s[..end]);
            s = &s[end..];
        }
    }
    Some(())
}

pub(super) fn display(mut s: &str) -> Option<String> {
    let mut body = group(&mut s)?;
    if !s.is_empty() {
        return None;
    }
    for prefix in ["\\fonttbl", "\\colortbl"] {
        let table = group(&mut body)?.strip_prefix(prefix)?;
        if table.starts_with(|c: char| c.is_ascii_alphanumeric()) {
            return None;
        }
    }
    if body.is_empty() {
        return None;
    }
    let mut out = String::new();
    while !body.is_empty() {
        let item = group(&mut body)?;
        if let Some(mut field) = item.strip_prefix("\\field") {
            let code = group(&mut field)?;
            if !number(code, "\\*\\dsindex")?.is_empty() {
                return None;
            }
            let mut result = group(&mut field)?.strip_prefix("\\fldrslt ")?;
            if !field.is_empty() || result.is_empty() {
                return None;
            }
            while !result.is_empty() {
                run(group(&mut result)?, &mut out)?;
            }
        } else {
            run(item, &mut out)?;
        }
    }
    Some(out)
}
