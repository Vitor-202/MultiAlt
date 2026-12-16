//! Contrato dos comandos do navegador e do `ChromiumManager` (lote B09).
//!
//! Ver `docs/gpl-rewrite/specs/B09-roblox-api.md` §5.4–§5.6 e §6. Este arquivo
//! **não** é reescrito. Filho de `chromium::commands`: os comandos Tauri em si
//! precisam de `AppHandle` e não rodam aqui; o contrato prende as regras puras
//! que eles usam (com o mesmo nome e assinatura na reescrita), o
//! `ChromiumManager` com processos de verdade (escondidos, sem navegador) e o
//! IPC: nomes, argumentos e registro no `lib.rs`.

use super::*;
use std::process::Stdio;
use std::sync::atomic::{AtomicUsize, Ordering};

// ------------------------------------------------------------ pure rules

#[test]
fn a_raw_cookie_is_reduced_to_the_token() {
    assert_eq!(normalize_security_token(".ROBLOSECURITY=abc; Path=/; HttpOnly"), "abc");
    assert_eq!(normalize_security_token("  .ROBLOSECURITY=\"tok\" ; Path=/"), "tok");
    assert_eq!(normalize_security_token("  \"quoted\"  "), "quoted");
    assert_eq!(normalize_security_token("_|WARNING:-DO-NOT-SHARE|_ABC"), "_|WARNING:-DO-NOT-SHARE|_ABC");
    assert_eq!(normalize_security_token("   "), "");
}

#[test]
fn the_roblox_pages_the_browser_opens() {
    assert_eq!(ROBLOX_LOGIN_URL, "https://www.roblox.com/login");
    assert_eq!(ROBLOX_HOME_URL, "https://www.roblox.com/home");
    assert_eq!(ROBLOX_COMMUNITIES_URL, "https://www.roblox.com/communities");
    assert_eq!(ROBLOX_NOT_APPROVED_URL, "https://www.roblox.com/not-approved");
    assert_eq!(ROBLOX_APPEALS_URL, "https://www.roblox.com/report-appeals");
}

#[test]
fn the_account_browser_opens_home_or_a_group_by_numeric_id() {
    assert_eq!(account_browser_start_url(None), "https://www.roblox.com/home");
    assert_eq!(account_browser_start_url(Some(9095200)), "https://www.roblox.com/communities/9095200");
    assert_eq!(account_browser_start_url(Some(0)), "https://www.roblox.com/home");
    assert_eq!(account_browser_start_url(Some(-5)), "https://www.roblox.com/home");
}

#[test]
fn the_login_window_starts_blank_when_it_has_work_to_do_first() {
    assert_eq!(login_start_url(false, false), ROBLOX_LOGIN_URL);
    assert_eq!(login_start_url(true, false), "about:blank");
    assert_eq!(login_start_url(false, true), "about:blank");
    assert_eq!(login_start_url(true, true), "about:blank");
}

#[test]
fn the_typed_password_goes_to_the_account_only_with_proof_it_is_the_same_account() {
    // CLAUDE.md, "Senha guardada nunca se perde", rule 3.
    assert_eq!(browser_login_password(Some("pw".into()), Some(9095300), 9095300).as_deref(), Some("pw"));
    assert_eq!(browser_login_password(Some("pw".into()), Some(9095301), 9095300), None);
    assert_eq!(browser_login_password(Some("pw".into()), None, 9095300), None);
    assert_eq!(browser_login_password(Some(String::new()), Some(9095300), 9095300), None);
    assert_eq!(browser_login_password(None, Some(9095300), 9095300), None);
}

#[test]
fn signing_in_again_must_land_in_the_same_account() {
    assert_eq!(relogin_identity_check(9095310, "me", 9095310, "renamed"), Ok(()));
    assert_eq!(
        relogin_identity_check(9095310, "me", 9095311, "other").unwrap_err(),
        "You signed in as other, not me. Nothing was changed — sign in to me instead."
    );
}

#[test]
fn the_private_window_watcher_wipes_only_its_own_closed_window() {
    assert_eq!(private_watch_step(Some(10), 10, true), PrivateWatch::Wait);
    assert_eq!(private_watch_step(Some(10), 10, false), PrivateWatch::Wipe);
    assert_eq!(private_watch_step(None, 10, false), PrivateWatch::Wipe);
    assert_eq!(private_watch_step(None, 10, true), PrivateWatch::Wipe);
    assert_eq!(private_watch_step(Some(11), 10, true), PrivateWatch::Stop, "another window owns the profile now");
    assert_eq!(private_watch_step(Some(11), 10, false), PrivateWatch::Stop);
}

