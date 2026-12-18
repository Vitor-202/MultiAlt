// B13 contract: RAMSettings.ini, RAMTheme.ini, RAMThemePresets.json, theme
// preset export/import files, theme font assets, data folder files and the
// Settings "Reset to default" (docs/gpl-rewrite/specs/B13-settings-theme.md).
//
// Black-box over the surface the spec lists in "Superfície Rust": the stores
// (`SettingsStore`, `ThemeStore`, `ThemePresetStore`), `IniFile`, the data
// types and the four command seams that take a folder instead of the user's
// real one. The golden files in `fixtures/` are byte-exact snapshots of what
// the app writes today: existing users' files have to load and save exactly
// like this after the rewrite.
//
// Declared from `data/settings.rs` (a child of the settings module, so the
// command seams can stay private). A golden that does not exist yet is
// written next to the fixtures as `<name>.actual` and the test fails: rename
// it only after checking every line against the spec.

use super::*;
use std::sync::atomic::{AtomicU32, Ordering};

static COUNTER: AtomicU32 = AtomicU32::new(0);

/// Placeholder in the goldens for `General.UpdaterFeatureChannel` on a new
/// install: the default is the edition being compiled (`standard` or `pro`), so
/// `cargo test` and `cargo test --features pro` differ.
const RUNNING_CHANNEL_PLACEHOLDER: &str = "@RUNNING_FEATURE_CHANNEL@";

fn fixtures_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src/data/settings/__contract__/fixtures")
}

fn fixture(name: &str) -> String {
    let path = fixtures_dir().join(name);
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("missing fixture {}: {e}", path.display()))
}

