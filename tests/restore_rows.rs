//! PICK-004: session rows (order, the 15-row limit, details, truncation, control characters).

use ouro_terminal_picker::{
    Age, Choice, Key, MAX_VISIBLE_SESSIONS, Mode, Picker, RowDetails, Session, SessionName,
    SessionRow, SessionState, Step, parse_session_rows, session_row_text, strip_controls,
};

fn row(name: &str, state: SessionState, age_secs: Option<u64>) -> SessionRow {
    SessionRow {
        session: Session {
            name: SessionName::new(name).unwrap(),
            state,
        },
        details: RowDetails {
            age: age_secs.map(Age::from_secs),
            ..RowDetails::default()
        },
    }
}

/// `running` running sessions followed by `exited` exited ones, newest first.
fn many(running: usize, exited: usize) -> Vec<SessionRow> {
    let mut rows = Vec::new();
    for i in 0..running {
        rows.push(row(&format!("run-{i}"), SessionState::Running, Some(60)));
    }
    for i in 0..exited {
        let age = 3600 * (u64::try_from(i).unwrap() + 1);
        rows.push(row(&format!("old-{i}"), SessionState::Exited, Some(age)));
    }
    rows
}

fn names(rows: &[SessionRow]) -> Vec<&str> {
    rows.iter().map(|r| r.session.name.as_str()).collect()
}

fn has_control(text: &str) -> bool {
    text.chars().any(char::is_control)
}

// ---- order -------------------------------------------------------------------------------

#[test]
fn rows_put_running_first_in_zellij_order_then_exited_newest_first() {
    // Zellij 0.46.1 lists oldest first and mixes running and exited sessions.
    let listing = "\
old-1 [Created 5days ago] (EXITED - attach to resurrect)
alpha [Created 1h ago] 
old-2 [Created 2days 3h ago] (EXITED - attach to resurrect)
active-now [Created 10m ago] (current)
old-3 [Created 30s ago] (EXITED - attach to resurrect)
";
    let rows = parse_session_rows(listing);
    assert_eq!(
        names(&rows),
        ["alpha", "active-now", "old-3", "old-2", "old-1"]
    );
    assert_eq!(rows[0].session.state, SessionState::Running);
    assert_eq!(rows[1].session.state, SessionState::Current);
    assert_eq!(rows[2].session.state, SessionState::Exited);
    assert_eq!(rows[0].details.age, Some(Age::from_secs(3600)));
    assert_eq!(rows[2].details.age, Some(Age::from_secs(30)));
    assert_eq!(
        rows[3].details.age,
        Some(Age::from_secs(2 * 86_400 + 3 * 3600))
    );
}

#[test]
fn exited_rows_are_sorted_by_age_even_when_the_listing_is_not() {
    let listing = "\
mid [Created 2h ago] (EXITED - attach to resurrect)
newest [Created 5s ago] (EXITED - attach to resurrect)
oldest [Created 3days ago] (EXITED - attach to resurrect)
";
    assert_eq!(
        names(&parse_session_rows(listing)),
        ["newest", "mid", "oldest"]
    );
}

#[test]
fn exited_rows_without_a_readable_age_come_last_in_reverse_listing_order() {
    let listing = "\
odd-old [Created a while ago] (EXITED - attach to resurrect)
known [Created 9days ago] (EXITED - attach to resurrect)
odd-new [Created just now] (EXITED - attach to resurrect)
";
    let rows = parse_session_rows(listing);
    assert_eq!(names(&rows), ["known", "odd-new", "odd-old"]);
    assert_eq!(rows[1].details.age, None);
    assert_eq!(rows[1].details.age_text, None);
    assert_eq!(rows[2].details.age, None);
    assert_eq!(rows[2].details.age_text.as_deref(), Some("a while"));
}

#[test]
fn rows_keep_the_name_rules_of_the_session_parser() {
    let listing = "\
--evil [Created 1s ago]
good [Created 4s ago]
fine [Created 4s ago]
good [Created 5s ago] (EXITED - attach to resurrect)
No active zellij sessions found.
";
    let rows = parse_session_rows(listing);
    // `--evil` is not a valid name, and `good` is on two lines, so neither line is trusted.
    assert_eq!(names(&rows), ["fine"]);
    assert_eq!(rows[0].session.state, SessionState::Running);
    assert!(parse_session_rows("").is_empty());
}

// ---- age ---------------------------------------------------------------------------------

