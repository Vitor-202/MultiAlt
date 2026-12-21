// Comandos por conta que falam com o Roblox (spec do B01, §9) e os ajudantes
// de sessão que o resto do backend usa.
//
// A regra que manda aqui (CLAUDE.md): renovar a sessão
// (`refresh_account_session`, que chama `logoutfromallsessionsandreauthenticate`)
// **desloga a conta de todas as outras sessões** (cliente aberto, celular,
// site) e o Roblox vê isso como anômalo. Por isso:
// - leitura usa `read_without_refresh` e nunca renova;
// - ação na conta usa `run_with_session_retry`, que **também nunca renova**
//   (desde 20/12/2026): erro de sessão marca a conta para "Entrar de novo" e
//   devolve o erro pronto, sem nova tentativa;
// - o **único** ponto que renova é o `refresh_cookie`, chamado só por clique da
//   pessoa ("Sign out of other sessions" na conta, "Refresh cookies" na barra
//   inferior); com cliente aberto da conta ele só segue depois de uma segunda
//   confirmação (`refresh_client_gate`); o lote pula essa conta. A passada
//   automática da tela (contas paradas há 20 dias) só **confere** a sessão
//   (`recheck_account_session`) e nunca chama o `refresh_cookie`: a trava de
//   teste `src/utils/idleSessionCheck.test.ts` cobre o frontend, e
//   `nothing_outside_this_file_renews_a_session` cobre `commands/`.

use std::future::Future;

/// Pedaços (sem diferenciar caixa) que dizem que o Roblox não aceita mais a
/// sessão. `token validation failed` **não** está aqui: é CSRF vencido (403),
/// e tratá-lo como sessão morta deslogava a conta em todo lugar.
const SESSION_ERROR_SIGNALS: &[&str] = &[
    "status 401",
    "[401",
    "unauthorized",
    "not authenticated",
    "user is not authenticated",
    "invalid cookie",
    "authorization has been denied",
    "\"code\":9002",
    "code 9002",
];

/// O Roblox respondeu `9002` com `subcode` 2: a **sessão vinculada** ("bound
/// session": o cookie não tem a chave do aparelho que o Roblox passou a exigir).
/// Renovar a sessão não ajuda e é o padrão que ele lê como cookie roubado; o
/// caminho é logar de novo, com texto próprio. O `subcode` 0 do mesmo `9002`
/// ("Authentication token is missing") é cookie ausente ou morto.
/// Como um gerenciador concorrente trata (testes dele; sem captura real nossa ainda).
fn is_bound_session_error(error: &str) -> bool {
    let compact: String = error.to_lowercase().chars().filter(|c| !c.is_whitespace()).collect();
    let subcode_is_2 = compact.match_indices("\"subcode\":2").any(|(at, marker)| {
        // `"subcode":2` e não `"subcode":21`.
        !compact[at + marker.len()..].starts_with(|c: char| c.is_ascii_digit())
    });
    compact.contains("\"code\":9002") && subcode_is_2
}

/// O erro é de sessão morta (cookie que o Roblox não aceita mais, ou sessão que
/// ele exige vinculada ao aparelho)? Nos dois casos o caminho é logar de novo.
fn is_auth_session_error(error: &str) -> bool {
    let lower = error.to_lowercase();
    SESSION_ERROR_SIGNALS.iter().any(|signal| lower.contains(signal))
}

/// O que a tela mostra quando o Roblox exige a sessão vinculada ao aparelho
/// (`9002`/2): diz o porquê e traz "Re-login required", que a lista lê como
/// "Entrar de novo".
fn bound_session_relogin_error() -> String {
    "Roblox ties this session to the device it was created on. Re-login required.".to_string()
}

/// O que a tela mostra quando o Roblox não aceita mais a sessão da conta.
fn session_relogin_error() -> String {
    "Roblox invalidated this session. Re-login required.".to_string()
}

/// A conta guardada inteira.
fn get_account(store: &AccountStore, user_id: i64) -> Result<data::accounts::Account, String> {
    store
        .account_by_id(user_id)?
        .ok_or_else(|| format!("Account {user_id} not found"))
}

/// Carimba e grava a tentativa de renovar a sessão (`LastAttemptedRefresh`).
/// A mudança acontece sobre a conta guardada, dentro do lock (decisão D4).
fn mark_refresh_attempt(store: &AccountStore, user_id: i64) -> Result<data::accounts::Account, String> {
    store
        .update_with(user_id, |account| account.last_attempted_refresh = chrono::Utc::now())?
        .ok_or_else(|| format!("Account {user_id} not found"))
}

/// Grava o cookie novo que o Roblox entregou e marca a sessão válida. A senha
/// não muda.
fn persist_cookie_update(store: &AccountStore, user_id: i64, cookie: &str) -> Result<(), String> {
    store
        .update_with(user_id, |account| {
            account.security_token = cookie.to_string();
            account.valid = true;
        })?
        .map(|_| ())
        .ok_or_else(|| format!("Account {user_id} not found"))
}

/// Grava a senha que o Roblox **confirmou**, pela regra da senha guardada: a
/// anterior vai para o histórico e vazia nunca apaga (`replace_password`).
fn persist_password_update(store: &AccountStore, user_id: i64, new_password: &str) -> Result<(), String> {
    store
        .update_with(user_id, |account| account.replace_password(new_password))?
        .map(|_| ())
        .ok_or_else(|| format!("Account {user_id} not found"))
}

/// Renova a sessão da conta: **desloga todas as outras sessões dela** e
/// guarda o cookie novo. Só o `refresh_cookie` explícito (a pessoa clicou em
/// "Sign out of other sessions") chama isto: nada automático renova.
async fn refresh_account_session(store: &AccountStore, user_id: i64) -> Result<String, String> {
    let account = mark_refresh_attempt(store, user_id)?;
    let renewed = api::auth::log_out_other_sessions(&account.security_token).await?;
    let fresh = renewed
        .new_cookie
        .filter(|cookie| renewed.success && !cookie.is_empty())
        .ok_or_else(session_relogin_error)?;
    persist_cookie_update(store, user_id, &fresh)?;
    // Fica no log (sem cookie, só o id): uma renovação derruba a conta em todo
    // lugar e só acontece quando a pessoa pede.
    log_msg::record_launch_log(
        Some(user_id),
        "warn",
        "auth",
        &log_msg::LogMsg::raw("Account was signed out of all other sessions and got a new cookie (asked for explicitly)"),
    );
    Ok(fresh)
}

/// Se a resposta de um pedido feito com `sent` trouxe um `.ROBLOSECURITY` novo,
/// grava-o — só se a conta ainda estiver com `sent` (um login novo no
/// meio-tempo não é desfeito). Falha de gravação vira log, sem o cookie.
fn adopt_rotated_cookie(store: &AccountStore, user_id: i64, sent: &str) {
    let Some(rotated) = api::cookie_rotation::take_rotated(sent) else {
        return;
    };
    if let Err(e) = store.replace_token_if(user_id, sent, &rotated) {
        eprintln!("Could not save the cookie Roblox rotated for account {user_id}: {e}");
    }
}

/// **Ação** na conta: roda `op` com o cookie guardado, uma vez. Se o Roblox
/// disser que a sessão morreu, a conta é marcada como inválida (o "Entrar de
/// novo" da lista) e volta `session_relogin_error()`. **Nunca renova a sessão**
/// nem tenta de novo: renovar desloga a conta em todo lugar (20/12/2026). Erro
/// que não é de sessão volta como veio, sem marcar nada. A sessão vinculada
/// (`is_bound_session_error`) marca igual, com texto próprio.
async fn run_with_session_retry<T, F, Fut>(store: &AccountStore, user_id: i64, op: F) -> Result<T, String>
where
    F: FnOnce(String) -> Fut,
    Fut: Future<Output = Result<T, String>>,
{
    let cookie = get_cookie(store, user_id)?;
    let result = op(cookie.clone()).await;
    adopt_rotated_cookie(store, user_id, &cookie);
    let error = match result {
        Ok(value) => return Ok(value),
        Err(error) => error,
    };
    if !is_auth_session_error(&error) {
        return Err(error);
    }
    if let Err(e) = store.set_valid(user_id, false) {
        eprintln!("Could not mark account {user_id} for a new login: {e}");
    }
    Err(if is_bound_session_error(&error) { bound_session_relogin_error() } else { session_relogin_error() })
}

/// **Leitura** com o cookie guardado. Nunca renova: o erro (de sessão
/// inclusive) volta como veio.
async fn read_without_refresh<T, F, Fut>(store: &AccountStore, user_id: i64, op: F) -> Result<T, String>
where
    F: FnOnce(String) -> Fut,
    Fut: Future<Output = Result<T, String>>,
{
    let cookie = get_cookie(store, user_id)?;
    let result = op(cookie.clone()).await;
    adopt_rotated_cookie(store, user_id, &cookie);
    result
}

/// O auth ticket do launch, sem nunca renovar a sessão.
async fn auth_ticket_without_refresh(store: &AccountStore, user_id: i64) -> Result<String, String> {
    read_without_refresh(store, user_id, |cookie| async move { api::auth::get_auth_ticket(&cookie).await }).await
}

/// Ids de conta sem repetição e sem os ≤ 0, na ordem em que vieram.
fn dedupe_friend_ids(user_ids: Vec<i64>) -> Vec<i64> {
    let mut seen = std::collections::HashSet::new();
    user_ids
        .into_iter()
        .filter(|id| *id > 0 && seen.insert(*id))
        .collect()
}

/// O cookie da conta só se ela existir (chamadas que funcionam sem conta).
fn optional_cookie(store: &AccountStore, user_id: Option<i64>) -> Option<String> {
    user_id.and_then(|id| get_cookie(store, id).ok())
}

/// O cookie guardado da conta, só se houver um de verdade: sem conta, com conta
/// que não existe ou com cookie vazio, a chamada segue anônima.
fn optional_saved_cookie(store: &AccountStore, user_id: Option<i64>) -> Option<String> {
    optional_cookie(store, user_id).filter(|cookie| !cookie.trim().is_empty())
}

/// A senha atual que prova a posse da conta numa troca de senha ou de e-mail.
///
/// A tela não recebe mais a senha guardada (auditoria de 19/11/2026, A-03):
/// quando a conta tem uma, ela pede `use_saved` e a senha sai daqui direto para
/// o Roblox, sem passar pelo WebView. Sem `use_saved` vale a digitada, como
/// sempre. **Só lê**: nada é gravado aqui, e uma conta sem senha guardada é
/// recusada antes de qualquer pedido ao Roblox. Sem espaços em volta, como a
/// tela mandava.
fn current_password_for(
    store: &AccountStore,
    user_id: i64,
    typed: &str,
    use_saved: Option<bool>,
) -> Result<String, String> {
    if use_saved != Some(true) {
        return Ok(typed.to_string());
    }
    let account = store
        .account_by_id(user_id)?
        .ok_or_else(|| format!("Account {user_id} not found"))?;
    let saved = account.password.trim();
    if saved.is_empty() {
        return Err("This account has no saved password.".to_string());
    }
    Ok(saved.to_string())
}

/// O e-mail da conta está verificado? Leitura com a sessão **guardada**: nunca
/// renova (não derruba as outras sessões da conta).
async fn email_verified_in(store: &AccountStore, user_id: i64) -> Result<bool, String> {
    read_without_refresh(store, user_id, |cookie| async move { api::auth::validate_cookie(&cookie).await })
        .await
        .map(|info| info.is_email_verified)
}

/// Estado do e-mail no Account Utilities. A tela validava o cookie da conta por
/// conta própria (`validate_cookie` com o cookie na memória dela); agora só
/// manda o id e recebe o `true`/`false`.
#[tauri::command]
async fn get_account_email_verified(state: tauri::State<'_, AccountStore>, user_id: i64) -> Result<bool, String> {
    email_verified_in(state.inner(), user_id).await
}

/// Um link colado pode precisar da sessão (share links) ou não.
fn join_link_may_need_session(link: &str) -> bool {
    let parsed = api::roblox::parse_join_link(link);
    if parsed.share_code.is_some() {
        return true;
    }
    // Link curto sem nada dentro: só seguindo para saber, e ele pode levar a
    // um share link.
    let nothing_inline = parsed.place_id.is_none() && parsed.job_id.is_none() && parsed.link_code.is_none();
    nothing_inline && link.trim().to_ascii_lowercase().starts_with("http")
}

// ── leituras e chamadas sem sessão ───────────────────────────────────────────

/// Resolve um link colado num alvo de launch. Só o share link precisa da
/// sessão (e mesmo assim só lê).
#[tauri::command]
async fn resolve_join_link(
    state: tauri::State<'_, AccountStore>,
    user_id: i64,
    link: String,
) -> Result<api::roblox::JoinTarget, String> {
    if !join_link_may_need_session(&link) {
        return api::roblox::resolve_join_link("", &link).await;
    }
    read_without_refresh(state.inner(), user_id, |cookie| async move {
        api::roblox::resolve_join_link(&cookie, &link).await
    })
    .await
}

/// Quem é o dono de um cookie colado (não usa sessão guardada).
#[tauri::command]
async fn validate_cookie(cookie: String) -> Result<api::auth::AccountInfo, String> {
    api::auth::validate_cookie(&cookie).await
}

#[tauri::command]
async fn get_csrf_token(state: tauri::State<'_, AccountStore>, user_id: i64) -> Result<String, String> {
    read_without_refresh(state.inner(), user_id, |cookie| async move {
        api::auth::get_csrf_token(&cookie).await
    })
    .await
}

#[tauri::command]
async fn get_auth_ticket(state: tauri::State<'_, AccountStore>, user_id: i64) -> Result<String, String> {
    auth_ticket_without_refresh(state.inner(), user_id).await
}

#[tauri::command]
async fn check_pin(state: tauri::State<'_, AccountStore>, user_id: i64) -> Result<bool, String> {
    read_without_refresh(state.inner(), user_id, |cookie| async move { api::auth::check_pin(&cookie).await })
        .await
}

#[tauri::command]
async fn unlock_pin(state: tauri::State<'_, AccountStore>, user_id: i64, pin: String) -> Result<bool, String> {
    run_with_session_retry(state.inner(), user_id, |cookie| {
        let pin = pin.clone();
        async move { api::auth::unlock_pin(&cookie, &pin).await }
    })
    .await
}

/// O que `refresh_cookie` devolve para a conta que está jogando. A tela
/// reconhece o trecho "has a client open" (`refreshBlockedByClient`).
const CLIENT_OPEN_REFRESH_ERROR: &str =
    "This account has a client open: signing out its other sessions can disconnect it.";

/// Renovar a sessão encerra as outras sessões da conta e pode derrubar o cliente
/// que está jogando. Com cliente aberto, só segue quem já confirmou; sem
/// confirmação volta o erro acima e a tela pergunta (Sign out) ou pula a conta
/// (lote e passada automática). Pergunta, nunca recusa sem motivo.
fn refresh_client_gate(has_open_client: bool, confirmed: bool) -> Result<(), String> {
    if has_open_client && !confirmed {
        return Err(CLIENT_OPEN_REFRESH_ERROR.to_string());
    }
    Ok(())
}

/// A conta tem um cliente do Roblox aberto agora (o que o app rastreia, ainda
/// vivo). Se não deu para ver os processos, vale "talvez": melhor perguntar.
#[cfg(target_os = "windows")]
fn account_has_open_client(user_id: i64) -> bool {
    let Some(pid) = platform::windows::tracker().get_pid(user_id) else {
        return false;
    };
    platform::windows::try_get_roblox_pids().map_or(true, |alive| alive.contains(&pid))
}

#[cfg(not(target_os = "windows"))]
fn account_has_open_client(_user_id: i64) -> bool {
    false
}

/// "Sign out of other sessions": a renovação explícita, atrás de confirmação
/// na tela. Derruba as outras sessões da conta por desenho; com cliente aberto
/// pede uma segunda confirmação (`confirmed`).
#[tauri::command]
async fn refresh_cookie(
    state: tauri::State<'_, AccountStore>,
    user_id: i64,
    confirmed: Option<bool>,
) -> Result<bool, String> {
    refresh_client_gate(account_has_open_client(user_id), confirmed.unwrap_or(false))?;
    refresh_account_session(state.inner(), user_id).await?;
    Ok(true)
}

#[tauri::command]
async fn get_robux(state: tauri::State<'_, AccountStore>, user_id: i64) -> Result<i64, String> {
    read_without_refresh(state.inner(), user_id, |cookie| async move { api::roblox::get_robux(&cookie).await })
        .await
}

/// Perfil público (sem cookie).
#[tauri::command]
async fn get_user_info(user_id: i64) -> Result<api::roblox::UserInfo, String> {
    api::roblox::get_user_info(None, user_id).await
}

