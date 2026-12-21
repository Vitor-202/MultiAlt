// Moderação da conta (banida / advertida / encerrada): consulta sob demanda,
// "conferir contas" e checagem logo antes do launch. Ver
// `docs/features/accounts.md` ("Moderação antes do launch").
//
// Regras:
// - **Leitura sem refresh** (`read_without_refresh`): consultar nunca desloga.
// - Resultado guardado por conta, só em memória: 6 h (`MODERATION_TTL`) para o que não
//   bloqueia o launch e 10 min (`BLOCKING_MODERATION_TTL`) para o que bloqueia.
// - 429 / rede = "tente depois": nunca marca a conta como banida.
// - Qualquer moderação lida (banida, encerrada, advertida, travada) → a conta
//   vai para o grupo `moderadas` (`moves_to_moderated_group`). Só a banida (ban
//   ainda valendo) ou encerrada tem o launch pulado e é chamada de "banida".

use api::roblox::AccountStanding;
use api::roblox::{ModerationFailure, ModerationState, ModerationStatus};

/// Quanto tempo uma moderação lida vale (3.3.1: 6 h por conta, eram 10 min: o
/// launch não a relê a cada Jogar). Uma falha do ticket a esquece na hora
/// (`mark_account_session_dead`), e o "conferir contas" lê de novo quando a
/// pessoa pede.
const MODERATION_TTL: std::time::Duration = std::time::Duration::from_secs(6 * 3600);

/// Quanto vale uma leitura que **bloqueia** o launch (conta encerrada, ban sem data ou com ban
/// valendo): 10 min, não 6 h. Regra nº 1 (reauditoria de 22/12/2026): uma conta liberada nesse
/// intervalo não pode ficar horas sem jogar por causa de um cache.
const BLOCKING_MODERATION_TTL: std::time::Duration = std::time::Duration::from_secs(10 * 60);

/// Quanto tempo vale a posição da conta (`AccountStanding`).
const STANDING_TTL: std::time::Duration = std::time::Duration::from_secs(10 * 60);

/// Teto da consulta feita **antes do launch**: ela está no caminho de abrir o
/// jogo, e um endpoint lento não pode segurar a fila (sem resposta = não pula).
const MODERATION_PRELAUNCH_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(8);

static MODERATION_CACHE: LazyLock<Mutex<HashMap<i64, (std::time::Instant, ModerationStatus)>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn cached_moderation(user_id: i64, now: std::time::Instant) -> Option<ModerationStatus> {
    let cache = MODERATION_CACHE.lock().ok()?;
    let (at, status) = cache.get(&user_id)?;
    let ttl = if ban_is_active(status, chrono::Utc::now()) { BLOCKING_MODERATION_TTL } else { MODERATION_TTL };
    (now.saturating_duration_since(*at) < ttl).then(|| status.clone())
}

fn remember_moderation(user_id: i64, status: &ModerationStatus, now: std::time::Instant) {
    if let Ok(mut cache) = MODERATION_CACHE.lock() {
        cache.insert(user_id, (now, status.clone()));
    }
}

fn forget_moderation(user_id: i64) {
    if let Ok(mut cache) = MODERATION_CACHE.lock() {
        cache.remove(&user_id);
    }
}

/// O ban ainda vale? Sem data de fim, vale.
fn ban_is_active(status: &ModerationStatus, now: chrono::DateTime<chrono::Utc>) -> bool {
    match status.state {
        ModerationState::Terminated => true,
        ModerationState::Banned => status
            .until
            .as_deref()
            .and_then(|d| chrono::DateTime::parse_from_rfc3339(d).ok())
            .map(|end| end.with_timezone(&chrono::Utc) > now)
            .unwrap_or(true),
        // Trava "confirm you're human": a tela mostra, o launch segue (regra nº 1).
        ModerationState::Warned | ModerationState::Locked | ModerationState::Clean => false,
    }
}

/// A conta vai para o grupo `moderadas`? Toda moderação lida do Roblox (ban,
/// encerrada, ban vencido ainda não reativado, advertência, trava "confirme que
/// é humano") — é a conta que responde 403 "User is moderated". Só a limpa fica.
/// O grupo não bloqueia launch (regra nº 1); "banida" só se diz com ban valendo
/// (`mark_account_moderated`). Até 04/12/2026 o launch movia pelo texto do erro;
/// de 04/12 a 07/12 só o ban valendo ia, e a travada parou de ir (regressão).
fn moves_to_moderated_group(status: &ModerationStatus, _now: chrono::DateTime<chrono::Utc>) -> bool {
    status.state != ModerationState::Clean
}

