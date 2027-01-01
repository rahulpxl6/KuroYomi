//! Series descriptions come as plain text, Markdown or HTML. This renders the common parts and drops the rest.

use crate::{theme, u};
use gpui::{
    AppContext, ElementId, FontStyle, FontWeight, HighlightStyle, InteractiveText, IntoElement, ParentElement, SharedString,
    Styled, StyledText, UnderlineStyle, div, prelude::FluentBuilder, px, rgb,
};
use std::ops::Range;

#[derive(Debug, Default, PartialEq)]
pub struct Block {
    pub text: String,
    pub bullet: bool,
    /// A blank line came before it.
    pub gap: bool,
    /// Heading level (`0` = paragraph, `1..=6` = Markdown H1–H6).
    pub heading: u8,
    pub bold: Vec<Range<usize>>,
    pub italic: Vec<Range<usize>>,
    pub links: Vec<(Range<usize>, String)>,
}

/// True for clickable HTTP(S) URLs (case-insensitive scheme, non-empty host).
fn is_http_url(url: &str) -> bool {
    let low = url.to_ascii_lowercase();
    if let Some(rest) = low.strip_prefix("https://").or_else(|| low.strip_prefix("http://")) {
        !rest.trim().is_empty() && !rest.starts_with('/')
    } else {
        false
    }
}

/// Attempts to decode a single HTML entity starting at `s` (`&...;`).
/// Returns `(decoded_char_or_str, bytes_consumed)` without double-unescaping.
/// Rejects leading `+` signs and C0/DEL control chars (except allowed whitespace when `allow_ws_ctrl` is true).
fn decode_entity_at(s: &str, allow_ws_ctrl: bool) -> Option<(&'static str, Option<char>, usize)> {
    let after = s.strip_prefix('&')?;
    let semi = after.find(';').filter(|&p| p > 0 && p <= 16)?;
    let ent = &after[..semi];
    if ent.chars().any(|c| c.is_whitespace() || c == '&') {
        return None;
    }
    let used = 1 + semi + 1;
    let valid_cp = |cp: u32| -> Option<char> {
        if allow_ws_ctrl {
            if (cp < 0x20 && !matches!(cp, 0x09 | 0x0A | 0x0D)) || cp == 0x7F {
                return None;
            }
        } else if cp == 0 {
            return None;
        }
        char::from_u32(cp)
    };
    if let Some(hex) = ent.strip_prefix("#x").or_else(|| ent.strip_prefix("#X")) {
        if !hex.is_empty() && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            let cp = u32::from_str_radix(hex, 16).ok()?;
            return valid_cp(cp).map(|ch| ("", Some(ch), used));
        }
        return None;
    }
    if let Some(dec) = ent.strip_prefix('#') {
        if !dec.is_empty() && dec.bytes().all(|b| b.is_ascii_digit()) {
            let cp = dec.parse::<u32>().ok()?;
            return valid_cp(cp).map(|ch| ("", Some(ch), used));
        }
        return None;
    }
    let named = match ent {
        "amp" => "&",
        "lt" => "<",
        "gt" => ">",
        "quot" => "\"",
        "apos" => "'",
        "nbsp" => " ",
        "ensp" => "\u{2002}",
        "emsp" => "\u{2003}",
        "thinsp" => "\u{2009}",
        "zwj" => "\u{200D}",
        "zwnj" => "\u{200C}",
        "lrm" => "\u{200E}",
        "rlm" => "\u{200F}",
        "ndash" => "\u{2013}",
        "mdash" => "\u{2014}",
        "hellip" => "\u{2026}",
        "lsquo" => "\u{2018}",
        "rsquo" => "\u{2019}",
        "ldquo" => "\u{201C}",
        "rdquo" => "\u{201D}",
        "copy" => "\u{00A9}",
        "reg" => "\u{00AE}",
        "trade" => "\u{2122}",
        "times" => "\u{00D7}",
        "minus" => "\u{2212}",
        "middot" => "\u{00B7}",
        "bull" => "\u{2022}",
        "deg" => "\u{00B0}",
        "plusmn" => "\u{00B1}",
        "frac12" => "\u{00BD}",
        "frac14" => "\u{00BC}",
        "euro" => "\u{20AC}",
        "yen" => "\u{00A5}",
        "pound" => "\u{00A3}",
        "sect" => "\u{00A7}",
        "para" => "\u{00B6}",
        "laquo" => "\u{00AB}",
        "raquo" => "\u{00BB}",
        "prime" => "\u{2032}",
        "Prime" => "\u{2033}",
        "szlig" => "\u{00DF}",
        "eacute" => "\u{00E9}",
        "Eacute" => "\u{00C9}",
        _ => return None,
    };
    Some((named, None, used))
}

/// Single-pass HTML entity decoder (avoids double-unescaping like `&amp;lt;` -> `<`).
fn decode_entities(src: &str, strip_ctrl: bool) -> String {
    if !src.contains('&') {
        return if strip_ctrl {
            src.chars().filter(|c| !c.is_control()).collect()
        } else {
            src.to_string()
        };
    }
    let mut out = String::with_capacity(src.len());
    let mut i = 0;
    while i < src.len() {
        let rest = &src[i..];
        if let Some((s, ch, used)) = decode_entity_at(rest, !strip_ctrl) {
            if let Some(c) = ch {
                if !strip_ctrl || !c.is_control() {
                    out.push(c);
                }
            } else {
                out.push_str(s);
            }
            i += used;
            continue;
        }
        let c = rest.chars().next().unwrap();
        if !strip_ctrl || !c.is_control() {
            out.push(c);
        }
        i += c.len_utf8();
    }
    out
}

