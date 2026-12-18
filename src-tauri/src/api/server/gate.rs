//! The checks in front of every route, and the two password rules the routes
//! use.
//!
//! Order of the gate: request from a web page → locked PRO build → caller from
//! another machine without `AllowExternalConnections` → the global password
//! (`EveryRequestRequiresPassword`, every route but `/Running`).

use super::reply::{Answer, Version};
use super::request::{query_pairs, ApiState, Ctx};
use axum::extract::{ConnectInfo, Request, State};
use axum::http::{HeaderMap, StatusCode};
use axum::middleware::Next;
use axum::response::Response;
use std::net::SocketAddr;

/// Below this the server refuses everything that asks for a password.
const MIN_PASSWORD_CHARS: usize = 6;

const FROM_WEB_PAGE: &str = "Requests from web pages are not allowed";
const LOCKED: &str = "MultiAlt PRO needs a valid key on this PC";
const EXTERNAL: &str = "External connections are not allowed";
const GLOBAL_PASSWORD: &str = "Invalid Password, make sure your password contains 6 or more characters";
const WRONG_PASSWORD: &str = "Invalid password";

/// Browsers mark what a page sends: an `Origin` header (any value), or a
/// `Sec-Fetch-Site` other than `none` (`none` is the user typing the address).
/// Local programs, curl and scripts send neither.
fn sent_by_a_web_page(headers: &HeaderMap) -> bool {
    if headers.contains_key("origin") {
        return true;
    }
    headers
        .get("sec-fetch-site")
        .map(|v| !String::from_utf8_lossy(v.as_bytes()).trim().eq_ignore_ascii_case("none"))
        .unwrap_or(false)
}

/// The configured password, if it is long enough to count.
fn usable_password(state: &ApiState) -> Option<String> {
    let password = state.settings.get_string("WebServer", "Password");
    (password.chars().count() >= MIN_PASSWORD_CHARS).then_some(password)
}

/// The script's own header for the password (`Authorization: Bearer` works too).
const PASSWORD_HEADER: &str = "x-multialt-password";

/// The password sent in a header (auditoria A-05): `X-MultiAlt-Password: <pw>`
/// or `Authorization: Bearer <pw>`; the own header wins when both come. The
/// query (`?Password=`) still works, but it ends up in logs and in the history,
/// so the header is the recommended way. A header, when sent, wins over the
/// query.
pub(super) fn header_password(headers: &HeaderMap) -> Option<String> {
    if let Some(value) = headers.get(PASSWORD_HEADER) {
        return Some(String::from_utf8_lossy(value.as_bytes()).into_owned());
    }
    let authorization = headers.get(axum::http::header::AUTHORIZATION)?;
    let authorization = String::from_utf8_lossy(authorization.as_bytes());
    let (scheme, token) = authorization.trim().split_once(' ')?;
    let token = token.trim_start();
    (scheme.eq_ignore_ascii_case("bearer") && !token.is_empty()).then(|| token.to_string())
}

// `expected == sent` in constant time (auditoria A-05).
use crate::api::secret::password_matches;

pub(super) async fn gate(State(state): State<ApiState>, request: Request, next: Next) -> Response {
    let path = request.uri().path().to_string();
    let version = Version::of(&path);
    let refuse = |status: StatusCode, message: &str| version.render(Err(Answer::text(status, message)));

    if sent_by_a_web_page(request.headers()) {
        return refuse(StatusCode::FORBIDDEN, FROM_WEB_PAGE);
    }
    if !crate::license::gate::app_unlocked() {
        return refuse(StatusCode::FORBIDDEN, LOCKED);
    }
    if !state.settings.get_bool("WebServer", "AllowExternalConnections") {
        let caller = request.extensions().get::<ConnectInfo<SocketAddr>>().map(|c| c.0.ip());
        if caller.is_some_and(|ip| !ip.to_canonical().is_loopback()) {
            return refuse(StatusCode::FORBIDDEN, EXTERNAL);
        }
    }
    let exempt = path == "/Running" || path == "/v2/Running";
    if !exempt && state.settings.get_bool("WebServer", "EveryRequestRequiresPassword") {
        // The header first; in the query any casing of the key counts here
        // (the routes only know two).
        let sent = header_password(request.headers()).or_else(|| {
            query_pairs(request.uri().query().unwrap_or(""))
                .into_iter()
                .rev()
                .find(|(k, _)| k.eq_ignore_ascii_case("password"))
                .map(|(_, v)| v)
        });
        let accepted = matches!((usable_password(&state), sent), (Some(p), Some(s)) if password_matches(&p, &s));
        if !accepted {
            return refuse(StatusCode::UNAUTHORIZED, GLOBAL_PASSWORD);
        }
    }
    next.run(request).await
}