/// A nota do moderador (texto do Roblox), no tamanho que cabe numa linha.
fn moderator_note_of(status: &ModerationStatus) -> Option<String> {
    status
        .note
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map(|note| note.chars().take(200).collect())
}

/// A frase do launch pulado, ou `None` quando a conta pode abrir. Advertência
/// não bloqueia; ban que já acabou também não (o Roblox pode pedir para
/// reativar a conta no site, e aí o próprio launch diz). Esta é a frase do
/// Console, traduzível; `moderation_block_message` é a mesma em inglês montada.
fn moderation_block_log(
    status: &ModerationStatus,
    now: chrono::DateTime<chrono::Utc>,
) -> Option<LogMsg> {
    if !ban_is_active(status, now) {
        return None;
    }
    let note = moderator_note_of(status);
    let terminated = matches!(status.state, ModerationState::Terminated);
    let until = status
        .until
        .as_deref()
        .and_then(|d| chrono::DateTime::parse_from_rfc3339(d).ok())
        .map(|end| end.with_timezone(&chrono::Local).format("%d/%m/%Y %H:%M").to_string());
    Some(match (terminated, until, note) {
        (true, _, None) => log_msg!("Skipped: Roblox terminated this account."),
        (true, _, Some(note)) => log_msg!(
            "Skipped: Roblox terminated this account. Moderator note: \"{{note}}\"",
            note = note
        ),
        (false, Some(date), None) => log_msg!("Skipped: this account is banned until {{date}}.", date = date),
        (false, Some(date), Some(note)) => log_msg!(
            "Skipped: this account is banned until {{date}}. Moderator note: \"{{note}}\"",
            date = date,
            note = note
        ),
        (false, None, None) => log_msg!("Skipped: this account is banned."),
        (false, None, Some(note)) => log_msg!(
            "Skipped: this account is banned. Moderator note: \"{{note}}\"",
            note = note
        ),
    })
}

// Só a reconexão automática (PRO) pergunta por aqui; os testes, nas duas edições.
#[allow(dead_code)]
fn moderation_block_message(
    status: &ModerationStatus,
    now: chrono::DateTime<chrono::Utc>,
) -> Option<String> {
    moderation_block_log(status, now).map(|msg| msg.render())
}

/// Lê a moderação sem refresh, guarda no cache e avisa a tela (`account-moderation`).
async fn fetch_moderation(
    state: &AccountStore,
    app: Option<&tauri::AppHandle>,
    user_id: i64,
    client: reqwest::Client,
) -> Result<ModerationStatus, ModerationFailure> {
    let result = read_without_refresh(state, user_id, |cookie| async move {
        Ok(api::roblox::get_moderation_status(&cookie, &client).await)
    })
    .await
    .map_err(ModerationFailure::Other)?;
    if let Ok(status) = &result {
        remember_moderation(user_id, status, std::time::Instant::now());
        // O último resultado fica na conta, para a lista depois de reabrir o app (só mostra).
        if let Ok(value) = serde_json::to_value(status) {
            let _ = state.save_check_moderation(user_id, value);
        }
        if let Some(app) = app {
            let _ = app.emit(
                "account-moderation",
                serde_json::json!({ "userId": user_id, "status": status }),
            );
            if moves_to_moderated_group(status, chrono::Utc::now()) {
                mark_account_moderated(state, app, user_id, status);
            }
        }
    }
    result
}

/// Texto do erro para a tela. 429 e rede dizem "tente depois"; nunca "banida".
fn moderation_failure_message(failure: &ModerationFailure) -> String {
    match failure {
        ModerationFailure::RateLimited => {
            "Roblox is limiting requests right now. Try again in a minute.".to_string()
        }
        ModerationFailure::Unauthorized => {
            "This account's session is no longer valid. Sign in again to check it.".to_string()
        }
        ModerationFailure::Other(e) => format!("Couldn't check right now: {e}"),
    }
}