/// Quanto tempo o cartão de perfil de um amigo vale sem consultar de novo.
const PROFILE_CARD_TTL: std::time::Duration = std::time::Duration::from_secs(10 * 60);
/// Teto do cache: passou disso, esvazia (são só leituras públicas).
const PROFILE_CARD_CACHE_MAX: usize = 500;

/// Cartões já lidos, por usuário. Passar o mouse de novo no mesmo amigo não
/// vai à rede: são quatro leituras por perfil e a lista de amigos é longa.
static PROFILE_CARDS: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashMap<i64, (std::time::Instant, api::roblox::UserProfileCard)>>,
> = std::sync::LazyLock::new(|| std::sync::Mutex::new(std::collections::HashMap::new()));

fn cached_profile_card(
    cache: &std::collections::HashMap<i64, (std::time::Instant, api::roblox::UserProfileCard)>,
    user_id: i64,
    now: std::time::Instant,
) -> Option<api::roblox::UserProfileCard> {
    cache
        .get(&user_id)
        .filter(|(at, _)| now.saturating_duration_since(*at) < PROFILE_CARD_TTL)
        .map(|(_, card)| card.clone())
}

fn store_profile_card(
    cache: &mut std::collections::HashMap<i64, (std::time::Instant, api::roblox::UserProfileCard)>,
    card: api::roblox::UserProfileCard,
    now: std::time::Instant,
) {
    if cache.len() >= PROFILE_CARD_CACHE_MAX {
        cache.clear();
    }
    cache.insert(card.user_id, (now, card));
}

/// Cartão do amigo na aba Friends (contagens e data de criação). Leitura
/// pública sem cookie, com cache por usuário — nunca `run_with_session_retry`.
#[tauri::command]
async fn get_user_profile_card(user_id: i64) -> Result<api::roblox::UserProfileCard, String> {
    let now = std::time::Instant::now();
    if let Some(card) = PROFILE_CARDS.lock().ok().and_then(|c| cached_profile_card(&c, user_id, now)) {
        return Ok(card);
    }
    let card = api::roblox::get_user_profile_card(user_id).await?;
    if let Ok(mut cache) = PROFILE_CARDS.lock() {
        store_profile_card(&mut cache, card.clone(), std::time::Instant::now());
    }
    Ok(card)
}

#[cfg(test)]
mod profile_card_cache_tests {
    use super::*;

    fn card(user_id: i64) -> api::roblox::UserProfileCard {
        api::roblox::UserProfileCard { user_id, created: None, friends: Some(1), followers: None, following: None }
    }

    #[test]
    fn a_fresh_card_is_served_from_the_cache_and_an_old_one_is_not() {
        let mut cache = std::collections::HashMap::new();
        let t0 = std::time::Instant::now();
        store_profile_card(&mut cache, card(5), t0);
        assert_eq!(cached_profile_card(&cache, 5, t0 + std::time::Duration::from_secs(60)), Some(card(5)));
        assert_eq!(cached_profile_card(&cache, 5, t0 + PROFILE_CARD_TTL), None);
        assert_eq!(cached_profile_card(&cache, 6, t0), None);
    }

    #[test]
    fn the_cache_empties_itself_when_it_reaches_the_cap() {
        let mut cache = std::collections::HashMap::new();
        let t0 = std::time::Instant::now();
        for id in 0..PROFILE_CARD_CACHE_MAX as i64 {
            store_profile_card(&mut cache, card(id), t0);
        }
        assert_eq!(cache.len(), PROFILE_CARD_CACHE_MAX);
        store_profile_card(&mut cache, card(-1), t0);
        assert_eq!(cache.len(), 1);
    }
}

/// O id de um nome de usuário (sem cookie).
#[tauri::command]
async fn lookup_user(username: String) -> Result<api::roblox::UserLookupResult, String> {
    api::roblox::get_user_id(None, &username).await
}

// ── ações sociais e de privacidade (renovam no máximo uma vez) ─────────────────

#[tauri::command]
async fn send_friend_request(
    state: tauri::State<'_, AccountStore>,
    user_id: i64,
    target_user_id: i64,
) -> Result<(), String> {
    run_with_session_retry(state.inner(), user_id, |cookie| async move {
        api::roblox::send_friend_request(&cookie, target_user_id).await
    })
    .await
}

#[tauri::command]
async fn block_user(state: tauri::State<'_, AccountStore>, user_id: i64, target_user_id: i64) -> Result<(), String> {
    run_with_session_retry(state.inner(), user_id, |cookie| async move {
        api::roblox::block_user(&cookie, target_user_id).await
    })
    .await
}

#[tauri::command]
async fn unblock_user(state: tauri::State<'_, AccountStore>, user_id: i64, target_user_id: i64) -> Result<(), String> {
    run_with_session_retry(state.inner(), user_id, |cookie| async move {
        api::roblox::unblock_user(&cookie, target_user_id).await
    })
    .await
}

#[tauri::command]
async fn get_blocked_users(
    state: tauri::State<'_, AccountStore>,
    user_id: i64,
) -> Result<Vec<api::roblox::BlockedUser>, String> {
    read_without_refresh(state.inner(), user_id, |cookie| async move {
        api::roblox::get_blocked_users(&cookie).await
    })
    .await
}

/// Desbloqueia todo mundo; devolve quantos.
#[tauri::command]
async fn unblock_all_users(state: tauri::State<'_, AccountStore>, user_id: i64) -> Result<i32, String> {
    run_with_session_retry(state.inner(), user_id, |cookie| async move {
        api::roblox::unblock_all_users(&cookie).await
    })
    .await
}

/// `privacy` é o nível em texto ("0" a "4") que a tela manda.
#[tauri::command]
async fn set_follow_privacy(state: tauri::State<'_, AccountStore>, user_id: i64, privacy: String) -> Result<(), String> {
    run_with_session_retry(state.inner(), user_id, |cookie| {
        let privacy = privacy.clone();
        async move { api::roblox::set_follow_privacy(&cookie, &privacy).await }
    })
    .await
}

#[tauri::command]
async fn get_private_server_invite_privacy(
    state: tauri::State<'_, AccountStore>,
    user_id: i64,
) -> Result<String, String> {
    read_without_refresh(state.inner(), user_id, |cookie| async move {
        api::roblox::get_private_server_invite_privacy(&cookie).await
    })
    .await
}

/// `AllUsers` | `Friends` | `NoOne`.
#[tauri::command]
async fn set_private_server_invite_privacy(
    state: tauri::State<'_, AccountStore>,
    user_id: i64,
    privacy: String,
) -> Result<(), String> {
    run_with_session_retry(state.inner(), user_id, |cookie| {
        let privacy = privacy.clone();
        async move { api::roblox::set_private_server_invite_privacy(&cookie, &privacy).await }
    })
    .await
}

// ── avatar ───────────────────────────────────────────────────────────────────

/// Veste o avatar descrito em `avatar_json`. Devolve os ids que o Roblox não
/// aceitou (itens que a conta não tem).
#[tauri::command]
async fn set_avatar(
    state: tauri::State<'_, AccountStore>,
    user_id: i64,
    avatar_json: serde_json::Value,
) -> Result<Vec<i64>, String> {
    run_with_session_retry(state.inner(), user_id, |cookie| {
        let avatar = avatar_json.clone();
        async move { api::roblox::set_avatar(&cookie, avatar).await }
    })
    .await
}

#[tauri::command]
async fn get_outfits(target_user_id: i64) -> Result<Vec<api::roblox::OutfitInfo>, String> {
    api::roblox::get_outfits(target_user_id).await
}

#[tauri::command]
async fn get_outfit_details(outfit_id: i64) -> Result<serde_json::Value, String> {
    api::roblox::get_outfit_details(outfit_id).await
}

// ── jogos e servidores ───────────────────────────────────────────────────────

/// Detalhes dos places, com o cookie da conta quando ela existe.
#[tauri::command]
async fn get_place_details(
    state: tauri::State<'_, AccountStore>,
    place_ids: Vec<i64>,
    user_id: Option<i64>,
) -> Result<Vec<api::roblox::PlaceDetails>, String> {
    let cookie = optional_cookie(state.inner(), user_id);
    api::roblox::get_place_details(&place_ids, cookie.as_deref()).await
}

/// O cookie que a leitura de uma lista de servidores leva. A lista **pública**
/// funciona sem login (`maybe_account`), então vai sem cookie: pedir o mínimo
/// à Roblox com a conta (21/12/2026). Amigos e VIP precisam da conta.
fn server_list_cookie(server_type: &str, cookie: Option<String>) -> Option<String> {
    if server_type.trim().eq_ignore_ascii_case("Public") {
        None
    } else {
        cookie
    }
}

/// Uma página de servidores públicos (ou de amigos) do place. A pública vai
/// sem cookie; a de amigos usa o da conta. Nada renova a sessão.
#[tauri::command]
async fn get_servers(
    state: tauri::State<'_, AccountStore>,
    place_id: i64,
    server_type: String,
    cursor: Option<String>,
    user_id: Option<i64>,
    sort_order: Option<String>,
    exclude_full: Option<bool>,
) -> Result<api::roblox::ServersResponse, String> {
    let cookie = server_list_cookie(&server_type, optional_cookie(state.inner(), user_id));
    api::roblox::get_servers_page(
        place_id,
        &server_type,
        cursor.as_deref(),
        cookie.as_deref(),
        sort_order.as_deref().unwrap_or("Asc"),
        exclude_full.unwrap_or(false),
    )
    .await
}
/// Os servidores privados deste place que **a conta** pode acessar (uma página),
/// lidos com o cookie dela — a seção "Private servers" da aba Servers.
///
/// **Sem `run_with_session_retry`**: é leitura, e o refresh chama
/// `signoutfromallsessionsandreauthenticate`, que derrubaria as sessões abertas
/// da conta. Cookie vencido vira o erro desta conta, e só dela.
#[tauri::command]
async fn get_private_servers(
    state: tauri::State<'_, AccountStore>,
    user_id: i64,
    place_id: i64,
    cursor: Option<String>,
) -> Result<api::roblox::PrivateServersResponse, String> {
    get_private_servers_inner(state.inner(), user_id, place_id, cursor).await
}

async fn get_private_servers_inner(
    state: &AccountStore,
    user_id: i64,
    place_id: i64,
    cursor: Option<String>,
) -> Result<api::roblox::PrivateServersResponse, String> {
    if place_id <= 0 {
        return Err("That Place ID is not valid".to_string());
    }
    read_without_refresh(state, user_id, |cookie| async move {
        api::roblox::get_private_servers(place_id, cursor.as_deref(), &cookie).await
    })
    .await
}

/// A lista de servidores **na ordem da preferência**, já sem os que não cabem
/// o lote.
///
/// Existe para a aba Servers mostrar exatamente o que o launch escolheria: a
/// ordenação e a paginação do "melhor encaixe" moram no backend, e refazer isso
/// no frontend com uma página de 100 servidores dava resultado diferente.
#[tauri::command]
async fn list_servers_ranked(
    state: tauri::State<'_, AccountStore>,
    place_id: i64,
    user_id: Option<i64>,
    preference: String,
    accounts: Option<usize>,
) -> Result<Vec<api::roblox::ServerData>, String> {
    // Lista pública: sem cookie (`server_list_cookie`). `state`/`user_id`
    // ficam na assinatura porque a tela ainda os manda.
    let _ = (&state, user_id);
    let preference = api::roblox::parse_server_preference(&preference);
    let accounts = accounts.unwrap_or(1).max(1);

    let servers = api::roblox::collect_servers_for(
        place_id,
        None,
        preference,
        accounts,
        api::roblox::BEST_FIT_MAX_PAGES,
    )
    .await?;

    Ok(api::roblox::rank_servers(&servers, preference, accounts)
        .into_iter()
        .cloned()
        .collect())
}

// ---------------------------------------------------------------------------
// Varredura de servidores
// ---------------------------------------------------------------------------
//
// Um jogo grande tem milhares de servidores e a API devolve 100 por página. Com
// um lote de 6 contas, as primeiras páginas podem não ter **nenhum** servidor
// que caiba todo mundo — e esperar a varredura inteira antes de mostrar
// qualquer coisa deixaria a tela vazia por vários segundos.
//
// A varredura roda em background e publica um `server-scan` a cada página, já
// com a lista reordenada: o usuário vê o que existe agora e a lista vai
// melhorando enquanto mais páginas chegam.

/// Páginas por varredura quando o usuário não escolheu nada (100 servidores
/// cada). Cobre a maioria dos jogos sem virar uma enxurrada de requisições.
pub const SCAN_DEFAULT_PAGES: usize = 30;

/// Teto absoluto, mesmo que o usuário peça mais: 50 mil servidores já é mais do
/// que qualquer jogo tem, e uma varredura infinita martelaria a API do Roblox.
pub const SCAN_HARD_MAX_PAGES: usize = 500;

/// Quantas páginas esta varredura pode percorrer.
///
/// `None` (a UI não mandou nada) usa o padrão; zero é erro de chamada e vira o
/// padrão também; acima do teto, o teto.
pub fn scan_page_budget(requested: Option<usize>) -> usize {
    match requested {
        Some(0) | None => SCAN_DEFAULT_PAGES,
        Some(pages) => pages.min(SCAN_HARD_MAX_PAGES),
    }
}
/// Pausa entre páginas, para não tomar 429 da API de servidores.
const SCAN_PAGE_DELAY_MS: u64 = 250;
/// Quantos servidores que cabem o lote bastam para parar de procurar.
const SCAN_ENOUGH_FITTING: usize = 12;
/// Quantos servidores a UI recebe por atualização.
const SCAN_VISIBLE_LIMIT: usize = 150;

/// Geração da varredura em curso. Começar outra (ou parar) invalida a anterior,
/// que percebe a mudança na próxima página e se encerra.
static SERVER_SCAN_GENERATION: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

/// Uma atualização da varredura (evento `server-scan`).
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerScanUpdate {
    pub scan_id: u64,
    pub place_id: i64,
    /// Os melhores servidores encontrados até agora, já ordenados.
    pub servers: Vec<api::roblox::ServerData>,
    /// Quantos servidores foram examinados no total.
    pub scanned: usize,
    /// Quantos deles cabem o lote inteiro.
    pub fitting: usize,
    pub done: bool,
    /// Parou por ter batido o limite de páginas, não por falta de servidores.
    /// A UI oferece aumentar o limite em vez de dizer que acabou.
    pub stopped_at_limit: bool,
    pub error: Option<String>,
}

fn scan_cancelled(scan_id: u64) -> bool {
    SERVER_SCAN_GENERATION.load(std::sync::atomic::Ordering::Relaxed) != scan_id
}

