//! B01 contract: the per-account Roblox commands (`commands/account_api.rs`),
//! `get_cookie` (`commands/account_helpers.rs`) and the Quick Login commands
//! (`commands/quick_login.rs`). Command names and arguments, which commands
//! may renew the session (the renewal signs the account out of every other
//! session, so reads never do it), the session-error signals, and how a
//! password or cookie the Roblox side confirmed is stored. See
//! docs/gpl-rewrite/specs/B01-accounts-crypto-login-backup.md, sections 9–11.
//!
//! Declared at the end of `commands/account_api.rs`, which `lib.rs` pulls in
//! with `include!`, so `super` is the crate root. No network: the helpers are
//! driven with closures, and the command bodies are read from the source.

#![allow(dead_code)]

use super::*;

include!("b01_source_scan.rs");
include!("../../data/__contract__/b01_fixtures.rs");

const API_FILE: &str = "commands/account_api.rs";

fn api_src() -> String {
    b01_production(&b01_read(API_FILE))
}

fn args(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
}

struct Store {
    _dir: B01Dir,
    store: AccountStore,
}

/// A store in a temp folder, never unlocked: it saves plain JSON there, which
/// is all these checks need (no key derivation, no real data).
fn store_with(accounts: &[(i64, &str, &str)]) -> Store {
    let dir = B01Dir::new("api");
    let store = AccountStore::new(dir.path("AccountData.json"));
    for (id, cookie, password) in accounts {
        let mut a = data::accounts::Account::new(cookie.to_string(), format!("user{id}"), *id);
        a.replace_password(password);
        store.add(a).unwrap();
    }
    Store { _dir: dir, store }
}

fn stored(s: &Store, id: i64) -> data::accounts::Account {
    s.store.get_all().unwrap().into_iter().find(|a| a.user_id == id).unwrap()
}

// ---- IPC surface -----------------------------------------------------------------

fn commands() -> Vec<(&'static str, bool, Vec<(String, String)>)> {
    vec![
        ("resolve_join_link", true, args(&[("user_id", "i64"), ("link", "String")])),
        ("validate_cookie", true, args(&[("cookie", "String")])),
        ("get_csrf_token", true, args(&[("user_id", "i64")])),
        ("get_auth_ticket", true, args(&[("user_id", "i64")])),
        ("check_pin", true, args(&[("user_id", "i64")])),
        ("unlock_pin", true, args(&[("user_id", "i64"), ("pin", "String")])),
        // 14/12/2026: `confirmed` é o segundo "sim" da conta que está jogando.
        ("refresh_cookie", true, args(&[("user_id", "i64"), ("confirmed", "Option<bool>")])),
        ("get_robux", true, args(&[("user_id", "i64")])),
        ("get_user_info", true, args(&[("user_id", "i64")])),
        ("get_user_profile_card", true, args(&[("user_id", "i64")])),
        ("lookup_user", true, args(&[("username", "String")])),
        ("send_friend_request", true, args(&[("user_id", "i64"), ("target_user_id", "i64")])),
        ("block_user", true, args(&[("user_id", "i64"), ("target_user_id", "i64")])),
        ("unblock_user", true, args(&[("user_id", "i64"), ("target_user_id", "i64")])),
        ("get_blocked_users", true, args(&[("user_id", "i64")])),
        ("unblock_all_users", true, args(&[("user_id", "i64")])),
        ("set_follow_privacy", true, args(&[("user_id", "i64"), ("privacy", "String")])),
        ("get_private_server_invite_privacy", true, args(&[("user_id", "i64")])),
        ("set_private_server_invite_privacy", true, args(&[("user_id", "i64"), ("privacy", "String")])),
        ("set_avatar", true, args(&[("user_id", "i64"), ("avatar_json", "serde_json::Value")])),
        ("get_outfits", true, args(&[("target_user_id", "i64")])),
        ("get_outfit_details", true, args(&[("outfit_id", "i64")])),
        ("get_place_details", true, args(&[("place_ids", "Vec<i64>"), ("user_id", "Option<i64>")])),
        ("get_servers", true, args(&[("place_id", "i64"), ("server_type", "String"), ("cursor", "Option<String>"), ("user_id", "Option<i64>"), ("sort_order", "Option<String>"), ("exclude_full", "Option<bool>")])),
        ("get_private_servers", true, args(&[("user_id", "i64"), ("place_id", "i64"), ("cursor", "Option<String>")])),
        ("join_game_instance", true, args(&[("user_id", "i64"), ("place_id", "i64"), ("game_id", "String"), ("is_teleport", "bool")])),
        ("join_game", true, args(&[("user_id", "i64"), ("place_id", "i64")])),
        // 20/11/2026 (auditoria A-03): a tela nao tem mais cookie para mandar; vai o id da conta.
        ("search_games", true, args(&[("user_id", "Option<i64>"), ("keyword", "String"), ("start", "i32")])),
        ("get_universe_places", true, args(&[("universe_id", "i64"), ("user_id", "Option<i64>")])),
        ("parse_private_server_link_code", true, args(&[("user_id", "i64"), ("place_id", "i64"), ("link_code", "String")])),
        ("batch_thumbnails", true, args(&[("requests", "Vec<api::roblox::ThumbnailRequest>")])),
        ("get_avatar_headshots", true, args(&[("user_ids", "Vec<i64>"), ("size", "String")])),
        ("get_asset_thumbnails", true, args(&[("asset_ids", "Vec<i64>"), ("size", "String"), ("user_id", "Option<i64>")])),
        ("get_asset_details", true, args(&[("asset_id", "i64"), ("user_id", "Option<i64>")])),
        ("purchase_product", true, args(&[("user_id", "i64"), ("product_id", "i64"), ("expected_price", "i64"), ("expected_seller_id", "i64")])),
        // 20/11/2026 (auditoria A-03): `use_saved_password` — a senha atual guardada e lida aqui, a tela nao a tem.
        ("change_password", true, args(&[("user_id", "i64"), ("current_password", "String"), ("new_password", "String"), ("use_saved_password", "Option<bool>")])),
        ("change_email", true, args(&[("user_id", "i64"), ("password", "String"), ("new_email", "String"), ("use_saved_password", "Option<bool>")])),
        ("set_display_name", true, args(&[("user_id", "i64"), ("display_name", "String")])),
        ("set_profile_description", true, args(&[("user_id", "i64"), ("description", "String")])),
        ("quick_login_enter_code", true, args(&[("user_id", "i64"), ("code", "String")])),
        ("quick_login_validate_code", true, args(&[("user_id", "i64"), ("code", "String")])),
        ("begin_bulk_credentials", false, args(&[])),
        ("change_password_random", true, args(&[("user_id", "i64"), ("current_password", "String"), ("use_saved_password", "Option<bool>")])),
        // 20/11/2026 (auditoria A-03): o estado do e-mail pelo id da conta (antes a tela mandava o cookie ao `validate_cookie`).
        ("get_account_email_verified", true, args(&[("user_id", "i64")])),
    ]
}

