//! Width of text in terminal columns.
//!
//! A terminal draws most characters in one column and East Asian wide and full-width
//! characters and emoji in two. A row that is measured in characters therefore wraps into the
//! next line as soon as it holds such characters. The picker measures in columns, with the
//! table below.
//!
//! The table is coarse on purpose: it lists whole Unicode blocks that hold wide characters, so
//! it also counts some narrow characters of those blocks as two columns, and every character
//! outside it as one (combining marks included, which take none). Both errors make a row
//! shorter than it could be, never longer than the terminal. A terminal that draws a character
//! outside the table in two columns can still wrap a row that holds it.

/// Inclusive ranges of code points that count as two columns, in ascending order.
const WIDE_RANGES: &[(u32, u32)] = &[
    (0x1100, 0x115F),   // Hangul Jamo, leading consonants
    (0x2300, 0x23FF),   // Miscellaneous Technical (watch, hourglass, media symbols)
    (0x25A0, 0x27BF),   // Geometric Shapes, Miscellaneous Symbols, Dingbats
    (0x2B00, 0x2BFF),   // Miscellaneous Symbols and Arrows (stars, large squares)
    (0x2E80, 0xA4CF),   // CJK radicals, kana, CJK ideographs, Yi
    (0xA960, 0xA97F),   // Hangul Jamo Extended-A
    (0xAC00, 0xD7A3),   // Hangul syllables
    (0xF900, 0xFAFF),   // CJK compatibility ideographs
    (0xFE10, 0xFE19),   // vertical forms
    (0xFE30, 0xFE6F),   // CJK compatibility forms, small form variants
    (0xFF00, 0xFF60),   // full-width forms
    (0xFFE0, 0xFFE6),   // full-width signs
    (0x16FE0, 0x1B2FF), // Tangut, Khitan, Nushu, kana supplements
    (0x1D300, 0x1D37F), // Tai Xuan Jing symbols, counting rods
    (0x1F000, 0x1FAFF), // Mahjong tiles to Symbols and Pictographs Extended-A (emoji)
    (0x20000, 0x3FFFD), // CJK ideographs, extensions B and later
];

/// Columns one character takes: 2 for a character of [`WIDE_RANGES`], else 1.
pub(crate) fn char_width(ch: char) -> usize {
    let code = u32::from(ch);
    let wide = code >= 0x1100
        && WIDE_RANGES
            .iter()
            .any(|&(first, last)| (first..=last).contains(&code));
    if wide { 2 } else { 1 }
}

/// Columns `text` takes.
pub(crate) fn display_width(text: &str) -> usize {
    text.chars().map(char_width).sum()
}

/// The longest start of `text` that takes at most `columns` columns.
pub(crate) fn head_within(text: &str, columns: usize) -> &str {
    let mut used = 0;
    for (index, ch) in text.char_indices() {
        used += char_width(ch);
        if used > columns {
            return text.get(..index).unwrap_or("");
        }
    }
    text
}

/// The longest end of `text` that takes at most `columns` columns.
pub(crate) fn tail_within(text: &str, columns: usize) -> &str {
    let mut used = 0;
    let mut start = text.len();
    for (index, ch) in text.char_indices().rev() {
        used += char_width(ch);
        if used > columns {
            break;
        }
        start = index;
    }
    text.get(start..).unwrap_or("")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ascii_and_latin_text_takes_one_column_per_character() {
        assert_eq!(display_width(""), 0);
        assert_eq!(display_width("~/code/app v2"), 13);
        assert_eq!(
            display_width("caf\u{e9} \u{fc}ber \u{3b1}\u{3b2} \u{416}"),
            14
        );
    }

    #[test]
    fn wide_characters_take_two_columns() {
        for (text, columns) in [
            ("\u{65e5}\u{672c}\u{8a9e}", 6),         // CJK ideographs
            ("\u{3053}\u{3093}\u{30c7}\u{30a3}", 8), // hiragana and katakana
            ("\u{d55c}\u{ad6d}\u{c5b4}", 6),         // Hangul syllables
            ("\u{ff21}\u{ff10}", 4),                 // full-width letter and digit
            ("\u{1f389}\u{1f600}", 4),               // emoji
            ("\u{20000}", 2),                        // CJK extension B
            ("a\u{65e5}b", 4),
        ] {
            assert_eq!(display_width(text), columns, "{text:?}");
        }
    }

    #[test]
    fn the_table_is_sorted_and_its_ranges_do_not_overlap() {
        for pair in WIDE_RANGES.windows(2) {
            assert!(pair[0].1 < pair[1].0, "{pair:x?}");
        }
        for &(first, last) in WIDE_RANGES {
            assert!(first <= last);
            // The code points next to a range are narrow (surrogates are not characters).
            for outside in [first - 1, last + 1] {
                if let Some(ch) = char::from_u32(outside) {
                    assert_eq!(char_width(ch), 1, "U+{outside:04X}");
                }
            }
            for inside in [first, last] {
                if let Some(ch) = char::from_u32(inside) {
                    assert_eq!(char_width(ch), 2, "U+{inside:04X}");
                }
            }
        }
    }

    #[test]
    fn head_and_tail_never_split_a_wide_character() {
        let text = "ab\u{65e5}\u{672c}cd";
        assert_eq!(head_within(text, 0), "");
        assert_eq!(head_within(text, 2), "ab");
        assert_eq!(head_within(text, 3), "ab");
        assert_eq!(head_within(text, 4), "ab\u{65e5}");
        assert_eq!(head_within(text, 8), text);
        assert_eq!(head_within(text, 99), text);
        assert_eq!(tail_within(text, 0), "");
        assert_eq!(tail_within(text, 2), "cd");
        assert_eq!(tail_within(text, 3), "cd");
        assert_eq!(tail_within(text, 4), "\u{672c}cd");
        assert_eq!(tail_within(text, 8), text);
        assert_eq!(tail_within(text, 99), text);
    }
}