/// Encerra a varredura em curso (troca de jogo, de preferência, ou a aba saiu
/// da tela).
#[tauri::command]
fn stop_server_scan() {
    SERVER_SCAN_GENERATION.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

/// Começa a varrer os servidores de um place em background.
///
/// Devolve o `scanId` da varredura; a UI ignora eventos de outro id (o de uma
/// varredura antiga que ainda estava no ar).
#[tauri::command]
async fn start_server_scan(
    app: tauri::AppHandle,
    state: tauri::State<'_, AccountStore>,
    place_id: i64,
    user_id: Option<i64>,
    preference: String,
    accounts: Option<usize>,
    max_pages: Option<usize>,
) -> Result<u64, String> {
    if place_id <= 0 {
        return Err("Place ID inválido".to_string());
    }
    let budget = scan_page_budget(max_pages);
    // A lista pública vai sem cookie (`server_list_cookie`, 21/12/2026);
    // `state`/`user_id` ficam porque a tela ainda os manda.
    let _ = (&state, user_id);
    let preference = api::roblox::parse_server_preference(&preference);
    let accounts = accounts.unwrap_or(1).max(1);

    let scan_id = SERVER_SCAN_GENERATION.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;

    tauri::async_runtime::spawn(async move {
        let mut all: Vec<api::roblox::ServerData> = Vec::new();
        let mut cursor: Option<String> = None;

        for page in 0..budget {
            if scan_cancelled(scan_id) {
                return;
            }

            let fetched = api::roblox::get_servers_page(
                place_id,
                "Public",
                cursor.as_deref(),
                None,
                preference.sort_order(),
                true,
            )
            .await;

            let (batch, next) = match fetched {
                Ok(page) => (page.data, page.next_page_cursor),
                Err(error) => {
                    // Erro na primeira página é falha; no meio, a varredura
                    // para com o que já achou — melhor uma lista parcial que
                    // uma tela de erro.
                    let _ = app.emit(
                        "server-scan",
                        scan_update(
                            scan_id, place_id, &all, preference, accounts, true, false,
                            Some(error),
                        ),
                    );
                    return;
                }
            };

            extend_unique(&mut all, batch);
            let fitting = count_fitting(&all, accounts);
            let exhausted = next.as_deref().map(|c| c.trim().is_empty()).unwrap_or(true);
            let enough = fitting >= SCAN_ENOUGH_FITTING;
            let hit_limit = page + 1 == budget && !exhausted && !enough;
            let done = exhausted || enough || hit_limit;

            if scan_cancelled(scan_id) {
                return;
            }
            let _ = app.emit(
                "server-scan",
                scan_update(
                    scan_id, place_id, &all, preference, accounts, done, hit_limit, None,
                ),
            );

            if done {
                return;
            }
            cursor = next;
            tokio::time::sleep(std::time::Duration::from_millis(SCAN_PAGE_DELAY_MS)).await;
        }
    });

    Ok(scan_id)
}

/// Junta a página nova **sem repetir servidor**.
///
/// A lista do Roblox se mexe entre uma página e outra (jogador entra, jogador
/// sai), então o mesmo Job ID volta em páginas diferentes — em dados reais, 50
/// repetidos em 400. Isso inflava a contagem de "servidores examinados" e,
/// principalmente, mandava ids repetidos para a UI, onde viravam chaves de
/// lista duplicadas e travavam a reordenação do React.
fn extend_unique(all: &mut Vec<api::roblox::ServerData>, batch: Vec<api::roblox::ServerData>) {
    let seen: std::collections::HashSet<String> = all.iter().map(|s| s.id.clone()).collect();
    let mut seen = seen;
    for server in batch {
        if server.id.trim().is_empty() || !seen.insert(server.id.clone()) {
            continue;
        }
        all.push(server);
    }
}

/// Quantos servidores da lista cabem o lote inteiro.
fn count_fitting(servers: &[api::roblox::ServerData], accounts: usize) -> usize {
    let needed = accounts.max(1) as i32;
    servers
        .iter()
        .filter(|s| s.max_players > 0 && s.playing + needed <= s.max_players)
        .count()
}

/// Monta a atualização com a lista já ordenada e cortada no que a UI mostra.
fn scan_update(
    scan_id: u64,
    place_id: i64,
    all: &[api::roblox::ServerData],
    preference: api::roblox::ServerPreference,
    accounts: usize,
    done: bool,
    stopped_at_limit: bool,
    error: Option<String>,
) -> ServerScanUpdate {
    // Os que cabem o lote vão na frente **antes** do corte: a varredura pode
    // achar milhares de servidores e o recorte não pode ser o que esconde os
    // poucos que servem.
    let ranked = api::roblox::rank_servers(all, preference, accounts);
    let needed = accounts.max(1) as i32;
    let (fits, rest): (Vec<_>, Vec<_>) = ranked
        .into_iter()
        .partition(|s| s.max_players > 0 && s.playing + needed <= s.max_players);
    let servers: Vec<api::roblox::ServerData> = fits
        .into_iter()
        .chain(rest)
        .take(SCAN_VISIBLE_LIMIT)
        .cloned()
        .collect();

    ServerScanUpdate {
        scan_id,
        place_id,
        servers,
        scanned: all.len(),
        fitting: count_fitting(all, accounts),
        done,
        stopped_at_limit,
        error,
    }
}

#[cfg(test)]
mod server_scan_budget_tests {
    use super::*;

    /// "Posso entrar?" por conta (um join com o cookie de cada uma): no máximo
    /// 5 por clique, com 2–3 s sorteados entre elas (21/12/2026).
    #[test]
    fn the_access_check_asks_at_most_5_accounts_with_a_2_to_3_second_pause() {
        let ids: Vec<i64> = (1..=9).collect();
        assert_eq!(place_access_batch(ids), vec![1, 2, 3, 4, 5]);
        assert_eq!(place_access_batch(vec![7, 8]), vec![7, 8]);
        let mut seen = std::collections::HashSet::new();
        for _ in 0..200 {
            let ms = place_access_pause().as_millis() as u64;
            assert!((2_000..=3_000).contains(&ms), "pausa = {ms} ms");
            seen.insert(ms);
        }
        assert!(seen.len() > 1, "a pausa precisa variar");
    }

    /// Pedir o mínimo à Roblox (21/12/2026): a lista **pública** de servidores
    /// funciona sem login, então vai sem cookie. Amigos e VIP precisam da conta.
    #[test]
    fn only_the_public_list_goes_without_the_cookie() {
        assert_eq!(server_list_cookie("Public", Some("c".into())), None);
        assert_eq!(server_list_cookie("public", Some("c".into())), None);
        assert_eq!(server_list_cookie("Friends", Some("c".into())), Some("c".to_string()));
        assert_eq!(server_list_cookie("VIP", Some("c".into())), Some("c".to_string()));
        assert_eq!(server_list_cookie("Friends", None), None);
    }

    /// A varredura e a lista ranqueada só leem a lista pública: nenhuma lê o
    /// cookie da conta.
    #[test]
    fn the_public_scans_never_read_the_account_cookie() {
        let src = include_str!("account_api.rs").replace("\r\n", "\n");
        for name in ["async fn start_server_scan(", "async fn list_servers_ranked("] {
            let start = src.find(name).unwrap_or_else(|| panic!("{name} sumiu"));
            let body = &src[start..];
            let body = &body[..body.find("\n}\n").expect("fim da função")];
            for forbidden in ["optional_cookie", "get_cookie", "read_without_refresh"] {
                assert!(!body.contains(forbidden), "{name} usa {forbidden}");
            }
        }
    }

    #[test]
    fn the_default_budget_is_used_when_nothing_is_asked() {
        assert_eq!(scan_page_budget(None), SCAN_DEFAULT_PAGES);
        // Zero página é erro de chamada, não "não procure nada".
        assert_eq!(scan_page_budget(Some(0)), SCAN_DEFAULT_PAGES);
    }

    #[test]
    fn the_user_can_ask_for_more_pages() {
        assert_eq!(scan_page_budget(Some(1)), 1);
        assert_eq!(scan_page_budget(Some(120)), 120);
    }

    /// Mesmo pedindo mais, há um teto: uma varredura sem fim martelaria a API.
    #[test]
    fn the_budget_is_capped() {
        assert_eq!(scan_page_budget(Some(usize::MAX)), SCAN_HARD_MAX_PAGES);
        assert_eq!(
            scan_page_budget(Some(SCAN_HARD_MAX_PAGES + 1)),
            SCAN_HARD_MAX_PAGES
        );
    }
}


/// Escolhe o cookie de "quem está olhando" para uma chamada de presença sem
/// `viewer_user_id` explícito: prefere uma conta válida com cookie não vazio e
/// cai para qualquer conta com cookie não vazio se nenhuma válida sobrar.
///
/// Ressalva: o `gameId` (job id) que a Roblox devolve para as outras contas
/// passa a depender da privacidade/configuração de amigos de quem foi
/// escolhida como "viewer" — é assim que a API funciona, não uma falha daqui.
fn pick_viewer_cookie(accounts: &[data::accounts::Account]) -> Option<String> {
    pick_viewer(accounts, |_| false).map(|(_, token)| token)
}

/// A conta cujo cookie lê a presença, sem as que `skip` descarta (as que
/// estão esperando depois de 403, `ReadBackoff`): id e cookie.
fn pick_viewer(accounts: &[data::accounts::Account], skip: impl Fn(i64) -> bool) -> Option<(i64, String)> {
    let usable = |acc: &&data::accounts::Account| !acc.security_token.trim().is_empty() && !skip(acc.user_id);
    // primeiro uma válida com cookie; sem nenhuma, qualquer uma com cookie
    let chosen = match accounts.iter().filter(usable).find(|acc| acc.valid) {
        Some(valid) => Some(valid),
        None => accounts.iter().find(usable),
    };
    chosen.map(|acc| (acc.user_id, acc.security_token.clone()))
}

/// Presença de vários usuários, como a API devolve.
type PresenceList = Vec<api::roblox::UserPresence>;

/// Presença dos usuários pedidos, com o cookie de uma conta quando possível —
/// sem cookie a Roblox devolve a versão degradada, sem `gameId`, e a lista
/// perde as bolinhas In Game/Online precisas (`src/store.tsx`).
///
/// **Nunca** usa `run_with_session_retry` aqui: é leitura, e o refresh chama
/// `signoutfromallsessionsandreauthenticate`, que derrubaria as sessões
/// abertas da conta escolhida só para colorir bolinhas de presença.
///
/// **Fallback obrigatório:** se a chamada autenticada falhar (cookie morto,
/// rede, o que for), repete sem cookie em vez de propagar o erro — uma única
/// conta com sessão inválida não pode apagar a presença de todo mundo.
///
/// **Exceção: rate limit (429).** Um 429 na chamada autenticada é propagado
/// **com o `Retry-After`** em vez de cair no anônimo: o limite é por IP, o
/// anônimo tomaria 429 igual, e um sucesso anônimo aqui zeraria o backoff da
/// espera da aba Seguir ("Wait until they're in a game") — ela nunca
/// desaceleraria sob rate limiting. Continua só leitura, sem refresh de sessão.
async fn presence_with_viewer_cookie(
    state: &AccountStore,
    user_ids: &[i64],
    viewer_user_id: Option<i64>,
    backoff: &ReadBackoff) -> Result<PresenceList, String> {
    // A conta pedida pela tela vale sempre; a escolhida pelo app pula a que
    // está esperando depois de 403 (ideia 5): sem isso, a leitura de fundo
    // repetia o 403 dela a cada volta da presença.
    let named = viewer_user_id
        .and_then(|id| get_cookie(state, id).ok().map(|token| (id, token)))
        .filter(|(_, token)| !token.trim().is_empty());
    let auto_picked = named.is_none();
    let viewer = named.or_else(|| {
        let now = std::time::Instant::now();
        state.get_all().ok().and_then(|accounts| pick_viewer(&accounts, |id| backoff.waiting(id, now)))
    });

    if let Some((viewer_id, token)) = viewer {
        match api::roblox::get_presence_as(Some(&token), user_ids).await {
            Ok(presences) => {
                backoff.note_answered(viewer_id);
                return Ok(presences);
            }
            // 429: propaga (leva o Retry-After); não mascara com o anônimo.
            Err(err) if is_presence_rate_limited(&err) => return Err(err),
            // 403 na conta escolhida pelo app: ela espera; esta volta segue no anônimo.
            Err(err) if auto_picked && is_presence_refused(&err) => {
                backoff.note_refused(viewer_id, std::time::Instant::now());
            }
            // Cookie morto, rede, 5xx, ilegível: cai para o anônimo.
            Err(_) => {}
        }
    }

    api::roblox::get_presence(user_ids).await
}

/// Presença "em jogo" (`userPresenceType` 2): a conta está jogando, onde
/// quer que seja — pelo site, no celular, em outro PC.
fn presence_means_in_use(presence_type: i32) -> bool {
    presence_type == 2
}

/// Conta em jogo fora do app também está em uso: o "usado há" anda (de 10 em
/// 10 min no máximo). Pedido do dono, 25/10/2026.
fn mark_in_game_accounts_used(state: &AccountStore, presences: &[api::roblox::UserPresence]) -> Vec<i64> {
    presences
        .iter()
        .filter(|p| presence_means_in_use(p.user_presence_type))
        .filter(|p| state.mark_used_if_stale(p.user_id, IN_USE_MARK_EVERY).unwrap_or(false))
        .map(|p| p.user_id)
        .collect()
}

/// Avisa a tela que o "usado há" da conta andou (evento `account-used`).
fn emit_account_used(app: &tauri::AppHandle, user_id: i64) {
    let _ = app.emit("account-used", serde_json::json!({ "userId": user_id }));
}

/// Erro de presença que é rate limit (429). O formato vem de
/// `social_presence::get_presence_as` ("Failed to get presence (status 429...)").
fn is_presence_rate_limited(err: &str) -> bool {
    err.contains("status 429")
}

/// Erro de presença que é recusa (403) da conta usada para ler.
fn is_presence_refused(err: &str) -> bool {
    err.contains("status 403")
}

#[tauri::command]
async fn get_presence(
    app: tauri::AppHandle,
    state: tauri::State<'_, AccountStore>,
    user_ids: Vec<i64>,
    viewer_user_id: Option<i64>) -> Result<PresenceList, String> {
    let presences = presence_with_viewer_cookie(state.inner(), &user_ids, viewer_user_id, &READ_BACKOFF).await?;
    for used in mark_in_game_accounts_used(state.inner(), &presences) {
        emit_account_used(&app, used);
    }
    Ok(presences)
}

/// Onde uma conta está jogando agora, para o Auto Rejoin não tirá-la de lá.
#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all(serialize = "camelCase"))]
struct AccountGameLocation {
    user_id: i64,
    in_game: bool,
    /// Place do jogo (`rootPlaceId` quando existe: e o que a tela usa).
    place_id: Option<i64>,
    /// Job id do servidor. **So vem com o cookie da propria conta** — sem ele a
    /// API do Roblox omite o campo.
    job_id: Option<String>,
}

/// Descobre o place e o servidor de uma conta que ja esta em jogo.
///
/// Serve para ligar o Botting Mode numa conta que o usuario lancou por fora:
/// sem saber onde ela esta, o primeiro ciclo a relancaria no place da sessao e
/// a tiraria do servidor em que estava.
///
/// **Sem `run_with_session_retry`** de proposito: e leitura, e o refresh chama
/// `signoutfromallsessionsandreauthenticate`, que derruba justamente o cliente
/// aberto que se quer preservar.
#[tauri::command]
async fn get_account_game_location(
    state: tauri::State<'_, AccountStore>,
    user_id: i64,
) -> Result<AccountGameLocation, String> {
    get_account_game_location_inner(state.inner(), user_id).await
}

/// O miolo, sem o `State` do Tauri, para o teste poder chamar.
async fn get_account_game_location_inner(
    state: &AccountStore,
    user_id: i64,
) -> Result<AccountGameLocation, String> {
    let presences = read_without_refresh(state, user_id, |cookie| async move {
        api::roblox::get_presence_as(Some(&cookie), &[user_id]).await
    })
    .await?;

    let found = presences.into_iter().find(|p| p.user_id == user_id);
    let Some(presence) = found else {
        return Ok(AccountGameLocation {
            user_id,
            in_game: false,
            place_id: None,
            job_id: None,
        });
    };

    // 2 = InGame na API de presenca do Roblox.
    let in_game = presence.user_presence_type == 2;
    Ok(AccountGameLocation {
        user_id,
        in_game,
        place_id: if in_game {
            presence.root_place_id.or(presence.place_id)
        } else {
            None
        },
        job_id: if in_game {
            presence.game_id.filter(|j| !j.is_empty())
        } else {
            None
        },
    })
}

// ── Amigos online ─────────────────────────────────────────────────────────────

/// Uma conta e os amigos online dela. `error` preenchido substitui a lista
/// daquela conta **sem** derrubar as outras entradas do lote.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct AccountFriends {
    user_id: i64,
    friends: Vec<api::roblox::OnlineFriend>,
    error: Option<String>,
}

/// Payload do evento `friends-online-progress`.
///
/// Além da contagem, leva a entrada da conta que acabou de voltar (`entry`):
/// é o que deixa a aba Friends mostrar cada conta na hora, sem esperar o lote
/// inteiro. O `request_id` é o que a tela mandou no comando — com ele ela
/// descarta os eventos de uma consulta anterior que ainda esteja rodando.
#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct FriendsOnlineProgress {
    done: usize,
    total: usize,
    request_id: Option<u64>,
    entry: Option<AccountFriends>,
}

/// Espaçamento mínimo entre contas no lote (era 350 ms). O rate limit da API
/// de amigos é por conta **e** por IP, e todas as contas saem do mesmo IP —
/// muitas leituras seguidas do mesmo IP ajudam o Roblox a ligar as contas.
const FRIENDS_ONLINE_DELAY_MS: u64 = 2_000;
/// Sorteio somado à pausa (0..=1 s): a rodada não sai num ritmo fixo.
const FRIENDS_ONLINE_JITTER_MS: u64 = 1_000;

/// Pausa entre duas contas: o pedido (ou o padrão), nunca abaixo de 2 s, mais
/// `roll` reduzido a 0..=1 s. `Some(0)` desliga a pausa (testes).
fn friends_pause_ms(delay_ms: Option<u64>, roll: u64) -> u64 {
    match delay_ms {
        Some(0) => 0,
        requested => {
            requested.unwrap_or(FRIENDS_ONLINE_DELAY_MS).max(FRIENDS_ONLINE_DELAY_MS)
                + roll % (FRIENDS_ONLINE_JITTER_MS + 1)
        }
    }
}