#[test]
fn age_parses_the_duration_format_zellij_prints() {
    assert_eq!(Age::parse_zellij("8s"), Some(Age::from_secs(8)));
    assert_eq!(Age::parse_zellij("1m 34s"), Some(Age::from_secs(94)));
    assert_eq!(
        Age::parse_zellij("10days 7h 11m 4s"),
        Some(Age::from_secs(10 * 86_400 + 7 * 3600 + 11 * 60 + 4))
    );
    assert_eq!(Age::parse_zellij("1day"), Some(Age::from_secs(86_400)));
    assert_eq!(
        Age::parse_zellij("1month 2days"),
        Some(Age::from_secs(2_630_016 + 2 * 86_400))
    );
    assert_eq!(
        Age::parse_zellij("2years"),
        Some(Age::from_secs(2 * 31_557_600))
    );
    assert_eq!(Age::parse_zellij("0s"), Some(Age::from_secs(0)));
}

#[test]
fn age_rejects_what_it_does_not_understand() {
    for bad in [
        "",
        "   ",
        "soon",
        "5 s",
        "5parsecs",
        "-3s",
        "3",
        "99999999999999999999999days",
    ] {
        assert_eq!(Age::parse_zellij(bad), None, "{bad:?}");
    }
}

#[test]
fn age_is_shown_with_its_largest_unit_only() {
    let cases = [
        (0, "0s"),
        (59, "59s"),
        (60, "1m"),
        (3599, "59m"),
        (3600, "1h"),
        (86_399, "23h"),
        (86_400, "1d"),
        (59 * 86_400, "59d"),
        (60 * 86_400, "1mo"),
        (23 * 2_630_016, "23mo"),
        (24 * 2_630_016, "2y"),
        (10 * 31_557_600, "10y"),
    ];
    for (secs, want) in cases {
        assert_eq!(Age::from_secs(secs).compact(), want, "{secs}");
    }
}

// ---- the 15-row limit and "older" --------------------------------------------------------

#[test]
fn at_most_fifteen_session_rows_are_shown_then_one_older_entry() {
    assert_eq!(MAX_VISIBLE_SESSIONS, 15);
    let picker = Picker::with_rows(many(3, 17), None);
    let lines = picker.render_lines(80, 40);
    let session_lines = lines
        .iter()
        .filter(|l| l.contains("[running]") || l.contains("[exited]"))
        .count();
    assert_eq!(session_lines, 15, "{lines:?}");
    assert!(lines.iter().any(|l| l.contains("old-11")), "{lines:?}");
    assert!(!lines.iter().any(|l| l.contains("old-12")), "{lines:?}");
    let older = lines.iter().position(|l| l.contains("Older (5 more)"));
    let new = lines.iter().position(|l| l.contains("New session"));
    let shell = lines.iter().position(|l| l.contains("Plain shell"));
    assert!(older.is_some(), "{lines:?}");
    assert!(older < new && new < shell, "{lines:?}");
}

#[test]
fn no_older_entry_at_exactly_fifteen_and_one_more_at_sixteen() {
    let exact = Picker::with_rows(many(0, 15), None).render_lines(80, 40);
    assert!(!exact.iter().any(|l| l.contains("Older")), "{exact:?}");

    let sixteen = Picker::with_rows(many(0, 16), None).render_lines(80, 40);
    assert!(
        sixteen.iter().any(|l| l.contains("Older (1 more)")),
        "{sixteen:?}"
    );
    assert!(!sixteen.iter().any(|l| l.contains("old-15")), "{sixteen:?}");
}

#[test]
fn enter_on_older_reveals_the_rest_and_keeps_the_place() {
    let mut picker = Picker::with_rows(many(3, 17), None);
    for _ in 0..15 {
        assert_eq!(picker.handle(Key::Down), Step::Continue);
    }
    assert_eq!(picker.selected(), 15);
    assert!(!picker.is_expanded());
    assert_eq!(picker.handle(Key::Enter), Step::Continue);
    assert!(picker.is_expanded());
    assert_eq!(picker.mode(), Mode::List);
    assert_eq!(picker.selected(), 15);

    let lines = picker.render_lines(80, 40);
    assert!(!lines.iter().any(|l| l.contains("Older")), "{lines:?}");
    assert!(lines.iter().any(|l| l.contains("old-16")), "{lines:?}");
    // The selection now sits on the first session that was hidden.
    assert_eq!(
        picker.handle(Key::Enter),
        Step::Done(Choice::Attach(SessionName::new("old-12").unwrap()))
    );
}

#[test]
fn hidden_sessions_cannot_be_opened_before_older_is_used() {
    let mut picker = Picker::with_rows(many(3, 17), None);
    for _ in 0..14 {
        picker.handle(Key::Down);
    }
    assert_eq!(
        picker.handle(Key::Enter),
        Step::Done(Choice::Attach(SessionName::new("old-11").unwrap()))
    );
}

