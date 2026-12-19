//! PICK-004: reading tab count and directory from Zellij's saved session files.
//!
//! The fixtures under `tests/fixtures/cache` were written by Zellij 0.46.1 for disposable
//! sessions in a private socket and cache directory; their paths are placeholders.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use ouro_terminal_picker::{
    Age, KdlFieldError, MetadataError, Picker, SessionDetails, SessionName, attach_details,
    display_directory, load_session_details, parse_session_rows, read_layout_fields,
    read_metadata_fields, read_session_details, session_info_dir, zellij_cache_dir,
};
use tempfile::TempDir;

const ALPHA: &str = "dc4edbcbbecc";
const BETA: &str = "a4061d21224d";
const WEIRD: &str = "4e3716c17c81";

fn fixture_cache() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/cache")
}

fn fixture_info() -> PathBuf {
    fixture_cache().join("zellij/contract_version_1/session_info")
}

fn fixture(id: &str, file: &str) -> String {
    fs::read_to_string(fixture_info().join(id).join(file)).unwrap()
}

fn name(raw: &str) -> SessionName {
    SessionName::new(raw).unwrap()
}

/// A private `session_info` directory with one folder per `(id, metadata, layout)`.
fn info_with(folders: &[(&str, Option<&str>, Option<&str>)]) -> (TempDir, PathBuf) {
    let dir = TempDir::new().unwrap();
    let info = dir.path().join("zellij/contract_version_1/session_info");
    fs::create_dir_all(&info).unwrap();
    for (id, metadata, layout) in folders {
        let folder = info.join(id);
        fs::create_dir(&folder).unwrap();
        if let Some(text) = metadata {
            fs::write(folder.join("session-metadata.kdl"), text).unwrap();
        }
        if let Some(text) = layout {
            fs::write(folder.join("session-layout.kdl"), text).unwrap();
        }
    }
    (dir, info)
}

// ---- the two files -----------------------------------------------------------------------

#[test]
fn metadata_file_gives_the_session_name_and_its_tab_count() {
    let alpha = read_metadata_fields(&fixture(ALPHA, "session-metadata.kdl")).unwrap();
    assert_eq!(alpha.name.as_deref(), Some("t4-alpha"));
    assert_eq!(alpha.tabs, Some(3));
    let beta = read_metadata_fields(&fixture(BETA, "session-metadata.kdl")).unwrap();
    assert_eq!(beta.name.as_deref(), Some("t4-beta"));
    assert_eq!(beta.tabs, Some(1));
}

#[test]
fn layout_file_gives_the_directory_and_counts_only_real_tabs() {
    // The saved layout also holds `tab` nodes inside its swap layouts; they are not tabs.
    let alpha = read_layout_fields(&fixture(ALPHA, "session-layout.kdl")).unwrap();
    assert_eq!(alpha.cwd.as_deref(), Some("/srv/demo/work"));
    assert_eq!(alpha.tabs, Some(3));
    let weird = read_layout_fields(&fixture(WEIRD, "session-layout.kdl")).unwrap();
    assert_eq!(weird.cwd.as_deref(), Some("/srv/demo/work/we\"ird\\dir é"));
    assert_eq!(weird.tabs, Some(1));
}

#[test]
fn the_reader_understands_strings_comments_and_properties() {
    let text = "// a comment with { a brace\n\
                name \"a \\\"quoted\\\" \\\\ name { } ; \\u{e9}\\n\" /* block { */\n\
                tabs {\n    tab { name \"tab {\" }\n    tab; tab\n    other \"tab\"\n}\n\
                tab { position 9 }\n";
    let fields = read_metadata_fields(text).unwrap();
    assert_eq!(
        fields.name.as_deref(),
        Some("a \"quoted\" \\ name { } ; é\n")
    );
    assert_eq!(fields.tabs, Some(3));

    let layout = "layout {\n    tab name=\"cwd\" cwd=\"/not/this\" {\n        cwd \"/nor/this\"\n    }\n    \
                  cwd \"/srv/x\"\n    \"tab\" focus=true\n}\ncwd \"/outside\"\n";
    let fields = read_layout_fields(layout).unwrap();
    assert_eq!(fields.cwd.as_deref(), Some("/srv/x"));
    assert_eq!(fields.tabs, Some(2));
}