/// Número sorteado para `friends_pause_ms` (sem RNG do SO, pausa sem sorteio).
fn friends_pause_roll() -> u64 {
    let mut bytes = [0u8; 8];
    let _ = getrandom::fill(&mut bytes);
    u64::from_le_bytes(bytes)
}

/// Amigos online de uma conta, ordenados (quem dá para entrar primeiro).
///
/// Usa `get_cookie` direto e **nunca** `run_with_session_retry`: o refresh dele
/// chama `signoutfromallsessionsandreauthenticate`, que derruba as sessões
/// abertas da conta — caro demais para uma leitura.
#[tauri::command]
async fn get_online_friends(
    state: tauri::State<'_, AccountStore>,
    user_id: i64,
) -> Result<Vec<api::roblox::OnlineFriend>, String> {
    let cookie = get_cookie(state.inner(), user_id)?;
    api::roblox::get_online_friends(&cookie, user_id).await
}

/// Percorre as contas **em sequência**, com pausa entre elas, e isola o erro de
/// cada uma na sua própria entrada. `on_progress` recebe `(feitas, total,
/// entrada)`: a entrada é a da conta que acabou de voltar (`None` só no zero
/// inicial).
///
/// Separado do comando Tauri para poder ser testado sem `AppHandle`.
async fn collect_online_friends<F>(
    store: &AccountStore,
    user_ids: Vec<i64>,
    delay_ms: Option<u64>,
    mut on_progress: F,
) -> Vec<AccountFriends>
where
    F: FnMut(usize, usize, Option<&AccountFriends>),
{
    let ids = dedupe_friend_ids(user_ids);
    let total = ids.len();
    let mut results: Vec<AccountFriends> = Vec::with_capacity(total);

    on_progress(0, total, None);
    for (index, &user_id) in ids.iter().enumerate() {
        let entry = match get_cookie(store, user_id) {
            Ok(cookie) => match api::roblox::get_online_friends(&cookie, user_id).await {
                Ok(friends) => AccountFriends { user_id, friends, error: None },
                Err(error) => {
                    AccountFriends { user_id, friends: Vec::new(), error: Some(error) }
                }
            },
            Err(error) => AccountFriends { user_id, friends: Vec::new(), error: Some(error) },
        };
        on_progress(index + 1, total, Some(&entry));
        results.push(entry);

        // Uma pausa sorteada (2–3 s) entre contas, nunca depois da última.
        let pause = friends_pause_ms(delay_ms, friends_pause_roll());
        if index + 1 < total && pause > 0 {
            tokio::time::sleep(std::time::Duration::from_millis(pause)).await;
        }
    }

    results
}

/// Amigos online de várias contas, uma chamada por conta. Emite
/// `friends-online-progress` com `{ done, total, requestId, entry }` a cada
/// conta concluída — a tela desenha a conta na hora — e ainda devolve o lote
/// inteiro no fim, que é a versão final da lista.
#[tauri::command]
async fn get_online_friends_for_accounts(
    app: tauri::AppHandle,
    state: tauri::State<'_, AccountStore>,
    user_ids: Vec<i64>,
    delay_ms: Option<u64>,
    request_id: Option<u64>,
) -> Result<Vec<AccountFriends>, String> {
    let results = collect_online_friends(state.inner(), user_ids, delay_ms, |done, total, entry| {
        let _ = app.emit(
            "friends-online-progress",
            FriendsOnlineProgress { done, total, request_id, entry: entry.cloned() },
        );
    })
    .await;

    Ok(results)
}

// ---------------------------------------------------------------------------
// Escolha de servidor e região
// ---------------------------------------------------------------------------

/// Template de exibição da região. Configurável porque o usuário pode querer
/// só o país, ou o IP cru.
fn server_region_template(settings: &SettingsStore) -> String {
    settings
        .get("General", "ServerRegionFormat")
        .ok()
        .flatten()
        .filter(|template| !template.trim().is_empty())
        .unwrap_or_else(|| "<city>, <countryCode>".to_string())
}

/// Acesso de uma conta a um servidor, para a aba Servidores.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct AccountAccess {
    user_id: i64,
    /// Recusada por falta de permissão (o erro 524 do cliente).
    denied: bool,
    /// Outro motivo de não dar para saber (servidor cheio, rede, cookie).
    error: Option<String>,
}

/// Contas por clique no "posso entrar?" (21/12/2026: pedir o mínimo à
/// Roblox). A tela manda no máximo isto; o corte aqui é a garantia.
const PLACE_ACCESS_MAX_PER_CLICK: usize = 5;

/// As contas que este clique pergunta: as primeiras [`PLACE_ACCESS_MAX_PER_CLICK`].
fn place_access_batch(mut user_ids: Vec<i64>) -> Vec<i64> {
    user_ids.truncate(PLACE_ACCESS_MAX_PER_CLICK);
    user_ids
}

/// Pausa entre uma conta e a próxima: 2–3 s sorteados.
fn place_access_pause() -> std::time::Duration {
    let span = crate::data::random_timing::Span::new(2_000, Some(3_000));
    std::time::Duration::from_millis(span.pick())
}

/// Pergunta, **uma conta por vez** e com 2–3 s entre elas, se cada conta
/// pode entrar em `job_id`. Permissão costuma ser do place (regra de acesso
/// do jogo, teleporte, VC) e não do servidor, então um servidor responde pela
/// lista inteira — é o que deixa barato perguntar por todas as contas, em vez
/// de só pela primeira como a verificação das regiões faz.
/// No máximo [`PLACE_ACCESS_MAX_PER_CLICK`] contas por chamada.
#[tauri::command]
async fn check_place_access(
    state: tauri::State<'_, AccountStore>,
    user_ids: Vec<i64>,
    place_id: i64,
    job_id: String,
) -> Result<Vec<AccountAccess>, String> {
    let user_ids = place_access_batch(user_ids);
    let mut out = Vec::with_capacity(user_ids.len());
    for (index, user_id) in user_ids.into_iter().enumerate() {
        if index > 0 {
            tokio::time::sleep(place_access_pause()).await;
        }
        let access = match get_cookie(state.inner(), user_id) {
            Err(error) => AccountAccess { user_id, denied: false, error: Some(error) },
            Ok(cookie) => match api::roblox::join_access(&cookie, place_id, &job_id).await {
                Ok(()) => AccountAccess { user_id, denied: false, error: None },
                Err(refusal) => AccountAccess {
                    user_id,
                    denied: refusal.denied(),
                    error: Some(refusal.message),
                },
            },
        };
        out.push(access);
    }
    Ok(out)
}

/// Região de vários servidores de um place, uma chamada de join por servidor.
///
/// Emite `server-region-progress` com `{ done, total }`. Sequencial e com pausa
/// de propósito: o `join-game-instance` é o mesmo endpoint que o cliente usa
/// para entrar no jogo, e disparar em rajada toma 429.
///
/// Usa `get_cookie` direto e **nunca** `run_with_session_retry`: o refresh dele
/// derruba as sessões abertas da conta.
#[tauri::command]
async fn get_server_regions(
    app: tauri::AppHandle,
    state: tauri::State<'_, AccountStore>,
    settings: tauri::State<'_, SettingsStore>,
    user_id: i64,
    place_id: i64,
    job_ids: Vec<String>,
) -> Result<Vec<api::roblox::ServerRegion>, String> {
    let cookie = get_cookie(state.inner(), user_id)?;
    let template = server_region_template(settings.inner());

    let results = api::roblox::resolve_server_regions(
        &cookie,
        place_id,
        &job_ids,
        &template,
        api::roblox::REGION_LOOKUP_DELAY_MS,
        |done, total| {
            let _ = app.emit(
                "server-region-progress",
                api::roblox::ServerRegionProgress { done, total },
            );
        },
    )
    .await;

    Ok(results)
}

/// Escolhe o servidor do lote conforme a preferência (`random` | `emptiest` |
/// `fullest`) e, opcionalmente, um país (`BR`).
///
/// Resolvido **uma vez** para o lote inteiro: a UI passa o Job ID devolvido
/// para o launch, e todas as contas entram no mesmo servidor.
#[tauri::command]
async fn pick_server(
    app: tauri::AppHandle,
    state: tauri::State<'_, AccountStore>,
    settings: tauri::State<'_, SettingsStore>,
    user_id: i64,
    place_id: i64,
    preference: String,
    accounts: Option<usize>,
    country_code: Option<String>,
    max_lookups: Option<usize>,
) -> Result<api::roblox::PickedServer, String> {
    let cookie = get_cookie(state.inner(), user_id)?;
    let template = server_region_template(settings.inner());

    // No Console: a escolha do servidor roda ANTES do launch e pode levar
    // segundos (várias páginas de servidores; com filtro de região, uma
    // consulta por servidor). Sem esta linha o tempo entre o clique e o
    // "Iniciando launch" não aparecia em lugar nenhum (relato do dono, 15/10).
    emit_launch_log(&app, user_id, "info", "server", log_msg!("Picking a server ({{preference}})...", preference = preference.clone()));
    let started = std::time::Instant::now();
    let result = api::roblox::pick_server(
        &cookie,
        place_id,
        api::roblox::parse_server_preference(&preference),
        accounts.unwrap_or(1),
        country_code.as_deref().unwrap_or(""),
        &template,
        max_lookups.unwrap_or(api::roblox::REGION_LOOKUP_MAX),
    )
    .await;
    let secs = started.elapsed().as_secs_f32();
    match &result {
        Ok(picked) => emit_launch_log(
            &app,
            user_id,
            "info",
            "server",
            log_msg!("Server picked in {{seconds}} s: {{job}}", seconds = format!("{secs:.1}"), job = picked.job_id.clone()),
        ),
        Err(e) => emit_launch_log(
            &app,
            user_id,
            "warn",
            "server",
            log_msg!("Could not pick a server in {{seconds}} s: {{error}}", seconds = format!("{secs:.1}"), error = e.to_string()),
        ),
    }
    result
}

/// Entra num servidor específico (join pela API, como o cliente faz).
#[tauri::command]
async fn join_game_instance(
    state: tauri::State<'_, AccountStore>,
    user_id: i64,
    place_id: i64,
    game_id: String,
    is_teleport: bool,
) -> Result<serde_json::Value, String> {
    run_with_session_retry(state.inner(), user_id, |cookie| {
        let game_id = game_id.clone();
        async move { api::roblox::join_game_instance(&cookie, place_id, &game_id, is_teleport).await }
    })
    .await
}

#[tauri::command]
async fn join_game(state: tauri::State<'_, AccountStore>, user_id: i64, place_id: i64) -> Result<serde_json::Value, String> {
    run_with_session_retry(state.inner(), user_id, |cookie| async move {
        api::roblox::join_game(&cookie, place_id).await
    })
    .await
}

/// Busca de jogos; o cookie da conta escolhida, lido aqui pelo id, só
/// personaliza o resultado (a tela não manda cookie nenhum).
#[tauri::command]
async fn search_games(
    state: tauri::State<'_, AccountStore>,
    user_id: Option<i64>,
    keyword: String,
    start: i32,
) -> Result<serde_json::Value, String> {
    let cookie = optional_saved_cookie(state.inner(), user_id);
    api::roblox::search_games(cookie.as_deref(), &keyword, start).await
}

#[tauri::command]
async fn get_universe_places(
    state: tauri::State<'_, AccountStore>,
    universe_id: i64,
    user_id: Option<i64>,
) -> Result<Vec<api::roblox::UniversePlace>, String> {
    let cookie = optional_cookie(state.inner(), user_id);
    api::roblox::get_universe_places(universe_id, cookie.as_deref()).await
}

/// O código de acesso de um link de servidor privado (precisa da conta). É
/// **leitura**: nunca renova a sessão — o refresh derrubaria os clientes abertos
/// da conta (fiscalização v3, F-20).
#[tauri::command]
async fn parse_private_server_link_code(
    state: tauri::State<'_, AccountStore>,
    user_id: i64,
    place_id: i64,
    link_code: String,
) -> Result<String, String> {
    read_without_refresh(state.inner(), user_id, |cookie| async move {
        api::roblox::parse_private_server_link_code(&cookie, place_id, &link_code).await
    })
    .await
}

// ── imagens e catálogo (públicos) ────────────────────────────────────────────

#[tauri::command]
async fn batch_thumbnails(
    requests: Vec<api::roblox::ThumbnailRequest>,
) -> Result<Vec<api::roblox::ThumbnailResponse>, String> {
    api::roblox::batch_thumbnails(requests).await
}

#[tauri::command]
async fn get_avatar_headshots(user_ids: Vec<i64>, size: String) -> Result<Vec<api::roblox::ThumbnailResponse>, String> {
    api::roblox::get_avatar_headshots(&user_ids, &size).await
}

#[tauri::command]
async fn get_asset_thumbnails(
    state: tauri::State<'_, AccountStore>,
    asset_ids: Vec<i64>,
    size: String,
    user_id: Option<i64>,
) -> Result<Vec<api::roblox::ThumbnailResponse>, String> {
    let cookie = optional_cookie(state.inner(), user_id);
    api::roblox::get_asset_thumbnails(&asset_ids, &size, cookie.as_deref()).await
}

#[tauri::command]
async fn get_asset_details(
    state: tauri::State<'_, AccountStore>,
    asset_id: i64,
    user_id: Option<i64>,
) -> Result<api::roblox::AssetDetails, String> {
    let cookie = optional_cookie(state.inner(), user_id);
    api::roblox::get_asset_details(asset_id, cookie.as_deref()).await
}

/// Compra um produto pelo preço e vendedor **que a tela mostrou**: se o
/// Roblox disser outro preço ou outro vendedor, a compra não acontece.
#[tauri::command]
async fn purchase_product(
    state: tauri::State<'_, AccountStore>,
    user_id: i64,
    product_id: i64,
    expected_price: i64,
    expected_seller_id: i64,
) -> Result<api::roblox::PurchaseResult, String> {
    run_with_session_retry(state.inner(), user_id, |cookie| async move {
        api::roblox::purchase_product(&cookie, product_id, expected_price, expected_seller_id).await
    })
    .await
}

// ── Troca em massa (Actions › "Change password / email...") ───────────────────
// PRO desde 13/11/2026 (`ProFeature::BatchActions`): o que só o lote usa
// (`begin_bulk_credentials`, a senha aleatória) compila só com a feature `pro`.
// A troca de **uma** conta (`change_password`, `change_email`) é grátis e não
// mudou: o lote chama os mesmos comandos, conta por conta.

// ── credenciais e perfil de uma conta (grátis) ────────────────────────────────

/// O Roblox trocou a senha, mas ela não pôde ser gravada: volta como código +
/// detalhe (`password-saved-failed:<erro>`), e a tela monta a frase traduzida
/// (`credentialErrorText`, B18 D8). A frase manda guardar a senha nova: é ela
/// que vale no Roblox agora.
fn password_saved_failed_error(detail: &str) -> String {
    format!("password-saved-failed:{detail}")
}

/// A mesma coisa para a senha **aleatória**, que ninguém digitou: o código leva
/// a senha para a tela mostrar (`random-password-saved-failed:<senha>:<erro>`;
/// a senha gerada nunca tem `:`). Vai só para a tela de quem pediu a troca.
#[allow(dead_code)]
fn random_password_saved_failed_error(password: &str, detail: &str) -> String {
    format!("random-password-saved-failed:{password}:{detail}")
}

/// Troca a senha de **uma** conta no Roblox (Account Utilities).
///
/// Só depois de o Roblox confirmar a nova senha é guardada, por
/// `persist_password_update` (a anterior vai para o histórico). Recusa: nada
/// é gravado. Decisão D2: a senha confirmada é gravada **antes** do cookie
/// novo; se o cookie não puder ser gravado, é só aviso — a senha nunca se
/// perde por causa dele.
#[tauri::command]
async fn change_password(
    state: tauri::State<'_, AccountStore>,
    user_id: i64,
    current_password: String,
    new_password: String,
    use_saved_password: Option<bool>,
) -> Result<(), String> {
    let store = state.inner();
    let current_password = current_password_for(store, user_id, &current_password, use_saved_password)?;
    let rotated = run_with_session_retry(store, user_id, |cookie| {
        let current_password = current_password.clone();
        let new_password = new_password.clone();
        async move { api::auth::change_password(&cookie, &current_password, &new_password).await }
    })
    .await?;

    // O cookie novo vai **mesmo se** a senha não gravou: com o disco falhando
    // os dois ficam pendentes em memória (`commit_locked`) e o vigia grava;
    // antes o `?` saía antes do cookie e o app ficava sem os dois.
    let saved = persist_password_update(store, user_id, &new_password);
    if let Some(cookie) = rotated {
        if let Err(e) = persist_cookie_update(store, user_id, &cookie) {
            eprintln!("The new session of account {user_id} could not be saved: {e}");
        }
    }
    saved.map_err(|e| password_saved_failed_error(&e))
}