/// Percent-encodes only unmatched parentheses inside a URL so Markdown `[text](url)` never breaks
/// while balanced URLs such as Wikipedia's `Berserk_(manga)` stay verbatim.
fn escape_unbalanced_parens(url: &str) -> String {
    let bytes = url.as_bytes();
    let mut stack = Vec::new();
    let mut keep = vec![true; bytes.len()];
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'(' {
            stack.push(i);
        } else if b == b')' && stack.pop().is_none() {
            keep[i] = false;
        }
    }
    for idx in stack {
        keep[idx] = false;
    }
    let mut out = String::with_capacity(url.len());
    for (i, ch) in url.char_indices() {
        if ch == '(' && !keep[i] {
            out.push_str("%28");
        } else if ch == ')' && !keep[i] {
            out.push_str("%29");
        } else {
            out.push(ch);
        }
    }
    out
}

/// Quote-aware scan for the closing `>` of an HTML tag so `>` inside quoted attribute values
/// (e.g. `<a title="x>y" href="https://z.test">`) never truncates the tag.
fn find_tag_end(after: &str) -> Option<usize> {
    let bytes = after.as_bytes();
    let mut i = 0;
    let mut quote: Option<u8> = None;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == q {
                quote = None;
            }
        } else if b == b'"' || b == b'\'' {
            quote = Some(b);
        } else if b == b'>' {
            return Some(i);
        }
        i += 1;
    }
    None
}

/// Checks whether a tag ends with `/` outside quotes and not as part of an unquoted attr value.
fn is_self_closing_tag(tag: &str) -> bool {
    let trimmed = tag.trim_end();
    if !trimmed.ends_with('/') {
        return false;
    }
    let bytes = trimmed.as_bytes();
    let mut i = 0;
    let mut quote: Option<u8> = None;
    let mut last_was_unquoted_value = false;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        if b == b'"' || b == b'\'' {
            quote = Some(b);
            last_was_unquoted_value = false;
            i += 1;
            continue;
        }
        if b == b'=' {
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            last_was_unquoted_value = i < bytes.len() && !matches!(bytes[i], b'"' | b'\'');
            continue;
        }
        if b.is_ascii_whitespace() {
            last_was_unquoted_value = false;
        }
        i += 1;
    }
    !last_was_unquoted_value
}

/// Extracts an exact HTML attribute value (case-insensitive name match, never matching `data-href=`),
/// supporting spaces around `=` and quoted or unquoted values. Leaves HTML entities intact so
/// `inline_span` decodes them once without double-unescaping or breaking Markdown delimiters.
fn extract_attr(tag: &str, attr_name: &str) -> Option<String> {
    let bytes = tag.as_bytes();
    let mut i = 0;
    // Skip tag name.
    while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'/' {
        i += 1;
    }
    while i < bytes.len() {
        while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b'/') {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let name_start = i;
        while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'=' && bytes[i] != b'/' {
            i += 1;
        }
        let name = &tag[name_start..i];
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let mut value = None;
        if i < bytes.len() && bytes[i] == b'=' {
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < bytes.len() && matches!(bytes[i], b'"' | b'\'') {
                let q = bytes[i];
                i += 1;
                let v_start = i;
                while i < bytes.len() && bytes[i] != q {
                    i += 1;
                }
                value = Some(&tag[v_start..i]);
                if i < bytes.len() {
                    i += 1;
                }
            } else {
                let v_start = i;
                while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
                    i += 1;
                }
                value = Some(&tag[v_start..i]);
            }
        }
        if name.eq_ignore_ascii_case(attr_name) {
            let cleaned: String = value?.chars().filter(|c| !c.is_control()).collect();
            let v = cleaned.trim();
            return (!v.is_empty()).then(|| escape_unbalanced_parens(v));
        }
    }
    None
}

/// Finds the end offset (right after `>`) of a matching closing tag such as `</script>` or `</style>`.
fn find_raw_tag_close(s: &str, name: &str) -> Option<usize> {
    let low = s.to_ascii_lowercase();
    let needle = format!("</{name}");
    let mut from = 0;
    while let Some(rel) = low[from..].find(&needle) {
        let start = from + rel;
        let after = start + needle.len();
        let rest = &s[after..];
        let trimmed = rest.trim_start();
        if let Some(gt) = trimmed.find('>')
            && trimmed[..gt].bytes().all(|b| b.is_ascii_whitespace())
        {
            return Some(after + (rest.len() - trimmed.len()) + gt + 1);
        }
        from = after;
    }
    None
}

/// Closes any currently open `<a>` span cleanly (removing empty `[` stubs if there was no text).
fn close_link(out: &mut String, entry: Option<(String, usize)>) {
    if let Some((url, open_pos)) = entry {
        let inner = &out[open_pos + 1..];
        let trimmed = inner.trim_matches(|c: char| c.is_whitespace() || c == '*');
        if out.len() <= open_pos + 1 || trimmed.is_empty() {
            out.truncate(open_pos);
        } else {
            out.push_str("](");
            out.push_str(&url);
            out.push(')');
        }
    }
}

/// Emits a line break while closing and reopening active `<a>`, `<i>`, and `<b>` spans so
/// multi-line formatted anchors and paragraphs stay valid across `md.lines()`.
fn push_break(
    out: &mut String,
    prefix: &str,
    href: &mut Option<(String, usize)>,
    bold_active: bool,
    italic_active: &mut bool,
) {
    let saved_url = href.take().map(|entry| {
        let url = entry.0.clone();
        close_link(out, Some(entry));
        url
    });
    if *italic_active {
        out.push('*');
        *italic_active = false;
    }
    if bold_active {
        out.push_str("**");
    }
    out.push('\n');
    out.push_str(prefix);
    if bold_active {
        out.push_str("**");
    }
    if let Some(url) = saved_url {
        let pos = out.len();
        out.push('[');
        *href = Some((url, pos));
    }
}