#[test]
fn the_quick_login_commands_keep_their_names_and_take_no_arguments() {
    let src = b01_production(&b01_read("commands/quick_login.rs"));
    for (name, is_async) in [("add_by_quick_login_start", true), ("add_by_quick_login_poll", true), ("add_by_quick_login_cancel", false)] {
        assert!(b01_is_command(&src, name), "{name}");
        assert_eq!(b01_signature(&src, name).0, is_async, "{name} async");
        assert!(b01_ipc_args(&src, name).is_empty(), "{name} takes nothing from the screen");
        assert!(b01_registered(name), "{name}");
    }
}

/// Decisão D6 da reescrita (17/11/2026): o diagnóstico `test_auth` (sem
/// chamador; devolvia pedaços do CSRF e do ticket de qualquer cookie) saiu do
/// código e da ponte. Era um dos comandos desta lista antes da decisão.
#[test]
fn the_test_auth_diagnostic_is_gone() {
    let src = api_src();
    assert!(!b01_is_command(&src, "test_auth"));
    assert!(!b01_registered("test_auth"));
}

// ---- who may renew the session ---------------------------------------------------

/// Reads: never renew the session (renewing signs out every other session of
/// the account and can drop open Roblox clients).
const READS: &[&str] = &[
    "resolve_join_link",
    "get_csrf_token",
    "get_auth_ticket",
    "check_pin",
    "get_robux",
    "get_blocked_users",
    "get_private_server_invite_privacy",
    "get_private_servers",
    // F-20 (fiscalização v3): ler o código de um link privado é leitura.
    "parse_private_server_link_code",
];

/// Actions on the account: renew once on a session error and retry.
const ACTIONS: &[&str] = &[
    "unlock_pin",
    "send_friend_request",
    "block_user",
    "unblock_user",
    "unblock_all_users",
    "set_follow_privacy",
    "set_private_server_invite_privacy",
    "set_avatar",
    "join_game_instance",
    "join_game",
    "purchase_product",
    "change_password",
    "change_email",
    "set_display_name",
    "set_profile_description",
    "quick_login_enter_code",
    "quick_login_validate_code",
];