/// Troca o e-mail da conta no Roblox. Pede a senha **atual** (a digitada, ou a
/// guardada com `use_saved_password`) e nunca mexe na senha guardada.
#[tauri::command]
async fn change_email(
    state: tauri::State<'_, AccountStore>,
    user_id: i64,
    password: String,
    new_email: String,
    use_saved_password: Option<bool>,
) -> Result<(), String> {
    let password = current_password_for(state.inner(), user_id, &password, use_saved_password)?;
    run_with_session_retry(state.inner(), user_id, |cookie| {
        let password = password.clone();
        let new_email = new_email.clone();
        async move { api::auth::change_email(&cookie, &password, &new_email).await }
    })
    .await
}

#[tauri::command]
async fn set_display_name(state: tauri::State<'_, AccountStore>, user_id: i64, display_name: String) -> Result<(), String> {
    run_with_session_retry(state.inner(), user_id, |cookie| {
        let display_name = display_name.clone();
        async move { api::auth::set_display_name(&cookie, user_id, &display_name).await }
    })
    .await
}

/// Grava o "About" e devolve o texto que o Roblox guardou (filtrado).
#[tauri::command]
async fn set_profile_description(
    state: tauri::State<'_, AccountStore>,
    user_id: i64,
    description: String,
) -> Result<String, String> {
    run_with_session_retry(state.inner(), user_id, |cookie| {
        let description = description.clone();
        async move { api::auth::set_description(&cookie, &description).await }
    })
    .await
}

/// Aprova um Quick Login de outro aparelho: digita o código mostrado lá.
#[tauri::command]
async fn quick_login_enter_code(
    state: tauri::State<'_, AccountStore>,
    user_id: i64,
    code: String,
) -> Result<serde_json::Value, String> {
    run_with_session_retry(state.inner(), user_id, |cookie| {
        let code = code.clone();
        async move { api::auth::quick_login_enter_code(&cookie, &code).await }
    })
    .await
}

/// Confirma o Quick Login aprovado.
#[tauri::command]
async fn quick_login_validate_code(state: tauri::State<'_, AccountStore>, user_id: i64, code: String) -> Result<(), String> {
    run_with_session_retry(state.inner(), user_id, |cookie| {
        let code = code.clone();
        async move { api::auth::quick_login_validate_code(&cookie, &code).await }
    })
    .await
}

/// Decisões da reescrita do B01 (spec, "Decisões (17/11/2026)") nos comandos
/// por conta.
#[cfg(test)]
mod b01_decision_tests {
    use super::*;

    /// O arquivo sem os módulos de teste (há um no meio da produção).
    fn production() -> String {
        let src = include_str!("account_api.rs").replace("\r\n", "\n");
        let mut pieces = src.split("\n#[cfg(test)]\nmod ");
        let mut out = pieces.next().unwrap().to_string();
        for piece in pieces {
            if let Some(end) = piece.find("\n}\n") {
                out.push_str(&piece[end + 3..]);
            }
        }
        out
    }

    fn body_of(src: &str, signature: &str) -> String {
        let start = src.find(signature).unwrap_or_else(|| panic!("{signature} not found"));
        let rest = &src[start..];
        rest[..rest.find("\n}\n").map(|end| end + 3).unwrap_or(rest.len())].to_string()
    }

    /// B18 D8: a falha ao gravar a senha que o Roblox já trocou volta como
    /// código + detalhe, para a tela traduzir a frase (antes ia crua, em
    /// inglês). A frase inteira não pode voltar ao Rust.
    #[test]
    fn d8_password_saved_failed_is_a_code_the_screen_translates() {
        assert_eq!(password_saved_failed_error("disk full"), "password-saved-failed:disk full");
        let body = body_of(&production(), "async fn change_password(");
        assert!(body.contains("password_saved_failed_error("), "{body}");
        assert!(!production().contains("could not save the new one"));
    }

    /// D2: depois de o Roblox confirmar a troca, a senha nova é gravada antes
    /// do cookie novo, e uma falha ao gravar o cookie não desfaz nem esconde a
    /// senha (antes o `?` do cookie saía antes de gravar a senha).
    #[test]
    fn d2_the_confirmed_password_is_saved_before_the_rotated_cookie() {
        let src = production();
        let mut checked = 0;
        for signature in ["async fn change_password(", "async fn change_password_random_in("] {
            if src.find(signature).is_none() {
                continue;
            }
            checked += 1;
            let body = body_of(&src, signature);
            let password = body.find("persist_password_update(").expect("saves the password");
            let cookie = body.find("persist_cookie_update(").expect("saves the cookie");
            assert!(password < cookie, "{signature}: password first\n{body}");
            let cookie_line = body[cookie..].lines().next().unwrap();
            assert!(!cookie_line.trim_end().ends_with("?;"), "{signature}: a cookie failure must not abort: {cookie_line}");
        }
        assert!(checked >= 1);
    }

    /// D4: os ajudantes que gravam uma conta mudam a guardada dentro do lock
    /// (`update_with`), nunca "ler a lista, mudar a cópia, gravar o registro".
    #[test]
    fn d4_the_account_helpers_change_the_stored_record_under_the_lock() {
        let src = production();
        let mut checked = 0;
        for signature in [
            "fn mark_refresh_attempt(",
            "fn persist_cookie_update(",
            "fn persist_password_update(",
            "async fn change_password_random_in(",
        ] {
            if src.find(signature).is_none() {
                continue;
            }
            checked += 1;
            let body = body_of(&src, signature);
            assert!(body.contains("update_with("), "{signature}\n{body}");
            assert!(!body.contains(".update(account") && !body.contains(".get_all()"), "{signature}\n{body}");
        }
        assert!(checked >= 3);
    }

    /// D4, pelo comportamento: um cookie girado entre a leitura e a gravação
    /// não é desfeito pela senha confirmada.
    #[test]
    fn d4_a_cookie_rotated_meanwhile_survives_the_password_write() {
        let dir = std::env::temp_dir().join(format!(
            "ram-b01-d4-api-{}",
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos())
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let store = AccountStore::new(dir.join("AccountData.json"));
        let mut account = data::accounts::Account::new("OLD".into(), "alt".into(), 41);
        account.replace_password("old-pw");
        store.add(account).unwrap();
        assert!(store.replace_token_if(41, "OLD", "ROTATED").unwrap());
        persist_password_update(&store, 41, "new-pw").unwrap();
        let saved = get_account(&store, 41).unwrap();
        assert_eq!(saved.security_token, "ROTATED");
        assert_eq!(saved.password, "new-pw");
        assert_eq!(saved.password_history, vec!["old-pw".to_string()]);
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[cfg(test)]
mod account_api_tests {
    use super::*;

    fn temp_store(tag: &str) -> AccountStore {
        crypto::init();
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::SystemTime::UNIX_EPOCH)
            .unwrap_or(std::time::Duration::ZERO)
            .as_nanos();
        AccountStore::new(std::env::temp_dir().join(format!("ram-apitests-{tag}-{nanos}.json")))
    }

    fn account(user_id: i64, token: &str) -> crate::data::accounts::Account {
        crate::data::accounts::Account::new(token.to_string(), format!("user{user_id}"), user_id)
    }

    // ---- is_auth_session_error ----------------------------------------------

    #[test]
    fn is_auth_session_error_matches_every_known_signal() {
        for message in [
            "Request failed with status 401",
            "[401 Unauthorized] body",
            "Unauthorized",
            "User is not authenticated",
            "not authenticated",
            "Invalid cookie",
            "Authorization has been denied for this request",
            "{\"errors\":[{\"code\":9002}]}",
            "error code 9002",
        ] {
            assert!(is_auth_session_error(message), "should match: {message}");
        }
    }

    /// Só "em jogo" conta como uso; online no site ou offline, não.
    #[test]
    fn only_in_game_presence_counts_as_use() {
        assert!(presence_means_in_use(2));
        assert!(!presence_means_in_use(0));
        assert!(!presence_means_in_use(1));
        assert!(!presence_means_in_use(3));
    }

    #[test]
    fn is_auth_session_error_is_case_insensitive() {
        assert!(is_auth_session_error("STATUS 401"));
        assert!(is_auth_session_error("UNAUTHORIZED"));
        assert!(is_auth_session_error("Invalid Cookie"));
    }

    #[test]
    fn is_auth_session_error_ignores_unrelated_failures() {
        // Regression guard: a false positive here triggers a session refresh,
        // which signs the account out of every running client.
        for message in [
            "",
            "network timeout",
            "Failed to send friend request (status 429): too many requests",
            "status 403 Token Validation Failed",
            "User is moderated",
            "status 500",
        ] {
            assert!(!is_auth_session_error(message), "should not match: {message}");
        }
    }

    #[test]
    fn a_playing_account_is_only_signed_out_after_a_second_yes() {
        // Cliente aberto sem confirmação: pergunta (erro que a tela reconhece).
        let asked = refresh_client_gate(true, false).unwrap_err();
        assert!(asked.contains("has a client open"), "{asked}");
        assert!(!is_auth_session_error(&asked), "it must not look like a dead session");
        // Já confirmou, ou não há cliente: segue.
        assert!(refresh_client_gate(true, true).is_ok());
        assert!(refresh_client_gate(false, false).is_ok());
        assert!(refresh_client_gate(false, true).is_ok());
    }

    #[test]
    fn the_explicit_sign_out_checks_for_an_open_client_before_renewing() {
        let src = include_str!("account_api.rs");
        let prod = &src[..src.find("#[cfg(test)]").unwrap()];
        let command = &prod[prod.find("async fn refresh_cookie(").unwrap()..];
        let command = &command[..command.find("Ok(true)").unwrap()];
        let gate = command.find("refresh_client_gate(account_has_open_client(user_id)").expect("the gate");
        let renew = command.find("refresh_account_session(").expect("the renewal");
        assert!(gate < renew, "ask first, renew after");
    }

    #[test]
    fn session_relogin_error_is_the_message_the_ui_shows() {
        assert_eq!(
            session_relogin_error(),
            "Roblox invalidated this session. Re-login required."
        );
        assert!(!is_auth_session_error(&session_relogin_error()));
    }

    // ---- store helpers -------------------------------------------------------

    #[test]
    fn get_account_finds_the_account_or_names_the_missing_id() {
        let store = temp_store("get-account");
        store.add(account(11, "TOK")).unwrap();

        assert_eq!(get_account(&store, 11).unwrap().security_token, "TOK");
        assert_eq!(
            get_account(&store, 12).unwrap_err(),
            "Account 12 not found"
        );
    }

    #[test]
    fn mark_refresh_attempt_stamps_and_persists_the_attempt_time() {
        let store = temp_store("mark-refresh");
        let mut original = account(21, "TOK");
        original.last_attempted_refresh = chrono::DateTime::parse_from_rfc3339(
            "2000-01-01T00:00:00Z",
        )
        .unwrap()
        .with_timezone(&chrono::Utc);
        store.add(original.clone()).unwrap();
        store.update(original.clone()).unwrap();

        let before = store.get_all().unwrap()[0].last_attempted_refresh;
        let returned = mark_refresh_attempt(&store, 21).unwrap();
        let stored = store.get_all().unwrap()[0].last_attempted_refresh;

        assert!(returned.last_attempted_refresh > before);
        assert_eq!(stored, returned.last_attempted_refresh);
    }

    #[test]
    fn mark_refresh_attempt_fails_for_an_unknown_account() {
        let store = temp_store("mark-refresh-missing");
        assert_eq!(
            mark_refresh_attempt(&store, 5).unwrap_err(),
            "Account 5 not found"
        );
    }

    #[test]
    fn persist_cookie_update_replaces_the_token_and_revalidates() {
        let store = temp_store("persist-cookie");
        let mut acc = account(31, "OLD");
        acc.valid = false;
        store.add(acc.clone()).unwrap();
        store.update(acc).unwrap();

        persist_cookie_update(&store, 31, "NEW").unwrap();

        let stored = store.get_all().unwrap().remove(0);
        assert_eq!(stored.security_token, "NEW");
        assert!(stored.valid);
    }

    /// Troca de senha bem-sucedida: a senha guardada passa a ser a nova (antes
    /// ficava a antiga, e a próxima troca falhava com "senha atual errada").
    #[test]
    fn persist_password_update_keeps_the_new_password_and_the_cookie() {
        let store = temp_store("persist-password");
        let mut acc = account(41, "COOKIE");
        acc.password = "old-pass".into();
        store.add(acc).unwrap();

        persist_password_update(&store, 41, "new-pass-123").unwrap();

        let stored = store.get_all().unwrap().remove(0);
        assert_eq!(stored.password, "new-pass-123");
        assert_eq!(stored.security_token, "COOKIE");
    }

    #[test]
    fn persist_cookie_update_fails_for_an_unknown_account() {
        let store = temp_store("persist-cookie-missing");
        assert!(persist_cookie_update(&store, 7, "NEW").is_err());
    }

    // ---- pick_viewer_cookie ----------------------------------------------------

    #[test]
    fn pick_viewer_cookie_prefers_a_valid_account_over_an_invalid_one() {
        let mut invalid = account(1, "INVALID-TOKEN");
        invalid.valid = false;
        let mut valid = account(2, "VALID-TOKEN");
        valid.valid = true;

        assert_eq!(
            pick_viewer_cookie(&[invalid, valid]),
            Some("VALID-TOKEN".to_string())
        );
    }

    #[test]
    fn pick_viewer_cookie_falls_back_to_an_invalid_account_when_none_is_valid() {
        let mut only = account(3, "ONLY-TOKEN");
        only.valid = false;

        assert_eq!(pick_viewer_cookie(&[only]), Some("ONLY-TOKEN".to_string()));
    }

    #[test]
    fn pick_viewer_cookie_skips_accounts_with_an_empty_token() {
        let mut valid_no_token = account(4, "");
        valid_no_token.valid = true;
        let mut invalid_with_token = account(5, "HAS-TOKEN");
        invalid_with_token.valid = false;

        assert_eq!(
            pick_viewer_cookie(&[valid_no_token, invalid_with_token]),
            Some("HAS-TOKEN".to_string())
        );
    }

    #[test]
    fn pick_viewer_cookie_on_an_empty_store_is_none() {
        assert_eq!(pick_viewer_cookie(&[]), None);
    }

    // ---- dedupe_friend_ids ---------------------------------------------------

    #[test]
    fn dedupe_friend_ids_keeps_the_first_occurrence_in_order() {
        assert_eq!(dedupe_friend_ids(vec![3, 1, 3, 2, 1]), vec![3, 1, 2]);
    }

    #[test]
    fn dedupe_friend_ids_drops_zero_and_negative_ids() {
        // A zero/negative id is never a real Roblox account.
        assert_eq!(dedupe_friend_ids(vec![0, -1, 5, i64::MIN]), vec![5]);
        assert_eq!(dedupe_friend_ids(vec![]), Vec::<i64>::new());
        assert_eq!(dedupe_friend_ids(vec![0]), Vec::<i64>::new());
    }

    #[test]
    fn dedupe_friend_ids_keeps_large_ids() {
        assert_eq!(dedupe_friend_ids(vec![i64::MAX, i64::MAX]), vec![i64::MAX]);
    }
}

/// O cookie novo que o Roblox devolve numa resposta qualquer é gravado na conta
/// (ideia 7, `api::cookie_rotation`) — pelos dois caminhos de comando.
#[cfg(test)]
mod cookie_rotation_command_tests {
    use super::*;
    use crate::api::endpoints::test_support::{cookie_of, mock_path, mock_server, mount_csrf};
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, ResponseTemplate};

    fn temp_store(tag: &str) -> AccountStore {
        crypto::init();
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::SystemTime::UNIX_EPOCH)
            .unwrap_or(std::time::Duration::ZERO)
            .as_nanos();
        AccountStore::new(std::env::temp_dir().join(format!("ram-rotation-{tag}-{nanos}.json")))
    }

    fn store_with(user_id: i64, token: &str, tag: &str) -> AccountStore {
        let store = temp_store(tag);
        store
            .add(crate::data::accounts::Account::new(token.to_string(), format!("user{user_id}"), user_id))
            .unwrap();
        store
    }

    fn rotated(tag: &str) -> String {
        format!("_|WARNING:-DO-NOT-SHARE-THIS.--ROTATED-{}-{}", tag, "B".repeat(80))
    }