fn wrong_password() -> Answer {
    Answer::text(StatusCode::UNAUTHORIZED, WRONG_PASSWORD)
}

/// The usual rule: a configured password of 6+ characters is required to use
/// any route that asks. When `EveryRequestRequiresPassword` is on it must be
/// sent; otherwise it may be left out, but if sent it must match.
pub(super) fn check_password(ctx: &Ctx) -> Result<(), Answer> {
    let Some(password) = usable_password(&ctx.state) else {
        return Err(wrong_password());
    };
    match ctx.sent_password() {
        Some(sent) if password_matches(&password, sent) => Ok(()),
        Some(_) => Err(wrong_password()),
        None if ctx.setting_on("EveryRequestRequiresPassword") => Err(wrong_password()),
        None => Ok(()),
    }
}

/// For cookies: the password is always required and must match.
pub(super) fn check_password_strict(ctx: &Ctx) -> Result<(), Answer> {
    match (usable_password(&ctx.state), ctx.sent_password()) {
        (Some(password), Some(sent)) if password_matches(&password, sent) => Ok(()),
        _ => Err(wrong_password()),
    }
}

#[cfg(test)]
mod web_api_gate_tests {
    use super::*;

    fn headers(pairs: &[(&'static str, &'static str)]) -> HeaderMap {
        let mut map = HeaderMap::new();
        for (k, v) in pairs {
            map.insert(*k, v.parse().unwrap());
        }
        map
    }

    #[test]
    fn web_pages_are_recognised_by_their_headers() {
        assert!(sent_by_a_web_page(&headers(&[("origin", "null")])));
        assert!(sent_by_a_web_page(&headers(&[("sec-fetch-site", "same-origin")])));
        assert!(!sent_by_a_web_page(&headers(&[("sec-fetch-site", " None ")])));
        assert!(!sent_by_a_web_page(&headers(&[("user-agent", "curl/8")])));
    }
}

// A-05 (auditoria 19/11/2026): a senha do servidor web é comparada em tempo
// constante (o tamanho pode vazar, o conteúdo não).
#[cfg(test)]
mod web_api_password_compare_tests {
    use super::*;

    #[test]
    fn password_checks_never_use_plain_equality() {
        let source = include_str!("gate.rs");
        let code = &source[..source.find("#[cfg(test)]").unwrap()];
        for plain in ["p == s", "sent == password", "password == sent"] {
            assert!(!code.contains(plain), "plain comparison left: {plain}");
        }
    }

    #[test]
    fn the_header_password_is_compared_in_constant_time_too() {
        let source = include_str!("gate.rs");
        let code = &source[..source.find("#[cfg(test)]").unwrap()];
        assert!(!code.contains("header == password") && !code.contains("password == header"));
    }

    #[test]
    fn the_comparison_accepts_and_refuses_exactly_like_equality() {
        let cases = [
            ("secret1", "secret1"),
            ("secret1", "secret2"),
            ("secret1", "secret"),
            ("secret1", "secret12"),
            ("secret1", ""),
            ("senhaçã", "senhaçã"),
            ("senhaçã", "senhaca"),
            ("ABCDEF", "abcdef"),
        ];
        for (expected, sent) in cases {
            assert_eq!(password_matches(expected, sent), expected == sent, "{expected:?} vs {sent:?}");
        }
    }
}

// A-05 (auditoria 19/11/2026): a senha na query (`?Password=`) fica em log de
// proxy, histórico do terminal e do navegador. Ela também vale por cabeçalho —
// `Authorization: Bearer <senha>` ou `X-MultiAlt-Password: <senha>`, o jeito
// recomendado — e a query continua aceita para não quebrar script antigo.
#[cfg(test)]
mod web_api_password_header_tests {
    use super::*;
    use crate::data::{accounts::{Account, AccountStore}, settings::SettingsStore};
    use axum::body::Body;
    use tower::ServiceExt;

    const PW: &str = "sup3rsecret";

    fn headers(pairs: &[(&'static str, &'static str)]) -> HeaderMap {
        let mut map = HeaderMap::new();
        for (k, v) in pairs {
            map.insert(*k, v.parse().unwrap());
        }
        map
    }

    #[test]
    fn the_password_is_read_from_the_bearer_or_the_own_header() {
        assert_eq!(header_password(&headers(&[("authorization", "Bearer abc 123")])).as_deref(), Some("abc 123"));
        assert_eq!(header_password(&headers(&[("authorization", "bearer   abc")])).as_deref(), Some("abc"));
        assert_eq!(header_password(&headers(&[("x-multialt-password", "p@ss")])).as_deref(), Some("p@ss"));
        // O cabeçalho próprio vence o Bearer quando os dois vêm.
        assert_eq!(
            header_password(&headers(&[("authorization", "Bearer one"), ("x-multialt-password", "two")])).as_deref(),
            Some("two")
        );
        // Outro esquema de Authorization não é senha.
        assert_eq!(header_password(&headers(&[("authorization", "Basic YTpi")])), None);
        assert_eq!(header_password(&headers(&[("authorization", "Bearer")])), None);
        assert_eq!(header_password(&headers(&[("user-agent", "curl/8")])), None);
    }

