//! Series descriptions come as plain text, Markdown or HTML. This renders the common parts and drops the rest.

use crate::{theme, u};
use gpui::{
    ElementId, FontStyle, FontWeight, HighlightStyle, InteractiveText, IntoElement, ParentElement, SharedString,
    Styled, StyledText, UnderlineStyle, div, prelude::FluentBuilder, px, rgb,
};
use std::ops::Range;

#[derive(Debug, Default, PartialEq)]
pub struct Block {
    pub text: String,
    pub bullet: bool,
    /// A blank line came before it.
    pub gap: bool,
    pub bold: Vec<Range<usize>>,
    pub italic: Vec<Range<usize>>,
    pub links: Vec<(Range<usize>, String)>,
}

/// Single-pass HTML entity decoder (avoids double-unescaping like `&amp;lt;` -> `<`).
fn decode_entities(src: &str) -> String {
    if !src.contains('&') {
        return src.to_string();
    }
    let mut out = String::with_capacity(src.len());
    let mut i = 0;
    while i < src.len() {
        let rest = &src[i..];
        if let Some(after) = rest.strip_prefix('&')
            && let Some(semi) = after.find(';').filter(|&p| p > 0 && p <= 12)
        {
            let ent = &after[..semi];
            if !ent.chars().any(|c| c.is_whitespace() || c == '&') {
                let decoded = if let Some(hex) = ent.strip_prefix("#x").or_else(|| ent.strip_prefix("#X")) {
                    u32::from_str_radix(hex, 16)
                        .ok()
                        .filter(|&cp| cp > 0)
                        .and_then(char::from_u32)
                        .map(|c| c.to_string())
                } else if let Some(dec) = ent.strip_prefix('#') {
                    dec.parse::<u32>()
                        .ok()
                        .filter(|&cp| cp > 0)
                        .and_then(char::from_u32)
                        .map(|c| c.to_string())
                } else {
                    match ent.to_ascii_lowercase().as_str() {
                        "amp" => Some("&".to_string()),
                        "lt" => Some("<".to_string()),
                        "gt" => Some(">".to_string()),
                        "quot" => Some("\"".to_string()),
                        "apos" => Some("'".to_string()),
                        "nbsp" => Some(" ".to_string()),
                        "ndash" => Some("\u{2013}".to_string()),
                        "mdash" => Some("\u{2014}".to_string()),
                        "hellip" => Some("\u{2026}".to_string()),
                        "lsquo" => Some("\u{2018}".to_string()),
                        "rsquo" => Some("\u{2019}".to_string()),
                        "ldquo" => Some("\u{201C}".to_string()),
                        "rdquo" => Some("\u{201D}".to_string()),
                        "copy" => Some("\u{00A9}".to_string()),
                        "reg" => Some("\u{00AE}".to_string()),
                        "trade" => Some("\u{2122}".to_string()),
                        "times" => Some("\u{00D7}".to_string()),
                        "minus" => Some("\u{2212}".to_string()),
                        "middot" => Some("\u{00B7}".to_string()),
                        "bull" => Some("\u{2022}".to_string()),
                        _ => None,
                    }
                };
                if let Some(ch) = decoded {
                    out.push_str(&ch);
                    i += 1 + semi + 1;
                    continue;
                }
            }
        }
        let c = rest.chars().next().unwrap();
        out.push(c);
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

/// Extracts an exact HTML attribute value (case-insensitive name match, never matching `data-href=`),
/// supporting spaces around `=` and quoted or unquoted values.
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
            let v = value?.trim();
            return (!v.is_empty()).then(|| escape_unbalanced_parens(&decode_entities(v)));
        }
    }
    None
}

/// Closes any currently open `<a>` span cleanly (removing empty `[` stubs if there was no text).
fn close_link(out: &mut String, entry: Option<(String, usize)>) {
    if let Some((url, open_pos)) = entry {
        if out.len() <= open_pos + 1 || out[open_pos + 1..].trim().is_empty() {
            out.truncate(open_pos);
        } else {
            out.push_str("](");
            out.push_str(&url);
            out.push(')');
        }
    }
}

/// Emits a line break while splitting any open `<a>` across lines so inline links stay valid.
fn push_break(out: &mut String, prefix: &str, href: &mut [Option<(String, usize)>]) {
    if let Some(last) = href.last_mut()
        && let Some((url, _)) = last.clone()
    {
        close_link(out, last.take());
        out.push('\n');
        out.push_str(prefix);
        let pos = out.len();
        out.push('[');
        *last = Some((url, pos));
        return;
    }
    out.push('\n');
    out.push_str(prefix);
}