/// Consulta sob demanda (painel da conta). `force` ignora o cache.
#[tauri::command]
async fn check_account_moderation(
    app: tauri::AppHandle<tauri::Wry>,
    state: tauri::State<'_, crate::data::accounts::AccountStore>,
    user_id: i64,
    force: Option<bool>,
) -> Result<ModerationStatus, String> {
    if !force.unwrap_or(false) {
        if let Some(status) = cached_moderation(user_id, std::time::Instant::now()) {
            return Ok(status);
        }
    } else {
        forget_moderation(user_id);
    }
    fetch_moderation(state.inner(), Some(&app), user_id, api::http_client::client())
        .await
        .map_err(|f| moderation_failure_message(&f))
}

static STANDING_CACHE: LazyLock<Mutex<HashMap<i64, (std::time::Instant, AccountStanding)>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn cached_standing(user_id: i64, now: std::time::Instant) -> Option<AccountStanding> {
    let cache = STANDING_CACHE.lock().ok()?;
    let (at, standing) = cache.get(&user_id)?;
    (now.saturating_duration_since(*at) < STANDING_TTL).then(|| standing.clone())
}

fn remember_standing(user_id: i64, standing: &AccountStanding, now: std::time::Instant) {
    if let Ok(mut cache) = STANDING_CACHE.lock() {
        cache.insert(user_id, (now, standing.clone()));
    }
}

/// Lê a situação da conta ("Account status") sem refresh, guarda e avisa a tela
/// (`account-standing`). Fica fora do caminho do launch: só informa.
async fn fetch_standing(
    state: &AccountStore,
    app: Option<&tauri::AppHandle>,
    user_id: i64,
    client: reqwest::Client,
) -> Result<AccountStanding, ModerationFailure> {
    let result = read_without_refresh(state, user_id, |cookie| async move {
        Ok(api::roblox::get_account_standing(&cookie, &client).await)
    })
    .await
    .map_err(ModerationFailure::Other)?;
    if let Ok(standing) = &result {
        remember_standing(user_id, standing, std::time::Instant::now());
        if let Ok(value) = serde_json::to_value(standing) {
            let _ = state.save_check_standing(user_id, value);
        }
        if let Some(app) = app {
            let _ = app.emit(
                "account-standing",
                serde_json::json!({ "userId": user_id, "standing": standing }),
            );
        }
    }
    result
}

/// Situação da conta para o painel. `force` ignora o cache.
#[tauri::command]
async fn check_account_standing(
    app: tauri::AppHandle<tauri::Wry>,
    state: tauri::State<'_, crate::data::accounts::AccountStore>,
    user_id: i64,
    force: Option<bool>,
) -> Result<AccountStanding, String> {
    if !force.unwrap_or(false) {
        if let Some(standing) = cached_standing(user_id, std::time::Instant::now()) {
            return Ok(standing);
        }
    }
    fetch_standing(state.inner(), Some(&app), user_id, api::http_client::client())
        .await
        .map_err(|f| moderation_failure_message(&f))
}

/// Logo antes do launch: `Some(frase)` quando a conta deve ser pulada. Qualquer
/// falha da consulta (429, rede, cookie) devolve `None` — na dúvida, abre, e o
/// launch segue o caminho de sempre. Desligável em
/// `General.CheckModerationBeforeLaunch`.
async fn moderation_launch_block(
    state: &AccountStore,
    app: &tauri::AppHandle,
    settings: &SettingsStore,
    user_id: i64,
) -> Option<LogMsg> {
    if !settings.get_bool("General", "CheckModerationBeforeLaunch") {
        return None;
    }
    let status = match cached_moderation(user_id, std::time::Instant::now()) {
        Some(status) => status,
        None => {
            let client = api::http_client::builder_with(
                api::http_client::CONNECT_TIMEOUT,
                MODERATION_PRELAUNCH_TIMEOUT,
            )
            .build()
            .ok()?;
            fetch_moderation(state, Some(app), user_id, client).await.ok()?
        }
    };
    let message = moderation_block_log(&status, chrono::Utc::now())?;
    // O cache pode ter vindo de antes; garante o grupo também nesse caso.
    mark_account_moderated(state, app, user_id, &status);
    Some(message)
}