/// Escapes `]` inside HTML anchor text so literal `foo](bar)` never splits an emitted Markdown link.
fn push_html_text(
    out: &mut String,
    chunk: &str,
    in_link: bool,
    italic_pending: &mut bool,
    italic_active: &mut bool,
) {
    if chunk.is_empty() {
        return;
    }
    let mut rest = chunk;
    if *italic_pending {
        let lead_end = rest.find(|c: char| !c.is_whitespace()).unwrap_or(rest.len());
        if lead_end > 0 {
            out.push_str(&rest[..lead_end]);
            rest = &rest[lead_end..];
        }
        if !rest.is_empty() {
            if out.ends_with('*') && !out.ends_with("**") {
                out.pop();
            } else {
                out.push('*');
            }
            *italic_pending = false;
            *italic_active = true;
        } else {
            return;
        }
    }
    if in_link && rest.contains(']') {
        out.push_str(&rest.replace(']', "&#93;"));
    } else {
        out.push_str(rest);
    }
}

/// Turns HTML into the bit of Markdown `parse` reads, leaving entities intact so `inline_span`
/// decodes them once without double-unescaping or Markdown syntax injection.
fn html_to_markdown(src: &str) -> String {
    let mut out = String::new();
    let mut href: Option<(String, usize)> = None;
    let mut bold_depth = 0usize;
    let mut italic_depth = 0usize;
    let mut italic_active = false;
    let mut italic_pending = false;
    let mut rest = src;
    while let Some(start) = rest.find('<') {
        push_html_text(&mut out, &rest[..start], href.is_some(), &mut italic_pending, &mut italic_active);
        let after = &rest[start + 1..];
        // Skip HTML comments (`<!-- ... -->`) including HTML5 abrupt-closing `<!-->` / `<!--->`.
        if let Some(comment) = after.strip_prefix("!--") {
            if let Some(tail) = comment.strip_prefix('>') {
                rest = tail;
                continue;
            }
            if let Some(tail) = comment.strip_prefix("->") {
                rest = tail;
                continue;
            }
            let end_a = comment.find("-->").map(|i| (i, 3));
            let end_b = comment.find("--!>").map(|i| (i, 4));
            let end = match (end_a, end_b) {
                (Some(a), Some(b)) => Some(if a.0 <= b.0 { a } else { b }),
                (a, b) => a.or(b),
            };
            if let Some((i, len)) = end {
                rest = &comment[i + len..];
                continue;
            }
            rest = "";
            break;
        }
        let is_tag = after.starts_with(|c: char| c.is_ascii_alphabetic() || c == '/' || c == '!');
        let Some(end) = find_tag_end(after).filter(|_| is_tag) else {
            push_html_text(&mut out, "<", href.is_some(), &mut italic_pending, &mut italic_active);
            rest = after;
            continue;
        };
        let tag = &after[..end];
        let trimmed = tag.trim_start();
        let closing = trimmed.starts_with('/');
        let self_closing = !closing && is_self_closing_tag(trimmed);
        let name = trimmed
            .trim_start_matches('/')
            .split(|c: char| c.is_whitespace() || c == '/')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        let next_rest = &after[end + 1..];
        match (name.as_str(), closing) {
            ("script" | "style", false) if !self_closing => {
                rest = match find_raw_tag_close(next_rest, &name) {
                    Some(skip) => &next_rest[skip..],
                    None => "",
                };
                continue;
            }
            ("br", false)
            | ("p" | "div" | "ul" | "ol" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "blockquote" | "hr" | "tr" | "section" | "article", _)
            | ("li", true) => {
                let reopen_italic = italic_depth > 0;
                push_break(&mut out, "", &mut href, bold_depth > 0, &mut italic_active);
                italic_pending = reopen_italic;
            }
            ("li", false) => {
                let reopen_italic = italic_depth > 0;
                push_break(&mut out, "- ", &mut href, bold_depth > 0, &mut italic_active);
                italic_pending = reopen_italic;
            }
            ("b" | "strong", false) => {
                if !self_closing {
                    bold_depth += 1;
                    if bold_depth == 1 {
                        out.push_str("**");
                    }
                }
            }
            ("b" | "strong", true) => {
                if bold_depth > 0 {
                    bold_depth -= 1;
                    if bold_depth == 0 {
                        out.push_str("**");
                    }
                }
            }
            ("i" | "em", false) => {
                if !self_closing {
                    italic_depth += 1;
                    if italic_depth == 1 {
                        italic_pending = true;
                    }
                }
            }
            ("i" | "em", true) => {
                if italic_depth > 0 {
                    italic_depth -= 1;
                    if italic_depth == 0 {
                        if italic_active {
                            out.push('*');
                            italic_active = false;
                        }
                        italic_pending = false;
                    }
                }
            }
            ("a", false) if !self_closing => {
                // HTML5 closes any currently open anchor when a new `<a>` starts (no nested anchors).
                if let Some(prev) = href.take() {
                    close_link(&mut out, Some(prev));
                }
                if let Some(url) = extract_attr(trimmed, "href") {
                    let pos = out.len();
                    out.push('[');
                    href = Some((url, pos));
                }
            }
            ("a", true) => {
                if let Some(entry) = href.take() {
                    close_link(&mut out, Some(entry));
                }
            }
            _ => {}
        }
        rest = next_rest;
    }
    push_html_text(&mut out, rest, href.is_some(), &mut italic_pending, &mut italic_active);
    if let Some(entry) = href.take() {
        close_link(&mut out, Some(entry));
    }
    if italic_active {
        out.push('*');
    }
    if bold_depth > 0 {
        out.push_str("**");
    }
    out
}

