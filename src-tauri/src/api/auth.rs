// Chamadas autenticadas ao Roblox com o cookie `.ROBLOSECURITY` de uma conta:
// conferir o cookie, CSRF, auth ticket do launch, PIN, "sair das outras
// sessões", trocas na conta (senha, e-mail, nome de exibição, "About") e o
// Quick Login dos dois lados. Spec do B01, §10; docs/features/authentication.md.
//
// Regras deste arquivo:
// - todo host vem de `endpoints::host` (os testes apontam para o mock);
// - todo envio passa por `send_noting`, que recolhe o cookie que o Roblox
//   girar no meio de uma resposta (`api::cookie_rotation`);
// - nenhuma mensagem de erro leva o cookie.

use crate::api::cookie_rotation::SendNoting;
use crate::api::{endpoints, http_client};
use reqwest::header::{CONTENT_TYPE, COOKIE, LOCATION, REFERER};
use serde::{Deserialize, Serialize};
use std::time::Duration;

const FORM_CONTENT: &str = "application/x-www-form-urlencoded";
const JSON_CONTENT: &str = "application/json";

/// O cliente de auth: teto de tempo do builder compartilhado, sem seguir
/// redirecionamento (o `validate_cookie` lê o redirecionamento) e com o user
/// agent honesto do app (`MultiAlt/<versão>`, do builder). Até 06/12/2026 ele
/// dizia ser um Chrome 120 fixo — investigação das contas trancadas.
pub(crate) fn build_client() -> reqwest::Client {
    http_client::builder_for(http_client::ClientKind::NoRedirect)
        .build()
        .expect("TLS backend for the Roblox auth client")
}

/// O valor do cabeçalho `Cookie` de uma conta.
fn cookie_header(security_token: &str) -> String {
    format!(".ROBLOSECURITY={security_token}")
}

/// `Referer` do pedido de ticket e de CSRF: a página inicial do site. Até
/// 06/12/2026 era sempre a página do Blox Fruits, qualquer que fosse o jogo
/// (investigação das contas trancadas).
fn referer_url() -> String {
    site_referer()
}

/// `Referer` das ações na conta (PIN, senha, sessões).
fn site_referer() -> String {
    format!("{}/", endpoints::host("www"))
}

/// Pedido em nome da conta.
fn as_account(request: reqwest::RequestBuilder, security_token: &str) -> reqwest::RequestBuilder {
    request.header(COOKIE, cookie_header(security_token))
}

/// Manda e transforma erro de transporte em frase.
async fn dispatch(request: reqwest::RequestBuilder) -> Result<reqwest::Response, String> {
    request
        .send_noting()
        .await
        .map_err(|e| {
            // A cadeia inteira vai para o Console (ticket 0051); a tela fica com a frase curta.
            crate::api::net_diag::note_transport(&e);
            http_client::describe_error(&e)
        })
}

/// Um cabeçalho de texto não vazio da resposta.
fn header_text(headers: &reqwest::header::HeaderMap, name: &str) -> Option<String> {
    headers
        .get(name)
        .and_then(|raw| raw.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

/// O `errors[0].message` que o Roblox põe nas recusas, se houver.
fn roblox_error_message(body: &str) -> Option<String> {
    let parsed: serde_json::Value = serde_json::from_str(body).ok()?;
    let message = parsed.pointer("/errors/0/message")?.as_str()?.trim();
    (!message.is_empty()).then(|| message.to_string())
}

/// `chave=valor&chave=valor`, cada valor codificado por inteiro (um `&` ou um
/// `=` dentro de uma senha não parte o corpo).
fn form_body(pairs: &[(&str, &str)]) -> String {
    pairs
        .iter()
        .map(|(key, value)| format!("{key}={}", urlencoding::encode(value)))
        .collect::<Vec<_>>()
        .join("&")
}

// ── conferir o cookie ────────────────────────────────────────────────────────

/// Quem é a conta do cookie. A tela lê as chaves em snake_case; o Roblox
/// manda em PascalCase (aceitas pelos aliases).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccountInfo {
    #[serde(alias = "UserId")]
    pub user_id: i64,
    #[serde(alias = "Name")]
    pub name: String,
    #[serde(alias = "DisplayName")]
    pub display_name: String,
    #[serde(alias = "UserEmail", default)]
    pub user_email: Option<String>,
    #[serde(alias = "IsEmailVerified", default)]
    pub is_email_verified: bool,
    #[serde(alias = "AgeBracket", default)]
    pub age_bracket: i64,
    #[serde(alias = "UserAbove13", default)]
    pub user_above_13: bool,
}

/// Começo da frase de conta moderada. O import e o novo login a reconhecem
/// por ele.
const MODERATED_ACCOUNT_LEAD: &str = "Roblox is restricting this account";

/// A frase inteira (decisão D3: um espaço só entre as duas frases).
fn moderated_account_message() -> String {
    format!(
        "{MODERATED_ACCOUNT_LEAD} (moderated: banned, warned or under review). Check it at \
         roblox.com/not-approved, then add it again."
    )
}

/// O erro de `validate_cookie` é o de uma conta moderada (cookie bom, conta
/// restrita pelo Roblox).
pub fn is_moderated_account_error(error: &str) -> bool {
    error.trim_start().starts_with(MODERATED_ACCOUNT_LEAD)
}

/// Resumo curto de uma resposta que não se conseguiu ler (decisão D10: o
/// corpo da resposta não vai para a mensagem, só o que ele parece ser).
fn unreadable_answer(status: reqwest::StatusCode, body: &str) -> String {
    let trimmed = body.trim_start();
    let looks_like = if trimmed.is_empty() {
        "empty answer".to_string()
    } else if trimmed.starts_with('<') {
        "an HTML page".to_string()
    } else {
        format!("{} bytes", body.len())
    };
    format!("status {}, {looks_like}", status.as_u16())
}

/// `GET www/my/account/json` com o cookie. Um redirecionamento (a página
/// manda conta moderada para `/not-approved`) cai na API de usuários.
pub async fn validate_cookie(security_token: &str) -> Result<AccountInfo, String> {
    let result = validate_cookie_inner(security_token).await;
    if let Err(err) = &result {
        // Antes o erro de adicionar conta ficava só no diálogo (ticket 0051).
        crate::api::net_diag::note("warn", format!("Account check failed: {err}"));
    }
    result
}

async fn validate_cookie_inner(security_token: &str) -> Result<AccountInfo, String> {
    let url = format!("{}/my/account/json", endpoints::host("www"));
    let response = match dispatch(as_account(build_client().get(url), security_token)).await {
        Ok(response) => response,
        // Erro de transporte no www (ticket 0051, Turquia: a conexão nem
        // completava). A API de usuários é outro host e diz a mesma coisa (quem
        // é a conta): pergunta a ela antes de desistir. Falhando também, fica o
        // erro do www, que é o que a pessoa tentou.
        Err(www_error) => {
            crate::api::net_diag::note("info", "Account check: www.roblox.com did not answer; asking the users API");
            return match validate_cookie_via_users_api(security_token, false).await {
                Ok(info) => Ok(info),
                Err(users) if users == "Invalid cookie (status 401)" => Err(users),
                Err(_) => Err(www_error),
            };
        }
    };
    let status = response.status();

    if status.is_redirection() {
        let to_not_approved = header_text(response.headers(), LOCATION.as_str())
            .is_some_and(|target| target.contains("not-approved"));
        return validate_cookie_via_users_api(security_token, to_not_approved).await;
    }
    if !status.is_success() {
        return Err(format!("Invalid cookie (status {})", status.as_u16()));
    }
    let body = response.text().await.unwrap_or_default();
    let parse_error = match serde_json::from_str::<AccountInfo>(&body) {
        Ok(info) => return Ok(info),
        Err(e) => format!(
            "Failed to parse account info: unexpected answer from Roblox ({}, line {} column {})",
            unreadable_answer(status, &body),
            e.line(),
            e.column()
        ),
    };
    // A página da conta respondeu "ok" com outra coisa (ticket 0051, Turquia: uma
    // página HTML no lugar do JSON). A API de usuários costuma responder JSON
    // mesmo assim: pergunta a ela antes de desistir. No registro vai só o título
    // da página, cortado; nunca o corpo nem o cookie.
    match html_title(&body) {
        Some(title) => crate::api::net_diag::note(
            "info",
            format!("Account check: www answered status {} with an HTML page titled {title:?}; asking the users API", status.as_u16()),
        ),
        None => crate::api::net_diag::note(
            "info",
            format!("Account check: www answered status {} without account JSON; asking the users API", status.as_u16()),
        ),
    }
    match validate_cookie_via_users_api(security_token, false).await {
        Ok(info) => Ok(info),
        // A API de usuários diz que o cookie não vale: essa é a resposta certa.
        Err(users) if users == "Invalid cookie (status 401)" => Err(users),
        Err(_) => Err(parse_error),
    }
}

/// O `<title>` de uma página HTML, sem espaços sobrando e cortado em 80
/// caracteres, para o registro. `None` quando não há título.
fn html_title(body: &str) -> Option<String> {
    let lower = body.to_ascii_lowercase();
    let open = lower.find("<title")?;
    let start = open + lower[open..].find('>')? + 1;
    let end = start + lower[start..].find("</title")?;
    let text: String = body.get(start..end)?.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() {
        return None;
    }
    Some(text.chars().take(80).collect())
}

/// Quem é a conta pela API de usuários (`{id, name, displayName}`), quando a
/// página da conta redirecionou.
async fn validate_cookie_via_users_api(
    security_token: &str,
    to_not_approved: bool) -> Result<AccountInfo, String> {
    #[derive(Deserialize)]
    struct Authenticated {
        id: i64,
        name: String,
        #[serde(rename = "displayName", default)]
        display_name: String,
    }

    let url = format!("{}/v1/users/authenticated", endpoints::host("users"));
    let response = dispatch(as_account(build_client().get(url), security_token)).await?;
    let status = response.status();
    if status.is_success() {
        let body = response.text().await.unwrap_or_default();
        let who: Authenticated = serde_json::from_str(&body).map_err(|e| {
            format!(
                "Failed to parse account info: unexpected answer from Roblox ({}, line {} column {})",
                unreadable_answer(status, &body),
                e.line(),
                e.column()
            )
        })?;
        let display_name = if who.display_name.trim().is_empty() {
            who.name.clone()
        } else {
            who.display_name
        };
        return Ok(AccountInfo {
            user_id: who.id,
            name: who.name,
            display_name,
            user_email: None,
            is_email_verified: false,
            age_bracket: 0,
            user_above_13: false,
        });
    }
    if status.as_u16() == 401 || !to_not_approved {
        return Err(format!("Invalid cookie (status {})", status.as_u16()));
    }
    Err(moderated_account_message())
}

// ── conta moderada no ticket ─────────────────────────────────────────────────

/// Marcador do erro tipado de conta banida/restrita no auth ticket. O texto
/// do Roblox vem depois dele, inteiro.
pub const ACCOUNT_MODERATED_CODE: &str = "account-moderated";

/// `account-moderated: <texto>`.
pub fn account_moderated_error(detail: &str) -> String {
    format!("{ACCOUNT_MODERATED_CODE}: {detail}")
}

/// O erro (mesmo embrulhado em outra frase) é o de conta moderada.
pub fn is_account_moderated_error(error: &str) -> bool {
    error.contains(&format!("{ACCOUNT_MODERATED_CODE}: "))
}

/// O texto do Roblox, sem o marcador.
pub fn moderated_error_detail(error: &str) -> &str {
    let marker = format!("{ACCOUNT_MODERATED_CODE}: ");
    match error.find(&marker) {
        Some(at) => &error[at + marker.len()..],
        None => error,
    }
}

/// Só o 403 que diz "User is moderated" é conta moderada.
fn ticket_refusal_is_moderation(status: u16, body: &str) -> bool {
    status == 403 && body.to_ascii_lowercase().contains("user is moderated")
}

// ── verificação pedida pelo Roblox ───────────────────────────────────────────

/// Nome curto do tipo de verificação, para a frase.
fn challenge_kind_label(kind: &str) -> &'static str {
    match kind.trim().to_ascii_lowercase().as_str() {
        "twostepverification" | "forcetwostepverification" => "2-step verification",
        "captcha" => "a CAPTCHA",
        "reauthentication" => "your password again",
        _ => "a security check",
    }
}

/// A frase de quando o Roblox pede verificação (`rblx-challenge-*`). Diz o
/// que fazer e evita as palavras que fariam o launch renovar a sessão ou mover
/// a conta para `moderadas`. O app nunca tenta resolver o desafio.
fn challenge_message(headers: &reqwest::header::HeaderMap) -> Option<String> {
    let kind = header_text(headers, "rblx-challenge-type");
    if kind.is_none() && !headers.contains_key("rblx-challenge-id") {
        return None;
    }
    Some(format!(
        "Roblox wants to verify this account ({}). Open it in the browser (account panel › Tools › \
         Browser), finish the check there, then try again.",
        challenge_kind_label(kind.as_deref().unwrap_or(""))
    ))
}

// ── CSRF e ticket ────────────────────────────────────────────────────────────

/// O pedido "nu" ao endpoint do ticket: sem token ele responde 403 com o
/// `x-csrf-token` que vale.
fn ticket_request(security_token: &str) -> reqwest::RequestBuilder {
    let url = format!("{}/v1/authentication-ticket/", endpoints::host("auth"));
    as_account(build_client().post(url), security_token)
        .header(REFERER, referer_url())
}

/// O token XSRF de `auth.roblox.com` para esta conta.
pub async fn get_csrf_token(security_token: &str) -> Result<String, String> {
    let response = dispatch(ticket_request(security_token)).await?;
    if let Some(token) = header_text(response.headers(), "x-csrf-token") {
        return Ok(token);
    }
    let status = response.status();
    let retry_note = rate_limit_note(status.as_u16(), response.headers());
    let body = response.text().await.unwrap_or_default();
    Err(format!(
        "[{} {}] {}{}",
        status.as_u16(),
        status.canonical_reason().unwrap_or(""),
        retry_note,
        body
    ))
}

// ── 429 do ticket ────────────────────────────────────────────────────────────

/// O Roblox limitou os pedidos do ticket (429): o launch espera e tenta a
/// mesma conta de novo (commands/launch_rate_limit.rs). `retry_after_secs` é
/// o `Retry-After` da resposta, quando veio.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TicketRateLimit {
    pub retry_after_secs: Option<u64>,
}

/// Os segundos do `Retry-After`: número de segundos ou data HTTP (contada a
/// partir de `now_secs`, segundos Unix). Ausente, ilegível ou já passado: `None`.
fn retry_after_secs(headers: &reqwest::header::HeaderMap, now_secs: i64) -> Option<u64> {
    let raw = header_text(headers, "retry-after")?;
    if let Ok(seconds) = raw.parse::<u64>() {
        return (seconds > 0).then_some(seconds);
    }
    let at = chrono::DateTime::parse_from_rfc2822(&raw).ok()?.timestamp();
    let left = at - now_secs;
    (left > 0).then_some(left as u64)
}

/// O trecho do erro que leva o `Retry-After` de um 429 (vazio fora disso).
/// É texto porque o erro do ticket é `String` em todo o caminho do launch;
/// quem lê de volta é `ticket_rate_limit`.
fn rate_limit_note(status: u16, headers: &reqwest::header::HeaderMap) -> String {
    if status != 429 {
        return String::new();
    }
    match retry_after_secs(headers, chrono::Utc::now().timestamp()) {
        Some(seconds) => format!("(retry-after {seconds}s) "),
        None => String::new(),
    }
}

/// O erro do ticket é um 429 do Roblox? Decide pelo **status** (do pedido do
/// ticket ou do pedido do token), nunca por um "429" solto no corpo: um falso
/// positivo atrasaria um launch que não tinha limite nenhum.
pub fn ticket_rate_limit(error: &str) -> Option<TicketRateLimit> {
    let limited = error.starts_with("Failed to get authentication ticket (status 429)")
        || error.starts_with("[429 ");
    if !limited {
        return None;
    }
    let retry_after_secs = error.find("(retry-after ").and_then(|at| {
        let digits: String = error[at + "(retry-after ".len()..]
            .chars()
            .take_while(|c| c.is_ascii_digit())
            .collect();
        digits.parse::<u64>().ok().filter(|s| *s > 0)
    });
    Some(TicketRateLimit { retry_after_secs })
}

/// Manda `request` com o `X-CSRF-TOKEN` dado. O token é por serviço: um 403
/// que devolve **outro** token no `x-csrf-token` é repetido uma vez com ele
/// (mesmo corpo). Qualquer outra resposta volta como veio.
///
/// `request` não pode já ter o cabeçalho (o reqwest acumularia dois).
pub async fn send_with_csrf_retry(
    request: reqwest::RequestBuilder,
    csrf: &str,
) -> Result<reqwest::Response, String> {
    send_with_csrf_retry_noting(request, csrf).await.map(|(response, _)| response)
}