#[test]
fn missing_fields_are_absent_not_errors() {
    let fields = read_metadata_fields("connected_clients 0\n").unwrap();
    assert_eq!((fields.name, fields.tabs), (None, None));
    let fields = read_metadata_fields("name 12\ntabs {\n}\n").unwrap();
    assert_eq!((fields.name, fields.tabs), (None, Some(0)));
    let fields = read_layout_fields("layout {\n    pane\n}\n").unwrap();
    assert_eq!((fields.cwd, fields.tabs), (None, Some(0)));
    let fields = read_layout_fields("").unwrap();
    assert_eq!((fields.cwd, fields.tabs), (None, None));
}

#[test]
fn malformed_text_is_an_error() {
    let metadata = fixture(ALPHA, "session-metadata.kdl");
    let cut_in_string = &metadata[..metadata.find("t4-alpha").unwrap() + 3];
    assert_eq!(
        read_metadata_fields(cut_in_string),
        Err(KdlFieldError::UnterminatedString)
    );
    let cut_in_block = &metadata[..metadata.find("panes {").unwrap() + 7];
    assert_eq!(
        read_metadata_fields(cut_in_block),
        Err(KdlFieldError::UnbalancedBraces)
    );
    assert_eq!(
        read_metadata_fields("name \"x\"\n}\n"),
        Err(KdlFieldError::UnbalancedBraces)
    );
    assert_eq!(
        read_metadata_fields("name \"bad \\q escape\"\n"),
        Err(KdlFieldError::InvalidEscape)
    );
    assert_eq!(
        read_metadata_fields("/* never closed\nname \"x\"\n"),
        Err(KdlFieldError::UnsupportedSyntax)
    );
    for unsupported in [
        "name r#\"raw\"#\n",
        "/-name \"x\"\n",
        "(type)name \"x\"\n",
        "name \\\n \"x\"\n",
    ] {
        assert_eq!(
            read_metadata_fields(unsupported),
            Err(KdlFieldError::UnsupportedSyntax),
            "{unsupported:?}"
        );
    }
    let deep = "a {\n".repeat(200);
    assert_eq!(read_layout_fields(&deep), Err(KdlFieldError::TooDeep));
}

// ---- the session_info directory ----------------------------------------------------------

#[test]
fn details_come_from_the_fixture_cache() {
    let info = session_info_dir(&fixture_cache().join("zellij")).unwrap();
    assert_eq!(info, fixture_info());
    let details = read_session_details(&info).unwrap();
    assert_eq!(
        details.get(&name("t4-alpha")),
        Some(&SessionDetails {
            tabs: Some(3),
            directory: Some("/srv/demo/work".to_owned()),
        })
    );
    // Running, never saved yet: a tab count and no directory.
    assert_eq!(
        details.get(&name("t4-beta")),
        Some(&SessionDetails {
            tabs: Some(1),
            directory: None,
        })
    );
    // A session that ended cleanly keeps only its layout, which does not hold its name: its
    // folder cannot be matched, so it gets no details (name and age only).
    assert_eq!(details.len(), 2);
}