fn looks_like_html(s: &str) -> bool {
    if s.contains("<!--") {
        return true;
    }
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'<' {
            let mut j = i + 1;
            let closing = bytes.get(j) == Some(&b'/');
            if closing {
                j += 1;
                if bytes.get(j).is_some_and(u8::is_ascii_alphabetic) {
                    return true;
                }
                i += 1;
                continue;
            }
            let name_start = j;
            while j < bytes.len() && bytes[j].is_ascii_alphanumeric() {
                j += 1;
            }
            if j > name_start {
                let name = s[name_start..j].to_ascii_lowercase();
                let next_ok = bytes
                    .get(j)
                    .is_some_and(|b| b.is_ascii_whitespace() || *b == b'/' || *b == b'>');
                if next_ok
                    && matches!(
                        name.as_str(),
                        "br" | "p"
                            | "div"
                            | "li"
                            | "ul"
                            | "ol"
                            | "h1"
                            | "h2"
                            | "h3"
                            | "h4"
                            | "h5"
                            | "h6"
                            | "hr"
                            | "tr"
                            | "b"
                            | "i"
                            | "a"
                            | "strong"
                            | "em"
                            | "script"
                            | "style"
                            | "blockquote"
                            | "section"
                            | "article"
                    )
                {
                    return true;
                }
            }
        }
        i += 1;
    }
    false
}

/// Parses inline bold, italic, backslash escapes, and (optionally) links while decoding HTML
/// entities directly into emitted literal text/URLs (never feeding decoded chars back into Markdown).
fn inline_span(line: &str, b: &mut Block, allow_links: bool) {
    let (mut bold, mut italic): (Option<usize>, Option<usize>) = (None, None);
    let mut i = 0;
    while i < line.len() {
        let rest = &line[i..];
        if rest.starts_with('\\') && rest.len() > 1 {
            let c = rest[1..].chars().next().unwrap();
            b.text.push(c);
            i += 1 + c.len_utf8();
        } else if rest.starts_with("**") || rest.starts_with("__") {
            match bold.take() {
                Some(s) if s < b.text.len() => b.bold.push(s..b.text.len()),
                Some(_) => {}
                None => bold = Some(b.text.len()),
            }
            i += 2;
        } else if rest.starts_with('*') && (italic.is_some() || !rest[1..].starts_with(' ')) {
            match italic.take() {
                Some(s) if s < b.text.len() => b.italic.push(s..b.text.len()),
                Some(_) => {}
                None => italic = Some(b.text.len()),
            }
            i += 1;
        } else if allow_links && let Some((text, raw_url, used)) = link(rest) {
            let s = b.text.len();
            inline_span(text, b, false);
            let url = escape_unbalanced_parens(&decode_entities(raw_url, true));
            if b.text.len() > s && !url.trim().is_empty() {
                b.links.push((s..b.text.len(), url));
            }
            i += used;
        } else if allow_links && (rest.starts_with("http://") || rest.starts_with("https://")) {
            let scheme_len = if rest.starts_with("https://") { 8 } else { 7 };
            let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            let mut url = rest[..end].trim_end_matches(['*', '_', '>', ']']);
            loop {
                let prev = url;
                url = url.trim_end_matches(['.', ',', ';', ':', '!', '?', '\'', '"']);
                while url.ends_with(')') && url.matches(')').count() > url.matches('(').count() {
                    url = &url[..url.len() - 1];
                }
                if url == prev {
                    break;
                }
            }
            if url.len() > scheme_len {
                let decoded = decode_entities(url, true);
                let s = b.text.len();
                b.text.push_str(&decoded);
                b.links.push((s..b.text.len(), decoded));
                i += url.len();
            } else {
                b.text.push_str(&rest[..scheme_len]);
                i += scheme_len;
            }
        } else if let Some((named, ch, used)) = decode_entity_at(rest, true) {
            if let Some(c) = ch {
                b.text.push(c);
            } else {
                b.text.push_str(named);
            }
            i += used;
        } else {
            let c = rest.chars().next().unwrap();
            b.text.push(c);
            i += c.len_utf8();
        }
    }
    // An unclosed marker formats to the end of the line.
    if let Some(s) = bold.filter(|s| *s < b.text.len()) {
        b.bold.push(s..b.text.len());
    }
    if let Some(s) = italic.filter(|s| *s < b.text.len()) {
        b.italic.push(s..b.text.len());
    }
}

/// Bold, italic, links and bare URLs within one line.
fn inline(line: &str, b: &mut Block) {
    inline_span(line, b, true);
}

/// Returns (text, url, bytes used), matching balanced `[...]` link text and balanced `(...)` URLs.
fn link(s: &str) -> Option<(&str, &str, usize)> {
    let tail0 = s.strip_prefix('[')?;
    let mut bdepth = 0usize;
    let mut close = None;
    let bytes = tail0.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 1,
            b'[' => bdepth += 1,
            b']' if bdepth > 0 => bdepth -= 1,
            b']' if bytes.get(i + 1) == Some(&b'(') => {
                close = Some(1 + i);
                break;
            }
            b']' => return None,
            _ => {}
        }
        i += 1;
    }
    let close = close?;
    let url_start = close + 2;
    let tail = &s[url_start..];
    let mut depth = 0usize;
    let mut url_end = None;
    for (j, c) in tail.char_indices() {
        match c {
            '(' => depth += 1,
            ')' if depth > 0 => depth -= 1,
            ')' => {
                url_end = Some(url_start + j);
                break;
            }
            _ => {}
        }
    }
    let end = url_end?;
    let url = s[url_start..end].trim();
    if url.is_empty() {
        return None;
    }
    Some((&s[1..close], url, end + 1))
}

/// Parses an ATX heading prefix (`# ` .. `###### `), returning `(level, text)` and leaving `#hashtag` and `#1` untouched.
fn strip_heading_prefix(line: &str) -> Option<(u8, &str)> {
    let hashes = line.bytes().take_while(|&b| b == b'#').count();
    if (1..=6).contains(&hashes) {
        let rest = &line[hashes..];
        if rest.is_empty() || rest.starts_with(char::is_whitespace) {
            return Some((hashes as u8, rest.trim_start()));
        }
    }
    None
}

