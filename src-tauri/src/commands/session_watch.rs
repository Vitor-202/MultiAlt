// Conferir as sessões sozinho (pedido do dono, 02/12/2026): "arrume para que
// seja checado se as sessões das contas ainda estão válidas para evitar eu ter
// que checar todas o tempo todo manualmente". Ao abrir o app (depois de um
// respiro) e de tempos em tempos, o app pergunta ao Roblox se o cookie
// guardado de cada conta ainda abre sessão e põe (ou tira) a marca de
// inválida na lista, sem esperar um launch. Ver docs/features/accounts.md,
// "Conferir as sessões sozinho".
//
// **Grátis e PRO** desde 03/12/2026 (dono: "pode deixar isso no gratuito
// tbm"; nasceu PRO na e1336499). Roda nas duas builds sem perguntar à licença.
// Ligado por padrão (`General.AutoSessionCheck`), intervalo em
// `General.AutoSessionCheckMinutes` (padrão 10080 = 7 dias desde a 3.3.1, 12 h desde 06/12/2026, de 15
// a 20160), com variação de até 20% para cada lado.
//
// Menos pedidos (investigação das contas trancadas, 06/12/2026): a hora da
// última rodada fica gravada (`General.AutoSessionCheckLastRun`), então abrir o
// app não puxa uma rodada; e a rodada pula conta em jogo, usada nas últimas
// 6 h ou com menos de 3 dias no Roblox (a idade vem do perfil público, sem
// cookie, uma vez por execução; idade que não se sabe também pula).
//
// Regras que não podem se perder:
// - **Só leitura e sem refresh** (`read_without_refresh` + `check_session`): o
//   refresh derruba as sessões abertas da conta.
// - Só a resposta certa muda a conta: 401 → inválida; 200 **da mesma conta**
//   → válida. Moderação, cookie de outra conta, rede e 5xx não mexem em nada
//   ("não sei" nunca vira inválida).
// - Devagar: uma conta por vez, com respiro; o 429 encerra a rodada (o Roblox
//   pediu calma; a próxima vem no intervalo); rede caída também.
// - Nunca atrasa nem bloqueia launch (regra nº 1): roda numa tarefa à parte,
//   sem trava que o launch use, e cede a vez ao "Check accounts" manual.
//
// Compila nas duas builds.

/// Rodada do "Check accounts" manual (account_check.rs, as duas builds desde
/// 03/12/2026) em andamento: a conferência automática cede a vez.
static ACCOUNT_CHECK_RUNNING: AtomicBool = AtomicBool::new(false);

/// Respiro depois de abrir o app: a primeira rodada não disputa com os launches do começo.
const SESSION_WATCH_FIRST_DELAY: std::time::Duration = std::time::Duration::from_secs(90);
/// De quanto em quanto tempo o laço olha se está na hora (o intervalo vale sem reiniciar).
const SESSION_WATCH_TICK: std::time::Duration = std::time::Duration::from_secs(60);
/// Entre uma conta e a próxima: de 5 a 10 s, sorteado a cada rodada.
fn session_watch_pace(random: u64) -> std::time::Duration {
    std::time::Duration::from_millis(5_000 + random % 5_001)
}
const SESSION_WATCH_DEFAULT_MINUTES: u64 = 10_080;
/// Onde fica a hora (Unix s) da última rodada. Não é opção da tela.
const SESSION_WATCH_LAST_RUN_KEY: &str = "AutoSessionCheckLastRun";
/// Conta usada há menos que isso não é perguntada.
const SESSION_WATCH_RECENT_USE: chrono::Duration = chrono::Duration::hours(6);
/// Conta mais nova que isso no Roblox não é perguntada.
const SESSION_WATCH_MIN_AGE: chrono::Duration = chrono::Duration::days(3);
const SESSION_WATCH_MIN_MINUTES: u64 = 15;
const SESSION_WATCH_MAX_MINUTES: u64 = 20_160;
/// Respostas "não sei" seguidas (rede, 5xx) que encerram a rodada.
const SESSION_WATCH_UNKNOWN_STREAK: u32 = 3;

/// `General.AutoSessionCheckMinutes` → minutos (vazio ou ilegível: o padrão).
fn session_watch_minutes(raw: &str) -> u64 {
    raw.trim()
        .parse::<u64>()
        .map(|n| n.clamp(SESSION_WATCH_MIN_MINUTES, SESSION_WATCH_MAX_MINUTES))
        .unwrap_or(SESSION_WATCH_DEFAULT_MINUTES)
}

