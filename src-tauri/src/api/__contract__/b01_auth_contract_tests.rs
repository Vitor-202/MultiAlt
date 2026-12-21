//! B01 contract: the Roblox authentication calls (`api/auth.rs`) — what each
//! request carries (host, path, method, headers, body encoding) and how each
//! answer is read (account info, CSRF token, ticket, refreshed cookie,
//! credential errors). Every request goes to the shared mock server through
//! `endpoints::host`; nothing reaches Roblox. See
//! docs/gpl-rewrite/specs/B01-accounts-crypto-login-backup.md, section 10.
//! Declared at the end of `api/auth.rs`, so `super` is `crate::api::auth`.
//! Each test uses its own `b01-` cookie, so its mocks never answer another test.

#![allow(dead_code)]

use super::*;
use crate::api::endpoints::test_support::{cookie_of, mock_path, mock_server, mount_csrf};
use wiremock::matchers::{body_json, body_string, header, method, path};
use wiremock::{Mock, ResponseTemplate};

include!("../../commands/__contract__/b01_source_scan.rs");

#[tokio::test]
async fn validate_cookie_reads_the_account_page_with_the_cookie_header() {
    let server = mock_server().await;
    Mock::given(method("GET"))
        .and(path(mock_path("www", "/my/account/json")))
        .and(header("cookie", ".ROBLOSECURITY=b01-validate"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "UserId": 4242, "Name": "b01_user", "DisplayName": "B01 User"
        })))
        .mount(server)
        .await;
    let info = validate_cookie("b01-validate").await.expect("info");
    assert_eq!((info.user_id, info.name.as_str(), info.display_name.as_str()), (4242, "b01_user", "B01 User"));
    assert_eq!(info.user_email, None);
    assert!(!info.is_email_verified && !info.user_above_13);
    assert_eq!(info.age_bracket, 0);
    let json = serde_json::to_value(&info).unwrap();
    assert_eq!(json["user_id"], 4242, "the screen reads snake_case keys");
    assert_eq!(json["name"], "b01_user");
}

#[tokio::test]
async fn a_refused_cookie_names_the_status() {
    let server = mock_server().await;
    Mock::given(method("GET"))
        .and(path(mock_path("www", "/my/account/json")))
        .and(header("cookie", cookie_of("b01-dead")))
        .respond_with(ResponseTemplate::new(401))
        .mount(server)
        .await;
    assert_eq!(validate_cookie("b01-dead").await.unwrap_err(), "Invalid cookie (status 401)");
}

#[tokio::test]
async fn a_moderated_account_is_identified_through_the_users_api() {
    let server = mock_server().await;
    Mock::given(method("GET"))
        .and(path(mock_path("www", "/my/account/json")))
        .and(header("cookie", cookie_of("b01-moderated")))
        .respond_with(ResponseTemplate::new(302).insert_header("location", "https://www.roblox.com/not-approved"))
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(path(mock_path("users", "/v1/users/authenticated")))
        .and(header("cookie", cookie_of("b01-moderated")))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({"id": 77, "name": "banned_one", "displayName": ""})))
        .mount(server)
        .await;
    let info = validate_cookie("b01-moderated").await.expect("info");
    assert_eq!((info.user_id, info.name.as_str(), info.display_name.as_str()), (77, "banned_one", "banned_one"));
}

#[tokio::test]
async fn the_csrf_token_comes_from_the_ticket_endpoint_header() {
    let server = mock_server().await;
    Mock::given(method("POST"))
        .and(path(mock_path("auth", "/v1/authentication-ticket/")))
        .and(header("cookie", cookie_of("b01-csrf")))
        // 20/12/2026: o cabeçalho legado `RBXAuthenticationNegotiation` não sai mais.
        .and(|req: &wiremock::Request| !req.headers.contains_key("rbxauthenticationnegotiation"))
        .respond_with(ResponseTemplate::new(403).insert_header("x-csrf-token", "b01-token"))
        .mount(server)
        .await;
    assert_eq!(get_csrf_token("b01-csrf").await.unwrap(), "b01-token");
}