    /// `check_pin` (leitura): CSRF + GET do PIN, com `set_cookie` opcional na resposta.
    async fn mount_pin(token: &str, set_cookie: Option<String>) {
        mount_csrf(token, &format!("csrf-{token}")).await;
        let mut response = ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "isEnabled": false,
            "unlockedUntil": serde_json::Value::Null
        }));
        if let Some(line) = set_cookie {
            response = response.insert_header("set-cookie", line.as_str());
        }
        Mock::given(method("GET"))
            .and(path(mock_path("auth", "/v1/account/pin/")))
            .and(header("cookie", cookie_of(token)))
            .respond_with(response)
            .mount(mock_server().await)
            .await;
    }

    async fn read_pin(store: &AccountStore, user_id: i64) -> Result<bool, String> {
        read_without_refresh(store, user_id, |cookie| async move {
            api::auth::check_pin(&cookie).await
        })
        .await
    }

    fn token_of(store: &AccountStore) -> String {
        store.get_all().unwrap().remove(0).security_token
    }

    #[tokio::test]
    async fn a_read_saves_the_cookie_roblox_sends_back() {
        let new = rotated("read");
        mount_pin(
            "rotation-read",
            Some(format!(".ROBLOSECURITY={new}; domain=.roblox.com; path=/; HttpOnly")),
        )
        .await;
        let store = store_with(7101, "rotation-read", "read");

        assert!(read_pin(&store, 7101).await.unwrap());
        assert_eq!(token_of(&store), new);
    }

    #[tokio::test]
    async fn a_response_without_a_new_cookie_leaves_the_account_alone() {
        mount_pin("rotation-none", None).await;
        let store = store_with(7102, "rotation-none", "none");

        read_pin(&store, 7102).await.unwrap();
        assert_eq!(token_of(&store), "rotation-none");
    }

    #[tokio::test]
    async fn a_malformed_or_deleting_cookie_is_ignored() {
        mount_pin(
            "rotation-bad",
            Some(".ROBLOSECURITY=; Max-Age=0; domain=.roblox.com; path=/".to_string()),
        )
        .await;
        let store = store_with(7103, "rotation-bad", "bad");

        read_pin(&store, 7103).await.unwrap();
        assert_eq!(token_of(&store), "rotation-bad");
    }

    /// O caminho de ação (`run_with_session_retry`) grava também — sem chamar o
    /// refresh, que só roda em erro de sessão.
    #[tokio::test]
    async fn an_action_saves_the_cookie_roblox_sends_back() {
        let new = rotated("action");
        mount_pin(
            "rotation-action",
            Some(format!(".ROBLOSECURITY={new}; path=/")),
        )
        .await;
        let store = store_with(7104, "rotation-action", "action");

        run_with_session_retry(&store, 7104, |cookie| async move {
            api::auth::check_pin(&cookie).await
        })
        .await
        .unwrap();
        assert_eq!(token_of(&store), new);
    }

    /// A falha da chamada não impede gravar o cookie que veio junto.
    #[tokio::test]
    async fn a_failed_read_still_saves_the_new_cookie() {
        let new = rotated("failed");
        mount_csrf("rotation-failed", "csrf-rotation-failed").await;
        Mock::given(method("GET"))
            .and(path(mock_path("auth", "/v1/account/pin/")))
            .and(header("cookie", cookie_of("rotation-failed")))
            .respond_with(
                ResponseTemplate::new(503)
                    .insert_header("set-cookie", format!(".ROBLOSECURITY={new}; path=/").as_str()),
            )
            .mount(mock_server().await)
            .await;
        let store = store_with(7105, "rotation-failed", "failed");

        assert!(read_pin(&store, 7105).await.is_err());
        assert_eq!(token_of(&store), new);
    }
}

#[cfg(test)]
mod account_api_http_tests {
    use super::*;
    use crate::api::endpoints::test_support::{cookie_of, mock_path, mock_server, mount_csrf};
    use wiremock::matchers::{body_partial_json, header, method, path};
    use wiremock::{Mock, Request, ResponseTemplate};

    fn temp_store(tag: &str) -> AccountStore {
        crypto::init();
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::SystemTime::UNIX_EPOCH)
            .unwrap_or(std::time::Duration::ZERO)
            .as_nanos();
        AccountStore::new(std::env::temp_dir().join(format!("ram-apihttp-{tag}-{nanos}.json")))
    }

    fn store_with(user_id: i64, token: &str, tag: &str) -> AccountStore {
        let store = temp_store(tag);
        store
            .add(crate::data::accounts::Account::new(
                token.to_string(),
                format!("user{user_id}"),
                user_id,
            ))
            .unwrap();
        store
    }

    /// Mounts the sign-out endpoint `refresh_account_session` calls, optionally
    /// handing back a fresh `.ROBLOSECURITY`.
    async fn mount_signout(token: &str, new_cookie: Option<&str>, status: u16) {
        let mut response = ResponseTemplate::new(status);
        if let Some(cookie) = new_cookie {
            response = response.insert_header(
                "set-cookie",
                format!(".ROBLOSECURITY={}; path=/; HttpOnly", cookie).as_str(),
            );
        }
        Mock::given(method("POST"))
            .and(path(mock_path(
                "auth",
                "/v1/logoutfromallsessionsandreauthenticate",
            )))
            .and(header("cookie", cookie_of(token)))
            .respond_with(response)
            .mount(mock_server().await)
            .await;
    }

    // ---- change_password_random (pedido do dono, 27/10/2026; PRO) ------------

    // ---- refresh_account_session ---------------------------------------------

    #[tokio::test]
    async fn refresh_account_session_stores_the_new_cookie() {
        mount_csrf("refresh-ok", "CSRF-REFRESH-OK").await;
        mount_signout("refresh-ok", Some("REFRESHED-COOKIE"), 200).await;
        let store = store_with(9001, "refresh-ok", "refresh-ok");

        let cookie = refresh_account_session(&store, 9001).await.unwrap();

        assert_eq!(cookie, "REFRESHED-COOKIE");
        let stored = store.get_all().unwrap().remove(0);
        assert_eq!(stored.security_token, "REFRESHED-COOKIE");
        assert!(stored.valid);
    }

    #[tokio::test]
    async fn refresh_account_session_reports_relogin_when_no_cookie_comes_back() {
        mount_csrf("refresh-nocookie", "CSRF-REFRESH-NOCOOKIE").await;
        mount_signout("refresh-nocookie", None, 200).await;
        let store = store_with(9002, "refresh-nocookie", "refresh-nocookie");

        assert_eq!(
            refresh_account_session(&store, 9002).await.unwrap_err(),
            session_relogin_error()
        );
        // The old cookie must stay untouched so the user can still re-login.
        assert_eq!(
            store.get_all().unwrap()[0].security_token,
            "refresh-nocookie"
        );
    }

    #[tokio::test]
    async fn refresh_account_session_surfaces_a_failing_signout() {
        mount_csrf("refresh-fail", "CSRF-REFRESH-FAIL").await;
        mount_signout("refresh-fail", None, 500).await;
        let store = store_with(9003, "refresh-fail", "refresh-fail");

        let err = refresh_account_session(&store, 9003).await.unwrap_err();
        assert!(err.contains("sign out other sessions"), "{err}");
    }

    #[tokio::test]
    async fn refresh_account_session_fails_for_an_unknown_account() {
        let store = temp_store("refresh-unknown");
        assert_eq!(
            refresh_account_session(&store, 4242).await.unwrap_err(),
            "Account 4242 not found"
        );
    }

    // ---- run_with_session_retry ------------------------------------------------

    #[tokio::test]
    async fn run_with_session_retry_passes_the_cookie_through_on_success() {
        let store = store_with(9010, "plain-cookie", "retry-ok");
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let recorder = seen.clone();

        let value = run_with_session_retry(&store, 9010, move |cookie| {
            let recorder = recorder.clone();
            async move {
                recorder.lock().unwrap().push(cookie);
                Ok::<_, String>(7)
            }
        })
        .await
        .unwrap();

        assert_eq!(value, 7);
        assert_eq!(*seen.lock().unwrap(), vec!["plain-cookie".to_string()]);
    }

    #[tokio::test]
    async fn auth_ticket_for_the_clipboard_never_refreshes_the_session() {
        // O ticket só alimenta os links de debug que o menu de contexto copia:
        // e leitura não crítica não pode passar por `run_with_session_retry`, que
        // chama `signoutfromallsessionsandreauthenticate` e derruba as sessões
        // abertas da conta. Cookie velho aqui tem de virar erro na tela.
        mount_csrf("ticket-stale", "CSRF-TICKET-STALE").await;
        mount_signout("ticket-stale", Some("ticket-fresh"), 200).await;
        // O mock server é compartilhado entre os testes: filtre pelo cookie desta
        // conta, senão esta rota responde pelos outros testes de ticket também.
        Mock::given(method("POST"))
            .and(path(mock_path("auth", "/v1/authentication-ticket/")))
            .and(header("cookie", cookie_of("ticket-stale")))
            .respond_with(ResponseTemplate::new(401))
            .mount(mock_server().await)
            .await;
        let store = store_with(9030, "ticket-stale", "ticket-norefresh");

        let err = auth_ticket_without_refresh(&store, 9030).await.unwrap_err();

        assert!(err.contains("401"), "erro inesperado: {err}");
        // O cookie continua o mesmo: nenhum refresh aconteceu.
        assert_eq!(store.get_all().unwrap()[0].security_token, "ticket-stale");
    }

    #[tokio::test]
    async fn run_with_session_retry_never_refreshes_on_an_unrelated_error() {
        // Regression guard: refreshing signs the account out of every session,
        // so a 429 or a network blip must not trigger it.
        let store = store_with(9011, "no-refresh", "retry-unrelated");
        let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counter = calls.clone();

        let err = run_with_session_retry(&store, 9011, move |_cookie| {
            let counter = counter.clone();
            async move {
                counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                Err::<(), String>("status 429 too many requests".to_string())
            }
        })
        .await
        .unwrap_err();

        assert_eq!(err, "status 429 too many requests");
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert_eq!(store.get_all().unwrap()[0].security_token, "no-refresh");
    }

    // 20/12/2026: erro de sessão numa ação **não** renova a sessão sozinho. A
    // renovação (`logoutfromallsessionsandreauthenticate`) derruba a conta em
    // todo lugar (cliente aberto, celular, site) e o Roblox vê isso como
    // anômalo. Agora a conta é marcada para "Entrar de novo" e pronto.
    #[tokio::test]
    async fn a_dead_session_marks_the_account_for_relogin_and_never_signs_out_everywhere() {
        mount_csrf("retry-stale", "CSRF-RETRY-STALE").await;
        mount_signout("retry-stale", Some("retry-fresh"), 200).await;
        let store = store_with(9012, "retry-stale", "retry-refresh");
        let before = store.get_all().unwrap().remove(0);
        assert!(before.valid, "the fixture starts with a good session");
        let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counter = calls.clone();

        let err = run_with_session_retry(&store, 9012, move |_cookie| {
            let counter = counter.clone();
            async move {
                counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                Err::<(), String>("Request failed with status 401".to_string())
            }
        })
        .await
        .unwrap_err();

        assert_eq!(err, session_relogin_error());
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1, "no second attempt");
        let after = store.get_all().unwrap().remove(0);
        assert_eq!(after.security_token, "retry-stale", "the cookie was not swapped by a renewal");
        assert_eq!(after.last_attempted_refresh, before.last_attempted_refresh, "no renewal was attempted");
        assert!(!after.valid, "the account is now marked for Log in again");
    }

    /// `9002` com `subcode` 2 é a "sessão vinculada" do Roblox (cookie sem a
    /// chave do aparelho). Renovar a sessão não resolve e é justamente o padrão
    /// que o Roblox lê como cookie roubado: a conta vai para "Entrar de novo",
    /// com um texto que diz o porquê, e nada é renovado.
    #[tokio::test]
    async fn a_bound_session_answer_asks_for_a_new_login_without_renewing() {
        mount_csrf("retry-bound", "CSRF-RETRY-BOUND").await;
        mount_signout("retry-bound", Some("retry-bound-fresh"), 200).await;
        let store = store_with(9015, "retry-bound", "retry-bound");
        let before = store.get_all().unwrap().remove(0);
        let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counter = calls.clone();
        let bound = r#"Request failed (status 401): {"errors":[{"code":9002,"subcode":2,"message":"Unauthorized"}]}"#;

        let err = run_with_session_retry(&store, 9015, move |_cookie| {
            let counter = counter.clone();
            async move {
                counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                Err::<(), String>(bound.to_string())
            }
        })
        .await
        .unwrap_err();

        assert_eq!(err, bound_session_relogin_error());
        assert!(err.contains("Re-login required"), "the screen reads this as a new login: {err}");
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
        let after = store.get_all().unwrap().remove(0);
        assert_eq!(after.security_token, before.security_token, "nothing was renewed");
        assert_eq!(after.last_attempted_refresh, before.last_attempted_refresh);
        assert!(!after.valid, "the account is marked for Log in again");
    }

    #[test]
    fn a_bound_session_is_told_apart_but_both_need_a_new_login() {
        for text in [
            r#"{"errors":[{"code":9002,"subcode":2,"message":"Unauthorized"}]}"#,
            r#"[401 Unauthorized] {"errors":[{"code": 9002, "subcode": 2}]}"#,
        ] {
            assert!(is_bound_session_error(text), "{text}");
            assert!(is_auth_session_error(text), "{text}");
        }
        for text in [
            r#"{"errors":[{"code":9002,"subcode":0,"message":"Authentication token is missing"}]}"#,
            r#"{"errors":[{"code":9002,"subcode":21}]}"#,
            "error code 9002",
            "status 401",
        ] {
            assert!(!is_bound_session_error(text), "{text}");
        }
        assert!(is_auth_session_error(r#"{"errors":[{"code":9002,"subcode":0}]}"#));
        assert!(!is_auth_session_error(&bound_session_relogin_error()), "the ready-made text is not re-read as a signal");
    }

    /// Trava de regressão (20/12/2026): nenhum arquivo de `commands/` além deste
    /// chama a renovação, então launch, Auto Rejoin, reconexão e lotes nunca
    /// derrubam a conta em todas as sessões. Só o `refresh_cookie` explícito.
    #[test]
    fn nothing_outside_this_file_renews_a_session() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join("commands");
        let mut offenders = Vec::new();
        for entry in std::fs::read_dir(&dir).unwrap().flatten() {
            let path = entry.path();
            if path.extension().is_none_or(|e| e != "rs") || path.file_name().is_some_and(|n| n == "account_api.rs") {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            let production = &text[..text.find("#[cfg(test)]").unwrap_or(text.len())];
            let calls = production
                .lines()
                .filter(|l| !l.trim_start().starts_with("//"))
                .any(|l| l.contains("refresh_account_session(") || l.contains("log_out_other_sessions("));
            if calls {
                offenders.push(path.file_name().unwrap().to_string_lossy().into_owned());
            }
        }
        assert!(offenders.is_empty(), "these files renew sessions: {offenders:?}");
    }

    /// O pedido de renovar, quando a pessoa faz, fica no log do launch — sem
    /// cookie, só o id da conta.
    #[tokio::test]
    async fn an_explicit_renewal_leaves_a_line_in_the_log_without_secrets() {
        mount_csrf("renew-log", "CSRF-RENEW-LOG").await;
        mount_signout("renew-log", Some("RENEW-LOG-FRESH-COOKIE"), 200).await;
        let store = store_with(9016, "renew-log", "renew-log");

        refresh_account_session(&store, 9016).await.unwrap();

        let lines: Vec<String> = log_msg::launch_log_since(None)
            .into_iter()
            .filter(|l| l.user_id == Some(9016))
            .map(|l| format!("{} {}", l.step, l.message))
            .collect();
        assert!(lines.iter().any(|l| l.contains("signed out of all other sessions")), "{lines:?}");
        assert!(lines.iter().all(|l| !l.contains("renew-log") && !l.contains("FRESH")), "{lines:?}");
    }

    #[tokio::test]
    async fn run_with_session_retry_fails_before_running_for_an_unknown_account() {
        let store = temp_store("retry-unknown");
        let err = run_with_session_retry(&store, 777, |_cookie| async move {
            panic!("the operation must not run without a cookie");
            #[allow(unreachable_code)]
            Ok::<(), String>(())
        })
        .await
        .unwrap_err();
        assert_eq!(err, "Account 777 not found");
    }

    /// Adotar uma conta que ja esta em jogo exige saber ONDE ela esta: sem
    /// isso o primeiro ciclo do Botting a relancaria no place da sessao e a
    /// tiraria do servidor. O `gameId` (job) so vem com o cookie da conta.
    #[tokio::test]
    async fn the_game_location_comes_from_the_authenticated_presence() {
        let server = mock_server().await;
        let store = store_with(4242, "loc-in-game", "loc-in-game");

        Mock::given(method("POST"))
            .and(path(mock_path("presence", "/v1/presence/users")))
            .and(header("cookie", cookie_of("loc-in-game")))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "userPresences": [{
                    "userPresenceType": 2,
                    "lastLocation": "Jailbreak",
                    "placeId": 606849621,
                    "rootPlaceId": 606849621,
                    "gameId": "job-abc",
                    "universeId": 245662005,
                    "userId": 4242,
                    "lastOnline": ""
                }]
            })))
            .mount(server)
            .await;

        let local = super::get_account_game_location_inner(&store, 4242)
            .await
            .expect("presenca lida");

        assert!(local.in_game);
        assert_eq!(local.place_id, Some(606849621));
        assert_eq!(local.job_id.as_deref(), Some("job-abc"));
    }

    /// Conta online mas fora de jogo nao tem place: devolver um place velho
    /// faria a sessao de Botting nascer apontando para o lugar errado.
    #[tokio::test]
    async fn an_account_that_is_not_in_game_reports_no_place() {
        let server = mock_server().await;
        let store = store_with(4243, "loc-online", "loc-online");

        Mock::given(method("POST"))
            .and(path(mock_path("presence", "/v1/presence/users")))
            .and(header("cookie", cookie_of("loc-online")))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "userPresences": [{
                    "userPresenceType": 1,
                    "lastLocation": "Website",
                    "placeId": null,
                    "rootPlaceId": null,
                    "gameId": null,
                    "universeId": null,
                    "userId": 4243,
                    "lastOnline": ""
                }]
            })))
            .mount(server)
            .await;

        let local = super::get_account_game_location_inner(&store, 4243)
            .await
            .expect("presenca lida");

        assert!(!local.in_game);
        assert_eq!(local.place_id, None);
        assert_eq!(local.job_id, None);
    }

    /// A leitura **nao** pode passar pelo refresh de sessao: ele chama
    /// `signoutfromallsessionsandreauthenticate`, que derruba justamente o
    /// cliente aberto que se quer adotar. Sem mock de sign-out montado, um
    /// refresh apareceria como falha aqui.
    #[tokio::test]
    async fn reading_the_location_never_refreshes_the_session() {
        let server = mock_server().await;
        let store = store_with(4244, "loc-no-refresh", "loc-no-refresh");

        Mock::given(method("POST"))
            .and(path(mock_path("presence", "/v1/presence/users")))
            .and(header("cookie", cookie_of("loc-no-refresh")))
            .respond_with(ResponseTemplate::new(401))
            .mount(server)
            .await;

        let erro = super::get_account_game_location_inner(&store, 4244)
            .await
            .expect_err("401 vira erro, nao refresh");

        assert!(!erro.to_lowercase().contains("signout"), "{erro}");
    }


    // ---- presence_with_viewer_cookie ------------------------------------------

    #[tokio::test]
    async fn presence_with_viewer_cookie_uses_a_valid_accounts_cookie_when_none_is_named() {
        let store = store_with(9070, "presence-auto", "presence-auto");

        Mock::given(method("POST"))
            .and(path(mock_path("presence", "/v1/presence/users")))
            .and(body_partial_json(serde_json::json!({ "userIds": [7070] })))
            .and(header("cookie", cookie_of("presence-auto")))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "userPresences": [{
                    "userPresenceType": 2,
                    "userId": 7070,
                    "placeId": 1,
                    "rootPlaceId": 1,
                    "gameId": "job-auto"
                }]
            })))
            .mount(mock_server().await)
            .await;

        let presences = presence_with_viewer_cookie(&store, &[7070], None, &ReadBackoff::default())
            .await
            .expect("presence");
        assert_eq!(presences[0].game_id.as_deref(), Some("job-auto"));
    }

    #[tokio::test]
    async fn presence_with_viewer_cookie_prefers_the_explicit_viewer_over_the_stores_pick() {
        let store = store_with(9071, "presence-other", "presence-explicit-a");
        store
            .add(crate::data::accounts::Account::new(
                "presence-explicit".to_string(),
                "user9072".to_string(),
                9072,
            ))
            .unwrap();

        // Só a rota autenticada com o cookie da conta 9072 responde; se o
        // helper mandasse o cookie da 9071 (a primeira do store) a chamada
        // cairia sem mock e o teste falharia.
        Mock::given(method("POST"))
            .and(path(mock_path("presence", "/v1/presence/users")))
            .and(body_partial_json(serde_json::json!({ "userIds": [7071] })))
            .and(header("cookie", cookie_of("presence-explicit")))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "userPresences": [{ "userPresenceType": 2, "userId": 7071, "gameId": "job-explicit" }]
            })))
            .mount(mock_server().await)
            .await;

        let presences = presence_with_viewer_cookie(&store, &[7071], Some(9072), &ReadBackoff::default())
            .await
            .expect("presence");
        assert_eq!(presences[0].game_id.as_deref(), Some("job-explicit"));
    }

    /// Cookie morto na conta escolhida como viewer: a chamada autenticada
    /// falha e o helper tem que cair para a versão anônima em vez de propagar
    /// o erro e apagar a presença de todo mundo (regra do plano, Task 5).
    #[tokio::test]
    async fn presence_with_viewer_cookie_falls_back_to_anonymous_when_the_authenticated_call_fails(
    ) {
        let store = store_with(9073, "presence-dead", "presence-dead");

        Mock::given(method("POST"))
            .and(path(mock_path("presence", "/v1/presence/users")))
            .and(body_partial_json(serde_json::json!({ "userIds": [7073] })))
            .and(header("cookie", cookie_of("presence-dead")))
            .respond_with(ResponseTemplate::new(500))
            .mount(mock_server().await)
            .await;

        Mock::given(method("POST"))
            .and(path(mock_path("presence", "/v1/presence/users")))
            .and(body_partial_json(serde_json::json!({ "userIds": [7073] })))
            .and(|req: &Request| !req.headers.contains_key("cookie"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "userPresences": [{ "userPresenceType": 1, "userId": 7073, "gameId": null }]
            })))
            .mount(mock_server().await)
            .await;

        let presences = presence_with_viewer_cookie(&store, &[7073], None, &ReadBackoff::default())
            .await
            .expect("presence");
        assert_eq!(presences[0].user_id, 7073);
        assert!(presences[0].game_id.is_none());
    }

    /// 429 na chamada autenticada é propagado com o Retry-After, não mascarado
    /// pelo anônimo: um sucesso anônimo aqui zeraria o backoff da espera da aba
    /// Seguir, que nunca desaceleraria sob rate limit (regra do plano, Fix 5).
    #[tokio::test]
    async fn presence_with_viewer_cookie_propagates_a_429_instead_of_falling_back() {
        let store = store_with(9075, "presence-429", "presence-429");

        // Chamada autenticada: 429 com Retry-After.
        Mock::given(method("POST"))
            .and(path(mock_path("presence", "/v1/presence/users")))
            .and(body_partial_json(serde_json::json!({ "userIds": [7075] })))
            .and(header("cookie", cookie_of("presence-429")))
            .respond_with(ResponseTemplate::new(429).insert_header("retry-after", "90"))
            .mount(mock_server().await)
            .await;

        // Fallback anônimo responderia 200 — se fosse usado, o erro sumiria.
        Mock::given(method("POST"))
            .and(path(mock_path("presence", "/v1/presence/users")))
            .and(body_partial_json(serde_json::json!({ "userIds": [7075] })))
            .and(|req: &Request| !req.headers.contains_key("cookie"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "userPresences": [{ "userPresenceType": 2, "userId": 7075, "gameId": null }]
            })))
            .mount(mock_server().await)
            .await;

        let err = presence_with_viewer_cookie(&store, &[7075], None, &ReadBackoff::default())
            .await
            .expect_err("429 autenticado deve propagar");
        assert_eq!(err, "Failed to get presence (status 429, retry after 90 s)");
    }

    /// Ideia 5 (achado 4.7, 05/12/2026): a conta escolhida pelo app que toma
    /// 403 sai da vez nas próximas voltas da presença; a próxima conta lê.
    #[tokio::test]
    async fn presence_passes_over_an_auto_picked_viewer_that_got_403() {
        let store = temp_store("presence-403");
        for (id, token) in [(9076, "presence-403-first"), (9077, "presence-403-second")] {
            let mut account = crate::data::accounts::Account::new(token.to_string(), format!("user{id}"), id);
            account.valid = true;
            store.add(account).unwrap();
        }
        Mock::given(method("POST"))
            .and(path(mock_path("presence", "/v1/presence/users")))
            .and(body_partial_json(serde_json::json!({ "userIds": [7076] })))
            .and(header("cookie", cookie_of("presence-403-first")))
            .respond_with(ResponseTemplate::new(403))
            .mount(mock_server().await)
            .await;
        Mock::given(method("POST"))
            .and(path(mock_path("presence", "/v1/presence/users")))
            .and(body_partial_json(serde_json::json!({ "userIds": [7076] })))
            .and(header("cookie", cookie_of("presence-403-second")))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "userPresences": [{ "userPresenceType": 2, "userId": 7076, "gameId": "job-second" }]
            })))
            .mount(mock_server().await)
            .await;
        Mock::given(method("POST"))
            .and(path(mock_path("presence", "/v1/presence/users")))
            .and(body_partial_json(serde_json::json!({ "userIds": [7076] })))
            .and(|req: &Request| !req.headers.contains_key("cookie"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "userPresences": [{ "userPresenceType": 2, "userId": 7076, "gameId": null }]
            })))
            .mount(mock_server().await)
            .await;
        let backoff = ReadBackoff::default();

        let first = presence_with_viewer_cookie(&store, &[7076], None, &backoff).await.expect("first");
        let second = presence_with_viewer_cookie(&store, &[7076], None, &backoff).await.expect("second");

        assert!(first[0].game_id.is_none(), "the 403 falls back to the anonymous read");
        assert!(backoff.waiting(9076, std::time::Instant::now()));
        assert_eq!(second[0].game_id.as_deref(), Some("job-second"), "the refused viewer waits; the next one reads");
    }

    #[tokio::test]
    async fn presence_with_viewer_cookie_is_anonymous_when_the_store_is_empty() {
        let store = temp_store("presence-empty");

        Mock::given(method("POST"))
            .and(path(mock_path("presence", "/v1/presence/users")))
            .and(body_partial_json(serde_json::json!({ "userIds": [7074] })))
            .and(|req: &Request| !req.headers.contains_key("cookie"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "userPresences": [{ "userPresenceType": 0, "userId": 7074 }]
            })))
            .mount(mock_server().await)
            .await;

        let presences = presence_with_viewer_cookie(&store, &[7074], None, &ReadBackoff::default())
            .await
            .expect("presence");
        assert_eq!(presences[0].user_id, 7074);
    }
}