pub fn parse(src: &str) -> Vec<Block> {
    let md = if looks_like_html(src) {
        html_to_markdown(src)
    } else {
        src.replace("\r\n", "\n")
    };
    let mut blocks = vec![];
    let mut gap = false;
    for line in md.lines().map(str::trim) {
        if line.is_empty() {
            gap = !blocks.is_empty();
            continue;
        }
        let mut heading = 0u8;
        let (bullet, body) = match line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")).or_else(|| line.strip_prefix("• ")) {
            Some(b) => (true, b),
            None => match strip_heading_prefix(line) {
                Some((lvl, h)) => {
                    heading = lvl;
                    (false, h)
                }
                None => (false, line),
            },
        };
        let mut b = Block { bullet, gap, heading, ..Default::default() };
        inline(body, &mut b);
        if heading > 0 && !b.text.is_empty() {
            b.bold.push(0..b.text.len());
        }
        if !b.text.trim().is_empty() {
            blocks.push(b);
            gap = false;
        }
    }
    // Drop dangling source labels like an empty trailing "Alternative Names:" (`D5 #12 Var A`)
    // without removing real section headings followed by content after a blank line.
    let len = blocks.len();
    let keep: Vec<bool> = (0..len)
        .map(|i| {
            let t = blocks[i].text.trim();
            let is_short_label = |s: &str| {
                let s = s.trim();
                s.ends_with(':') && s.chars().count() <= 32
            };
            let orphan_label = is_short_label(t)
                && (i + 1 == len || is_short_label(&blocks[i + 1].text));
            !orphan_label
        })
        .collect();
    let mut ki = 0;
    blocks.retain(|_| {
        let k = keep[ki];
        ki += 1;
        k
    });
    blocks
}

/// GPUI wants highlight ranges in order and not overlapping, so split at every edge.
fn highlights(b: &Block) -> Vec<(Range<usize>, HighlightStyle)> {
    let mut edges: Vec<usize> = b
        .bold
        .iter()
        .chain(b.italic.iter())
        .chain(b.links.iter().filter(|l| is_http_url(&l.1)).map(|l| &l.0))
        .flat_map(|r| [r.start, r.end])
        .collect();
    edges.sort();
    edges.dedup();
    let link_ranges: Vec<Range<usize>> = b
        .links
        .iter()
        .filter(|l| is_http_url(&l.1))
        .map(|l| l.0.clone())
        .collect();
    let within = |rs: &[Range<usize>], s: usize| rs.iter().any(|r| r.start <= s && s < r.end);
    edges
        .windows(2)
        .filter_map(|w| {
            let (s, e) = (w[0], w[1]);
            let (bold, italic, link) = (within(&b.bold, s), within(&b.italic, s), within(&link_ranges, s));
            (bold || italic || link).then(|| {
                let mut h = HighlightStyle::default();
                if bold {
                    h.font_weight = Some(FontWeight::SEMIBOLD);
                    h.color = Some(rgb(theme::text()).into());
                }
                if italic {
                    h.font_style = Some(FontStyle::Italic);
                }
                if link {
                    h.color = Some(rgb(theme::accent_text()).into());
                    h.underline = Some(UnderlineStyle { thickness: px(1.), color: Some(rgb(theme::accent_text()).into()), wavy: false });
                }
                (s..e, h)
            })
        })
        .collect()
}

fn is_rtl_char(c: char) -> bool {
    matches!(c as u32, 0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFE | 0x10EC0..=0x10EFF)
}

fn is_rtl_letter(c: char) -> bool {
    is_rtl_char(c) && c.is_alphabetic()
}