#[test]
fn a_folder_that_cannot_be_read_is_skipped_and_the_others_still_count() {
    let good = fixture(BETA, "session-metadata.kdl");
    let layout = fixture(WEIRD, "session-layout.kdl");
    let big = format!("name \"big\"\n// {}\n", "x".repeat(2 * 1024 * 1024));
    let (_dir, info) = info_with(&[
        (
            "aaaaaaaaaaaa",
            Some(&good),
            Some("layout {\n    cwd \"/srv/ok\"\n"),
        ),
        ("bbbbbbbbbbbb", Some("name \"cut"), Some(&layout)),
        ("cccccccccccc", Some("name \"../evil\"\ntabs {\n}\n"), None),
        ("dddddddddddd", None, None),
        ("eeeeeeeeeeee", Some("tabs {\n    tab\n}\n"), Some(&layout)),
        ("ffffffffffff", Some(&big), None),
        ("gggggggggggg", None, None),
        (
            "hhhhhhhhhhhh",
            Some("name \"empty-tabs\"\ntabs {\n}\n"),
            None,
        ),
    ]);
    fs::write(info.join("not-a-folder"), "name \"file\"\n").unwrap();
    fs::write(
        info.join("gggggggggggg/session-metadata.kdl"),
        [0xff, 0xfe, b'\n'],
    )
    .unwrap();

    let details = read_session_details(&info).unwrap();
    // Malformed layout next to good metadata: the tab count stays, the directory is absent.
    assert_eq!(
        details.get(&name("t4-beta")),
        Some(&SessionDetails {
            tabs: Some(1),
            directory: None,
        })
    );
    // A tab count of zero is not shown: such a session has no details worth a row.
    assert_eq!(
        details.get(&name("empty-tabs")),
        Some(&SessionDetails {
            tabs: None,
            directory: None,
        })
    );
    assert_eq!(details.len(), 2, "{details:?}");
}

#[test]
fn the_layout_supplies_the_tab_count_when_the_metadata_has_none() {
    let layout = fixture(ALPHA, "session-layout.kdl");
    let (_dir, info) = info_with(&[("aaaaaaaaaaaa", Some("name \"solo\"\n"), Some(&layout))]);
    let details = read_session_details(&info).unwrap();
    assert_eq!(
        details.get(&name("solo")),
        Some(&SessionDetails {
            tabs: Some(3),
            directory: Some("/srv/demo/work".to_owned()),
        })
    );
}

#[test]
fn two_folders_with_one_name_give_no_details_for_that_name() {
    let beta = fixture(BETA, "session-metadata.kdl");
    let alpha = fixture(ALPHA, "session-metadata.kdl");
    let (_dir, info) = info_with(&[
        ("aaaaaaaaaaaa", Some(&beta), None),
        ("bbbbbbbbbbbb", Some(&beta), None),
        ("cccccccccccc", Some(&beta), None),
        ("dddddddddddd", Some(&alpha), None),
    ]);
    let details = read_session_details(&info).unwrap();
    assert!(!details.contains_key(&name("t4-beta")));
    assert!(details.contains_key(&name("t4-alpha")));
}

#[test]
fn symbolic_links_are_not_followed() {
    let beta = fixture(BETA, "session-metadata.kdl");
    let alpha = fixture(ALPHA, "session-metadata.kdl");
    let layout = fixture(ALPHA, "session-layout.kdl");

    // A metadata file that is a link.
    let (dir, info) = info_with(&[("aaaaaaaaaaaa", None, None)]);
    let outside = dir.path().join("outside.kdl");
    fs::write(&outside, &beta).unwrap();
    std::os::unix::fs::symlink(&outside, info.join("aaaaaaaaaaaa/session-metadata.kdl")).unwrap();
    assert!(read_session_details(&info).unwrap().is_empty());

    // A session folder that is a link.
    let (dir, info) = info_with(&[]);
    let real = dir.path().join("real-folder");
    fs::create_dir(&real).unwrap();
    fs::write(real.join("session-metadata.kdl"), &beta).unwrap();
    std::os::unix::fs::symlink(&real, info.join("bbbbbbbbbbbb")).unwrap();
    assert!(read_session_details(&info).unwrap().is_empty());

    // A layout file that is a link: the session keeps its tab count and gets no directory.
    let (dir, info) = info_with(&[("cccccccccccc", Some(&alpha), None)]);
    let outside = dir.path().join("outside-layout.kdl");
    fs::write(&outside, &layout).unwrap();
    std::os::unix::fs::symlink(&outside, info.join("cccccccccccc/session-layout.kdl")).unwrap();
    assert_eq!(
        read_session_details(&info).unwrap().get(&name("t4-alpha")),
        Some(&SessionDetails {
            tabs: Some(3),
            directory: None,
        })
    );

    // A session_info directory that is a link is not used at all.
    let cache = TempDir::new().unwrap();
    let contract = cache.path().join("zellij/contract_version_1");
    fs::create_dir_all(&contract).unwrap();
    std::os::unix::fs::symlink(fixture_info(), contract.join("session_info")).unwrap();
    assert!(matches!(
        session_info_dir(&cache.path().join("zellij")),
        Err(MetadataError::NoSessionInfo)
    ));
}