/// [`send_with_csrf_retry`] que também devolve o token com que a resposta
/// saiu (o novo, se houve segunda tentativa), para quem guarda o token.
async fn send_with_csrf_retry_noting(
    request: reqwest::RequestBuilder,
    csrf: &str,
) -> Result<(reqwest::Response, String), String> {
    let second_try = request.try_clone();
    let first = dispatch(request.header("X-CSRF-TOKEN", csrf)).await?;
    if first.status().as_u16() != 403 {
        return Ok((first, csrf.to_string()));
    }
    let Some(service_token) = header_text(first.headers(), "x-csrf-token").filter(|t| t != csrf) else {
        return Ok((first, csrf.to_string()));
    };
    let Some(second_try) = second_try else {
        return Ok((first, csrf.to_string()));
    };
    let response = dispatch(second_try.header("X-CSRF-TOKEN", service_token.clone())).await?;
    Ok((response, service_token))
}

/// Recusa "seca" do ticket: 403 que não é conta moderada nem verificação
/// pedida. É a que vale pedir de novo (token novo, depois de esperar) — nunca
/// com refresh de sessão.
pub fn is_plain_ticket_refusal(error: &str) -> bool {
    error.contains("Failed to get authentication ticket (status 403)") && !is_account_moderated_error(error)
}

/// Busca o `clientAssertion` que o site do Roblox manda junto do pedido do
/// ticket (`GET /v1/client-assertion/`). Opaco, emitido pelo servidor e
/// buscado de novo a cada ticket (o fato de mudar a cada chamada não importa:
/// nunca é guardado). **Nunca falha o launch:** qualquer problema (rede,
/// status, corpo ilegível) devolve `None` e o ticket sai pelo método antigo.
/// O valor não vai para log nem para erro.
async fn fetch_client_assertion(security_token: &str) -> Option<String> {
    let url = format!("{}/v1/client-assertion/", endpoints::host("auth"));
    let request = as_account(build_client().get(url), security_token).header(REFERER, referer_url());
    let response = match dispatch(request).await {
        Ok(response) => response,
        Err(error) => {
            crate::api::net_diag::note("warn", format!("client-assertion unavailable ({error}); asking for the ticket the old way"));
            return None;
        }
    };
    let status = response.status();
    if !status.is_success() {
        crate::api::net_diag::note(
            "warn",
            format!("client-assertion refused (status {}); asking for the ticket the old way", status.as_u16()),
        );
        return None;
    }
    let body = response.text().await.unwrap_or_default();
    let assertion = serde_json::from_str::<serde_json::Value>(&body)
        .ok()
        .and_then(|json| json.get("clientAssertion")?.as_str().map(str::trim).map(str::to_string))
        .filter(|value| !value.is_empty());
    if assertion.is_none() {
        crate::api::net_diag::note("warn", "client-assertion came back in an unknown format; asking for the ticket the old way");
    }
    assertion
}

/// Um pedido de ticket pronto: lê o ticket, ou o erro já formatado. O 429 e o
/// desafio/moderação voltam como erro e o chamador **não** repete.
enum TicketOutcome {
    Ticket(String),
    /// Erro final (429, verificação pedida, conta moderada).
    Final(String),
    /// Recusa comum: vale tentar o método antigo.
    Refused(String),
}

async fn request_ticket(
    cache: &CsrfCache,
    security_token: &str,
    csrf: &str,
    assertion: Option<&str>,
) -> Result<TicketOutcome, String> {
    let body = match assertion {
        Some(value) => serde_json::json!({ "clientAssertion": value }).to_string(),
        None => String::new(),
    };
    let request = ticket_request(security_token)
        .header(CONTENT_TYPE, JSON_CONTENT)
        .body(body);
    let (response, used_csrf) = send_with_csrf_retry_noting(request, csrf).await?;
    if used_csrf != csrf {
        cache.put(security_token, &used_csrf);
    }
    if let Some(ticket) = header_text(response.headers(), "rbx-authentication-ticket") {
        return Ok(TicketOutcome::Ticket(ticket));
    }
    if let Some(message) = challenge_message(response.headers()) {
        return Ok(TicketOutcome::Final(message));
    }
    let status = response.status().as_u16();
    let retry_note = rate_limit_note(status, response.headers());
    let body = response.text().await.unwrap_or_default();
    let raw = format!("Failed to get authentication ticket (status {status}): {retry_note}{body}");
    if ticket_refusal_is_moderation(status, &body) {
        return Ok(TicketOutcome::Final(account_moderated_error(&raw)));
    }
    if status == 429 {
        return Ok(TicketOutcome::Final(raw));
    }
    Ok(TicketOutcome::Refused(raw))
}

/// O ticket que o cliente do Roblox usa para entrar no jogo.
///
/// Faz como o site do Roblox: busca o `clientAssertion` e manda no corpo. Se
/// ele não vier, ou o Roblox recusar o pedido com ele, cai no método antigo
/// (corpo vazio): a regra nº 1 diz que um enfeite não impede de jogar. Um 403
/// que devolve **outro** `x-csrf-token` é pedido de novo uma vez com o token
/// novo. Nada aqui renova a sessão: o refresh derruba as outras sessões.
pub async fn get_auth_ticket(security_token: &str) -> Result<String, String> {
    // Relógio global (3.3.1): fila, Auto Rejoin, reconexão, clique manual e API
    // local passam por aqui, então somam no mesmo relógio. Só **espera** a vez;
    // nunca recusa (regra nº 1: nada recusa nem derruba um launch).
    let wait = TICKET_CLOCK.reserve(std::time::Instant::now(), ticket_gap());
    if !wait.is_zero() {
        tokio::time::sleep(wait).await;
    }
    get_auth_ticket_within(security_token, ASSERTION_FETCH_LIMIT, ASSERTION_TICKET_LIMIT).await
}

/// Mínimo entre dois pedidos de ticket de launch, de qualquer conta e de qualquer
/// origem (3.3.1): pedidos de ticket em rajada são o que o Roblox lê como abuso.
pub(crate) const TICKET_MIN_GAP: Duration = Duration::from_secs(8);

/// O vão em vigor. Nos testes é zero: cada teste do launch espera o pedido "nu".
fn ticket_gap() -> Duration {
    if cfg!(test) {
        Duration::ZERO
    } else {
        TICKET_MIN_GAP
    }
}

/// O relógio dos tickets: guarda a hora da última vaga reservada.
#[derive(Default)]
pub(crate) struct TicketClock {
    last_slot: std::sync::Mutex<Option<std::time::Instant>>,
}

impl TicketClock {
    /// Reserva a próxima vaga: `now` se já passou o vão desde a anterior, senão
    /// uma vaga depois dela. Devolve quanto esperar até a vaga (zero no primeiro
    /// pedido). Pedidos simultâneos formam fila, um vão de distância.
    pub(crate) fn reserve(&self, now: std::time::Instant, gap: Duration) -> Duration {
        let mut last = self.last_slot.lock().unwrap_or_else(|e| e.into_inner());
        let slot = match *last {
            Some(previous) => (previous + gap).max(now),
            None => now,
        };
        *last = Some(slot);
        slot.saturating_duration_since(now)
    }
}

static TICKET_CLOCK: std::sync::LazyLock<TicketClock> = std::sync::LazyLock::new(TicketClock::default);

/// Teto do `GET /v1/client-assertion/`: é um enfeite, não pode segurar o launch.
const ASSERTION_FETCH_LIMIT: Duration = Duration::from_secs(3);
/// Teto do pedido do ticket que leva o assertion. Estourou, vai direto ao
/// pedido antigo (que tem o teto normal do cliente).
const ASSERTION_TICKET_LIMIT: Duration = Duration::from_secs(6);

/// O token XSRF de cada conta, em memória, reusado até o Roblox recusar (o site
/// também guarda o dele e só pede outro num 403). Só entra o ticket do launch.
pub(crate) struct CsrfCache {
    enabled: bool,
    tokens: std::sync::Mutex<std::collections::HashMap<u64, (String, std::time::Instant)>>,
}

/// Quanto tempo um token guardado vale sem ser confirmado por uma resposta.
const CSRF_CACHE_TTL: Duration = Duration::from_secs(600);

impl CsrfCache {
    pub(crate) fn new(enabled: bool) -> Self {
        Self { enabled, tokens: Default::default() }
    }

    fn key(security_token: &str) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        security_token.hash(&mut hasher);
        hasher.finish()
    }

    pub(crate) fn get(&self, security_token: &str) -> Option<String> {
        if !self.enabled {
            return None;
        }
        let tokens = self.tokens.lock().unwrap_or_else(|e| e.into_inner());
        tokens
            .get(&Self::key(security_token))
            .filter(|(_, at)| at.elapsed() < CSRF_CACHE_TTL)
            .map(|(csrf, _)| csrf.clone())
    }

    /// Esquece o token da conta: o próximo pedido busca um novo.
    pub(crate) fn forget(&self, security_token: &str) {
        if self.enabled {
            self.tokens.lock().unwrap_or_else(|e| e.into_inner()).remove(&Self::key(security_token));
        }
    }

    pub(crate) fn put(&self, security_token: &str, csrf: &str) {
        if self.enabled {
            let mut tokens = self.tokens.lock().unwrap_or_else(|e| e.into_inner());
            tokens.insert(Self::key(security_token), (csrf.to_string(), std::time::Instant::now()));
        }
    }
}

/// O cache do app. Desligado nos testes (cada teste espera o pedido "nu").
static CSRF_CACHE: std::sync::LazyLock<CsrfCache> = std::sync::LazyLock::new(|| CsrfCache::new(!cfg!(test)));

async fn get_auth_ticket_within(
    security_token: &str,
    fetch_limit: Duration,
    ticket_limit: Duration,
) -> Result<String, String> {
    get_auth_ticket_with_cache(&CSRF_CACHE, security_token, fetch_limit, ticket_limit).await
}

async fn get_auth_ticket_with_cache(
    cache: &CsrfCache,
    security_token: &str,
    fetch_limit: Duration,
    ticket_limit: Duration,
) -> Result<String, String> {
    // Como o navegador: usa o token guardado da conta e só pede um "nu" quando
    // não há nenhum. Um token velho vira 403 com o novo, e o pedido se refaz.
    let csrf = match cache.get(security_token) {
        Some(saved) => saved,
        None => {
            let fresh = get_csrf_token(security_token).await?;
            cache.put(security_token, &fresh);
            fresh
        }
    };
    let assertion = match tokio::time::timeout(fetch_limit, fetch_client_assertion(security_token)).await {
        Ok(assertion) => assertion,
        Err(_) => {
            crate::api::net_diag::note("warn", "client-assertion timed out; asking for the ticket the old way");
            None
        }
    };
    if assertion.is_some() {
        let attempt = tokio::time::timeout(ticket_limit, request_ticket(cache, security_token, &csrf, assertion.as_deref())).await;
        match attempt {
            Ok(Ok(TicketOutcome::Ticket(ticket))) => return Ok(ticket),
            Ok(Ok(TicketOutcome::Final(error))) => return Err(error),
            // Só uma resposta HTTP recusando o ticket justifica repetir.
            Ok(Ok(TicketOutcome::Refused(error))) => {
                let status = error.split(')').next().unwrap_or("");
                crate::api::net_diag::note("warn", format!("ticket refused with the client-assertion ({status}); retrying the old way"));
            }
            // Erro de transporte ou teto estourado: direto ao pedido antigo.
            Ok(Err(error)) => {
                crate::api::net_diag::note("warn", format!("ticket request with the client-assertion failed ({error}); using the old way"));
            }
            Err(_) => {
                crate::api::net_diag::note("warn", "ticket request with the client-assertion timed out; using the old way");
            }
        }
    }
    match request_ticket(cache, security_token, &csrf, None).await? {
        TicketOutcome::Ticket(ticket) => Ok(ticket),
        TicketOutcome::Final(error) => Err(error),
        TicketOutcome::Refused(error) => {
            // 403 seco: pode ser o token guardado. A nova tentativa do launch
            // (`launch_retry.rs`, "token novo") pede um token novo em vez de
            // repetir o mesmo.
            if is_plain_ticket_refusal(&error) {
                cache.forget(security_token);
            }
            Err(error)
        }
    }
}

// ── PIN da conta ─────────────────────────────────────────────────────────────

/// Estado do PIN da conta no roblox.com.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct PinInfo {
    #[serde(rename = "isEnabled", default)]
    pub is_enabled: bool,
    /// Até quando está destrancado (número > 0) ou `null`.
    #[serde(rename = "unlockedUntil", default)]
    pub unlocked_until: Option<serde_json::Value>,
}

impl PinInfo {
    fn unlocked(&self) -> bool {
        self.unlocked_until
            .as_ref()
            .and_then(serde_json::Value::as_f64)
            .is_some_and(|until| until > 0.0)
    }
}

/// `true` quando dá para agir na conta: PIN desligado ou destrancado agora.
pub async fn check_pin(security_token: &str) -> Result<bool, String> {
    // Só confere que a sessão vale antes de perguntar.
    get_csrf_token(security_token).await?;
    let url = format!("{}/v1/account/pin/", endpoints::host("auth"));
    let request = as_account(build_client().get(url), security_token).header(REFERER, site_referer());
    let response = dispatch(request).await?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!("Failed to check pin (status {})", status.as_u16()));
    }
    let pin: PinInfo = serde_json::from_str(&response.text().await.unwrap_or_default()).unwrap_or_default();
    Ok(!pin.is_enabled || pin.unlocked())
}

/// Destranca o PIN. Só quatro dígitos ASCII saem do app (decisão D7).
pub async fn unlock_pin(security_token: &str, pin: &str) -> Result<bool, String> {
    if pin.len() != 4 || !pin.bytes().all(|b| b.is_ascii_digit()) {
        return Err("Pin must be 4 digits".to_string());
    }
    let csrf = get_csrf_token(security_token).await?;
    let url = format!("{}/v1/account/pin/unlock", endpoints::host("auth"));
    let request = as_account(build_client().post(url), security_token)
        .header(REFERER, site_referer())
        .header(CONTENT_TYPE, FORM_CONTENT)
        .body(format!("pin={pin}"));
    let response = send_with_csrf_retry(request, &csrf).await?;
    if !response.status().is_success() {
        return Ok(false);
    }
    let pin: PinInfo = serde_json::from_str(&response.text().await.unwrap_or_default()).unwrap_or_default();
    Ok(pin.is_enabled && pin.unlocked())
}

// ── sair das outras sessões ──────────────────────────────────────────────────

/// Resultado de "sair das outras sessões". Sem `Debug` de propósito: leva o
/// cookie novo.
pub struct RefreshResult {
    pub success: bool,
    pub new_cookie: Option<String>,
}

/// Desloga **todas** as outras sessões da conta e devolve o cookie novo desta.
/// Ação explícita: nunca chamar numa leitura (CLAUDE.md).
pub async fn log_out_other_sessions(security_token: &str) -> Result<RefreshResult, String> {
    let csrf = get_csrf_token(security_token).await?;
    let url = format!(
        "{}/v1/logoutfromallsessionsandreauthenticate",
        endpoints::host("auth")
    );
    let request = as_account(build_client().post(url), security_token)
        .header(REFERER, site_referer())
        .header(CONTENT_TYPE, JSON_CONTENT)
        .body("{}");
    let response = send_with_csrf_retry(request, &csrf).await?;
    let status = response.status();
    if !status.is_success() && !status.is_redirection() {
        let body = response.text().await.unwrap_or_default();
        return Err(format!(
            "Failed to sign out other sessions (status {}): {}",
            status.as_u16(),
            body
        ));
    }
    Ok(RefreshResult {
        success: true,
        new_cookie: roblosecurity_from_headers(response.headers()),
    })
}

/// Prefixo estável dos erros de troca de senha/e-mail. A tela reconhece o tipo
/// por ele e mostra a frase traduzida (`credentialErrorText` no frontend).
/// Formato: `credential-error:<tipo>:<status>:<detalhe do Roblox>`.
pub const CREDENTIAL_ERROR_PREFIX: &str = "credential-error";