/// Compares `actual` with the golden `name`. Missing golden: writes
/// `<name>.actual` and fails, so a new golden is always a deliberate rename.
fn assert_golden(name: &str, actual: &str) {
    let path = fixtures_dir().join(name);
    match fs::read_to_string(&path) {
        Ok(expected) => assert_eq!(
            actual, expected,
            "{name} differs from the golden (byte-exact contract, see the B13 spec)"
        ),
        Err(_) => {
            let out = fixtures_dir().join(format!("{name}.actual"));
            fs::write(&out, actual).expect("write .actual");
            panic!("golden {name} does not exist; wrote {} for review", out.display());
        }
    }
}

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let nanos = std::time::UNIX_EPOCH.elapsed().map_or(0, |since| since.as_nanos());
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("ram-b13-contract-{tag}-{}-{nanos}-{n}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }
    fn join(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap()
}

fn with_running_channel(golden: &str) -> String {
    golden.replace(RUNNING_CHANNEL_PLACEHOLDER, crate::RUNNING_FEATURE_CHANNEL)
}

fn without_running_channel(written: &str) -> String {
    written.replace(
        &format!("UpdaterFeatureChannel={}\n", crate::RUNNING_FEATURE_CHANNEL),
        &format!("UpdaterFeatureChannel={RUNNING_CHANNEL_PLACEHOLDER}\n"),
    )
}

// ---------------------------------------------------------------------------
// RAMSettings.ini
// ---------------------------------------------------------------------------

#[test]
fn a_new_install_writes_the_documented_file_byte_for_byte() {
    let dir = TempDir::new("fresh");
    let path = dir.join("RAMSettings.ini");
    let _store = SettingsStore::new(path.clone());
    assert_golden("fresh_install.RAMSettings.ini", &without_running_channel(&read(&path)));
}

#[test]
fn a_new_install_answers_every_default_through_get_all() {
    let dir = TempDir::new("fresh-map");
    let store = SettingsStore::new(dir.join("RAMSettings.ini"));
    let all = store.get_all().unwrap();
    // Every `Key=Value` of the golden is visible through get_all, and nothing else
    // except the empty in-memory `Prompts` section.
    let golden = with_running_channel(&fixture("fresh_install.RAMSettings.ini"));
    let mut section = String::new();
    let mut expected: HashMap<String, HashMap<String, String>> = HashMap::new();
    for line in golden.lines() {
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        if line.starts_with('[') {
            section = line.trim_matches(|c| c == '[' || c == ']').to_string();
            continue;
        }
        let (k, v) = line.split_once('=').unwrap();
        expected.entry(section.clone()).or_default().insert(k.to_string(), v.to_string());
    }
    expected.entry("Prompts".to_string()).or_default();
    assert_eq!(all, expected);
}

#[test]
fn an_existing_file_is_upgraded_in_place_byte_for_byte() {
    let dir = TempDir::new("upgrade");
    let path = dir.join("RAMSettings.ini");
    fs::write(&path, fixture("upgrade_input.RAMSettings.ini")).unwrap();
    let store = SettingsStore::new(path.clone());
    assert_golden("upgrade_output.RAMSettings.ini", &read(&path));

    // Loading the upgraded file again changes no value; the explanatory
    // comments only exist in the write that added their key (the parser drops
    // comments, and nothing is re-added because every key is now present).
    drop(store);
    let _again = SettingsStore::new(path.clone());
    let without_comments: String = fixture("upgrade_output.RAMSettings.ini")
        .lines()
        .filter(|l| !l.starts_with("# "))
        .map(|l| format!("{l}\n"))
        .collect();
    assert_eq!(read(&path), without_comments);
}

#[test]
fn a_new_install_loses_its_comments_on_the_next_start_and_nothing_else() {
    let dir = TempDir::new("fresh-reload");
    let path = dir.join("RAMSettings.ini");
    drop(SettingsStore::new(path.clone()));
    drop(SettingsStore::new(path.clone()));
    let expected: String = with_running_channel(&fixture("fresh_install.RAMSettings.ini"))
        .lines()
        .filter(|l| !l.starts_with("# "))
        .map(|l| format!("{l}\n"))
        .collect();
    assert_eq!(read(&path), expected);
}

#[test]
fn crlf_files_upgrade_exactly_like_lf_files() {
    let dir = TempDir::new("crlf");
    let path = dir.join("RAMSettings.ini");
    fs::write(&path, fixture("upgrade_input.RAMSettings.ini").replace('\n', "\r\n")).unwrap();
    let _store = SettingsStore::new(path.clone());
    assert_golden("upgrade_output.RAMSettings.ini", &read(&path));
}

#[test]
fn upgraded_values_read_back_as_the_user_left_them() {
    let dir = TempDir::new("upgrade-values");
    let path = dir.join("RAMSettings.ini");
    fs::write(&path, fixture("upgrade_input.RAMSettings.ini")).unwrap();
    let s = SettingsStore::new(path);
    let get = |sec: &str, key: &str| s.get(sec, key).unwrap();

    // Trimmed around `=`, everything after the first `=` is the value.
    assert_eq!(get("General", "AccountJoinDelay").as_deref(), Some("12"));
    assert_eq!(get("General", "ServerRegionFormat").as_deref(), Some("<city> (<countryCode>) = <ip>"));
    assert_eq!(get("WebServer", "Password").as_deref(), Some("p@ss=word with spaces"));
    assert_eq!(get("Watcher", "ExpectedWindowTitle").as_deref(), Some("Roblox Game"));
    // JSON values with commas and brackets survive.
    assert_eq!(get("General", "GroupOrder").as_deref(), Some(r#"["Main, alts","Farm [2]"]"#));
    assert_eq!(
        get("General", "CustomClientSettings").as_deref(),
        Some(r"C:\Users\Player\Desktop\ClientAppSettings.json")
    );
    // Duplicate keys: the last one wins; a section declared twice is merged.
    assert_eq!(get("General", "EnableMultiRbx").as_deref(), Some("true"));
    assert_eq!(get("General", "MaxRecentGames").as_deref(), Some("20"));
    // An empty value is no value: the default fills it in.
    assert_eq!(get("General", "HideUsernames").as_deref(), Some("false"));
    // Unknown keys and sections are kept.
    assert_eq!(get("General", "SomeKeyFromAnOlderVersion").as_deref(), Some("keep me"));
    assert_eq!(get("FutureSection", "SomeKey").as_deref(), Some("Some Value"));
    assert_eq!(get("Prompts", "ConfirmDeleteAccount").as_deref(), Some("seen"));
    assert_eq!(get("ScriptPrivateNetwork", "my-script").as_deref(), Some("true"));
    // The chosen update edition is never replaced by the running one.
    assert_eq!(get("General", "UpdaterFeatureChannel").as_deref(), Some("nexus-ws"));
    // One-time migrations.
    assert_eq!(get("General", "ThemeWindowsNavbar").as_deref(), Some("true"));
    assert_eq!(get("General", "ThemeWindowsNavbarAutoEnabledV1").as_deref(), Some("true"));
    assert_eq!(get("Login", "PersistentProfile").as_deref(), Some("false"));
    assert_eq!(get("Login", "PrivateBrowserDefaultV1").as_deref(), Some("true"));
    // An upgrade never shows the onboarding again.
    assert_eq!(get("General", "EncryptionOnboardingState").as_deref(), Some("completed"));
    assert_eq!(get("General", "FirstRunWalkthroughState").as_deref(), Some("completed"));
    assert_eq!(get("General", "LanguageAutoDetect").as_deref(), Some("done"));
    // Lines outside a section, without `=` or without a key are dropped.
    assert!(get("General", "OrphanKey").is_none());
    assert!(get("General", "this line has no equals sign").is_none());
}

#[test]
fn a_saved_key_of_the_removed_paid_generator_is_wiped_from_the_file() {
    let dir = TempDir::new("old-generator-key");
    let path = dir.join("RAMSettings.ini");
    let old = concat!("Blox", "Gen");
    fs::write(&path, format!("[{old}]\nApiKey=sk-secret-123\nEndpoint=https://example.invalid\n\n[General]\nMaxRecentGames=20\n")).unwrap();
    let s = SettingsStore::new(path.clone());
    assert!(s.get(old, "ApiKey").unwrap().is_none());
    let on_disk = fs::read_to_string(&path).unwrap();
    assert!(!on_disk.contains("sk-secret-123"), "the key must not stay in the file");
    assert!(!on_disk.contains(&format!("[{old}]")));
    // The rest of the file is untouched.
    assert_eq!(s.get("General", "MaxRecentGames").unwrap().as_deref(), Some("20"));
}

#[test]
fn the_generator_section_of_an_older_version_opens_clean_and_is_never_erased() {
    // The account creator is gone: nothing reads [Generator] anymore, and
    // nothing writes it. A file that still has it opens without error, keeps
    // every line (no one's data is deleted for a removed feature) and the
    // section survives an unrelated save.
    let dir = TempDir::new("old-generator-section");
    let path = dir.join("RAMSettings.ini");
    fs::write(
        &path,
        "[Generator]\nSignupUsernamePrefix=arvore\nSignupUsernameNumbered=true\nSignupUsernameNext=7\nSignupLowerLockRisk=true\n\n[General]\nMaxRecentGames=20\n",
    )
    .unwrap();
    let s = SettingsStore::new(path.clone());
    // The store may add its own defaults on open, but every old line stays as it was.
    let opened = read(&path).replace(" = ", "=");
    for line in [
        "SignupUsernamePrefix=arvore",
        "SignupUsernameNumbered=true",
        "SignupUsernameNext=7",
        "SignupLowerLockRisk=true",
    ] {
        assert!(opened.contains(line), "opening keeps `{line}` in the file");
    }
    assert_eq!(s.get("Generator", "SignupUsernamePrefix").unwrap().as_deref(), Some("arvore"));
    assert_eq!(s.get("Generator", "SignupUsernameNext").unwrap().as_deref(), Some("7"));
    s.set("General", "MaxRecentGames", "25").unwrap();
    drop(s);

    let reopened = SettingsStore::new(path.clone());
    assert_eq!(reopened.get("General", "MaxRecentGames").unwrap().as_deref(), Some("25"));
    for (key, value) in [
        ("SignupUsernamePrefix", "arvore"),
        ("SignupUsernameNumbered", "true"),
        ("SignupUsernameNext", "7"),
        ("SignupLowerLockRisk", "true"),
    ] {
        assert_eq!(reopened.get("Generator", key).unwrap().as_deref(), Some(value), "{key}");
    }
    assert!(read(&path).contains("[Generator]"), "the section stays in the file");
}

#[test]
fn a_file_without_the_generator_section_does_not_get_one() {
    let dir = TempDir::new("no-generator-section");
    let path = dir.join("RAMSettings.ini");
    fs::write(&path, "[General]\nMaxRecentGames=20\n").unwrap();
    let _s = SettingsStore::new(path.clone());
    assert!(!read(&path).contains("[Generator]"));
    let fresh = dir.join("fresh").join("RAMSettings.ini");
    fs::create_dir_all(fresh.parent().unwrap()).unwrap();
    let _s = SettingsStore::new(fresh.clone());
    assert!(!read(&fresh).contains("[Generator]"));
}

#[test]
fn migrations_run_once_and_then_respect_the_user() {
    let dir = TempDir::new("migrations");
    let path = dir.join("RAMSettings.ini");
    fs::write(&path, fixture("upgrade_input.RAMSettings.ini")).unwrap();
    {
        let s = SettingsStore::new(path.clone());
        s.set("General", "ThemeWindowsNavbar", "false").unwrap();
        s.set("Login", "PersistentProfile", "true").unwrap();
    }
    let s = SettingsStore::new(path);
    assert_eq!(s.get("General", "ThemeWindowsNavbar").unwrap().as_deref(), Some("false"));
    assert_eq!(s.get("Login", "PersistentProfile").unwrap().as_deref(), Some("true"));
}

#[test]
fn a_new_install_starts_the_onboarding() {
    let dir = TempDir::new("onboarding");
    let s = SettingsStore::new(dir.join("RAMSettings.ini"));
    assert_eq!(s.get("General", "EncryptionOnboardingState").unwrap().as_deref(), Some("pending"));
    assert_eq!(s.get("General", "FirstRunWalkthroughState").unwrap().as_deref(), Some("pending"));
    assert_eq!(s.get("General", "LanguageAutoDetect").unwrap().as_deref(), Some("pending"));
}

#[test]
fn set_writes_the_whole_file_every_time_and_blank_removes() {
    let dir = TempDir::new("set");
    let path = dir.join("RAMSettings.ini");
    let s = SettingsStore::new(path.clone());

    s.set("General", "AccountJoinDelay", "15").unwrap();
    assert!(read(&path).contains("\nAccountJoinDelay=15\n"));

    // New key: appended at the end of its section, no comment.
    s.set("General", "BrandNewKey", "x y").unwrap();
    let text = read(&path);
    let general = text.split("\n\n").find(|b| b.contains("[General]")).unwrap();
    assert!(general.ends_with("BrandNewKey=x y"), "{general}");

    // New section: appended after the existing ones.
    s.set("Zeta", "K", "v").unwrap();
    assert!(read(&path).ends_with("[Zeta]\nK=v\n\n"));

    // Blank (or whitespace-only) value removes the key; the section disappears
    // from the file once it is empty.
    s.set("Zeta", "K", "   ").unwrap();
    assert!(!read(&path).contains("[Zeta]"));
    assert_eq!(s.get("Zeta", "K").unwrap(), None);

    // Values are stored verbatim (no trimming on set, no validation).
    s.set("General", "AccountJoinDelay", " not a number ").unwrap();
    assert_eq!(s.get("General", "AccountJoinDelay").unwrap().as_deref(), Some(" not a number "));
    assert_eq!(s.get_int("General", "AccountJoinDelay"), None);
}

#[test]
fn typed_readers_follow_the_documented_rules() {
    let dir = TempDir::new("typed");
    let s = SettingsStore::new(dir.join("RAMSettings.ini"));
    s.set("T", "a", "true").unwrap();
    s.set("T", "b", "True").unwrap();
    s.set("T", "c", "42").unwrap();
    s.set("T", "d", "-1.5").unwrap();
    s.set("T", "e", "1e3").unwrap();
    assert!(s.get_bool("T", "a"));
    assert!(!s.get_bool("T", "b"), "only the literal `true` is true");
    assert!(!s.get_bool("T", "missing"));
    assert_eq!(s.get_int("T", "c"), Some(42));
    assert_eq!(s.get_int("T", "d"), None);
    assert_eq!(s.get_float("T", "d"), Some(-1.5));
    assert_eq!(s.get_float("T", "e"), Some(1000.0));
    assert_eq!(s.get_string("T", "missing"), "");
    assert_eq!(s.get("Nope", "x").unwrap(), None);
}

#[test]
fn an_unreadable_settings_file_is_never_overwritten() {
    let dir = TempDir::new("unreadable");
    let path = dir.join("RAMSettings.ini");
    // Invalid UTF-8: the read fails, the bytes must stay exactly as they were.
    let bytes: &[u8] = b"[General]\nAccountJoinDelay=30\n\xff\xfe\n";
    fs::write(&path, bytes).unwrap();
    let s = SettingsStore::new(path.clone());
    assert!(s.set("General", "AccountJoinDelay", "9").is_err());
    assert!(s.save().is_err());
    assert!(s.reset_settings_page(true).is_err());
    assert_eq!(fs::read(&path).unwrap(), bytes);
}

#[test]
fn ini_file_round_trips_through_the_public_api() {
    let dir = TempDir::new("inifile");
    let path = dir.join("x.ini");
    let mut ini = IniFile::new();
    ini.section("B").set("k", "1", Some("explains k"));
    ini.section("A").set("z", "2", None);
    ini.section("A").set("y", "=3=", None);
    ini.section("Empty");
    ini.save(&path).unwrap();
    assert_eq!(read(&path), "[B]\n# explains k\nk=1\n\n[A]\nz=2\ny==3=\n\n");

    let back = IniFile::load(&path);
    let map = back.to_map();
    assert_eq!(map["A"]["y"], "=3=");
    assert_eq!(map["B"]["k"], "1");
    assert!(back.get_section("Empty").is_none());
    assert!(back.get_section("a").is_none(), "section names are case-sensitive");
}

// ---------------------------------------------------------------------------
// Settings › Reset to default
// ---------------------------------------------------------------------------

#[test]
fn reset_backs_up_resets_only_the_listed_keys_and_undo_puts_them_back() {
    let dir = TempDir::new("reset");
    let path = dir.join("RAMSettings.ini");
    fs::write(&path, fixture("upgrade_input.RAMSettings.ini")).unwrap();
    let s = SettingsStore::new(path.clone());
    let before = read(&path);

    let report = s.reset_settings_page(false).unwrap();
    // The copy sits next to the file, named `<file>.before-reset`, and is the
    // file as it was.
    assert_eq!(read(&dir.join("RAMSettings.ini.before-reset")), before);
    assert!(report.changed.contains(&"General.AccountJoinDelay".to_string()));
    assert!(report.changed.contains(&"WebServer.WebServerPort".to_string()));
    assert!(report.restart_needed, "a WebServer key changed");
    assert_eq!(s.get("General", "AccountJoinDelay").unwrap().as_deref(), Some("8"));
    // Keys without a backend default go back to "absent".
    assert_eq!(s.get("General", "InterfaceScale").unwrap(), None);
    // `kept` and unlisted keys are untouched.
    assert_eq!(s.get("General", "Language").unwrap().as_deref(), Some("pt-BR"));
    assert_eq!(s.get("General", "LockOnInactivity").unwrap().as_deref(), Some("true"));
    assert_eq!(s.get("WebServer", "Password").unwrap().as_deref(), Some("p@ss=word with spaces"));
    assert_eq!(s.get("General", "SomeKeyFromAnOlderVersion").unwrap().as_deref(), Some("keep me"));
    assert_eq!(s.get("Afk", "IntervalMinutes").unwrap().as_deref(), Some("7"));

    // A second reset finds nothing to change.
    let again = s.reset_settings_page(false).unwrap();
    assert!(again.changed.is_empty());
    assert!(!again.restart_needed);

    // Undo restores from the copy (the copy made by the *last* reset).
    s.set("General", "AccountJoinDelay", "99").unwrap();
    let report = s.reset_settings_page(false).unwrap();
    assert_eq!(report.changed, vec!["General.AccountJoinDelay".to_string()]);
    let undo = s.undo_settings_reset(false).unwrap();
    assert_eq!(undo.changed, vec!["General.AccountJoinDelay".to_string()]);
    assert_eq!(s.get("General", "AccountJoinDelay").unwrap().as_deref(), Some("99"));
}

#[test]
fn reset_report_serializes_in_camel_case() {
    let report = SettingsResetReport {
        changed: vec!["General.X".to_string()],
        restart_needed: true,
    };
    assert_eq!(
        serde_json::to_value(&report).unwrap(),
        serde_json::json!({"changed": ["General.X"], "restartNeeded": true})
    );
}

#[test]
fn the_pro_only_keys_are_reset_only_when_asked() {
    let dir = TempDir::new("reset-pro");
    let s = SettingsStore::new(dir.join("RAMSettings.ini"));
    s.set("Overlay", "Opacity", "40").unwrap();
    s.set("Optimization", "FollowFocus", "true").unwrap();
    s.reset_settings_page(false).unwrap();
    assert_eq!(s.get("Overlay", "Opacity").unwrap().as_deref(), Some("40"));
    assert_eq!(s.get("Optimization", "FollowFocus").unwrap().as_deref(), Some("true"));
    let report = s.reset_settings_page(true).unwrap();
    assert!(report.changed.contains(&"Overlay.Opacity".to_string()));
    assert_eq!(s.get("Overlay", "Opacity").unwrap(), None);
    assert_eq!(s.get("Optimization", "FollowFocus").unwrap().as_deref(), Some("false"));
}

#[test]
fn undo_without_a_reset_says_so() {
    let dir = TempDir::new("undo-none");
    let s = SettingsStore::new(dir.join("RAMSettings.ini"));
    assert_eq!(s.undo_settings_reset(false).unwrap_err(), "There is no settings reset to undo.");
}

// ---------------------------------------------------------------------------
// RAMTheme.ini
// ---------------------------------------------------------------------------

fn theme_store_from(dir: &TempDir, fixture_name: &str) -> (ThemeStore, PathBuf) {
    let path = dir.join("RAMTheme.ini");
    fs::write(&path, fixture(fixture_name)).unwrap();
    (ThemeStore::new(path.clone()), path)
}

#[test]
fn a_current_theme_file_round_trips_byte_for_byte() {
    let dir = TempDir::new("theme-current");
    let (store, path) = theme_store_from(&dir, "RAMTheme.current.ini");
    store.save().unwrap();
    assert_eq!(read(&path), fixture("RAMTheme.current.ini"));

    let t = store.get().unwrap();
    assert_eq!(t.accounts_background, "#1E1E2E");
    assert_eq!(t.accent_color, "#A78BFA");
    assert!(!t.dark_top_bar);
    assert!(t.light_images);
    assert_eq!(t.button_style, "Popup");
    let sans = t.font_sans.unwrap();
    assert_eq!(sans.source, "local");
    assert_eq!(sans.local.as_ref().unwrap().file, "0123abcd.woff2");
    assert_eq!(sans.local.as_ref().unwrap().weight, 500);
    assert_eq!(t.font_mono.unwrap().google.unwrap().weights, vec![400, 500, 600]);
    assert!(store.custom_gradient().unwrap().starts_with(r#"{"stops":"#));
}

#[test]
fn update_theme_keeps_the_stored_gradient() {
    let dir = TempDir::new("theme-gradient");
    let (store, path) = theme_store_from(&dir, "RAMTheme.current.ini");
    let gradient = store.custom_gradient().unwrap();
    store.update(ThemeData::default()).unwrap();
    let text = read(&path);
    assert!(text.ends_with(&format!("CustomGradient={gradient}\n\n")), "{text}");
    // Reloads the same.
    assert_eq!(ThemeStore::new(path).custom_gradient(), Some(gradient));
}

#[test]
fn an_untouched_legacy_default_moves_to_the_new_look_keeping_the_switches() {
    let dir = TempDir::new("theme-legacy");
    let (store, path) = theme_store_from(&dir, "RAMTheme.legacy_untouched.ini");
    let t = store.get().unwrap();
    let d = ThemeData::default();
    assert_eq!(t.accounts_background, d.accounts_background);
    assert_eq!(t.accent_color, d.accent_color);
    assert_eq!(t.font_sans, d.font_sans);
    // The four switches stay as the person left them.
    assert!(!t.label_transparent);
    assert!(t.dark_top_bar);
    assert!(!t.show_headers);
    assert!(t.light_images);
    // Nothing is written until something saves.
    assert_eq!(read(&path), fixture("RAMTheme.legacy_untouched.ini"));
    store.save().unwrap();
    assert_golden("RAMTheme.legacy_untouched.saved.ini", &read(&path));
}

#[test]
fn a_customized_legacy_theme_keeps_its_colors_and_a_derived_accent() {
    let dir = TempDir::new("theme-custom");
    let (store, path) = theme_store_from(&dir, "RAMTheme.legacy_custom.ini");
    let t = store.get().unwrap();
    assert_eq!(t.accounts_background, "#102334");
    assert_eq!(t.button_style, "Standard");
    assert_eq!(t.accent_color, "", "no AccentColor key = derived accent");
    assert!(t.label_transparent, "booleans compare case-insensitively with `true`");
    assert!(!t.dark_top_bar, "anything but `true` is false");
    assert!(t.show_headers);
    assert_eq!(t.font_sans, ThemeData::default().font_sans, "unreadable font spec = default");
    assert_eq!(t.toggle_on_background, "#5865F2", "missing toggle colors take the defaults");
    store.save().unwrap();
    assert_golden("RAMTheme.legacy_custom.saved.ini", &read(&path));
}

#[test]
fn a_file_with_accent_color_is_never_migrated() {
    let dir = TempDir::new("theme-legacy-chosen");
    let path = dir.join("RAMTheme.ini");
    let mut text = fixture("RAMTheme.legacy_untouched.ini");
    text.push_str("AccentColor=auto\n");
    fs::write(&path, text).unwrap();
    let t = ThemeStore::new(path).get().unwrap();
    assert_eq!(t.accounts_background, "#09090B");
    assert_eq!(t.accent_color, "");
    assert_eq!(t.font_sans.unwrap().family, "Outfit");
}

#[test]
fn a_missing_theme_file_is_the_default_and_is_not_created() {
    let dir = TempDir::new("theme-missing");
    let path = dir.join("RAMTheme.ini");
    let store = ThemeStore::new(path.clone());
    let t = store.get().unwrap();
    assert_eq!(serde_json::to_value(&t).unwrap(), serde_json::to_value(ThemeData::default()).unwrap());
    assert!(!path.exists());
    assert_eq!(store.custom_gradient(), None);
}

#[test]
fn an_unreadable_theme_file_is_never_overwritten() {
    let dir = TempDir::new("theme-unreadable");
    let path = dir.join("RAMTheme.ini");
    let bytes: &[u8] = b"[Roblox Account Manager]\nAccountsBG=#123456\n\xff\n";
    fs::write(&path, bytes).unwrap();
    let store = ThemeStore::new(path.clone());
    assert!(store.update(ThemeData::default()).is_err());
    assert_eq!(fs::read(&path).unwrap(), bytes);
}

#[test]
fn the_default_theme_matches_the_shared_fixture() {
    // The same file is read by the frontend contract (theme.contract.test.ts):
    // `ThemeData::default()` and `DEFAULT_THEME` must stay equal.
    assert_golden("default_theme.json", &serde_json::to_string_pretty(&ThemeData::default()).unwrap());
}

#[test]
fn theme_data_json_shape_is_snake_case_and_tolerates_old_payloads() {
    let value = serde_json::to_value(ThemeData::default()).unwrap();
    let keys: Vec<&str> = value.as_object().unwrap().keys().map(|k| k.as_str()).collect();
    let mut expected = vec![
        "accounts_background", "accounts_foreground", "buttons_background", "buttons_foreground",
        "buttons_border", "toggle_on_background", "toggle_off_background", "toggle_knob_background",
        "forms_background", "forms_foreground", "textboxes_background", "textboxes_foreground",
        "textboxes_border", "label_background", "label_foreground", "label_transparent",
        "dark_top_bar", "show_headers", "light_images", "button_style", "accent_color",
        "font_sans", "font_mono",
    ];
    let mut got = keys.clone();
    got.sort();
    expected.sort();
    assert_eq!(got, expected);

    // A payload from before the toggles/accent/fonts existed still parses.
    let old = serde_json::json!({
        "accounts_background": "#000000", "accounts_foreground": "#FFFFFF",
        "buttons_background": "#111111", "buttons_foreground": "#EEEEEE", "buttons_border": "#222222",
        "forms_background": "#000000", "forms_foreground": "#FFFFFF",
        "textboxes_background": "#111111", "textboxes_foreground": "#EEEEEE", "textboxes_border": "#222222",
        "label_background": "#000000", "label_foreground": "#999999",
        "label_transparent": false, "dark_top_bar": true, "show_headers": true, "light_images": false,
        "button_style": "Flat"
    });
    let t: ThemeData = serde_json::from_value(old).unwrap();
    assert_eq!(t.toggle_on_background, "#5865F2");
    assert_eq!(t.toggle_off_background, "#3A3C44");
    assert_eq!(t.toggle_knob_background, "#FFFFFF");
    assert_eq!(t.accent_color, "");
    assert!(t.font_sans.is_none() && t.font_mono.is_none());
    // Absent fonts are not serialized.
    let back = serde_json::to_value(&t).unwrap();
    assert!(back.get("font_sans").is_none());

    // A required color missing is an error (an import of it fails).
    assert!(serde_json::from_value::<ThemeData>(serde_json::json!({"accounts_background": "#000"})).is_err());
}

// ---------------------------------------------------------------------------
// RAMThemePresets.json and exported preset files
// ---------------------------------------------------------------------------

fn sample_theme() -> ThemeData {
    let mut t = ThemeData::default();
    t.accounts_background = "#102030".to_string();
    t.accent_color = "#F472B6".to_string();
    t
}

#[test]
fn an_existing_presets_file_loads_and_is_rewritten_in_the_documented_format() {
    let dir = TempDir::new("presets");
    let path = dir.join("RAMThemePresets.json");
    fs::write(&path, fixture("RAMThemePresets.v1.json")).unwrap();
    let store = ThemePresetStore::new(path.clone());
    let all = store.get_all().unwrap();
    assert_eq!(all.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), vec!["night-1700000000000", "pink-1700000000001"]);
    assert_eq!(all[0].theme.toggle_on_background, "#5865F2");
    assert_eq!(all[1].theme.font_sans.as_ref().unwrap().family, "Rubik");

    store.delete_preset("night-1700000000000").unwrap();
    assert_golden("RAMThemePresets.after_delete.json", &read(&path));
    assert_eq!(store.delete_preset("nope").unwrap_err(), "Preset 'nope' not found");
}

#[test]
fn saving_a_preset_with_an_existing_name_replaces_it() {
    let dir = TempDir::new("presets-save");
    let path = dir.join("RAMThemePresets.json");
    fs::write(&path, fixture("RAMThemePresets.v1.json")).unwrap();
    let store = ThemePresetStore::new(path.clone());

    // Case-insensitive name match: same id, new name spelling, new theme.
    let replaced = store.save_preset("  PINK ", sample_theme()).unwrap();
    assert_eq!(replaced.id, "pink-1700000000001");
    assert_eq!(replaced.name, "PINK");
    assert_eq!(store.get_all().unwrap().len(), 2);

    // New name: id is a slug of the name plus a millisecond timestamp, appended last.
    let created = store.save_preset("My  Cool_Theme!", sample_theme()).unwrap();
    let (slug, stamp) = created.id.rsplit_once('-').unwrap();
    assert_eq!(slug, "my-cool-theme");
    assert!(stamp.len() >= 13 && stamp.chars().all(|c| c.is_ascii_digit()), "{}", created.id);
    assert_eq!(store.get_all().unwrap().last().unwrap().id, created.id);

    // Blank name and a name without letters or digits.
    assert_eq!(store.save_preset("   ", sample_theme()).unwrap().name, "Custom Preset");
    assert!(store.save_preset("***", sample_theme()).unwrap().id.starts_with("preset-"));

    // The file on disk is a pretty-printed array of {id, name, theme}.
    let disk: serde_json::Value = serde_json::from_str(&read(&path)).unwrap();
    assert_eq!(disk.as_array().unwrap().len(), 5);
    assert!(read(&path).starts_with("[\n  {\n    \"id\": "));
}

#[test]
fn an_empty_presets_file_is_an_empty_list_and_a_corrupt_one_is_never_overwritten() {
    let dir = TempDir::new("presets-edge");
    let empty = dir.join("empty.json");
    fs::write(&empty, "  \n").unwrap();
    assert!(ThemePresetStore::new(empty).get_all().unwrap().is_empty());

    let corrupt = dir.join("corrupt.json");
    fs::write(&corrupt, "{not json").unwrap();
    let store = ThemePresetStore::new(corrupt.clone());
    assert!(store.get_all().unwrap().is_empty());
    assert!(store.save_preset("X", sample_theme()).is_err());
    assert_eq!(read(&corrupt), "{not json");
}

#[test]
fn exporting_without_local_fonts_writes_the_v1_json_file() {
    let dir = TempDir::new("export-json");
    let fonts = TempDir::new("export-json-fonts");
    let path = ThemePresetStore::export_preset_file("  Ocean Blue! ", sample_theme(), &dir.0, &fonts.0).unwrap();
    assert!(path.ends_with("Ocean-Blue.ram-theme.json"), "{path}");
    assert_golden("export.ram-theme.json", &read(Path::new(&path)));

    // Same name again: never overwrites, adds a timestamp suffix.
    let second = ThemePresetStore::export_preset_file("Ocean Blue!", sample_theme(), &dir.0, &fonts.0).unwrap();
    assert_ne!(second, path);
    let name = Path::new(&second).file_name().unwrap().to_str().unwrap().to_string();
    assert!(name.starts_with("Ocean-Blue-") && name.ends_with(".ram-theme.json"), "{name}");

    // Name with nothing usable.
    let fallback = ThemePresetStore::export_preset_file("***", sample_theme(), &dir.0, &fonts.0).unwrap();
    assert!(fallback.ends_with("theme-preset.ram-theme.json"), "{fallback}");
}

#[test]
fn exporting_with_local_fonts_writes_a_zip_bundle_that_imports_back() {
    let dir = TempDir::new("export-zip");
    let fonts = TempDir::new("export-zip-fonts");
    let target_fonts = TempDir::new("import-zip-fonts");
    fs::write(fonts.join("abc.woff2"), b"font-bytes").unwrap();
    let mut theme = sample_theme();
    theme.font_sans = Some(ThemeFontSpec {
        source: "local".to_string(),
        family: "Mine".to_string(),
        fallbacks: vec!["sans-serif".to_string()],
        google: None,
        local: Some(ThemeFontLocalSpec { file: "abc.woff2".to_string(), weight: 400, style: "normal".to_string() }),
    });
    let path = ThemePresetStore::export_preset_file("With Font", theme.clone(), &dir.0, &fonts.0).unwrap();
    assert!(path.ends_with("With-Font.ram-theme.zip"), "{path}");

    let mut zip = ZipArchive::new(fs::File::open(&path).unwrap()).unwrap();
    let names: Vec<String> = (0..zip.len()).map(|i| zip.by_index(i).unwrap().name().to_string()).collect();
    assert_eq!(names, vec!["theme.json".to_string(), "fonts/abc.woff2".to_string()]);
    let mut manifest = String::new();
    std::io::Read::read_to_string(&mut zip.by_name("theme.json").unwrap(), &mut manifest).unwrap();
    let manifest: serde_json::Value = serde_json::from_str(&manifest).unwrap();
    assert_eq!(manifest["format"], "ram-theme-bundle-v1");
    assert_eq!(manifest["name"], "With Font");
    drop(zip);

    let store = ThemePresetStore::new(dir.join("RAMThemePresets.json"));
    let imported = store.import_preset_file(&path, &target_fonts.0).unwrap();
    assert_eq!(imported.name, "With Font");
    assert_eq!(fs::read(target_fonts.join("abc.woff2")).unwrap(), b"font-bytes");
    assert_eq!(imported.theme.font_sans.unwrap().local.unwrap().file, "abc.woff2");
}

#[test]
fn importing_accepts_the_three_json_shapes() {
    let dir = TempDir::new("import-json");
    let fonts = TempDir::new("import-json-fonts");
    let store = ThemePresetStore::new(dir.join("RAMThemePresets.json"));

    // 1. The exported file (`{format, name, theme}`).
    let exported = dir.join("Shared.ram-theme.json");
    fs::write(&exported, fixture("export.ram-theme.json")).unwrap();
    let a = store.import_preset_file(exported.to_str().unwrap(), &fonts.0).unwrap();
    assert_eq!(a.name, "Ocean Blue!");
    assert_eq!(a.theme.accounts_background, "#102030");

    // 2. `{theme}` without a name: the file name (without the last extension) is the name.
    let unnamed = dir.join("Unnamed.ram-theme.json");
    fs::write(&unnamed, serde_json::json!({"theme": sample_theme()}).to_string()).unwrap();
    assert_eq!(store.import_preset_file(unnamed.to_str().unwrap(), &fonts.0).unwrap().name, "Unnamed.ram-theme");

    // 3. A bare ThemeData object.
    let bare = dir.join("bare.json");
    fs::write(&bare, serde_json::to_string(&sample_theme()).unwrap()).unwrap();
    assert_eq!(store.import_preset_file(bare.to_str().unwrap(), &fonts.0).unwrap().name, "bare");

    // Errors carry these prefixes.
    let broken = dir.join("broken.json");
    fs::write(&broken, "{").unwrap();
    assert!(store.import_preset_file(broken.to_str().unwrap(), &fonts.0).unwrap_err().starts_with("Invalid preset JSON:"));
    let bad_theme = dir.join("bad.json");
    fs::write(&bad_theme, r##"{"name":"x","theme":{"accounts_background":"#000"}}"##).unwrap();
    assert!(store
        .import_preset_file(bad_theme.to_str().unwrap(), &fonts.0)
        .unwrap_err()
        .starts_with("Invalid preset theme payload:"));
}

#[test]
fn a_bundle_never_writes_outside_the_fonts_folder_nor_replaces_a_font() {
    let dir = TempDir::new("bundle-safety");
    let fonts = TempDir::new("bundle-safety-fonts");
    fs::write(fonts.join("keep.ttf"), b"original").unwrap();
    let zip_path = dir.join("evil.ram-theme.zip");
    {
        let mut w = ZipWriter::new(fs::File::create(&zip_path).unwrap());
        let opts: FileOptions = FileOptions::default();
        w.start_file("theme.json", opts).unwrap();
        let manifest = serde_json::json!({"format": "ram-theme-bundle-v1", "name": "Evil", "theme": sample_theme()});
        w.write_all(manifest.to_string().as_bytes()).unwrap();
        w.start_file("fonts/../../escape.ttf", opts).unwrap();
        w.write_all(b"x").unwrap();
        w.start_file("fonts/keep.ttf", opts).unwrap();
        w.write_all(b"replaced").unwrap();
        w.start_file("fonts/readme.txt", opts).unwrap();
        w.write_all(b"not a font").unwrap();
        w.start_file("fonts/new.OTF", opts).unwrap();
        w.write_all(b"otf").unwrap();
        w.finish().unwrap();
    }
    let store = ThemePresetStore::new(dir.join("RAMThemePresets.json"));
    store.import_preset_file(zip_path.to_str().unwrap(), &fonts.0).unwrap();
    assert_eq!(fs::read(fonts.join("keep.ttf")).unwrap(), b"original");
    assert!(fonts.join("new.OTF").exists());
    assert!(!fonts.join("readme.txt").exists());
    assert!(!dir.join("escape.ttf").exists() && !fonts.0.parent().unwrap().join("escape.ttf").exists());

    // Wrong format / no manifest.
    let wrong = dir.join("wrong.zip");
    {
        let mut w = ZipWriter::new(fs::File::create(&wrong).unwrap());
        w.start_file("theme.json", FileOptions::default()).unwrap();
        w.write_all(serde_json::json!({"format": "other", "name": "x", "theme": sample_theme()}).to_string().as_bytes()).unwrap();
        w.finish().unwrap();
    }
    assert_eq!(store.import_preset_file(wrong.to_str().unwrap(), &fonts.0).unwrap_err(), "Unsupported theme bundle format");
}

// ---------------------------------------------------------------------------
// Theme fonts (RAMThemeFonts)
// ---------------------------------------------------------------------------

#[test]
fn font_bytes_are_stored_by_content_hash() {
    let fonts = TempDir::new("font-bytes");
    let r = import_theme_font_bytes_in(&fonts.0, "C:/x/My Font-Bold.TTF".to_string(), b"abc".to_vec()).unwrap();
    // sha256("abc") in lowercase hex + the lowercased extension.
    assert_eq!(r.file, "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad.ttf");
    assert_eq!(r.suggested_family, "My Font-Bold");
    assert_eq!(fs::read(fonts.join(&r.file)).unwrap(), b"abc");
    assert_eq!(
        serde_json::to_value(&r).unwrap(),
        serde_json::json!({"file": r.file, "suggested_family": "My Font-Bold"})
    );

    assert_eq!(
        import_theme_font_bytes_in(&fonts.0, "f.exe".to_string(), b"abc".to_vec()).unwrap_err(),
        "Unsupported font extension (supported: .ttf, .otf, .woff, .woff2)"
    );
    assert_eq!(import_theme_font_bytes_in(&fonts.0, "f.woff".to_string(), Vec::new()).unwrap_err(), "Font file is empty");
    let big = vec![0u8; 20 * 1024 * 1024 + 1];
    assert_eq!(
        import_theme_font_bytes_in(&fonts.0, "f.woff2".to_string(), big).unwrap_err(),
        "Font file is too large (max 20971520 bytes)"
    );
}

#[test]
fn font_files_on_disk_import_and_resolve_inside_the_fonts_folder() {
    let src = TempDir::new("font-src");
    let fonts = TempDir::new("font-dest");
    let file = src.join("Pretty.otf");
    fs::write(&file, b"abc").unwrap();
    let r = import_theme_font_asset_in(&fonts.0, format!("  {}  ", file.display())).unwrap();
    assert_eq!(r.file, "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad.otf");
    assert_eq!(r.suggested_family, "Pretty");
    assert_eq!(
        import_theme_font_asset_in(&fonts.0, src.join("missing.ttf").display().to_string()).unwrap_err(),
        "Font file does not exist"
    );
    assert_eq!(import_theme_font_asset_in(&fonts.0, src.0.display().to_string()).unwrap_err(), "Font path is not a file");

    let resolved = resolve_theme_font_asset_in(&fonts.0, r.file.clone()).unwrap();
    assert_eq!(PathBuf::from(&resolved), fonts.join(&r.file));
    // Only the file name counts: a path is reduced to its last component.
    let via_path = resolve_theme_font_asset_in(&fonts.0, format!("../elsewhere/{}", r.file)).unwrap();
    assert_eq!(PathBuf::from(via_path), fonts.join(&r.file));
    assert_eq!(
        resolve_theme_font_asset_in(&fonts.0, "nope.ttf".to_string()).unwrap_err(),
        "Font asset not found: nope.ttf"
    );
}

#[test]
fn preset_bytes_import_like_the_file_and_reject_other_extensions() {
    let dir = TempDir::new("preset-bytes");
    let fonts = TempDir::new("preset-bytes-fonts");
    let store = ThemePresetStore::new(dir.join("RAMThemePresets.json"));
    let p = import_theme_preset_bytes_impl(
        &store,
        "Shared.ram-theme.json",
        fixture("export.ram-theme.json").into_bytes(),
        &fonts.0,
    )
    .unwrap();
    assert_eq!(p.name, "Ocean Blue!");
    assert_eq!(
        import_theme_preset_bytes_impl(&store, "x.txt", b"{}".to_vec(), &fonts.0).unwrap_err(),
        "Unsupported preset extension (supported: .json, .ram-theme.json, or .ram-theme.zip)"
    );
    assert_eq!(
        import_theme_preset_bytes_impl(&store, "x.json", Vec::new(), &fonts.0).unwrap_err(),
        "Preset file is empty"
    );
}

// ---------------------------------------------------------------------------
// Data folder
// ---------------------------------------------------------------------------

#[test]
fn the_data_files_and_folders_keep_their_names() {
    assert_eq!(APP_DIR_NAME, "Roblox Account Manager");
    assert_eq!(PORTABLE_MARKER, "portable.txt");
    assert_eq!(DATA_DIR_ENV, "RAM_DATA_DIR");
    assert_eq!(
        DATA_FILES,
        &[
            "AccountData.json",
            "AccountData.key",
            "RAMSettings.ini",
            "RAMTheme.ini",
            "RAMThemePresets.json",
            "RAMScripts.json",
            "RAMAvatars.json",
            "RAMNotes.json",
            "RAMGameLists.json",
            "RAMLaunchPresets.json",
            "RAMRecordings.json",
            "RAMSessionHistory.jsonl",
            "AccountControlData.json",
            "RAMDiscordStats.json",
        ]
    );
    assert_eq!(DATA_DIRS, &["RAMThemeFonts", "python", "javascript"]);
}

#[test]
fn the_data_folder_precedence_is_env_then_portable_then_profile_then_exe() {
    let exe = PathBuf::from("C:/exe");
    let profile = Some(PathBuf::from("C:/profile/Roblox Account Manager"));
    assert_eq!(decide_data_dir(Some(PathBuf::from("D:/x")), true, profile.clone(), exe.clone()), PathBuf::from("D:/x"));
    assert_eq!(decide_data_dir(Some(PathBuf::new()), false, profile.clone(), exe.clone()), profile.clone().unwrap());
    assert_eq!(decide_data_dir(None, true, profile.clone(), exe.clone()), exe);
    assert_eq!(decide_data_dir(None, false, profile.clone(), exe.clone()), profile.unwrap());
    assert_eq!(decide_data_dir(None, false, None, exe.clone()), exe);
}

#[test]
fn migration_copies_missing_files_and_never_overwrites_or_deletes() {
    let from = TempDir::new("migrate-from");
    let to = TempDir::new("migrate-to");
    fs::write(from.join("RAMSettings.ini"), "[General]\nA=1\n").unwrap();
    fs::write(from.join("RAMTheme.ini"), "old theme").unwrap();
    fs::write(from.join("unrelated.txt"), "x").unwrap();
    fs::create_dir_all(from.join("RAMThemeFonts/sub")).unwrap();
    fs::write(from.join("RAMThemeFonts/sub/a.ttf"), "f").unwrap();
    fs::write(to.join("RAMTheme.ini"), "new theme").unwrap();

    let migrated = migrate_data_files(&from.0, &to.0);
    assert_eq!(migrated, vec!["RAMSettings.ini".to_string(), "RAMThemeFonts".to_string()]);
    assert_eq!(read(&to.join("RAMTheme.ini")), "new theme");
    assert_eq!(read(&to.join("RAMThemeFonts/sub/a.ttf")), "f");
    assert!(!to.join("unrelated.txt").exists());
    assert!(from.join("RAMSettings.ini").exists());
    assert!(migrate_data_files(&from.0, &from.0).is_empty());
}