/// Auditoria de 19/11/2026, A-03: a tela não recebe mais cookie nem senha, então
/// o que ela fazia com o valor na memória (validar a sessão, buscar jogos,
/// provar a posse da conta na troca em massa) o backend faz pelo id da conta.
#[cfg(test)]
mod saved_credential_use_tests {
    use super::*;
    use crate::api::endpoints::test_support::{cookie_of, mock_path, mock_server};
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, ResponseTemplate};

    fn store_with(accounts: &[(i64, &str, &str)], tag: &str) -> AccountStore {
        crypto::init();
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::SystemTime::UNIX_EPOCH)
            .unwrap_or(std::time::Duration::ZERO)
            .as_nanos();
        let store = AccountStore::new(std::env::temp_dir().join(format!("ram-saved-cred-{tag}-{nanos}.json")));
        for (user_id, cookie, password) in accounts {
            let mut account =
                crate::data::accounts::Account::new(cookie.to_string(), format!("user{user_id}"), *user_id);
            account.replace_password(password);
            store.add(account).unwrap();
        }
        store
    }

    fn body_of(name: &str) -> String {
        // A primeira ocorrência é a definição: os testes ficam depois dela.
        let source = include_str!("account_api.rs").replace("\r\n", "\n");
        let start = source.find(&format!("async fn {name}(")).unwrap_or_else(|| panic!("{name} is missing"));
        let rest = &source[start..];
        rest[..rest.find("\n}\n").unwrap_or(rest.len())].to_string()
    }

    #[test]
    fn the_typed_password_is_used_unless_the_screen_asks_for_the_saved_one() {
        let store = store_with(&[(1, "c1", "saved-pw"), (2, "c2", "other-pw")], "typed-or-saved");
        assert_eq!(current_password_for(&store, 1, "typed", None).unwrap(), "typed");
        assert_eq!(current_password_for(&store, 1, "typed", Some(false)).unwrap(), "typed");
        assert_eq!(current_password_for(&store, 1, "", Some(true)).unwrap(), "saved-pw");
        // Pedida a guardada, é a **desta** conta, e o que veio da tela não conta.
        assert_eq!(current_password_for(&store, 2, "typed", Some(true)).unwrap(), "other-pw");
        // Sem pedir a guardada, a conta nem precisa existir (o Roblox responde).
        assert_eq!(current_password_for(&store, 99, "typed", None).unwrap(), "typed");
    }

    /// Como a tela fazia (`resolveCurrentPassword`): espaços em volta da senha
    /// guardada não vão para o Roblox.
    #[test]
    fn the_saved_password_goes_trimmed_like_the_screen_sent_it() {
        let store = store_with(&[(1, "c1", "  spaced-pw  ")], "trimmed");
        assert_eq!(current_password_for(&store, 1, "", Some(true)).unwrap(), "spaced-pw");
    }

    /// Nada vai ao Roblox com uma senha vazia no lugar da guardada.
    #[test]
    fn asking_for_a_saved_password_that_is_not_there_is_refused() {
        let store = store_with(&[(1, "c1", ""), (2, "c2", "   ")], "none-saved");
        assert_eq!(
            current_password_for(&store, 1, "typed", Some(true)).unwrap_err(),
            "This account has no saved password."
        );
        assert!(current_password_for(&store, 2, "typed", Some(true)).is_err());
        assert_eq!(current_password_for(&store, 99, "typed", Some(true)).unwrap_err(), "Account 99 not found");
    }

    /// As três trocas resolvem a senha atual antes de falar com o Roblox, e
    /// nenhuma grava nada por causa disso.
    #[test]
    fn the_credential_changes_resolve_the_current_password_first() {
        for (name, work) in [("change_password", "run_with_session_retry("), ("change_email", "run_with_session_retry(")] {
            let body = body_of(name);
            let resolve = body.find("current_password_for(").unwrap_or_else(|| panic!("{name}: {body}"));
            assert!(resolve < body.find(work).expect(work), "{name}: {body}");
            assert!(body.contains("use_saved_password: Option<bool>"), "{name}: {body}");
        }
        let resolver = include_str!("account_api.rs").replace("\r\n", "\n");
        let resolver = resolver.split("fn current_password_for(").nth(1).unwrap_or_default();
        let resolver = &resolver[..resolver.find("\n}\n").unwrap_or(resolver.len())];
        assert!(!resolver.contains("update") && !resolver.contains("replace_password"), "only reads: {resolver}");
    }

    #[tokio::test]
    async fn the_email_state_is_read_with_the_saved_session_of_the_asked_account() {
        for (token, id, verified) in [("email-state-yes", 9201, true), ("email-state-no", 9202, false)] {
            Mock::given(method("GET"))
                .and(path(mock_path("www", "/my/account/json")))
                .and(header("cookie", cookie_of(token)))
                .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                    "UserId": id, "Name": format!("user{id}"), "DisplayName": "x", "IsEmailVerified": verified
                })))
                .mount(mock_server().await)
                .await;
        }
        let store = store_with(&[(9201, "email-state-yes", "pw"), (9202, "email-state-no", "")], "email-state");

        assert_eq!(email_verified_in(&store, 9201).await, Ok(true));
        assert_eq!(email_verified_in(&store, 9202).await, Ok(false));
        assert_eq!(email_verified_in(&store, 9999).await.unwrap_err(), "Account 9999 not found");
    }

    /// A busca de jogos usa o cookie da conta escolhida, lido aqui: sem conta,
    /// com conta que não existe ou sem cookie, a busca é anônima.
    #[test]
    fn the_search_cookie_comes_from_the_store_or_not_at_all() {
        let store = store_with(&[(1, "search-cookie", ""), (2, "", ""), (3, "   ", "")], "search-cookie");
        assert_eq!(optional_saved_cookie(&store, Some(1)).as_deref(), Some("search-cookie"));
        assert_eq!(optional_saved_cookie(&store, None), None);
        assert_eq!(optional_saved_cookie(&store, Some(99)), None);
        assert_eq!(optional_saved_cookie(&store, Some(2)), None);
        assert_eq!(optional_saved_cookie(&store, Some(3)), None);
        let body = body_of("search_games");
        assert!(body.contains("optional_saved_cookie("), "{body}");
        assert!(!body.contains("security_token"), "the screen sends no cookie: {body}");
    }

    #[test]
    fn the_email_state_command_is_registered_and_reads_without_renewing() {
        let lib = include_str!("../lib.rs");
        assert!(lib.contains("            get_account_email_verified,"));
        let source = include_str!("account_api.rs").replace("\r\n", "\n");
        let body = source.split("async fn email_verified_in(").nth(1).unwrap_or_default();
        let body = &body[..body.find("\n}\n").unwrap_or(body.len())];
        assert!(body.contains("read_without_refresh("), "{body}");
        assert!(!body.contains("run_with_session_retry"), "a read never renews the session: {body}");
    }
}