/// Por que o Roblox recusou a troca de senha ou de e-mail. Antes o app jogava a
/// resposta fora e dizia só "Failed to change password" (relato do dono,
/// 15/10/2026: no lote, umas davam certo e outras não, sem explicação).
///
/// O detalhe nunca leva as palavras que `is_auth_session_error` reconhece
/// ("unauthorized", "authorization has been denied", "status 401"): elas
/// renovariam a sessão (`signoutfromallsessions`) e derrubariam as outras
/// sessões da conta — e uma troca de credencial nunca fez isso.
pub fn classify_credential_failure(status: u16, challenge_type: Option<&str>, has_challenge: bool, body: &str) -> String {
    let message = serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|v| {
            v.get("errors")
                .and_then(|e| e.get(0))
                .and_then(|first| first.get("message"))
                .and_then(|m| m.as_str())
                .map(|m| m.trim().to_string())
        })
        .unwrap_or_default();
    let lower = message.to_ascii_lowercase();

    let kind = if has_challenge {
        match challenge_type.unwrap_or("").trim().to_ascii_lowercase().as_str() {
            "captcha" => "verification-captcha",
            "twostepverification" | "forcetwostepverification" => "verification-2sv",
            "reauthentication" => "verification-password",
            _ => "verification-other",
        }
    } else if status == 429 || lower.contains("too many") || lower.contains("flood") || lower.contains("try again later") {
        "rate-limited"
    } else if status == 401 || lower.contains("authorization has been denied") || lower.contains("not authenticated") {
        "session-expired"
    } else if lower.contains("pin") && lower.contains("lock") {
        "pin-locked"
    } else if lower.contains("password")
        && (lower.contains("incorrect") || lower.contains("wrong") || lower.contains("current"))
    {
        "wrong-current-password"
    } else if lower.contains("password")
        && (lower.contains("weak")
            || lower.contains("simple")
            || lower.contains("common")
            || lower.contains("username")
            || lower.contains("invalid")
            || lower.contains("not valid")
            || lower.contains("length")
            || lower.contains("short"))
    {
        "invalid-new-password"
    } else if lower.contains("email") && (lower.contains("invalid") || lower.contains("already") || lower.contains("in use")) {
        "invalid-email"
    } else {
        "unknown"
    };

    // Detalhe do Roblox, sem as palavras que renovariam a sessão.
    let detail = if lower.contains("unauthorized")
        || lower.contains("authorization has been denied")
        || lower.contains("not authenticated")
        || lower.contains("401")
    {
        String::new()
    } else {
        message.replace(':', " -").chars().take(200).collect()
    };
    format!("{CREDENTIAL_ERROR_PREFIX}:{kind}:{status}:{detail}")
}

async fn credential_failure(response: reqwest::Response) -> String {
    let status = response.status().as_u16();
    let challenge_type = response
        .headers()
        .get("rblx-challenge-type")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string());
    let has_challenge = challenge_type.is_some() || response.headers().contains_key("rblx-challenge-id");
    let body = response.text().await.unwrap_or_default();
    classify_credential_failure(status, challenge_type.as_deref(), has_challenge, &body)
}

// ── trocas na conta ──────────────────────────────────────────────────────────

/// Recusa (ou falta de resposta) da troca de senha.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PasswordChangeFailure {
    /// O erro para a tela (`credential-error:…` quando o Roblox respondeu).
    pub message: String,
    /// A senha **pode** ter mudado no Roblox: a resposta se perdeu ou foi um
    /// erro do servidor. Recusa 4xx é certeza de que não mudou.
    pub maybe_changed: bool,
}

/// Troca a senha da conta no Roblox. Ok = confirmada, com o cookie novo que
/// o Roblox devolveu (se devolveu).
pub async fn change_password_attempt(
    security_token: &str,
    current_password: &str,
    new_password: &str,
) -> Result<Option<String>, PasswordChangeFailure> {
    let csrf = get_csrf_token(security_token)
        .await
        .map_err(|message| PasswordChangeFailure {
            message,
            maybe_changed: false,
        })?;
    let url = format!("{}/v2/user/passwords/change", endpoints::host("auth"));
    let request = as_account(build_client().post(url), security_token)
        .header(REFERER, site_referer())
        .header(CONTENT_TYPE, FORM_CONTENT)
        .body(form_body(&[
            ("currentPassword", current_password),
            ("newPassword", new_password),
        ]));
    // Sem resposta não dá para saber se o Roblox aplicou a troca.
    let response = send_with_csrf_retry(request, &csrf)
        .await
        .map_err(|message| PasswordChangeFailure {
            message,
            maybe_changed: true,
        })?;
    let status = response.status();
    if !status.is_success() {
        return Err(PasswordChangeFailure {
            maybe_changed: status.is_server_error(),
            message: credential_failure(response).await,
        });
    }
    Ok(roblosecurity_from_headers(response.headers()))
}

/// [`change_password_attempt`] devolvendo só a mensagem do erro.
pub async fn change_password(
    security_token: &str,
    current_password: &str,
    new_password: &str,
) -> Result<Option<String>, String> {
    change_password_attempt(security_token, current_password, new_password)
        .await
        .map_err(|failure| failure.message)
}

/// Troca o e-mail da conta. Pede a senha **atual**; não mexe na senha guardada.
pub async fn change_email(security_token: &str, password: &str, new_email: &str) -> Result<(), String> {
    let csrf = get_csrf_token(security_token).await?;
    let url = format!("{}/v1/email", endpoints::host("accountsettings"));
    let request = as_account(build_client().post(url), security_token)
        .header(REFERER, site_referer())
        .header(CONTENT_TYPE, FORM_CONTENT)
        .body(form_body(&[("password", password), ("emailAddress", new_email)]));
    let response = send_with_csrf_retry(request, &csrf).await?;
    if !response.status().is_success() {
        return Err(credential_failure(response).await);
    }
    Ok(())
}

// ── Quick Login do lado de quem **aprova** ───────────────────────────────────

/// Só os dígitos do código digitado (`12-34-56` → `123456`).
fn normalize_quick_login_code(code: &str) -> String {
    code.chars().filter(char::is_ascii_digit).collect()
}

/// Manda um código do Quick Login (`login/enterCode` ou `login/validateCode`)
/// em nome da conta.
async fn post_quick_login_code(
    security_token: &str,
    code: &str,
    step: &str,
) -> Result<reqwest::Response, String> {
    let code = normalize_quick_login_code(code);
    if code.len() != 6 {
        return Err("Code must be 6 digits".to_string());
    }
    let csrf = get_csrf_token(security_token).await?;
    let url = format!(
        "{}/auth-token-service/v1/login/{step}",
        endpoints::host("apis")
    );
    let request = as_account(build_client().post(url), security_token)
        .json(&serde_json::json!({ "code": code }));
    send_with_csrf_retry(request, &csrf).await
}

/// Digita o código que outro aparelho mostra. Devolve a resposta do Roblox
/// (quem está pedindo para entrar).
pub async fn quick_login_enter_code(security_token: &str, code: &str) -> Result<serde_json::Value, String> {
    let response = post_quick_login_code(security_token, code, "enterCode").await?;
    let ok = response.status().is_success();
    let body = response.text().await.unwrap_or_default();
    if !ok {
        return Err(format!("Failed to enter code: {body}"));
    }
    Ok(serde_json::from_str(&body).unwrap_or(serde_json::Value::Null))
}

/// Confirma o código digitado.
pub async fn quick_login_validate_code(security_token: &str, code: &str) -> Result<(), String> {
    let response = post_quick_login_code(security_token, code, "validateCode").await?;
    if !response.status().is_success() {
        return Err("Failed to validate code".to_string());
    }
    Ok(())
}
// ── Quick Login do lado de quem **entra** (ideia 12) ────────────────────────
//
// O fluxo oficial do Roblox para entrar num aparelho novo sem digitar senha:
// 1. `auth-token-service/v1/login/create` devolve um código curto e uma chave
//    privada (a chave nunca sai do backend);
// 2. a pessoa digita o código num aparelho já logado (roblox.com/crossdevicelogin
//    ou Configurações › Quick Log In) e confirma;
// 3. `login/status` passa de `Created` para `UserLinked` e depois `Validated`;
// 4. `auth.roblox.com/v2/login` com `ctype: AuthToken` troca código + chave pela
//    sessão (`.ROBLOSECURITY` no `Set-Cookie`).
//
// Se o Roblox pedir verificação (captcha ou outro desafio) no passo 4, o app
// **para** com uma mensagem — não tenta resolver nem contornar o desafio.

/// Um Quick Login em andamento. A chave privada fica só aqui.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuickLoginSession {
    pub code: String,
    pub private_key: String,
    pub expires_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum QuickLoginStatus {
    /// Esperando o código ser digitado no outro aparelho.
    Pending,
    /// Código digitado; esperando a confirmação lá.
    #[serde(rename_all = "camelCase")]
    Linked { account_name: Option<String> },
    /// Confirmado: já dá para trocar pela sessão.
    Validated,
    Cancelled,
    Expired,
}

/// Mensagem de quando o Roblox pede verificação para concluir o Quick Login.
pub const QUICK_LOGIN_CHALLENGE_MESSAGE: &str =
    "Roblox asked for an extra check (like a CAPTCHA) to finish this sign-in, and MultiAlt doesn't solve those. Add the account with Browser Login instead.";

/// POST sem conta que precisa de XSRF: a primeira resposta é 403 com o token
/// no `x-csrf-token`, e o pedido é repetido uma vez com ele.
async fn post_with_csrf_handshake(
    url: String,
    body: &serde_json::Value,
) -> Result<reqwest::Response, String> {
    let client = build_client();
    let first = client
        .post(&url)
        .json(body)
        .send_noting()
        .await
        .map_err(|e| {
            crate::api::net_diag::note_transport(&e);
            http_client::describe_error(&e)
        })?;
    if first.status().as_u16() != 403 {
        return Ok(first);
    }
    let Some(token) = first
        .headers()
        .get("x-csrf-token")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
    else {
        return Ok(first);
    };
    client
        .post(&url)
        .header("X-CSRF-TOKEN", token)
        .json(body)
        .send_noting()
        .await
        .map_err(|e| {
            crate::api::net_diag::note_transport(&e);
            http_client::describe_error(&e)
        })
}

pub async fn quick_login_create() -> Result<QuickLoginSession, String> {
    let response = post_with_csrf_handshake(
        format!("{}/auth-token-service/v1/login/create", endpoints::host("apis")),
        &serde_json::json!({}),
    )
    .await?;
    let status = response.status();
    let body = response.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(format!(
            "Roblox couldn't start Quick Login (status {}).",
            status.as_u16()
        ));
    }
    parse_quick_login_session(&body)
}