#[test]
fn the_join_button_is_found_by_class_and_quoted_safely() {
    assert_eq!(GROUP_JOIN_BUTTON_SELECTOR, ".actions-btn-container .actions-btn");
    let script = group_join_click_script();
    assert!(script.contains("\".actions-btn-container .actions-btn\""), "{script}");
    assert!(script.contains("click()"));
}

#[test]
fn an_imported_account_serializes_in_snake_case() {
    let imported = ImportedAccount { user_id: 9095320, name: "b09".into(), moderated: true };
    assert_eq!(
        serde_json::to_value(&imported).unwrap(),
        serde_json::json!({ "user_id": 9095320, "name": "b09", "moderated": true })
    );
}

// ------------------------------------------------------------ profiles on disk

fn temp_dir(tag: &str) -> PathBuf {
    static N: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "b09-cmd-{}-{}-{}",
        tag,
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn wiping_a_profile_removes_it_and_a_missing_one_is_fine() {
    let root = temp_dir("wipe");
    let profile = root.join("9095330");
    std::fs::create_dir_all(profile.join("Default").join("Cache")).unwrap();
    std::fs::write(profile.join("Default").join("Cookies"), "x").unwrap();

    wipe_profile_dir(&profile).unwrap();
    assert!(!profile.exists());
    wipe_profile_dir(&profile).unwrap();
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn private_mode_clears_every_leftover_profile_folder_but_not_loose_files() {
    let root = temp_dir("leftovers");
    for name in ["9095340", "_login", "9095341"] {
        std::fs::create_dir_all(root.join(name).join("Default")).unwrap();
    }
    std::fs::write(root.join("readme.txt"), "keep").unwrap();

    wipe_private_profiles(&root);
    let left: Vec<String> = std::fs::read_dir(&root)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    assert_eq!(left, vec!["readme.txt".to_string()]);

    wipe_private_profiles(&root.join("does-not-exist"));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn the_login_settings_are_read_from_the_login_section() {
    let root = temp_dir("settings");
    let settings = SettingsStore::new(root.join("RAMSettings.ini"));
    assert!(!keeps_browser_data(&settings), "private (wiped) browser data is the default");
    assert_eq!(manual_binary_path(&settings), "");

    settings.set("Login", "PersistentProfile", "true").unwrap();
    settings.set("Login", "ManualBinaryPath", "C:/b09/chrome.exe").unwrap();
    assert!(keeps_browser_data(&settings));
    assert_eq!(manual_binary_path(&settings), "C:/b09/chrome.exe");
    let _ = std::fs::remove_dir_all(&root);
}

// ------------------------------------------------------------ manager

/// A hidden process that stays alive for a while (no window, no network).
fn sleeper(seconds: u32) -> std::process::Child {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        std::process::Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", &format!("Start-Sleep -Seconds {seconds}")])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
            .spawn()
            .unwrap()
    }
    #[cfg(not(target_os = "windows"))]
    {
        std::process::Command::new("sleep")
            .arg(seconds.to_string())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap()
    }
}

#[test]
fn the_login_key_can_never_be_a_roblox_user_id() {
    assert_eq!(LOGIN_KEY, i64::MIN);
}

#[test]
fn a_tracked_window_is_alive_until_killed_and_a_new_one_replaces_the_old() {
    let manager = ChromiumManager::new();
    assert!(!manager.is_alive(9095400));
    assert_eq!(manager.pid_of(9095400), None);

    let first = sleeper(60);
    let first_pid = first.id();
    manager.track(9095400, first);
    assert!(manager.is_alive(9095400));
    assert_eq!(manager.pid_of(9095400), Some(first_pid));

    let second = sleeper(60);
    let second_pid = second.id();
    manager.track(9095400, second);
    assert_eq!(manager.pid_of(9095400), Some(second_pid));
    assert!(manager.is_alive(9095400));

    manager.kill(9095400);
    assert!(!manager.is_alive(9095400));
    assert_eq!(manager.pid_of(9095400), None);
    // Killing what is not there is harmless.
    manager.kill(9095400);
}

#[test]
fn a_window_that_exited_by_itself_is_not_alive() {
    let manager = ChromiumManager::new();
    let mut quick = sleeper(0);
    let pid = quick.id();
    let _ = quick.wait();
    manager.track(9095401, quick);
    assert!(!manager.is_alive(9095401));
    assert_eq!(manager.pid_of(9095401), Some(pid), "still tracked until killed");
    manager.kill(9095401);
}

#[test]
fn closing_the_login_window_keeps_the_cookie_and_closing_the_session_forgets_everything() {
    let manager = ChromiumManager::new();
    manager.track(LOGIN_KEY, sleeper(60));
    manager.set_login_cookie(Some("COOKIE-B09".into()));
    manager.set_login_password(Some("PW-B09".into()));

    manager.close_login_window();
    assert!(!manager.is_alive(LOGIN_KEY));
    assert_eq!(manager.login_cookie().as_deref(), Some("COOKIE-B09"));

    manager.track(LOGIN_KEY, sleeper(60));
    manager.close_login_session();
    assert!(!manager.is_alive(LOGIN_KEY));
    assert_eq!(manager.login_cookie(), None);
    assert_eq!(manager.take_login_password(), None);
}

#[test]
fn the_login_password_is_handed_out_once() {
    let manager = ChromiumManager::new();
    manager.set_login_password(Some("PW-B09".into()));
    assert_eq!(manager.take_login_password().as_deref(), Some("PW-B09"));
    assert_eq!(manager.take_login_password(), None);
}

// ------------------------------------------------------------ IPC

/// The parameters of `fn <name>(...)` in `source`, without the ones Tauri
/// injects (`State<...>`, `AppHandle`).
fn command_params(source: &str, name: &str) -> Option<Vec<String>> {
    let compact: String = source.split_whitespace().collect::<Vec<_>>().join(" ");
    let needle = format!("fn {name}(");
    let start = compact.find(&needle)? + needle.len();
    let mut depth_paren = 1i32;
    let mut depth_angle = 0i32;
    let mut current = String::new();
    let mut params = Vec::new();
    for ch in compact[start..].chars() {
        match ch {
            '(' => depth_paren += 1,
            ')' => {
                depth_paren -= 1;
                if depth_paren == 0 {
                    params.push(std::mem::take(&mut current));
                    break;
                }
            }
            '<' => depth_angle += 1,
            '>' => depth_angle -= 1,
            ',' if depth_paren == 1 && depth_angle == 0 => {
                params.push(std::mem::take(&mut current));
                continue;
            }
            _ => {}
        }
        current.push(ch);
    }
    Some(
        params
            .into_iter()
            .map(|param| param.trim().to_owned())
            .filter(|p| !p.is_empty())
            .filter(|p| !p.contains("State<") && !p.contains("AppHandle"))
            .map(|p| p.split(':').next().unwrap().trim().trim_start_matches("mut ").to_string())
            .collect(),
    )
}

const LIB_RS: &str = include_str!("../../lib.rs");
const IMAGE_CACHE_RS: &str = include_str!("../../commands/image_cache.rs");
const CHROMIUM_COMMANDS_RS: &str = include_str!("../commands.rs");

/// The commands the UI invokes: (registered name in `lib.rs`, file, arguments).
const COMMANDS: &[(&str, &str, &[&str])] = &[
    ("batched_get_image", "image_cache", &["target_id", "thumbnail_type", "size", "format"]),
    ("batched_get_avatar_headshots", "image_cache", &["user_ids", "size"]),
    ("batched_get_game_icon", "image_cache", &["place_id", "user_id"]),
    ("batched_get_game_info", "image_cache", &["place_id", "user_id"]),
    ("get_cached_thumbnail", "image_cache", &["target_id", "thumbnail_type", "size"]),
    ("clear_image_cache", "image_cache", &[]),
    ("invalidate_avatar_headshots", "image_cache", &["user_ids"]),
    ("is_browser_ready", "chromium", &[]),
    ("ensure_browser", "chromium", &["force"]),
    ("open_account_browser", "chromium", &["user_id", "group_id", "appeals", "restriction"]),
    ("open_login_browser", "chromium", &[]),
    ("extract_browser_cookie", "chromium", &[]),
    ("close_login_browser", "chromium", &[]),
    ("extract_browser_login_password", "chromium", &[]),
    ("import_userpass", "chromium", &["username", "password"]),
    ("relogin_account", "chromium", &["user_id"]),
];

#[test]
fn every_command_keeps_its_name_its_arguments_and_its_registration() {
    let handler_start = LIB_RS.find("generate_handler!").expect("lib.rs registers commands");
    let handlers = &LIB_RS[handler_start..];
    for (name, file, expected) in COMMANDS {
        let (source, registered) = match *file {
            "image_cache" => (IMAGE_CACHE_RS, name.to_string()),
            _ => (CHROMIUM_COMMANDS_RS, format!("chromium::commands::{name}")),
        };
        let params = command_params(source, name).unwrap_or_else(|| panic!("`fn {name}` is gone from its file"));
        assert_eq!(params, expected.iter().map(|s| s.to_string()).collect::<Vec<_>>(), "arguments of `{name}`");
        let listed = handlers
            .split(|c: char| c == ',' || c.is_whitespace())
            .any(|token| token == registered);
        assert!(listed, "`{registered}` is not registered in generate_handler!");
    }
}

#[test]
fn the_command_files_stay_where_lib_rs_includes_them() {
    assert!(LIB_RS.contains("include!(\"commands/image_cache.rs\")"));
    assert!(CHROMIUM_COMMANDS_RS.contains("#[tauri::command]"));
}
