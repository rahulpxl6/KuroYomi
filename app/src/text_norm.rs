//! Shared Unicode/i18n normalization and folding for title matching, search, recommendations, and collation.

use icu_normalizer::{ComposingNormalizerBorrowed, DecomposingNormalizerBorrowed};
use icu_properties::CodePointMapData;
use icu_properties::props::GeneralCategory;
use std::borrow::Cow;
use std::sync::LazyLock;

const NFKD: DecomposingNormalizerBorrowed<'static> = DecomposingNormalizerBorrowed::new_nfkd();
const NFC: ComposingNormalizerBorrowed<'static> = ComposingNormalizerBorrowed::new_nfc();
static GC_MAP: LazyLock<icu_properties::CodePointMapDataBorrowed<'static, GeneralCategory>> =
    LazyLock::new(CodePointMapData::<GeneralCategory>::new);

/// True for Japanese kana combining voicing marks (`U+3099`, `U+309A`).
/// Kept during mark stripping so `か + ゙` recomposes to `が` instead of collapsing to `か`.
fn is_kana_voicing_mark(c: char) -> bool {
    matches!(c, '\u{3099}' | '\u{309A}')
}

/// True for CJK ideographs, Hiragana, Katakana, and Hangul syllables/Jamo.
pub fn is_cjk_char(c: char) -> bool {
    matches!(
        c as u32,
        0x1100..=0x11FF // Hangul Jamo
            | 0x2E80..=0x2FFF // CJK Radicals / Kangxi
            | 0x3040..=0x30FF // Hiragana & Katakana
            | 0x3130..=0x318F // Hangul Compatibility Jamo
            | 0x31F0..=0x31FF // Katakana Phonetic Extensions
            | 0x3400..=0x4DBF // CJK Unified Extension A
            | 0x4E00..=0x9FFF // CJK Unified Ideographs
            | 0xA960..=0xA97F // Hangul Jamo Extended-A
            | 0xAC00..=0xD7FF // Hangul Syllables & Extended-B
            | 0xF900..=0xFAFF // CJK Compatibility Ideographs
            | 0xFF66..=0xFF9F // Halfwidth Katakana
            | 0x20000..=0x2CEAF // CJK Extensions B–E
    )
}

/// Maps Latin letters that do not decompose under NFKD to ASCII fold equivalents.
fn fold_special_latin(c: char) -> Option<&'static str> {
    match c {
        'ß' | 'ẞ' => Some("ss"),
        'æ' => Some("ae"),
        'œ' => Some("oe"),
        'ø' => Some("o"),
        'đ' | 'ð' => Some("d"),
        'ł' => Some("l"),
        'þ' => Some("th"),
        'ı' => Some("i"),
        'ŋ' => Some("n"),
        'ŧ' => Some("t"),
        'ħ' => Some("h"),
        'ĸ' => Some("k"),
        _ => None,
    }
}

/// Normalizes full-width ASCII (`U+FF01..=U+FF5E`), ideographic space (`U+3000`),
/// and Arabic-Indic / Extended Arabic-Indic digits (`٠-٩`, `۰-۹`) to ASCII.
pub fn normalize_width_and_digits(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\u{FF01}'..='\u{FF5E}' => {
                if let Some(ascii) = char::from_u32(c as u32 - 0xFEE0) {
                    out.push(ascii);
                }
            }
            '\u{3000}' => out.push(' '),
            '\u{0660}'..='\u{0669}' => out.push((b'0' + (c as u32 - 0x0660) as u8) as char),
            '\u{06F0}'..='\u{06F9}' => out.push((b'0' + (c as u32 - 0x06F0) as u8) as char),
            _ => out.push(c),
        }
    }
    out
}

/// Normalizes text to NFC and maps full-width ASCII and Arabic-Indic digits to ASCII so collation stays unified.
pub fn normalize_for_collation(s: &str) -> String {
    let widened = normalize_width_and_digits(s);
    match NFC.normalize(&widened) {
        Cow::Borrowed(_) => widened,
        Cow::Owned(n) => n,
    }
}