fn parse_quick_login_session(body: &str) -> Result<QuickLoginSession, String> {
    let value: serde_json::Value =
        serde_json::from_str(body).map_err(|_| "Unexpected Quick Login answer from Roblox.".to_string())?;
    let text = |key: &str| {
        value
            .get(key)
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    match (text("code"), text("privateKey")) {
        (Some(code), Some(private_key)) => Ok(QuickLoginSession {
            code,
            private_key,
            expires_at: text("expirationTime"),
        }),
        _ => Err("Unexpected Quick Login answer from Roblox.".to_string()),
    }
}

/// O que a resposta do `login/status` quer dizer. 400 é código inválido ou
/// vencido (o Roblox responde `CodeInvalid`); estado desconhecido conta como
/// "ainda esperando".
fn parse_quick_login_status(status: u16, body: &str) -> Result<QuickLoginStatus, String> {
    if status == 400 {
        return Ok(QuickLoginStatus::Expired);
    }
    if !(200..300).contains(&status) {
        return Err(format!("Roblox returned status {status} while checking Quick Login."));
    }
    let value: serde_json::Value = serde_json::from_str(body).unwrap_or_default();
    let field = |key: &str| value.get(key).and_then(|v| v.as_str()).map(str::to_string);
    Ok(match field("status").as_deref() {
        Some("Validated") => QuickLoginStatus::Validated,
        Some("UserLinked") => QuickLoginStatus::Linked {
            account_name: field("accountName").filter(|s| !s.trim().is_empty()),
        },
        Some("Cancelled") => QuickLoginStatus::Cancelled,
        Some("CodeInvalid") | Some("Expired") => QuickLoginStatus::Expired,
        _ => QuickLoginStatus::Pending,
    })
}

pub async fn quick_login_status(session: &QuickLoginSession) -> Result<QuickLoginStatus, String> {
    let response = post_with_csrf_handshake(
        format!("{}/auth-token-service/v1/login/status", endpoints::host("apis")),
        &serde_json::json!({ "code": session.code, "privateKey": session.private_key }),
    )
    .await?;
    let status = response.status().as_u16();
    let body = response.text().await.unwrap_or_default();
    parse_quick_login_status(status, &body)
}

/// O `.ROBLOSECURITY` de um `Set-Cookie`, se houver.
fn roblosecurity_from_headers(headers: &reqwest::header::HeaderMap) -> Option<String> {
    headers
        .get_all("set-cookie")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .find_map(|cookie| {
            cookie
                .strip_prefix(".ROBLOSECURITY=")
                .map(|rest| rest.split(';').next().unwrap_or_default().to_string())
        })
        .filter(|token| !token.is_empty())
}

/// Troca um Quick Login confirmado pela sessão da conta.
pub async fn quick_login_redeem(session: &QuickLoginSession) -> Result<String, String> {
    let response = post_with_csrf_handshake(
        format!("{}/v2/login", endpoints::host("auth")),
        &serde_json::json!({
            "ctype": "AuthToken",
            "cvalue": session.code,
            "password": session.private_key,
        }),
    )
    .await?;
    if let Some(token) = roblosecurity_from_headers(response.headers()) {
        return Ok(token);
    }
    if challenge_message(response.headers()).is_some() {
        return Err(QUICK_LOGIN_CHALLENGE_MESSAGE.to_string());
    }
    Err(format!(
        "Roblox didn't finish the sign-in (status {}). Try again with a new code, or use Browser Login.",
        response.status().as_u16()
    ))
}

#[cfg(test)]
mod quick_login_add_tests {
    use super::*;
    use crate::api::endpoints::test_support::{mock_path, mock_server};
    use wiremock::matchers::{body_partial_json, header, method, path};
    use wiremock::{Mock, Request, ResponseTemplate};

    #[test]
    fn a_created_session_needs_both_code_and_private_key() {
        let ok = parse_quick_login_session(
            r#"{"code":"ABC123","status":"Created","privateKey":"pk-1","expirationTime":"2026-10-11T10:00:00Z"}"#,
        )
        .unwrap();
        assert_eq!(ok.code, "ABC123");
        assert_eq!(ok.private_key, "pk-1");
        assert_eq!(ok.expires_at.as_deref(), Some("2026-10-11T10:00:00Z"));
        assert!(parse_quick_login_session(r#"{"code":"ABC123"}"#).is_err());
        assert!(parse_quick_login_session(r#"{"privateKey":"x"}"#).is_err());
        assert!(parse_quick_login_session("not json").is_err());
    }

    #[test]
    fn the_status_maps_every_roblox_state() {
        assert_eq!(parse_quick_login_status(200, r#"{"status":"Created"}"#), Ok(QuickLoginStatus::Pending));
        assert_eq!(
            parse_quick_login_status(200, r#"{"status":"UserLinked","accountName":"Someone"}"#),
            Ok(QuickLoginStatus::Linked { account_name: Some("Someone".into()) })
        );
        assert_eq!(
            parse_quick_login_status(200, r#"{"status":"UserLinked","accountName":""}"#),
            Ok(QuickLoginStatus::Linked { account_name: None })
        );
        assert_eq!(parse_quick_login_status(200, r#"{"status":"Validated"}"#), Ok(QuickLoginStatus::Validated));
        assert_eq!(parse_quick_login_status(200, r#"{"status":"Cancelled"}"#), Ok(QuickLoginStatus::Cancelled));
        assert_eq!(parse_quick_login_status(400, r#""CodeInvalid""#), Ok(QuickLoginStatus::Expired));
        assert_eq!(parse_quick_login_status(200, "{}"), Ok(QuickLoginStatus::Pending));
        assert!(parse_quick_login_status(500, "").is_err());
    }

    #[test]
    fn the_status_serializes_with_a_kind_tag_for_the_ui() {
        let json = serde_json::to_value(QuickLoginStatus::Linked { account_name: Some("A".into()) }).unwrap();
        assert_eq!(json["kind"], "linked");
        assert_eq!(json["accountName"], "A");
        assert_eq!(serde_json::to_value(QuickLoginStatus::Expired).unwrap()["kind"], "expired");
    }

    #[tokio::test]
    async fn create_does_the_csrf_handshake_and_returns_the_code() {
        let server = mock_server().await;
        Mock::given(method("POST"))
            .and(path(mock_path("apis", "/auth-token-service/v1/login/create")))
            .and(|req: &Request| !req.headers.contains_key("x-csrf-token"))
            .respond_with(ResponseTemplate::new(403).insert_header("x-csrf-token", "ql-create-csrf"))
            .mount(server)
            .await;
        Mock::given(method("POST"))
            .and(path(mock_path("apis", "/auth-token-service/v1/login/create")))
            .and(header("x-csrf-token", "ql-create-csrf"))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                r#"{"code":"QWE789","status":"Created","privateKey":"pk-create"}"#,
            ))
            .mount(server)
            .await;

        let session = quick_login_create().await.expect("session");
        assert_eq!(session.code, "QWE789");
        assert_eq!(session.private_key, "pk-create");
    }

    #[tokio::test]
    async fn status_sends_code_and_private_key() {
        let server = mock_server().await;
        Mock::given(method("POST"))
            .and(path(mock_path("apis", "/auth-token-service/v1/login/status")))
            .and(body_partial_json(serde_json::json!({ "code": "ST0001", "privateKey": "pk-status" })))
            .respond_with(ResponseTemplate::new(200).set_body_string(r#"{"status":"Validated"}"#))
            .mount(server)
            .await;
        let session = QuickLoginSession {
            code: "ST0001".into(),
            private_key: "pk-status".into(),
            expires_at: None,
        };
        assert_eq!(quick_login_status(&session).await, Ok(QuickLoginStatus::Validated));
    }

    #[tokio::test]
    async fn redeem_returns_the_session_cookie() {
        let server = mock_server().await;
        Mock::given(method("POST"))
            .and(path(mock_path("auth", "/v2/login")))
            .and(body_partial_json(serde_json::json!({
                "ctype": "AuthToken",
                "cvalue": "RD0001",
                "password": "pk-redeem"
            })))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("set-cookie", ".ROBLOSECURITY=_|WARNING|_ql-cookie; domain=.roblox.com; path=/"),
            )
            .mount(server)
            .await;
        let session = QuickLoginSession {
            code: "RD0001".into(),
            private_key: "pk-redeem".into(),
            expires_at: None,
        };
        assert_eq!(quick_login_redeem(&session).await, Ok("_|WARNING|_ql-cookie".into()));
    }

    #[tokio::test]
    async fn a_challenge_stops_with_a_clear_message_instead_of_being_solved() {
        let server = mock_server().await;
        Mock::given(method("POST"))
            .and(path(mock_path("auth", "/v2/login")))
            .and(body_partial_json(serde_json::json!({ "cvalue": "CH0001" })))
            .respond_with(
                ResponseTemplate::new(403)
                    .insert_header("rblx-challenge-id", "abc")
                    .insert_header("rblx-challenge-type", "captcha"),
            )
            .mount(server)
            .await;
        let session = QuickLoginSession {
            code: "CH0001".into(),
            private_key: "pk-challenge".into(),
            expires_at: None,
        };
        assert_eq!(
            quick_login_redeem(&session).await,
            Err(QUICK_LOGIN_CHALLENGE_MESSAGE.to_string())
        );
    }

    #[test]
    fn quick_login_urls_come_from_endpoints() {
        // Literal `https://*.roblox.com` aqui quebraria os testes mockados.
        let source = include_str!("auth.rs");
        let section = source
            .split("// ── Quick Login do lado de quem **entra**")
            .nth(1)
            .and_then(|s| s.split("#[cfg(test)]").next())
            .expect("section");
        assert!(!section.contains("https://apis.roblox.com"));
        assert!(!section.contains("https://auth.roblox.com"));
    }
}

// ── perfil ───────────────────────────────────────────────────────────────────

/// Teto do "About" no Roblox, em caracteres.
pub const PROFILE_DESCRIPTION_MAX: usize = 1000;

/// Troca o nome de exibição. Recusa: a frase do Roblox, ou o corpo cru.
pub async fn set_display_name(security_token: &str, user_id: i64, display_name: &str) -> Result<(), String> {
    let csrf = get_csrf_token(security_token).await?;
    let url = format!("{}/v1/users/{user_id}/display-names", endpoints::host("users"));
    let request = as_account(build_client().patch(url), security_token)
        .json(&serde_json::json!({ "newDisplayName": display_name }));
    let response = send_with_csrf_retry(request, &csrf).await?;
    if response.status().is_success() {
        return Ok(());
    }
    let body = response.text().await.unwrap_or_default();
    Err(roblox_error_message(&body).unwrap_or_else(|| format!("Failed to set display name: {body}")))
}

/// Grava o "About" e devolve o texto que o Roblox guardou (ele filtra palavras).
pub async fn set_description(security_token: &str, description: &str) -> Result<String, String> {
    if description.chars().count() > PROFILE_DESCRIPTION_MAX {
        return Err(format!(
            "The description is longer than {PROFILE_DESCRIPTION_MAX} characters"
        ));
    }
    let csrf = get_csrf_token(security_token).await?;
    let url = format!("{}/v1/description", endpoints::host("users"));
    let request = as_account(build_client().post(url), security_token)
        .json(&serde_json::json!({ "description": description }));
    let response = send_with_csrf_retry(request, &csrf).await?;
    let status = response.status();
    let body = response.text().await.unwrap_or_default();
    if status.is_success() {
        let saved = serde_json::from_str::<serde_json::Value>(&body)
            .ok()
            .and_then(|v| v.get("description").and_then(|d| d.as_str()).map(str::to_string));
        return Ok(saved.unwrap_or_else(|| description.to_string()));
    }
    if let Some(message) = roblox_error_message(&body) {
        return Err(message);
    }
    Err(format!(
        "Failed to set description (status {}): {}",
        status.as_u16(),
        body.chars().take(200).collect::<String>()
    ))
}

/// Decisões da reescrita do B01 (spec, "Decisões (17/11/2026)") em `auth.rs`.
#[cfg(test)]
mod b01_decision_tests {
    use super::*;
    use crate::api::endpoints::test_support::{cookie_of, mock_path, mock_server};
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, ResponseTemplate};

    /// D3: um espaço só entre as duas frases da conta moderada.
    #[test]
    fn d3_the_moderated_account_message_has_no_run_of_spaces() {
        let text = moderated_account_message();
        assert!(!text.contains("  "), "{text}");
        assert!(text.starts_with("Roblox is restricting this account"));
        assert!(is_moderated_account_error(&text));
    }

    /// D7: só quatro dígitos ASCII saem do app (antes bastavam quatro bytes).
    /// Nenhum mock montado: um pedido que saísse mudaria o erro.
    #[tokio::test]
    async fn d7_the_pin_must_be_exactly_four_ascii_digits() {
        for pin in ["12a4", "abcd", "123 ", " 123", "12.4", "\u{0661}\u{0662}", "1234\n", "12345", ""] {
            assert_eq!(unlock_pin("b01-d7-never-sent", pin).await.unwrap_err(), "Pin must be 4 digits", "{pin:?}");
        }
    }

    /// D10: a resposta ilegível não vai para a mensagem (pode ter e-mail ou
    /// outro dado da conta); só o status e o que ela parece ser.
    #[tokio::test]
    async fn d10_an_unreadable_account_answer_never_echoes_the_body() {
        let server = mock_server().await;
        Mock::given(method("GET"))
            .and(path(mock_path("www", "/my/account/json")))
            .and(header("cookie", cookie_of("b01-d10")))
            .respond_with(ResponseTemplate::new(200).set_body_string(r#"{"UserEmail":"someone@example.com","Name":7}"#))
            .mount(server)
            .await;
        let err = validate_cookie("b01-d10").await.unwrap_err();
        assert!(err.starts_with("Failed to parse account info: "), "{err}");
        assert!(err.contains("status 200"), "{err}");
        assert!(!err.contains("someone@example.com") && !err.contains("UserEmail"), "{err}");
    }
}

#[cfg(test)]
mod auth_http_tests {
    use super::*;
    use crate::api::endpoints::test_support::{cookie_of, mock_path, mock_server, mount_csrf};
    use wiremock::matchers::{header, header_exists, method, path};
    use wiremock::{Mock, ResponseTemplate};

    #[tokio::test]
    async fn validate_cookie_parses_account_info() {
        let server = mock_server().await;
        Mock::given(method("GET"))
            .and(path(mock_path("www", "/my/account/json")))
            .and(header("cookie", cookie_of("valid-cookie")))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "UserId": 1234,
                "Name": "alt_one",
                "DisplayName": "Alt One",
                "UserEmail": "a***@example.com",
                "IsEmailVerified": true,
                "AgeBracket": 0,
                "UserAbove13": true
            })))
            .mount(server)
            .await;

        let info = validate_cookie("valid-cookie").await.expect("account info");
        assert_eq!(info.user_id, 1234);
        assert_eq!(info.name, "alt_one");
        assert_eq!(info.display_name, "Alt One");
        assert!(info.is_email_verified);
        assert!(info.user_above_13);
    }

    /// Ticket 0051: www respondeu 200 com uma página HTML. A API de usuários
    /// responde a conta, e o cadastro segue.
    #[tokio::test]
    async fn an_html_page_from_www_falls_back_to_the_users_api() {
        let server = mock_server().await;
        Mock::given(method("GET"))
            .and(path(mock_path("www", "/my/account/json")))
            .and(header("cookie", cookie_of("t0051-html")))
            .respond_with(ResponseTemplate::new(200).set_body_string("<!DOCTYPE html><html><head><title> Just a moment... </title></head><body>secret@example.com</body></html>"))
            .mount(server)
            .await;
        Mock::given(method("GET"))
            .and(path(mock_path("users", "/v1/users/authenticated")))
            .and(header("cookie", cookie_of("t0051-html")))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({"id": 4321, "name": "alt_tr", "displayName": "Alt TR"})))
            .mount(server)
            .await;
        let info = validate_cookie("t0051-html").await.expect("the users API answers");
        assert_eq!(info.user_id, 4321);
        assert_eq!(info.name, "alt_tr");
        assert_eq!(info.display_name, "Alt TR");
    }

    /// Ticket 0051: www com página HTML e a API de usuários também falhando: o
    /// erro é o da página da conta (diz o que veio), sem eco do corpo.
    #[tokio::test]
    async fn an_html_page_with_the_users_api_also_failing_keeps_the_www_error() {
        let server = mock_server().await;
        Mock::given(method("GET"))
            .and(path(mock_path("www", "/my/account/json")))
            .and(header("cookie", cookie_of("t0051-both")))
            .respond_with(ResponseTemplate::new(200).set_body_string("<html><title>Blocked</title><p>secret@example.com</p></html>"))
            .mount(server)
            .await;
        Mock::given(method("GET"))
            .and(path(mock_path("users", "/v1/users/authenticated")))
            .and(header("cookie", cookie_of("t0051-both")))
            .respond_with(ResponseTemplate::new(503))
            .mount(server)
            .await;
        let err = validate_cookie("t0051-both").await.unwrap_err();
        assert!(err.starts_with("Failed to parse account info: "), "{err}");
        assert!(err.contains("status 200") && err.contains("an HTML page"), "{err}");
        assert!(!err.contains("secret@example.com") && !err.contains("Blocked"), "{err}");
    }

    /// Ticket 0051 (07/12/2026): www.roblox.com não respondeu (erro de
    /// transporte, aqui um teto estourado). A API de usuários é outro host e
    /// responde a conta: o cadastro segue em vez de parar no erro de rede.
    #[tokio::test]
    async fn a_transport_error_on_www_falls_back_to_the_users_api() {
        let _gate = crate::api::http_client::test_support::gate().await;
        let _short = crate::api::http_client::test_support::shorten(None, Some(std::time::Duration::from_millis(400)));
        let server = mock_server().await;
        Mock::given(method("GET"))
            .and(path(mock_path("www", "/my/account/json")))
            .and(header("cookie", cookie_of("t0051-www-down")))
            .respond_with(ResponseTemplate::new(200).set_delay(std::time::Duration::from_secs(3)))
            .mount(server)
            .await;
        Mock::given(method("GET"))
            .and(path(mock_path("users", "/v1/users/authenticated")))
            .and(header("cookie", cookie_of("t0051-www-down")))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({ "id": 4321, "name": "alt_tr", "displayName": "" })))
            .mount(server)
            .await;
        let info = validate_cookie("t0051-www-down").await.expect("the users API answers");
        assert_eq!(info.user_id, 4321);
        assert_eq!(info.name, "alt_tr");
    }

    /// Os dois hosts sem resposta: fica o erro de rede do www (o que a pessoa
    /// tentou), não o da reserva.
    #[tokio::test]
    async fn a_transport_error_on_both_hosts_keeps_the_www_error() {
        let _gate = crate::api::http_client::test_support::gate().await;
        let _short = crate::api::http_client::test_support::shorten(None, Some(std::time::Duration::from_millis(400)));
        let server = mock_server().await;
        for (host, route) in [("www", "/my/account/json"), ("users", "/v1/users/authenticated")] {
            Mock::given(method("GET"))
                .and(path(mock_path(host, route)))
                .and(header("cookie", cookie_of("t0051-all-down")))
                .respond_with(ResponseTemplate::new(200).set_delay(std::time::Duration::from_secs(3)))
                .mount(server)
                .await;
        }
        let err = validate_cookie("t0051-all-down").await.unwrap_err();
        assert!(err.starts_with("Roblox took too long to answer"), "{err}");
    }

    /// Ticket 0051: a API de usuários dizendo 401 é a resposta certa (cookie inválido).
    #[tokio::test]
    async fn an_html_page_then_users_api_401_says_the_cookie_is_invalid() {
        let server = mock_server().await;
        Mock::given(method("GET"))
            .and(path(mock_path("www", "/my/account/json")))
            .and(header("cookie", cookie_of("t0051-401")))
            .respond_with(ResponseTemplate::new(200).set_body_string("<html><title>x</title></html>"))
            .mount(server)
            .await;
        Mock::given(method("GET"))
            .and(path(mock_path("users", "/v1/users/authenticated")))
            .and(header("cookie", cookie_of("t0051-401")))
            .respond_with(ResponseTemplate::new(401))
            .mount(server)
            .await;
        assert_eq!(validate_cookie("t0051-401").await.unwrap_err(), "Invalid cookie (status 401)");
    }

    #[test]
    fn the_logged_title_is_trimmed_cut_and_never_the_body() {
        assert_eq!(html_title("<html><head><TITLE>
  Just   a moment...
</TITLE></head><body>secret</body>").as_deref(), Some("Just a moment..."));
        assert_eq!(html_title("<html><body>no title, secret</body></html>"), None);
        assert_eq!(html_title("<title>   </title>"), None);
        assert_eq!(html_title(&format!("<title>{}</title>", "a".repeat(500))).map(|t| t.chars().count()), Some(80));
        assert_eq!(html_title("<title>Bloqueado: Erişim engellendi</title>").as_deref(), Some("Bloqueado: Erişim engellendi"));
    }

    #[tokio::test]
    async fn validate_cookie_rejects_unauthorized() {
        let server = mock_server().await;
        Mock::given(method("GET"))
            .and(path(mock_path("www", "/my/account/json")))
            .and(header("cookie", cookie_of("expired-cookie")))
            .respond_with(ResponseTemplate::new(401))
            .mount(server)
            .await;

        let err = validate_cookie("expired-cookie").await.unwrap_err();
        assert_eq!(err, "Invalid cookie (status 401)");
    }

    /// Conta moderada: a página `/my/account/json` redireciona (302) para
    /// `/not-approved`. O cookie é bom — antes isso virava "Invalid cookie
    /// (status 302)" e a conta não entrava (teste do dono, 10/10/2026).
    #[tokio::test]
    async fn validate_cookie_accepts_a_moderated_account_through_the_users_api() {
        let server = mock_server().await;
        Mock::given(method("GET"))
            .and(path(mock_path("www", "/my/account/json")))
            .and(header("cookie", cookie_of("moderated-cookie")))
            .respond_with(ResponseTemplate::new(302).insert_header("location", "https://www.roblox.com/not-approved"))
            .mount(server)
            .await;
        Mock::given(method("GET"))
            .and(path(mock_path("users", "/v1/users/authenticated")))
            .and(header("cookie", cookie_of("moderated-cookie")))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "id": 5678, "name": "banned_alt", "displayName": "Banned Alt"
            })))
            .mount(server)
            .await;

        let info = validate_cookie("moderated-cookie").await.expect("account info");
        assert_eq!(info.user_id, 5678);
        assert_eq!(info.name, "banned_alt");
        assert_eq!(info.display_name, "Banned Alt");
    }

    #[tokio::test]
    async fn validate_cookie_explains_a_moderated_account_the_users_api_refuses() {
        let server = mock_server().await;
        Mock::given(method("GET"))
            .and(path(mock_path("www", "/my/account/json")))
            .and(header("cookie", cookie_of("locked-cookie")))
            .respond_with(ResponseTemplate::new(302).insert_header("location", "https://www.roblox.com/not-approved"))
            .mount(server)
            .await;
        Mock::given(method("GET"))
            .and(path(mock_path("users", "/v1/users/authenticated")))
            .and(header("cookie", cookie_of("locked-cookie")))
            .respond_with(ResponseTemplate::new(403))
            .mount(server)
            .await;

        let err = validate_cookie("locked-cookie").await.unwrap_err();
        // É o erro que o "Fazer login de novo" reconhece como conta moderada.
        assert!(is_moderated_account_error(&err), "{err}");
        assert!(!is_moderated_account_error("Invalid cookie (status 401)"));
        assert!(err.contains("moderat"), "{err}");
        assert!(!err.contains("Invalid cookie"), "{err}");
    }

    #[tokio::test]
    async fn validate_cookie_still_rejects_a_dead_cookie_after_a_redirect() {
        let server = mock_server().await;
        Mock::given(method("GET"))
            .and(path(mock_path("www", "/my/account/json")))
            .and(header("cookie", cookie_of("dead-redirect")))
            .respond_with(ResponseTemplate::new(302).insert_header("location", "https://www.roblox.com/login"))
            .mount(server)
            .await;
        Mock::given(method("GET"))
            .and(path(mock_path("users", "/v1/users/authenticated")))
            .and(header("cookie", cookie_of("dead-redirect")))
            .respond_with(ResponseTemplate::new(401))
            .mount(server)
            .await;

        let err = validate_cookie("dead-redirect").await.unwrap_err();
        assert_eq!(err, "Invalid cookie (status 401)");
    }

    #[tokio::test]
    async fn validate_cookie_reports_non_json_body() {
        let server = mock_server().await;
        Mock::given(method("GET"))
            .and(path(mock_path("www", "/my/account/json")))
            .and(header("cookie", cookie_of("html-cookie")))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_raw("<!DOCTYPE html><html>login</html>", "text/html"),
            )
            .mount(server)
            .await;

        let err = validate_cookie("html-cookie").await.unwrap_err();
        assert!(
            err.starts_with("Failed to parse account info: "),
            "unexpected error: {}",
            err
        );
        // Decisão D10 da reescrita do B01 (17/11/2026): o corpo do Roblox não
        // vai mais para a mensagem (pode ter dado da conta); o resumo ainda
        // separa uma página de login de um erro da API.
        assert!(!err.contains("<!DOCTYPE html>"), "the body leaked: {}", err);
        assert!(err.contains("status 200, an HTML page"), "unexpected error: {}", err);
    }

    #[tokio::test]
    async fn get_csrf_token_reads_the_header_off_a_403() {
        mount_csrf("csrf-account", "csrf-token-abc").await;

        let token = get_csrf_token("csrf-account").await.expect("csrf token");
        assert_eq!(token, "csrf-token-abc");
    }

    #[tokio::test]
    async fn get_csrf_token_errors_when_header_is_missing() {
        let server = mock_server().await;
        Mock::given(method("POST"))
            .and(path(mock_path("auth", "/v1/authentication-ticket/")))
            .and(header("cookie", cookie_of("no-csrf-account")))
            .respond_with(ResponseTemplate::new(403).set_body_string("Token Validation Failed"))
            .mount(server)
            .await;

        let err = get_csrf_token("no-csrf-account").await.unwrap_err();
        assert!(err.starts_with("[403 Forbidden]"), "unexpected error: {}", err);
        assert!(err.contains("Token Validation Failed"), "unexpected error: {}", err);
    }

    #[tokio::test]
    async fn get_auth_ticket_returns_the_ticket_header() {
        let server = mock_server().await;
        mount_csrf("ticket-account", "csrf-for-ticket").await;

        Mock::given(method("POST"))
            .and(path(mock_path("auth", "/v1/authentication-ticket/")))
            .and(header("cookie", cookie_of("ticket-account")))
            .and(header_exists("x-csrf-token"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("rbx-authentication-ticket", "ticket-xyz"),
            )
            .mount(server)
            .await;

        let ticket = get_auth_ticket("ticket-account").await.expect("ticket");
        assert_eq!(ticket, "ticket-xyz");
    }

    /// Only a 403 that says "User is moderated" is an AccountModerated error:
    /// other refusals keep the raw text and are not moved to "moderadas".
    #[tokio::test]
    async fn other_ticket_refusals_stay_raw() {
        let server = mock_server().await;
        mount_csrf("forbidden-account", "csrf-for-forbidden").await;
        Mock::given(method("POST"))
            .and(path(mock_path("auth", "/v1/authentication-ticket/")))
            .and(header("cookie", cookie_of("forbidden-account")))
            .and(header_exists("x-csrf-token"))
            .respond_with(ResponseTemplate::new(403).set_body_json(serde_json::json!({
                "errors": [{ "code": 0, "message": "Something else" }]
            })))
            .mount(server)
            .await;
        let err = get_auth_ticket("forbidden-account").await.unwrap_err();
        assert!(!is_account_moderated_error(&err), "{err}");
        assert!(err.starts_with("Failed to get authentication ticket (status 403): "), "{err}");
    }

    /// Um 403 do ticket que traz **outro** `x-csrf-token` (o token girou entre
    /// os dois pedidos): pede o ticket de novo com o token novo, sem renovar a
    /// sessão (onda 3 do lote RAM+, "corrigir 403 sozinho").
    #[tokio::test]
    async fn a_ticket_403_with_a_new_csrf_token_is_asked_again_with_it() {
        let server = mock_server().await;
        mount_csrf("rotated-csrf-account", "csrf-velho").await;
        Mock::given(method("POST"))
            .and(path(mock_path("auth", "/v1/authentication-ticket/")))
            .and(header("cookie", cookie_of("rotated-csrf-account")))
            .and(header("x-csrf-token", "csrf-velho"))
            .respond_with(ResponseTemplate::new(403).insert_header("x-csrf-token", "csrf-novo"))
            .mount(server)
            .await;
        Mock::given(method("POST"))
            .and(path(mock_path("auth", "/v1/authentication-ticket/")))
            .and(header("cookie", cookie_of("rotated-csrf-account")))
            .and(header("x-csrf-token", "csrf-novo"))
            .respond_with(ResponseTemplate::new(200).insert_header("rbx-authentication-ticket", "ticket-novo"))
            .mount(server)
            .await;

        let ticket = get_auth_ticket("rotated-csrf-account").await.expect("ticket");
        assert_eq!(ticket, "ticket-novo");
    }

    /// O 403 que sobra depois do token novo nunca pode parecer sessão morta:
    /// senão o `run_with_session_retry` da fila renovaria a sessão (e
    /// derrubaria as outras sessões da conta).
    #[tokio::test]
    async fn a_plain_ticket_403_is_never_a_session_error() {
        let server = mock_server().await;
        mount_csrf("plain-403-account", "csrf-plain").await;
        Mock::given(method("POST"))
            .and(path(mock_path("auth", "/v1/authentication-ticket/")))
            .and(header("cookie", cookie_of("plain-403-account")))
            .and(header_exists("x-csrf-token"))
            .respond_with(ResponseTemplate::new(403).set_body_string("Forbidden"))
            .mount(server)
            .await;
        let err = get_auth_ticket("plain-403-account").await.unwrap_err();
        assert!(is_plain_ticket_refusal(&err), "{err}");
        assert!(!crate::is_auth_session_error(&err), "{err}");
        assert!(!is_account_moderated_error(&err), "{err}");
    }

    #[test]
    fn only_a_plain_ticket_403_is_worth_asking_again() {
        assert!(is_plain_ticket_refusal("Failed to get authentication ticket (status 403): "));
        assert!(!is_plain_ticket_refusal("Failed to get authentication ticket (status 401): "));
        assert!(!is_plain_ticket_refusal(&account_moderated_error(
            "Failed to get authentication ticket (status 403): User is moderated"
        )));
        assert!(!is_plain_ticket_refusal("Roblox wants to verify this account (a CAPTCHA). Open it"));
    }

    #[test]
    fn the_marker_is_found_inside_a_wrapped_error() {
        let wrapped = format!(
            "Failed to get auth ticket for launch: {}",
            account_moderated_error("Failed to get authentication ticket (status 403): {}")
        );
        assert!(is_account_moderated_error(&wrapped));
        assert!(!is_account_moderated_error("Failed to get authentication ticket (status 401): "));
        assert!(ticket_refusal_is_moderation(403, r#"{"errors":[{"message":"User is moderated"}]}"#));
        assert!(!ticket_refusal_is_moderation(401, "User is moderated"));
    }

    /// 429 no pedido do ticket (suporte, 05/12/2026: 18 contas de uma VPS):
    /// o erro diz que é limite, carrega o `Retry-After` e não é sessão morta —
    /// senão o launch renovaria a sessão e derrubaria os outros clientes.
    #[tokio::test]
    async fn a_ticket_429_is_a_rate_limit_with_its_retry_after() {
        let server = mock_server().await;
        mount_csrf("ticket-429-account", "csrf-for-429").await;
        Mock::given(method("POST"))
            .and(path(mock_path("auth", "/v1/authentication-ticket/")))
            .and(header("cookie", cookie_of("ticket-429-account")))
            .and(header_exists("x-csrf-token"))
            .respond_with(
                ResponseTemplate::new(429)
                    .insert_header("retry-after", "30")
                    .set_body_string("{\"errors\":[{\"code\":0,\"message\":\"TooManyRequests\"}]}"),
            )
            .mount(server)
            .await;
        let err = get_auth_ticket("ticket-429-account").await.unwrap_err();
        assert_eq!(ticket_rate_limit(&err), Some(TicketRateLimit { retry_after_secs: Some(30) }), "{err}");
        assert!(!crate::launch_error_means_dead_session(&err), "{err}");
        assert!(!is_plain_ticket_refusal(&err), "{err}");
        assert!(!is_account_moderated_error(&err), "{err}");
    }

    /// O pedido do token (o primeiro dos dois) também pode tomar o 429.
    #[tokio::test]
    async fn a_csrf_429_is_a_rate_limit_too() {
        let server = mock_server().await;
        Mock::given(method("POST"))
            .and(path(mock_path("auth", "/v1/authentication-ticket/")))
            .and(header("cookie", cookie_of("csrf-429-account")))
            .respond_with(ResponseTemplate::new(429).set_body_string("Too many requests"))
            .mount(server)
            .await;
        let err = get_auth_ticket("csrf-429-account").await.unwrap_err();
        assert_eq!(ticket_rate_limit(&err), Some(TicketRateLimit { retry_after_secs: None }), "{err}");
        assert!(!crate::launch_error_means_dead_session(&err), "{err}");
    }

    #[test]
    fn only_the_status_makes_a_ticket_error_a_rate_limit() {
        // "429" no corpo de outra recusa não é limite: atrasaria o launch à toa.
        assert_eq!(ticket_rate_limit("Failed to get authentication ticket (status 403): id 4291"), None);
        assert_eq!(ticket_rate_limit("[403 Forbidden] 429"), None);
        assert_eq!(ticket_rate_limit("network timeout 429"), None);
        assert_eq!(
            ticket_rate_limit("Failed to get authentication ticket (status 429): "),
            Some(TicketRateLimit { retry_after_secs: None })
        );
        assert_eq!(
            ticket_rate_limit("[429 Too Many Requests] (retry-after 12s) slow down"),
            Some(TicketRateLimit { retry_after_secs: Some(12) })
        );
    }

    #[test]
    fn retry_after_reads_seconds_and_http_dates() {
        let mut headers = reqwest::header::HeaderMap::new();
        assert_eq!(retry_after_secs(&headers, 0), None);
        headers.insert("retry-after", "45".parse().unwrap());
        assert_eq!(retry_after_secs(&headers, 0), Some(45));
        headers.insert("retry-after", "soon".parse().unwrap());
        assert_eq!(retry_after_secs(&headers, 0), None);
        // Data HTTP: segundos que faltam a partir de `now_secs`.
        headers.insert("retry-after", "Thu, 01 Jan 1970 00:01:40 GMT".parse().unwrap());
        assert_eq!(retry_after_secs(&headers, 40), Some(60));
        // Data no passado: nada a esperar além do ritmo normal.
        assert_eq!(retry_after_secs(&headers, 1_000), None);
    }

    #[tokio::test]
    async fn get_auth_ticket_surfaces_a_moderated_account() {
        let server = mock_server().await;
        mount_csrf("moderated-account", "csrf-for-moderated").await;

        Mock::given(method("POST"))
            .and(path(mock_path("auth", "/v1/authentication-ticket/")))
            .and(header("cookie", cookie_of("moderated-account")))
            .and(header_exists("x-csrf-token"))
            .respond_with(ResponseTemplate::new(403).set_body_json(serde_json::json!({
                "errors": [{ "code": 0, "message": "User is moderated" }]
            })))
            .mount(server)
            .await;

        let err = get_auth_ticket("moderated-account").await.unwrap_err();
        // Typed error: the marker first, Roblox's own text kept after it.
        assert!(is_account_moderated_error(&err), "no AccountModerated marker: {}", err);
        assert!(
            err.starts_with("account-moderated: Failed to get authentication ticket (status 403): "),
            "unexpected error: {}",
            err
        );
        assert!(err.contains("User is moderated"), "raw detail lost: {}", err);
        // Never a reason to refresh the session or to wait and retry.
        assert!(!crate::is_auth_session_error(&err), "{err}");
        assert!(!crate::is_429_related_error(&err), "{err}");
        // The launch flow reads this marker to ask Roblox for the real state
        // (ban or captcha lock); it never moves the account on the text alone.
        assert!(
            crate::is_moderated_error(&err),
            "launch_shared::is_moderated_error should classify: {}",
            err
        );
    }
}

/// O ticket com o `clientAssertion` primeiro e o método antigo de reserva.
/// Cada teste usa o seu próprio token para os mocks não se cruzarem.
#[cfg(test)]
mod client_assertion_tests {
    use super::*;
    use crate::api::endpoints::test_support::{cookie_of, mock_path, mock_server, mount_csrf};
    use wiremock::matchers::{body_partial_json, header, method, path};
    use wiremock::{Mock, Request, ResponseTemplate};

    async fn mount_assertion(token: &str, response: ResponseTemplate) {
        Mock::given(method("GET"))
            .and(path(mock_path("auth", "/v1/client-assertion/")))
            .and(header("cookie", cookie_of(token)))
            .respond_with(response)
            .mount(mock_server().await)
            .await;
    }

    fn ticket_with_assertion(token: &str, response: ResponseTemplate) -> Mock {
        Mock::given(method("POST"))
            .and(path(mock_path("auth", "/v1/authentication-ticket/")))
            .and(header("cookie", cookie_of(token)))
            .and(header("x-csrf-token", "csrf-ca"))
            .and(body_partial_json(serde_json::json!({ "clientAssertion": "assertion-1" })))
            .respond_with(response)
    }

    fn ticket_without_assertion(token: &str, response: ResponseTemplate) -> Mock {
        Mock::given(method("POST"))
            .and(path(mock_path("auth", "/v1/authentication-ticket/")))
            .and(header("cookie", cookie_of(token)))
            .and(header("x-csrf-token", "csrf-ca"))
            .and(|req: &Request| req.body.is_empty())
            .respond_with(response)
    }

    fn assertion_ok() -> ResponseTemplate {
        ResponseTemplate::new(200).set_body_json(serde_json::json!({ "clientAssertion": "assertion-1" }))
    }

    fn ticket_ok(ticket: &str) -> ResponseTemplate {
        ResponseTemplate::new(200).insert_header("rbx-authentication-ticket", ticket)
    }

    #[tokio::test]
    async fn an_accepted_assertion_goes_in_the_ticket_body() {
        let token = "ca-accepted";
        mount_csrf(token, "csrf-ca").await;
        mount_assertion(token, assertion_ok()).await;
        // Se o pedido saísse sem o assertion, este mock responderia outro ticket.
        ticket_without_assertion(token, ticket_ok("ticket-old")).mount(mock_server().await).await;
        ticket_with_assertion(token, ticket_ok("ticket-new")).mount(mock_server().await).await;

        assert_eq!(get_auth_ticket(token).await.expect("ticket"), "ticket-new");
    }

    #[tokio::test]
    async fn a_refused_assertion_falls_back_to_the_old_request() {
        let token = "ca-refused";
        mount_csrf(token, "csrf-ca").await;
        mount_assertion(token, ResponseTemplate::new(401)).await;
        ticket_without_assertion(token, ticket_ok("ticket-old")).mount(mock_server().await).await;

        assert_eq!(get_auth_ticket(token).await.expect("ticket"), "ticket-old");
    }

    #[tokio::test]
    async fn a_missing_or_malformed_assertion_falls_back() {
        // Sem mock de client-assertion: o mock server responde 404.
        let token = "ca-missing";
        mount_csrf(token, "csrf-ca").await;
        ticket_without_assertion(token, ticket_ok("ticket-old")).mount(mock_server().await).await;
        assert_eq!(get_auth_ticket(token).await.expect("ticket"), "ticket-old");

        let token = "ca-garbage";
        mount_csrf(token, "csrf-ca").await;
        mount_assertion(token, ResponseTemplate::new(200).set_body_string("<html>not json</html>")).await;
        ticket_without_assertion(token, ticket_ok("ticket-old-2")).mount(mock_server().await).await;
        assert_eq!(get_auth_ticket(token).await.expect("ticket"), "ticket-old-2");

        let token = "ca-empty";
        mount_csrf(token, "csrf-ca").await;
        mount_assertion(
            token,
            ResponseTemplate::new(200).set_body_json(serde_json::json!({ "clientAssertion": "" })),
        )
        .await;
        ticket_without_assertion(token, ticket_ok("ticket-old-3")).mount(mock_server().await).await;
        assert_eq!(get_auth_ticket(token).await.expect("ticket"), "ticket-old-3");
    }

    #[tokio::test]
    async fn a_ticket_refused_with_the_assertion_is_retried_the_old_way() {
        let token = "ca-ticket-refused";
        mount_csrf(token, "csrf-ca").await;
        mount_assertion(token, assertion_ok()).await;
        ticket_with_assertion(token, ResponseTemplate::new(400).set_body_string("bad assertion"))
            .mount(mock_server().await)
            .await;
        ticket_without_assertion(token, ticket_ok("ticket-old")).mount(mock_server().await).await;

        assert_eq!(get_auth_ticket(token).await.expect("ticket"), "ticket-old");
    }

    #[tokio::test]
    async fn a_hanging_assertion_fetch_is_capped_and_the_old_way_goes_on() {
        let token = "ca-hang-fetch";
        mount_csrf(token, "csrf-ca").await;
        mount_assertion(token, assertion_ok().set_delay(Duration::from_secs(60))).await;
        ticket_without_assertion(token, ticket_ok("ticket-old")).mount(mock_server().await).await;

        let started = std::time::Instant::now();
        let ticket = get_auth_ticket_within(token, Duration::from_millis(500), Duration::from_secs(10))
            .await
            .expect("ticket");
        let elapsed = started.elapsed();
        eprintln!("hanging GET capped: {elapsed:?}");
        assert_eq!(ticket, "ticket-old");
        assert!(elapsed < Duration::from_secs(3), "{elapsed:?}");
    }

    #[tokio::test]
    async fn a_hanging_ticket_with_the_assertion_goes_straight_to_the_old_way() {
        let token = "ca-hang-ticket";
        mount_csrf(token, "csrf-ca").await;
        mount_assertion(token, assertion_ok()).await;
        ticket_with_assertion(token, ticket_ok("ticket-new").set_delay(Duration::from_secs(60)))
            .mount(mock_server().await)
            .await;
        ticket_without_assertion(token, ticket_ok("ticket-old")).mount(mock_server().await).await;

        let started = std::time::Instant::now();
        let ticket = get_auth_ticket_within(token, Duration::from_secs(5), Duration::from_millis(500))
            .await
            .expect("ticket");
        let elapsed = started.elapsed();
        eprintln!("hanging POST capped: {elapsed:?}");
        assert_eq!(ticket, "ticket-old");
        assert!(elapsed < Duration::from_secs(3), "{elapsed:?}");
    }

    #[tokio::test]
    async fn a_429_with_the_assertion_is_not_repeated() {
        let token = "ca-429";
        mount_csrf(token, "csrf-ca").await;
        mount_assertion(token, assertion_ok()).await;
        ticket_with_assertion(token, ResponseTemplate::new(429).insert_header("retry-after", "7"))
            .mount(mock_server().await)
            .await;
        // Se repetisse sem o assertion, entregaria este ticket.
        ticket_without_assertion(token, ticket_ok("ticket-old")).mount(mock_server().await).await;

        let err = get_auth_ticket(token).await.unwrap_err();
        let limit = ticket_rate_limit(&err).expect("a rate limit error");
        assert_eq!(limit.retry_after_secs, Some(7));
    }

    #[tokio::test]
    async fn a_moderated_account_is_not_repeated() {
        let token = "ca-moderated";
        mount_csrf(token, "csrf-ca").await;
        mount_assertion(token, assertion_ok()).await;
        ticket_with_assertion(
            token,
            ResponseTemplate::new(403).set_body_json(serde_json::json!({
                "errors": [{ "code": 0, "message": "User is moderated" }]
            })),
        )
        .mount(mock_server().await)
        .await;
        ticket_without_assertion(token, ticket_ok("ticket-old")).mount(mock_server().await).await;

        let err = get_auth_ticket(token).await.unwrap_err();
        assert!(is_account_moderated_error(&err), "{err}");
    }

    #[tokio::test]
    async fn the_log_lines_never_carry_the_cookie_or_the_assertion() {
        // `fetch_client_assertion` só escreve status e frases fixas; a
        // redação do Console cobre o resto. Confere o que o texto de erro do
        // ticket recusado deixa passar para o log (só o status).
        let token = "_|WARNING:-DO-NOT-SHARE-secretvalue";
        mount_csrf(token, "csrf-ca").await;
        mount_assertion(token, assertion_ok()).await;
        ticket_with_assertion(token, ResponseTemplate::new(400).set_body_string("assertion-1 echoed"))
            .mount(mock_server().await)
            .await;
        ticket_without_assertion(token, ticket_ok("ticket-old")).mount(mock_server().await).await;
        let lines = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let sink = lines.clone();
        crate::api::net_diag::set_sink(Box::new(move |_, line| sink.lock().unwrap().push(line)));

        assert_eq!(get_auth_ticket(token).await.expect("ticket"), "ticket-old");
        for line in lines.lock().unwrap().iter() {
            assert!(!line.contains("secretvalue"), "{line}");
            assert!(!line.contains("assertion-1"), "{line}");
        }
    }
}


/// Everything in `auth.rs` that `auth_http_tests` does not already reach: the
/// pure code-normalisation guards and the pin / session / account-edit calls.
///
/// Every test uses its own `.ROBLOSECURITY` token so its mocks can never match
/// another test's request on the shared mock server.
/// The per-service XSRF retry behind `send_with_csrf_retry`.
///
/// Roblox issues XSRF tokens per service: the one `get_csrf_token` reads from
/// auth.roblox.com is refused by apis.roblox.com with
/// `{"code":0,"message":"XSRF token invalid"}`, and that 403 carries the token
/// the service does accept. Losing this retry breaks every share link.
#[cfg(test)]
mod csrf_retry_tests {
    use super::*;
    use crate::api::endpoints::test_support::{mock_path, mock_server};
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, Request, ResponseTemplate};

    /// Counts how many times the mock server was hit on one path.
    async fn hits(route: &str) -> usize {
        mock_server()
            .await
            .received_requests()
            .await
            .unwrap_or_default()
            .iter()
            .filter(|r| r.url.path() == route)
            .count()
    }

    /// Answers 200 for `good`, and 403 + `x-csrf-token: good` for anything
    /// else — the two mocks are mutually exclusive, so match order is
    /// irrelevant.
    async fn mount_service_token(route: &str, good: &'static str) {
        let server = mock_server().await;

        Mock::given(method("POST"))
            .and(path(route.to_string()))
            .and(header("x-csrf-token", good))
            .respond_with(ResponseTemplate::new(200).set_body_string("accepted"))
            .mount(server)
            .await;

        Mock::given(method("POST"))
            .and(path(route.to_string()))
            .and(move |req: &Request| {
                req.headers
                    .get("x-csrf-token")
                    .map(|v| v.as_bytes() != good.as_bytes())
                    .unwrap_or(true)
            })
            .respond_with(
                ResponseTemplate::new(403)
                    .insert_header("x-csrf-token", good)
                    .set_body_string(r#"{"errors":[{"code":0,"message":"XSRF token invalid"}]}"#),
            )
            .mount(server)
            .await;
    }

    #[tokio::test]
    async fn a_refused_token_is_replaced_by_the_one_the_service_hands_back() {
        let route = mock_path("apis", "/csrf-retry/replaced");
        mount_service_token(&route, "token-from-apis").await;

        let request = build_client().post(format!(
            "{}/csrf-retry/replaced",
            endpoints::host("apis")
        ));
        let response = send_with_csrf_retry(request, "token-from-auth")
            .await
            .expect("response");

        assert_eq!(response.status().as_u16(), 200);
        assert_eq!(response.text().await.unwrap(), "accepted");
        assert_eq!(hits(&route).await, 2, "should have retried exactly once");
    }

    /// The body has to survive the retry — a cloned builder that dropped it
    /// would resolve the wrong link.
    #[tokio::test]
    async fn the_body_is_resent_on_the_retry() {
        let route = mock_path("apis", "/csrf-retry/body");
        mount_service_token(&route, "token-body").await;

        let request = build_client()
            .post(format!("{}/csrf-retry/body", endpoints::host("apis")))
            .json(&serde_json::json!({ "linkId": "abc", "linkType": "ExperienceInvite" }));
        let response = send_with_csrf_retry(request, "stale").await.expect("response");
        assert_eq!(response.status().as_u16(), 200);

        let sent = mock_server()
            .await
            .received_requests()
            .await
            .unwrap_or_default();
        let bodies: Vec<String> = sent
            .iter()
            .filter(|r| r.url.path() == route)
            .map(|r| String::from_utf8_lossy(&r.body).to_string())
            .collect();
        assert_eq!(bodies.len(), 2);
        assert!(
            bodies.iter().all(|b| b.contains("\"linkId\":\"abc\"")),
            "body lost on retry: {:?}",
            bodies
        );
    }

    /// A token the service already accepts must not cost a second request.
    #[tokio::test]
    async fn an_accepted_token_is_sent_once() {
        let route = mock_path("apis", "/csrf-retry/accepted");
        mount_service_token(&route, "token-accepted").await;

        let request = build_client().post(format!(
            "{}/csrf-retry/accepted",
            endpoints::host("apis")
        ));
        let response = send_with_csrf_retry(request, "token-accepted")
            .await
            .expect("response");

        assert_eq!(response.status().as_u16(), 200);
        assert_eq!(hits(&route).await, 1);
    }

    /// A 403 that carries no token of its own is handed back untouched, so the
    /// caller reports Roblox's own message instead of retrying forever.
    #[tokio::test]
    async fn a_403_without_a_token_is_returned_as_is() {
        let route = mock_path("apis", "/csrf-retry/denied");
        Mock::given(method("POST"))
            .and(path(route.clone()))
            .respond_with(ResponseTemplate::new(403).set_body_string("Challenge is required"))
            .mount(mock_server().await)
            .await;

        let request = build_client().post(format!(
            "{}/csrf-retry/denied",
            endpoints::host("apis")
        ));
        let response = send_with_csrf_retry(request, "whatever")
            .await
            .expect("response");

        assert_eq!(response.status().as_u16(), 403);
        assert_eq!(response.text().await.unwrap(), "Challenge is required");
        assert_eq!(hits(&route).await, 1);
    }

    /// Repeating the same token would just be refused again.
    #[tokio::test]
    async fn the_same_token_is_not_retried() {
        let route = mock_path("apis", "/csrf-retry/same-token");
        Mock::given(method("POST"))
            .and(path(route.clone()))
            .respond_with(
                ResponseTemplate::new(403)
                    .insert_header("x-csrf-token", "loop-token")
                    .set_body_string("XSRF token invalid"),
            )
            .mount(mock_server().await)
            .await;

        let request = build_client().post(format!(
            "{}/csrf-retry/same-token",
            endpoints::host("apis")
        ));
        let response = send_with_csrf_retry(request, "loop-token")
            .await
            .expect("response");

        assert_eq!(response.status().as_u16(), 403);
        assert_eq!(hits(&route).await, 1);
    }
}

/// Roblox asking for a verification (2-step, CAPTCHA, password again…) on the
/// auth-ticket POST. It answers 403 with `rblx-challenge-*` headers; the raw
/// 403 used to reach the user as "Failed to get authentication ticket (status
/// 403)", which says nothing about what to do. The app never tries to solve the
/// challenge — it only says where to finish it.
#[cfg(test)]
mod auth_challenge_tests {
    use super::*;
    use crate::api::endpoints::test_support::{cookie_of, mock_path, mock_server, mount_csrf};
    use wiremock::matchers::{header, header_exists, method, path};
    use wiremock::{Mock, ResponseTemplate};

    async fn mount_challenge(token: &str, challenge_type: Option<&str>) {
        mount_csrf(token, &format!("csrf-{token}")).await;
        let mut response = ResponseTemplate::new(403)
            .insert_header("rblx-challenge-id", "11111111-2222-3333-4444-555555555555")
            .insert_header("rblx-challenge-metadata", "eyJ1c2VySWQiOiIxIn0=")
            .set_body_json(serde_json::json!({
                "errors": [{ "code": 0, "message": "Challenge is required to authorize the request" }]
            }));
        if let Some(kind) = challenge_type {
            response = response.insert_header("rblx-challenge-type", kind);
        }
        Mock::given(method("POST"))
            .and(path(mock_path("auth", "/v1/authentication-ticket/")))
            .and(header("cookie", cookie_of(token)))
            .and(header_exists("x-csrf-token"))
            .respond_with(response)
            .mount(mock_server().await)
            .await;
    }

    #[tokio::test]
    async fn a_two_step_challenge_becomes_a_clear_message() {
        mount_challenge("challenge-2sv", Some("twostepverification")).await;
        let err = get_auth_ticket("challenge-2sv").await.unwrap_err();
        assert!(err.starts_with("Roblox wants to verify this account"), "{err}");
        assert!(err.contains("2-step verification"), "{err}");
        assert!(err.contains("Browser"), "must say where to finish it: {err}");
        assert!(!err.contains("status 403"), "raw status leaked: {err}");
    }

    #[tokio::test]
    async fn a_captcha_challenge_names_the_captcha() {
        mount_challenge("challenge-captcha", Some("captcha")).await;
        let err = get_auth_ticket("challenge-captcha").await.unwrap_err();
        assert!(err.contains("CAPTCHA"), "{err}");
    }

    #[tokio::test]
    async fn an_unknown_challenge_type_still_gets_the_message() {
        mount_challenge("challenge-unknown", Some("somethingnew")).await;
        let err = get_auth_ticket("challenge-unknown").await.unwrap_err();
        assert!(err.starts_with("Roblox wants to verify this account"), "{err}");
        assert!(err.contains("a security check"), "{err}");
    }

    #[tokio::test]
    async fn a_challenge_id_without_a_type_is_still_a_challenge() {
        mount_challenge("challenge-no-type", None).await;
        let err = get_auth_ticket("challenge-no-type").await.unwrap_err();
        assert!(err.starts_with("Roblox wants to verify this account"), "{err}");
    }

    /// The message must not trip the classifiers that act on launch errors:
    /// a session error would trigger the sign-out refresh, and a moderated one
    /// would move the account into "moderadas".
    #[tokio::test]
    async fn the_message_is_neither_a_session_nor_a_moderation_error() {
        mount_challenge("challenge-classify", Some("reauthentication")).await;
        let err = get_auth_ticket("challenge-classify").await.unwrap_err();
        assert!(!crate::is_moderated_error(&err), "{err}");
        assert!(!crate::is_auth_session_error(&err), "{err}");
    }

    #[test]
    fn challenge_kinds_map_to_short_names() {
        assert_eq!(challenge_kind_label("twostepverification"), "2-step verification");
        assert_eq!(challenge_kind_label("TwoStepVerification"), "2-step verification");
        assert_eq!(challenge_kind_label("captcha"), "a CAPTCHA");
        assert_eq!(challenge_kind_label("reauthentication"), "your password again");
        assert_eq!(challenge_kind_label("proofofwork"), "a security check");
        assert_eq!(challenge_kind_label(""), "a security check");
    }
}

#[cfg(test)]
mod auth_extra_tests {
    use super::*;
    use crate::api::endpoints::test_support::{cookie_of, mock_path, mock_server, mount_csrf};
    use wiremock::matchers::{body_string_contains, header, method, path};
    use wiremock::{Mock, ResponseTemplate};

    #[test]
    fn quick_login_codes_keep_only_digits() {
        assert_eq!(normalize_quick_login_code("123 456"), "123456");
        assert_eq!(normalize_quick_login_code("12-34-56"), "123456");
        assert_eq!(normalize_quick_login_code("AB12CD34EF56"), "123456");
        assert_eq!(normalize_quick_login_code(""), "");
    }

    #[test]
    fn the_ticket_referer_is_the_site_and_not_a_fixed_game() {
        assert_eq!(referer_url(), format!("{}/", endpoints::host("www")));
        assert!(!referer_url().contains("/games/"));
    }

    #[test]
    fn the_cookie_header_carries_the_security_token() {
        assert_eq!(cookie_header("abc"), ".ROBLOSECURITY=abc");
    }

    /// Both quick-login calls reject a malformed code before touching the
    /// network — no mock is mounted, so a request would 404 and change the
    /// error message.
    #[tokio::test]
    async fn quick_login_rejects_codes_that_are_not_six_digits() {
        assert_eq!(
            quick_login_enter_code("unused-token", "12345")
                .await
                .unwrap_err(),
            "Code must be 6 digits"
        );
        assert_eq!(
            quick_login_validate_code("unused-token", "1234567")
                .await
                .unwrap_err(),
            "Code must be 6 digits"
        );
        assert_eq!(
            quick_login_enter_code("unused-token", "abcdef")
                .await
                .unwrap_err(),
            "Code must be 6 digits"
        );
    }

    #[tokio::test]
    async fn quick_login_enter_code_posts_the_normalised_code() {
        let server = mock_server().await;
        mount_csrf("ql-enter", "csrf-ql-enter").await;

        Mock::given(method("POST"))
            .and(path(mock_path(
                "apis",
                "/auth-token-service/v1/login/enterCode",
            )))
            .and(header("cookie", cookie_of("ql-enter")))
            .and(body_string_contains("123456"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({ "status": "Validated" })),
            )
            .mount(server)
            .await;

        let body = quick_login_enter_code("ql-enter", "12-34-56")
            .await
            .expect("enter code");
        assert_eq!(body["status"], serde_json::json!("Validated"));
    }

    #[tokio::test]
    async fn quick_login_enter_code_surfaces_the_error_body() {
        let server = mock_server().await;
        mount_csrf("ql-enter-fail", "csrf-ql-enter-fail").await;

        Mock::given(method("POST"))
            .and(path(mock_path(
                "apis",
                "/auth-token-service/v1/login/enterCode",
            )))
            .and(header("cookie", cookie_of("ql-enter-fail")))
            .respond_with(ResponseTemplate::new(400).set_body_string("code expired"))
            .mount(server)
            .await;

        let err = quick_login_enter_code("ql-enter-fail", "654321")
            .await
            .unwrap_err();
        assert_eq!(err, "Failed to enter code: code expired");
    }

    #[tokio::test]
    async fn quick_login_validate_code_maps_the_status() {
        let server = mock_server().await;
        mount_csrf("ql-validate", "csrf-ql-validate").await;

        Mock::given(method("POST"))
            .and(path(mock_path(
                "apis",
                "/auth-token-service/v1/login/validateCode",
            )))
            .and(header("cookie", cookie_of("ql-validate")))
            .respond_with(ResponseTemplate::new(200))
            .mount(server)
            .await;

        assert!(quick_login_validate_code("ql-validate", "111111")
            .await
            .is_ok());

        mount_csrf("ql-validate-bad", "csrf-ql-validate-bad").await;
        Mock::given(method("POST"))
            .and(path(mock_path(
                "apis",
                "/auth-token-service/v1/login/validateCode",
            )))
            .and(header("cookie", cookie_of("ql-validate-bad")))
            .respond_with(ResponseTemplate::new(403))
            .mount(server)
            .await;

        assert_eq!(
            quick_login_validate_code("ql-validate-bad", "222222")
                .await
                .unwrap_err(),
            "Failed to validate code"
        );
    }

    /// A pin that is not enabled means the account is unlocked.
    #[tokio::test]
    async fn check_pin_is_true_when_the_pin_is_disabled() {
        let server = mock_server().await;
        mount_csrf("pin-off", "csrf-pin-off").await;

        Mock::given(method("GET"))
            .and(path(mock_path("auth", "/v1/account/pin/")))
            .and(header("cookie", cookie_of("pin-off")))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "isEnabled": false,
                "unlockedUntil": serde_json::Value::Null
            })))
            .mount(server)
            .await;

        assert!(check_pin("pin-off").await.expect("pin"));
    }

    #[tokio::test]
    async fn check_pin_is_true_while_the_pin_is_temporarily_unlocked() {
        let server = mock_server().await;
        mount_csrf("pin-unlocked", "csrf-pin-unlocked").await;

        Mock::given(method("GET"))
            .and(path(mock_path("auth", "/v1/account/pin/")))
            .and(header("cookie", cookie_of("pin-unlocked")))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "isEnabled": true,
                "unlockedUntil": 1_700_000_000
            })))
            .mount(server)
            .await;

        assert!(check_pin("pin-unlocked").await.expect("pin"));
    }

    #[tokio::test]
    async fn check_pin_is_false_for_an_enabled_locked_pin() {
        let server = mock_server().await;
        mount_csrf("pin-locked", "csrf-pin-locked").await;

        Mock::given(method("GET"))
            .and(path(mock_path("auth", "/v1/account/pin/")))
            .and(header("cookie", cookie_of("pin-locked")))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "isEnabled": true,
                "unlockedUntil": serde_json::Value::Null
            })))
            .mount(server)
            .await;

        assert!(!check_pin("pin-locked").await.expect("pin"));
    }

    #[tokio::test]
    async fn check_pin_surfaces_the_status_on_failure() {
        let server = mock_server().await;
        mount_csrf("pin-error", "csrf-pin-error").await;

        Mock::given(method("GET"))
            .and(path(mock_path("auth", "/v1/account/pin/")))
            .and(header("cookie", cookie_of("pin-error")))
            .respond_with(ResponseTemplate::new(503))
            .mount(server)
            .await;

        assert_eq!(
            check_pin("pin-error").await.unwrap_err(),
            "Failed to check pin (status 503)"
        );
    }

    /// The length guard runs before the CSRF handshake.
    #[tokio::test]
    async fn unlock_pin_rejects_a_pin_that_is_not_four_digits() {
        assert_eq!(
            unlock_pin("unused-token", "123").await.unwrap_err(),
            "Pin must be 4 digits"
        );
    }

    #[tokio::test]
    async fn unlock_pin_reports_success_only_when_the_pin_is_unlocked() {
        let server = mock_server().await;
        mount_csrf("pin-unlock-ok", "csrf-pin-unlock-ok").await;

        Mock::given(method("POST"))
            .and(path(mock_path("auth", "/v1/account/pin/unlock")))
            .and(header("cookie", cookie_of("pin-unlock-ok")))
            .and(body_string_contains("pin=1234"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "isEnabled": true,
                "unlockedUntil": 1_700_000_000
            })))
            .mount(server)
            .await;

        assert!(unlock_pin("pin-unlock-ok", "1234").await.expect("unlock"));
    }

    #[tokio::test]
    async fn unlock_pin_is_false_on_a_rejected_pin() {
        let server = mock_server().await;
        mount_csrf("pin-unlock-bad", "csrf-pin-unlock-bad").await;

        Mock::given(method("POST"))
            .and(path(mock_path("auth", "/v1/account/pin/unlock")))
            .and(header("cookie", cookie_of("pin-unlock-bad")))
            .respond_with(ResponseTemplate::new(403).set_body_string("wrong pin"))
            .mount(server)
            .await;

        assert!(!unlock_pin("pin-unlock-bad", "0000").await.expect("unlock"));
    }

    /// The reauthenticate call hands back a brand new `.ROBLOSECURITY`; losing
    /// it would log the account out of the manager.
    #[tokio::test]
    async fn log_out_other_sessions_picks_up_the_refreshed_cookie() {
        let server = mock_server().await;
        mount_csrf("signout-ok", "csrf-signout-ok").await;

        Mock::given(method("POST"))
            .and(path(mock_path(
                "auth",
                "/v1/logoutfromallsessionsandreauthenticate",
            )))
            .and(header("cookie", cookie_of("signout-ok")))
            .respond_with(
                ResponseTemplate::new(302)
                    .insert_header("set-cookie", "RBXEventTrackerV2=abc; path=/")
                    .append_header(
                        "set-cookie",
                        ".ROBLOSECURITY=NEW-TOKEN; domain=.roblox.com; path=/",
                    ),
            )
            .mount(server)
            .await;

        let result = log_out_other_sessions("signout-ok").await.expect("refresh");
        assert!(result.success);
        assert_eq!(result.new_cookie.as_deref(), Some("NEW-TOKEN"));
    }

    #[tokio::test]
    async fn log_out_other_sessions_without_a_new_cookie_still_succeeds() {
        let server = mock_server().await;
        mount_csrf("signout-nocookie", "csrf-signout-nocookie").await;

        Mock::given(method("POST"))
            .and(path(mock_path(
                "auth",
                "/v1/logoutfromallsessionsandreauthenticate",
            )))
            .and(header("cookie", cookie_of("signout-nocookie")))
            .respond_with(ResponseTemplate::new(200))
            .mount(server)
            .await;

        let result = log_out_other_sessions("signout-nocookie")
            .await
            .expect("refresh");
        assert!(result.success);
        assert!(result.new_cookie.is_none());
    }

    #[tokio::test]
    async fn log_out_other_sessions_reports_a_failure_status() {
        let server = mock_server().await;
        mount_csrf("signout-fail", "csrf-signout-fail").await;

        Mock::given(method("POST"))
            .and(path(mock_path(
                "auth",
                "/v1/logoutfromallsessionsandreauthenticate",
            )))
            .and(header("cookie", cookie_of("signout-fail")))
            .respond_with(ResponseTemplate::new(400).set_body_string("nope"))
            .mount(server)
            .await;

        // `RefreshResult` is not `Debug`, so unwrap the error by hand.
        let err = match log_out_other_sessions("signout-fail").await {
            Ok(_) => panic!("a 400 must not be treated as a successful refresh"),
            Err(e) => e,
        };
        assert_eq!(err, "Failed to sign out other sessions (status 400): nope");
    }

    #[tokio::test]
    async fn change_password_returns_the_rotated_cookie() {
        let server = mock_server().await;
        mount_csrf("pw-ok", "csrf-pw-ok").await;

        Mock::given(method("POST"))
            .and(path(mock_path("auth", "/v2/user/passwords/change")))
            .and(header("cookie", cookie_of("pw-ok")))
            // Both values are form-encoded, so a `&` in a password cannot split
            // the body into extra fields.
            .and(body_string_contains("currentPassword=old%26pass"))
            .and(body_string_contains("newPassword=new%20pass"))
            .respond_with(ResponseTemplate::new(200).insert_header(
                "set-cookie",
                ".ROBLOSECURITY=ROTATED; domain=.roblox.com; path=/",
            ))
            .mount(server)
            .await;

        let cookie = change_password("pw-ok", "old&pass", "new pass")
            .await
            .expect("change password");
        assert_eq!(cookie.as_deref(), Some("ROTATED"));
    }

    #[tokio::test]
    async fn change_password_fails_on_a_rejected_request() {
        let server = mock_server().await;
        mount_csrf("pw-fail", "csrf-pw-fail").await;

        Mock::given(method("POST"))
            .and(path(mock_path("auth", "/v2/user/passwords/change")))
            .and(header("cookie", cookie_of("pw-fail")))
            .respond_with(ResponseTemplate::new(400))
            .mount(server)
            .await;

        assert_eq!(
            change_password("pw-fail", "old", "new").await.unwrap_err(),
            "credential-error:unknown:400:"
        );
    }

    /// O motivo do Roblox chega até a tela (antes virava "Failed to change
    /// password"): verificação pedida pelo cabeçalho e a mensagem do corpo.
    #[tokio::test]
    async fn change_password_reports_why_roblox_refused() {
        let server = mock_server().await;
        mount_csrf("pw-why", "csrf-pw-why").await;
        Mock::given(method("POST"))
            .and(path(mock_path("auth", "/v2/user/passwords/change")))
            .and(header("cookie", cookie_of("pw-why")))
            .respond_with(
                ResponseTemplate::new(400)
                    .set_body_json(serde_json::json!({ "errors": [{ "code": 7, "message": "Incorrect password" }] })),
            )
            .mount(server)
            .await;
        assert_eq!(
            change_password("pw-why", "old", "new").await.unwrap_err(),
            "credential-error:wrong-current-password:400:Incorrect password"
        );
    }

    #[tokio::test]
    async fn change_email_maps_the_status() {
        let server = mock_server().await;
        mount_csrf("email-ok", "csrf-email-ok").await;

        Mock::given(method("POST"))
            .and(path(mock_path("accountsettings", "/v1/email")))
            .and(header("cookie", cookie_of("email-ok")))
            .and(body_string_contains("emailAddress=new%40example.com"))
            .respond_with(ResponseTemplate::new(200))
            .mount(server)
            .await;

        assert!(change_email("email-ok", "pw", "new@example.com")
            .await
            .is_ok());

        mount_csrf("email-fail", "csrf-email-fail").await;
        Mock::given(method("POST"))
            .and(path(mock_path("accountsettings", "/v1/email")))
            .and(header("cookie", cookie_of("email-fail")))
            .respond_with(ResponseTemplate::new(400))
            .mount(server)
            .await;

        assert_eq!(
            change_email("email-fail", "pw", "x@example.com")
                .await
                .unwrap_err(),
            "credential-error:unknown:400:"
        );
    }

    #[tokio::test]
    async fn set_display_name_succeeds_on_200() {
        let server = mock_server().await;
        mount_csrf("dn-ok", "csrf-dn-ok").await;

        Mock::given(method("PATCH"))
            .and(path(mock_path("users", "/v1/users/321/display-names")))
            .and(header("cookie", cookie_of("dn-ok")))
            .and(body_string_contains("Nova"))
            .respond_with(ResponseTemplate::new(200))
            .mount(server)
            .await;

        assert!(set_display_name("dn-ok", 321, "Nova").await.is_ok());
    }

    /// Roblox explains *why* a display name was rejected inside `errors[0]`;
    /// that message is what the UI shows.
    #[tokio::test]
    async fn set_display_name_unwraps_the_roblox_error_message() {
        let server = mock_server().await;
        mount_csrf("dn-err", "csrf-dn-err").await;

        Mock::given(method("PATCH"))
            .and(path(mock_path("users", "/v1/users/322/display-names")))
            .and(header("cookie", cookie_of("dn-err")))
            .respond_with(ResponseTemplate::new(400).set_body_json(serde_json::json!({
                "errors": [{ "code": 6, "message": "Display name is not appropriate" }]
            })))
            .mount(server)
            .await;

        assert_eq!(
            set_display_name("dn-err", 322, "bad").await.unwrap_err(),
            "Display name is not appropriate"
        );
    }

    #[tokio::test]
    async fn set_display_name_falls_back_to_the_raw_body() {
        let server = mock_server().await;
        mount_csrf("dn-raw", "csrf-dn-raw").await;

        Mock::given(method("PATCH"))
            .and(path(mock_path("users", "/v1/users/323/display-names")))
            .and(header("cookie", cookie_of("dn-raw")))
            .respond_with(ResponseTemplate::new(503).set_body_string("upstream down"))
            .mount(server)
            .await;

        assert_eq!(
            set_display_name("dn-raw", 323, "x").await.unwrap_err(),
            "Failed to set display name: upstream down"
        );
    }

    /// O "About" gravado é o que o Roblox devolveu (já filtrado), não o digitado.
    #[tokio::test]
    async fn set_description_returns_the_text_roblox_saved() {
        let server = mock_server().await;
        mount_csrf("desc-ok", "csrf-desc-ok").await;

        Mock::given(method("POST"))
            .and(path(mock_path("users", "/v1/description")))
            .and(header("cookie", cookie_of("desc-ok")))
            .and(header("x-csrf-token", "csrf-desc-ok"))
            .and(body_string_contains("hello there"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(serde_json::json!({ "description": "hello ####" })),
            )
            .mount(server)
            .await;

        assert_eq!(set_description("desc-ok", "hello there").await.unwrap(), "hello ####");
    }

    #[tokio::test]
    async fn set_description_unwraps_the_roblox_error_message() {
        let server = mock_server().await;
        mount_csrf("desc-err", "csrf-desc-err").await;

        Mock::given(method("POST"))
            .and(path(mock_path("users", "/v1/description")))
            .and(header("cookie", cookie_of("desc-err")))
            .respond_with(ResponseTemplate::new(403).set_body_json(serde_json::json!({
                "errors": [{ "code": 2, "message": "PIN is locked." }]
            })))
            .mount(server)
            .await;

        assert_eq!(set_description("desc-err", "x").await.unwrap_err(), "PIN is locked.");
    }

    /// Texto acima do teto do Roblox nem sai do app.
    #[tokio::test]
    async fn set_description_refuses_text_over_the_limit_without_calling_roblox() {
        let _ = mock_server().await;
        let long = "a".repeat(PROFILE_DESCRIPTION_MAX + 1);
        let err = set_description("desc-long-never-mounted", &long).await.unwrap_err();
        assert!(err.contains("1000"), "{err}");
    }

    /// `/my/account/json` omits the e-mail fields for some accounts; the
    /// defaults must keep the account usable instead of failing to parse.
    #[tokio::test]
    async fn validate_cookie_defaults_the_optional_fields() {
        let server = mock_server().await;
        Mock::given(method("GET"))
            .and(path(mock_path("www", "/my/account/json")))
            .and(header("cookie", cookie_of("minimal-cookie")))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "UserId": 9,
                "Name": "nine",
                "DisplayName": "Nine"
            })))
            .mount(server)
            .await;

        let info = validate_cookie("minimal-cookie")
            .await
            .expect("account info");
        assert_eq!(info.user_id, 9);
        assert!(info.user_email.is_none());
        assert!(!info.is_email_verified);
        assert_eq!(info.age_bracket, 0);
        assert!(!info.user_above_13);
    }

    /// The same payload is also accepted under the struct's own field names,
    /// which is what the PascalCase aliases exist for.
    #[tokio::test]
    async fn validate_cookie_accepts_the_snake_case_field_names() {
        let server = mock_server().await;
        Mock::given(method("GET"))
            .and(path(mock_path("www", "/my/account/json")))
            .and(header("cookie", cookie_of("snake-cookie")))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "user_id": 10,
                "name": "ten",
                "display_name": "Ten"
            })))
            .mount(server)
            .await;

        let info = validate_cookie("snake-cookie").await.expect("account info");
        assert_eq!(info.user_id, 10);
        assert_eq!(info.display_name, "Ten");
    }
}