/// O intervalo desta vez: os minutos com variação de -20% a +20%, pelo número
/// aleatório `random`.
fn session_watch_interval(minutes: u64, random: u64) -> std::time::Duration {
    let base = minutes * 60;
    let spread = base * 4 / 10;
    let offset = ((random as u128 * (spread as u128 + 1)) >> 64) as u64;
    std::time::Duration::from_secs(base * 8 / 10 + offset)
}

/// Está na hora? `last_run`: o que está gravado (Unix s). Vazio, ilegível ou
/// no futuro (relógio que voltou): sim.
fn session_watch_due(last_run: &str, now_secs: i64, interval: std::time::Duration) -> bool {
    match last_run.trim().parse::<i64>() {
        Ok(at) if at <= now_secs => (now_secs - at) as u64 >= interval.as_secs(),
        _ => true,
    }
}

/// Roda? Ligado por padrão: só "false" desliga. Não depende da licença.
fn session_watch_runs(setting: &str) -> bool {
    setting.trim() != "false"
}

/// O interruptor único da conferência de sessão. `AutoSessionCheck` manda: "false" desliga
/// e "true" liga, venha o antigo `AutoCookieRefresh` como vier (ele nasce "true" para todo
/// mundo, então não pode religar quem desligou). Sem nada no novo, vale o antigo: só o
/// "false" explícito dele desliga. A tela grava os dois juntos.
fn session_check_on(session_check: &str, legacy_idle_check: &str) -> bool {
    match session_check.trim() {
        "false" => false,
        "true" => true,
        _ => session_watch_runs(legacy_idle_check),
    }
}

/// O que uma resposta faz com a conta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WatchStep {
    /// 200 da própria conta: válida.
    Alive,
    /// 401: a sessão guardada morreu.
    Dead,
    /// Moderação ou cookie de outra conta: não mexe.
    Leave,
    /// 429: o Roblox pediu calma; a rodada para.
    Stop,
    /// Rede, 5xx: não sei; segue, mas conta para a sequência.
    Unknown,
}

