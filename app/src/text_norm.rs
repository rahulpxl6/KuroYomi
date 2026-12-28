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
/// Kept during mark stripping and key filtering so voiced kana stay distinct.
pub fn is_kana_voicing_mark(c: char) -> bool {
    matches!(c, '\u{3099}' | '\u{309A}')
}

/// True for characters kept inside search tokens and `title_key`s (alphanumerics plus kana voicing marks).
pub fn is_search_key_char(c: char) -> bool {
    c.is_alphanumeric() || is_kana_voicing_mark(c)
}

/// True for removable diacritic/tashkeel/cantillation combining marks.
/// Explicitly preserves Indic dependent vowels/viramas, Thai/Lao/Khmer/Myanmar vowels,
/// and Japanese kana voicing marks so non-diacritic scripts never collide.
fn is_removable_diacritic_mark(c: char) -> bool {
    matches!(
        c as u32,
        0x0300..=0x036F // Combining Diacritical Marks (Latin, Greek, Cyrillic)
            | 0x0483..=0x0487 // Cyrillic combining marks
            | 0x0591..=0x05C7 // Hebrew cantillation / niqqud
            | 0x0610..=0x061A // Arabic annotation marks
            | 0x064B..=0x065F // Arabic tashkeel / hamza marks
            | 0x0670 // Arabic superscript alef
            | 0x06D6..=0x06ED // Arabic Quranic combining marks
            | 0x1AB0..=0x1AFF // Combining Diacritical Marks Extended
            | 0x1DC0..=0x1DFF // Combining Diacritical Marks Supplement
            | 0x20D0..=0x20FF // Combining Diacritical Marks for Symbols
            | 0xFE20..=0xFE2F // Combining Half Marks
    )
}

/// True for CJK ideographs, iteration/numeral marks, Bopomofo, Hiragana, Katakana, and Hangul.
pub fn is_cjk_char(c: char) -> bool {
    matches!(
        c as u32,
        0x1100..=0x11FF // Hangul Jamo
            | 0x2E80..=0x2EEF // CJK Radicals / Kangxi (excludes IDC U+2FF0..=U+2FFF)
            | 0x3005..=0x3007 // 々, 〆, 〇
            | 0x3040..=0x309A // Hiragana & combining voicing marks
            | 0x309D..=0x309F // Hiragana iteration marks & digraph
            | 0x30A1..=0x30FA // Katakana letters (excludes punctuation U+30A0/U+30FB)
            | 0x30FC..=0x30FF // Katakana prolonged/iteration marks
            | 0x3100..=0x312F // Bopomofo
            | 0x3130..=0x318F // Hangul Compatibility Jamo
            | 0x31F0..=0x31FF // Katakana Phonetic Extensions
            | 0x3400..=0x4DBF // CJK Unified Extension A
            | 0x4E00..=0x9FFF // CJK Unified Ideographs
            | 0xA960..=0xA97F // Hangul Jamo Extended-A
            | 0xAC00..=0xD7FF // Hangul Syllables & Extended-B
            | 0xF900..=0xFAFF // CJK Compatibility Ideographs
            | 0xFF66..=0xFF9F // Halfwidth Katakana
            | 0x20000..=0x2CEAF // CJK Extensions B–E
            | 0x2CEB0..=0x2EBE0 // CJK Extension F
            | 0x2EBF0..=0x2EE5F // CJK Extension I
            | 0x30000..=0x3134F // CJK Extension G
            | 0x31350..=0x323AF // CJK Extension H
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
/// Arabic-Indic / Extended Arabic-Indic digits (`٠-٩`, `۰-۹`), and Arabic decimal separator (`٫`) to ASCII.
pub fn normalize_width_and_digits(s: &str) -> String {
    if s.is_ascii() {
        return s.to_string();
    }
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
            '\u{066B}' => out.push('.'),
            _ => out.push(c),
        }
    }
    out
}

/// Normalizes text to NFC, maps full-width ASCII, Arabic-Indic digits, and Arabic decimal separators
/// to ASCII, and strips invisible Unicode format controls (`Cf`, e.g. ZWSP/ZWJ/bidi marks).
pub fn normalize_for_collation(s: &str) -> String {
    if s.is_ascii() {
        return s.to_string();
    }
    let widened = normalize_width_and_digits(s);
    let cleaned: Cow<'_, str> = if widened.chars().any(|c| GC_MAP.get(c) == GeneralCategory::Format) {
        Cow::Owned(
            widened
                .chars()
                .filter(|&c| GC_MAP.get(c) != GeneralCategory::Format)
                .collect(),
        )
    } else {
        Cow::Borrowed(&widened)
    };
    match NFC.normalize(&cleaned) {
        Cow::Borrowed(_) => cleaned.into_owned(),
        Cow::Owned(n) => n,
    }
}