#[cfg(test)]
mod credential_failure_tests {
    use super::*;

    fn body(msg: &str) -> String {
        serde_json::json!({ "errors": [{ "code": 0, "message": msg }] }).to_string()
    }

    #[test]
    fn a_verification_request_says_which_check_roblox_wants() {
        assert!(classify_credential_failure(403, Some("captcha"), true, "")
            .starts_with("credential-error:verification-captcha:403:"));
        assert!(classify_credential_failure(403, Some("twostepverification"), true, "").contains(":verification-2sv:"));
        assert!(classify_credential_failure(403, Some("reauthentication"), true, "").contains(":verification-password:"));
        assert!(classify_credential_failure(403, None, true, "").contains(":verification-other:"));
    }

    #[test]
    fn too_many_changes_in_a_row_is_a_rate_limit() {
        assert!(classify_credential_failure(429, None, false, "").contains(":rate-limited:429:"));
        assert!(classify_credential_failure(403, None, false, &body("Too many attempts. Please wait a bit."))
            .contains(":rate-limited:"));
    }

    #[test]
    fn a_wrong_current_password_and_a_refused_new_one_are_told_apart() {
        assert!(classify_credential_failure(403, None, false, &body("Incorrect password")).contains(":wrong-current-password:"));
        assert!(classify_credential_failure(400, None, false, &body("Password is too simple")).contains(":invalid-new-password:"));
        assert!(classify_credential_failure(400, None, false, &body("Password cannot contain the username"))
            .contains(":invalid-new-password:"));
    }

