// "Check account": o relatório geral de UMA conta no painel (nasceu PRO em
// 13/11/2026; grátis nas duas builds desde 03/12/2026, sem perguntar à licença). Roda ao mesmo tempo tudo o que o app
// já sabe conferir — sessão, moderação (com a trava "confirm you're human"),
// Account status, termos pendentes, a marca de verificação humana guardada — e
// os detalhes da conta (e-mail, telefone, duas etapas, Premium, idade). Ver
// `docs/features/accounts.md` ("Relatório da conta").
//
// Regras:
// - **Só leitura e sem refresh** (`read_without_refresh`): conferir nunca
//   desloga a conta nem derruba cliente aberto. Nada aqui aceita termos, grava
//   na conta do Roblox ou pede código.
// - Cada conferência falha sozinha: o erro de uma vira "não deu para conferir"
//   naquela linha e não esconde as outras.
// - O veredito (OK / atenção / bloqueada) é da tela (`src/utils/accountReport.ts`);
//   aqui só vão os resultados crus.
// - O último relatório de cada conta fica em memória (`REPORT_CACHE`) com a
//   hora; o painel mostra "checked 3 min ago" e o botão confere de novo.
// - Efeitos do lado do app, os mesmos das conferências soltas: `Valid` da conta
//   (200 = válida, 401 = inválida), os eventos `account-moderation`,
//   `account-standing` e `account-terms` que a tela já ouve.

// `AccountStanding` já vem de moderation.rs; o `SessionCheck` é importado dentro
// de `build_account_report` (account_check.rs também o importa).
use api::roblox::{ContactStatus, TwoStepStatus};

/// Uma conferência do relatório: o valor, ou por que não deu.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct ReportCheck<T> {
    value: Option<T>,
    error: Option<String>,
}