/// Turns HTML into the bit of Markdown `parse` reads, and decodes entities in a single pass.
fn html_to_markdown(src: &str) -> String {
    let mut out = String::new();
    let mut href: Vec<Option<(String, usize)>> = vec![];
    let mut rest = src;
    while let Some(start) = rest.find('<') {
        out.push_str(&decode_entities(&rest[..start]));
        let after = &rest[start + 1..];
        // Skip HTML comments (`<!-- ... -->`) even when they contain `>` characters.
        if let Some(comment) = after.strip_prefix("!--") {
            if let Some(end) = comment.find("-->") {
                rest = &comment[end + 3..];
                continue;
            }
            rest = "";
            break;
        }
        let is_tag = after.starts_with(|c: char| c.is_ascii_alphabetic() || c == '/' || c == '!');
        let Some(end) = after.find('>').filter(|_| is_tag) else {
            out.push('<');
            rest = after;
            continue;
        };
        let tag = &after[..end];
        let trimmed = tag.trim_start();
        let closing = trimmed.starts_with('/');
        let name = trimmed
            .trim_start_matches('/')
            .split(|c: char| c.is_whitespace() || c == '/')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        match (name.as_str(), closing) {
            ("br" | "p" | "div" | "ul" | "ol" | "h1" | "h2" | "h3" | "h4", _) => push_break(&mut out, "", &mut href),
            ("li", false) => push_break(&mut out, "- ", &mut href),
            ("b" | "strong", _) => out.push_str("**"),
            ("i" | "em", _) => out.push('*'),
            ("a", false) => {
                if let Some(url) = extract_attr(trimmed, "href") {
                    let pos = out.len();
                    out.push('[');
                    href.push(Some((url, pos)));
                } else {
                    href.push(None);
                }
            }
            ("a", true) => {
                if let Some(entry) = href.pop() {
                    close_link(&mut out, entry);
                }
            }
            _ => {}
        }
        rest = &after[end + 1..];
    }
    out.push_str(&decode_entities(rest));
    while let Some(entry) = href.pop() {
        close_link(&mut out, entry);
    }
    out
}

fn looks_like_html(s: &str) -> bool {
    let low = s.to_ascii_lowercase();
    [
        "<br", "<p", "<b>", "<b ", "<i>", "<i ", "<a ", "<a>", "<a\n", "<a\t", "<div", "<li", "<strong", "<em", "</",
        "<!--",
    ]
    .iter()
    .any(|t| low.contains(t))
}