    #[test]
    fn the_roblox_message_goes_along() {
        let e = classify_credential_failure(400, None, false, &body("Password is too simple"));
        assert_eq!(e, "credential-error:invalid-new-password:400:Password is too simple");
    }

    /// Nunca renova a sessão: o detalhe não pode ter as palavras de
    /// `is_auth_session_error` (renovar desloga a conta de todo lugar).
    #[test]
    fn an_expired_session_never_carries_the_words_that_would_refresh_the_session() {
        let e = classify_credential_failure(401, None, false, &body("Authorization has been denied for this request."));
        assert_eq!(e, "credential-error:session-expired:401:");
        let lower = e.to_ascii_lowercase();
        assert!(!lower.contains("unauthorized") && !lower.contains("authorization has been denied") && !lower.contains("status 401"));
    }

    #[test]
    fn something_unknown_keeps_the_status_and_the_roblox_text() {
        assert_eq!(classify_credential_failure(500, None, false, "not json"), "credential-error:unknown:500:");
        assert_eq!(
            classify_credential_failure(400, None, false, &body("Something new: odd")),
            "credential-error:unknown:400:Something new - odd"
        );
    }
}

// Contrato do lote B01 (docs/gpl-rewrite/specs/B01-accounts-crypto-login-backup.md).
#[cfg(test)]
#[path = "__contract__/b01_auth_contract_tests.rs"]
mod b01_auth_contract_tests;

