//! PICK-004: one property of both listing parsers, checked on many generated listings.
//!
//! Every session the picker reports is named by exactly one complete line of the raw listing
//! that holds no control character: the name is the whole text before the last ` [Created `
//! of that line, and the state is the one that line shows. A row can then never stand for a
//! session whose real name is different.

use ouro_terminal_picker::{SessionState, parse_session_rows, parse_sessions};

const MARK: &str = " [Created ";

/// A small deterministic generator (xorshift64*), so a failure can be reproduced.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    fn below(&mut self, bound: usize) -> usize {
        usize::try_from(self.next() % u64::try_from(bound).unwrap()).unwrap()
    }

    fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
        items[self.below(items.len())]
    }
}

/// Parts of names Zellij accepts: valid text, and what the picker must not be fooled by.
const NAME_PARTS: &[&str] = &[
    "notes",
    "work",
    "a",
    "x.y",
    "no",
    "tes",
    "foo",
    "foo",
    "notes",
    " ",
    "\x1b[0m",
    "\x1b]0;t\x07",
    "\x1b",
    "\r",
    "\n",
    "\n",
    "\t",
    "\u{85}",
    "\u{e9}",
    " [Created ",
    " [Created 1s ago] ",
    " [Created 2h ago] (EXITED - attach to resurrect)",
    " (current)",
    " (EXITED - attach to resurrect)",
];

const TAILS: &[&str] = &[
    "",
    "(current)",
    "(EXITED - attach to resurrect)",
    "",
    "(EXITED - attach to resurrect)",
];

/// A listing as Zellij prints it: for each session its name as it is, then the text Zellij
/// appends, then a line feed.
fn zellij_like(rng: &mut Rng) -> String {
    let mut listing = String::new();
    for _ in 0..rng.below(6) + 1 {
        for _ in 0..rng.below(3) + 1 {
            listing.push_str(rng.pick(NAME_PARTS));
        }
        listing.push_str(&format!(
            "{MARK}{}s ago] {}\n",
            rng.below(90),
            rng.pick(TAILS)
        ));
    }
    listing
}

/// Any text at all made of the same parts.
fn arbitrary(rng: &mut Rng) -> String {
    (0..rng.below(14))
        .map(|_| rng.pick(NAME_PARTS))
        .collect::<String>()
}

/// The states shown by the complete lines of `listing` without a control character whose text
/// before the last marker is exactly `name`.
fn clean_lines_naming(listing: &str, name: &str) -> Vec<SessionState> {
    listing
        .split('\n')
        .filter(|line| !line.chars().any(char::is_control))
        .filter_map(|line| line.rsplit_once(MARK))
        .filter(|(before, _)| *before == name)
        .map(|(_, rest)| {
            if rest.contains("(EXITED") {
                SessionState::Exited
            } else if rest.contains("(current)") {
                SessionState::Current
            } else {
                SessionState::Running
            }
        })
        .collect()
}

#[test]
fn every_reported_session_is_named_by_exactly_one_clean_complete_line() {
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    let mut reported = 0_usize;
    let mut listings_with_a_skipped_line = 0_usize;
    for case in 0..20_000 {
        let listing = if case % 4 == 3 {
            arbitrary(&mut rng)
        } else {
            zellij_like(&mut rng)
        };
        let rows = parse_session_rows(&listing);
        let sessions = parse_sessions(&listing);

        let mut from_rows: Vec<_> = rows
            .iter()
            .map(|r| (r.session.name.as_str(), r.session.state))
            .collect();
        let mut from_sessions: Vec<_> = sessions
            .iter()
            .map(|s| (s.name.as_str(), s.state))
            .collect();
        from_rows.sort_by_key(|(name, _)| *name);
        from_sessions.sort_by_key(|(name, _)| *name);
        assert_eq!(from_rows, from_sessions, "case {case}: {listing:?}");

        for (name, state) in &from_rows {
            assert_eq!(
                clean_lines_naming(&listing, name),
                [*state],
                "case {case}: {name:?} in {listing:?}"
            );
        }
        reported += from_rows.len();
        if listing.matches(MARK).count() > from_rows.len() {
            listings_with_a_skipped_line += 1;
        }
    }
    // The generator must exercise both outcomes, or the property proves nothing.
    assert!(reported > 2_000, "{reported}");
    assert!(
        listings_with_a_skipped_line > 2_000,
        "{listings_with_a_skipped_line}"
    );
}
