//! PICK-004: `--new-when-empty` asks whether the listing is blank, not whether it gave rows.
//!
//! A session whose line the picker skips (a name with a space, an escape sequence, a line
//! break) is still a session: starting a new one without the picker is for no session at all.

use ouro_terminal_picker::{listing_is_blank, parse_session_rows};

#[test]
fn a_listing_is_blank_only_when_it_holds_no_text() {
    for blank in ["", "\n", "  \n\n", "\r\n"] {
        assert!(listing_is_blank(blank), "{blank:?}");
    }
    for listing in [
        "notes old [Created 1s ago] \n",
        "no\x1b[0mtes [Created 1s ago] \n",
        "x\n",
        "\n [Created 1s ago] \n",
        "work [Created 1s ago] \n",
    ] {
        assert!(!listing_is_blank(listing), "{listing:?}");
        // Every one of these but the last gives no row: no row does not mean no session.
    }
    assert!(parse_session_rows("notes old [Created 1s ago] \n").is_empty());
}