#[test]
fn new_session_and_plain_shell_stay_reachable_with_a_long_list() {
    // By shortcut.
    let mut by_key = Picker::with_rows(many(3, 17), None);
    assert_eq!(by_key.handle(Key::Char('n')), Step::Continue);
    assert_eq!(by_key.mode(), Mode::NamePrompt);
    assert_eq!(by_key.selected(), 16);
    assert_eq!(by_key.handle(Key::Enter), Step::Done(Choice::Create(None)));
    let mut by_s = Picker::with_rows(many(3, 17), None);
    assert_eq!(by_s.handle(Key::Char('s')), Step::Done(Choice::Shell));

    // By moving down: 15 sessions, "older", New session, Plain shell.
    let mut walk = Picker::with_rows(many(3, 17), None);
    for _ in 0..40 {
        walk.handle(Key::Down);
    }
    assert_eq!(walk.selected(), 17);
    assert_eq!(walk.handle(Key::Enter), Step::Done(Choice::Shell));
    let mut walk_new = Picker::with_rows(many(3, 17), None);
    for _ in 0..16 {
        walk_new.handle(Key::Down);
    }
    assert_eq!(walk_new.handle(Key::Enter), Step::Continue);
    assert_eq!(walk_new.mode(), Mode::NamePrompt);

    // And at the smallest supported size the selected entry is on screen.
    let mut small = Picker::with_rows(many(3, 17), None);
    for _ in 0..16 {
        small.handle(Key::Down);
    }
    let lines = small.render_lines(20, 5);
    assert!(lines.len() <= 5, "{lines:?}");
    assert!(
        lines.iter().any(|l| l.starts_with("> New session")),
        "{lines:?}"
    );
}

// ---- row text and truncation -------------------------------------------------------------

fn detailed() -> RowDetails {
    RowDetails {
        age: Some(Age::from_secs(10 * 86_400)),
        age_text: None,
        tabs: Some(3),
        directory: Some("/srv/demo/work/proj-a".to_owned()),
    }
}

#[test]
fn a_row_shows_name_state_age_tab_count_and_directory_when_it_fits() {
    assert_eq!(
        session_row_text("> ", "work", "[exited]", &detailed(), 80),
        "> work [exited] 10d 3 tabs /srv/demo/work/proj-a"
    );
    let one_tab = RowDetails {
        tabs: Some(1),
        ..detailed()
    };
    assert_eq!(
        session_row_text("  ", "work", "[running]", &one_tab, 80),
        "  work [running] 10d 1 tab /srv/demo/work/proj-a"
    );
}

#[test]
fn a_row_falls_back_to_name_and_age() {
    let only_age = RowDetails {
        age: Some(Age::from_secs(94)),
        ..RowDetails::default()
    };
    assert_eq!(
        session_row_text("  ", "work", "[exited]", &only_age, 80),
        "  work [exited] 1m"
    );
    let raw_age = RowDetails {
        age_text: Some("a while".to_owned()),
        ..RowDetails::default()
    };
    assert_eq!(
        session_row_text("  ", "work", "[exited]", &raw_age, 80),
        "  work [exited] a while"
    );
    assert_eq!(
        session_row_text("  ", "work", "[exited]", &RowDetails::default(), 80),
        "  work [exited]"
    );
}

#[test]
fn truncation_drops_directory_then_tab_count_then_age_and_never_the_state() {
    let d = detailed();
    // Full text is 48 characters.
    assert_eq!(
        session_row_text("> ", "work", "[exited]", &d, 48),
        "> work [exited] 10d 3 tabs /srv/demo/work/proj-a"
    );
    // One short: the directory keeps its end behind a '<' cut marker.
    assert_eq!(
        session_row_text("> ", "work", "[exited]", &d, 47),
        "> work [exited] 10d 3 tabs <rv/demo/work/proj-a"
    );
    // 8 characters is the least a cut directory may take: 26 + 1 + 8 = 35.
    assert_eq!(
        session_row_text("> ", "work", "[exited]", &d, 35),
        "> work [exited] 10d 3 tabs </proj-a"
    );
    assert_eq!(
        session_row_text("> ", "work", "[exited]", &d, 34),
        "> work [exited] 10d 3 tabs"
    );
    assert_eq!(
        session_row_text("> ", "work", "[exited]", &d, 26),
        "> work [exited] 10d 3 tabs"
    );
    assert_eq!(
        session_row_text("> ", "work", "[exited]", &d, 25),
        "> work [exited] 10d"
    );
    // The smallest supported width.
    assert_eq!(
        session_row_text("> ", "work", "[exited]", &d, 20),
        "> work [exited] 10d"
    );
    assert_eq!(
        session_row_text("> ", "work", "[exited]", &d, 18),
        "> work [exited]"
    );
    // Narrower than name and state: cut with the '~' marker the picker already uses.
    assert_eq!(
        session_row_text("> ", "work", "[exited]", &d, 10),
        "> work [e~"
    );
}