#[test]
fn a_contract_version_directory_that_is_a_link_is_not_followed() {
    let beta = fixture(BETA, "session-metadata.kdl");
    let cache = TempDir::new().unwrap();
    let zellij = cache.path().join("zellij");
    fs::create_dir_all(&zellij).unwrap();
    // The only `contract_version_<n>` is a link to a directory with readable session files.
    std::os::unix::fs::symlink(
        fixture_cache().join("zellij/contract_version_1"),
        zellij.join("contract_version_7"),
    )
    .unwrap();
    assert!(matches!(
        session_info_dir(&zellij),
        Err(MetadataError::NoSessionInfo)
    ));
    assert!(load_session_details(Some(cache.path().as_os_str()), None).is_empty());

    // A real directory with a lower number next to it is the one that is read.
    let real = zellij.join("contract_version_2/session_info/aaaaaaaaaaaa");
    fs::create_dir_all(&real).unwrap();
    fs::write(real.join("session-metadata.kdl"), &beta).unwrap();
    assert_eq!(
        session_info_dir(&zellij).unwrap(),
        zellij.join("contract_version_2/session_info")
    );
    let details = load_session_details(Some(cache.path().as_os_str()), None);
    assert!(details.contains_key(&name("t4-beta")));
    assert_eq!(details.len(), 1);
}

#[test]
fn at_most_1024_folders_are_looked_at() {
    let dir = TempDir::new().unwrap();
    let info = dir.path().join("session_info");
    fs::create_dir(&info).unwrap();
    for i in 0..1030 {
        let folder = info.join(format!("{i:012x}"));
        fs::create_dir(&folder).unwrap();
        fs::write(
            folder.join("session-metadata.kdl"),
            format!("name \"s{i}\"\ntabs {{\n    tab\n}}\n"),
        )
        .unwrap();
    }
    // Every folder names its own session, so each one that is looked at gives one entry.
    assert_eq!(read_session_details(&info).unwrap().len(), 1024);
}

#[test]
fn a_missing_directory_is_an_error_and_loading_falls_back_to_nothing() {
    let dir = TempDir::new().unwrap();
    assert!(matches!(
        session_info_dir(&dir.path().join("zellij")),
        Err(MetadataError::NoSessionInfo)
    ));
    fs::create_dir_all(dir.path().join("zellij/contract_version_1")).unwrap();
    assert!(matches!(
        session_info_dir(&dir.path().join("zellij")),
        Err(MetadataError::NoSessionInfo)
    ));
    assert!(matches!(
        read_session_details(&dir.path().join("zellij/absent")),
        Err(MetadataError::Io { .. })
    ));
    // The loader never fails: no cache, an empty cache, a file where the cache should be.
    assert!(load_session_details(None, None).is_empty());
    assert!(load_session_details(Some(dir.path().as_os_str()), None).is_empty());
    let file = dir.path().join("file");
    fs::write(&file, "x").unwrap();
    assert!(load_session_details(Some(file.as_os_str()), None).is_empty());
}

#[test]
fn the_newest_contract_version_is_read() {
    let beta = fixture(BETA, "session-metadata.kdl");
    let alpha = fixture(ALPHA, "session-metadata.kdl");
    let dir = TempDir::new().unwrap();
    let zellij = dir.path().join("zellij");
    for (version, text) in [("1", &beta), ("10", &alpha), ("2", &beta), ("x", &beta)] {
        let folder = zellij.join(format!(
            "contract_version_{version}/session_info/aaaaaaaaaaaa"
        ));
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("session-metadata.kdl"), text).unwrap();
    }
    assert_eq!(
        session_info_dir(&zellij).unwrap(),
        zellij.join("contract_version_10/session_info")
    );
    let details = load_session_details(Some(dir.path().as_os_str()), None);
    assert!(details.contains_key(&name("t4-alpha")));
    assert_eq!(details.len(), 1);
}