fn session_watch_step(user_id: i64, check: &api::roblox::SessionCheck) -> WatchStep {
    use api::roblox::SessionCheck;
    match check {
        SessionCheck::Valid(id) if *id == user_id => WatchStep::Alive,
        SessionCheck::Valid(_) | SessionCheck::Moderated => WatchStep::Leave,
        SessionCheck::Invalid => WatchStep::Dead,
        SessionCheck::RateLimited => WatchStep::Stop,
        SessionCheck::Unknown(_) => WatchStep::Unknown,
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct WatchRound {
    checked: usize,
    /// Contas que esta rodada marcou inválidas.
    dead: Vec<i64>,
    /// Contas inválidas que voltaram a abrir sessão.
    revived: Vec<i64>,
    /// A rodada parou antes do fim (429, rede, opção desligada, check manual).
    stopped: bool,
}

// ── espera por conta depois de 403 (ideia 5, achado 4.7 de 05/12/2026) ──
//
// Conta que o Roblox recusa com 403 (moderada, travada, "confirme que é
// humano") respondia a mesma coisa a cada leitura de fundo: a conferência das
// sessões e a presença (com o cookie da conta) insistiam nela sem fim. Agora
// cada recusa seguida faz a conta esperar 5, 10, 20 e 40 min, depois 1 h, e
// qualquer resposta boa zera. Vale **só** para leituras de fundo: o launch, o
// "Check accounts" manual e as ações da pessoa nunca consultam a espera.

/// Minutos de espera depois da 1ª, 2ª, 3ª, 4ª recusa seguida; daí em diante, o último.
const READ_BACKOFF_MINUTES: [u64; 5] = [5, 10, 20, 40, 60];

/// Recusas seguidas e até quando cada conta espera.
#[derive(Default)]
struct ReadBackoff {
    accounts: Mutex<HashMap<i64, (u32, std::time::Instant)>>,
}

impl ReadBackoff {
    /// A conta ainda está esperando? (Leitura de fundo pula a conta.)
    fn waiting(&self, user_id: i64, now: std::time::Instant) -> bool {
        self.accounts
            .lock()
            .map(|map| map.get(&user_id).is_some_and(|(_, until)| now < *until))
            .unwrap_or(false)
    }

    /// Mais uma recusa (403): devolve quanto a conta vai esperar.
    fn note_refused(&self, user_id: i64, now: std::time::Instant) -> std::time::Duration {
        let Ok(mut map) = self.accounts.lock() else {
            return std::time::Duration::ZERO;
        };
        let refusals = map.get(&user_id).map_or(0, |(n, _)| *n).saturating_add(1);
        let step = (refusals as usize).min(READ_BACKOFF_MINUTES.len()) - 1;
        let wait = std::time::Duration::from_secs(READ_BACKOFF_MINUTES[step] * 60);
        map.insert(user_id, (refusals, now + wait));
        wait
    }

    /// Resposta boa (ou resposta clara, como o 401): a espera acaba.
    fn note_answered(&self, user_id: i64) {
        if let Ok(mut map) = self.accounts.lock() {
            map.remove(&user_id);
        }
    }
}

/// A espera das leituras de fundo do app (conferência das sessões, presença).
static READ_BACKOFF: LazyLock<ReadBackoff> = LazyLock::new(ReadBackoff::default);

/// Resposta da sessão que conta como recusa: o 403, moderado ou não.
fn session_check_refused(check: &api::roblox::SessionCheck) -> bool {
    use api::roblox::SessionCheck;
    match check {
        SessionCheck::Moderated => true,
        SessionCheck::Unknown(detail) => detail.contains("status 403"),
        _ => false,
    }
}

/// A rodada com a espera global das leituras de fundo.
async fn session_watch_round(
    state: &AccountStore,
    user_ids: Vec<i64>,
    client: reqwest::Client,
    pace: std::time::Duration,
    keep_going: impl Fn() -> bool,
) -> WatchRound {
    session_watch_round_with(state, user_ids, client, pace, &READ_BACKOFF, keep_going).await
}

/// Uma rodada: confere `user_ids` um por vez. `keep_going` é lido antes de cada
/// conta (opção desligada, licença caiu ou o "Check accounts" começou → para).
/// Conta ainda esperando depois de 403 (`backoff`) é pulada e não conta.
async fn session_watch_round_with(
    state: &AccountStore,
    user_ids: Vec<i64>,
    client: reqwest::Client,
    pace: std::time::Duration,
    backoff: &ReadBackoff,
    keep_going: impl Fn() -> bool,
) -> WatchRound {
    let mut round = WatchRound::default();
    let mut unknown_streak = 0u32;
    let mut asked = 0usize;
    for user_id in user_ids {
        if !keep_going() {
            round.stopped = true;
            break;
        }
        if backoff.waiting(user_id, std::time::Instant::now()) {
            continue;
        }
        if asked > 0 {
            tokio::time::sleep(pace).await;
        }
        asked += 1;
        let client = client.clone();
        let check = read_without_refresh(state, user_id, |cookie| async move {
            Ok(api::roblox::check_session(&cookie, &client).await)
        })
        .await;
        let Ok(check) = check else {
            continue;
        };
        round.checked += 1;
        if session_check_refused(&check) {
            backoff.note_refused(user_id, std::time::Instant::now());
        } else if matches!(check, api::roblox::SessionCheck::Valid(_) | api::roblox::SessionCheck::Invalid) {
            backoff.note_answered(user_id);
        }
        match session_watch_step(user_id, &check) {
            WatchStep::Alive => {
                unknown_streak = 0;
                if state.set_valid(user_id, true).unwrap_or(false) {
                    round.revived.push(user_id);
                }
            }
            WatchStep::Dead => {
                unknown_streak = 0;
                if state.set_valid(user_id, false).unwrap_or(false) {
                    round.dead.push(user_id);
                }
            }
            WatchStep::Leave => unknown_streak = 0,
            WatchStep::Stop => {
                round.stopped = true;
                break;
            }
            WatchStep::Unknown => {
                unknown_streak += 1;
                if unknown_streak >= SESSION_WATCH_UNKNOWN_STREAK {
                    round.stopped = true;
                    break;
                }
            }
        }
    }
    round
}

/// As contas que valem conferir, na ordem da lista: com cookie guardado, fora
/// de jogo e sem uso nas últimas `SESSION_WATCH_RECENT_USE`.
fn session_watch_targets(
    accounts: &[crate::data::accounts::Account],
    playing: &HashSet<i64>,
    now: chrono::DateTime<chrono::Utc>,
) -> Vec<i64> {
    accounts
        .iter()
        .filter(|a| !a.security_token.trim().is_empty())
        .filter(|a| !playing.contains(&a.user_id))
        .filter(|a| now.signed_duration_since(a.last_use) >= SESSION_WATCH_RECENT_USE)
        .map(|a| a.user_id)
        .collect()
}

/// A conta tem idade para ser perguntada? Idade desconhecida: não.
fn old_enough_for_watch(created: Option<chrono::DateTime<chrono::Utc>>, now: chrono::DateTime<chrono::Utc>) -> bool {
    created.is_some_and(|at| now.signed_duration_since(at) >= SESSION_WATCH_MIN_AGE)
}

/// Data de criação de cada conta no Roblox, lida uma vez por execução.
#[derive(Default)]
struct AccountAgeCache {
    created: Mutex<HashMap<i64, chrono::DateTime<chrono::Utc>>>,
}

static ACCOUNT_AGES: LazyLock<AccountAgeCache> = LazyLock::new(AccountAgeCache::default);

/// Fica só com as contas que têm idade para a conferência. `lookup` devolve o
/// `created` do perfil público (RFC 3339) ou `None` (fica para a próxima).
async fn filter_old_enough<F, Fut>(
    cache: &AccountAgeCache,
    user_ids: Vec<i64>,
    now: chrono::DateTime<chrono::Utc>,
    lookup: &F,
) -> Vec<i64>
where
    F: Fn(i64) -> Fut,
    Fut: std::future::Future<Output = Option<String>>,
{
    let mut out = Vec::new();
    for user_id in user_ids {
        let known = cache.created.lock().ok().and_then(|map| map.get(&user_id).copied());
        let created = match known {
            Some(at) => Some(at),
            None => {
                let parsed = lookup(user_id)
                    .await
                    .and_then(|text| chrono::DateTime::parse_from_rfc3339(&text).ok())
                    .map(|at| at.with_timezone(&chrono::Utc));
                if let (Some(at), Ok(mut map)) = (parsed, cache.created.lock()) {
                    map.insert(user_id, at);
                }
                parsed
            }
        };
        if old_enough_for_watch(created, now) {
            out.push(user_id);
        }
    }
    out
}

/// Passo das linhas do Console desta conferência.
const SESSION_WATCH_STEP: &str = "session-watch";

/// Linha do Console de uma conta que a conferência marcou (`dead`) ou desmarcou.
fn session_watch_console_line(dead: bool) -> LogMsg {
    if dead {
        log_msg!("The automatic session check found this account signed out. Sign in again to use it.")
    } else {
        log_msg!("The automatic session check found this account signed in again.")
    }
}

fn session_watch_enabled(app: &tauri::AppHandle) -> bool {
    let settings = app.state::<SettingsStore>();
    session_check_on(
        &settings.get_string("General", "AutoSessionCheck"),
        &settings.get_string("General", "AutoCookieRefresh"),
    )
}

/// O laço: espera o respiro do começo e, depois, a cada `SESSION_WATCH_TICK`
/// olha se passou o intervalo. Lê a opção e o intervalo a cada volta.
fn start_session_watch(app: tauri::AppHandle) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(SESSION_WATCH_FIRST_DELAY).await;
        // (minutos, intervalo sorteado): sorteia de novo a cada rodada ou
        // quando a pessoa muda o intervalo.
        let mut interval: Option<(u64, std::time::Duration)> = None;
        loop {
            let settings = app.state::<SettingsStore>();
            let minutes = session_watch_minutes(&settings.get_string("General", "AutoSessionCheckMinutes"));
            let this_interval = match interval {
                Some((m, chosen)) if m == minutes => chosen,
                _ => {
                    let chosen = session_watch_interval(minutes, os_random_u64());
                    interval = Some((minutes, chosen));
                    chosen
                }
            };
            let now_secs = chrono::Utc::now().timestamp();
            let due = session_watch_due(&settings.get_string("General", SESSION_WATCH_LAST_RUN_KEY), now_secs, this_interval);
            if due && session_watch_enabled(&app) && !ACCOUNT_CHECK_RUNNING.load(Ordering::SeqCst) {
                let _ = settings.set("General", SESSION_WATCH_LAST_RUN_KEY, &now_secs.to_string());
                interval = None;
                let store = app.state::<AccountStore>();
                let now = chrono::Utc::now();
                let targets = session_watch_targets(&store.get_all().unwrap_or_default(), &playing_now(), now);
                let lookup_client = api::http_client::client();
                let targets = filter_old_enough(&ACCOUNT_AGES, targets, now, &|user_id| {
                    let client = lookup_client.clone();
                    async move { api::roblox::public_profile_created(&client, user_id).await }
                })
                .await;
                let keep_app = app.clone();
                let round = session_watch_round(
                    store.inner(),
                    targets,
                    api::http_client::client(),
                    session_watch_pace(os_random_u64()),
                    move || session_watch_enabled(&keep_app) && !ACCOUNT_CHECK_RUNNING.load(Ordering::SeqCst),
                )
                .await;
                // A lista muda na hora: a mesma bolinha vermelha do launch, e ela some quando a sessão volta.
                for user_id in &round.dead {
                    let _ = app.emit("account-session-dead", serde_json::json!({ "userId": user_id }));
                    emit_launch_log(&app, *user_id, "warn", SESSION_WATCH_STEP, session_watch_console_line(true));
                }
                for user_id in &round.revived {
                    let _ = app.emit("account-session-alive", serde_json::json!({ "userId": user_id }));
                    emit_launch_log(&app, *user_id, "info", SESSION_WATCH_STEP, session_watch_console_line(false));
                }
            }
            tokio::time::sleep(SESSION_WATCH_TICK).await;
        }
    });
}

