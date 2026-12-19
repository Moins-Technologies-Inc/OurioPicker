//! PICK-004: the text of a session row counted in terminal columns, and cleaned by the
//! function that builds it.

use ouro_terminal_picker::{
    Picker, RowDetails, Session, SessionName, SessionRow, SessionState, session_row_text,
};

/// Columns of a text whose only non-ASCII characters are wide ones (two columns each). The
/// tests below use only such texts, so this count does not depend on the crate's own table.
fn columns(text: &str) -> usize {
    text.chars()
        .map(|ch| if ch.is_ascii() { 1 } else { 2 })
        .sum()
}

/// 10 ASCII characters and 10 wide ones: 20 characters, 30 columns.
const WIDE_DIRECTORY: &str = "/srv/demo/日本語のディレクトリ";

fn wide() -> RowDetails {
    RowDetails {
        age: Some(ouro_terminal_picker::Age::from_secs(10 * 86_400)),
        age_text: None,
        tabs: Some(3),
        directory: Some(WIDE_DIRECTORY.to_owned()),
    }
}

#[test]
fn a_directory_with_wide_characters_is_measured_in_columns() {
    let d = wide();
    // Name, state, age and tab count take 26 columns; the directory 30 more, after a space.
    assert_eq!(
        session_row_text("> ", "work", "[exited]", &d, 57),
        "> work [exited] 10d 3 tabs /srv/demo/日本語のディレクトリ"
    );
    // One column short: cut on the left, 28 columns kept behind the `<`.
    assert_eq!(
        session_row_text("> ", "work", "[exited]", &d, 56),
        "> work [exited] 10d 3 tabs <rv/demo/日本語のディレクトリ"
    );
    // 40 columns: 12 are left for the directory behind the `<`, which is six wide characters.
    assert_eq!(
        session_row_text("> ", "work", "[exited]", &d, 40),
        "> work [exited] 10d 3 tabs <ディレクトリ"
    );
    // 39 columns: 11 are left, and a wide character is never cut in half.
    assert_eq!(
        session_row_text("> ", "work", "[exited]", &d, 39),
        "> work [exited] 10d 3 tabs <ィレクトリ"
    );
    // 35 columns leave 8 for the directory (the least it may take): `<` and three wide ones.
    assert_eq!(
        session_row_text("> ", "work", "[exited]", &d, 35),
        "> work [exited] 10d 3 tabs <クトリ"
    );
    assert_eq!(
        session_row_text("> ", "work", "[exited]", &d, 34),
        "> work [exited] 10d 3 tabs"
    );
}

#[test]
fn a_row_never_takes_more_columns_than_the_width() {
    let details = [
        wide(),
        RowDetails {
            directory: Some("~/写真/2026/🎉🎉🎉/旅行".to_owned()),
            ..wide()
        },
        RowDetails {
            age: None,
            age_text: Some("しばらく前".to_owned()),
            ..wide()
        },
        RowDetails {
            directory: Some("한국어/디렉터리/이름".to_owned()),
            tabs: None,
            ..wide()
        },
    ];
    for d in &details {
        for width in 0..=90 {
            let text = session_row_text("> ", "work", "[exited]", d, width);
            assert!(
                columns(&text) <= width.max(1),
                "width {width}: {text:?} takes {} columns",
                columns(&text)
            );
        }
        // Name and state are never dropped once they fit.
        assert!(session_row_text("> ", "work", "[exited]", d, 15).starts_with("> work [exited]"));
    }
}

#[test]
fn an_age_text_with_wide_characters_is_dropped_when_it_does_not_fit() {
    let d = RowDetails {
        age: None,
        age_text: Some("しばらく前".to_owned()),
        tabs: None,
        directory: None,
    };
    // "> work [exited]" is 15 columns; the age text takes 10 more after a space.
    assert_eq!(
        session_row_text("> ", "work", "[exited]", &d, 26),
        "> work [exited] しばらく前"
    );
    assert_eq!(
        session_row_text("> ", "work", "[exited]", &d, 25),
        "> work [exited]"
    );
}

#[test]
fn every_line_of_the_picker_fits_its_width_in_columns() {
    let rows = vec![SessionRow {
        session: Session {
            name: SessionName::new("work").unwrap(),
            state: SessionState::Exited,
        },
        details: wide(),
    }];
    // The list error is text from Zellij too, and is cut with the `~` marker.
    let picker = Picker::with_rows(rows, Some("接続に失敗しました".repeat(8)));
    for (w, h) in [(20_u16, 5_u16), (21, 5), (40, 10), (41, 10), (80, 24)] {
        for line in picker.render_lines(w, h) {
            assert!(
                columns(&line) <= usize::from(w),
                "{w}x{h}: {line:?} takes {} columns",
                columns(&line)
            );
        }
    }
    let lines = picker.render_lines(40, 10);
    // 32 columns of ASCII, then three wide characters (6 columns), then `~`: 39 of 40 columns,
    // because a fourth wide character would not fit before the marker.
    assert_eq!(lines[1], "Could not list Zellij sessions: 接続に~");
    let lines = picker.render_lines(41, 10);
    assert_eq!(lines[1], "Could not list Zellij sessions: 接続に失~");
}

#[test]
fn session_row_text_cleans_hostile_details_itself() {
    // The function is public and documented to clean what it is given, whatever the caller
    // did before: no escape sequence, control character or direction mark may come out of it.
    let details = RowDetails {
        age: None,
        age_text: Some("1\x1b[5mh\x07".to_owned()),
        tabs: Some(2),
        directory: Some(
            "\x1b[2J\x1b[H\x1b]0;owned\x07/srv/\x1b[31mdemo\r\n\x07\u{9b}K\u{202e}".to_owned(),
        ),
    };
    assert_eq!(
        session_row_text("> ", "work", "[exited]", &details, 200),
        "> work [exited] 1h 2 tabs /srv/demoK"
    );
    for width in [200, 36, 35, 34, 30, 20] {
        let text = session_row_text("> ", "work", "[exited]", &details, width);
        assert!(
            !text.chars().any(char::is_control) && !text.contains('\u{202e}'),
            "width {width}: {text:?}"
        );
    }
    // Cut on the left, the directory is still the cleaned one.
    assert_eq!(
        session_row_text("> ", "work", "[exited]", &details, 35),
        "> work [exited] 1h 2 tabs <rv/demoK"
    );
}