#[test]
fn the_cache_directory_follows_the_xdg_rules() {
    assert_eq!(
        zellij_cache_dir(Some(OsStr::new("/srv/cache")), Some(OsStr::new("/srv/u"))),
        Some(PathBuf::from("/srv/cache/zellij"))
    );
    assert_eq!(
        zellij_cache_dir(Some(OsStr::new("relative")), Some(OsStr::new("/srv/u"))),
        Some(PathBuf::from("/srv/u/.cache/zellij"))
    );
    assert_eq!(
        zellij_cache_dir(Some(OsStr::new("")), Some(OsStr::new("/srv/u"))),
        Some(PathBuf::from("/srv/u/.cache/zellij"))
    );
    assert_eq!(zellij_cache_dir(None, Some(OsStr::new("relative"))), None);
    assert_eq!(zellij_cache_dir(None, None), None);
}

// ---- from files to rows ------------------------------------------------------------------

const LISTING: &str = "\
t4-alpha [Created 5m 2s ago] (EXITED - attach to resurrect)
t4-beta [Created 7s ago] 
t4-weird [Created 1m 1s ago] (EXITED - attach to resurrect)
";

#[test]
fn rows_show_tab_count_and_directory_or_fall_back_to_name_and_age() {
    let details = load_session_details(Some(fixture_cache().as_os_str()), None);
    let mut rows = parse_session_rows(LISTING);
    attach_details(&mut rows, &details, None);
    let lines = Picker::with_rows(rows, None).render_lines(80, 12);
    assert_eq!(lines[1], "> t4-beta [running] 7s 1 tab");
    assert_eq!(lines[2], "  t4-weird [exited] 1m");
    assert_eq!(lines[3], "  t4-alpha [exited] 5m 3 tabs /srv/demo/work");
}

#[test]
fn with_no_readable_metadata_every_row_is_name_and_age() {
    let mut rows = parse_session_rows(LISTING);
    attach_details(&mut rows, &HashMap::new(), None);
    assert!(rows.iter().all(|r| r.details.tabs.is_none()));
    assert!(rows.iter().all(|r| r.details.directory.is_none()));
    assert_eq!(rows[2].details.age, Some(Age::from_secs(302)));
    let lines = Picker::with_rows(rows, None).render_lines(80, 12);
    assert_eq!(
        &lines[1..4],
        [
            "> t4-beta [running] 7s",
            "  t4-weird [exited] 1m",
            "  t4-alpha [exited] 5m"
        ]
    );
}

#[test]
fn a_directory_is_cleaned_and_shown_relative_to_the_home_directory() {
    assert_eq!(
        display_directory("/srv/u/code/app/", Some("/srv/u")),
        "~/code/app"
    );
    assert_eq!(display_directory("/srv/u", Some("/srv/u")), "~");
    assert_eq!(
        display_directory("/srv/user2/x", Some("/srv/u")),
        "/srv/user2/x"
    );
    assert_eq!(display_directory("/srv/x", Some("/")), "/srv/x");
    assert_eq!(display_directory("/srv/x", Some("relative")), "/srv/x");
    assert_eq!(display_directory("/", None), "/");
    assert_eq!(
        display_directory("/srv/\x1b[31mred\x1b[0m\x07/\r\nx", None),
        "/srv/red/x"
    );

    let mut details = HashMap::new();
    details.insert(
        name("t4-alpha"),
        SessionDetails {
            tabs: Some(2),
            directory: Some("/srv/u/code/\x1b[1mapp".to_owned()),
        },
    );
    let mut rows = parse_session_rows(LISTING);
    attach_details(&mut rows, &details, Some("/srv/u"));
    assert_eq!(rows[2].details.directory.as_deref(), Some("~/code/app"));
    assert_eq!(rows[2].details.tabs, Some(2));
}