/// Unicode-folds text while preserving word boundaries and punctuation:
/// 1. NFKD (width, half-width katakana, ligatures, presentation forms, canonical decomposition)
/// 2. Lowercase (handles `İ` -> `i\u{0307}` before mark stripping)
/// 3. Strip combining/enclosing marks (except Japanese voicing marks) and format controls (ZWSP/ZWJ/bidi)
/// 4. Fold Katakana -> Hiragana, Arabic variants/tatweel/digits, and non-decomposing Latin letters (`ß`, `æ`, `ł`, `ø`, ...)
/// 5. Recompose to NFC (so Hangul Jamo and voiced kana are canonical).
pub fn fold_for_search(s: &str) -> String {
    if s.is_ascii() {
        return s.to_ascii_lowercase();
    }
    let nfkd = NFKD.normalize(s);
    let mut folded = String::with_capacity(nfkd.len());
    for raw in nfkd.chars() {
        for c in raw.to_lowercase() {
            match c {
                // Tatweel / kashida has no semantic value in search/dedup keys.
                '\u{0640}' => continue,
                // Alif Wasla (other Alef forms decompose under NFKD + Mn strip).
                '\u{0671}' => {
                    folded.push('\u{0627}');
                    continue;
                }
                // Alef Maksura & Persian/Urdu Yeh -> Arabic Yeh.
                '\u{0649}' | '\u{06CC}' => {
                    folded.push('\u{064A}');
                    continue;
                }
                // Teh Marbuta -> Heh.
                '\u{0629}' => {
                    folded.push('\u{0647}');
                    continue;
                }
                // Persian/Urdu Keheh -> Arabic Kaf.
                '\u{06A9}' => {
                    folded.push('\u{0643}');
                    continue;
                }
                // Arabic-Indic & Extended Arabic-Indic digits -> ASCII digits.
                '\u{0660}'..='\u{0669}' => {
                    folded.push((b'0' + (c as u32 - 0x0660) as u8) as char);
                    continue;
                }
                '\u{06F0}'..='\u{06F9}' => {
                    folded.push((b'0' + (c as u32 - 0x06F0) as u8) as char);
                    continue;
                }
                // Katakana (U+30A1..=U+30F6) -> Hiragana (U+3041..=U+3096).
                '\u{30A1}'..='\u{30F6}' => {
                    if let Some(h) = char::from_u32(c as u32 - 0x60) {
                        folded.push(h);
                        continue;
                    }
                }
                _ => {}
            }
            if is_kana_voicing_mark(c) {
                folded.push(c);
                continue;
            }
            match GC_MAP.get(c) {
                GeneralCategory::NonspacingMark
                | GeneralCategory::EnclosingMark
                | GeneralCategory::Format => continue,
                _ => {}
            }
            if let Some(lat) = fold_special_latin(c) {
                folded.push_str(lat);
            } else {
                folded.push(c);
            }
        }
    }
    NFC.normalize(&folded).into_owned()
}

/// Canonical alphanumeric match key for duplicate detection, `StoreIndex`, and recommendation caching.
pub fn title_key(title: &str) -> String {
    fold_for_search(title).chars().filter(|c| c.is_alphanumeric()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folds_diacritics_width_and_special_latin() {
        assert_eq!(title_key("Solo Leveling"), "sololeveling");
        assert_eq!(title_key("Ｓｏｌｏ　Ｌｅｖｅｌｉｎｇ"), "sololeveling");
        assert_eq!(title_key("Café"), "cafe");
        assert_eq!(title_key("Cafe\u{0301}"), "cafe");
        assert_eq!(title_key("Pokémon"), "pokemon");
        assert_eq!(title_key("Straße & Æther · Łódź · Øst"), "strasseaetherlodzost");
        assert_eq!(title_key("ﬁlm"), "film");
        assert_eq!(title_key("İstanbul"), "istanbul");
    }

    #[test]
    fn folds_kana_hangul_and_arabic() {
        assert_eq!(title_key("ナルト"), title_key("なると"));
        assert_eq!(title_key("ﾅﾙﾄ"), title_key("なると"));
        assert_eq!(title_key("ドラゴン"), title_key("ﾄﾞﾗｺﾞﾝ"));
        assert_eq!(title_key("ドラゴン"), title_key("どらごん"));
        assert_ne!(title_key("カキ"), title_key("ガキ"));

        // Precomposed NFC Hangul == decomposed NFD Hangul Jamo.
        assert_eq!(title_key("한글"), title_key("\u{1112}\u{1161}\u{11AB}\u{1100}\u{1173}\u{11AF}"));
        assert_eq!(title_key("나 혼자만 레벨업"), title_key("나혼자만레벨업"));

        // Arabic tashkeel, tatweel, alef variants, teh marbuta, alef maksura, digits.
        assert_eq!(title_key("الفارس الأسود"), title_key("الفَارِسُ الأسْوَد"));
        assert_eq!(title_key("الفارسـ الاسود"), title_key("الفارس الأسود"));
        assert_eq!(title_key("مكتبة"), title_key("مكتبه"));
        assert_eq!(title_key("على"), title_key("علي"));
        assert_eq!(title_key("فصل ١٢"), title_key("فصل 12"));
        assert_eq!(title_key("فصل ۱۲"), title_key("فصل 12"));
        assert_eq!(title_key("الفارس\u{200B}الأسود"), title_key("الفارس الأسود"));
    }

    #[test]
    fn fold_for_search_preserves_word_boundaries() {
        assert_eq!(fold_for_search("Café (２０２４)"), "cafe (2024)");
        assert_eq!(fold_for_search("ナルト - 疾風伝"), "なると - 疾風伝");
    }
}