#[cfg(test)]
mod session_watch_tests {
    use super::*;
    use crate::api::endpoints::test_support::{cookie_of, mock_path, mock_server};
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, ResponseTemplate};

    fn temp_store(tag: &str) -> AccountStore {
        crypto::init();
        let nanos = crate::unix_nanos();
        AccountStore::new(std::env::temp_dir().join(format!("ram-watch-{tag}-{nanos}.json")))
    }

    async fn mount_session(token: &str, response: ResponseTemplate) {
        Mock::given(method("GET"))
            .and(path(mock_path("users", "/v1/users/authenticated")))
            .and(header("cookie", cookie_of(token)))
            .respond_with(response)
            .mount(mock_server().await)
            .await;
    }

    fn me(id: i64) -> ResponseTemplate {
        ResponseTemplate::new(200).set_body_json(serde_json::json!({ "id": id, "name": "x", "displayName": "x" }))
    }

    fn valid_of(store: &AccountStore, user_id: i64) -> bool {
        store.get_all().unwrap().into_iter().find(|a| a.user_id == user_id).unwrap().valid
    }

    fn add(store: &AccountStore, id: i64, token: &str, valid: bool) {
        let mut account = crate::data::accounts::Account::new(token.into(), format!("u{id}"), id);
        account.valid = valid;
        store.add(account).unwrap();
    }

    #[test]
    /// Grátis desde 03/12/2026 (dono: "pode deixar isso no gratuito tbm"):
    /// ligado por padrão nas duas builds, sem perguntar à licença.
    fn on_by_default_in_every_edition_without_a_license() {
        assert!(session_watch_runs(""));
        assert!(session_watch_runs("true"));
        assert!(!session_watch_runs("false"));
        assert!(!session_watch_runs(" false "));
        let src = include_str!("session_watch.rs");
        let production = &src[..src.find(concat!("mod session_watch", "_tests {")).unwrap()];
        assert!(!production.contains(concat!("is_pro", "_active")), "the watch never asks the licence");
    }

    /// Investigação das contas trancadas: o padrão passou de 1 h para 12 h
    /// (06/12/2026) e para 7 dias na 3.3.1. Quem gravou um intervalo continua com o dele.
    #[test]
    fn the_interval_defaults_to_seven_days_and_stays_between_15_minutes_and_two_weeks() {
        assert_eq!(session_watch_minutes(""), 10_080);
        assert_eq!(session_watch_minutes("abc"), 10_080);
        assert_eq!(session_watch_minutes("5"), 15);
        assert_eq!(session_watch_minutes("30"), 30, "a stored value survives");
        assert_eq!(session_watch_minutes("720"), 720, "the old default someone saved survives");
        assert_eq!(session_watch_minutes("1440"), 1440, "the old ceiling someone saved survives");
        assert_eq!(session_watch_minutes("99999"), 20_160);
        let defaults = include_str!("../data/settings/default_keys.json");
        assert!(!defaults.contains("AutoSessionCheckMinutes"), "absent means the new default");
    }

    /// Um interruptor só (21/12/2026): a conferência de contas paradas (que já foi
    /// `AutoCookieRefresh`) e esta de 7 dias ficam sob `AutoSessionCheck`. O antigo nasce
    /// "true" para todo mundo (`default_keys.json`), então na 3.3.1 ele **não** religa quem
    /// desligou a conferência de propósito.
    #[test]
    fn one_switch_never_turns_the_check_back_on_for_anyone_who_switched_it_off() {
        // De fábrica: nada gravado, ou só o antigo no padrão.
        assert!(session_check_on("", ""), "both absent: on");
        assert!(session_check_on("", "true"), "factory: the old key is born true");
        // Desligou de propósito: o antigo em true (padrão) não o religa.
        assert!(!session_check_on("false", "true"), "explicit off stays off");
        assert!(!session_check_on("false", ""));
        assert!(!session_check_on("false", "false"));
        // Só o antigo desligado, sem nada no novo.
        assert!(!session_check_on("", "false"));
        // O novo ligado de propósito vence.
        assert!(session_check_on("true", "false"));
        assert!(session_check_on("true", "true"));
    }

    /// Entre uma conta e outra da rodada de 7 dias: de 5 a 10 s (dono, 21/12/2026).
    #[test]
    fn the_pause_between_accounts_is_five_to_ten_seconds() {
        for r in [0u64, 1, u64::MAX / 2, u64::MAX - 1, u64::MAX] {
            let pace = session_watch_pace(r);
            assert!(pace >= std::time::Duration::from_secs(5) && pace <= std::time::Duration::from_secs(10), "{pace:?}");
        }
        assert_ne!(session_watch_pace(0), session_watch_pace(u64::MAX / 2));
    }

    /// A rodada não cai sempre no mesmo minuto: o intervalo varia até 20% para
    /// cima ou para baixo.
    #[test]
    fn the_interval_has_jitter_within_twenty_percent() {
        let base = 720 * 60;
        let low = session_watch_interval(720, 0).as_secs();
        let high = session_watch_interval(720, u64::MAX).as_secs();
        assert_eq!(low, base * 8 / 10);
        assert_eq!(high, base * 12 / 10);
        for r in [1u64, 12345, 999_999_999, u64::MAX / 3] {
            let secs = session_watch_interval(720, r).as_secs();
            assert!((low..=high).contains(&secs), "{secs}");
        }
        assert_ne!(session_watch_interval(720, 1), session_watch_interval(720, u64::MAX / 2));
    }

    /// A hora da última rodada fica gravada: abrir o app de novo não puxa uma
    /// rodada a cada abertura.
    #[test]
    fn a_round_is_due_only_after_the_interval_since_the_last_one_even_across_restarts() {
        let interval = std::time::Duration::from_secs(3600);
        assert!(session_watch_due("", 10_000, interval), "never ran");
        assert!(session_watch_due("lixo", 10_000, interval));
        assert!(!session_watch_due("10000", 10_000 + 3599, interval));
        assert!(session_watch_due("10000", 10_000 + 3600, interval));
        assert!(session_watch_due("99999999", 10_000, interval), "a clock that went back does not freeze the watch");
        let src = include_str!("session_watch.rs");
        let production = &src[..src.find(concat!("mod session_watch", "_tests {")).unwrap()];
        assert!(production.contains(&format!("\"{SESSION_WATCH_LAST_RUN_KEY}\"")) || production.contains("SESSION_WATCH_LAST_RUN_KEY"));
    }

    fn account(id: i64, token: &str, last_use: chrono::DateTime<chrono::Utc>) -> crate::data::accounts::Account {
        let mut a = crate::data::accounts::Account::new(token.into(), format!("u{id}"), id);
        a.last_use = last_use;
        a
    }

    /// Conta em jogo ou usada há pouco não é perguntada: o launch acabou de
    /// provar a sessão, e a pergunta seria só mais um pedido.
    #[test]
    fn accounts_in_game_or_used_recently_are_skipped() {
        let now = chrono::Utc::now();
        let old = now - chrono::Duration::days(2);
        let accounts = vec![
            account(1, "a", old),
            account(2, "b", old),
            account(3, "c", now - chrono::Duration::minutes(30)),
            account(4, "", old),
            account(5, "e", now - SESSION_WATCH_RECENT_USE - chrono::Duration::minutes(1)),
        ];
        let playing: std::collections::HashSet<i64> = [2].into_iter().collect();
        assert_eq!(session_watch_targets(&accounts, &playing, now), vec![1, 5]);
    }

    /// Conta com menos de 3 dias no Roblox não é perguntada; idade que não se
    /// sabe também não (fica para a próxima rodada).
    #[test]
    fn accounts_younger_than_three_days_or_of_unknown_age_are_skipped() {
        let now = chrono::Utc::now();
        assert!(old_enough_for_watch(Some(now - chrono::Duration::days(3)), now));
        assert!(old_enough_for_watch(Some(now - chrono::Duration::days(400)), now));
        assert!(!old_enough_for_watch(Some(now - chrono::Duration::days(2)), now));
        assert!(!old_enough_for_watch(Some(now), now));
        assert!(!old_enough_for_watch(None, now));
    }

    /// A idade vem do perfil público (sem cookie) e fica guardada na memória:
    /// cada conta é perguntada uma vez por execução do app.
    #[tokio::test]
    async fn the_account_age_is_looked_up_once_without_a_cookie_and_cached() {
        let cache = AccountAgeCache::default();
        let calls = std::sync::atomic::AtomicUsize::new(0);
        let now = chrono::Utc::now();
        let created = now - chrono::Duration::days(10);
        let lookup = |_id: i64| {
            calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let text = created.to_rfc3339();
            async move { Some(text) }
        };
        let first = filter_old_enough(&cache, vec![7], now, &lookup).await;
        let second = filter_old_enough(&cache, vec![7], now, &lookup).await;
        assert_eq!(first, vec![7]);
        assert_eq!(second, vec![7]);
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);

        let young = AccountAgeCache::default();
        let fresh = (now - chrono::Duration::hours(5)).to_rfc3339();
        let out = filter_old_enough(&young, vec![8], now, &|_| { let f = fresh.clone(); async move { Some(f) } }).await;
        assert!(out.is_empty());
        let unknown = AccountAgeCache::default();
        let out = filter_old_enough(&unknown, vec![9], now, &|_| async { None::<String> }).await;
        assert!(out.is_empty());
        let out = filter_old_enough(&unknown, vec![9], now, &|_| async { Some((chrono::Utc::now() - chrono::Duration::days(30)).to_rfc3339()) }).await;
        assert_eq!(out, vec![9], "an unknown age is asked again next round");
    }

    #[test]
    fn only_a_clear_answer_changes_the_account() {
        use api::roblox::SessionCheck;
        assert_eq!(session_watch_step(7, &SessionCheck::Valid(7)), WatchStep::Alive);
        assert_eq!(session_watch_step(7, &SessionCheck::Invalid), WatchStep::Dead);
        assert_eq!(session_watch_step(7, &SessionCheck::Valid(8)), WatchStep::Leave, "another account's cookie");
        assert_eq!(session_watch_step(7, &SessionCheck::Moderated), WatchStep::Leave);
        assert_eq!(session_watch_step(7, &SessionCheck::RateLimited), WatchStep::Stop);
        assert_eq!(session_watch_step(7, &SessionCheck::Unknown("x".into())), WatchStep::Unknown);
    }

    #[test]
    fn accounts_without_a_saved_cookie_are_not_asked_about() {
        let old = chrono::Utc::now() - chrono::Duration::days(5);
        let with = account(1, "tok", old);
        let without = account(2, "", old);
        assert_eq!(session_watch_targets(&[with, without], &Default::default(), chrono::Utc::now()), vec![1]);
    }

    #[tokio::test]
    async fn a_round_marks_dead_sessions_and_clears_revived_ones_and_leaves_the_rest() {
        mount_session("watch-alive", me(9101)).await;
        mount_session("watch-dead", ResponseTemplate::new(401)).await;
        mount_session("watch-back", me(9103)).await;
        mount_session("watch-other", me(1)).await;
        mount_session("watch-5xx", ResponseTemplate::new(503)).await;
        let store = temp_store("round");
        add(&store, 9101, "watch-alive", true);
        add(&store, 9102, "watch-dead", true);
        add(&store, 9103, "watch-back", false);
        add(&store, 9104, "watch-other", false);
        add(&store, 9105, "watch-5xx", true);

        let round = session_watch_round(
            &store,
            vec![9101, 9102, 9103, 9104, 9105],
            api::http_client::client(),
            std::time::Duration::ZERO,
            || true,
        )
        .await;

        assert_eq!(round.dead, vec![9102]);
        assert_eq!(round.revived, vec![9103]);
        assert!(!round.stopped);
        assert!(valid_of(&store, 9101));
        assert!(!valid_of(&store, 9102), "401 marks the account invalid");
        assert!(valid_of(&store, 9103), "a live session clears the mark");
        assert!(!valid_of(&store, 9104), "another account's cookie changes nothing");
        assert!(valid_of(&store, 9105), "a 5xx is 'don't know', never invalid");
    }

    #[tokio::test]
    async fn a_429_ends_the_round_without_touching_anyone() {
        mount_session("watch-429", ResponseTemplate::new(429)).await;
        mount_session("watch-after-429", ResponseTemplate::new(401)).await;
        let store = temp_store("ratelimit");
        add(&store, 9201, "watch-429", true);
        add(&store, 9202, "watch-after-429", true);

        let round = session_watch_round(&store, vec![9201, 9202], api::http_client::client(), std::time::Duration::ZERO, || true).await;

        assert!(round.stopped);
        assert_eq!(round.checked, 1);
        assert!(valid_of(&store, 9201));
        assert!(valid_of(&store, 9202), "the round stopped before this account");
    }

    #[tokio::test]
    async fn the_round_stops_when_told_to() {
        mount_session("watch-stop", ResponseTemplate::new(401)).await;
        let store = temp_store("stop");
        add(&store, 9301, "watch-stop", true);
        let round = session_watch_round(&store, vec![9301], api::http_client::client(), std::time::Duration::ZERO, || false).await;
        assert!(round.stopped);
        assert_eq!(round.checked, 0);
        assert!(valid_of(&store, 9301));
    }

    // ── espera por conta depois de 403 (ideia 5, achado 4.7, 05/12/2026) ──

    #[test]
    fn a_refused_account_waits_5_10_20_40_minutes_then_an_hour() {
        let backoff = ReadBackoff::default();
        let start = std::time::Instant::now();
        let mut waits = Vec::new();
        for _ in 0..7 {
            waits.push(backoff.note_refused(7, start).as_secs() / 60);
        }
        assert_eq!(waits, vec![5, 10, 20, 40, 60, 60, 60]);
        assert!(backoff.waiting(7, start + std::time::Duration::from_secs(59 * 60)));
        assert!(!backoff.waiting(7, start + std::time::Duration::from_secs(60 * 60)));
        assert!(!backoff.waiting(8, start), "only the refused account waits");
    }

    #[test]
    fn an_answer_resets_the_wait() {
        let backoff = ReadBackoff::default();
        let start = std::time::Instant::now();
        backoff.note_refused(7, start);
        backoff.note_refused(7, start);
        backoff.note_answered(7);
        assert!(!backoff.waiting(7, start));
        assert_eq!(backoff.note_refused(7, start).as_secs(), 5 * 60, "starts over at 5 minutes");
    }

    #[test]
    fn only_a_403_counts_as_a_refusal() {
        use api::roblox::SessionCheck;
        assert!(session_check_refused(&SessionCheck::Moderated));
        assert!(session_check_refused(&SessionCheck::Unknown("status 403".into())));
        assert!(!session_check_refused(&SessionCheck::Unknown("status 503".into())));
        assert!(!session_check_refused(&SessionCheck::RateLimited));
        assert!(!session_check_refused(&SessionCheck::Invalid));
        assert!(!session_check_refused(&SessionCheck::Valid(1)));
    }

    /// Conta que só toma 403 deixa de ser perguntada a cada rodada; as outras
    /// seguem, e uma resposta boa zera a espera.
    #[tokio::test]
    async fn an_account_that_keeps_getting_403_is_skipped_until_its_wait_ends() {
        mount_session(
            "watch-403",
            ResponseTemplate::new(403)
                .set_body_json(serde_json::json!({ "errors": [{ "code": 0, "message": "User is moderated" }] })),
        )
        .await;
        mount_session("watch-403-neighbour", me(9402)).await;
        let store = temp_store("backoff");
        add(&store, 9401, "watch-403", true);
        add(&store, 9402, "watch-403-neighbour", true);
        let backoff = ReadBackoff::default();

        let first = session_watch_round_with(&store, vec![9401, 9402], api::http_client::client(), std::time::Duration::ZERO, &backoff, || true).await;
        let second = session_watch_round_with(&store, vec![9401, 9402], api::http_client::client(), std::time::Duration::ZERO, &backoff, || true).await;

        assert_eq!(first.checked, 2);
        assert_eq!(second.checked, 1, "the refused account waits; its neighbour is still checked");
        assert!(backoff.waiting(9401, std::time::Instant::now()));
        assert!(valid_of(&store, 9401), "a 403 never marks the account invalid");
    }

    /// Leitura pura: nunca o refresh (que derruba as sessões abertas), e cede
    /// a vez ao "Check accounts" manual.
    #[test]
    fn the_watch_only_reads_and_yields_to_the_manual_check() {
        let src = include_str!("session_watch.rs");
        let production = &src[..src.find(concat!("mod session_watch", "_tests {")).unwrap()];
        assert!(production.contains("read_without_refresh("));
        for forbidden in ["run_with_", "session_retry", "refresh_account_", "session("] {
            let hits = production.matches(forbidden).count();
            let allowed = if forbidden == "session(" { production.matches("check_session(").count() } else { 0 };
            assert_eq!(hits, allowed, "{forbidden}");
        }
        assert!(production.contains("!ACCOUNT_CHECK_RUNNING.load(Ordering::SeqCst)"));
    }

    /// Cada conta que a conferência marcou ou desmarcou ganha uma linha no
    /// Console (passo `session-watch`).
    #[test]
    fn every_change_gets_a_console_line_with_its_own_step() {
        assert_eq!(SESSION_WATCH_STEP, "session-watch");
        let dead = session_watch_console_line(true);
        let alive = session_watch_console_line(false);
        assert_ne!(dead.key(), alive.key());
        assert!(dead.key().contains("signed out"));
        assert!(alive.key().contains("signed in again"));
    }
}