#[cfg(test)]
mod auth_agent_tests {
    use super::*;

    /// O cliente de autenticação nasce com `MultiAlt/<versão>`, como os outros
    /// (06/12/2026). Os pedidos que levam o cookie da conta saem com o agente de
    /// navegador por cima (`apply_roblox_web_identity`, 20/12/2026).
    #[tokio::test]
    async fn the_auth_client_says_it_is_multialt() {
        let seen = crate::api::http_client::http_user_agent_tests::agent_seen(&build_client(), "/ua-probe/auth").await;
        assert_eq!(seen.as_deref(), Some(crate::api::http_client::APP_USER_AGENT));
    }
}

/// Prova manual contra o Roblox REAL (14/12/2026), sem abrir o Roblox: `GET client-assertion`, o ticket com e sem ele,
/// o fallback e o tempo. Usa **uma conta de teste do grupo Default** de uma CÓPIA do cofre
/// (`MULTIALT_REAL_ACCOUNTS_DIR` com `AccountData.json` + `AccountData.key`; `MULTIALT_REAL_ACCOUNT` = o nome).
/// Nada de cookie, assertion ou ticket é impresso: só estados, tamanhos e tempos. O ticket pedido nunca é usado.
#[cfg(test)]
mod real_roblox_proof {
    use super::*;
    use std::time::Instant;