/// O lote de amigos online: sequencial, com progresso, e com o erro de uma
/// conta contido na entrada dela.
#[cfg(test)]
mod online_friends_batch_tests {
    use super::*;
    use crate::api::endpoints::test_support::{cookie_of, mock_path, mock_server};
    use std::sync::{Arc, Mutex};
    use wiremock::matchers::{body_string_contains, header, method, path};
    use wiremock::{Mock, ResponseTemplate};

    /// Rota atual dos amigos online, por conta. A antiga
    /// (`my/friends/online`) foi removida pelo Roblox.
    fn route(user_id: i64) -> String {
        format!("/v1/users/{}/friends/online", user_id)
    }

    fn temp_store(tag: &str) -> AccountStore {
        crypto::init();
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::SystemTime::UNIX_EPOCH)
            .unwrap_or(std::time::Duration::ZERO)
            .as_nanos();
        AccountStore::new(std::env::temp_dir().join(format!("ram-friends-{tag}-{nanos}.json")))
    }

    fn add_account(store: &AccountStore, user_id: i64, token: &str) {
        store
            .add(crate::data::accounts::Account::new(
                token.to_string(),
                format!("user{user_id}"),
                user_id,
            ))
            .unwrap();
    }

    /// Pausa entre contas na rodada de amigos (21/12/2026): 2–3 s sorteados,
    /// nunca menos de 2 s; `Some(0)` continua sem pausa (testes).
    #[test]
    fn the_friends_pause_is_two_to_three_seconds_at_random() {
        assert_eq!(super::friends_pause_ms(None, 0), 2_000);
        assert_eq!(super::friends_pause_ms(None, 1_000), 3_000);
        assert_eq!(super::friends_pause_ms(None, 1_001), 2_000, "the roll wraps inside the 1 s window");
        assert_eq!(super::friends_pause_ms(Some(350), 500), 2_500, "a shorter request still waits 2 s at least");
        assert_eq!(super::friends_pause_ms(Some(4_000), 0), 4_000, "a longer request is kept");
        assert_eq!(super::friends_pause_ms(Some(0), 999), 0);
        for roll in [0, 7, 999, u64::MAX] {
            let ms = super::friends_pause_ms(None, roll);
            assert!((2_000..=3_000).contains(&ms), "{ms}");
        }
    }

    /// Uma conta responde, a outra devolve 500 e a terceira nem existe na
    /// store: as três aparecem no resultado, na ordem pedida.
    #[tokio::test]
    async fn a_failing_account_does_not_take_down_the_others() {
        let server = mock_server().await;
        Mock::given(method("GET"))
            .and(path(mock_path("friends", &route(8001))))
            .and(header("cookie", cookie_of("batch-ok")))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "data": [{ "userId": 7901, "userPresenceType": 2, "gameInstanceId": "job-7901" }]
            })))
            .mount(server)
            .await;

        Mock::given(method("POST"))
            .and(path(mock_path("users", "/v1/users")))
            .and(body_string_contains("7901"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "data": [{ "id": 7901, "name": "friendly", "displayName": "Friendly" }]
            })))
            .mount(server)
            .await;

        Mock::given(method("GET"))
            .and(path(mock_path("friends", &route(8002))))
            .and(header("cookie", cookie_of("batch-broken")))
            .respond_with(ResponseTemplate::new(500))
            .mount(server)
            .await;

        let store = temp_store("batch-mixed");
        add_account(&store, 8001, "batch-ok");
        add_account(&store, 8002, "batch-broken");

        let results =
            collect_online_friends(&store, vec![8001, 8002, 8003], Some(0), |_, _, _| {}).await;

        assert_eq!(results.len(), 3);

        assert_eq!(results[0].user_id, 8001);
        assert!(results[0].error.is_none());
        assert_eq!(results[0].friends.len(), 1);
        assert_eq!(results[0].friends[0].name, "friendly");

        assert_eq!(results[1].user_id, 8002);
        assert!(results[1].friends.is_empty());
        assert_eq!(
            results[1].error.as_deref(),
            Some("Failed to get online friends (status 500)")
        );

        // Conta fora da store: erro contido na entrada, não no comando.
        assert_eq!(results[2].user_id, 8003);
        assert_eq!(results[2].error.as_deref(), Some("Account 8003 not found"));
    }

    /// O progresso sai uma vez no início e uma por conta concluída, sempre com
    /// o mesmo total (ids repetidos são descartados antes).
    #[tokio::test]
    async fn progress_is_emitted_once_per_account_plus_the_initial_zero() {
        let store = temp_store("batch-progress");
        let seen = Arc::new(Mutex::new(Vec::<(usize, usize)>::new()));
        let sink = Arc::clone(&seen);

        let results =
            collect_online_friends(&store, vec![8101, 8102, 8101], Some(0), move |done, total, _| {
                sink.lock().unwrap().push((done, total));
            })
            .await;

        assert_eq!(results.len(), 2);
        assert_eq!(*seen.lock().unwrap(), vec![(0, 2), (1, 2), (2, 2)]);
    }

    /// A aba Friends mostra cada conta assim que ela volta: o progresso de
    /// cada conta concluída leva a entrada **daquela** conta, na ordem pedida.
    /// O zero inicial não leva nada.
    #[tokio::test]
    async fn each_progress_carries_the_account_that_just_finished() {
        let store = temp_store("batch-entries");
        let seen = Arc::new(Mutex::new(Vec::<(usize, Option<i64>, Option<String>)>::new()));
        let sink = Arc::clone(&seen);

        let results = collect_online_friends(&store, vec![8201, 8202], Some(0), move |done, _, entry| {
            sink.lock()
                .unwrap()
                .push((done, entry.map(|e| e.user_id), entry.and_then(|e| e.error.clone())));
        })
        .await;

        assert_eq!(results.len(), 2);
        assert_eq!(
            *seen.lock().unwrap(),
            vec![
                (0, None, None),
                (1, Some(8201), Some("Account 8201 not found".to_string())),
                (2, Some(8202), Some("Account 8202 not found".to_string())),
            ]
        );
    }

    /// O evento leva o `requestId` de quem pediu, para a tela descartar o que
    /// sobrou de uma consulta anterior, e a entrada em camelCase como o
    /// retorno do comando.
    #[test]
    fn the_progress_payload_carries_the_request_id_and_the_entry() {
        let payload = FriendsOnlineProgress {
            done: 1,
            total: 2,
            request_id: Some(42),
            entry: Some(AccountFriends { user_id: 9, friends: Vec::new(), error: None }),
        };
        let json = serde_json::to_value(&payload).unwrap();
        assert_eq!(json["requestId"], 42);
        assert_eq!(json["entry"]["userId"], 9);
        assert_eq!(json["done"], 1);
    }

    #[tokio::test]
    async fn an_empty_selection_only_reports_a_zero_total() {
        let store = temp_store("batch-empty");
        let seen = Arc::new(Mutex::new(Vec::<(usize, usize)>::new()));
        let sink = Arc::clone(&seen);

        let results = collect_online_friends(&store, vec![], Some(0), move |done, total, _| {
            sink.lock().unwrap().push((done, total));
        })
        .await;

        assert!(results.is_empty());
        assert_eq!(*seen.lock().unwrap(), vec![(0, 0)]);
    }
}

#[cfg(test)]
mod server_scan_dedupe_tests {
    use super::*;

    fn server(id: &str, playing: i32) -> api::roblox::ServerData {
        api::roblox::ServerData {
            id: id.to_string(),
            max_players: 13,
            playing,
            player_tokens: Vec::new(),
            fps: 60.0,
            ping: None,
            name: None,
            vip_server_id: None,
            access_code: None,
        }
    }

    /// Dados reais do place do relato tinham 50 Job IDs repetidos em 400
    /// servidores: a lista do Roblox se mexe entre uma página e outra.
    #[test]
    fn a_repeated_job_id_is_not_added_twice() {
        let mut all = vec![server("a", 10), server("b", 9)];
        extend_unique(&mut all, vec![server("b", 8), server("c", 7)]);
        let ids: Vec<&str> = all.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, vec!["a", "b", "c"]);
        // A primeira leitura vence: não adianta trocar por um número que já
        // estará velho no próximo instante.
        assert_eq!(all[1].playing, 9);
    }

    #[test]
    fn a_server_without_an_id_is_dropped() {
        let mut all = Vec::new();
        extend_unique(&mut all, vec![server("", 1), server("   ", 2), server("ok", 3)]);
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].id, "ok");
    }

    /// Sem a deduplicação, a contagem de examinados mentia para o usuário.
    #[test]
    fn the_scanned_count_only_counts_distinct_servers() {
        let mut all = Vec::new();
        extend_unique(&mut all, vec![server("a", 1), server("b", 2)]);
        extend_unique(&mut all, vec![server("a", 1), server("b", 2)]);
        assert_eq!(all.len(), 2);
    }
}

/// O refresh de sessão chama `signoutfromallsessionsandreauthenticate`: ele
/// desloga a conta de **todas** as sessões e pode derrubar clientes Roblox
/// abertos. Por isso o CLAUDE.md proíbe `run_with_session_retry` em leitura não
/// crítica — perder o saldo de Robux na tela não justifica derrubar o jogo de
/// ninguém. Este teste é estrutural de propósito: ele lê o próprio arquivo, para
/// que um comando de leitura novo não entre com retry sem alguém notar.
#[cfg(test)]
mod read_only_retry_tests {
    const FONTE: &str = include_str!("account_api.rs");

    /// Comandos que são leitura: pegam o cookie, leem algo e devolvem. Nenhum
    /// deles pode renovar sessão por causa de um 401.
    const LEITURAS: &[&str] = &[
        "get_auth_ticket",
        "get_csrf_token",
        "check_pin",
        "get_robux",
        "get_blocked_users",
        "get_private_server_invite_privacy",
        "resolve_join_link",
        "parse_private_server_link_code",
    ];

    /// Corpo da função: da assinatura até o fecha-chaves de coluna zero.
    ///
    /// Cortar na próxima `async fn` engolia o comentário da função seguinte — e
    /// um comentário que **explica** por que ali não se usa `run_with_session_retry`
    /// fazia o teste acusar quem estava certo.
    fn corpo_da_funcao(nome: &str) -> &'static str {
        corpo_em(FONTE, nome)
    }

    fn corpo_em<'a>(fonte: &'a str, nome: &str) -> &'a str {
        let assinatura = format!("async fn {nome}(");
        let inicio = fonte
            .find(&assinatura)
            .unwrap_or_else(|| panic!("função {nome} não existe mais neste arquivo"));
        let resto = &fonte[inicio + assinatura.len()..];
        match fim_da_funcao(resto) {
            Some(fim) => &resto[..fim],
            None => resto,
        }
    }

    /// Posição do `}` de coluna zero que fecha a função — seguido de `\n` ou de
    /// `\r\n`: a CI (runner Windows) faz checkout com CRLF, e `include_str!`
    /// entrega o arquivo como está no disco.
    fn fim_da_funcao(resto: &str) -> Option<usize> {
        resto
            .match_indices("\n}")
            .map(|(i, _)| i)
            .find(|&i| matches!(resto.as_bytes().get(i + 2), Some(b'\n' | b'\r')))
    }

    /// A CI roda num runner Windows, que faz checkout com CRLF: o corte do corpo
    /// tem que achar o `}` de coluna zero com os dois fins de linha. Sem isso o
    /// "corpo" virava o resto do arquivo e todo comando parecia usar o retry
    /// (o PR #1 falhou assim, passando aqui).
    #[test]
    fn the_body_cut_does_not_depend_on_line_endings() {
        let lf = "async fn a(x: u8) {\n    ler(x);\n}\n\nasync fn b() {\n    run_with_session_retry();\n}\n";
        let crlf = lf.replace('\n', "\r\n");
        for fonte in [lf, crlf.as_str()] {
            let corpo = corpo_em(fonte, "a");
            assert!(corpo.contains("ler(x)"), "{corpo:?}");
            assert!(
                !corpo.contains("run_with_session_retry"),
                "o corte passou do fim da função: {corpo:?}"
            );
        }
    }

    #[test]
    fn read_only_commands_never_refresh_the_session() {
        let culpados: Vec<&str> = LEITURAS
            .iter()
            .copied()
            .filter(|nome| corpo_da_funcao(nome).contains("run_with_session_retry"))
            .collect();
        assert!(
            culpados.is_empty(),
            "estes comandos são leitura e não podem renovar sessão: {culpados:?}"
        );
    }

    /// Guarda contra o teste se tornar vazio por engano (nome mudou, arquivo
    /// dividido): se a varredura não enxerga mais o retry em lugar nenhum, é
    /// porque ela parou de ler o arquivo de verdade.
    #[test]
    fn the_scan_still_sees_the_retry_helper_in_the_file() {
        assert!(FONTE.contains("fn run_with_session_retry"));
        assert!(FONTE.matches("run_with_session_retry(").count() > 5);
    }
}

/// `get_private_servers`: lê com o cookie **da conta pedida** e nunca faz
/// refresh de sessão.
#[cfg(test)]
mod private_servers_command_tests {
    use super::*;
    use crate::api::endpoints::test_support::{cookie_of, mock_path, mock_server};
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, ResponseTemplate};

    fn store_with(accounts: &[(i64, &str)], tag: &str) -> AccountStore {
        crypto::init();
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::SystemTime::UNIX_EPOCH)
            .unwrap_or(std::time::Duration::ZERO)
            .as_nanos();
        let store = AccountStore::new(std::env::temp_dir().join(format!("ram-privsrv-{tag}-{nanos}.json")));
        for (user_id, token) in accounts {
            store
                .add(crate::data::accounts::Account::new(
                    token.to_string(),
                    format!("user{user_id}"),
                    *user_id,
                ))
                .unwrap();
        }
        store
    }

    #[tokio::test]
    async fn reads_with_the_cookie_of_the_requested_account() {
        let server = mock_server().await;
        let store = store_with(&[(8101, "ps-cmd-first"), (8102, "ps-cmd-second")], "cookie");

        Mock::given(method("GET"))
            .and(path(mock_path("games", "/v1/games/7200/private-servers")))
            .and(header("cookie", cookie_of("ps-cmd-second")))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "data": [{ "id": null, "name": "Mine", "vipServerId": 5, "accessCode": "a-b-c-d-e", "maxPlayers": 6 }],
                "nextPageCursor": null
            })))
            .mount(server)
            .await;

        let page = super::get_private_servers_inner(&store, 8102, 7200, None)
            .await
            .expect("page");
        assert_eq!(page.data.len(), 1);
        assert_eq!(page.data[0].name.as_deref(), Some("Mine"));
    }

    /// Sem mock de sign-out montado: um refresh apareceria como outra falha.
    #[tokio::test]
    async fn a_rejected_cookie_is_this_accounts_error_and_never_refreshes() {
        let server = mock_server().await;
        let store = store_with(&[(8103, "ps-cmd-401")], "refresh");

        Mock::given(method("GET"))
            .and(path(mock_path("games", "/v1/games/7201/private-servers")))
            .and(header("cookie", cookie_of("ps-cmd-401")))
            .respond_with(ResponseTemplate::new(401))
            .mount(server)
            .await;

        let err = super::get_private_servers_inner(&store, 8103, 7201, None)
            .await
            .expect_err("401");
        assert_eq!(err, "Failed to get private servers (status 401)");
    }

    #[tokio::test]
    async fn an_unknown_account_or_place_is_refused_before_any_request() {
        let store = store_with(&[], "invalid");
        assert!(super::get_private_servers_inner(&store, 8199, 7202, None).await.is_err());
        let store = store_with(&[(8104, "ps-cmd-place")], "invalid-place");
        assert_eq!(
            super::get_private_servers_inner(&store, 8104, 0, None).await.unwrap_err(),
            "That Place ID is not valid"
        );
    }
}

// Contrato do lote B01 (docs/gpl-rewrite/specs/B01-accounts-crypto-login-backup.md).
#[cfg(test)]
#[path = "__contract__/b01_account_api_contract_tests.rs"]
mod b01_account_api_contract_tests;