/// No saved session needed (anonymous, a pasted cookie, or the account's
/// cookie only when it is there): never renew.
const NO_SESSION: &[&str] = &[
    "validate_cookie",
    "get_user_info",
    "get_user_profile_card",
    "lookup_user",
    "get_outfits",
    "get_outfit_details",
    "get_place_details",
    "get_servers",
    "search_games",
    "get_universe_places",
    "batch_thumbnails",
    "get_avatar_headshots",
    "get_asset_thumbnails",
    "get_asset_details",
    // 20/11/2026 (auditoria A-03): le o estado do e-mail com a sessao guardada.
    "get_account_email_verified",
];

#[test]
fn reads_never_renew_the_session() {
    let src = api_src();
    for name in READS {
        let body = b01_fn_text(&src, name);
        assert!(
            body.contains("read_without_refresh")
                || body.contains("auth_ticket_without_refresh")
                || body.contains("get_private_servers_inner")
                || body.contains("email_verified_in"),
            "{name} reads without renewing: {body}"
        );
        assert!(!body.contains("run_with_session_retry") && !body.contains("refresh_account_session"), "{name}: {body}");
    }
    for inner in ["auth_ticket_without_refresh", "get_private_servers_inner", "email_verified_in"] {
        let body = b01_fn_text(&src, inner);
        assert!(body.contains("read_without_refresh") && !body.contains("run_with_session_retry"), "{inner}");
    }
    let body = b01_fn_text(&src, "read_without_refresh");
    assert!(!body.contains("refresh_account_session") && !body.contains("run_with_session_retry"), "{body}");
}

#[test]
fn actions_renew_at_most_through_the_retry_helper() {
    let src = api_src();
    for name in ACTIONS {
        let body = b01_fn_text(&src, name);
        assert!(body.contains("run_with_session_retry"), "{name}: {body}");
        assert!(!body.contains("refresh_account_session"), "{name} never renews by itself");
    }
    for name in NO_SESSION {
        let body = b01_fn_text(&src, name);
        assert!(!body.contains("run_with_session_retry") && !body.contains("refresh_account_session"), "{name}: {body}");
    }
    let body = b01_fn_text(&src, "refresh_cookie");
    assert!(body.contains("refresh_account_session"), "the explicit 'Sign out of other sessions' renews");
    // Nobody else in the file calls the renewal directly.
    let callers: Vec<&str> = src
        .lines()
        .filter(|l| l.contains("refresh_account_session(") && !l.trim_start().starts_with("async fn") && !l.trim_start().starts_with("//"))
        .collect();
    assert_eq!(callers.len(), 2, "run_with_session_retry and refresh_cookie only: {callers:#?}");
}

#[test]
fn a_read_hands_over_the_saved_cookie_and_passes_errors_through_untouched() {
    let s = store_with(&[(1, "cookie-one", "pw")]);
    let before = stored(&s, 1);
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let seen = std::sync::Mutex::new(String::new());
    let result: Result<(), String> = rt.block_on(read_without_refresh(&s.store, 1, |cookie| {
        *seen.lock().unwrap() = cookie;
        async { Err("Unauthorized (status 401)".to_string()) }
    }));
    assert_eq!(result.unwrap_err(), "Unauthorized (status 401)", "a session error is not turned into a renewal");
    assert_eq!(*seen.lock().unwrap(), "cookie-one");
    let after = stored(&s, 1);
    assert_eq!(after.security_token, before.security_token);
    assert_eq!(after.last_attempted_refresh, before.last_attempted_refresh, "no renewal was attempted");
}

#[test]
fn an_action_that_fails_for_another_reason_is_not_retried() {
    let s = store_with(&[(2, "cookie-two", "pw")]);
    let before = stored(&s, 2);
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let calls = std::sync::atomic::AtomicUsize::new(0);
    let result: Result<i32, String> = rt.block_on(run_with_session_retry(&s.store, 2, |cookie| {
        calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        async move {
            assert_eq!(cookie, "cookie-two");
            Err("Failed (status 500)".to_string())
        }
    }));
    assert_eq!(result.unwrap_err(), "Failed (status 500)");
    assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
    assert_eq!(stored(&s, 2).last_attempted_refresh, before.last_attempted_refresh);

    let ok: Result<i32, String> = rt.block_on(run_with_session_retry(&s.store, 2, |_| async { Ok(7) }));
    assert_eq!(ok.unwrap(), 7);
    let missing: Result<i32, String> = rt.block_on(run_with_session_retry(&s.store, 99, |_| async { Ok(7) }));
    assert_eq!(missing.unwrap_err(), "Account 99 not found");
}