    struct Api {
        settings: &'static SettingsStore,
        accounts: &'static AccountStore,
        files: Vec<std::path::PathBuf>,
    }

    impl Api {
        fn new(tag: &str) -> Self {
            let nanos = std::time::UNIX_EPOCH.elapsed().map_or(0, |d| d.as_nanos());
            let base = std::env::temp_dir().join(format!("a05-webpw-{tag}-{nanos}-{}", std::process::id()));
            let (ini, json) = (base.with_extension("ini"), base.with_extension("json"));
            let settings: &'static SettingsStore = Box::leak(Box::new(SettingsStore::new(ini.clone())));
            let accounts: &'static AccountStore = Box::leak(Box::new(AccountStore::new(json.clone())));
            settings.set("WebServer", "Password", PW).unwrap();
            accounts.add(Account::new("tok-a05-header".to_string(), "alt_one".to_string(), 111)).unwrap();
            Api { settings, accounts, files: vec![ini, json] }
        }

        fn on(&self, key: &str) -> &Self {
            self.settings.set("WebServer", key, "true").unwrap();
            self
        }

        async fn get(&self, uri: &str, sent: &[(&str, &str)]) -> (u16, String) {
            let router = crate::api::server::contract_router(self.accounts, self.settings);
            let mut builder = axum::http::Request::builder().method("GET").uri(uri);
            for (k, v) in sent {
                builder = builder.header(*k, *v);
            }
            let response = router.oneshot(builder.body(Body::empty()).unwrap()).await.unwrap();
            let status = response.status().as_u16();
            let bytes = http_body_util::BodyExt::collect(response.into_body()).await.unwrap().to_bytes();
            (status, String::from_utf8_lossy(&bytes).to_string())
        }
    }

    impl Drop for Api {
        fn drop(&mut self) {
            for f in &self.files {
                let _ = std::fs::remove_file(f);
            }
        }
    }

    #[tokio::test]
    async fn every_request_password_is_accepted_by_header() {
        let api = Api::new("every");
        api.on("EveryRequestRequiresPassword").on("AllowGetAccounts");
        let bearer = format!("Bearer {PW}");
        assert_eq!(api.get("/GetAccounts", &[("authorization", bearer.as_str())]).await, (200, "alt_one".to_string()));
        assert_eq!(api.get("/GetAccounts", &[("x-multialt-password", PW)]).await.0, 200);
        assert_eq!(api.get("/GetAccounts", &[("authorization", "Bearer wrong")]).await.0, 401);
        assert_eq!(api.get("/GetAccounts", &[("x-multialt-password", "wrong")]).await.0, 401);
        // A query continua valendo (scripts antigos).
        assert_eq!(api.get(&format!("/GetAccounts?Password={PW}"), &[]).await.0, 200);
        assert_eq!(api.get("/GetAccounts", &[]).await.0, 401);
    }

    #[tokio::test]
    async fn the_route_password_rules_accept_the_header_too() {
        let api = Api::new("route");
        api.on("AllowGetCookie").on("AllowGetAccounts");
        // `check_password_strict` (cookie): senha sempre, pelo cabeçalho.
        assert_eq!(
            api.get("/GetCookie?Account=alt_one", &[("x-multialt-password", PW)]).await,
            (200, "tok-a05-header".to_string())
        );
        let bearer = format!("Bearer {PW}");
        assert_eq!(api.get("/GetCookie?Account=alt_one", &[("authorization", bearer.as_str())]).await.0, 200);
        assert_eq!(api.get("/GetCookie?Account=alt_one", &[("authorization", "Bearer nope")]).await.0, 401);
        assert_eq!(api.get("/GetCookie?Account=alt_one", &[]).await.0, 401);
        // `check_password` (opcional, mas se vier tem de bater).
        assert_eq!(api.get("/GetAccounts", &[("x-multialt-password", "wrong")]).await.0, 401);
        assert_eq!(api.get("/GetAccounts", &[("x-multialt-password", PW)]).await.0, 200);
        // O cabeçalho vence a query: um cabeçalho certo não é derrubado por uma
        // query velha esquecida na URL, e um errado não é salvo por ela.
        let url = format!("/GetCookie?Account=alt_one&Password={PW}");
        assert_eq!(api.get(&url, &[("x-multialt-password", "wrong")]).await.0, 401);
        assert_eq!(api.get("/GetCookie?Account=alt_one&Password=old", &[("x-multialt-password", PW)]).await.0, 200);
    }
}