#[tokio::test]
async fn the_ticket_request_carries_csrf_negotiation_and_the_site_referer() {
    let server = mock_server().await;
    mount_csrf("b01-ticket", "csrf-b01-ticket").await;
    Mock::given(method("POST"))
        .and(path(mock_path("auth", "/v1/authentication-ticket/")))
        .and(header("cookie", cookie_of("b01-ticket")))
        .and(header("x-csrf-token", "csrf-b01-ticket"))
        // 20/12/2026: o cabeçalho legado `RBXAuthenticationNegotiation` não sai mais.
        .and(|req: &wiremock::Request| !req.headers.contains_key("rbxauthenticationnegotiation"))
        // 06/12/2026: o Referer é a página inicial do site, não mais o Blox Fruits fixo.
        .and(header("referer", format!("{}/", crate::api::endpoints::host("www")).as_str()))
        .respond_with(ResponseTemplate::new(200).insert_header("rbx-authentication-ticket", "B01-TICKET"))
        .mount(server)
        .await;
    assert_eq!(get_auth_ticket("b01-ticket").await.unwrap(), "B01-TICKET");
}

#[tokio::test]
async fn signing_out_other_sessions_posts_an_empty_object_and_keeps_the_new_cookie() {
    let server = mock_server().await;
    mount_csrf("b01-logout", "csrf-b01-logout").await;
    Mock::given(method("POST"))
        .and(path(mock_path("auth", "/v1/logoutfromallsessionsandreauthenticate")))
        .and(header("cookie", cookie_of("b01-logout")))
        .and(header("x-csrf-token", "csrf-b01-logout"))
        .and(body_string("{}"))
        .respond_with(ResponseTemplate::new(200).insert_header(
            "set-cookie",
            ".ROBLOSECURITY=B01-RENEWED; domain=.roblox.com; path=/; secure; httponly",
        ))
        .mount(server)
        .await;
    let result = log_out_other_sessions("b01-logout").await.unwrap();
    assert!(result.success);
    assert_eq!(result.new_cookie.as_deref(), Some("B01-RENEWED"));
}

#[tokio::test]
async fn a_password_change_is_a_form_post_and_returns_the_rotated_cookie() {
    let server = mock_server().await;
    mount_csrf("b01-pw", "csrf-b01-pw").await;
    Mock::given(method("POST"))
        .and(path(mock_path("auth", "/v2/user/passwords/change")))
        .and(header("cookie", cookie_of("b01-pw")))
        .and(header("x-csrf-token", "csrf-b01-pw"))
        .and(header("content-type", "application/x-www-form-urlencoded"))
        .and(body_string("currentPassword=a%26b%3Dc&newPassword=n%20e%2Bw%3A1"))
        .respond_with(ResponseTemplate::new(200).insert_header("set-cookie", ".ROBLOSECURITY=B01-PW-NEW; path=/"))
        .mount(server)
        .await;
    assert_eq!(change_password("b01-pw", "a&b=c", "n e+w:1").await.unwrap().as_deref(), Some("B01-PW-NEW"));
}

#[tokio::test]
async fn a_password_change_says_whether_it_may_have_happened() {
    let server = mock_server().await;
    mount_csrf("b01-pw-4xx", "csrf-4xx").await;
    Mock::given(method("POST"))
        .and(path(mock_path("auth", "/v2/user/passwords/change")))
        .and(header("cookie", cookie_of("b01-pw-4xx")))
        .respond_with(ResponseTemplate::new(403).set_body_json(serde_json::json!({"errors": [{"message": "Password is too simple"}]})))
        .mount(server)
        .await;
    let failure = change_password_attempt("b01-pw-4xx", "old", "new").await.unwrap_err();
    assert_eq!(failure.message, "credential-error:invalid-new-password:403:Password is too simple");
    assert!(!failure.maybe_changed, "a 4xx is a sure refusal");

    mount_csrf("b01-pw-5xx", "csrf-5xx").await;
    Mock::given(method("POST"))
        .and(path(mock_path("auth", "/v2/user/passwords/change")))
        .and(header("cookie", cookie_of("b01-pw-5xx")))
        .respond_with(ResponseTemplate::new(503))
        .mount(server)
        .await;
    let failure = change_password_attempt("b01-pw-5xx", "old", "new").await.unwrap_err();
    assert!(failure.maybe_changed, "a server error may have changed it");
    assert_eq!(failure.message, "credential-error:unknown:503:");
}