    fn status_of(error: &str) -> String {
        error.split("(status ").nth(1).and_then(|s| s.split(')').next()).unwrap_or("?").to_string()
    }

    fn outcome_label(outcome: &Result<TicketOutcome, String>) -> String {
        match outcome {
            Ok(TicketOutcome::Ticket(t)) => format!("ticket issued (len {})", t.len()),
            Ok(TicketOutcome::Final(e)) => format!("final refusal (status {})", status_of(e)),
            Ok(TicketOutcome::Refused(e)) => format!("refused (status {})", status_of(e)),
            Err(e) => format!("transport error ({})", e.chars().take(60).collect::<String>()),
        }
    }

    #[tokio::test]
    #[ignore = "talks to the real Roblox with a test account; needs MULTIALT_REAL_ACCOUNTS_DIR and MULTIALT_REAL_ACCOUNT"]
    async fn real_client_assertion_proof() {
        let (Some(dir), Ok(name)) = (std::env::var_os("MULTIALT_REAL_ACCOUNTS_DIR"), std::env::var("MULTIALT_REAL_ACCOUNT")) else { return };
        let store = crate::data::accounts::AccountStore::new(std::path::PathBuf::from(dir).join("AccountData.json"));
        store.load().expect("the copy of the vault opens");
        let account = store.get_all().unwrap().into_iter().find(|a| a.username.eq_ignore_ascii_case(&name)).expect("that test account exists");
        let group = account.group.to_lowercase();
        assert!(group == "default" || group == "padrão" || group == "padrao", "only test accounts of the Default group are allowed here");
        let cookie = account.security_token.clone();

        // 1. O GET responde.
        let t = Instant::now();
        let assertion = fetch_client_assertion(&cookie).await;
        eprintln!("PROOF 1 GET client-assertion: {} in {:?}", assertion.as_ref().map_or("no assertion".to_string(), |a| format!("got one (len {})", a.len())), t.elapsed());
        // Uma segunda busca: o valor muda a cada chamada?
        let second = fetch_client_assertion(&cookie).await;
        eprintln!("PROOF 1b second GET: same value as the first = {:?}", assertion.as_ref().zip(second.as_ref()).map(|(a, b)| a == b));

        // 2. O ticket com assertion.
        let csrf = get_csrf_token(&cookie).await.expect("csrf");
        let t = Instant::now();
        let with = request_ticket(&CsrfCache::new(false), &cookie, &csrf, assertion.as_deref()).await;
        eprintln!("PROOF 2 ticket WITH assertion: {} in {:?}", outcome_label(&with), t.elapsed());

        // 2b. O mesmo assertion de novo (uso único?).
        let t = Instant::now();
        let again = request_ticket(&CsrfCache::new(false), &cookie, &csrf, assertion.as_deref()).await;
        eprintln!("PROOF 2b same assertion reused: {} in {:?}", outcome_label(&again), t.elapsed());

        // 3. O método antigo (corpo vazio) e um assertion inválido (o que o fallback enfrenta).
        let t = Instant::now();
        let old = request_ticket(&CsrfCache::new(false), &cookie, &csrf, None).await;
        eprintln!("PROOF 3 ticket the OLD way (no assertion): {} in {:?}", outcome_label(&old), t.elapsed());
        let t = Instant::now();
        let junk = request_ticket(&CsrfCache::new(false), &cookie, &csrf, Some("not-a-real-assertion")).await;
        eprintln!("PROOF 3b ticket with a JUNK assertion: {} in {:?}", outcome_label(&junk), t.elapsed());

        // 4. O fluxo inteiro do app, e com o assertion estourando o teto (fallback + tempo).
        let t = Instant::now();
        let full = get_auth_ticket(&cookie).await;
        eprintln!("PROOF 4 get_auth_ticket (normal): {} in {:?}", full.as_ref().map_or_else(|e| format!("error: {}", e.chars().take(80).collect::<String>()), |t| format!("ticket (len {})", t.len())), t.elapsed());
        let t = Instant::now();
        let slow = get_auth_ticket_within(&cookie, Duration::from_millis(1), ASSERTION_TICKET_LIMIT).await;
        eprintln!("PROOF 4b assertion fetch timed out at 1 ms -> old way: {} in {:?}", slow.as_ref().map_or_else(|e| format!("error: {}", e.chars().take(80).collect::<String>()), |t| format!("ticket (len {})", t.len())), t.elapsed());
        let t = Instant::now();
        let slow_ticket = get_auth_ticket_within(&cookie, ASSERTION_FETCH_LIMIT, Duration::from_millis(1)).await;
        eprintln!("PROOF 4c ticket-with-assertion timed out at 1 ms -> old way: {} in {:?}", slow_ticket.as_ref().map_or_else(|e| format!("error: {}", e.chars().take(80).collect::<String>()), |t| format!("ticket (len {})", t.len())), t.elapsed());
    }
}

/// Navegador de verdade guarda o `x-csrf-token` e só pede outro quando o Roblox
/// recusa; o app pedia um "nu" (403 de propósito) em todo launch.
#[cfg(test)]
mod csrf_cache_tests {
    use super::*;
    use crate::api::endpoints::test_support::{cookie_of, mock_path, mock_server, mount_csrf};
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, ResponseTemplate};

    async fn naked_posts(account: &str) -> usize {
        mock_server()
            .await
            .received_requests()
            .await
            .unwrap_or_default()
            .iter()
            .filter(|r| {
                r.url.path() == mock_path("auth", "/v1/authentication-ticket/")
                    && r.headers.get("cookie").and_then(|v| v.to_str().ok()) == Some(cookie_of(account).as_str())
                    && !r.headers.contains_key("x-csrf-token")
            })
            .count()
    }

    async fn mount_ticket(account: &str, csrf: &str, ticket: &str) {
        Mock::given(method("POST"))
            .and(path(mock_path("auth", "/v1/authentication-ticket/")))
            .and(header("cookie", cookie_of(account)))
            .and(header("x-csrf-token", csrf))
            .respond_with(ResponseTemplate::new(200).insert_header("rbx-authentication-ticket", ticket))
            .mount(mock_server().await)
            .await;
    }

    const FETCH: Duration = Duration::from_secs(2);
    const TICKET: Duration = Duration::from_secs(4);

    #[tokio::test]
    async fn the_second_ticket_of_an_account_reuses_the_saved_csrf_token() {
        mount_csrf("csrf-reuse", "csrf-r1").await;
        mount_ticket("csrf-reuse", "csrf-r1", "ticket-r").await;
        let cache = CsrfCache::new(true);
        for _ in 0..3 {
            assert_eq!(get_auth_ticket_with_cache(&cache, "csrf-reuse", FETCH, TICKET).await.unwrap(), "ticket-r");
        }
        assert_eq!(naked_posts("csrf-reuse").await, 1, "only the first launch asks for the token");
    }

    #[tokio::test]
    async fn a_refused_token_is_replaced_and_the_new_one_is_kept() {
        mount_ticket("csrf-rotate", "csrf-new", "ticket-new").await;
        Mock::given(method("POST"))
            .and(path(mock_path("auth", "/v1/authentication-ticket/")))
            .and(header("cookie", cookie_of("csrf-rotate")))
            .and(header("x-csrf-token", "csrf-old"))
            .respond_with(ResponseTemplate::new(403).insert_header("x-csrf-token", "csrf-new"))
            .mount(mock_server().await)
            .await;
        let cache = CsrfCache::new(true);
        cache.put("csrf-rotate", "csrf-old");
        assert_eq!(get_auth_ticket_with_cache(&cache, "csrf-rotate", FETCH, TICKET).await.unwrap(), "ticket-new");
        assert_eq!(cache.get("csrf-rotate").as_deref(), Some("csrf-new"));
        assert_eq!(naked_posts("csrf-rotate").await, 0, "no naked request was needed");
    }

    /// Achado 5 (21/12/2026): num 403 seco que **não** traz token novo, todas as tentativas
    /// do launch sairiam com o mesmo token guardado. O token da conta é esquecido, e a nova
    /// tentativa pede um novo (o pedido "nu").
    #[tokio::test]
    async fn a_plain_403_without_a_new_token_makes_the_account_forget_its_saved_one() {
        Mock::given(method("POST"))
            .and(path(mock_path("auth", "/v1/authentication-ticket/")))
            .and(header("cookie", cookie_of("csrf-forget")))
            .and(header("x-csrf-token", "csrf-stale"))
            .respond_with(ResponseTemplate::new(403))
            .mount(mock_server().await)
            .await;
        let cache = CsrfCache::new(true);
        cache.put("csrf-forget", "csrf-stale");
        let error = get_auth_ticket_with_cache(&cache, "csrf-forget", FETCH, TICKET).await.unwrap_err();
        assert!(is_plain_ticket_refusal(&error), "{error}");
        assert_eq!(cache.get("csrf-forget"), None, "the refused token must not be reused");
        // a nova tentativa pede o token "nu" e segue com o que o Roblox der
        mount_csrf("csrf-forget", "csrf-fresh").await;
        mount_ticket("csrf-forget", "csrf-fresh", "ticket-after").await;
        assert_eq!(get_auth_ticket_with_cache(&cache, "csrf-forget", FETCH, TICKET).await.unwrap(), "ticket-after");
        assert_eq!(naked_posts("csrf-forget").await, 1);
    }

    #[test]
    fn each_account_has_its_own_token_and_a_disabled_cache_keeps_nothing() {
        let cache = CsrfCache::new(true);
        cache.put("a", "1");
        cache.put("b", "2");
        assert_eq!((cache.get("a").as_deref(), cache.get("b").as_deref(), cache.get("c")), (Some("1"), Some("2"), None));
        let off = CsrfCache::new(false);
        off.put("a", "1");
        assert_eq!(off.get("a"), None);
    }
}

#[cfg(test)]
mod ticket_clock_tests {
    use super::*;
    use std::time::Instant;

    const GAP: Duration = Duration::from_secs(8);

    #[test]
    fn the_first_ticket_request_never_waits() {
        let clock = TicketClock::default();
        assert_eq!(clock.reserve(Instant::now(), GAP), Duration::ZERO);
    }

    #[test]
    fn a_second_request_waits_out_the_gap_and_a_late_one_does_not() {
        let clock = TicketClock::default();
        let t0 = Instant::now();
        assert_eq!(clock.reserve(t0, GAP), Duration::ZERO);
        assert_eq!(clock.reserve(t0 + Duration::from_secs(3), GAP), Duration::from_secs(5));
        // The slot before was t0 + 8 s: this one is already past t0 + 16 s.
        assert_eq!(clock.reserve(t0 + Duration::from_secs(30), GAP), Duration::ZERO);
    }

    #[test]
    fn requests_that_arrive_together_queue_one_gap_apart_in_order() {
        let clock = TicketClock::default();
        let t0 = Instant::now();
        let waits: Vec<_> = (0..4).map(|_| clock.reserve(t0, GAP)).collect();
        assert_eq!(waits, vec![Duration::ZERO, GAP, GAP * 2, GAP * 3]);
    }

    #[test]
    fn a_zero_gap_never_waits() {
        let clock = TicketClock::default();
        let t0 = Instant::now();
        for _ in 0..3 {
            assert_eq!(clock.reserve(t0, Duration::ZERO), Duration::ZERO);
        }
    }

    /// Fila, Auto Rejoin, reconexão, clique manual e a API local pedem o ticket
    /// por `get_auth_ticket`: o relógio mora nele, uma vez, e só espera (nunca recusa).
    #[test]
    fn every_ticket_request_goes_through_the_global_clock_and_only_waits() {
        let source = include_str!("auth.rs");
        let production = source.split("\n#[cfg(test)]\nmod ").next().unwrap();
        let start = production.find("pub async fn get_auth_ticket(").expect("get_auth_ticket");
        let body = &production[start..start + production[start..].find("\n}\n").unwrap()];
        assert!(body.contains("TICKET_CLOCK.reserve("), "{body}");
        assert!(body.contains("tokio::time::sleep("), "{body}");
        assert!(!body.contains("return Err"), "the clock never refuses a launch: {body}");
        assert_eq!(TICKET_MIN_GAP, GAP, "at least 8 s between ticket requests");
    }
}