#[test]
fn every_line_fits_twenty_by_five_with_full_details() {
    let mut rows = many(2, 3);
    for r in &mut rows {
        r.details.tabs = Some(12);
        r.details.directory = Some("/srv/demo/work/a-rather-long-directory-name".to_owned());
    }
    rows.push(SessionRow {
        session: Session {
            name: SessionName::new(&"n".repeat(64)).unwrap(),
            state: SessionState::Exited,
        },
        details: detailed(),
    });
    let mut picker = Picker::with_rows(rows, None);
    for step in 0..9 {
        let lines = picker.render_lines(20, 5);
        assert!(!lines.is_empty() && lines.len() <= 5, "{step}: {lines:?}");
        for line in &lines {
            assert!(line.chars().count() <= 20, "{step}: {line:?}");
            assert!(!has_control(line), "{step}: {line:?}");
        }
        assert!(
            lines.iter().any(|l| l.starts_with("> ")),
            "{step}: the selected entry must be on screen: {lines:?}"
        );
        picker.handle(Key::Down);
    }
    let first = Picker::with_rows(many(2, 3), None).render_lines(20, 5);
    assert!(
        first.contains(&"> run-0 [running] 1m".to_owned()),
        "{first:?}"
    );
}

// ---- control characters ------------------------------------------------------------------

#[test]
fn strip_controls_removes_escape_sequences_and_control_characters() {
    assert_eq!(strip_controls("plain text é 日本"), "plain text é 日本");
    assert_eq!(strip_controls("\x1b[31mred\x1b[0m"), "red");
    assert_eq!(strip_controls("\x1b]0;title\x07after"), "after");
    assert_eq!(strip_controls("\x1b]8;;http://x\x1b\\link"), "link");
    assert_eq!(strip_controls("a\x07b\rc\nd\te\x00f\x7fg"), "abcdefg");
    assert_eq!(strip_controls("c1\u{9b}31m\u{85}x"), "c131mx");
    assert_eq!(strip_controls("tail\x1b"), "tail");
    // Characters that reorder or hide text on screen.
    assert_eq!(
        strip_controls("a\u{202e}b\u{2066}c\u{200b}d\u{feff}e"),
        "abcde"
    );
}

#[test]
fn strings_from_zellij_never_reach_the_screen_with_control_characters() {
    let hostile = "\x1b[2J\x1b[H\x1b]0;owned\x07/srv/\x1b[31mdemo\r\n\x07\u{9b}K\u{202e}";
    let rows = vec![SessionRow {
        session: Session {
            name: SessionName::new("work").unwrap(),
            state: SessionState::Exited,
        },
        details: RowDetails {
            age: None,
            age_text: Some("1\x1b[5mh\x07".to_owned()),
            tabs: Some(2),
            directory: Some(hostile.to_owned()),
        },
    }];
    let picker = Picker::with_rows(rows, Some("bad\x1b[41m socket\r\x07\n".to_owned()));
    for (w, h) in [(120, 30), (40, 10), (20, 5)] {
        let lines = picker.render_lines(w, h);
        for line in &lines {
            assert!(!has_control(line), "{w}x{h}: {line:?}");
            assert!(!line.contains('\u{202e}'), "{w}x{h}: {line:?}");
        }
    }
    let wide = picker.render_lines(120, 30).join("\n");
    assert!(
        wide.contains("work [exited] 1h 2 tabs /srv/demoK"),
        "{wide}"
    );
    assert!(
        wide.contains("Could not list Zellij sessions: bad socket"),
        "{wide}"
    );
}

#[test]
fn the_age_text_of_a_listing_is_cleaned_before_it_is_kept() {
    // Direction marks are not control characters, so the line still names its session; they
    // are removed from the age text the row keeps.
    let listing = "work [Created some\u{202e} \u{200b}time ago] (EXITED - attach to resurrect)\n";
    let rows = parse_session_rows(listing);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].details.age_text.as_deref(), Some("some time"));
}

#[test]
fn a_line_with_a_control_character_in_its_age_text_gives_no_row() {
    // The listing is read raw: a line that holds a control character is not trusted at all.
    let listing = "work [Created some\x07 \x1b[1mtime ago] (EXITED - attach to resurrect)\n";
    assert!(parse_session_rows(listing).is_empty());
}