#[tokio::test]
async fn an_email_change_is_a_form_post_with_the_current_password() {
    let server = mock_server().await;
    mount_csrf("b01-email", "csrf-b01-email").await;
    Mock::given(method("POST"))
        .and(path(mock_path("accountsettings", "/v1/email")))
        .and(header("cookie", cookie_of("b01-email")))
        .and(header("content-type", "application/x-www-form-urlencoded"))
        .and(body_string("password=p%26w&emailAddress=a%2Bb%40example.com"))
        .respond_with(ResponseTemplate::new(200))
        .mount(server)
        .await;
    change_email("b01-email", "p&w", "a+b@example.com").await.expect("changed");
}

#[tokio::test]
async fn the_pin_unlock_is_a_form_post_and_only_four_characters_are_sent() {
    assert_eq!(unlock_pin("b01-pin", "123").await.unwrap_err(), "Pin must be 4 digits");
    let server = mock_server().await;
    mount_csrf("b01-pin", "csrf-b01-pin").await;
    Mock::given(method("POST"))
        .and(path(mock_path("auth", "/v1/account/pin/unlock")))
        .and(header("cookie", cookie_of("b01-pin")))
        .and(body_string("pin=1234"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({"isEnabled": true, "unlockedUntil": 300})))
        .mount(server)
        .await;
    assert!(unlock_pin("b01-pin", "1234").await.unwrap());
}

#[tokio::test]
async fn the_display_name_and_about_text_go_as_json() {
    let server = mock_server().await;
    mount_csrf("b01-name", "csrf-b01-name").await;
    Mock::given(method("PATCH"))
        .and(path(mock_path("users", "/v1/users/555/display-names")))
        .and(header("cookie", cookie_of("b01-name")))
        .and(body_json(serde_json::json!({"newDisplayName": "New Name"})))
        .respond_with(ResponseTemplate::new(200))
        .mount(server)
        .await;
    set_display_name("b01-name", 555, "New Name").await.expect("display name");

    mount_csrf("b01-about", "csrf-b01-about").await;
    Mock::given(method("POST"))
        .and(path(mock_path("users", "/v1/description")))
        .and(header("cookie", cookie_of("b01-about")))
        .and(body_json(serde_json::json!({"description": "hello"})))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({"description": "####o"})))
        .mount(server)
        .await;
    assert_eq!(set_description("b01-about", "hello").await.unwrap(), "####o", "what Roblox saved");
    assert_eq!(PROFILE_DESCRIPTION_MAX, 1000);
}

#[tokio::test]
async fn quick_login_codes_are_six_digits_sent_as_json() {
    assert_eq!(quick_login_enter_code("b01-ql", "12345").await.unwrap_err(), "Code must be 6 digits");
    assert_eq!(quick_login_validate_code("b01-ql", "1234567").await.unwrap_err(), "Code must be 6 digits");
    let server = mock_server().await;
    mount_csrf("b01-ql", "csrf-b01-ql").await;
    Mock::given(method("POST"))
        .and(path(mock_path("apis", "/auth-token-service/v1/login/enterCode")))
        .and(header("cookie", cookie_of("b01-ql")))
        .and(body_json(serde_json::json!({"code": "123456"})))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({"deviceInfo": "PC"})))
        .mount(server)
        .await;
    let answer = quick_login_enter_code("b01-ql", "123-456").await.unwrap();
    assert_eq!(answer["deviceInfo"], "PC");
}

#[test]
fn credential_errors_keep_their_prefix_kind_status_and_detail() {
    assert_eq!(CREDENTIAL_ERROR_PREFIX, "credential-error");
    let body = r#"{"errors":[{"message":"Incorrect password: try again"}]}"#;
    assert_eq!(
        classify_credential_failure(400, None, false, body),
        "credential-error:wrong-current-password:400:Incorrect password - try again"
    );
    assert_eq!(classify_credential_failure(429, None, false, ""), "credential-error:rate-limited:429:");
    assert_eq!(
        classify_credential_failure(403, Some("twostepverification"), true, ""),
        "credential-error:verification-2sv:403:"
    );
    let expired = classify_credential_failure(401, None, false, r#"{"errors":[{"message":"Authorization has been denied for this request."}]}"#);
    assert_eq!(expired, "credential-error:session-expired:401:");
}

#[test]
fn the_auth_calls_reach_roblox_only_through_endpoints_host() {
    let src = b01_production(&b01_read("api/auth.rs"));
    for host in ["https://www.roblox.com", "https://auth.roblox.com", "https://users.roblox.com", "https://apis.roblox.com", "https://accountsettings.roblox.com"] {
        assert!(!src.contains(host), "{host} must come from endpoints::host");
    }
}