#[test]
fn every_session_error_signal_is_recognised_in_any_case() {
    for text in [
        "Request failed (status 401)",
        "[401 Unauthorized] {}",
        "UNAUTHORIZED",
        "User is not authenticated",
        "not authenticated",
        "Invalid cookie (status 403)",
        "Authorization has been denied for this request.",
        r#"{"errors":[{"code":9002}]}"#,
        r#"{"code":9002,"message":"x"}"#,
        "error code 9002",
    ] {
        assert!(is_auth_session_error(text), "{text}");
    }
    for text in ["Failed (status 500)", "Too many requests (status 429)", "credential-error:wrong-current-password:400:x", "Roblox wants to verify this account (a CAPTCHA)."] {
        assert!(!is_auth_session_error(text), "{text}");
    }
    assert_eq!(session_relogin_error(), "Roblox invalidated this session. Re-login required.");
}

// ---- what a confirmed change stores ------------------------------------------------

#[test]
fn a_confirmed_new_password_is_stored_through_the_history() {
    let s = store_with(&[(3, "cookie-three", "old-pw")]);
    persist_password_update(&s.store, 3, "new-pw").unwrap();
    let a = stored(&s, 3);
    assert_eq!(a.password, "new-pw");
    assert_eq!(a.password_history, vec!["old-pw"]);
    assert_eq!(a.security_token, "cookie-three");
    persist_password_update(&s.store, 3, "").unwrap();
    assert_eq!(stored(&s, 3).password, "new-pw", "an empty password never replaces the saved one");
    assert_eq!(persist_password_update(&s.store, 4, "x").unwrap_err(), "Account 4 not found");
    assert!(b01_fn_text(&api_src(), "persist_password_update").contains("replace_password"));
}

#[test]
fn a_cookie_roblox_handed_back_replaces_the_saved_one_and_marks_the_session_valid() {
    let s = store_with(&[(5, "cookie-five", "pw")]);
    s.store.set_valid(5, false).unwrap();
    persist_cookie_update(&s.store, 5, "cookie-five-new").unwrap();
    let a = stored(&s, 5);
    assert_eq!((a.security_token.as_str(), a.valid, a.password.as_str()), ("cookie-five-new", true, "pw"));
}

#[test]
fn a_renewal_attempt_is_stamped_and_saved() {
    let s = store_with(&[(6, "c", "pw")]);
    let a = mark_refresh_attempt(&s.store, 6).unwrap();
    assert!((chrono::Utc::now() - a.last_attempted_refresh).num_seconds().abs() < 60);
    assert_eq!(stored(&s, 6).last_attempted_refresh, a.last_attempted_refresh);
}

#[test]
fn the_password_change_stores_the_new_password_only_after_roblox_confirmed() {
    let body = b01_fn_text(&api_src(), "change_password");
    let ask = body.find("run_with_session_retry").expect("asks Roblox");
    let store = body.find("persist_password_update").expect("stores the new password");
    assert!(ask < store, "{body}");
    assert!(body[ask..store].contains(".await?"), "a refused change stores nothing: {body}");
    assert!(!body.contains(".update(") && !body.contains("replace_password"), "only through persist_password_update");
    let body = b01_fn_text(&api_src(), "change_email");
    assert!(!body.contains("persist_password_update") && !body.contains("replace_password"), "the e-mail change never touches the stored password");
}

#[test]
fn no_account_api_code_writes_the_password_field_directly() {
    for file in [API_FILE, "commands/account_helpers.rs", "commands/quick_login.rs"] {
        let src = b01_production(&b01_read(file));
        assert!(!src.contains(".password ="), "{file}");
    }
}

#[test]
fn get_cookie_returns_the_saved_cookie_or_names_the_missing_account() {
    let s = store_with(&[(8, "cookie-eight", "")]);
    assert_eq!(get_cookie(&s.store, 8).unwrap(), "cookie-eight");
    assert_eq!(get_cookie(&s.store, 9).unwrap_err(), "Account 9 not found");
}

#[test]
fn friend_ids_lose_repeats_and_non_positive_ids_but_keep_their_order() {
    assert_eq!(dedupe_friend_ids(vec![5, 3, 5, 0, -1, 3, 9]), vec![5, 3, 9]);
}