/// Unicode-folds text while preserving word boundaries and punctuation:
/// 1. Map spacing kana dakuten/handakuten (`゛`/`゜`) to combining marks before NFKD so NFC recomposes cleanly
/// 2. NFKD (width, half-width katakana, ligatures, presentation forms, canonical decomposition)
/// 3. Lowercase (handles `İ` -> `i\u{0307}` before mark stripping) + Greek final sigma `ς` -> `σ`
/// 4. Strip removable diacritic marks, format controls (`Cf`), and Hangul fillers (preserving Indic/Thai/kana voicing marks)
/// 5. Fold Katakana (incl. iteration marks) -> Hiragana, Arabic/Persian/Urdu variants/digits, and special Latin letters
/// 6. Recompose to NFC (so Hangul Jamo and voiced kana are canonical).
pub fn fold_for_search(s: &str) -> String {
    if s.is_ascii() {
        return s.to_ascii_lowercase();
    }
    // Map spacing dakuten/handakuten before NFKD, otherwise NFKD inserts U+0020 and blocks NFC recomposition.
    let pre: Cow<'_, str> = if s.contains(['\u{309B}', '\u{309C}']) {
        Cow::Owned(
            s.chars()
                .map(|c| match c {
                    '\u{309B}' => '\u{3099}',
                    '\u{309C}' => '\u{309A}',
                    other => other,
                })
                .collect(),
        )
    } else {
        Cow::Borrowed(s)
    };
    let nfkd = NFKD.normalize(&pre);
    let mut folded = String::with_capacity(nfkd.len());
    for raw in nfkd.chars() {
        for c in raw.to_lowercase() {
            match c {
                // Greek final sigma folds to medial sigma for consistent matching across case styles.
                '\u{03C2}' => {
                    folded.push('\u{03C3}');
                    continue;
                }
                // Tatweel / kashida and invisible Hangul fillers carry no semantic value in keys.
                '\u{0640}' | '\u{115F}' | '\u{1160}' => continue,
                // Alif Wasla (other Alef forms decompose under NFKD + Mn strip).
                '\u{0671}' => {
                    folded.push('\u{0627}');
                    continue;
                }
                // Alef Maksura, Persian/Urdu Yeh, and Urdu Bari Yeh -> Arabic Yeh.
                '\u{0649}' | '\u{06CC}' | '\u{06D2}' => {
                    folded.push('\u{064A}');
                    continue;
                }
                // Teh Marbuta and Urdu Heh variants -> Heh.
                '\u{0629}' | '\u{06C1}' | '\u{06C3}' | '\u{06BE}' => {
                    folded.push('\u{0647}');
                    continue;
                }
                // Persian/Urdu Keheh and Swash Kaf -> Arabic Kaf.
                '\u{06A9}' | '\u{06AA}' => {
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
                // Katakana (U+30A1..=U+30F6) and iteration marks (U+30FD..=U+30FE) -> Hiragana.
                '\u{30A1}'..='\u{30F6}' | '\u{30FD}'..='\u{30FE}' => {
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
                GeneralCategory::Format => continue,
                GeneralCategory::NonspacingMark | GeneralCategory::EnclosingMark
                    if is_removable_diacritic_mark(c) =>
                {
                    continue;
                }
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

/// Canonical match key for duplicate detection, `StoreIndex`, and recommendation caching.
pub fn title_key(title: &str) -> String {
    fold_for_search(title).chars().filter(|&c| is_search_key_char(c)).collect()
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
        // Greek final sigma folds identically regardless of source casing.
        assert_eq!(title_key("ΌΜΗΡΟΣ"), title_key("όμηρος"));
        assert_eq!(title_key("ΦΩΣ"), title_key("φως"));
    }

    #[test]
    fn folds_kana_hangul_and_arabic() {
        assert_eq!(title_key("ナルト"), title_key("なると"));
        assert_eq!(title_key("ﾅﾙﾄ"), title_key("なると"));
        assert_eq!(title_key("ドラゴン"), title_key("ﾄﾞﾗｺﾞﾝ"));
        assert_eq!(title_key("ドラゴン"), title_key("どらごん"));
        assert_ne!(title_key("カキ"), title_key("ガキ"));
        // Voiced kana without precomposed Hiragana code points keep their voicing mark.
        assert_ne!(title_key("ヷ"), title_key("わ"));
        assert_ne!(title_key("ヺ"), title_key("を"));
        assert_eq!(title_key("か\u{309B}"), title_key("が"));
        assert_eq!(title_key("ヽ"), title_key("ゝ"));
        assert_ne!(title_key("ヾ"), title_key("ヽ"));

        // Precomposed NFC Hangul == decomposed NFD Hangul Jamo; invisible filler dropped.
        assert_eq!(title_key("한글"), title_key("\u{1112}\u{1161}\u{11AB}\u{1100}\u{1173}\u{11AF}"));
        assert_eq!(title_key("나 혼자만 레벨업"), title_key("나혼자만레벨업"));
        assert_eq!(title_key("한\u{3164}글"), title_key("한글"));

        // Arabic tashkeel, tatweel, alef/teh/yeh/Urdu variants, digits.
        assert_eq!(title_key("الفارس الأسود"), title_key("الفَارِسُ الأسْوَد"));
        assert_eq!(title_key("الفارسـ الاسود"), title_key("الفارس الأسود"));
        assert_eq!(title_key("مكتبة"), title_key("مكتبه"));
        assert_eq!(title_key("على"), title_key("علي"));
        assert_eq!(title_key("فصل ١٢"), title_key("فصل 12"));
        assert_eq!(title_key("فصل ۱۲"), title_key("فصل 12"));
        assert_eq!(title_key("الفارس\u{200B}الأسود"), title_key("الفارس الأسود"));
        assert_eq!(title_key("ہمارا"), title_key("همارا"));
        assert_eq!(title_key("بچے"), title_key("بچي"));
    }

    #[test]
    fn preserves_indic_and_thai_vowel_marks() {
        assert_ne!(title_key("कुरु"), title_key("कर"));
        assert_ne!(title_key("कर"), title_key("केर"));
        assert_ne!(title_key("กิน"), title_key("กัน"));
        assert_ne!(title_key("กิน"), title_key("กุน"));
    }

    #[test]
    fn fold_for_search_preserves_word_boundaries() {
        assert_eq!(fold_for_search("Café (２０２４)"), "cafe (2024)");
        assert_eq!(fold_for_search("ナルト - 疾風伝"), "なると - 疾風伝");
        assert_eq!(normalize_width_and_digits("١٠٫٥"), "10.5");
    }
}