/// Parses inline bold, italic, and backslash escapes without allowing nested links.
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
                Some(s) => b.bold.push(s..b.text.len()),
                None => bold = Some(b.text.len()),
            }
            i += 2;
        } else if rest.starts_with('*') && (italic.is_some() || !rest[1..].starts_with(' ')) {
            match italic.take() {
                Some(s) => b.italic.push(s..b.text.len()),
                None => italic = Some(b.text.len()),
            }
            i += 1;
        } else if allow_links && let Some((text, url, used)) = link(rest) {
            let s = b.text.len();
            inline_span(text, b, false);
            if b.text.len() > s {
                b.links.push((s..b.text.len(), url.to_string()));
            }
            i += used;
        } else if allow_links && (rest.starts_with("http://") || rest.starts_with("https://")) {
            let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            let mut url = rest[..end].trim_end_matches(['.', ',', ';', ':', '!', '?', '\'', '"']);
            while url.ends_with(')') && url.matches(')').count() > url.matches('(').count() {
                url = &url[..url.len() - 1];
            }
            let s = b.text.len();
            b.text.push_str(url);
            b.links.push((s..b.text.len(), url.to_string()));
            i += url.len();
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

/// Returns (text, url, bytes used), keeping balanced parentheses inside URLs (e.g. Wikipedia links).
fn link(s: &str) -> Option<(&str, &str, usize)> {
    let close = s.strip_prefix('[')?.find("](")? + 1;
    let url_start = close + 2;
    let tail = &s[url_start..];
    let mut depth = 0usize;
    let mut url_end = None;
    for (i, c) in tail.char_indices() {
        match c {
            '(' => depth += 1,
            ')' if depth > 0 => depth -= 1,
            ')' => {
                url_end = Some(url_start + i);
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

/// Parses an ATX heading prefix (`# ` .. `###### `), leaving `#hashtag` and `#1` untouched.
fn strip_heading_prefix(line: &str) -> Option<&str> {
    let hashes = line.bytes().take_while(|&b| b == b'#').count();
    if (1..=6).contains(&hashes) {
        let rest = &line[hashes..];
        if rest.is_empty() || rest.starts_with(char::is_whitespace) {
            return Some(rest.trim_start());
        }
    }
    None
}

pub fn parse(src: &str) -> Vec<Block> {
    let md = if looks_like_html(src) {
        html_to_markdown(src)
    } else {
        decode_entities(&src.replace("\r\n", "\n"))
    };
    let mut blocks = vec![];
    let mut gap = false;
    for line in md.lines().map(str::trim) {
        if line.is_empty() {
            gap = !blocks.is_empty();
            continue;
        }
        let mut heading = false;
        let (bullet, body) = match line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")).or_else(|| line.strip_prefix("• ")) {
            Some(b) => (true, b),
            None => match strip_heading_prefix(line) {
                Some(h) => {
                    heading = true;
                    (false, h)
                }
                None => (false, line),
            },
        };
        let mut b = Block { bullet, gap, ..Default::default() };
        inline(body, &mut b);
        if heading {
            b.bold.push(0..b.text.len());
        }
        gap = false;
        if !b.text.trim().is_empty() {
            blocks.push(b);
        }
    }
    blocks
}

/// GPUI wants highlight ranges in order and not overlapping, so split at every edge.
fn highlights(b: &Block) -> Vec<(Range<usize>, HighlightStyle)> {
    let mut edges: Vec<usize> = b.bold.iter().chain(b.italic.iter()).chain(b.links.iter().map(|l| &l.0)).flat_map(|r| [r.start, r.end]).collect();
    edges.sort();
    edges.dedup();
    let link_ranges: Vec<Range<usize>> = b.links.iter().map(|l| l.0.clone()).collect();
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
    matches!(c as u32, 0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF)
}

/// True when the paragraph is mostly right-to-left letters.
fn is_rtl_block(s: &str) -> bool {
    let (mut rtl, mut other) = (0usize, 0usize);
    for c in s.chars().filter(|c| c.is_alphabetic()) {
        if is_rtl_char(c) { rtl += 1 } else { other += 1 }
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
    c.is_alphanumeric() && !is_rtl_char(c)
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
            if w.chars().any(is_rtl_char) {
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
                let text = StyledText::new(SharedString::from(sub.text.clone()))
                    .with_highlights(highlights(&sub));
                let text = InteractiveText::new(rtl_token_id(mount_id, block_ix, ti), text)
                    .on_click(ranges, move |ix, _, cx| {
                        let url = &urls[ix];
                        if url.starts_with("https://") || url.starts_with("http://") {
                            cx.open_url(url);
                        }
                    });
                div().child(text)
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
            let row = div().w_full().flex().when(b.gap, |d| d.mt(u(12.)));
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
            let text =
                StyledText::new(SharedString::from(b.text.clone())).with_highlights(highlights(b));
            let text =
                InteractiveText::new(block_id(mount_id, i), text).on_click(ranges, move |ix, _, cx| {
                    let url = &urls[ix];
                    if url.starts_with("https://") || url.starts_with("http://") {
                        cx.open_url(url);
                    }
                });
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
    fn rtl_tokens_keep_latin_connectors_and_non_ascii_together() {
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

        let bare = parse("See (https://en.wikipedia.org/wiki/Berserk_(manga)).");
        assert_eq!(
            bare[0].links,
            vec![(5..50, "https://en.wikipedia.org/wiki/Berserk_(manga)".into())]
        );

        let tag = parse("#manga #1 favorite\n## Real Heading\n####### Not Heading");
        assert_eq!(tag[0].text, "#manga #1 favorite");
        assert!(tag[0].bold.is_empty());
        assert_eq!(tag[1].text, "Real Heading");
        assert_eq!(tag[1].bold, vec![0..12]);
        assert_eq!(tag[2].text, "####### Not Heading");
        assert!(tag[2].bold.is_empty());

        let ent = parse("It&#8217;s A &amp;lt;b&gt; &apos;ok&apos; &#x2019;s");
        assert_eq!(ent[0].text, "It\u{2019}s A &lt;b> 'ok' \u{2019}s");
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

        let ent = parse("<p>&amp;lt;b&amp;gt; &lt;i&gt;hi&lt;/i&gt;</p>");
        assert_eq!(ent[0].text, "&lt;b&gt; <i>hi</i>");
        assert!(ent[0].italic.is_empty());
        assert!(ent[0].bold.is_empty());

        let paren_ent = parse("<p><a href=\"https://x.test/a&#41;b\">click</a></p>");
        assert_eq!(paren_ent[0].links, vec![(0..5, "https://x.test/a%29b".into())]);

        let empty_a = parse("<p><a href=\"https://empty.test\"></a>after</p>");
        assert_eq!(empty_a[0].text, "after");
        assert!(empty_a[0].links.is_empty());
    }
}