impl<T> ReportCheck<T> {
    fn of(result: Result<T, String>) -> Self {
        match result {
            Ok(value) => Self { value: Some(value), error: None },
            Err(error) => Self { value: None, error: Some(error) },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
enum ReportSession {
    Valid,
    /// 401 (ou conta sem cookie): precisa entrar de novo.
    Invalid,
    /// O cookie abre sessão, mas de **outra** conta.
    OtherAccount,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct AccountReport {
    user_id: i64,
    /// Quando terminou (RFC 3339).
    checked_at: String,
    session: ReportCheck<ReportSession>,
    moderation: ReportCheck<ModerationStatus>,
    standing: ReportCheck<AccountStanding>,
    terms: ReportCheck<TermsStatus>,
    /// A marca guardada de verificação humana pendente (`HumanCheckAt`).
    human_check_at: Option<String>,
    email: ReportCheck<ContactStatus>,
    phone: ReportCheck<ContactStatus>,
    two_step: ReportCheck<TwoStepStatus>,
    premium: ReportCheck<bool>,
    /// Data de criação (perfil público).
    created: ReportCheck<String>,
    /// Pedidos de amizade esperando resposta (ideia 66).
    friend_requests: ReportCheck<i64>,
    /// Mensagens não lidas.
    unread_messages: ReportCheck<i64>,
    /// Saldo de Robux.
    robux: ReportCheck<i64>,
    /// Quanto o saldo mudou desde o relatório anterior desta conta (desde que
    /// o app abriu); `None` sem relatório anterior com saldo.
    robux_change: Option<i64>,
}

static REPORT_CACHE: LazyLock<Mutex<HashMap<i64, AccountReport>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

/// Contas com um relatório rodando agora (o botão não dispara dois).
static REPORT_RUNNING: LazyLock<Mutex<std::collections::HashSet<i64>>> =
    LazyLock::new(|| Mutex::new(std::collections::HashSet::new()));

struct ReportGuard(i64);

impl Drop for ReportGuard {
    fn drop(&mut self) {
        if let Ok(mut running) = REPORT_RUNNING.lock() {
            running.remove(&self.0);
        }
    }
}

fn try_begin_report(user_id: i64) -> Result<ReportGuard, String> {
    let mut running = REPORT_RUNNING.lock().map_err(|_| "Report lock poisoned".to_string())?;
    if !running.insert(user_id) {
        return Err("This account is already being checked.".to_string());
    }
    Ok(ReportGuard(user_id))
}

fn cached_report(user_id: i64) -> Option<AccountReport> {
    REPORT_CACHE.lock().ok()?.get(&user_id).cloned()
}

fn remember_report(report: &AccountReport) {
    if let Ok(mut cache) = REPORT_CACHE.lock() {
        cache.insert(report.user_id, report.clone());
    }
}

const NO_SESSION: &str = "This account has no saved session.";

/// A variação do saldo desde o último relatório da conta que leu o saldo.
fn robux_change_since(previous: Option<&AccountReport>, now: Option<i64>) -> Option<i64> {
    let before = previous?.robux.value?;
    Some(now? - before)
}

/// Uma leitura com o cookie da conta, sem refresh. Conta sem cookie não chama o
/// Roblox.
async fn with_cookie<T, F, Fut>(state: &AccountStore, user_id: i64, has_cookie: bool, read: F) -> Result<T, String>
where
    F: FnOnce(String) -> Fut,
    Fut: std::future::Future<Output = Result<T, String>>,
{
    if !has_cookie {
        return Err(NO_SESSION.to_string());
    }
    read_without_refresh(state, user_id, read).await
}

/// Monta o relatório. `fresh = false` aproveita as leituras de moderação e
/// Account status ainda no cache (o painel que remonta no meio de uma
/// conferência); o botão manda `true`. Desde 21/12/2026 abrir o painel sem
/// relatório guardado não chama isto: espera o botão.
async fn build_account_report(
    state: &AccountStore,
    app: Option<&tauri::AppHandle>,
    user_id: i64,
    client: reqwest::Client,
    fresh: bool,
) -> Result<AccountReport, String> {
    use api::roblox::SessionCheck;
    let account = state
        .get_all()?
        .into_iter()
        .find(|a| a.user_id == user_id)
        .ok_or_else(|| format!("Account {} not found", user_id))?;
    let has_cookie = !account.security_token.trim().is_empty();
    let now = std::time::Instant::now();

    let session = async {
        if !has_cookie {
            return Ok(ReportSession::Invalid);
        }
        let session_client = client.clone();
        match read_without_refresh(state, user_id, |cookie| async move {
            Ok(api::roblox::check_session(&cookie, &session_client).await)
        })
        .await?
        {
            SessionCheck::Valid(id) if id == user_id => Ok(ReportSession::Valid),
            SessionCheck::Valid(_) => Ok(ReportSession::OtherAccount),
            SessionCheck::Invalid => Ok(ReportSession::Invalid),
            // Cookie vivo numa conta moderada: a linha da moderação diz o resto.
            SessionCheck::Moderated => Ok(ReportSession::Valid),
            SessionCheck::RateLimited => Err(moderation_failure_message(&ModerationFailure::RateLimited)),
            SessionCheck::Unknown(e) => Err(format!("Couldn't check right now: {e}")),
        }
    };
    let moderation = async {
        if !has_cookie {
            return Err(NO_SESSION.to_string());
        }
        if !fresh {
            if let Some(status) = cached_moderation(user_id, now) {
                return Ok(status);
            }
        }
        fetch_moderation(state, app, user_id, client.clone())
            .await
            .map_err(|f| moderation_failure_message(&f))
    };
    let standing = async {
        if !has_cookie {
            return Err(NO_SESSION.to_string());
        }
        if !fresh {
            if let Some(standing) = cached_standing(user_id, now) {
                return Ok(standing);
            }
        }
        fetch_standing(state, app, user_id, client.clone())
            .await
            .map_err(|f| moderation_failure_message(&f))
    };
    let terms = async {
        if !has_cookie {
            return Err(NO_SESSION.to_string());
        }
        let result = fetch_terms(state, app, user_id, client.clone()).await;
        if let Some(app) = app {
            let _ = app.emit("account-terms", terms_entry(user_id, result.clone()));
        }
        result
    };
    let email = with_cookie(state, user_id, has_cookie, |cookie| {
        let client = client.clone();
        async move { api::roblox::get_email_status(&cookie, &client).await }
    });
    let phone = with_cookie(state, user_id, has_cookie, |cookie| {
        let client = client.clone();
        async move { api::roblox::get_phone_status(&cookie, &client).await }
    });
    let two_step = with_cookie(state, user_id, has_cookie, |cookie| {
        let client = client.clone();
        async move { api::roblox::get_two_step_status(&cookie, user_id, &client).await }
    });
    let premium = with_cookie(state, user_id, has_cookie, |cookie| {
        let client = client.clone();
        async move { api::roblox::get_premium_status(&cookie, user_id, &client).await }
    });
    // Perfil público, sem cookie: a idade vem mesmo com a sessão morta.
    let created = async {
        let info = api::roblox::get_user_info(None, user_id).await?;
        Some(info.created).filter(|c| !c.trim().is_empty()).ok_or_else(|| "Unexpected response".to_string())
    };

    let friend_requests = with_cookie(state, user_id, has_cookie, |cookie| {
        let client = client.clone();
        async move { api::roblox::get_friend_request_count(&cookie, &client).await }
    });
    let unread_messages = with_cookie(state, user_id, has_cookie, |cookie| {
        let client = client.clone();
        async move { api::roblox::get_unread_message_count(&cookie, &client).await }
    });
    let robux = with_cookie(state, user_id, has_cookie, |cookie| async move { api::roblox::get_robux(&cookie).await });

    let (
        (session, moderation, standing, terms, email, phone, two_step, premium, created),
        (friend_requests, unread_messages, robux),
    ) = tokio::join!(
        async { tokio::join!(session, moderation, standing, terms, email, phone, two_step, premium, created) },
        async { tokio::join!(friend_requests, unread_messages, robux) },
    );
    let robux_change = robux_change_since(cached_report(user_id).as_ref(), robux.as_ref().ok().copied());

    // O mesmo ponto vermelho do "Check accounts": 200 = válida, 401 = inválida.
    match &session {
        Ok(ReportSession::Valid) => {
            let _ = state.set_valid(user_id, true);
        }
        Ok(ReportSession::Invalid) => {
            let _ = state.set_valid(user_id, false);
        }
        _ => {}
    }

    let human_check_at = state
        .get_all()
        .ok()
        .and_then(|accounts| accounts.into_iter().find(|a| a.user_id == user_id))
        .and_then(|a| a.human_check_at);

    let report = AccountReport {
        user_id,
        checked_at: chrono::Utc::now().to_rfc3339(),
        session: ReportCheck::of(session),
        moderation: ReportCheck::of(moderation),
        standing: ReportCheck::of(standing),
        terms: ReportCheck::of(terms),
        human_check_at,
        email: ReportCheck::of(email),
        phone: ReportCheck::of(phone),
        two_step: ReportCheck::of(two_step),
        premium: ReportCheck::of(premium),
        created: ReportCheck::of(created),
        friend_requests: ReportCheck::of(friend_requests),
        unread_messages: ReportCheck::of(unread_messages),
        robux: ReportCheck::of(robux),
        robux_change,
    };
    remember_report(&report);
    Ok(report)
}

/// O último relatório da conta, sem chamar o Roblox (`None` = nunca conferida
/// desde que o app abriu).
#[tauri::command]
fn get_account_report(user_id: i64) -> Result<Option<AccountReport>, String> {
    Ok(cached_report(user_id))
}

/// Confere a conta agora. `fresh` ignora o cache de moderação/Account status.
#[tauri::command]
async fn check_account_report(
    state: tauri::State<'_, AccountStore>,
    app: tauri::AppHandle,
    user_id: i64,
    fresh: Option<bool>,
) -> Result<AccountReport, String> {
    let _guard = try_begin_report(user_id)?;
    report_task(state.inner(), Some(&app), user_id, api::http_client::client(), fresh.unwrap_or(true)).await
}

/// A tarefa que o comando espera. O Tauri copia a tarefa do comando inteira na
/// pilha do thread PRINCIPAL (1 MB) ao começar o comando; o relatório faz doze
/// pedidos juntos e passava de 200 KB, o que derrubava o app ao abrir o painel
/// de uma conta (STACK OVERFLOW, 08/12/2026). Na caixa, o que fica na pilha é
/// só o ponteiro.
fn report_task<'a>(
    state: &'a AccountStore,
    app: Option<&'a tauri::AppHandle>,
    user_id: i64,
    client: reqwest::Client,
    fresh: bool,
) -> impl std::future::Future<Output = Result<AccountReport, String>> + Send + 'a {
    Box::pin(build_account_report(state, app, user_id, client, fresh))
}

#[cfg(test)]
mod account_report_tests {
    use super::*;
    use crate::api::endpoints::test_support::{cookie_of, mock_path, mock_server};
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, ResponseTemplate};

    /// O app caiu (0xc00000fd) ao abrir o painel de uma conta: a tarefa do
    /// relatório tinha ~233 KB e o Tauri a copia na pilha de 1 MB do thread
    /// principal. A tarefa que o comando espera tem que ser pequena.
    #[test]
    fn the_report_task_is_small_enough_for_the_main_thread_stack() {
        let store = temp_store("size");
        let task = report_task(&store, None, 1, api::http_client::client(), true);
        let size = std::mem::size_of_val(&task);
        assert!(size <= 4 * 1024, "the report task is {size} bytes on the stack");
    }

    fn temp_store(tag: &str) -> AccountStore {
        crypto::init();
        let nanos = crate::unix_nanos();
        AccountStore::new(std::env::temp_dir().join(format!("ram-report-{tag}-{nanos}.json")))
    }

    async fn mount(sub: &str, route: &str, token: &str, response: ResponseTemplate) {
        Mock::given(method("GET"))
            .and(path(mock_path(sub, route)))
            .and(header("cookie", cookie_of(token)))
            .respond_with(response)
            .mount(mock_server().await)
            .await;
    }

    fn json(body: serde_json::Value) -> ResponseTemplate {
        ResponseTemplate::new(200).set_body_json(body)
    }

    /// Tudo respondendo bem, menos o Account status (500) e o perfil público
    /// (sem mock = 404): essas duas linhas dizem o erro, e as outras vêm.
    #[tokio::test]
    async fn one_failing_check_never_hides_the_others() {
        let token = "rep-mixed";
        let id = 9101;
        mount("users", "/v1/users/authenticated", token, json(serde_json::json!({ "id": id, "name": "a", "displayName": "a" }))).await;
        mount("usermoderation", "/v1/not-approved", token, json(serde_json::json!({}))).await;
        mount("usermoderation", "/v1/account-standing", token, ResponseTemplate::new(500)).await;
        mount("apis", "/user-agreements/v1/agreements-resolution/Web", token, json(serde_json::json!([]))).await;
        mount("accountsettings", "/v1/email", token, json(serde_json::json!({ "emailAddress": "a***@x.com", "verified": false }))).await;
        mount("accountinformation", "/v1/phone", token, json(serde_json::json!({ "phone": null, "isVerified": false }))).await;
        mount(
            "twostepverification",
            &format!("/v1/users/{id}/configuration"),
            token,
            json(serde_json::json!({ "methods": [{ "mediaType": "Email", "enabled": true }] })),
        )
        .await;
        mount("premiumfeatures", &format!("/v1/users/{id}/validate-membership"), token, ResponseTemplate::new(200).set_body_string("false")).await;
        mount("friends", "/v1/user/friend-requests/count", token, json(serde_json::json!({ "count": 3 }))).await;
        mount("privatemessages", "/v1/messages/unread/count", token, ResponseTemplate::new(500)).await;
        mount("economy", "/v1/user/currency", token, json(serde_json::json!({ "robux": 120 }))).await;

        let store = temp_store("mixed");
        let mut account = crate::data::accounts::Account::new(token.into(), "mixed".into(), id);
        account.valid = false;
        store.add(account).unwrap();

        let report = build_account_report(&store, None, id, api::http_client::client(), true).await.unwrap();

        assert_eq!(report.session.value, Some(ReportSession::Valid));
        assert_eq!(report.moderation.value.as_ref().map(|m| m.state.clone()), Some(ModerationState::Clean));
        assert!(report.standing.value.is_none() && report.standing.error.is_some(), "{report:?}");
        assert_eq!(report.terms.value.as_ref().map(|t| t.pending.len()), Some(0));
        assert_eq!(report.email.value, Some(ContactStatus { present: true, verified: false }));
        assert_eq!(report.phone.value, Some(ContactStatus { present: false, verified: false }));
        assert_eq!(report.two_step.value.as_ref().map(|t| t.enabled), Some(true));
        assert_eq!(report.premium.value, Some(false));
        assert!(report.created.error.is_some());
        assert_eq!(report.friend_requests.value, Some(3));
        assert!(report.unread_messages.value.is_none() && report.unread_messages.error.is_some());
        assert_eq!(report.robux.value, Some(120));
        assert_eq!(report.robux_change, None, "no earlier report to compare with");
        assert!(store.get_all().unwrap()[0].valid, "a live session clears the invalid mark");
        assert_eq!(cached_report(id), Some(report), "the last report stays for the panel");
    }

    /// Conta sem cookie: não chama o Roblox com cookie nenhum, a sessão vira
    /// "entrar de novo" e as leituras com cookie dizem por quê.
    #[tokio::test]
    async fn an_account_without_a_cookie_reports_the_session_and_skips_the_cookie_reads() {
        let store = temp_store("nocookie");
        store.add(crate::data::accounts::Account::new(String::new(), "empty".into(), 9102)).unwrap();

        let report = build_account_report(&store, None, 9102, api::http_client::client(), true).await.unwrap();

        assert_eq!(report.session.value, Some(ReportSession::Invalid));
        for error in [
            &report.moderation.error,
            &report.standing.error,
            &report.terms.error,
            &report.email.error,
            &report.friend_requests.error,
            &report.unread_messages.error,
            &report.robux.error,
        ] {
            assert_eq!(error.as_deref(), Some(NO_SESSION));
        }
        assert!(!store.get_all().unwrap()[0].valid);
    }

    /// Cookie que abre a sessão de outra conta: o relatório diz, e não marca a
    /// conta como válida.
    #[tokio::test]
    async fn a_cookie_of_another_account_is_reported_as_such() {
        let token = "rep-other";
        mount("users", "/v1/users/authenticated", token, json(serde_json::json!({ "id": 1, "name": "b", "displayName": "b" }))).await;
        let store = temp_store("other");
        let mut account = crate::data::accounts::Account::new(token.into(), "other".into(), 9103);
        account.valid = false;
        store.add(account).unwrap();

        let report = build_account_report(&store, None, 9103, api::http_client::client(), true).await.unwrap();

        assert_eq!(report.session.value, Some(ReportSession::OtherAccount));
        assert!(!store.get_all().unwrap()[0].valid);
    }

    /// 429 na sessão é "não deu para conferir", nunca "inválida".
    #[tokio::test]
    async fn a_rate_limited_session_is_unknown_and_keeps_the_account_valid() {
        let token = "rep-429";
        mount("users", "/v1/users/authenticated", token, ResponseTemplate::new(429)).await;
        let store = temp_store("429");
        store.add(crate::data::accounts::Account::new(token.into(), "limited".into(), 9104)).unwrap();

        let report = build_account_report(&store, None, 9104, api::http_client::client(), true).await.unwrap();

        assert!(report.session.value.is_none() && report.session.error.is_some());
        assert!(store.get_all().unwrap()[0].valid);
    }

    /// A marca de verificação humana guardada vai no relatório.
    #[tokio::test]
    async fn the_saved_human_check_mark_is_reported() {
        let store = temp_store("human");
        let mut account = crate::data::accounts::Account::new(String::new(), "human".into(), 9105);
        account.human_check_at = Some("2026-11-13T10:00:00+00:00".into());
        store.add(account).unwrap();

        let report = build_account_report(&store, None, 9105, api::http_client::client(), true).await.unwrap();

        assert_eq!(report.human_check_at.as_deref(), Some("2026-11-13T10:00:00+00:00"));
    }

    /// A variação do saldo é contra o relatório anterior da mesma conta.
    #[tokio::test]
    async fn the_robux_change_is_counted_from_the_previous_report() {
        let id = 9108;
        mount("economy", "/v1/user/currency", "rep-rbx-1", json(serde_json::json!({ "robux": 100 }))).await;
        mount("economy", "/v1/user/currency", "rep-rbx-2", json(serde_json::json!({ "robux": 130 }))).await;
        let store = temp_store("robux");
        store.add(crate::data::accounts::Account::new("rep-rbx-1".into(), "rbx".into(), id)).unwrap();

        let first = build_account_report(&store, None, id, api::http_client::client(), true).await.unwrap();
        assert_eq!((first.robux.value, first.robux_change), (Some(100), None));

        let mut account = store.get_all().unwrap()[0].clone();
        account.security_token = "rep-rbx-2".into();
        store.update(account).unwrap();
        let second = build_account_report(&store, None, id, api::http_client::client(), true).await.unwrap();
        assert_eq!((second.robux.value, second.robux_change), (Some(130), Some(30)));
    }

    #[test]
    fn a_second_check_of_the_same_account_waits_for_the_first() {
        let first = try_begin_report(9106).unwrap();
        assert!(try_begin_report(9106).is_err());
        assert!(try_begin_report(9107).is_ok());
        drop(first);
        assert!(try_begin_report(9106).is_ok());
    }

    /// Grátis desde 03/12/2026 (dono: "os checks da conta para ver se tem
    /// punição ou não"): compila sem o `pro` e nenhum comando pergunta à licença.
    #[test]
    fn the_report_runs_in_every_edition_without_a_license() {
        crate::license::set_test_pro(Some(false));
        let cached = get_account_report(1);
        crate::license::set_test_pro(None);
        assert_eq!(cached, Ok(None), "no license, no refusal");
        let source = include_str!("account_report.rs");
        let production = &source[..source.find(concat!("mod account_report", "_tests {")).unwrap()];
        for gate in [concat!("require", "_pro"), concat!("is_pro", "_active"), concat!("ProFeature::", "AccountStatus")] {
            assert!(!production.contains(gate), "the report never asks the license: found {gate}");
        }
        let lib = include_str!("../lib.rs");
        let include_at = lib.find(concat!("include!(\"commands/", "account_report.rs\");")).expect("included");
        assert!(
            !lib[..include_at].trim_end().ends_with(concat!("#[cfg(feature = \"", "pro\")]")),
            "account_report.rs compiles in the free build too"
        );
    }

    /// Nada no relatório escreve no Roblox nem renova a sessão.
    #[test]
    fn the_report_only_reads() {
        let source = include_str!("account_report.rs");
        let code = source.split("#[cfg(test)]").next().unwrap_or_default();
        for forbidden in ["run_with_session_retry", "refresh_account_session", ".post(", ".patch(", ".delete(", "accept_"] {
            assert!(!code.contains(forbidden), "the report must stay read-only: found {forbidden}");
        }
    }
}