/// True when the paragraph is mostly right-to-left letters.
fn is_rtl_block(s: &str) -> bool {
    let (mut rtl, mut other) = (0usize, 0usize);
    for c in s.chars().filter(|c| c.is_alphabetic()) {
        if is_rtl_letter(c) { rtl += 1 } else { other += 1 }
    }
    rtl > 0 && rtl >= other
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RtlTokClass {
    Rtl,
    Ltr,
    Neutral,
}

fn is_ltr_alnum(c: char) -> bool {
    c.is_alphanumeric() && !is_rtl_letter(c)
}

/// Byte ranges of visual tokens: whitespace-separated words, with LTR runs (including non-ASCII
/// Latin and neutral connectors like `&`, `-`, `/`, `+` sitting between LTR words) merged together.
fn rtl_tokens(s: &str) -> Vec<Range<usize>> {
    let mut words: Vec<Range<usize>> = vec![];
    let mut start = None;
    for (i, c) in s.char_indices() {
        if c.is_whitespace() {
            if let Some(st) = start.take() {
                words.push(st..i);
            }
        } else if start.is_none() {
            start = Some(i);
        }
    }
    if let Some(st) = start {
        words.push(st..s.len());
    }
    let mut cls: Vec<RtlTokClass> = words
        .iter()
        .map(|r| {
            let w = &s[r.clone()];
            if w.chars().any(is_rtl_letter) {
                RtlTokClass::Rtl
            } else if w.chars().any(is_ltr_alnum) {
                RtlTokClass::Ltr
            } else {
                RtlTokClass::Neutral
            }
        })
        .collect();
    for i in 0..cls.len() {
        if cls[i] == RtlTokClass::Neutral {
            let prev_ltr = cls[..i].iter().rev().find(|&&c| c != RtlTokClass::Neutral) == Some(&RtlTokClass::Ltr);
            let next_ltr = cls[i + 1..].iter().find(|&&c| c != RtlTokClass::Neutral) == Some(&RtlTokClass::Ltr);
            if prev_ltr && next_ltr {
                cls[i] = RtlTokClass::Ltr;
            }
        }
    }
    let mut out: Vec<Range<usize>> = vec![];
    let mut prev_ltr = false;
    for (w, c) in words.into_iter().zip(cls) {
        let ltr = c == RtlTokClass::Ltr;
        if ltr && prev_ltr {
            out.last_mut().unwrap().end = w.end;
        } else {
            out.push(w);
        }
        prev_ltr = ltr;
    }
    out
}

fn block_id(mount_id: u64, block_ix: usize) -> ElementId {
    ElementId::from((SharedString::from(format!("desc-{mount_id:x}")), block_ix))
}

fn rtl_token_id(mount_id: u64, block_ix: usize, token_ix: usize) -> ElementId {
    ElementId::from((SharedString::from(format!("desc-rtl-{mount_id:x}-{block_ix}")), token_ix))
}

fn clip(rs: &[Range<usize>], r: &Range<usize>) -> Vec<Range<usize>> {
    rs.iter()
        .filter_map(|x| {
            let (s, e) = (x.start.max(r.start), x.end.min(r.end));
            (s < e).then(|| s - r.start..e - r.start)
        })
        .collect()
}

fn link_tooltip_for_index(
    links: &[(Range<usize>, String)],
    idx: usize,
    cx: &mut gpui::App,
) -> Option<gpui::AnyView> {
    let url = links
        .iter()
        .find(|(r, u)| r.start <= idx && idx < r.end && is_http_url(u))
        .map(|(_, u)| u.clone())?;
    Some(cx.new(|_| crate::Tip(url.into())).into())
}

fn heading_style(level: u8) -> Option<(f32, FontWeight, f32)> {
    match level {
        1 => Some((19., FontWeight::BOLD, 8.)),
        2 => Some((16.5, FontWeight::SEMIBOLD, 6.)),
        3..=6 => Some((14.5, FontWeight::SEMIBOLD, 4.)),
        _ => None,
    }
}

/// An RTL paragraph as short, separately shaped tokens laid out right-to-left,
/// so gpui never has to wrap RTL text itself.
fn render_rtl_block(mount_id: u64, block_ix: usize, b: &Block) -> impl IntoElement {
    let items: Vec<_> =
        rtl_tokens(&b.text)
            .into_iter()
            .enumerate()
            .map(|(ti, r)| {
                let sub = Block {
                    text: b.text[r.clone()].to_string(),
                    bold: clip(&b.bold, &r),
                    italic: clip(&b.italic, &r),
                    links: b
                        .links
                        .iter()
                        .filter_map(|(lr, url)| {
                            let (s, e) = (lr.start.max(r.start), lr.end.min(r.end));
                            (s < e).then(|| (s - r.start..e - r.start, url.clone()))
                        })
                        .collect(),
                    ..Default::default()
                };
                let urls: Vec<String> = sub.links.iter().map(|l| l.1.clone()).collect();
                let ranges: Vec<Range<usize>> = sub.links.iter().map(|l| l.0.clone()).collect();
                let tip_links: Vec<(Range<usize>, String)> = sub.links.clone();
                let text = StyledText::new(SharedString::from(sub.text.clone()))
                    .with_highlights(highlights(&sub));
                let text = InteractiveText::new(rtl_token_id(mount_id, block_ix, ti), text)
                    .on_click(ranges, move |ix, _, cx| {
                        let url = &urls[ix];
                        if is_http_url(url) {
                            cx.open_url(url);
                        }
                    })
                    .tooltip(move |idx, _, cx| link_tooltip_for_index(&tip_links, idx, cx));
                div().min_w_0().max_w_full().child(text)
            })
            .collect();
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_wrap()
        .flex_row_reverse()
        .gap_x(u(4.))
        .children(items)
}

pub fn render_blocks(mount_id: u64, blocks: &[Block]) -> gpui::Div {
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(u(2.))
        .children(blocks.iter().enumerate().map(|(i, b)| {
            let h_style = heading_style(b.heading);
            let row = div()
                .w_full()
                .flex()
                .when(b.gap, |d| d.mt(u(12.)))
                .when_some(h_style, |d, (sz, wt, top)| {
                    d.when(!b.gap && i > 0, |d| d.mt(u(top)))
                        .text_size(u(sz))
                        .font_weight(wt)
                        .text_color(rgb(theme::text()))
                });
            if is_rtl_block(&b.text) {
                let content = render_rtl_block(mount_id, i, b);
                return if b.bullet {
                    row.flex_row_reverse()
                        .gap(u(8.))
                        .pr(u(4.))
                        .child("•")
                        .child(content)
                        .into_any_element()
                } else {
                    row.child(content).into_any_element()
                };
            }
            let urls: Vec<String> = b.links.iter().map(|l| l.1.clone()).collect();
            let ranges: Vec<Range<usize>> = b.links.iter().map(|l| l.0.clone()).collect();
            let tip_links: Vec<(Range<usize>, String)> = b.links.clone();
            let text =
                StyledText::new(SharedString::from(b.text.clone())).with_highlights(highlights(b));
            let text = InteractiveText::new(block_id(mount_id, i), text)
                .on_click(ranges, move |ix, _, cx| {
                    let url = &urls[ix];
                    if is_http_url(url) {
                        cx.open_url(url);
                    }
                })
                .tooltip(move |idx, _, cx| link_tooltip_for_index(&tip_links, idx, cx));
            if b.bullet {
                row.gap(u(8.))
                    .pl(u(4.))
                    .child("•")
                    .child(div().flex_1().min_w_0().child(text))
                    .into_any_element()
            } else {
                row.child(div().flex_1().min_w_0().child(text))
                    .into_any_element()
            }
        }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rtl_detection() {
        assert!(is_rtl_block("حكاية الفارس الأسود الغامض غاتس."));
        assert!(is_rtl_block("قصة مانجا Blue Lock في اليابان"));
        assert!(!is_rtl_block(
            "After a disastrous defeat at the 2018 World Cup."
        ));
    }

    #[test]
    fn rtl_tokens_keep_latin_connectors_punctuation_and_non_ascii_together() {
        let s = "قصة مانجا Blue Lock (2018) في";
        let t: Vec<&str> = rtl_tokens(s).into_iter().map(|r| &s[r]).collect();
        assert_eq!(t, ["قصة", "مانجا", "Blue Lock (2018)", "في"]);

        let s2 = "قصة مانجا A & B في";
        let t2: Vec<&str> = rtl_tokens(s2).into_iter().map(|r| &s2[r]).collect();
        assert_eq!(t2, ["قصة", "مانجا", "A & B", "في"]);

        let s3 = "قصة Été & Über في";
        let t3: Vec<&str> = rtl_tokens(s3).into_iter().map(|r| &s3[r]).collect();
        assert_eq!(t3, ["قصة", "Été & Über", "في"]);

        let s4 = "قصة - مانجا";
        let t4: Vec<&str> = rtl_tokens(s4).into_iter().map(|r| &s4[r]).collect();
        assert_eq!(t4, ["قصة", "-", "مانجا"]);

        let s5 = "قصة Æ Ø في";
        let t5: Vec<&str> = rtl_tokens(s5).into_iter().map(|r| &s5[r]).collect();
        assert_eq!(t5, ["قصة", "Æ Ø", "في"]);

        // Arabic punctuation attached to Latin word must not flip it to RTL.
        let s6 = "قصة Blue Lock، الجزء";
        let t6: Vec<&str> = rtl_tokens(s6).into_iter().map(|r| &s6[r]).collect();
        assert_eq!(t6, ["قصة", "Blue Lock،", "الجزء"]);
    }

    #[test]
    fn rich_ids_never_collide_on_token_overflow_or_multiple_mounts() {
        assert_ne!(rtl_token_id(1, 0, 1 << 16), rtl_token_id(1, 1, 0));
        assert_ne!(rtl_token_id(1, 0, 2), rtl_token_id(2, 0, 2));
        assert_ne!(block_id(1, 0), block_id(2, 0));
        assert_ne!(block_id(1, 0), block_id(1, 1));
    }

    #[test]
    fn markdown() {
        let b = parse(
            "Intro *soft* text.\n\n**Source:**\n- [Webtoon](https://x.moe/s) and https://a.b/c.",
        );
        assert_eq!(b.len(), 3);
        assert_eq!(b[0].text, "Intro soft text.");
        assert_eq!(b[0].italic.as_slice(), std::slice::from_ref(&(6..10)));
        assert!(b[1].gap && b[1].text == "Source:" && b[1].bold.as_slice() == std::slice::from_ref(&(0..7)));
        assert!(b[2].bullet && b[2].text == "Webtoon and https://a.b/c.");
        assert_eq!(
            b[2].links,
            vec![
                (0..7, "https://x.moe/s".into()),
                (12..25, "https://a.b/c".into())
            ]
        );
        assert_eq!(parse("2 * 3 = 6")[0].text, "2 * 3 = 6");
    }

    #[test]
    fn markdown_handles_formatted_links_balanced_parens_hashtags_and_entities() {
        let b = parse("[**bold** *it*](https://en.wikipedia.org/wiki/Berserk_(manga))");
        assert_eq!(b[0].text, "bold it");
        assert_eq!(b[0].bold, vec![0..4]);
        assert_eq!(b[0].italic, vec![5..7]);
        assert_eq!(
            b[0].links,
            vec![(0..7, "https://en.wikipedia.org/wiki/Berserk_(manga)".into())]
        );

        // Preceding `[Completed]` must not be swallowed into `[Site](url)`.
        let bracketed = parse("[Completed] See [Site](https://x.y)");
        assert_eq!(bracketed[0].text, "[Completed] See Site");
        assert_eq!(bracketed[0].links, vec![(16..20, "https://x.y".into())]);

        let bare = parse("See (https://en.wikipedia.org/wiki/Berserk_(manga)).");
        assert_eq!(
            bare[0].links,
            vec![(5..50, "https://en.wikipedia.org/wiki/Berserk_(manga)".into())]
        );
        let bare2 = parse("Visit https://x.y/a).) and **https://x.y/b** and https:// end");
        assert_eq!(
            bare2[0].links,
            vec![(6..19, "https://x.y/a".into()), (27..40, "https://x.y/b".into())]
        );
        assert_eq!(bare2[0].bold, vec![27..40]);

        let tag = parse("#manga #1 favorite\n## Real Heading\n####### Not Heading");
        assert_eq!(tag[0].text, "#manga #1 favorite");
        assert!(tag[0].bold.is_empty());
        assert_eq!(tag[1].text, "Real Heading");
        assert_eq!(tag[1].bold, vec![0..12]);
        assert_eq!(tag[2].text, "####### Not Heading");
        assert!(tag[2].bold.is_empty());

        let ent = parse("It&#8217;s A &amp;lt;b&gt; &apos;ok&apos; &#x2019;s &#+39; &#42;&#42;raw&#42;&#42;");
        assert_eq!(ent[0].text, "It\u{2019}s A &lt;b> 'ok' \u{2019}s &#+39; **raw**");
        assert!(ent[0].bold.is_empty());

        let md_paren = parse("[link](https://x.y/a&#41;b)");
        assert_eq!(md_paren[0].links, vec![(0..4, "https://x.y/a%29b".into())]);

        // Plain-text angle brackets must not trigger HTML stripping.
        assert_eq!(parse("Select <player> to begin")[0].text, "Select <player> to begin");
        assert_eq!(parse("Hey <brother>")[0].text, "Hey <brother>");
        assert_eq!(parse("</3 -> :)")[0].text, "</3 -> :)");

        // Gap preserved across whitespace/empty blocks.
        let g = parse("A\n\n**   **\n\nB");
        assert_eq!(g.len(), 2);
        assert!(g[1].gap);
    }

    #[test]
    fn html() {
        let b = parse(
            "<p>A &amp; <b>B</b><br>See <a href=\"https://x.y\">site</a></p><ul><li>one</li></ul>",
        );
        assert_eq!(
            b.iter().map(|b| b.text.as_str()).collect::<Vec<_>>(),
            ["A & B", "See site", "one"]
        );
        assert_eq!(b[0].bold, vec![4..5]);
        assert_eq!(b[1].links, vec![(4..8, "https://x.y".into())]);
        assert!(b[2].bullet);
    }

    #[test]
    fn html_handles_comments_attrs_stray_and_unclosed_links_and_entities() {
        let b = parse(
            "<p>A<!-- skip > inside -->B <a data-href=\"https://bad\" href = 'https://good.test/?a=1&amp;b=2'><b>Go</b></a></p>",
        );
        assert_eq!(b[0].text, "AB Go");
        assert_eq!(b[0].bold, vec![3..5]);
        assert_eq!(b[0].links, vec![(3..5, "https://good.test/?a=1&b=2".into())]);

        // Quoted `>` inside attributes and abrupt-closing comments.
        let qgt = parse("<a title=\"x>y\" href=\"https://z.test\">hi</a>");
        assert_eq!(qgt[0].text, "hi");
        assert_eq!(qgt[0].links, vec![(0..2, "https://z.test".into())]);
        assert_eq!(parse("before<!-->after")[0].text, "beforeafter");
        assert_eq!(parse("before<!--->after")[0].text, "beforeafter");

        // Self-closing anchor, script/style suppression, </li> break, newline entity in href.
        let sc = parse("<a href=\"https://x.y\"/>hello");
        assert_eq!(sc[0].text, "hello");
        assert!(sc[0].links.is_empty());
        assert_eq!(parse("<p>Hi</p><script>alert(1)</script><style>.x{}</style>")[0].text, "Hi");
        let li_end = parse("<ul><li>one</li>rest</ul>");
        assert_eq!(li_end.iter().map(|b| b.text.as_str()).collect::<Vec<_>>(), ["one", "rest"]);
        let nl_href = parse("<a href=\"https://x.y/a&#10;b\">hi</a>");
        assert_eq!(nl_href[0].links, vec![(0..2, "https://x.y/ab".into())]);

        // Nested <a>, literal `](` in anchor text, adjacent </i><i>, leading space <i> hi</i>, multiline <b>.
        let nested_a = parse("<a href=\"https://x.y\"><a href=\"https://z.w\">inner</a>outer</a>");
        assert_eq!(nested_a[0].text, "innerouter");
        assert_eq!(nested_a[0].links, vec![(0..5, "https://z.w".into())]);
        let br_a = parse("<a href=\"https://x.y\">foo](bar)baz</a>");
        assert_eq!(br_a[0].text, "foo](bar)baz");
        assert_eq!(br_a[0].links, vec![(0..12, "https://x.y".into())]);
        let adj_i = parse("<p><i>a</i><i>b</i></p>");
        assert_eq!(adj_i[0].text, "ab");
        assert_eq!(adj_i[0].italic, vec![0..2]);
        assert!(adj_i[0].bold.is_empty());
        let lead_i = parse("<p><i> hi</i></p>");
        assert_eq!(lead_i[0].text, "hi");
        assert_eq!(lead_i[0].italic, vec![0..2]);
        let ml_b = parse("<b>a<br>b</b>");
        assert_eq!(ml_b[0].bold, vec![0..1]);
        assert_eq!(ml_b[1].bold, vec![0..1]);

        let data_only = parse("<p><a data-href=\"https://bad\">Plain</a></p>");
        assert_eq!(data_only[0].text, "Plain");
        assert!(data_only[0].links.is_empty());

        let stray = parse("<p>Hello</a> world <a href=\"https://open.test\">link");
        assert_eq!(stray[0].text, "Hello world link");
        assert_eq!(stray[0].links, vec![(12..16, "https://open.test".into())]);

        let multiline = parse("<p><a href=\"https://multi.test\">line1<br>line2</a></p>");
        assert_eq!(multiline[0].text, "line1");
        assert_eq!(multiline[0].links, vec![(0..5, "https://multi.test".into())]);
        assert_eq!(multiline[1].text, "line2");
        assert_eq!(multiline[1].links, vec![(0..5, "https://multi.test".into())]);

        let ent = parse("<p>&amp;lt;b&amp;gt; &lt;i&gt;hi&lt;/i&gt; &#42;&#42;raw&#42;&#42;</p>");
        assert_eq!(ent[0].text, "&lt;b&gt; <i>hi</i> **raw**");
        assert!(ent[0].italic.is_empty());
        assert!(ent[0].bold.is_empty());

        let paren_ent = parse("<p><a href=\"https://x.test/a&#41;b\">click</a></p>");
        assert_eq!(paren_ent[0].links, vec![(0..5, "https://x.test/a%29b".into())]);

        let empty_a = parse("<p><a href=\"https://empty.test\"></a>after</p>");
        assert_eq!(empty_a[0].text, "after");
        assert!(empty_a[0].links.is_empty());
    }

    #[test]
    fn heading_levels_preserve_scale_metadata() {
        let blocks = parse("# Title\n## Section\n### Detail\n#hashtag");
        assert_eq!(blocks.len(), 4);
        assert_eq!(blocks[0].heading, 1);
        assert_eq!(blocks[1].heading, 2);
        assert_eq!(blocks[2].heading, 3);
        assert_eq!(blocks[3].heading, 0);
        assert!(heading_style(1).unwrap().0 > heading_style(2).unwrap().0);
        assert!(heading_style(2).unwrap().0 > heading_style(3).unwrap().0);
    }
}