#[cfg(test)]
mod moderation_command_tests {
    use super::*;
    use crate::api::endpoints::test_support::{cookie_of, mock_path, mock_server};
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, ResponseTemplate};

    fn status(state: ModerationState, until: Option<&str>, note: Option<&str>) -> ModerationStatus {
        ModerationStatus {
            state,
            until: until.map(str::to_string),
            note: note.map(str::to_string),
            punishment: None,
        }
    }

    fn now() -> chrono::DateTime<chrono::Utc> {
        chrono::DateTime::parse_from_rfc3339("2026-10-09T12:00:00Z")
            .unwrap()
            .with_timezone(&chrono::Utc)
    }

    /// Regressão (07/12/2026): conta que o Roblox recusa com 403 "User is
    /// moderated" ia para o grupo `moderadas`; desde 04/12 (766820b0) só o ban
    /// valendo ia, e a travada, a advertida e o ban vencido ainda não
    /// reativado ficavam fora. Toda moderação lida vai para o grupo; só a conta
    /// limpa não.
    #[test]
    fn every_moderated_state_moves_the_account_to_the_moderated_group() {
        for s in [
            status(ModerationState::Banned, None, None),
            status(ModerationState::Banned, Some("2026-10-12T12:00:00Z"), None),
            status(ModerationState::Banned, Some("2026-10-08T12:00:00Z"), None),
            status(ModerationState::Terminated, None, None),
            status(ModerationState::Locked, None, None),
            status(ModerationState::Warned, None, Some("Be nice")),
        ] {
            assert!(moves_to_moderated_group(&s, now()), "{s:?}");
        }
        assert!(!moves_to_moderated_group(&status(ModerationState::Clean, None, None), now()));
    }

    /// Quem move é a leitura do estado, pela regra acima (não pelo ban valendo).
    #[test]
    fn fetch_moderation_moves_by_the_moderated_group_rule() {
        let source = include_str!("moderation.rs");
        let start = source.find("async fn fetch_moderation(").expect("fn");
        let body = &source[start..start + source[start..].find("
}
").expect("end")];
        assert!(body.contains("moves_to_moderated_group(status, chrono::Utc::now())"), "{body}");
        assert!(body.contains("mark_account_moderated(state, app, user_id, status)"), "{body}");
    }

    /// A travada vai para o grupo, mas o Discord só diz "Account banned" com ban
    /// valendo (a decisão de 04/12/2026 continua), e o evento leva o estado.
    #[test]
    fn only_an_active_ban_is_announced_as_banned_when_moved() {
        let shared = include_str!("launch_shared.rs");
        let start = shared.find("pub(crate) fn mark_account_moderated(").expect("fn");
        let body = &shared[start..start + shared[start..].find("
}
").expect("end")];
        assert!(body.contains("status: &ModerationStatus"), "{body}");
        assert!(body.contains("if ban_is_active(status, chrono::Utc::now()) {"), "{body}");
        assert!(body.contains(r#""state": status.state"#), "{body}");
    }

    #[test]
    fn an_active_ban_blocks_the_launch_with_its_end_date() {
        let msg = moderation_block_message(
            &status(ModerationState::Banned, Some("2026-10-12T12:00:00Z"), Some("Spam")),
            now(),
        )
        .expect("blocked");
        assert!(msg.starts_with("Skipped: this account is banned until 12/10/2026"), "{msg}");
        assert!(msg.contains("Moderator note: \"Spam\""), "{msg}");
    }

    #[test]
    fn a_ban_without_an_end_date_blocks() {
        let msg = moderation_block_message(&status(ModerationState::Banned, None, None), now()).unwrap();
        assert_eq!(msg, "Skipped: this account is banned.");
    }

    #[test]
    fn a_terminated_account_blocks() {
        let msg =
            moderation_block_message(&status(ModerationState::Terminated, None, None), now()).unwrap();
        assert_eq!(msg, "Skipped: Roblox terminated this account.");
    }

    #[test]
    fn warnings_finished_bans_and_clean_accounts_launch() {
        for s in [
            status(ModerationState::Warned, None, Some("Be nice")),
            status(ModerationState::Clean, None, None),
            status(ModerationState::Banned, Some("2026-10-08T12:00:00Z"), None),
        ] {
            assert_eq!(moderation_block_message(&s, now()), None, "{s:?}");
        }
    }

    /// Conta travada ("confirm you're human") não é pulada pelo app: regra nº 1,
    /// o Roblox decide. A tela mostra a trava; o launch segue.
    #[test]
    fn a_locked_account_is_never_skipped_by_the_app() {
        let locked = status(ModerationState::Locked, None, None);
        assert!(!ban_is_active(&locked, now()));
        assert_eq!(moderation_block_message(&locked, now()), None);
    }

    /// A frase do launch pulado não pode disparar os classificadores do launch:
    /// sessão (renovaria e deslogaria a conta) — e a nota do moderador fica curta.
    #[test]
    fn the_block_message_is_not_a_session_error_and_the_note_is_capped() {
        let long = "x".repeat(500);
        let msg = moderation_block_message(
            &status(ModerationState::Terminated, None, Some(&long)),
            now(),
        )
        .unwrap();
        assert!(!is_auth_session_error(&msg), "{msg}");
        assert!(msg.len() < 300, "{}", msg.len());
    }

    /// 3.3.1: a moderação lida antes do launch vale 6 h por conta (o launch não a
    /// relê a cada Jogar); a posição da conta (`standing`) segue com os 10 min de antes.
    #[test]
    fn the_prelaunch_moderation_read_lasts_six_hours_and_the_standing_ten_minutes() {
        let six_hours = std::time::Duration::from_secs(6 * 3600);
        assert_eq!(MODERATION_TTL, six_hours);
        let t0 = std::time::Instant::now();
        let s = status(ModerationState::Warned, None, None);
        remember_moderation(-7011, &s, t0);
        assert_eq!(cached_moderation(-7011, t0 + six_hours - std::time::Duration::from_secs(1)), Some(s));
        assert_eq!(cached_moderation(-7011, t0 + six_hours), None);
        forget_moderation(-7011);
        assert_eq!(STANDING_TTL, std::time::Duration::from_secs(10 * 60));
    }

    /// Regra nº 1 (reauditoria de 22/12/2026): a leitura que **bloqueia** o launch (conta encerrada ou
    /// banida sem data ou com ban valendo) só vale 10 min; uma conta liberada nesse intervalo
    /// não pode ficar até 6 h sem jogar. O que não bloqueia continua valendo 6 h.
    #[test]
    fn a_read_that_blocks_the_launch_lasts_ten_minutes_and_the_rest_six_hours() {
        let ten_minutes = std::time::Duration::from_secs(10 * 60);
        let six_hours = std::time::Duration::from_secs(6 * 3600);
        let second = std::time::Duration::from_secs(1);
        let future = (chrono::Utc::now() + chrono::Duration::days(3)).to_rfc3339();
        let past = (chrono::Utc::now() - chrono::Duration::days(3)).to_rfc3339();
        let t0 = std::time::Instant::now();
        let blocking = [
            (-7021, status(ModerationState::Terminated, None, None)),
            (-7022, status(ModerationState::Banned, None, None)),
            (-7023, status(ModerationState::Banned, Some(&future), None)),
        ];
        for (id, s) in &blocking {
            remember_moderation(*id, s, t0);
            assert_eq!(cached_moderation(*id, t0 + ten_minutes - second).as_ref(), Some(s), "{id}: still cached at 9:59");
            assert_eq!(cached_moderation(*id, t0 + ten_minutes), None, "{id}: read again after 10 min");
            forget_moderation(*id);
        }
        let quiet = [
            (-7031, status(ModerationState::Warned, None, None)),
            (-7032, status(ModerationState::Locked, None, None)),
            (-7033, status(ModerationState::Clean, None, None)),
            (-7034, status(ModerationState::Banned, Some(&past), None)),
        ];
        for (id, s) in &quiet {
            remember_moderation(*id, s, t0);
            assert_eq!(cached_moderation(*id, t0 + six_hours - second).as_ref(), Some(s), "{id}: still cached at 5:59:59");
            assert_eq!(cached_moderation(*id, t0 + six_hours), None, "{id}");
            forget_moderation(*id);
        }
        assert_eq!(BLOCKING_MODERATION_TTL, ten_minutes);
    }

    #[test]
    fn the_cache_expires_after_the_ttl() {
        let t0 = std::time::Instant::now();
        let s = status(ModerationState::Warned, None, None);
        remember_moderation(-7001, &s, t0);
        assert_eq!(cached_moderation(-7001, t0), Some(s));
        assert_eq!(cached_moderation(-7001, t0 + MODERATION_TTL), None);
        forget_moderation(-7001);
        assert_eq!(cached_moderation(-7001, t0), None);
    }

    #[test]
    fn rate_limits_say_try_later_and_never_banned() {
        let msg = moderation_failure_message(&ModerationFailure::RateLimited);
        assert!(msg.contains("Try again"), "{msg}");
        assert!(!msg.to_lowercase().contains("banned"), "{msg}");
    }

    fn temp_store(tag: &str) -> AccountStore {
        crypto::init();
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|elapsed| elapsed.as_nanos())
            .unwrap_or(0);
        AccountStore::new(std::env::temp_dir().join(format!("ram-moderation-{tag}-{nanos}.json")))
    }

        #[tokio::test]
    async fn the_standing_check_never_signs_the_account_out_and_is_remembered() {
        let server = mock_server().await;
        Mock::given(method("GET"))
            .and(path(mock_path("usermoderation", "/v1/account-standing")))
            .and(header("cookie", cookie_of("standing-cmd")))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "statusInfo": { "status": "all_good" }
            })))
            .mount(server)
            .await;
        let store = temp_store("standing");
        store
            .add(crate::data::accounts::Account::new("standing-cmd".into(), "u".into(), 7301))
            .unwrap();

        let standing = fetch_standing(&store, None, 7301, api::http_client::client()).await.unwrap();
        assert_eq!(standing.status, "all_good");
        assert_eq!(cached_standing(7301, std::time::Instant::now()), Some(standing));
        assert_eq!(cached_standing(7301, std::time::Instant::now() + STANDING_TTL), None);
        let signouts = server
            .received_requests()
            .await
            .unwrap_or_default()
            .iter()
            .filter(|r| {
                r.url.path().contains("logoutfromallsessions")
                    && r.headers.get("cookie").is_some_and(|c| c.as_bytes() == cookie_of("standing-cmd").as_bytes())
            })
            .count();
        assert_eq!(signouts, 0);
    }

    /// A consulta vai pelo caminho sem refresh: um 401 vira "sessão inválida"
    /// e **nenhum** sign-out é chamado.
    #[tokio::test]
    async fn the_check_never_signs_the_account_out() {
        let server = mock_server().await;
        Mock::given(method("GET"))
            .and(path(mock_path("usermoderation", "/v1/not-approved")))
            .and(header("cookie", cookie_of("mod-cmd-401")))
            .respond_with(ResponseTemplate::new(401))
            .mount(server)
            .await;
        let store = temp_store("401");
        store
            .add(crate::data::accounts::Account::new("mod-cmd-401".into(), "u".into(), 7201))
            .unwrap();

        let err = fetch_moderation(&store, None, 7201, api::http_client::client())
            .await
            .unwrap_err();
        assert_eq!(err, ModerationFailure::Unauthorized);
        let signouts = server
            .received_requests()
            .await
            .unwrap_or_default()
            .iter()
            .filter(|r| r.url.path().contains("signoutfromallsessions") && r.headers.get("cookie").map(|c| c.as_bytes() == cookie_of("mod-cmd-401").as_bytes()).unwrap_or(false))
            .count();
        assert_eq!(signouts, 0);
        assert_eq!(store.get_all().unwrap()[0].security_token, "mod-cmd-401");
    }

    #[tokio::test]
    async fn a_fresh_status_is_cached() {
        Mock::given(method("GET"))
            .and(path(mock_path("usermoderation", "/v1/not-approved")))
            .and(header("cookie", cookie_of("mod-cmd-ban")))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "punishmentTypeDescription": "Ban 1 Day",
                "endDate": "2099-01-01T00:00:00Z"
            })))
            .mount(mock_server().await)
            .await;
        let store = temp_store("ban");
        store
            .add(crate::data::accounts::Account::new("mod-cmd-ban".into(), "u".into(), 7202))
            .unwrap();

        let fetched = fetch_moderation(&store, None, 7202, api::http_client::client())
            .await
            .unwrap();
        assert_eq!(fetched.state, ModerationState::Banned);
        assert_eq!(cached_moderation(7202, std::time::Instant::now()), Some(fetched));
    }
}
