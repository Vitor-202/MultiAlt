/// Piso técnico do espaçamento entre duas contas (item 14, dono 06/12): o
/// atraso segue o valor salvo em `AccountJoinDelay`, nunca abaixo de 1 s. O
/// antigo piso fixo de 8 s saiu; abaixo de 6 s a tela só avisa que o Roblox
/// pode pedir mais captchas (docs/features/launch.md).
const MIN_JOIN_GAP_SECS: u64 = 1;

/// Atraso usado quando `AccountJoinDelay` falta ou é inválido.
const DEFAULT_JOIN_DELAY_SECS: u64 = 8;

/// Teto de um `AccountJoinDelay` aceito (um dia). Acima disso o valor é tido
/// como inválido: `f64 as u64` satura em `u64::MAX` e congelaria a fila.
const MAX_JOIN_DELAY_SECS: u64 = 86_400;

/// O máximo a que "a conta já entrou no jogo" pode cortar a espera entre duas
/// contas. Um atraso menor que isto nunca é esticado até ele.
const JOIN_SIGNAL_FLOOR_SECS: u64 = 8;

/// Minimum residual gap between two consecutive account launches, even when the
/// account's own work (auth + PID wait) already ate the whole join delay.
const MIN_RESIDUAL_GAP_MS: u64 = 5000;

/// Human-readable launch target for the console log line.
fn launch_target_description(join_vip: bool, link_code: &str, job_id: &str) -> LogMsg {
    // Job ID `vip:`/link privado é a chave do servidor (auditoria V1): nunca
    // vai para o Console, que fica 24 h no `RAMConsole.jsonl`.
    if join_vip || !link_code.trim().is_empty() || crate::log_msg::mentions_private_server_code(job_id) || job_id.contains("://") {
        log_msg!("private/VIP server")
    } else if !job_id.trim().is_empty() {
        log_msg!("server {{job}}", job = job_id.trim())
    } else {
        log_msg!("public server")
    }
}

/// Full isolation wipes the default Roblox install, so a launch on the default
/// install has to re-download the client first. A pinned catalog version lives
/// outside that folder and is therefore untouched.
fn isolation_wipes_install(isolation_mode: &str, version_id: Option<&str>) -> bool {
    isolation_mode.eq_ignore_ascii_case("Full") && version_id.is_none()
}

/// Old-join launches the exe directly from a known folder. That folder is about
/// to be wiped when isolation runs in Full mode on the default install, so the
/// protocol handler is used instead; a pinned version always uses old join.
fn resolve_use_old_join(
    isolation_wipes_install: bool,
    configured_old_join: bool,
    version_id: Option<&str>,
) -> bool {
    if isolation_wipes_install {
        false
    } else {
        configured_old_join || version_id.is_some()
    }
}

/// True when a client is already running on a *different* Roblox version than
/// the one about to launch. Concurrent multi-version clients are not supported.
fn has_version_conflict(
    running_keys: &HashSet<Option<String>>,
    target_version_id: &Option<String>,
) -> bool {
    running_keys.iter().any(|k| k != target_version_id)
}

/// A guarda que o launch aplica de fato. Com
/// `Versions.AllowLaunchOnOpenVersion` ligado, abrir numa versão que **já tem
/// cliente aberto** passa, mesmo com outras versões abertas ao lado — é o que
/// destrava o launch depois de o Auto Rejoin (que não checa conflito) deixar
/// duas versões abertas. Desligado (padrão), é a guarda estrita.
fn version_guard_blocks(
    running_keys: &HashSet<Option<String>>,
    target_version_id: &Option<String>,
    allow_launch_on_open_version: bool,
) -> bool {
    if allow_launch_on_open_version && running_keys.contains(target_version_id) {
        return false;
    }
    has_version_conflict(running_keys, target_version_id)
}

/// Como uma versão aparece na frase da guarda. A instalação do sistema entra
/// como texto em vez de sumir: `None` é uma "versão" como as do catálogo, e é
/// justamente a que o usuário não reconhece como "versão aberta".
fn version_display_name(key: &Option<String>) -> String {
    key.clone().unwrap_or_else(|| "system install".to_string())
}

/// Nomes das versões, em ordem estável, para a mensagem da guarda.
fn running_version_names(running_keys: &HashSet<Option<String>>) -> Vec<String> {
    let mut names: Vec<String> = running_keys.iter().map(version_display_name).collect();
    names.sort();
    names
}

/// A frase da recusa por conflito de versão — a mesma no launch de uma conta e
/// no da fila.
///
/// Ela **tem** que dizer o que fechar. A guarda compara com uma versão alvo,
/// então basta o tracker ter duas chaves distintas (o Auto Rejoin não checa
/// conflito, por desenho — `docs/features/botting.md`) para nenhum alvo
/// satisfazê-la: aí "feche o cliente" sem dizer *qual* deixa o usuário sem ação
/// possível.
///
/// E ela lista **só as versões que impedem** — as diferentes do alvo. A frase
/// antiga listava todas as abertas e dizia "Close these clients": com
/// `{None, Some(X)}` rodando e alvo `Some(X)` (o caso que motivou a lista),
/// bastava fechar os da instalação do sistema, mas o dono fechava também os de
/// X — clientes de outras contas, inclusive a principal. Quando há cliente na
/// versão certa, a frase diz que ele pode ficar.
///
/// Nada aqui sai como código interno: esta frase é desenhada crua na tela,
/// tanto no toast do launch único quanto na linha da fila.
fn version_conflict_message(
    running_keys: &HashSet<Option<String>>,
    target_version_id: &Option<String>,
    allow_launch_on_open_version: bool,
) -> String {
    let blocking: HashSet<Option<String>> = running_keys
        .iter()
        .filter(|key| *key != target_version_id)
        .cloned()
        .collect();
    let target = version_display_name(target_version_id);
    let keep = if running_keys.contains(target_version_id) {
        format!(" Clients already on {target} can stay open.")
    } else {
        String::new()
    };
    // O toggle só resolveria se o alvo já estiver aberto; aí a frase o aponta.
    let toggle = if !allow_launch_on_open_version && running_keys.contains(target_version_id) {
        " Or turn on \"Allow launching on an already open version\" in Settings > Versions."
    } else {
        ""
    };
    format!(
        "A Roblox client is already running on a different Roblox version. This account launches on {target}; close the clients on {} before launching it.{keep}{toggle} Concurrent multi-version support is planned for a future update.",
        running_version_names(&blocking).join(", ")
    )
}

/// How long to wait for the new client's PID. A Full-isolation launch has to
/// download Roblox again first, which is far slower than a normal start.
fn pid_wait_seconds(isolation_wipes_install: bool) -> u64 {
    if isolation_wipes_install {
        180
    } else {
        client_start_wait_seconds()
    }
}

/// O prazo normal para o cliente aparecer. O bootstrapper mostra a tela dele e
/// pode atualizar o Roblox antes de abrir, então ganha mais tempo.
pub(crate) fn client_start_wait_seconds() -> u64 {
    #[cfg(target_os = "windows")]
    if matches!(platform::windows::bootstrapper_launch(), platform::windows::BootstrapperLaunch::Through(_)) {
        return 120;
    }
    12
}

/// O erro da conta na fila quando o cliente abriu mas o PID não apareceu a
/// tempo (D5: em inglês, como a linha do log; a tela traduz).
const PID_NOT_DETECTED: &str = "PID not detected in the expected time";

/// D2: o cliente anterior desta conta não fechou (AutoCloseLastProcess). O
/// launch segue — é o que a pessoa pediu ao clicar — e o log avisa.
#[cfg(target_os = "windows")]
fn previous_client_still_open_log() -> LogMsg {
    log_msg!("The previous Roblox window of this account did not close, so another one is opening anyway")
}

/// Os padrões por grupo (`General.GroupDefaults`) não puderam ser lidos: o
/// launch segue com o global e o log avisa (regra nº 1).
#[cfg(target_os = "windows")]
fn group_defaults_unreadable_log() -> LogMsg {
    log_msg!("Group defaults are unreadable; this launch uses the global settings")
}

/// Marca no catálogo a hora em que uma versão `canal:hash` foi aberta.
#[cfg(target_os = "windows")]
fn touch_catalog_version(catalog: &data::versions::VersionsCatalogStore, version_id: Option<&str>) {
    if let Some((channel, hash)) = version_id.and_then(|id| id.split_once(':')) {
        catalog.touch_launched(channel, hash);
    }
}

/// `AccountJoinDelay` as seconds, with no floor applied yet.
///
/// The raw INI text is parsed as a number: a fraction ("2.5", left by the old
/// `step=0.5` field) rounds up instead of silently falling back to 8 s. A
/// negative, non-finite, unreadable or absurdly large value (a hand-edited
/// INI) falls back to the default, exactly like a missing key — it used to
/// wrap around to `u64::MAX` and freeze the multi-launch queue.
fn configured_join_delay_seconds(raw: Option<&str>) -> u64 {
    raw.and_then(|text| text.trim().parse::<f64>().ok())
        .filter(|value| value.is_finite() && *value >= 0.0 && *value <= MAX_JOIN_DELAY_SECS as f64)
        .map(|value| value.ceil() as u64)
        .unwrap_or(DEFAULT_JOIN_DELAY_SECS)
}

/// Seconds to space multi-account launches by, never below the technical floor.
fn effective_join_delay_seconds(raw: Option<&str>) -> u64 {
    configured_join_delay_seconds(raw).max(MIN_JOIN_GAP_SECS)
}

/// `AccountJoinDelay` cru do INI (vazio = ausente).
fn join_delay_setting(settings: &SettingsStore) -> String {
    settings.get_string("General", "AccountJoinDelay")
}

/// The range of the gap between two accounts (Random option,
/// docs/features/random-timing.md): `AccountJoinDelay` is the minimum and
/// `AccountJoinDelayMax` the top when `AccountJoinDelayRandom` is on. Off, empty
/// or not above the minimum = the fixed delay of before.
fn join_delay_span(min_delay: u64, random_on: bool, max_raw: &str) -> random_timing::Span {
    random_timing::Span::new(min_delay, random_timing::max_from_settings(random_on, max_raw))
}

/// A delay for the next gap: the fixed one, or a fresh draw from the range.
fn join_delay_for_gap(settings: &SettingsStore, min_delay: u64) -> u64 {
    join_delay_span(
        min_delay,
        settings.get_bool("General", "AccountJoinDelayRandom"),
        &settings.get_string("General", "AccountJoinDelayMax"),
    )
    .pick()
}

/// A small randomized tail on the inter-account gap, so launches are neither
/// back-to-back nor perfectly periodic.
fn launch_jitter_ms(subsec_millis: u32) -> u64 {
    300 + (subsec_millis as u64) % 1200
}

/// Gap before the next account: the configured delay measured from the *start*
/// of this account's launch, minus the time already spent, but never below
/// `MIN_RESIDUAL_GAP_MS`, plus jitter.
fn next_account_wait(
    delay_seconds: u64,
    elapsed: std::time::Duration,
    jitter_ms: u64,
) -> std::time::Duration {
    std::time::Duration::from_secs(delay_seconds)
        .saturating_sub(elapsed)
        .max(std::time::Duration::from_millis(MIN_RESIDUAL_GAP_MS))
        + std::time::Duration::from_millis(jitter_ms)
}

/// Teto da espera pelo jogo (`General.WaitForGameJoin`), contado do início do
/// launch da conta: passado isto, a fila segue mesmo sem a conta ter entrado.
/// Um `AccountJoinDelay` maior que isto vira o teto.
const JOIN_WAIT_CAP_SECS: u64 = 20;

/// O que o log do cliente (commands/client_health.rs) diz da conta que acabou
/// de abrir, para a fila decidir se já pode seguir.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum JoinSignal {
    /// O log do cliente não foi achado (ou ele caiu): vale a espera fixa de sempre.
    NoLog,
    /// O log foi achado e a conta ainda não entrou no jogo.
    Loading,
    /// O log diz que a conta entrou no jogo.
    InGame,
    /// O log diz que o Roblox recusou a entrada (403/429/525): não vai entrar,
    /// e a fila desacelera (commands/launch_rate_limit.rs).
    Refused,
}

/// Os três prazos da espera pelo jogo, todos contados como a espera fixa (do
/// início do launch da conta, com o mesmo resíduo mínimo e o mesmo jitter):
/// `floor` é o piso (o atraso salvo, no máximo 8 s; nunca segue antes), `fixed` é a espera de
/// sempre (vale sem log) e `cap` é o teto.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct JoinWaitPlan {
    floor: std::time::Duration,
    fixed: std::time::Duration,
    cap: std::time::Duration,
}

fn join_wait_plan(delay_seconds: u64, elapsed: std::time::Duration, jitter_ms: u64) -> JoinWaitPlan {
    JoinWaitPlan {
        floor: next_account_wait(delay_seconds.min(JOIN_SIGNAL_FLOOR_SECS), elapsed, jitter_ms),
        fixed: next_account_wait(delay_seconds, elapsed, jitter_ms),
        cap: next_account_wait(JOIN_WAIT_CAP_SECS.max(delay_seconds), elapsed, jitter_ms),
    }
}

/// A fila já pode seguir para a próxima conta? Nunca antes do piso
/// de espaçamento; com o log achado, assim que a conta entrar no jogo (ou no
/// teto); sem log, na espera fixa de sempre.
fn join_wait_done(waited: std::time::Duration, plan: JoinWaitPlan, signal: JoinSignal) -> bool {
    if waited < plan.floor {
        return false;
    }
    match signal {
        JoinSignal::InGame | JoinSignal::Refused => true,
        JoinSignal::NoLog => waited >= plan.fixed,
        JoinSignal::Loading => waited >= plan.cap,
    }
}

/// O sinal do log para o cliente `pid` da conta, com a recusa do Roblox lida
/// no log (`refused`) valendo só enquanto a conta não está em jogo.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn join_signal_with_refusal(view: Option<&ClientHealthView>, refused: bool) -> JoinSignal {
    if refused && !view.is_some_and(|v| v.in_game) {
        return JoinSignal::Refused;
    }
    join_signal_from(view)
}

/// O sinal do log para o cliente `pid` da conta. Queda também vira `NoLog`:
/// ela não vai entrar, então vale a espera fixa.
fn join_signal_from(view: Option<&ClientHealthView>) -> JoinSignal {
    match view {
        Some(view) if view.log_found && view.in_game => JoinSignal::InGame,
        Some(view) if view.log_found && view.drop.is_none() && !view.exited => JoinSignal::Loading,
        _ => JoinSignal::NoLog,
    }
}

/// Tamanho da fatia da espera entre contas. A espera inteira num `sleep` só não
/// dá chance de olhar a fila: enquanto ela dorme, o painel mostra "0 na fila" e
/// o app recusa qualquer launch novo. Curta o suficiente para o usuário não
/// sentir, longa o suficiente para não virar espera ocupada.
const WAIT_SLICE: std::time::Duration = std::time::Duration::from_millis(250);

/// A próxima fatia a dormir: nunca passa do que falta, senão o gap
/// de espaçamento cresceria além do calculado.
fn next_wait_slice(remaining: std::time::Duration) -> std::time::Duration {
    remaining.min(WAIT_SLICE)
}

/// Continua esperando a próxima conta? Só enquanto sobra tempo do intervalo
/// de espaçamento, ninguém cancelou e ainda há conta esperando a vez. As três
/// condições existem por um motivo cada: sem a terceira o app fica preso depois
/// de o usuário parar a fila; sem a segunda, o "Close All Roblox" não encurta a
/// espera; sem a primeira, não é espera, é laço infinito.
fn keep_waiting_for_next_account(
    remaining: std::time::Duration,
    cancelled: bool,
    queued: usize,
) -> bool {
    !remaining.is_zero() && !cancelled && queued > 0
}

/// O que fazer com quem ainda espera a vez quando um cliente entra como outra
/// conta do Roblox (`General.WrongAccountQueue`). Pedido do dono (31/10/2026):
/// a fila parava sozinha e era preciso pedir as contas de novo; o padrão agora
/// é perguntar, com "não perguntar de novo" que grava a resposta aqui.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WrongAccountQueue {
    Ask,
    Continue,
    Stop,
}

impl WrongAccountQueue {
    fn from_setting(value: &str) -> Self {
        match value.trim() {
            "continue" => Self::Continue,
            "stop" => Self::Stop,
            _ => Self::Ask,
        }
    }
}

/// A pergunta "continuar a fila?" espera a pessoa: a próxima conta não abre.
static LAUNCH_QUEUE_HELD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn hold_launch_queue() {
    LAUNCH_QUEUE_HELD.store(true, std::sync::atomic::Ordering::SeqCst);
}

fn release_launch_queue() {
    LAUNCH_QUEUE_HELD.store(false, std::sync::atomic::Ordering::SeqCst);
}

/// Alguma conta (de qualquer lote) ainda espera a vez.
fn launch_queue_has_queued() -> bool {
    with_launch_queue(|queue| {
        queue
            .entries
            .iter()
            .any(|entry| entry.state == LaunchQueueState::Queued)
    })
    .0
}

fn launch_queue_busy() -> bool {
    with_launch_queue(|queue| {
        queue
            .entries
            .iter()
            .any(|entry| matches!(entry.state, LaunchQueueState::Queued | LaunchQueueState::Launching))
    })
    .0
}

/// Resposta da pergunta da conta errada (`roblox-client-wrong-account` com
/// `queueAsked`). `remember` ("não perguntar de novo") grava a resposta em
/// `General.WrongAccountQueue`, que a pessoa muda depois em Settings › Launch.
/// Nenhum cliente é fechado em caso nenhum.
#[tauri::command]
fn answer_wrong_account_queue(
    app: AppHandle,
    settings: tauri::State<'_, SettingsStore>,
    keep_launching: bool,
    remember: bool,
) {
    if remember {
        let value = if keep_launching { "continue" } else { "stop" };
        let _ = settings.set("General", "WrongAccountQueue", value);
    }
    if !keep_launching {
        launch_queue_cancel_all_queued(&app);
    }
    release_launch_queue();
}

/// Segura a próxima conta enquanto a pergunta da conta errada espera. Sai
/// quando a pessoa responde, quando não sobra ninguém na fila (Stop, "não")
/// ou quando tudo é cancelado — nesses dois últimos, a trava sai junto.
async fn wait_while_launch_queue_held(sequence: &LaunchSequenceGuard, cancelled: impl Fn() -> bool) {
    while LAUNCH_QUEUE_HELD.load(std::sync::atomic::Ordering::SeqCst) {
        if cancelled() || sequence.queued_count() == 0 {
            release_launch_queue();
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    }
}

/// Segura a próxima conta enquanto a pessoa pausou a fila (ideia 52). Sai
/// quando ela retoma, quando não sobra ninguém na fila ("Stop queue") ou num
/// "Close All Roblox". Ninguém muda de lugar enquanto isso.
async fn wait_while_launch_queue_paused(sequence: &LaunchSequenceGuard, cancelled: impl Fn() -> bool) {
    while sequence.is_paused() {
        if cancelled() || sequence.queued_count() == 0 {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    }
}

/// Dorme `wait` em fatias e volta assim que não houver mais conta esperando a vez
/// nesta sequência (fila parada pelo usuário, ou outro lote assumiu) ou o
/// cancelamento global chegar.
///
/// A reserva continua sendo solta só pelo `Drop` do dono — isto não libera nada,
/// só encurta a janela em que a tela diz "acabou" e o app diz "ainda estou
/// lançando".
async fn wait_before_next_account(
    sequence: &LaunchSequenceGuard,
    wait: std::time::Duration,
    cancelled: impl Fn() -> bool,
) {
    let deadline = std::time::Instant::now() + wait;
    loop {
        let remaining = deadline.saturating_duration_since(std::time::Instant::now());
        if !keep_waiting_for_next_account(remaining, cancelled(), sequence.queued_count()) {
            return;
        }
        tokio::time::sleep(next_wait_slice(remaining)).await;
    }
}

/// Espera a conta que acabou de abrir entrar no jogo (`General.WaitForGameJoin`):
/// segue assim que o log disser que ela entrou, sem passar do piso
/// de espaçamento nem do teto. Sai também quando a fila para ou é cancelada,
/// como `wait_before_next_account`. Devolve o último sinal do log (`InGame`:
/// entrou; `Refused`: o Roblox recusou a entrada).
async fn wait_for_game_join(
    sequence: &LaunchSequenceGuard,
    plan: JoinWaitPlan,
    signal: impl Fn() -> JoinSignal,
    cancelled: impl Fn() -> bool,
) -> JoinSignal {
    let started = std::time::Instant::now();
    loop {
        let waited = started.elapsed();
        let now = signal();
        if join_wait_done(waited, plan, now) {
            return now;
        }
        let remaining = plan.cap.saturating_sub(waited);
        if !keep_waiting_for_next_account(remaining, cancelled(), sequence.queued_count()) {
            return now;
        }
        tokio::time::sleep(next_wait_slice(remaining)).await;
    }
}

/// Picks a pseudo-random public server from the list (no RNG dependency).
fn shuffle_server_index(nanos: u128, server_count: usize) -> usize {
    (nanos as usize) % server_count
}

/// Escolhe o servidor do sorteio: só os que têm vaga e, entre eles, os que
/// nenhuma outra conta recebeu (`taken`). Quando todos com vaga já foram dados
/// (jogo com poucos servidores), repete um em vez de desistir.
fn pick_shuffle_server(
    servers: &[api::roblox::ServerData],
    taken: &std::collections::HashSet<String>,
    nanos: u128,
) -> Option<String> {
    let open: Vec<&api::roblox::ServerData> = servers
        .iter()
        .filter(|s| s.max_players > 0 && s.playing < s.max_players)
        .collect();
    let fresh: Vec<&api::roblox::ServerData> =
        open.iter().copied().filter(|s| !taken.contains(&s.id)).collect();
    let pool = if fresh.is_empty() { open } else { fresh };
    if pool.is_empty() {
        return None;
    }
    Some(pool[shuffle_server_index(nanos, pool.len())].id.clone())
}

/// Por quanto tempo um servidor sorteado fica reservado para a conta que o
/// recebeu: cobre um lote inteiro de launches (com o espaçamento entre contas)
/// sem prender o servidor para sempre.
const SHUFFLE_ASSIGNMENT_TTL: std::time::Duration = std::time::Duration::from_secs(15 * 60);

/// Servidores já sorteados por jogo. Antes cada conta sorteava sozinha, sem
/// saber das outras, e num lote duas ou mais caíam no mesmo servidor.
#[derive(Default)]
struct ShuffleAssignments {
    by_place: std::collections::HashMap<i64, Vec<(String, std::time::Instant)>>,
}

impl ShuffleAssignments {
    fn pick(
        &mut self,
        place_id: i64,
        servers: &[api::roblox::ServerData],
        nanos: u128,
        now: std::time::Instant,
    ) -> Option<String> {
        let given = self.by_place.entry(place_id).or_default();
        given.retain(|(_, at)| now.saturating_duration_since(*at) < SHUFFLE_ASSIGNMENT_TTL);
        let taken = given.iter().map(|(id, _)| id.clone()).collect();
        let job = pick_shuffle_server(servers, &taken, nanos)?;
        given.push((job.clone(), now));
        Some(job)
    }
}

static SHUFFLE_ASSIGNMENTS: std::sync::LazyLock<std::sync::Mutex<ShuffleAssignments>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(ShuffleAssignments::default()));

/// Did the frontend ask for `shuffleJob`? The argument is optional so older
/// callers (and any `invoke` that omits the field) keep working — a missing
/// value means "don't shuffle".
fn shuffle_job_requested(shuffle_job: Option<bool>) -> bool {
    shuffle_job.unwrap_or(false)
}

/// Shuffling only makes sense when the user did not pick a server: an explicit
/// Job ID wins, and "follow user" resolves the server on its own.
fn should_shuffle_server(shuffle_job: bool, follow_user: bool, job_id: &str) -> bool {
    shuffle_job && !follow_user && job_id.trim().is_empty()
}

/// O retângulo é de uma janela de verdade? O Windows põe a janela minimizada em
/// (-32000, -32000) com ~160x28, e é isso que `GetWindowRect` devolve: gravar
/// isso como "a posição da conta" mandava a janela do launch seguinte para fora
/// da tela, no tamanho mínimo. Coordenadas negativas comuns (um monitor à
/// esquerda ou acima do principal) são válidas.
fn window_rect_is_usable(x: i32, y: i32, w: i32, h: i32) -> bool {
    const MINIMIZED_AXIS: i32 = -30000;
    const MAX_SIDE: i32 = 30000;
    x > MINIMIZED_AXIS && y > MINIMIZED_AXIS && (1..=MAX_SIDE).contains(&w) && (1..=MAX_SIDE).contains(&h)
}

/// The saved window rectangle of an account, or `None` when any part is
/// missing or unparsable (a half-applied rectangle would misplace the window),
/// or when it is the placeholder of a minimized window (`window_rect_is_usable`
/// — dado já gravado por versões antigas, ignorado em vez de aplicado).
fn window_rect_from_fields(
    fields: &std::collections::HashMap<String, String>,
) -> Option<(i32, i32, i32, i32)> {
    let x = fields.get("Window_Position_X")?.parse::<i32>().ok()?;
    let y = fields.get("Window_Position_Y")?.parse::<i32>().ok()?;
    let w = fields.get("Window_Width")?.parse::<i32>().ok()?;
    let h = fields.get("Window_Height")?.parse::<i32>().ok()?;
    window_rect_is_usable(x, y, w, h).then_some((x, y, w, h))
}

// ---------------------------------------------------------------------------
// Fila de launch observável
// ---------------------------------------------------------------------------
//
// O launch múltiplo sempre foi uma caixa preta: a UI só sabia "conta 3 de 16".
// Para pular uma conta ou parar o resto da fila, o usuário precisava do
// "Close All Roblox" — que mata também os clientes que já entraram.
//
// A fila abaixo publica o estado de cada conta do lote (evento `launch-queue`)
// e aceita dois cancelamentos que **nunca** fecham cliente nenhum:
//
// * `cancel_account_launch` — pula UMA conta que ainda não foi lançada;
// * `stop_launch_queue`     — pula todas as que ainda estão na fila.
//
// Uma conta em andamento (`launching`) não é abortada — não dá para desfazer o
// auth ticket no meio — e uma que já entrou (`done`) continua aberta. Isso é
// deliberadamente diferente de `cancel_launch` / `cmd_kill_all_roblox`, que
// seguem matando tudo.
//
// A lógica é pura (`LaunchQueue`, sem `AppHandle`) e a emissão do evento fica
// nos wrappers `launch_queue_*`, para os testes não precisarem de um app Tauri.

/// Estado de uma conta dentro do lote atual.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
enum LaunchQueueState {
    Queued,
    Launching,
    Done,
    Failed,
    Cancelled,
}

impl LaunchQueueState {
    /// Estados finais: uma vez neles, a conta não volta atrás. É a guarda
    /// contra transição fora de ordem (ex.: o `failed` do wrapper do launch
    /// único chegando depois do `done` que o corpo já marcou).
    fn is_terminal(self) -> bool {
        matches!(self, Self::Done | Self::Failed | Self::Cancelled)
    }
}

/// Tudo o que um launch pediu para UMA conta: o alvo e as opções. Fica guardado
/// em cada entrada da fila porque um lote que entra no fim de uma fila em
/// andamento (`LaunchQueue::admit`) tem de abrir exatamente como abriria
/// sozinho — o jogo B não pode herdar o jogo, o VIP nem o launch data do lote A.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct LaunchRequest {
    place_id: i64,
    /// Job ID cru, como o comando recebeu (pode ser `vip:<código>`).
    job_id: String,
    launch_data: String,
    follow_user: bool,
    join_vip: bool,
    link_code: String,
    /// Sortear um servidor público por conta (`shuffleJob`).
    shuffle_job: bool,
    /// Entrar **seguindo** este usuário (`RequestFollowUser`), como o Roblox
    /// Account Manager antigo fazia ao "entrar pelo amigo": o Roblox põe a
    /// conta no servidor do amigo. `place_id` continua sendo o jogo dele (fila,
    /// reconexão e Rejoin usam o jogo de verdade); só o link de entrada usa o
    /// usuário. Ver docs/features/friends.md ("Entrar seguindo o amigo").
    follow_user_id: Option<i64>,
    /// Ninguém clicou (preset agendado, reserva da reconexão): na versão velha vale a última resposta da pessoa.
    unattended: bool,
    /// O clique que pediu (`next_launch_batch`): as contas dele recebem uma pergunta por versão velha.
    batch: u64,
    /// Pedido vindo do acesso remoto (celular): nunca fecha cliente de outra
    /// conta, nem pelo opt-in `AutoCloseRobloxForMultiRbx` (`effective_auto_close`).
    remote: bool,
    /// O Job ID foi escolhido sozinho pela tela (preferência de servidor): a
    /// fila confere a vaga antes de cada conta e troca de servidor quando
    /// enche (commands/launch_batch_server.rs). `None` = Job ID como veio.
    auto_server: Option<AutoServerPick>,
    /// A escolha de build deste pedido (item 17, launch_shared.rs): "No" na
    /// pergunta de atualização = abrir a build instalada. Padrão = o fluxo de hoje.
    build: LaunchBuildChoice,
}

tokio::task_local! {
    /// O lote do launch pedido pelo celular (`phone_remote.rs`): `launch_multiple`
    /// o lê no começo e marca as entradas dele como remotas, com este id de lote.
    static REMOTE_LAUNCH_BATCH: u64;
}

/// O lote do pedido remoto em andamento nesta tarefa, se houver.
fn remote_launch_batch() -> Option<u64> {
    REMOTE_LAUNCH_BATCH.try_with(|batch| *batch).ok()
}

/// O opt-in `AutoCloseRobloxForMultiRbx` vale para o clique da pessoa no PC, nunca
/// para um pedido remoto: o perfil do celular pode não ter direito às outras contas.
fn effective_auto_close(setting: bool, request: &LaunchRequest) -> bool {
    setting && !request.remote
}

impl LaunchRequest {
    /// Como este pedido trata uma versão velha do catálogo (`resolve_launch_install`).
    fn outdated_prompt(&self) -> OutdatedPrompt {
        if self.unattended {
            OutdatedPrompt::Unattended { can_ask: true, attempt: 1 }
        } else {
            OutdatedPrompt::Manual { batch: self.batch }
        }
    }
}

/// O usuário a seguir, se o pedido for "entrar seguindo" (id válido).
fn follow_target(request: &LaunchRequest) -> Option<i64> {
    request.follow_user_id.filter(|id| *id > 0)
}

/// Uma conta da fila, do jeito que o frontend lê (`LaunchQueueEntry`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all(serialize = "camelCase"))]
struct LaunchQueueEntry {
    user_id: i64,
    state: LaunchQueueState,
    error: Option<String>,
    updated_at_ms: u64,
    /// O jogo **desta** conta: a fila pode misturar jogos quando um lote entra
    /// no fim de outro.
    place_id: i64,
    job_id: String,
    /// O pedido inteiro, para o laço do dono lançar a conta com ele. Não vai
    /// para a tela (launch data e código de servidor privado ficam no backend).
    #[serde(skip)]
    request: LaunchRequest,
    /// Quantas vezes a conta voltou para a fila por um 429 do ticket
    /// (commands/launch_rate_limit.rs).
    #[serde(skip)]
    rate_limit_tries: u32,
}

impl LaunchQueueEntry {
    fn queued(user_id: i64, request: &LaunchRequest, now_ms: u64) -> Self {
        Self {
            user_id,
            state: LaunchQueueState::Queued,
            error: None,
            updated_at_ms: now_ms,
            place_id: request.place_id,
            job_id: request.job_id.clone(),
            request: request.clone(),
            rate_limit_tries: 0,
        }
    }
}

/// Resposta da fila a um launch pedido pelo usuário (`LaunchQueue::admit`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Admission {
    /// A fila estava livre: este launch é o dono da sequência (a geração).
    Started(u64),
    /// Havia uma sequência rodando e o lote entrou no fim dela. `added` não
    /// conta quem já estava esperando a vez (não entra duas vezes).
    Appended { added: usize },
    /// A sequência que roda não aceita lote no fim (a da reconexão automática,
    /// que não tem laço para lançar mais ninguém): recusa.
    Busy,
    /// A sequência que roda já decidiu acabar, mas o dono ainda não soltou a
    /// reserva. Passa em milissegundos — quem chega espera e tenta de novo.
    Closing,
}

/// A próxima conta que o laço do dono deve lançar, com o pedido dela e a
/// posição na fila (para o "conta 3/5" do log e do progresso).
#[derive(Debug, Clone, PartialEq, Eq)]
struct NextLaunch {
    user_id: i64,
    request: LaunchRequest,
    index: usize,
    total: usize,
}

/// Snapshot completo da fila (`LaunchQueuePayload`): é o retorno de
/// `get_launch_queue` e o payload do evento `launch-queue`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all(serialize = "camelCase"))]
struct LaunchQueuePayload {
    entries: Vec<LaunchQueueEntry>,
    active: bool,
    paused: bool,
    /// O alvo do lote que abriu a sequência.
    place_id: i64,
    job_id: String,
}

/// Estado puro da fila. Sem I/O, sem Tauri — tudo aqui é testável direto.
#[derive(Debug, Default)]
struct LaunchQueue {
    entries: Vec<LaunchQueueEntry>,
    active: bool,
    place_id: i64,
    job_id: String,
    /// Número da sequência atual. Cresce a cada reserva aceita e é o "dono" da
    /// fila: todo helper chamado de dentro do launch passa a sua geração, e
    /// qualquer ação de um lote que já não é o atual é ignorada.
    ///
    /// Sem isto, o laço de um lote antigo — que pode estar dormindo o intervalo
    /// de espaçamento ou o perfil pós-launch — apagava a fila do lote novo ao
    /// sair, e ainda lançava as próprias contas restantes em paralelo com ele.
    generation: u64,
    /// Reserva tomada. Só o dono a solta (no `Drop` do guard), nunca o estado
    /// das entradas: uma fila momentaneamente toda terminal **não** significa
    /// que o laço acabou.
    reserved: bool,
    /// O dono tem um laço que pega a próxima conta da fila (`next_or_finish`)?
    /// Só então um lote novo pode entrar no fim. A reconexão automática reserva
    /// sem laço nenhum (`try_start`): lote durante ela continua recusado.
    appendable: bool,
    /// Ainda aceita lote no fim? Cai quando o laço decide acabar (sob o mesmo
    /// lock em que viu a fila vazia) e no "Close All Roblox" — senão um lote
    /// entraria num laço que já saiu, ou num que vai cancelar tudo ao acordar.
    accepting: bool,
    /// Fila pausada pela pessoa (ideia 52): o laço não pega a próxima conta
    /// até retomar. Ninguém sai do lugar; a pausa acaba com a sequência.
    paused: bool,
    /// 429 do Roblox nesta sequência (commands/launch_rate_limit.rs): até
    /// quando a próxima conta espera, quantos 429 seguidos e se o aviso já saiu.
    rate_limit_until_ms: u64,
    rate_limit_streak: u32,
    rate_limit_noticed: bool,
}

impl LaunchQueue {
    /// A fila ainda é a deste lote? É a pergunta que separa "o dono agindo" de
    /// "um lote que já foi substituído tentando agir".
    fn is_owner(&self, generation: u64) -> bool {
        self.reserved && self.generation == generation
    }

    /// Reserva a fila para este lote e devolve a geração dele; devolve `None` —
    /// sem tocar em nada — quando já há sequência reservada. É a reserva da
    /// reconexão automática: ela não tem laço para lançar quem entrasse depois,
    /// então a sequência dela **não** aceita lote no fim (ver `admit`).
    ///
    /// A reserva cobre as contas **todas** aqui, antes de qualquer launch:
    /// reservar conta a conta dentro do laço deixaria uma segunda sequência
    /// entrar no meio da primeira, e as duas disputariam o mutex do Multi
    /// Roblox, o registro e o `ClientAppSettings.json` (que é global por pasta
    /// de versão).
    ///
    /// Lote vazio não é sequência e não reserva nada: travar a fila por um lote
    /// que não vai abrir cliente nenhum seria travar o app por nada.
    #[allow(dead_code)]
    fn try_start(
        &mut self,
        user_ids: &[i64],
        place_id: i64,
        job_id: &str,
        now_ms: u64,
    ) -> Option<u64> {
        if self.reserved || user_ids.is_empty() {
            return None;
        }
        let request = LaunchRequest {
            place_id,
            job_id: job_id.to_string(),
            unattended: true,
            ..LaunchRequest::default()
        };
        Some(self.reserve(user_ids, &request, false, now_ms))
    }

    fn reserve(&mut self, user_ids: &[i64], request: &LaunchRequest, appendable: bool, now_ms: u64) -> u64 {
        self.generation = self.generation.wrapping_add(1);
        self.reserved = true;
        self.paused = false;
        self.rate_limit_until_ms = 0;
        self.rate_limit_streak = 0;
        self.rate_limit_noticed = false;
        self.appendable = appendable;
        self.accepting = appendable;
        self.start(user_ids, request, now_ms);
        self.generation
    }

    /// A porta de entrada de um launch pedido pelo usuário (uma conta ou um
    /// lote). Fila livre: reserva a sequência, como `try_start`. Fila rodando:
    /// o lote entra **no fim da mesma fila** e o laço do dono o lança na vez
    /// dele — continua uma sequência só, então os motivos de não rodar duas (o
    /// mutex do Multi Roblox, o registro, o `ClientAppSettings.json`) seguem
    /// valendo.
    ///
    /// Antes um segundo launch era recusado com um toast fácil de perder, e
    /// nada entrava na fila: o dono lançava 3 contas no jogo A, mandava mais 2
    /// para o jogo B durante a fila, e as 2 simplesmente não abriam.
    ///
    /// Conta que já espera a vez (`queued`/`launching`) não entra de novo; uma
    /// que já terminou neste lote volta para o fim, sem linha duplicada.
    /// Esta conta abriu (`done`) há menos de `RELAUNCH_GUARD_MS`?
    fn just_launched(&self, user_id: i64, now_ms: u64) -> bool {
        self.entries.iter().any(|entry| {
            entry.user_id == user_id
                && entry.state == LaunchQueueState::Done
                && now_ms.saturating_sub(entry.updated_at_ms) < RELAUNCH_GUARD_MS
        })
    }

    /// `admit`, mas sem reabrir uma conta que **acabou de abrir e continua
    /// rodando** (`still_running`). Duplo clique abria duas janelas da mesma
    /// conta e o Roblox derrubava uma (erro 276). Conta cujo cliente já fechou
    /// ("Reiniciar") passa direto, mesmo dentro da janela. Lote em que todas
    /// foram filtradas volta como `Appended { added: 0 }` ("já está abrindo").
    fn admit_guarded(
        &mut self,
        user_ids: &[i64],
        request: &LaunchRequest,
        now_ms: u64,
        still_running: &dyn Fn(i64) -> bool,
    ) -> Admission {
        let fresh: Vec<i64> = user_ids
            .iter()
            .copied()
            .filter(|&id| !(self.just_launched(id, now_ms) && still_running(id)))
            .collect();
        if fresh.is_empty() {
            return Admission::Appended { added: 0 };
        }
        self.admit(&fresh, request, now_ms)
    }

    fn admit(&mut self, user_ids: &[i64], request: &LaunchRequest, now_ms: u64) -> Admission {
        if user_ids.is_empty() {
            return Admission::Appended { added: 0 };
        }
        if !self.reserved {
            return Admission::Started(self.reserve(user_ids, request, true, now_ms));
        }
        if !self.appendable {
            return Admission::Busy;
        }
        if !self.accepting {
            return Admission::Closing;
        }
        let mut added = 0;
        for &user_id in user_ids {
            match self.state_of(user_id) {
                Some(state) if !state.is_terminal() => continue,
                Some(_) => self.entries.retain(|entry| entry.user_id != user_id),
                None => {}
            }
            self.entries.push(LaunchQueueEntry::queued(user_id, request, now_ms));
            added += 1;
        }
        Admission::Appended { added }
    }

    /// A próxima conta para o laço do dono lançar — a primeira `queued` da fila
    /// **compartilhada**, não da lista que o comando recebeu, para quem entrou
    /// no meio também ser lançado. Sem nenhuma, a sequência acaba aqui mesmo,
    /// sob o mesmo lock: a fila deixa de ser ativa e para de aceitar lote, e um
    /// launch que chegar depois espera a reserva cair e abre a sua.
    ///
    /// Um laço que já não é o dono não recebe nada e não fecha nada.
    fn next_or_finish(&mut self, generation: u64) -> Option<NextLaunch> {
        if !self.is_owner(generation) {
            return None;
        }
        let total = self.entries.len();
        let found = self
            .entries
            .iter()
            .enumerate()
            .find(|(_, entry)| entry.state == LaunchQueueState::Queued)
            .map(|(index, entry)| NextLaunch {
                user_id: entry.user_id,
                request: entry.request.clone(),
                index,
                total,
            });
        if found.is_none() {
            self.accepting = false;
            self.active = false;
        }
        found
    }

    /// "Close All Roblox": o laço vai cancelar o resto quando acordar, então um
    /// lote que entrasse agora seria cancelado sem nunca ser tentado. Quem
    /// chegar espera a reserva cair (ou é recusado, se demorar).
    fn close_to_appends(&mut self) {
        self.accepting = false;
    }

    /// Solta a reserva: fecha toda conta que não chegou a estado final
    /// (`queued` nunca foi tentada, `launching` acabou sem resposta) e desativa
    /// a fila. Devolve se algo mudou, para o chamador só emitir evento quando há
    /// novidade.
    ///
    /// É o ponto único de saída da sequência — chamado pelo `Drop` da reserva —,
    /// então vale para o lote que terminou, para o que falhou no meio, para o
    /// que o usuário cancelou e para o erro que abortou tudo. **Só o dono
    /// libera:** um lote antigo saindo depois que outro assumiu não pode apagar
    /// a fila de quem entrou.
    fn release(&mut self, generation: u64, now_ms: u64) -> bool {
        if !self.is_owner(generation) {
            return false;
        }
        self.reserved = false;
        self.appendable = false;
        self.accepting = false;
        self.paused = false;
        for entry in self.entries.iter_mut() {
            if entry.state.is_terminal() {
                continue;
            }
            entry.state = if entry.state == LaunchQueueState::Launching {
                // A conta estava no meio do trabalho e o comando voltou sem
                // dizer no que deu: não dá para afirmar que entrou.
                entry.error = Some("The launch stopped before it finished".to_string());
                LaunchQueueState::Failed
            } else {
                // A nota do 429 (launch_rate_limit.rs) não fica numa linha cancelada.
                entry.error = None;
                LaunchQueueState::Cancelled
            };
            entry.updated_at_ms = now_ms;
        }
        self.active = false;
        // A reserva mudou de mão: o snapshot precisa sair de qualquer jeito.
        true
    }

    /// Começa uma sequência nova. A fila é **por sequência**: a anterior é
    /// descartada inteira, porque a UI mostra sempre a atual (os lotes que
    /// entram no fim de uma sequência em andamento ficam na mesma fila). Só é
    /// chamada por `reserve`, depois de conferir que a anterior soltou a
    /// reserva. Conta repetida no lote entra uma vez só.
    fn start(&mut self, user_ids: &[i64], request: &LaunchRequest, now_ms: u64) {
        self.entries.clear();
        for &user_id in user_ids {
            if self.state_of(user_id).is_none() {
                self.entries.push(LaunchQueueEntry::queued(user_id, request, now_ms));
            }
        }
        self.active = true;
        self.place_id = request.place_id;
        self.job_id = request.job_id.clone();
    }

    fn state_of(&self, user_id: i64) -> Option<LaunchQueueState> {
        self.entries
            .iter()
            .find(|entry| entry.user_id == user_id)
            .map(|entry| entry.state)
    }

    /// Transição guardada. Devolve `false` — sem tocar em nada — para uma conta
    /// fora da fila, para a transição ao mesmo estado, para qualquer volta a
    /// `queued` e para qualquer tentativa de sair de um estado final.
    fn set_state(
        &mut self,
        user_id: i64,
        state: LaunchQueueState,
        error: Option<String>,
        now_ms: u64,
    ) -> bool {
        if state == LaunchQueueState::Queued {
            return false;
        }
        let Some(entry) = self.entries.iter_mut().find(|entry| entry.user_id == user_id) else {
            return false;
        };
        if entry.state.is_terminal() || entry.state == state {
            return false;
        }
        entry.state = state;
        entry.error = error;
        entry.updated_at_ms = now_ms;
        true
    }

    /// Item 17: o cliente aberto na build velha fechou antes do jogo e o Roblox
    /// foi (ou vai ser) atualizado. A conta volta para `queued` para entrar de
    /// novo, agora na build atual. Só o dono da sequência, e só uma conta que
    /// já saiu da vez (`done`/`failed`); nunca fecha cliente.
    fn requeue_for_roblox_update(&mut self, generation: u64, user_id: i64, now_ms: u64) -> bool {
        if !self.is_owner(generation) {
            return false;
        }
        let Some(entry) = self.entries.iter_mut().find(|entry| entry.user_id == user_id) else {
            return false;
        };
        if !matches!(entry.state, LaunchQueueState::Done | LaunchQueueState::Failed) {
            return false;
        }
        entry.state = LaunchQueueState::Queued;
        entry.error = Some(ROBLOX_UPDATE_QUEUE_NOTE.to_string());
        entry.updated_at_ms = now_ms;
        true
    }

    /// Cancelamento pedido pelo usuário para UMA conta. Só vale para quem ainda
    /// não foi lançada: `launching` não dá para abortar no meio do auth e
    /// `done` já tem cliente aberto — cancelar **nunca** fecha cliente.
    fn request_cancel(&mut self, user_id: i64, now_ms: u64) -> bool {
        if self.state_of(user_id) != Some(LaunchQueueState::Queued) {
            return false;
        }
        self.set_state(user_id, LaunchQueueState::Cancelled, None, now_ms)
    }

    /// Cancela todas as contas que ainda estão `queued` e devolve quantas
    /// foram. Não toca na conta em andamento nem nas que já entraram.
    fn cancel_queued(&mut self, now_ms: u64) -> usize {
        let mut cancelled = 0;
        for entry in self.entries.iter_mut() {
            if entry.state == LaunchQueueState::Queued {
                entry.state = LaunchQueueState::Cancelled;
                entry.error = None;
                entry.updated_at_ms = now_ms;
                cancelled += 1;
            }
        }
        cancelled
    }

    /// Cancela só quem ainda está `queued` **neste lote** (revogar um celular).
    /// Entrada de outro lote para a mesma conta (um clique no PC) fica. Não toca
    /// na conta em andamento nem fecha cliente.
    #[allow(dead_code)]
    fn cancel_queued_in_batch(&mut self, batch: u64, now_ms: u64) -> usize {
        self.cancel_queued_in_batch_where(batch, now_ms, |_| true)
    }

    /// Como `cancel_queued_in_batch`, mas só as contas em que `drop` diz sim
    /// (a conta deixou de ser do perfil enquanto esperava; auditoria A3).
    fn cancel_queued_in_batch_where(&mut self, batch: u64, now_ms: u64, drop: impl Fn(i64) -> bool) -> usize {
        let mut cancelled = 0;
        for entry in self.entries.iter_mut() {
            if entry.state == LaunchQueueState::Queued && entry.request.batch == batch && drop(entry.user_id) {
                entry.state = LaunchQueueState::Cancelled;
                entry.error = None;
                entry.updated_at_ms = now_ms;
                cancelled += 1;
            }
        }
        cancelled
    }

    /// Transição pedida pelo **dono** da sequência. É a mesma de `set_state`,
    /// mas recusada quando a fila já é de outro lote: sem isto, o laço de um
    /// lote antigo reescrevia o estado de uma conta que o lote novo também tem.
    fn set_state_owned(
        &mut self,
        generation: u64,
        user_id: i64,
        state: LaunchQueueState,
        error: Option<String>,
        now_ms: u64,
    ) -> bool {
        if !self.is_owner(generation) {
            return false;
        }
        self.set_state(user_id, state, error, now_ms)
    }

    /// `cancel_queued` do dono da sequência (fim de lote por erro fatal ou por
    /// "Close All Roblox" visto de dentro do laço). Um lote antigo não cancela
    /// as contas de quem entrou depois dele.
    fn cancel_queued_owned(&mut self, generation: u64, now_ms: u64) -> usize {
        if !self.is_owner(generation) {
            return 0;
        }
        self.cancel_queued(now_ms)
    }

    /// Quantas contas **desta** sequência ainda estão esperando a vez. Zero
    /// significa que não há mais nada para lançar — porque o lote acabou, porque
    /// o usuário parou a fila, ou porque outro lote assumiu.
    ///
    /// É o que o laço olha antes e durante a espera entre contas: dormir o
    /// intervalo de espaçamento sem mais ninguém na fila deixava o Painel de Sessão
    /// dizendo "0 na fila", com o Stop desabilitado, enquanto todo launch novo
    /// era recusado por até `AccountJoinDelay` segundos.
    fn queued_count_for(&self, generation: u64) -> usize {
        if !self.is_owner(generation) {
            return 0;
        }
        self.entries
            .iter()
            .filter(|entry| entry.state == LaunchQueueState::Queued)
            .count()
    }

    /// Quantas contas **deste lote** (`LaunchRequest::batch`) ainda esperam a
    /// vez: é para elas que o servidor novo do lote é escolhido.
    fn queued_in_batch_for(&self, generation: u64, batch: u64) -> usize {
        if !self.is_owner(generation) {
            return 0;
        }
        self.entries
            .iter()
            .filter(|entry| entry.state == LaunchQueueState::Queued && entry.request.batch == batch)
            .count()
    }

    #[cfg(test)]
    /// O laço pergunta isto antes de trabalhar numa conta. Devolve `true` para
    /// quem foi cancelado **e** para o caso de a fila não ser mais deste lote:
    /// se outra sequência assumiu, este laço não pode abrir mais cliente nenhum.
    /// O desenho antigo devolvia `false` aqui ("a entrada sumiu, segue o jogo") e
    /// era exatamente por onde duas sequências acabavam lançando juntas.
    fn is_cancelled_for(&self, generation: u64, user_id: i64) -> bool {
        if !self.is_owner(generation) {
            return true;
        }
        self.state_of(user_id) == Some(LaunchQueueState::Cancelled)
    }

    /// Fim do lote: a UI para de mostrar a fila como ativa, mas as entradas
    /// continuam lá para o usuário ver o resultado conta a conta. A reserva
    /// **não** cai aqui — quem a solta é o `Drop` do guard —, e um lote que já
    /// não é o dono não desativa a fila de quem é.
    fn finish(&mut self, generation: u64) -> bool {
        if !self.is_owner(generation) {
            return false;
        }
        // Lote algum entra depois do fim: o laço que o lançaria já saiu.
        self.accepting = false;
        if !self.active {
            return false;
        }
        self.active = false;
        true
    }

    /// Pausa ou retoma a fila. Só há o que pausar com uma sequência rodando.
    /// Devolve se mudou (para só então publicar o evento).
    fn set_paused(&mut self, paused: bool) -> bool {
        if paused && !self.reserved {
            return false;
        }
        if self.paused == paused {
            return false;
        }
        self.paused = paused;
        true
    }

    /// A fila **desta** sequência está pausada?
    fn is_paused_for(&self, generation: u64) -> bool {
        self.is_owner(generation) && self.paused
    }

    fn snapshot(&self) -> LaunchQueuePayload {
        LaunchQueuePayload {
            entries: self.entries.clone(),
            active: self.active,
            paused: self.paused,
            place_id: self.place_id,
            job_id: self.job_id.clone(),
        }
    }
}

static LAUNCH_QUEUE: std::sync::LazyLock<std::sync::Mutex<LaunchQueue>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(LaunchQueue::default()));

fn launch_queue_now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Roda `f` com o lock da fila e devolve o resultado junto com o snapshot já
/// pronto. O lock é solto **antes** de qualquer emissão e nunca atravessa um
/// `.await`: todos os chamadores são síncronos e só emitem depois daqui.
fn with_launch_queue<R>(f: impl FnOnce(&mut LaunchQueue) -> R) -> (R, LaunchQueuePayload) {
    let mut queue = lock_or_recover(&LAUNCH_QUEUE);
    let result = f(&mut queue);
    let snapshot = queue.snapshot();
    drop(queue);
    (result, snapshot)
}

fn emit_launch_queue(app: &tauri::AppHandle, payload: &LaunchQueuePayload) {
    let _ = app.emit("launch-queue", payload);
}

/// O resultado de um lote que acabou de fechar, para o aviso no Discord:
/// (abertas, falharam, canceladas). Só lote de 2 contas ou mais — o launch de
/// uma conta não é "lote".
fn launch_batch_result(entries: &[LaunchQueueEntry]) -> Option<(u32, u32, u32)> {
    if entries.len() < 2 {
        return None;
    }
    let count = |state: LaunchQueueState| entries.iter().filter(|e| e.state == state).count() as u32;
    Some((
        count(LaunchQueueState::Done),
        count(LaunchQueueState::Failed),
        count(LaunchQueueState::Cancelled),
    ))
}

/// A fila acabou de fechar: avisa no Discord (se a caixa estiver ligada).
fn webhook_after_launch_batch(app: &tauri::AppHandle, payload: &LaunchQueuePayload) {
    if let Some((done, failed, cancelled)) = launch_batch_result(&payload.entries) {
        notify_webhook(
            app,
            WebhookEventKind::BatchFinished,
            0,
            Some(WebhookReason::BatchResult { done, failed, cancelled }),
            (payload.place_id > 0).then_some(payload.place_id),
        );
    }
}

/// Código devolvido quando o usuário dispara um launch com outro em andamento.
/// É um código, não uma frase: quem traduz é o frontend
/// (`isLaunchAlreadyActiveError` em `src/utils/robloxErrors.ts`).
const LAUNCH_ALREADY_ACTIVE: &str = "launch-already-active";

/// Janela em que uma conta recém-aberta, com o cliente ainda rodando, não é
/// aberta de novo (ver `LaunchQueue::admit_guarded`): segura o duplo clique sem
/// barrar quem volta a um jogo minutos depois.
const RELAUNCH_GUARD_MS: u64 = 20_000;

/// A reserva da sequência de launch. Enquanto ela existe, nenhuma outra
/// sequência entra; quando sai de escopo, a fila é liberada.
///
/// A liberação é no `Drop` porque os caminhos de saída do launch são muitos —
/// erro por conta, erro que aborta o lote, `?` no meio, cancelamento pelo
/// usuário, `panic` — e uma reserva esquecida em qualquer um deles travaria o
/// app até reiniciar.
struct LaunchSequenceGuard {
    app: tauri::AppHandle,
    /// A geração que este guard reservou. Toda escrita na fila passa por ela, e
    /// é isso que impede um lote antigo de mexer na fila de um lote novo.
    generation: u64,
}

impl Drop for LaunchSequenceGuard {
    fn drop(&mut self) {
        let (changed, payload) =
            with_launch_queue(|queue| queue.release(self.generation, launch_queue_now_ms()));
        if changed {
            emit_launch_queue(&self.app, &payload);
        }
    }
}

/// O que o Painel de Sessão mostra para a conta que voltou para a fila depois
/// de a build velha fechar antes do jogo (item 17).
const ROBLOX_UPDATE_QUEUE_NOTE: &str = "Roblox was updated; trying again";

impl LaunchSequenceGuard {
    /// `LaunchQueue::requeue_for_roblox_update` desta sequência, com o evento.
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    fn requeue_for_roblox_update(&self, user_id: i64) -> bool {
        let (changed, payload) = with_launch_queue(|queue| {
            queue.requeue_for_roblox_update(self.generation, user_id, launch_queue_now_ms())
        });
        if changed {
            emit_launch_queue(&self.app, &payload);
        }
        changed
    }

    /// Aplica uma transição desta sequência e publica o evento. Devolve `false`
    /// quando a transição foi recusada (conta fora da fila, conta já num estado
    /// final, ou a fila já é de outro lote).
    fn mark(&self, user_id: i64, state: LaunchQueueState, error: Option<String>) -> bool {
        let (changed, payload) = with_launch_queue(|queue| {
            queue.set_state_owned(self.generation, user_id, state, error, launch_queue_now_ms())
        });
        if changed {
            emit_launch_queue(&self.app, &payload);
        }
        // `Done` é a definição do próprio app para "o cliente subiu": é aqui que
        // `last_use` tem de andar. Antes ele só era escrito ao criar ou re-adicionar a
        // conta, então a coluna "3d"/"2mo" e a bolinha de envelhecimento mediam idade
        // do cadastro, não inatividade de jogo. Marcar num ponto só cobre conta única,
        // lote e as duas plataformas. Falhar ao gravar não derruba um launch que deu
        // certo — por isso o erro é ignorado de propósito.
        if changed && launch_state_means_used(state) {
            let _ = self.app.state::<AccountStore>().mark_used(user_id);
        }
        changed
    }

    #[cfg(test)]
    /// O laço pergunta isto antes de trabalhar numa conta: `true` para quem foi
    /// cancelado e para o caso de outra sequência ter assumido a fila.
    fn is_cancelled(&self, user_id: i64) -> bool {
        with_launch_queue(|queue| queue.is_cancelled_for(self.generation, user_id)).0
    }

    /// Cancela tudo que ainda está `queued` **deste** lote e devolve a contagem.
    fn cancel_remaining(&self) -> usize {
        let (cancelled, payload) = with_launch_queue(|queue| {
            queue.cancel_queued_owned(self.generation, launch_queue_now_ms())
        });
        if cancelled > 0 {
            emit_launch_queue(&self.app, &payload);
        }
        cancelled
    }

    /// Esta conta ainda espera a vez **nesta** sequência? Cai quando ela é
    /// cancelada (X na fila, "Stop queue") ou quando outra sequência assumiu.
    fn is_queued(&self, user_id: i64) -> bool {
        with_launch_queue(|queue| {
            queue.is_owner(self.generation) && queue.state_of(user_id) == Some(LaunchQueueState::Queued)
        })
        .0
    }

    /// A pessoa pausou a fila desta sequência?
    fn is_paused(&self) -> bool {
        with_launch_queue(|queue| queue.is_paused_for(self.generation)).0
    }

    /// Quantas contas desta sequência ainda esperam a vez.
    fn queued_count(&self) -> usize {
        with_launch_queue(|queue| queue.queued_count_for(self.generation)).0
    }

    /// Quantas contas deste lote ainda esperam a vez.
    fn queued_in_batch(&self, batch: u64) -> usize {
        with_launch_queue(|queue| queue.queued_in_batch_for(self.generation, batch)).0
    }

    /// A próxima conta da fila compartilhada, ou o fim da sequência (ver
    /// `LaunchQueue::next_or_finish`). Publica o evento quando a fila fecha.
    fn next_or_finish(&self) -> Option<NextLaunch> {
        let ((next, closed), payload) = with_launch_queue(|queue| {
            let was_active = queue.active;
            let next = queue.next_or_finish(self.generation);
            (next, was_active && !queue.active)
        });
        if closed {
            emit_launch_queue(&self.app, &payload);
            webhook_after_launch_batch(&self.app, &payload);
        }
        next
    }

    /// Há conta esperando a vez? Sem nenhuma, a sequência acaba aqui (é o
    /// `next_or_finish`, que só mexe na fila quando não acha ninguém).
    fn has_queued_or_finish(&self) -> bool {
        self.next_or_finish().is_some()
    }

    /// Fim do lote: a fila deixa de aparecer como ativa. A reserva continua
    /// deste guard até ele sair de escopo.
    fn finish(&self) {
        let (changed, payload) = with_launch_queue(|queue| queue.finish(self.generation));
        if changed {
            emit_launch_queue(&self.app, &payload);
            webhook_after_launch_batch(&self.app, &payload);
        }
    }

    /// Aborta o lote inteiro por um erro fatal: a conta em andamento (quando há
    /// uma) vira `failed` com a mensagem e quem nunca chegou a ser tentado vira
    /// `cancelled`.
    fn abort(&self, user_id: Option<i64>, error: &str) {
        if let Some(user_id) = user_id {
            self.mark(user_id, LaunchQueueState::Failed, Some(error.to_string()));
        }
        self.cancel_remaining();
        self.finish();
    }
}

/// Reserva a sequência, substitui a fila pelo lote que está começando e publica
/// o estado inicial. Recusa (sem tocar na fila) quando já há um launch em
/// andamento: dois lotes ao mesmo tempo disputariam o mutex do Multi Roblox, o
/// registro e o patch de client settings, e a UI mostraria só o segundo.
///
/// É a reserva da reconexão automática, que não tem laço para lançar quem
/// entrasse depois — a sequência dela não aceita lote no fim. Os launches do
/// usuário entram por `launch_queue_admit`.
///
/// O valor devolvido **tem que ser amarrado a uma variável** que viva até o fim
/// do launch: é ele que segura a reserva.
#[must_use = "a reserva da sequência é liberada quando este valor sai de escopo"]
#[allow(dead_code)]
fn launch_queue_start(
    app: &tauri::AppHandle,
    user_ids: &[i64],
    place_id: i64,
    job_id: &str,
) -> Result<LaunchSequenceGuard, String> {
    let (generation, payload) = with_launch_queue(|queue| {
        queue.try_start(user_ids, place_id, job_id, launch_queue_now_ms())
    });
    let Some(generation) = generation else {
        return Err(LAUNCH_ALREADY_ACTIVE.to_string());
    };
    emit_launch_queue(app, &payload);
    Ok(LaunchSequenceGuard {
        app: app.clone(),
        generation,
    })
}

/// Há uma sequência de launch rodando (um lote, um preset, outra reconexão)?
/// Só olha, não reserva: a reconexão automática pergunta isto antes de qualquer
/// pedido ao Roblox, para esperar o lote sem gastar rede.
#[allow(dead_code)]
fn launch_sequence_reserved() -> bool {
    lock_or_recover(&LAUNCH_QUEUE).reserved
}

/// O que um launch pedido pelo usuário fez, para a tela avisar do jeito certo.
/// É o retorno de `launch_roblox` e `launch_multiple`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct LaunchOutcome {
    /// `true` quando havia uma fila rodando e as contas entraram no fim dela:
    /// o comando volta na hora, e quem lança é o laço daquela fila.
    appended: bool,
    /// Quantas contas entraram na fila (as que já esperavam a vez não contam).
    added: usize,
}

impl LaunchOutcome {
    fn ran(count: usize) -> Self {
        Self { appended: false, added: count }
    }

    fn appended(added: usize) -> Self {
        Self { appended: true, added }
    }
}

/// Entrada de um launch do usuário na fila (`LaunchQueue::admit`).
enum Admitted {
    /// A fila estava livre: este comando é o dono e roda a sequência.
    Started(LaunchSequenceGuard),
    /// Entrou no fim da fila que já roda; o laço dela lança.
    Appended(usize),
}

/// Quanto um launch espera uma sequência que já decidiu acabar soltar a
/// reserva (`Admission::Closing`). Normalmente são milissegundos; passado isto
/// — o "Close All Roblox" com o laço preso esperando um PID —, recusa como antes.
const LAUNCH_CLOSING_GRACE: std::time::Duration = std::time::Duration::from_secs(3);

/// Quanto o Play espera uma sequência que não aceita contas no fim (a
/// reconexão automática) terminar, antes de desistir.
const LAUNCH_BUSY_WAIT: std::time::Duration = std::time::Duration::from_secs(90);

fn keep_waiting_for_busy_launch(waited: std::time::Duration) -> bool {
    waited < LAUNCH_BUSY_WAIT
}

/// O cliente desta conta ainda está aberto (rastreado pelo app)? Alimenta a
/// trava do duplo clique (`admit_guarded`). Fora do Windows não há rastreador:
/// vale só a janela de tempo.
fn client_still_running(user_id: i64) -> bool {
    #[cfg(target_os = "windows")]
    {
        platform::windows::tracker().get_pid(user_id).is_some()
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = user_id;
        true
    }
}

/// Reserva a sequência para este launch ou põe as contas no fim da que já roda
/// (ver `LaunchQueue::admit`), e publica o estado. Recusa com
/// `LAUNCH_ALREADY_ACTIVE` só quando a sequência que roda não aceita lote (a da
/// reconexão automática) ou não acaba de sair dentro de `LAUNCH_CLOSING_GRACE`.
///
/// O guard de `Admitted::Started` **tem que ser amarrado a uma variável** que
/// viva até o fim do launch: é ele que segura a reserva.
async fn launch_queue_admit(
    app: &tauri::AppHandle,
    user_ids: &[i64],
    request: &LaunchRequest,
) -> Result<Admitted, String> {
    let waiting_since = std::time::Instant::now();
    loop {
        let (admission, payload) =
            with_launch_queue(|queue| {
                queue.admit_guarded(user_ids, request, launch_queue_now_ms(), &client_still_running)
            });
        match admission {
            Admission::Started(generation) => {
                emit_launch_queue(app, &payload);
                return Ok(Admitted::Started(LaunchSequenceGuard {
                    app: app.clone(),
                    generation,
                }));
            }
            Admission::Appended { added } => {
                if added > 0 {
                    emit_launch_queue(app, &payload);
                }
                return Ok(Admitted::Appended(added));
            }
            // Uma reconexão automática está abrindo uma conta: espera ela
            // terminar em vez de recusar o Play (antes: "A launch is already in
            // progress" e nada abria).
            Admission::Busy if keep_waiting_for_busy_launch(waiting_since.elapsed()) => {
                tokio::time::sleep(std::time::Duration::from_millis(250)).await;
            }
            Admission::Busy => return Err(LAUNCH_ALREADY_ACTIVE.to_string()),
            Admission::Closing if waiting_since.elapsed() < LAUNCH_CLOSING_GRACE => {
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
            Admission::Closing => return Err(LAUNCH_ALREADY_ACTIVE.to_string()),
        }
    }
}

/// A conta que o laço acabou de lançar, para a espera antes da próxima.
struct PreviousLaunch {
    user_id: i64,
    /// Início do launch dela: o intervalo de espaçamento conta daqui.
    started: std::time::Instant,
    /// O cliente que ela abriu, para a espera pelo jogo (`WaitForGameJoin`).
    pid: Option<u32>,
}

/// Quais estados da fila contam como "a conta foi usada". Só `Done` — é a
/// definição do próprio app para "o cliente subiu". Fica separado para poder ser
/// testado sem `AppHandle`: o risco real aqui é alguém passar a marcar em
/// `Launching`, e aí `last_use` voltaria a medir tentativa em vez de uso.
fn launch_state_means_used(state: LaunchQueueState) -> bool {
    matches!(state, LaunchQueueState::Done)
}

/// Cancela tudo que ainda está `queued` na fila atual, seja ela de quem for.
/// É o caminho da UI ("parar a fila", "Close All Roblox"), que age sobre o que
/// está na tela — e por isso **não** passa pela geração de ninguém.
fn launch_queue_cancel_all_queued(app: &tauri::AppHandle) -> usize {
    let (cancelled, payload) = with_launch_queue(|queue| queue.cancel_queued(launch_queue_now_ms()));
    if cancelled > 0 {
        emit_launch_queue(app, &payload);
    }
    cancelled
}

/// Estado atual da fila, para a UI montar a lista ao abrir.
#[tauri::command]
fn get_launch_queue() -> LaunchQueuePayload {
    with_launch_queue(|_| ()).1
}

/// Cancela UMA conta que ainda não foi lançada; o loop a pula quando chegar
/// nela. Nunca fecha cliente: uma conta em andamento (`launching`) ou que já
/// entrou (`done`) devolve `false` e nada muda.
#[tauri::command]
fn cancel_account_launch(app: tauri::AppHandle, user_id: i64) -> bool {
    let (cancelled, payload) =
        with_launch_queue(|queue| queue.request_cancel(user_id, launch_queue_now_ms()));
    if cancelled {
        emit_launch_queue(&app, &payload);
    }
    cancelled
}

/// Tira da fila só as contas ainda `queued` do lote `batch` (o pedido remoto
/// revogado). Nunca aborta launch em andamento nem fecha cliente.
#[allow(dead_code)]
fn cancel_batch_launch(app: tauri::AppHandle, batch: u64) -> usize {
    let (cancelled, payload) = with_launch_queue(|queue| queue.cancel_queued_in_batch(batch, launch_queue_now_ms()));
    if cancelled > 0 {
        emit_launch_queue(&app, &payload);
    }
    cancelled
}

/// Tira da fila só as contas ainda `queued` do lote `batch` em que `drop` diz
/// sim. Nunca aborta launch em andamento nem fecha cliente.
#[allow(dead_code)]
fn cancel_batch_launch_where(app: tauri::AppHandle, batch: u64, drop: impl Fn(i64) -> bool) -> usize {
    let (cancelled, payload) = with_launch_queue(|queue| queue.cancel_queued_in_batch_where(batch, launch_queue_now_ms(), &drop));
    if cancelled > 0 {
        emit_launch_queue(&app, &payload);
    }
    cancelled
}

/// Para o resto da fila: cancela só quem ainda está `queued` e devolve quantas
/// contas foram canceladas. A conta em andamento termina e quem já entrou
/// continua aberto — ao contrário do "Close All Roblox".
#[tauri::command]
fn stop_launch_queue(app: tauri::AppHandle) -> usize {
    launch_queue_cancel_all_queued(&app)
}

/// Pausa (`paused = true`) ou retoma a fila de launch. A conta que já está
/// abrindo termina; a próxima espera. Nunca fecha cliente nem muda a ordem.
#[tauri::command]
fn set_launch_queue_paused(app: tauri::AppHandle, paused: bool) -> bool {
    let (changed, payload) = with_launch_queue(|queue| queue.set_paused(paused));
    if changed {
        emit_launch_queue(&app, &payload);
    }
    changed
}

/// Abre UMA conta (o Play da lista). Entra na fila como um lote de uma conta:
/// fila livre, este comando a abre e depois lança quem entrar no fim; fila
/// rodando, a conta vai para o fim e o comando volta na hora.
#[cfg(target_os = "windows")]
#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn launch_roblox(
    app: tauri::AppHandle,
    state: tauri::State<'_, AccountStore>, settings: tauri::State<'_, SettingsStore>,
    versions: tauri::State<'_, data::versions::VersionsCatalogStore>,
    user_id: i64,
    place_id: i64,
    job_id: String,
    launch_data: String,
    follow_user: bool,
    join_vip: bool,
    link_code: String,
    // Opcional para aceitar chamadas que não mandam o campo (Tauri trata a
    // chave ausente como `None`); `None` = não sortear.
    shuffle_job: Option<bool>,
    // Item 17: `Some(true)` só no clique da pessoa (Play da linha, Choose Game).
    // Ausente = nunca pergunta sobre a atualização do Roblox.
    ask_roblox_update: Option<bool>,
) -> Result<LaunchOutcome, String> {
    // "Atualizar o Roblox?": uma vez por pedido, antes de entrar na fila; com
    // uma fila já rodando, nada pergunta (launch_shared.rs).
    let build = decide_launch_build_choice(
        &app,
        &settings,
        ask_roblox_update == Some(true),
        launch_sequence_reserved(),
        Some(user_id),
    )
    .await;
    // O launch de uma conta única também alimenta a fila (com uma entrada só),
    // para a UI mostrar e cancelar do mesmo jeito que num lote — e por isso ele
    // reserva a sequência igual a um lote: um launch avulso disparado durante
    // uma fila brigaria com ela pelo mutex e pelo client settings. Com uma fila
    // rodando, a conta entra no fim dela (com o alvo e as opções dela) e o
    // comando volta na hora.
    let request = LaunchRequest {
        place_id,
        job_id: job_id.clone(),
        launch_data: launch_data.clone(),
        follow_user,
        join_vip,
        link_code: link_code.clone(),
        shuffle_job: shuffle_job_requested(shuffle_job),
        follow_user_id: None,
        unattended: false,
        batch: next_launch_batch(),
        remote: false,
        auto_server: None,
        build,
    };
    let sequence = match launch_queue_admit(&app, &[user_id], &request).await? {
        Admitted::Appended(added) => return Ok(LaunchOutcome::appended(added)),
        Admitted::Started(sequence) => sequence,
    };
    let tracker = platform::windows::tracker();
    // Sequência nova: um "Close All Roblox" antigo não pode cancelar as contas
    // que entrarem no fim desta.
    tracker.reset_launch_cancelled();
    // Uma conta com outra já aberta e o Multi Roblox desligado: pergunta se liga.
    ask_enable_multi_roblox(&app, &settings, 1).await;
    // Windows sem memória: pergunta se espera ou abre (commands/launch_memory.rs).
    let memory = wait_for_launch_memory(&app, user_id, Some(sequence.generation), true, || {
        !sequence.is_queued(user_id) || tracker.is_launch_cancelled()
    })
    .await;
    let started = std::time::Instant::now();
    let result = if memory == LowMemoryOutcome::Cancelled {
        // A pessoa tirou a conta da fila durante a espera: nada abre, nada fecha.
        Ok(())
    } else {
        launch_roblox_windows(
            app.clone(),
            &sequence,
            state,
            settings,
            versions,
            user_id,
            place_id,
            job_id,
            launch_data,
            follow_user,
            join_vip,
            link_code,
            shuffle_job,
            request.outdated_prompt(),
            request.build,
            true,
        )
        .await
    };
    // 429 no ticket: a conta voltou para a fila e o laço abaixo a tenta de
    // novo depois da espera. Não é falha nem launch que terminou.
    let deferred = matches!(&result, Err(err) if err == RATE_LIMIT_DEFERRED);
    if let (false, Err(err)) = (deferred, &result) {
        // `set_state` ignora quem já está num estado final, então isto só pega
        // os erros que escaparam do corpo sem marcar nada.
        sequence.mark(user_id, LaunchQueueState::Failed, Some(err.clone()));
    }
    // Contas que entraram na fila enquanto esta abria: o mesmo laço do lote as
    // lança, em segundo plano — quem clicou nesta conta não espera as outras.
    // Sem nenhuma, a fila fecha aqui mesmo (sob o lock, sem brecha para um lote
    // entrar num laço que já saiu).
    let previous = (!deferred).then(|| PreviousLaunch {
        user_id,
        started,
        pid: result.is_ok().then(|| tracker.get_pid(user_id)).flatten(),
    });
    if sequence.has_queued_or_finish() {
        tokio::spawn(async move {
            let _ = run_launch_queue_windows(&sequence, previous).await;
            sequence.finish();
            let _ = sequence.app.emit("launch-complete", serde_json::json!({}));
        });
    }
    if deferred {
        // A conta espera a vez na fila (o Painel de Sessão mostra o porquê).
        return Ok(LaunchOutcome::appended(1));
    }
    let opened = usize::from(memory != LowMemoryOutcome::Cancelled);
    result.map(|()| LaunchOutcome::ran(opened))
}

#[cfg(target_os = "windows")]
#[allow(clippy::too_many_arguments)]
async fn launch_roblox_windows(
    app: tauri::AppHandle,
    // A reserva da sequência é do chamador; o corpo recebe o guard porque toda
    // escrita na fila tem de ser assinada por ela (ver `LaunchSequenceGuard`).
    sequence: &LaunchSequenceGuard,
    state: tauri::State<'_, AccountStore>, settings: tauri::State<'_, SettingsStore>,
    versions: tauri::State<'_, data::versions::VersionsCatalogStore>,
    user_id: i64,
    place_id: i64,
    job_id: String,
    launch_data: String,
    follow_user: bool,
    join_vip: bool,
    link_code: String,
    shuffle_job: Option<bool>,
    // Quem abre, para a versão velha do catálogo: o clique pergunta; a reconexão usa a última resposta.
    outdated: OutdatedPrompt,
    // Item 17: a build escolhida pelo pedido (a reconexão manda o padrão).
    build: LaunchBuildChoice,
    // `false` na reconexão automática (reconnect.rs): ninguém está olhando, e
    // o refresh da sessão desloga a conta de todo lugar. Sessão expirada vira
    // erro e a reconexão para.
    allow_session_refresh: bool,
) -> Result<(), String> {
    use platform::windows;
    let tracker = windows::tracker();
    sequence.mark(user_id, LaunchQueueState::Launching, None);

    let target_desc = launch_target_description(join_vip, &link_code, &job_id);
    emit_launch_log(
        &app,
        user_id,
        "info",
        "start",
        log_msg!("Starting launch — place {{placeId}} ({{target}})", placeId = place_id, target = target_desc),
    );

    // Conta banida/encerrada é pulada aqui, com a frase certa, em vez de falhar
    // no auth ticket depois do isolamento (ver commands/moderation.rs).
    if let Some(reason) = moderation_launch_block(state.inner(), &app, &settings, user_id).await {
        emit_launch_log(&app, user_id, "warn", "moderated", reason.clone());
        return Err(reason.render());
    }
    // Ideia 83: o motivo de a conta não poder jogar este jogo vai para o Console, em paralelo; nada espera por ele.
    spawn_playability_note(&app, state.inner(), user_id, place_id);

    // Lidas uma vez, no começo deste launch.
    let teleport_join = settings.get_bool("Developer", "IsTeleport");
    let configured_old_join = settings.get_bool("Developer", "UseOldJoin");
    let auto_close_last_process = settings.get_bool("General", "AutoCloseLastProcess");
    let auto_close_multi_conflicts = settings.get_bool("General", "AutoCloseRobloxForMultiRbx");
    // Experimental (ideia 3): reservar o nome do singleton com um Mutex.
    let reserve_singleton_event = settings.get_bool("General", "ReserveSingletonEvent");
    // A conta como está agora: a versão do catálogo dela e as exceções.
    let account_snapshot_for_version = state.get_all()?.into_iter().find(|account| account.user_id == user_id);
    let account_version_override = account_snapshot_for_version
        .as_ref()
        .and_then(|account| account.fields.get("RobloxVersion"))
        .map(|raw| raw.trim().to_owned())
        .filter(|version| !version.is_empty());
    // Exceções desta conta (FPS, volume, qualidade, tela cheia, minimizar).
    // Lidas antes do `start_minimized` porque podem trocá-lo. Os padrões do
    // grupo da conta vêm por baixo (data/accounts/group_defaults.rs); padrão
    // ilegível vira aviso e vale o global (regra nº 1).
    let (group_defaults, group_defaults_broken) = data::accounts::GroupDefaults::load_with_warning(&settings);
    if group_defaults_broken.is_some() {
        emit_launch_log(&app, user_id, "warn", "group-defaults", group_defaults_unreadable_log());
    }
    let account_overrides = account_snapshot_for_version
        .as_ref()
        .and_then(|a| account_client_overrides(&group_defaults.resolve(a)));

    let start_minimized = account_overrides
        .as_ref()
        .and_then(|o| o.start_minimized)
        .unwrap_or_else(|| settings.get_bool("General", "StartRobloxMinimized"));
    // Versão velha do catálogo: o clique pergunta, a reconexão usa a última resposta (`decide_outdated`).
    let (resolved_base_path, resolved_version_id) =
        resolve_launch_install(&app, user_id, account_version_override.as_deref(), &settings, &versions, outdated).await;
    let isolation_will_wipe_install = isolation_wipes_install(
        &settings.get_string("Isolation", "Mode"),
        resolved_version_id.as_deref(),
    );
    let use_old_join = resolve_use_old_join(
        isolation_will_wipe_install,
        configured_old_join,
        resolved_version_id.as_deref(),
    );

    // Isolamento é opcional: se falhar, o launch segue e o log diz por quê.
    let isolation_report = match run_pre_launch_isolation(&app, &settings).await {
        Ok(report) => report,
        Err(err) => {
            emit_launch_log(&app, user_id, "warn", "isolation", isolation_failure_log(&settings, err));
            None
        }
    };
    if let Some(report) = isolation_report {
        let _ = app.emit("isolation-report", &report);
        emit_launch_log(&app, user_id, "info", "isolation", "Pre-launch isolation applied");
        if let Some(warning) = isolation_cleanup_warning(report.failed_items) {
            emit_launch_log(&app, user_id, "warn", "isolation", warning);
        }
        if windows::has_pending_fast_flags() {
            // O Full guardou as fast flags: vão para a build nova quando ela aparecer.
            tauri::async_runtime::spawn(apply_pending_fast_flags_when_ready(std::time::Duration::from_secs(240)));
        }
    }

    // Guarda de versão (D1): outra versão do Roblox aberta não recusa mais o
    // launch — a pessoa decide na tela. "Não" (ou sem resposta) pula esta conta.
    tracker.cleanup_dead_processes();
    let running_keys = tracker.running_version_keys();
    let allow_launch_on_open_version = settings.get_bool("Versions", "AllowLaunchOnOpenVersion");
    if version_guard_blocks(&running_keys, &resolved_version_id, allow_launch_on_open_version) {
        if !ask_version_conflict(&app, &running_keys, &resolved_version_id).await {
            return Err(version_conflict_message(
                &running_keys,
                &resolved_version_id,
                allow_launch_on_open_version,
            ));
        }
        emit_launch_log(&app, user_id, "warn", "version", version_conflict_accepted_log(&running_keys, &resolved_version_id));
    }

    if settings.get_bool("General", "EnableMultiRbx") {
        if let Some(notice) =
            ensure_multi_roblox_enabled(auto_close_multi_conflicts, reserve_singleton_event, Some(&app), QuestionOwner::Pc).await?
        {
            emit_launch_log(&app, user_id, "warn", "multi-roblox", multi_roblox_notice_log(notice));
        }
    } else {
        let _ = windows::disable_multi_roblox();
    }

    windows::refresh_production_version().await;
    // A pasta de onde o cliente vai abrir, resolvida uma vez: o patch (FPS,
    // fast flags) e o spawn do old join usam esta mesma — antes o patch ia
    // para `resolved_base_path` e o old join sem versão do catálogo abria a
    // build do canal do registro.
    // Item 17: "No" na pergunta de atualização abre a build instalada (com a
    // checagem de suporte); o resto segue o caminho de sempre.
    let kept = plan_kept_build_for_account(&app, user_id, build, use_old_join, resolved_version_id.is_some()).await;
    if kept == KeptBuildPlan::Skip {
        sequence.mark(user_id, LaunchQueueState::Failed, Some(SKIPPED_FOR_ROBLOX_UPDATE.to_string()));
        return Err(SKIPPED_FOR_ROBLOX_UPDATE.to_string());
    }
    let (use_old_join, client_dir) = match kept.dir() {
        Some(dir) => {
            kept_build_folder_line(&app, user_id, &dir);
            (false, dir)
        }
        None => resolve_client_dir(&app, user_id, use_old_join, resolved_version_id.as_deref(), &resolved_base_path).await,
    };

    // Só o cliente anterior **desta** conta, e só com AutoCloseLastProcess.
    // Se ele não fechar, o launch segue com um aviso (D2): é o que a pessoa
    // pediu ao clicar, e nenhuma outra conta é tocada.
    if auto_close_last_process && tracker.get_pid(user_id).is_some() {
        let closed = tracker.kill_for_user_graceful_async(user_id, 4500).await;
        if closed {
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        } else {
            emit_launch_log(&app, user_id, "warn", "spawn", previous_client_still_open_log());
        }
    }

    // O alvo: VIP pelo código, link de share, ou "seguir usuário" (que ignora o VIP).
    let mut resolved_launch = resolve_launch_job(&job_id, join_vip, &link_code);
    if follow_user {
        resolved_launch.join_vip = false;
        resolved_launch.link_code.clear();
    }
    let mut actual_job = resolved_launch.job_id.clone();
    if should_shuffle_server(shuffle_job_requested(shuffle_job), follow_user, &actual_job) {
        if let Some(job) = pick_shuffled_public_job(place_id).await {
            actual_job = job;
        }
        // Sem servidor com vaga: segue com o Job vazio (servidor público qualquer).
    }
    resolved_launch.job_id = actual_job.clone();

    let browser_tracker_id = account_browser_tracker_id(&state, user_id);
    emit_launch_log(&app, user_id, "info", "auth", "Requesting authentication ticket...");
    let ticket_result = if allow_session_refresh {
        run_with_session_retry(&state, user_id, |cookie| async move {
            api::auth::get_auth_ticket(&cookie).await
        })
        .await
    } else {
        auth_ticket_without_refresh(state.inner(), user_id).await
    };
    // 403 seco: pede de novo depois de esperar, com token novo e sem refresh
    // (commands/launch_retry.rs). Outro erro volta como veio.
    let ticket_result = match ticket_result {
        Err(e) if api::auth::is_plain_ticket_refusal(&e) => {
            let retries = ticket_403_retries(launch_retry_limit(&settings));
            recover_ticket_403(&app, state.inner(), user_id, e, retries, || tracker.is_launch_cancelled()).await
        }
        other => other,
    };
    // 429 num launch pedido pela pessoa: a conta volta para a fila e o laço
    // da fila a tenta de novo depois da espera (commands/launch_rate_limit.rs).
    // A reconexão automática (`allow_session_refresh = false`) tem o
    // esfriamento dela e segue como antes.
    if let (true, Err(e)) = (allow_session_refresh, &ticket_result) {
        if let Some(limit) = api::auth::ticket_rate_limit(e) {
            if let Some(pause) = sequence.defer_rate_limited(user_id, limit.retry_after_secs, launch_retry_limit(&settings)) {
                for (level, line) in rate_limit_pause_lines(pause, true) {
                    emit_launch_log(&app, user_id, level, "auth", line);
                }
                return Err(RATE_LIMIT_DEFERRED.to_string());
            }
        }
    }
    let ticket = match ticket_result {
        Ok(t) => {
            emit_launch_log(&app, user_id, "success", "auth", "Authentication ticket obtained");
            t
        }
        Err(e) => {
            let known = cached_moderation(user_id, std::time::Instant::now());
            for (level, step, line) in auth_ticket_failure_lines(&e, known.as_ref()) {
                emit_launch_log(&app, user_id, level, step, line);
            }
            mark_account_session_dead(state.inner(), &app, user_id, &e);
            if api::auth::is_account_moderated_error(&e) {
                // Ban ou trava de captcha? Quem decide é o estado lido do
                // Roblox: `fetch_moderation` move para `moderadas` toda moderação
                // lida (só o ban valendo é chamado de banido), e o aviso do
                // Discord sai depois da leitura.
                refresh_moderation_after_ticket_failure(&app, user_id, e.clone());
            } else {
                notify_webhook(&app, WebhookEventKind::LaunchFailed, user_id, Some(auth_ticket_webhook_reason(&e, known.as_ref())), None);
            }
            return Err(e);
        }
    };
    let private_join_result = if allow_session_refresh {
        run_with_session_retry(&state, user_id, |cookie| {
            let target = resolved_launch.clone();
            async move { resolve_private_join(&cookie, place_id, &target).await }
        })
        .await
    } else {
        read_without_refresh(state.inner(), user_id, move |cookie| async move {
            resolve_private_join(&cookie, place_id, &resolved_launch).await
        })
        .await
    };
    // Sessão morta ao ler o servidor privado: a lista também ganha o ponto vermelho.
    let private_join = match private_join_result {
        Ok(join) => join,
        Err(e) => {
            mark_account_session_dead(state.inner(), &app, user_id, &e);
            return Err(e);
        }
    };
    if private_join.use_private_join {
        emit_launch_log(&app, user_id, "info", "target", "Target resolved: private/VIP server");
    } else if !actual_job.trim().is_empty() {
        emit_launch_log(&app, user_id, "info", "target", log_msg!("Target resolved: {{job}}", job = actual_job.trim()));
    }

    // O XML é compartilhado: o patch é o último passo antes do spawn, para não
    // dar a um cliente já aberto o intervalo do fechamento e da rede para
    // reescrevê-lo. Mesmo assim ele pode ser reescrito até o cliente novo o
    // ler — quem garante o tamanho é `spawn_client_window_enforcement`.
    let resolved_window = patch_client_settings_for_launch(
        &settings,
        LaunchClientProfile::Normal,
        account_overrides.as_ref(),
        Some(&client_dir),
    );
    warn_client_settings_not_applied(&app, user_id, &resolved_window);

    // O "quem entrou por último" do Roblox sai antes do spawn (ideia 63).
    clear_roblox_sign_in_before_launch(&app, &settings, user_id);
    let pids_before = windows::get_roblox_pids_before_launch();
    let pid_wait_secs = pid_wait_seconds(isolation_will_wipe_install);
    // O launch já começou: a versão dele conta na guarda até o PID aparecer.
    let pending_launch = tracker.add_pending_launch(
        user_id,
        resolved_version_id.clone(),
        std::time::Duration::from_secs(pid_wait_secs + 30),
    );
    let fallbacks_before = windows::protocol_fallback_count();
    let spawned = if use_old_join {
        windows::launch_old_join_from(
            &client_dir,
            &ticket,
            private_join.place_id,
            &actual_job,
            &launch_data,
            follow_user,
            private_join.use_private_join,
            &private_join.access_code,
            &private_join.link_code,
            teleport_join,
        )
    } else {
        let url = windows::build_launch_url(
            &ticket,
            private_join.place_id,
            &actual_job,
            &browser_tracker_id,
            &launch_data,
            follow_user,
            private_join.use_private_join,
            &private_join.access_code,
            &private_join.link_code,
            teleport_join,
        );
        match &kept {
            KeptBuildPlan::Open { exe, .. } => windows::launch_url_from(&url, exe),
            _ => windows::launch_url(&url).await,
        }
    };
    if windows::protocol_fallback_count() != fallbacks_before && spawned.is_ok() {
        warn_player_protocol_fallback(&app, user_id);
    }
    if let Err(err) = spawned {
        emit_launch_log(&app, user_id, "error", "spawn", log_msg!("Could not open the client: {{error}}", error = err.to_string()));
        notify_webhook(&app, WebhookEventKind::LaunchFailed, user_id, Some(WebhookReason::ClientDidNotOpen), None);
        tracker.clear_pending_launch(pending_launch);
        return Err(err);
    }

    let detected_pid = wait_for_new_roblox_pid(&pids_before, std::time::Duration::from_secs(pid_wait_secs)).await;
    // Ideia 41: o instalador do Roblox assumiu este launch? Só avisa.
    warn_if_installer_took_over(&app, user_id, detected_pid, &browser_tracker_id);
    if detected_pid.is_none() && !isolation_will_wipe_install {
        emit_launch_log(&app, user_id, "warn", "pid", "PID not detected in the expected time");
        tracker.clear_pending_launch(pending_launch);
    }
    if detected_pid.is_none() {
        // Sem PID não dá para afirmar que a conta entrou (nem rastreá-la), e a
        // fila não deve mostrar um "done" que não aconteceu.
        sequence.mark(
            user_id,
            LaunchQueueState::Failed,
            Some(PID_NOT_DETECTED.to_string()),
        );
    }
    if let Some(pid) = detected_pid {
        emit_launch_log(&app, user_id, "success", "pid", log_msg!("Client started (PID {{pid}})", pid = pid));
        sequence.mark(user_id, LaunchQueueState::Done, None);
        tracker.clear_pending_launch(pending_launch);
        // Para onde a reconexão automática volta (reconnect.rs).
        remember_launch_target(
            user_id,
            LaunchedTarget {
                place_id,
                job_id: job_id.clone(),
                launch_data: launch_data.clone(),
                join_vip,
                link_code: link_code.clone(),
                private: private_join.use_private_join,
            },
        );
        remember_browser_tracker_id(&state, user_id, &browser_tracker_id);
        tracker.track_with_version(user_id, pid, browser_tracker_id, resolved_version_id.to_owned());
        // Gravação "After launch" (commands/recordings.rs): todo launch arma,
        // menos o relançamento da reconexão, que arma a vaga dele.
        if launch_arms_after_launch(allow_session_refresh) {
            arm_recording_after_launch(user_id, chrono::Utc::now().timestamp_millis());
        }
        touch_catalog_version(&versions, resolved_version_id.as_deref());
        apply_windows_post_launch_profile(Some(&app), &settings, LaunchClientProfile::Normal, pid).await;
        // A posição que o Watcher guardou para esta conta.
        let saved_rect = state
            .get_all()?
            .into_iter()
            .find(|account| account.user_id == user_id)
            .and_then(|a| window_rect_from_fields(&a.fields));
        spawn_client_window_enforcement(
            &app,
            pid,
            client_window_plan(ClientWindowInputs {
                fullscreen: resolved_window.fullscreen,
                window_size: resolved_window.window_size,
                maximized: resolved_window.maximized,
                keeps_own_window: account_overrides
                    .as_ref()
                    .is_some_and(|o| o.keeps_own_window()),
                start_minimized,
                auto_arrange_grid: auto_arrange_grid_enabled(&settings),
                saved_rect,
            }),
        );
        if start_minimized {
            tauri::async_runtime::spawn(minimize_new_roblox_windows(pids_before, std::time::Duration::from_secs(14)));
        }
        // Item 17: build velha sem garantia e nenhum outro cliente aberto:
        // vigia se ela chega ao jogo (até 90 s) antes de liberar a fila.
        if let KeptBuildPlan::Open { version, watch: true, .. } = &kept {
            watch_old_build_start(sequence, user_id, pid, version, build.may_ask).await;
        }
    }
    Ok(())
}

/// Fora do Windows: a mesma entrada na fila; só o macOS abre de fato.
#[cfg(not(target_os = "windows"))]
#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn launch_roblox(
    app: tauri::AppHandle,
    state: tauri::State<'_, AccountStore>, settings: tauri::State<'_, SettingsStore>,
    user_id: i64,
    place_id: i64,
    job_id: String,
    launch_data: String,
    follow_user: bool,
    join_vip: bool,
    link_code: String,
    // Opcional para aceitar chamadas que não mandam o campo (Tauri trata a
    // chave ausente como `None`); `None` = não sortear.
    shuffle_job: Option<bool>,
    // Item 17: só o Windows pergunta sobre a atualização do Roblox.
    ask_roblox_update: Option<bool>,
) -> Result<LaunchOutcome, String> {
    let _ = ask_roblox_update;
    // Ver o caminho Windows: com uma fila rodando, a conta entra no fim dela
    // (com o alvo e as opções dela) e o comando volta na hora.
    let request = LaunchRequest {
        place_id,
        job_id: job_id.clone(),
        launch_data: launch_data.clone(),
        follow_user,
        join_vip,
        link_code: link_code.clone(),
        shuffle_job: shuffle_job_requested(shuffle_job),
        follow_user_id: None,
        unattended: false,
        batch: next_launch_batch(),
        remote: false,
        auto_server: None,
        build: LaunchBuildChoice::default(),
    };
    let sequence = match launch_queue_admit(&app, &[user_id], &request).await? {
        Admitted::Appended(added) => return Ok(LaunchOutcome::appended(added)),
        Admitted::Started(sequence) => sequence,
    };
    #[cfg(target_os = "macos")]
    platform::macos::tracker().reset_launch_cancelled();
    let started = std::time::Instant::now();
    sequence.mark(user_id, LaunchQueueState::Launching, None);
    let result = launch_roblox_other(
        app.clone(),
        &sequence,
        state,
        settings,
        user_id,
        place_id,
        job_id,
        launch_data,
        follow_user,
        join_vip,
        link_code,
        shuffle_job,
    )
    .await;
    if let Err(err) = &result {
        // `set_state` ignora quem já está num estado final, então isto só pega
        // os erros que escaparam do corpo sem marcar nada.
        sequence.mark(user_id, LaunchQueueState::Failed, Some(err.clone()));
    }
    // Contas que entraram na fila enquanto esta abria (ver o caminho Windows).
    #[cfg(target_os = "macos")]
    {
        let previous = PreviousLaunch {
            user_id,
            started,
            pid: None,
        };
        if sequence.has_queued_or_finish() {
            tokio::spawn(async move {
                let _ = run_launch_queue_macos(&sequence, Some(previous)).await;
                sequence.finish();
                let _ = sequence.app.emit("launch-complete", serde_json::json!({}));
            });
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = started;
        sequence.cancel_remaining();
        sequence.finish();
    }
    result.map(|()| LaunchOutcome::ran(1))
}

/// O launch de uma conta no macOS (o resto dos SO só responde que não dá).
#[cfg(not(target_os = "windows"))]
#[allow(clippy::too_many_arguments)]
async fn launch_roblox_other(
    app: tauri::AppHandle,
    // Ver o caminho Windows: o guard vem do chamador porque é ele que assina as
    // escritas na fila.
    sequence: &LaunchSequenceGuard,
    state: tauri::State<'_, AccountStore>, settings: tauri::State<'_, SettingsStore>,
    user_id: i64,
    place_id: i64,
    job_id: String,
    launch_data: String,
    follow_user: bool,
    join_vip: bool,
    link_code: String,
    shuffle_job: Option<bool>,
) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        use platform::macos;
        let tracker = macos::tracker();
        if let Some(reason) = moderation_launch_block(state.inner(), &app, &settings, user_id).await {
            emit_launch_log(&app, user_id, "warn", "moderated", reason.clone());
            return Err(reason.render());
        }

        let teleport_join = settings.get_bool("Developer", "IsTeleport");
        let old_join_wanted = settings.get_bool("Developer", "UseOldJoin");
        if settings.get_bool("General", "EnableMultiRbx") {
            if !macos::enable_multi_roblox()? {
                return Err("Failed to enable Multi Roblox. Close all Roblox processes and try again.".to_string());
            }
        } else {
            let _ = macos::disable_multi_roblox();
        }

        let account_overrides = state
            .get_all()
            .ok()
            .and_then(|list| list.into_iter().find(|a| a.user_id == user_id))
            .and_then(|a| account_client_overrides(&data::accounts::effective_account_fields(&a, &settings)));
        patch_client_settings_for_launch(
            &settings,
            LaunchClientProfile::Normal,
            account_overrides.as_ref(),
            None,
        );

        // Só o cliente anterior desta conta.
        if settings.get_bool("General", "AutoCloseLastProcess") && tracker.get_pid(user_id).is_some() {
            tracker.kill_for_user(user_id);
            tokio::time::sleep(std::time::Duration::from_millis(1000)).await;
        }

        let mut resolved_launch = resolve_launch_job(&job_id, join_vip, &link_code);
        if follow_user {
            resolved_launch.join_vip = false;
            resolved_launch.link_code.clear();
        }
        let mut actual_job = resolved_launch.job_id.clone();
        if should_shuffle_server(shuffle_job_requested(shuffle_job), follow_user, &actual_job) {
            if let Some(job) = pick_shuffled_public_job(place_id).await {
                actual_job = job;
            }
        }
        resolved_launch.job_id = actual_job.clone();
        let browser_tracker_id = account_browser_tracker_id(&state, user_id);

        let ticket = run_with_session_retry(&state, user_id, |cookie| async move {
            api::auth::get_auth_ticket(&cookie).await
        })
        .await
        .map_err(|e| {
            mark_account_session_dead(state.inner(), &app, user_id, &e);
            e
        })?;
        let private_join = run_with_session_retry(&state, user_id, |cookie| {
            let target = resolved_launch.clone();
            async move { resolve_private_join(&cookie, place_id, &target).await }
        })
        .await
        .map_err(|e| {
            mark_account_session_dead(state.inner(), &app, user_id, &e);
            e
        })?;

        let pids_before = macos::get_roblox_pids();
        if old_join_wanted {
            macos::launch_old_join(
                &ticket,
                private_join.place_id,
                &actual_job,
                &launch_data,
                follow_user,
                private_join.use_private_join,
                &private_join.access_code,
                &private_join.link_code,
                teleport_join,
            )?;
        } else {
            let url = macos::build_launch_url(
                &ticket,
                private_join.place_id,
                &actual_job,
                &browser_tracker_id,
                &launch_data,
                follow_user,
                private_join.use_private_join,
                &private_join.access_code,
                &private_join.link_code,
                teleport_join,
            );
            macos::launch_url(&url)?;
        }

        if let Some(pid) = wait_for_new_roblox_pid(&pids_before, std::time::Duration::from_secs(12)).await {
            remember_browser_tracker_id(&state, user_id, &browser_tracker_id);
            tracker.track(user_id, pid, browser_tracker_id);
            sequence.mark(user_id, LaunchQueueState::Done, None);
        } else {
            // Sem PID não dá para afirmar que a conta entrou.
            sequence.mark(
                user_id,
                LaunchQueueState::Failed,
                Some(PID_NOT_DETECTED.to_string()),
            );
        }
        Ok(())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (
            app, sequence, state, settings, user_id, place_id, job_id, launch_data, follow_user, join_vip, link_code,
            shuffle_job,
        );
        Err("Launching is only supported on Windows and macOS".to_string())
    }
}

/// Abre um lote de contas (seleção, presets). Lista vazia não é launch.
#[cfg(target_os = "windows")]
#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn launch_multiple(
    app: tauri::AppHandle,
    // Os stores são lidos pelo laço da fila (`run_launch_queue_windows`), que
    // os tira do `AppHandle`; ficam na assinatura porque o preset chama este
    // comando direto.
    _state: tauri::State<'_, AccountStore>,
    settings: tauri::State<'_, SettingsStore>,
    _versions: tauri::State<'_, data::versions::VersionsCatalogStore>,
    user_ids: Vec<i64>, place_id: i64,
    job_id: String, launch_data: String,
    // Opcional para aceitar chamadas que não mandam o campo (Tauri trata a
    // chave ausente como `None`); `None` = não sortear.
    shuffle_job: Option<bool>,
    // "Entrar seguindo o amigo": `None` = entrada normal no place/job.
    follow_user_id: Option<i64>,
    // `Some(true)`: ninguém clicou (preset agendado). A tela não manda o campo: é um clique.
    unattended: Option<bool>,
    // Servidor escolhido pela tela (preferência): a fila confere a vaga a
    // cada conta. Ausente = Job ID como veio (digitado, link, preset).
    auto_server: Option<AutoServerPick>,
    // Item 17: `Some(true)` só no Play da Choose Game. Presets, scripts, Nexus
    // e o servidor web não mandam: nunca perguntam.
    ask_roblox_update: Option<bool>,
) -> Result<LaunchOutcome, String> {
    let tracker = platform::windows::tracker();
    if user_ids.is_empty() {
        // Lote sem conta não é launch: sem esta saída ele reservaria a sequência
        // e rodaria o isolamento pré-launch para não abrir nada.
        return Ok(LaunchOutcome::ran(0));
    }

    // "Atualizar o Roblox?": uma vez por pedido, antes da fila (launch_shared.rs).
    let build = decide_launch_build_choice(
        &app,
        &settings,
        ask_roblox_update == Some(true) && !unattended.unwrap_or(false),
        launch_sequence_reserved(),
        user_ids.first().copied(),
    )
    .await;

    // O lote entra na fila com o alvo e as opções dele. Fila livre: este
    // comando é o dono e roda a sequência. Fila rodando: o lote vai para o fim
    // dela e o laço de quem a abriu o lança — a reserva cobre a fila inteira,
    // antes de qualquer launch e antes de mexer no tracker, então um lote que
    // entra no fim não apaga o cancelamento (`Close All Roblox`) de quem roda.
    // Multi launch não tem VIP por parâmetro: o VIP chega como `vip:<código>`
    // no Job ID. "Seguir" vem por `follow_user_id`.
    let request = LaunchRequest {
        place_id,
        job_id,
        launch_data,
        follow_user: false,
        join_vip: false,
        link_code: String::new(),
        shuffle_job: shuffle_job_requested(shuffle_job),
        follow_user_id,
        unattended: unattended.unwrap_or(false),
        batch: remote_launch_batch().unwrap_or_else(next_launch_batch),
        remote: remote_launch_batch().is_some(),
        auto_server,
        build,
    };
    let sequence = match launch_queue_admit(&app, &user_ids, &request).await? {
        Admitted::Appended(added) => return Ok(LaunchOutcome::appended(added)),
        Admitted::Started(sequence) => sequence,
    };

    // Sequência nova: um "Close All Roblox" antigo não vale para ela.
    tracker.reset_launch_cancelled();
    // Vários clientes com o Multi Roblox desligado: pergunta se liga.
    // Pedido do celular não pergunta na tela do PC: ele cancelaria a pergunta que
    // o dono está vendo (auditoria 09/12/2026, A1).
    if remote_launch_batch().is_none() {
        ask_enable_multi_roblox(&app, &settings, user_ids.len()).await;
    }

    // Isolamento é opcional: se falhar, a fila segue (antes abortava o lote).
    let isolation_report = match run_pre_launch_isolation(&app, &settings).await {
        Ok(value) => value,
        Err(err) => {
            if let Some(first) = user_ids.first() {
                emit_launch_log(&app, *first, "warn", "isolation", isolation_failure_log(&settings, err));
            }
            None
        }
    };
    if let Some(report) = isolation_report {
        let _ = app.emit("isolation-report", &report);
        if let (Some(warning), Some(first)) = (isolation_cleanup_warning(report.failed_items), user_ids.first()) {
            emit_launch_log(&app, *first, "warn", "isolation", warning);
        }
        if platform::windows::has_pending_fast_flags() {
            tauri::async_runtime::spawn(apply_pending_fast_flags_when_ready(std::time::Duration::from_secs(240)));
        }
    }

    run_launch_queue_windows(&sequence, None).await?;
    sequence.finish();
    let _ = app.emit("launch-complete", serde_json::json!({}));
    Ok(LaunchOutcome::ran(user_ids.len()))
}

/// O laço do dono da sequência: lança, uma por vez, a próxima conta `queued` da
/// fila **compartilhada** — inclusive as que entraram no fim enquanto ele
/// rodava —, cada uma com o alvo e as opções do lote dela, e espera o
/// intervalo de espaçamento (ou a entrada no jogo) entre uma e outra. Só sai
/// quando não sobra ninguém na fila (`next_or_finish`, que fecha a fila sob o
/// mesmo lock) ou num erro que aborta tudo.
///
/// `previous` é a conta que o chamador acabou de lançar por conta própria (o
/// launch de uma conta): a primeira deste laço espera o intervalo dela.
#[cfg(target_os = "windows")]
async fn run_launch_queue_windows(
    sequence: &LaunchSequenceGuard,
    mut previous: Option<PreviousLaunch>,
) -> Result<(), String> {
    use platform::windows;

    let app = &sequence.app;
    let state = app.state::<AccountStore>();
    let settings = app.state::<SettingsStore>();
    let catalog = app.state::<data::versions::VersionsCatalogStore>();

    let raw_delay = join_delay_setting(&settings);
    let delay = effective_join_delay_seconds(Some(raw_delay.as_str()).filter(|s| !s.trim().is_empty()));
    // Lidas uma vez para a sequência inteira.
    let multi_roblox_on = settings.get_bool("General", "EnableMultiRbx");
    let async_join = settings.get_bool("General", "AsyncJoin");
    let teleport_join = settings.get_bool("Developer", "IsTeleport");
    let configured_old_join = settings.get_bool("Developer", "UseOldJoin");
    let auto_close_last_process = settings.get_bool("General", "AutoCloseLastProcess");
    let auto_close_multi_conflicts = settings.get_bool("General", "AutoCloseRobloxForMultiRbx");
    // Experimental (ideia 3): reservar o nome do singleton com um Mutex.
    let reserve_singleton_event = settings.get_bool("General", "ReserveSingletonEvent");
    let start_minimized = settings.get_bool("General", "StartRobloxMinimized");
    let tracker = windows::tracker();
    // Servidor de cada lote durante a fila (escolha automática).
    let mut batch_servers = BatchServers::default();

    loop {
        // Uma conta entrou como outra e a pessoa ainda não disse se a fila segue.
        wait_while_launch_queue_held(sequence, || tracker.is_launch_cancelled()).await;
        // A pessoa pausou a fila (ideia 52): a próxima espera ela retomar.
        wait_while_launch_queue_paused(sequence, || tracker.is_launch_cancelled()).await;
        if tracker.is_launch_cancelled() {
            // "Close All Roblox": nada do que sobrou vai ser tentado.
            sequence.cancel_remaining();
            break;
        }

        // A próxima da fila compartilhada. Sem nenhuma, a sequência acabou.
        let Some(next) = sequence.next_or_finish() else {
            break;
        };

        // Espera entre contas. Fica **antes** da próxima (e não depois da
        // anterior) porque a próxima pode ter entrado na fila durante o launch
        // da anterior; e volta ao topo depois, porque durante a espera a conta
        // pode ter sido cancelada ou outro lote pode ter entrado.
        if let Some(prev) = previous.take() {
            if async_join {
                tracker.reset_next_account();
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(120);
                while !tracker.is_next_account()
                    && !tracker.is_launch_cancelled()
                    && sequence.queued_count() > 0
                {
                    if std::time::Instant::now() > deadline {
                        break;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                }
                sequence.clear_rate_limit_streak();
            } else {
                // Space launches by `delay` measured from the START of the previous
                // account's launch — subtract the time already spent (auth + waiting
                // for the PID) instead of stacking another full delay on top of it.
                //
                // But always keep a minimum residual gap plus a little jitter
                // between consecutive accounts. If the previous account's own work
                // (auth + PID wait) already took >= `delay`, the naive
                // `target - elapsed` collapses to zero and the next
                // authentication-ticket request fires back-to-back, which is
                // what trips Roblox's captcha. A non-zero, slightly randomized
                // gap avoids both back-to-back requests and a perfectly
                // periodic cadence.
                // Random option: every gap draws its own delay.
                let delay = join_delay_for_gap(&settings, delay);
                let jitter_ms = launch_jitter_ms(
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.subsec_millis())
                        .unwrap_or(0),
                );
                // Lido a cada conta: desligar no meio da fila já vale.
                let wait_for_join = settings.get_string("General", "WaitForGameJoin") != "false";
                let prev_uid = prev.user_id;
                match prev.pid.filter(|_| wait_for_join) {
                    Some(pid) => {
                        // Segue assim que o log disser que a conta entrou no
                        // jogo (client_health.rs), nunca antes do piso
                        // de espaçamento; sem log, a espera fixa de sempre.
                        let plan = join_wait_plan(delay, prev.started.elapsed(), jitter_ms);
                        emit_launch_log(
                            app,
                            prev_uid,
                            "info",
                            "wait",
                            log_msg!(
                                "Waiting for the account to join the game before the next one (between {{min}}s and {{max}}s)",
                                min = plan.floor.as_secs(),
                                max = plan.cap.as_secs()
                            ),
                        );
                        let refused_code = || {
                            client_join_signals()
                                .get(&prev_uid)
                                .filter(|s| s.pid == pid)
                                .and_then(|s| s.join_failure)
                                .map(|f| f.code)
                                .filter(|code| join_failure_is_refusal(*code))
                        };
                        let signal = wait_for_game_join(
                            sequence,
                            plan,
                            || {
                                join_signal_with_refusal(
                                    client_health_of(prev_uid, pid).as_ref(),
                                    refused_code().is_some(),
                                )
                            },
                            || tracker.is_launch_cancelled(),
                        )
                        .await;
                        match signal {
                            JoinSignal::InGame => {
                                emit_launch_log(app, prev_uid, "info", "wait", "Joined the game: next account");
                                sequence.clear_rate_limit_streak();
                            }
                            // 429 dentro do cliente (o diálogo "Authentication
                            // failed"): a fila desacelera antes da próxima. A
                            // conta não é reaberta sozinha: o cliente dela fica
                            // aberto (commands/launch_rate_limit.rs).
                            JoinSignal::Refused => {
                                let code = refused_code().flatten().unwrap_or(429);
                                emit_launch_log(
                                    app,
                                    prev_uid,
                                    "warn",
                                    "wait",
                                    log_msg!(
                                        "Roblox refused this login inside the client (code {{code}}). This account is not reopened automatically, so its client stays open: launch it again later.",
                                        code = code
                                    ),
                                );
                                if let Some(pause) = sequence.note_client_refusal() {
                                    for (level, line) in rate_limit_pause_lines(pause, false) {
                                        emit_launch_log(app, prev_uid, level, "wait", line);
                                    }
                                }
                            }
                            JoinSignal::Loading | JoinSignal::NoLog => sequence.clear_rate_limit_streak(),
                        }
                    }
                    None => {
                        let wait = next_account_wait(delay, prev.started.elapsed(), jitter_ms);
                        emit_launch_log(
                            app,
                            prev_uid,
                            "info",
                            "wait",
                            log_msg!("Waiting {{seconds}}s before the next account", seconds = wait.as_secs()),
                        );
                        wait_before_next_account(sequence, wait, || tracker.is_launch_cancelled()).await;
                        // Sem o log para dizer no que deu: a conta passou sem 429.
                        sequence.clear_rate_limit_streak();
                    }
                }
                // O Roblox recusou uma entrada há pouco (403/429, ideia 59):
                // o lote alarga o intervalo em vez de insistir (commands/reconnect.rs).
                let refusal_ms = roblox_refusal_wait_ms();
                if refusal_ms > 0 {
                    emit_launch_log(
                        app,
                        prev_uid,
                        "warn",
                        "wait",
                        log_msg!(
                            "Roblox refused a join recently: waiting {{seconds}}s more before the next account",
                            seconds = refusal_ms / 1_000
                        ),
                    );
                    let extra = std::time::Duration::from_millis(refusal_ms as u64);
                    wait_before_next_account(sequence, extra, || tracker.is_launch_cancelled()).await;
                }
            }
            // PC ainda ocupado com o cliente anterior: espera a CPU/RAM
            // assentar (PRO, desligado por padrão; commands/launch_settle.rs).
            // Tem teto, abre mesmo assim com aviso e para com Stop queue.
            wait_for_pc_to_settle(app, prev.user_id, &settings, || {
                tracker.is_launch_cancelled() || sequence.queued_count() == 0
            })
            .await;
            continue;
        }

        let NextLaunch {
            user_id: uid,
            request,
            index: i,
            total,
        } = next;

        // Windows sem memória: o lote pergunta uma vez (a resposta vale para a
        // sequência) e espera ou abre (commands/launch_memory.rs). A conta
        // segue `queued` durante a espera, então o X e o "Stop queue" valem.
        if wait_for_launch_memory(app, uid, Some(sequence.generation), true, || {
            !sequence.is_queued(uid) || tracker.is_launch_cancelled()
        })
        .await
            == LowMemoryOutcome::Cancelled
        {
            continue;
        }
        // Pausada durante a espera de memória: volta para o topo e espera lá
        // (a conta continua `queued`, no mesmo lugar).
        if sequence.is_paused() {
            continue;
        }

        // O Roblox limitou os logins há pouco (429): espera passar antes do
        // ticket desta conta. Sem 429 a espera é zero. A conta continua
        // `queued` durante ela, então o X, o "Stop queue" e a pausa valem
        // (commands/launch_rate_limit.rs).
        if !wait_rate_limit_gate(sequence, uid, || tracker.is_launch_cancelled()).await {
            continue;
        }

        // A conta pode ter sido cancelada (`cancel_account_launch` ou
        // `stop_launch_queue`) entre a escolha e aqui: pular é só não fazer
        // nada por ela — nenhum cliente já aberto é tocado.
        if !sequence.mark(uid, LaunchQueueState::Launching, None) {
            continue;
        }

        let iter_start = std::time::Instant::now();

        // Lida a cada conta: a de um lote que entrou no fim da fila pode ter
        // mudado (ou sido criada) depois do início da sequência.
        let accounts = match state.get_all() {
            Ok(value) => value,
            Err(err) => {
                sequence.abort(Some(uid), &err);
                return Err(err);
            }
        };
        let account = accounts.iter().find(|candidate| candidate.user_id == uid);
        // Always launch into the place/job of this account's own batch. Per-account
        // "saved game" overrides were removed so every account joins exactly the
        // game the user picked (previously a saved SavedPlaceId/SavedJobId
        // silently sent some accounts to a different server).
        let acct_place = request.place_id;
        // Servidor escolhido pela tela: confere a vaga antes desta conta e
        // troca de servidor quando enche (nunca o Job ID que a pessoa deu).
        let acct_job = batch_server_job(
            app,
            state.inner(),
            &mut batch_servers,
            &request,
            uid,
            sequence.queued_in_batch(request.batch) + 1,
        )
        .await
        .unwrap_or_else(|| request.job_id.clone());
        let launch_data = request.launch_data.clone();
        let follow_to = follow_target(&request);
        let follow_user = request.follow_user || follow_to.is_some();
        let acct_version_override = account
            .and_then(|a| a.fields.get("RobloxVersion"))
            .map(|raw| raw.trim().to_owned())
            .filter(|version| !version.is_empty());
        // Exceções desta conta. A fila é sequencial e o patch roda logo antes de
        // cada spawn, então cada cliente abre com o que a sua conta pediu.
        let (group_defaults, group_defaults_broken) = data::accounts::GroupDefaults::load_with_warning(&settings);
        if group_defaults_broken.is_some() {
            emit_launch_log(app, uid, "warn", "group-defaults", group_defaults_unreadable_log());
        }
        let acct_overrides = account.and_then(|a| account_client_overrides(&group_defaults.resolve(a)));
        let acct_start_minimized = acct_overrides
            .as_ref()
            .and_then(|o| o.start_minimized)
            .unwrap_or(start_minimized);

        let acct_target_desc = launch_target_description(request.join_vip, &request.link_code, &acct_job);
        emit_launch_log(
            app,
            uid,
            "info",
            "start",
            log_msg!(
                "Account {{index}}/{{total}} — place {{placeId}} ({{target}})",
                index = i + 1,
                total = total,
                placeId = acct_place,
                target = acct_target_desc
            ),
        );

        // Banida/encerrada: pula esta conta e segue a fila (commands/moderation.rs).
        if let Some(reason) = moderation_launch_block(state.inner(), app, &settings, uid).await {
            emit_launch_log(app, uid, "warn", "moderated", reason.clone());
            sequence.mark(uid, LaunchQueueState::Failed, Some(reason.render()));
            continue;
        }
        // Ideia 83: o motivo de a conta não poder jogar este jogo, em paralelo (não segura a fila).
        spawn_playability_note(app, state.inner(), uid, acct_place);

        let (acct_base_path, acct_version_id) = {
            resolve_launch_install(app, uid, acct_version_override.as_deref(), &settings, &catalog, request.outdated_prompt()).await
        };
        let acct_isolation_wipes_install = isolation_wipes_install(
            &settings.get_string("Isolation", "Mode"),
            acct_version_id.as_deref(),
        );
        let acct_use_old_join = resolve_use_old_join(
            acct_isolation_wipes_install,
            configured_old_join,
            acct_version_id.as_deref(),
        );

        // Guarda de versão (D1), relida a cada conta: outra versão aberta vira
        // pergunta; "não" pula só esta conta e a fila segue.
        tracker.cleanup_dead_processes();
        let running_keys = tracker.running_version_keys();
        // Lido a cada conta: ligar o toggle no meio da fila já vale para a próxima.
        let allow_launch_on_open_version = settings.get_bool("Versions", "AllowLaunchOnOpenVersion");
        if version_guard_blocks(&running_keys, &acct_version_id, allow_launch_on_open_version) {
            // O celular não faz a pergunta na tela do PC (cancelaria a do dono):
            // lá, "não" já vale e a conta fica de fora com o mesmo aviso.
            if request.remote || !ask_version_conflict(app, &running_keys, &acct_version_id).await {
                // O painel de sessão desenha `entry.error` cru: aqui vai frase, não
                // o código `version-conflict` que viaja no evento `launch-progress`.
                sequence.mark(
                    uid,
                    LaunchQueueState::Failed,
                    Some(version_conflict_message(
                        &running_keys,
                        &acct_version_id,
                        allow_launch_on_open_version,
                    )),
                );
                let _ = app.emit(
                    "launch-progress",
                    serde_json::json!({
                        "userId": uid,
                        "index": i,
                        "total": total,
                        "error": "version-conflict",
                    }),
                );
                continue;
            }
            emit_launch_log(app, uid, "warn", "version", version_conflict_accepted_log(&running_keys, &acct_version_id));
        }
        let _ = app.emit(
            "launch-progress",
            serde_json::json!({
                "userId": uid,
                "index": i,
                "total": total,
            }),
        );

        // O mesmo alvo que o launch de uma conta resolveria: VIP pelo código,
        // e "seguir usuário" ignorando o VIP.
        let mut resolved_launch = resolve_launch_job(&acct_job, request.join_vip, &request.link_code);
        if follow_user {
            resolved_launch.join_vip = false;
            resolved_launch.link_code.clear();
        }

        // Sorteio por conta: cada conta busca a lista de servidores públicos e
        // escolhe o seu, então o lote se espalha em vez de empilhar todo mundo
        // no mesmo servidor.
        if should_shuffle_server(request.shuffle_job, follow_user, &resolved_launch.job_id) {
            if let Some(job) = pick_shuffled_public_job(acct_place).await {
                emit_launch_log(
                    app,
                    uid,
                    "info",
                    "target",
                    log_msg!("Server picked for this account: {{job}}", job = job.clone()),
                );
                resolved_launch.job_id = job;
            }
        }

        if multi_roblox_on {
            // Falha de Multi Roblox aborta a fila inteira (diferente dos erros
            // por conta): sem o mutex, todo cliente novo derruba o anterior. A
            // pergunta diz isso (D3).
            match ensure_multi_roblox_enabled(effective_auto_close(auto_close_multi_conflicts, &request), reserve_singleton_event, Some(app), QuestionOwner::of_request(request.remote, request.batch)).await {
                Ok(Some(notice)) => emit_launch_log(app, uid, "warn", "multi-roblox", multi_roblox_notice_log(notice)),
                Ok(None) => {}
                Err(err) => {
                    sequence.abort(Some(uid), &err);
                    return Err(err);
                }
            }
        } else {
            let _ = windows::disable_multi_roblox();
        }

        windows::refresh_production_version().await;
        // Mesma pasta para o patch e para o spawn do old join (ver o launch de
        // uma conta, acima).
        // Item 17: a build escolhida pelo pedido desta conta (ver o launch de uma conta).
        let acct_kept =
            plan_kept_build_for_account(app, uid, request.build, acct_use_old_join, acct_version_id.is_some()).await;
        if acct_kept == KeptBuildPlan::Skip {
            sequence.mark(uid, LaunchQueueState::Failed, Some(SKIPPED_FOR_ROBLOX_UPDATE.to_string()));
            continue;
        }
        let (acct_use_old_join, acct_client_dir) = match acct_kept.dir() {
            Some(dir) => {
                kept_build_folder_line(app, uid, &dir);
                (false, dir)
            }
            None => resolve_client_dir(app, uid, acct_use_old_join, acct_version_id.as_deref(), &acct_base_path).await,
        };

        // Só o cliente anterior **desta** conta. Não fechou: segue com um aviso (D2).
        if auto_close_last_process && tracker.get_pid(uid).is_some() {
            let closed = tracker.kill_for_user_graceful_async(uid, 4500).await;
            if closed {
                tokio::time::sleep(std::time::Duration::from_millis(250)).await;
            } else {
                emit_launch_log(app, uid, "warn", "spawn", previous_client_still_open_log());
            }
        }

        let browser_tracker_id = account_browser_tracker_id(&state, uid);
        emit_launch_log(app, uid, "info", "auth", "Requesting authentication ticket...");
        // A volta depois de um 429 nunca renova a sessão (o refresh derruba
        // as outras sessões da conta).
        let ticket_result = if sequence.is_rate_limit_retry(uid) {
            auth_ticket_without_refresh(state.inner(), uid).await
        } else {
            run_with_session_retry(state.inner(), uid, |cookie| async move {
                api::auth::get_auth_ticket(&cookie).await
            })
            .await
        };
        // 403 seco: nova tentativa automática da fila, sem refresh, dentro do
        // limite de tentativas (commands/launch_retry.rs).
        let ticket_result = match ticket_result {
            Err(e) if api::auth::is_plain_ticket_refusal(&e) => {
                let retries = ticket_403_retries(launch_retry_limit(&settings));
                recover_ticket_403(app, state.inner(), uid, e, retries, || tracker.is_launch_cancelled()).await
            }
            other => other,
        };
        // 429: a conta volta para a fila no mesmo lugar e a fila espera antes
        // de tentá-la de novo (commands/launch_rate_limit.rs). Nada de sessão
        // morta nem de falha: é o Roblox pedindo calma.
        if let Err(e) = &ticket_result {
            if let Some(limit) = api::auth::ticket_rate_limit(e) {
                if let Some(pause) = sequence.defer_rate_limited(uid, limit.retry_after_secs, launch_retry_limit(&settings)) {
                    for (level, line) in rate_limit_pause_lines(pause, true) {
                        emit_launch_log(app, uid, level, "auth", line);
                    }
                    continue;
                }
            }
        }
        let ticket = match ticket_result {
            Ok(t) => {
                emit_launch_log(app, uid, "success", "auth", "Authentication ticket obtained");
                t
            }
            Err(e) => {
                let known = cached_moderation(uid, std::time::Instant::now());
                for (level, step, line) in auth_ticket_failure_lines(&e, known.as_ref()) {
                    emit_launch_log(app, uid, level, step, line);
                }
                mark_account_session_dead(state.inner(), app, uid, &e);
                if api::auth::is_account_moderated_error(&e) {
                    // Ban ou trava de captcha: `fetch_moderation` lê o estado e move para
                    // `moderadas` (só o ban valendo é chamado de banido); o aviso do
                    // Discord sai depois da leitura.
                    refresh_moderation_after_ticket_failure(app, uid, e.clone());
                } else {
                    notify_webhook(app, WebhookEventKind::LaunchFailed, uid, Some(auth_ticket_webhook_reason(&e, known.as_ref())), None);
                }
                sequence.mark(uid, LaunchQueueState::Failed, Some(e));
                // A fila segue com a próxima, depois de uma pausa curta.
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                continue;
            }
        };
        let private_join_result = run_with_session_retry(state.inner(), uid, |cookie| {
            let target = resolved_launch.clone();
            async move { resolve_private_join(&cookie, acct_place, &target).await }
        })
        .await;
        let private_join = match private_join_result {
            Ok(value) => value,
            Err(err) => {
                mark_account_session_dead(state.inner(), app, uid, &err);
                sequence.mark(uid, LaunchQueueState::Failed, Some(err));
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                continue;
            }
        };

        // "Close All Roblox" may have been clicked while this account was
        // fetching its ticket; don't spawn a client right after the kill.
        if tracker.is_launch_cancelled() {
            // Esta conta não chegou a abrir cliente, então vira `cancelled`
            // (e não `failed`); o resto da fila também.
            sequence.mark(uid, LaunchQueueState::Cancelled, None);
            sequence.cancel_remaining();
            break;
        }

        // Último passo antes do spawn (ver o launch de uma conta, acima): os
        // clientes que este lote já abriu reescrevem o XML enquanto esta conta
        // espera o ticket.
        let acct_window = patch_client_settings_for_launch(
            &settings,
            LaunchClientProfile::Normal,
            acct_overrides.as_ref(),
            Some(&acct_client_dir),
        );
        warn_client_settings_not_applied(app, uid, &acct_window);

        // O "quem entrou por último" do Roblox sai antes do spawn (ideia 63).
        clear_roblox_sign_in_before_launch(app, &settings, uid);
        let pids_before = windows::get_roblox_pids_before_launch();
        let acct_pid_wait_secs = pid_wait_seconds(acct_isolation_wipes_install);
        let pending_launch = tracker.add_pending_launch(
            uid,
            acct_version_id.clone(),
            std::time::Duration::from_secs(acct_pid_wait_secs + 30),
        );
        let job_for_spawn = resolved_launch.job_id.as_str();
        let acct_fallbacks_before = windows::protocol_fallback_count();
        let launch_result = if acct_use_old_join {
            windows::launch_old_join_from(
                &acct_client_dir,
                &ticket,
                follow_to.unwrap_or(private_join.place_id),
                job_for_spawn,
                &launch_data,
                follow_user,
                private_join.use_private_join,
                &private_join.access_code,
                &private_join.link_code,
                teleport_join,
            )
        } else {
            let url = windows::build_launch_url(
                &ticket,
                follow_to.unwrap_or(private_join.place_id),
                job_for_spawn,
                &browser_tracker_id,
                &launch_data,
                follow_user,
                private_join.use_private_join,
                &private_join.access_code,
                &private_join.link_code,
                teleport_join,
            );
            match &acct_kept {
                KeptBuildPlan::Open { exe, .. } => windows::launch_url_from(&url, exe),
                _ => windows::launch_url(&url).await,
            }
        };
        if windows::protocol_fallback_count() != acct_fallbacks_before && launch_result.is_ok() {
            warn_player_protocol_fallback(app, uid);
        }
        if let Err(err) = &launch_result {
            emit_launch_log(app, uid, "error", "spawn", log_msg!("Could not open the client: {{error}}", error = err.to_string()));
            notify_webhook(app, WebhookEventKind::LaunchFailed, uid, Some(WebhookReason::ClientDidNotOpen), None);
            sequence.mark(uid, LaunchQueueState::Failed, Some(err.clone()));
            tracker.clear_pending_launch(pending_launch);
            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
            continue;
        }

        let acct_detected_pid =
            wait_for_new_roblox_pid(&pids_before, std::time::Duration::from_secs(acct_pid_wait_secs)).await;
        // Ideia 41: o instalador do Roblox assumiu este launch? Só avisa.
        warn_if_installer_took_over(app, uid, acct_detected_pid, &browser_tracker_id);
        if acct_detected_pid.is_none() && !acct_isolation_wipes_install {
            emit_launch_log(app, uid, "warn", "pid", "PID not detected in the expected time");
            tracker.clear_pending_launch(pending_launch);
        }
        if acct_detected_pid.is_none() {
            // Sem PID não dá para afirmar que a conta entrou (nem rastreá-la).
            sequence.mark(uid, LaunchQueueState::Failed, Some(PID_NOT_DETECTED.to_string()));
        }
        if let Some(pid) = acct_detected_pid {
            emit_launch_log(app, uid, "success", "pid", log_msg!("Client started (PID {{pid}})", pid = pid));
            sequence.mark(uid, LaunchQueueState::Done, None);
            tracker.clear_pending_launch(pending_launch);
            // Para onde a reconexão automática volta (reconnect.rs).
            remember_launch_target(
                uid,
                LaunchedTarget {
                    place_id: acct_place,
                    job_id: acct_job.clone(),
                    launch_data: launch_data.clone(),
                    join_vip: request.join_vip,
                    link_code: request.link_code.clone(),
                    private: private_join.use_private_join,
                },
            );
            remember_browser_tracker_id(&state, uid, &browser_tracker_id);
            tracker.track_with_version(uid, pid, browser_tracker_id, acct_version_id.clone());
            // Gravação "After launch" (commands/recordings.rs): lote e preset.
            arm_recording_after_launch(uid, chrono::Utc::now().timestamp_millis());
            touch_catalog_version(&catalog, acct_version_id.as_deref());
            apply_windows_post_launch_profile(
                Some(app),
                &settings,
                LaunchClientProfile::Normal,
                pid,
            )
            .await;
            spawn_client_window_enforcement(
                app,
                pid,
                client_window_plan(ClientWindowInputs {
                    fullscreen: acct_window.fullscreen,
                    window_size: acct_window.window_size,
                    maximized: acct_window.maximized,
                    keeps_own_window: acct_overrides
                        .as_ref()
                        .is_some_and(|o| o.keeps_own_window()),
                    start_minimized: acct_start_minimized,
                    // Lido a cada conta: desligar no meio da fila já vale.
                    auto_arrange_grid: auto_arrange_grid_enabled(&settings),
                    saved_rect: None,
                }),
            );
            if acct_start_minimized {
                tauri::async_runtime::spawn(minimize_new_roblox_windows(
                    pids_before,
                    std::time::Duration::from_secs(14),
                ));
            }
            // Item 17: a vigia da build velha (ver o launch de uma conta).
            if let KeptBuildPlan::Open { version, watch: true, .. } = &acct_kept {
                watch_old_build_start(sequence, uid, pid, version, request.build.may_ask).await;
            }
        }

        // A próxima volta do laço espera o intervalo desta conta — se ainda
        // houver alguém na fila (com a fila parada pelo usuário, esperar aqui
        // seria prender o app sem ter o que fazer depois).
        previous = Some(PreviousLaunch {
            user_id: uid,
            started: iter_start,
            pid: acct_detected_pid,
        });
    }
    Ok(())
}

/// Fora do Windows: a mesma entrada na fila; o macOS roda a sequência, os
/// outros sistemas respondem que não dá.
#[cfg(not(target_os = "windows"))]
#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn launch_multiple(
    app: tauri::AppHandle,
    // Lidos pelo laço da fila (`run_launch_queue_macos`) a partir do
    // `AppHandle`; ficam na assinatura porque o preset chama este comando.
    _state: tauri::State<'_, AccountStore>, _settings: tauri::State<'_, SettingsStore>,
    user_ids: Vec<i64>, place_id: i64,
    job_id: String, launch_data: String,
    // Opcional para aceitar chamadas que não mandam o campo (Tauri trata a
    // chave ausente como `None`); `None` = não sortear.
    shuffle_job: Option<bool>,
    follow_user_id: Option<i64>,
    unattended: Option<bool>,
    auto_server: Option<AutoServerPick>,
    // Item 17: só o Windows pergunta sobre a atualização do Roblox.
    ask_roblox_update: Option<bool>,
) -> Result<LaunchOutcome, String> {
    let _ = ask_roblox_update;
    #[cfg(target_os = "macos")]
    {
        if user_ids.is_empty() {
            // Ver o caminho Windows: lote vazio não reserva sequência nenhuma.
            return Ok(LaunchOutcome::ran(0));
        }

        // Ver o caminho Windows: fila livre, este comando roda a sequência;
        // fila rodando, o lote entra no fim dela e o comando volta na hora.
        let request = LaunchRequest {
            place_id,
            job_id,
            launch_data,
            follow_user: false,
            join_vip: false,
            link_code: String::new(),
            shuffle_job: shuffle_job_requested(shuffle_job),
            follow_user_id,
            unattended: unattended.unwrap_or(false),
            batch: remote_launch_batch().unwrap_or_else(next_launch_batch),
            remote: remote_launch_batch().is_some(),
            auto_server,
            build: LaunchBuildChoice::default(),
        };
        let sequence = match launch_queue_admit(&app, &user_ids, &request).await? {
            Admitted::Appended(added) => return Ok(LaunchOutcome::appended(added)),
            Admitted::Started(sequence) => sequence,
        };

        platform::macos::tracker().reset_launch_cancelled();

        run_launch_queue_macos(&sequence, None).await?;
        sequence.finish();
        let _ = app.emit("launch-complete", serde_json::json!({}));
        Ok(LaunchOutcome::ran(user_ids.len()))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (app, user_ids, place_id, job_id, launch_data, shuffle_job, follow_user_id, unattended, auto_server);
        Err("Launching is only supported on Windows and macOS".to_string())
    }
}

/// O laço do dono no macOS: o mesmo desenho do `run_launch_queue_windows` —
/// a próxima conta `queued` da fila compartilhada, com o pedido do lote dela,
/// e a espera entre contas antes de cada uma.
#[cfg(target_os = "macos")]
async fn run_launch_queue_macos(
    sequence: &LaunchSequenceGuard,
    mut previous: Option<PreviousLaunch>,
) -> Result<(), String> {
    use platform::macos;

    let app = &sequence.app;
    let state = app.state::<AccountStore>();
    let settings = app.state::<SettingsStore>();

    // macOS mantém o espaçamento próprio (sem o piso de 8 s do Windows),
    // mas já sem o cast que fazia um valor negativo virar `u64::MAX`.
    let raw_delay = join_delay_setting(&settings);
    let delay = configured_join_delay_seconds(Some(raw_delay.as_str()).filter(|s| !s.trim().is_empty()));
    let multi_roblox_on = settings.get_bool("General", "EnableMultiRbx");
    let async_join = settings.get_bool("General", "AsyncJoin");
    let teleport_join = settings.get_bool("Developer", "IsTeleport");
    let old_join_wanted = settings.get_bool("Developer", "UseOldJoin");
    let auto_close_last_process = settings.get_bool("General", "AutoCloseLastProcess");
    let tracker = macos::tracker();
    let mut batch_servers = BatchServers::default();
    loop {
        if tracker.is_launch_cancelled() {
            sequence.cancel_remaining();
            break;
        }
        let Some(next) = sequence.next_or_finish() else {
            break;
        };

        // Ver o caminho Windows: a espera vem antes da próxima conta, e o laço
        // volta ao topo depois dela.
        if previous.take().is_some() {
            if async_join {
                tracker.reset_next_account();
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(120);
                while !tracker.is_next_account()
                    && !tracker.is_launch_cancelled()
                    && sequence.queued_count() > 0
                {
                    if std::time::Instant::now() > deadline {
                        break;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                }
            } else {
                let delay = join_delay_for_gap(&settings, delay);
                wait_before_next_account(
                    sequence,
                    std::time::Duration::from_secs(delay),
                    || tracker.is_launch_cancelled(),
                )
                .await;
            }
            continue;
        }

        let NextLaunch {
            user_id: uid,
            request,
            index: i,
            total,
        } = next;

        // Conta cancelada pela UI enquanto a fila andava: pular é só não
        // fazer nada por ela — nenhum cliente já aberto é tocado.
        if !sequence.mark(uid, LaunchQueueState::Launching, None) {
            continue;
        }
        let started = std::time::Instant::now();

        if let Some(reason) = moderation_launch_block(state.inner(), app, &settings, uid).await {
            emit_launch_log(app, uid, "warn", "moderated", reason.clone());
            sequence.mark(uid, LaunchQueueState::Failed, Some(reason.render()));
            continue;
        }

        // Always launch into the place/job of this account's own batch
        // (per-account saved-game overrides removed — see the Windows path).
        let acct_place = request.place_id;
        let acct_job = batch_server_job(
            app,
            state.inner(),
            &mut batch_servers,
            &request,
            uid,
            sequence.queued_in_batch(request.batch) + 1,
        )
        .await
        .unwrap_or_else(|| request.job_id.clone());
        let follow_to = follow_target(&request);
        let follow_user = request.follow_user || follow_to.is_some();
        let _ = app.emit(
            "launch-progress",
            serde_json::json!({
                "userId": uid,
                "index": i,
                "total": total,
            }),
        );
        let mut resolved_launch = resolve_launch_job(&acct_job, request.join_vip, &request.link_code);
        if follow_user {
            resolved_launch.join_vip = false;
            resolved_launch.link_code.clear();
        }

        // Sorteio por conta (ver o caminho Windows): cada conta escolhe o
        // seu servidor público, não o mesmo para todas.
        if should_shuffle_server(request.shuffle_job, follow_user, &resolved_launch.job_id) {
            if let Some(job) = pick_shuffled_public_job(acct_place).await {
                resolved_launch.job_id = job;
            }
        }
        if multi_roblox_on {
            let enabled = match macos::enable_multi_roblox() {
                Ok(value) => value,
                Err(err) => {
                    sequence.abort(Some(uid), &err);
                    return Err(err);
                }
            };
            if !enabled {
                let err =
                    "Failed to enable Multi Roblox. Close all Roblox processes and try again."
                        .to_string();
                sequence.abort(Some(uid), &err);
                return Err(err);
            }
        } else {
            let _ = macos::disable_multi_roblox();
        }

        let acct_overrides = state
            .get_all()
            .ok()
            .and_then(|list| list.into_iter().find(|a| a.user_id == uid))
            .and_then(|a| account_client_overrides(&data::accounts::effective_account_fields(&a, &settings)));
        patch_client_settings_for_launch(
            &settings,
            LaunchClientProfile::Normal,
            acct_overrides.as_ref(),
            None,
        );

        // Só o cliente anterior desta conta.
        if auto_close_last_process && tracker.get_pid(uid).is_some() {
            tracker.kill_for_user(uid);
            tokio::time::sleep(std::time::Duration::from_millis(1000)).await;
        }

        let browser_tracker_id = account_browser_tracker_id(&state, uid);
        let ticket = match run_with_session_retry(state.inner(), uid, |cookie| async move {
            api::auth::get_auth_ticket(&cookie).await
        })
        .await
        {
            Ok(value) => value,
            Err(err) => {
                mark_account_session_dead(state.inner(), &app, uid, &err);
                sequence.mark(uid, LaunchQueueState::Failed, Some(err));
                continue;
            }
        };
        let private_join = match run_with_session_retry(state.inner(), uid, |cookie| {
            let target = resolved_launch.clone();
            async move { resolve_private_join(&cookie, acct_place, &target).await }
        })
        .await
        {
            Ok(value) => value,
            Err(err) => {
                mark_account_session_dead(state.inner(), &app, uid, &err);
                sequence.mark(uid, LaunchQueueState::Failed, Some(err));
                continue;
            }
        };

        // Cancelado durante o auth: esta conta não chega a abrir cliente.
        if tracker.is_launch_cancelled() {
            sequence.mark(uid, LaunchQueueState::Cancelled, None);
            sequence.cancel_remaining();
            break;
        }

        let pids_before = macos::get_roblox_pids();
        let launch_result = if old_join_wanted {
            macos::launch_old_join(
                &ticket,
                follow_to.unwrap_or(private_join.place_id),
                &resolved_launch.job_id,
                &request.launch_data,
                follow_user,
                private_join.use_private_join,
                &private_join.access_code,
                &private_join.link_code,
                teleport_join,
            )
        } else {
            let url = macos::build_launch_url(
                &ticket,
                follow_to.unwrap_or(private_join.place_id),
                &resolved_launch.job_id,
                &browser_tracker_id,
                &request.launch_data,
                follow_user,
                private_join.use_private_join,
                &private_join.access_code,
                &private_join.link_code,
                teleport_join,
            );
            macos::launch_url(&url)
        };
        if let Err(err) = &launch_result {
            sequence.mark(uid, LaunchQueueState::Failed, Some(err.clone()));
            continue;
        }

        let pid = wait_for_new_roblox_pid(&pids_before, std::time::Duration::from_secs(12)).await;
        if let Some(pid) = pid {
            remember_browser_tracker_id(&state, uid, &browser_tracker_id);
            tracker.track(uid, pid, browser_tracker_id);
            sequence.mark(uid, LaunchQueueState::Done, None);
        } else {
            // Sem PID não dá para afirmar que a conta entrou.
            sequence.mark(uid, LaunchQueueState::Failed, Some(PID_NOT_DETECTED.to_string()));
        }
        previous = Some(PreviousLaunch {
            user_id: uid,
            started,
            pid,
        });
    }
    Ok(())
}

/// Levanta a flag de cancelamento no tracker. Separada do comando para poder
/// ser testada sem `AppHandle`.
fn signal_cancel_launch() {
    #[cfg(target_os = "windows")]
    platform::windows::tracker().cancel_launch();
    #[cfg(target_os = "macos")]
    platform::macos::tracker().cancel_launch();
}

#[tauri::command]
fn cancel_launch(app: tauri::AppHandle) -> Result<(), String> {
    signal_cancel_launch();
    // O loop só marcaria as restantes como `cancelled` no próximo checkpoint,
    // que pode levar mais de 8 s (o intervalo de espaçamento). Quem apertou
    // "Close All" precisa ver a fila esvaziar na hora. E a fila para de aceitar
    // lote no fim: o laço vai cancelar o que sobrou quando acordar, então um
    // launch disparado agora espera a sequência acabar (ou é recusado).
    with_launch_queue(|queue| queue.close_to_appends());
    launch_queue_cancel_all_queued(&app);
    Ok(())
}

/// "Próxima conta" do modo uma-conta-por-vez (`AsyncJoin`): solta a espera do
/// laço da fila. Não fecha nada.
#[tauri::command]
fn next_account() -> Result<(), String> {
    #[cfg(target_os = "windows")]
    platform::windows::tracker().signal_next_account();
    #[cfg(target_os = "macos")]
    platform::macos::tracker().signal_next_account();
    Ok(())
}

/// O botão Fechar de uma conta: fecha **só** o cliente dela. `false` quando a
/// conta não tem cliente rastreado.
#[tauri::command]
fn cmd_kill_roblox(user_id: i64) -> Result<bool, String> {
    #[cfg(target_os = "windows")]
    {
        Ok(platform::windows::tracker().kill_for_user(user_id))
    }
    #[cfg(target_os = "macos")]
    {
        Ok(platform::macos::tracker().kill_for_user(user_id))
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = user_id;
        Err("Not supported on this platform".to_string())
    }
}

/// Traz para a frente a janela do cliente da conta. Sem cliente rastreado ou
/// sem janela: `false`.
#[tauri::command]
fn focus_roblox_window(user_id: i64) -> Result<bool, String> {
    #[cfg(target_os = "windows")]
    {
        // A janela que o preview (Sessão ou Live) deixou invisível volta a aparecer.
        platform::windows::thumbs_unhide(user_id);
        let window = platform::windows::tracker()
            .get_pid(user_id)
            .and_then(platform::windows::find_main_window);
        Ok(window.is_some_and(platform::windows::focus_window))
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = user_id;
        Ok(false)
    }
}

/// Quantas janelas o "Arrange in grid" pôs no lugar, de quantas abertas.
#[derive(Debug, Clone, Copy, serde::Serialize)]
struct GridArrangeResult {
    arranged: usize,
    total: usize,
}

/// List physical monitors so the Console can offer them as grid targets.
#[tauri::command]
fn list_display_monitors() -> Result<serde_json::Value, String> {
    #[cfg(target_os = "windows")]
    {
        return Ok(serde_json::to_value(platform::windows::list_monitors())
            .unwrap_or_else(|_| serde_json::json!([])));
    }
    #[cfg(not(target_os = "windows"))]
    {
        Ok(serde_json::json!([]))
    }
}

/// Arrange the open Roblox windows into the grid across the selected monitors
/// (1-based indices; empty = all monitors) — the same slots the automatic grid
/// uses. Accounts with their own window size (launch exception) are left
/// alone, and the cell is the global window size when it is on.
///
/// The button also brings the arranged windows to the front (without taking
/// focus); see `arrange_windows_grid_with`.
#[tauri::command]
fn arrange_windows_grid(
    state: tauri::State<'_, AccountStore>, settings: tauri::State<'_, SettingsStore>,
    monitor_indices: Vec<usize>,
    gap: i32,
) -> Result<GridArrangeResult, String> {
    arrange_windows_grid_with(state, settings, monitor_indices, gap, true)
}

/// `bring_to_front`: só o botão. O fim de um preset (`arrange_after_preset`)
/// arruma sem mexer na ordem das janelas — é automação de launch, e a pessoa
/// pode estar usando outra coisa por cima.
fn arrange_windows_grid_with(
    state: tauri::State<'_, AccountStore>, settings: tauri::State<'_, SettingsStore>,
    monitor_indices: Vec<usize>,
    gap: i32,
    bring_to_front: bool,
) -> Result<GridArrangeResult, String> {
    #[cfg(target_os = "windows")]
    {
        let size = global_window_size(&settings, LaunchClientProfile::Normal);
        let excluded = grid_excluded_pids(state.inner());
        let style = grid_window_style(&settings);
        let arrange = if bring_to_front {
            platform::windows::arrange_roblox_grid_in_front
        } else {
            platform::windows::arrange_roblox_grid
        };
        let rules = grid_account_rules(state.inner());
        let (arranged, total) = arrange(&monitor_indices, gap, size, &excluded, &rules, style)?;
        return Ok(GridArrangeResult { arranged, total });
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (state, settings, monitor_indices, gap, bring_to_front);
        Err("Grid de janelas só é suportado no Windows.".to_string())
    }
}

/// "Close All Roblox": o botão explícito que fecha **todo** cliente do Roblox
/// e para a fila. Devolve quantos fecharam.
#[tauri::command]
fn cmd_kill_all_roblox() -> Result<u32, String> {
    // Mesmo motivo do `cancel_launch`: o laço vai cancelar o resto da fila ao
    // ver o cancelamento, então lote nenhum entra no fim dela agora.
    with_launch_queue(|queue| queue.close_to_appends());
    #[cfg(windows)]
    {
        let clients = platform::windows::tracker();
        let closed = platform::windows::kill_all_roblox();
        clients.cancel_launch();
        for client in clients.get_all() {
            clients.untrack(client.user_id);
        }
        Ok(closed)
    }
    #[cfg(target_os = "macos")]
    {
        let clients = platform::macos::tracker();
        let closed = platform::macos::kill_all_roblox();
        clients.cancel_launch();
        for client in clients.get_all() {
            clients.untrack(client.user_id);
        }
        Ok(closed)
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        Err("Not supported on this platform".to_string())
    }
}

/// Memória e limite de um cliente (em `get_running_instances`), do teto de
/// memória (commands/memory_ceiling.rs, PRO). Mora aqui porque o
/// `RunningInstance` existe nas duas builds; na grátis é sempre `None`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientMemoryView {
    /// Memória privada agora (a do Gerenciador de Tarefas), relida a cada
    /// passada de 2 s.
    pub memory_mb: Option<u64>,
    /// O limite que vale agora (`None` = sem limite).
    pub limit_mb: Option<u64>,
    /// Acima do limite nesta passada.
    pub over: bool,
    /// Quando o app pediu para liberar pela última vez (neste PID). Fica depois
    /// de a memória cair: a tela explica que ela fica mais baixa até o jogo
    /// precisar de novo.
    pub trimmed_at_ms: Option<i64>,
}

/// O controle de CPU de um cliente (em `get_running_instances`), do
/// commands/cpu_control.rs (PRO). Mora aqui pelo mesmo motivo do
/// `ClientMemoryView`; na grátis é sempre `None`. O que a conta escolheu a tela
/// lê dos campos dela; isto diz se o Windows já aplicou.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientCpuView {
    /// A escolha de agora está aplicada no Job do cliente.
    pub applied: bool,
    /// Ainda não aplicada (cliente recém-aberto, na carência).
    pub pending: bool,
    /// O Windows recusou a escolha de agora (o Console diz o motivo).
    pub failed: bool,
    /// O modo de eficiência (EcoQoS) do controle está ligado neste cliente.
    pub eco: bool,
    /// Os núcleos em que o controle o pôs (`efficiency`/`performance`);
    /// `None` = todos.
    pub cores: Option<String>,
    /// "Só no fundo": este é o cliente em uso, e por isso roda sem os limites.
    pub lifted: bool,
}

/// Um cliente aberto, para o Painel de Sessão (`get_running_instances`). Os
/// nomes vão em snake_case: a tela lê `user_id` e `browser_tracker_id` assim.
#[derive(serde::Serialize)]
pub struct RunningInstance {
    pid: u32,
    user_id: i64,
    browser_tracker_id: String,
    /// Aberto fora do app (pelo site) e reconhecido depois — ver external_clients.rs.
    adopted: bool,
    /// Queda lida do log do cliente — ver client_health.rs. `None` enquanto o
    /// monitor não viu este PID.
    health: Option<ClientHealthView>,
    /// Memória e limite do cliente — ver memory_ceiling.rs. `None` para o
    /// cliente do site, sem a feature `memory-trim`, na build grátis e com a
    /// licença PRO vencida.
    memory: Option<ClientMemoryView>,
    /// Controle de CPU — ver cpu_control.rs. `None` para o cliente do site, na
    /// build grátis e com a licença PRO vencida.
    cpu: Option<ClientCpuView>,
    /// CPU %, memória e tempo aberto — ver process_usage.rs (só leitura, as
    /// duas builds, também o cliente do site). `None` na leitura que falhou
    /// (o processo fechou) e fora do Windows.
    usage: Option<ProcessUsage>,
}

/// Os clientes rastreados que continuam abertos, sem ordem garantida.
#[tauri::command]
fn get_running_instances() -> Result<Vec<RunningInstance>, String> {
    #[cfg(target_os = "windows")]
    {
        let open: Vec<_> = platform::windows::tracker()
            .get_all()
            .into_iter()
            // Cliente morto que o tracker ainda não esqueceu: não está aberto.
            .filter(|p| client_still_open(client_health_of(p.user_id, p.pid).as_ref()))
            .collect();
        let mut usages = process_usages(&open.iter().map(|p| p.pid).collect::<Vec<_>>());
        let rows = open
            .into_iter()
            .map(|p| RunningInstance {
                health: client_health_of(p.user_id, p.pid),
                memory: client_memory_of(p.user_id),
                cpu: client_cpu_of(p.user_id),
                usage: usages.remove(&p.pid),
                pid: p.pid,
                user_id: p.user_id,
                browser_tracker_id: p.browser_tracker_id,
                adopted: p.adopted,
            })
            .collect();
        Ok(rows)
    }
    #[cfg(target_os = "macos")]
    {
        let rows = platform::macos::tracker()
            .get_all()
            .into_iter()
            .map(|p| RunningInstance {
                pid: p.pid,
                user_id: p.user_id,
                browser_tracker_id: p.browser_tracker_id,
                adopted: false,
                health: None,
                memory: None,
                cpu: None,
                usage: None,
            })
            .collect();
        Ok(rows)
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        Ok(Vec::new())
    }
}

/// Liga o Multi Roblox na hora (Settings). Não pergunta e não fecha nada.
#[tauri::command]
fn cmd_enable_multi_roblox() -> Result<bool, String> {
    #[cfg(target_os = "windows")]
    {
        platform::windows::enable_multi_roblox()
    }
    #[cfg(not(target_os = "windows"))]
    {
        Err("Not supported on this platform".to_string())
    }
}

/// Desliga o Multi Roblox: solta as travas do app. Nenhum cliente fecha.
#[tauri::command]
fn cmd_disable_multi_roblox() -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        platform::windows::disable_multi_roblox()
    }
    #[cfg(not(target_os = "windows"))]
    {
        Ok(())
    }
}

/// A pasta da instalação do Roblox que o app usaria (só lê).
#[tauri::command]
fn cmd_get_roblox_path() -> Result<String, String> {
    #[cfg(target_os = "windows")]
    {
        platform::windows::get_roblox_path()
    }
    #[cfg(not(target_os = "windows"))]
    {
        Err("Not supported on this platform".to_string())
    }
}

/// Grava o Unlock FPS na hora. Grátis: é o FPS dos perfis de otimização, que
/// vieram do projeto original (14/11/2026).
#[tauri::command]
fn cmd_apply_fps_unlock(max_fps: u32) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        use platform::windows;
        // Também entra no que é devolvido (ideia 21), com a opção ligada ou não.
        let snapshot = windows::snapshot_roblox_settings(windows::roblox_settings_files(None));
        let result = windows::apply_fps_unlock(max_fps);
        windows::record_roblox_settings_change(snapshot);
        return result;
    }
    // D9: sem a linha que citava um `settings` que este comando não tem (não
    // compilava fora do Windows).
    #[cfg(target_os = "macos")]
    {
        return platform::macos::apply_fps_unlock(max_fps);
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = max_fps;
        Err("Not supported on this platform".to_string())
    }
}


// Máquina de estados da fila de launch observável. Tudo aqui roda sobre
// `LaunchQueue` (lógica pura) — os wrappers `launch_queue_*` só acrescentam o
// `AppHandle` e a emissão do evento, que não dá para instanciar em teste.
#[cfg(test)]
mod wrong_account_queue_tests {
    use super::*;

    /// Pedido do dono (31/10/2026): a fila não para mais sozinha; o padrão é
    /// perguntar, e a resposta com "não perguntar de novo" vira a escolha.
    #[test]
    fn the_setting_defaults_to_asking() {
        assert_eq!(WrongAccountQueue::from_setting(""), WrongAccountQueue::Ask);
        assert_eq!(WrongAccountQueue::from_setting("ask"), WrongAccountQueue::Ask);
        assert_eq!(WrongAccountQueue::from_setting("bogus"), WrongAccountQueue::Ask);
        assert_eq!(WrongAccountQueue::from_setting("continue"), WrongAccountQueue::Continue);
        assert_eq!(WrongAccountQueue::from_setting(" stop "), WrongAccountQueue::Stop);
    }

    #[test]
    fn the_answer_command_is_registered_and_never_closes_a_client() {
        let lib = include_str!("../lib.rs");
        assert!(lib.contains("answer_wrong_account_queue,"));
        let source = include_str!("launch.rs");
        let start = source.find("fn answer_wrong_account_queue(").expect("command");
        let end = start + source[start..].find("\n}\n").unwrap();
        let body = &source[start..end];
        assert!(body.contains("release_launch_queue()"));
        for forbidden in ["kill", "terminate", "close_client", "cancel_launch("] {
            assert!(!body.contains(forbidden), "{forbidden}");
        }
    }

    /// A trava é olhada no topo de cada volta do laço da fila, antes da
    /// próxima conta.
    #[test]
    fn the_queue_loop_waits_while_the_question_is_open() {
        let source = include_str!("launch.rs");
        let start = source.find("async fn run_launch_queue_windows(").expect("loop");
        let body = &source[start..];
        let held = body.find("wait_while_launch_queue_held(sequence").expect("hold check");
        let next = body.find("sequence.next_or_finish()").expect("next account");
        assert!(held < next);
    }
}

#[cfg(test)]
mod launch_queue_tests {
    use super::*;

    /// Pedido do dono (23/10/2026): com uma reconexão automática abrindo uma
    /// conta, o Play recusava na hora. Agora espera ela terminar.
    #[test]
    fn play_waits_for_an_automatic_reconnect_instead_of_refusing() {
        assert!(keep_waiting_for_busy_launch(std::time::Duration::from_secs(0)));
        assert!(keep_waiting_for_busy_launch(std::time::Duration::from_secs(60)));
        assert!(!keep_waiting_for_busy_launch(std::time::Duration::from_secs(91)));
    }

    /// `last_use` alimenta a coluna "3d"/"2mo" e a bolinha de envelhecimento: só
    /// pode andar quando o cliente subiu de fato, nunca na tentativa.
    #[test]
    fn only_a_finished_launch_counts_as_usage() {
        assert!(launch_state_means_used(LaunchQueueState::Done));
        for state in [
            LaunchQueueState::Queued,
            LaunchQueueState::Launching,
            LaunchQueueState::Failed,
            LaunchQueueState::Cancelled,
        ] {
            assert!(
                !launch_state_means_used(state),
                "{state:?} não é uso: a conta pode nem ter aberto"
            );
        }
    }

    /// O aviso "lote terminou" do Discord conta cada estado, e o launch de uma
    /// conta só não é lote.
    #[test]
    fn a_finished_batch_reports_how_many_opened_failed_and_were_cancelled() {
        let entry = |user_id, state| LaunchQueueEntry {
            state,
            ..LaunchQueueEntry::queued(user_id, &LaunchRequest::default(), 0)
        };
        assert_eq!(launch_batch_result(&[entry(1, LaunchQueueState::Done)]), None);
        assert_eq!(
            launch_batch_result(&[
                entry(1, LaunchQueueState::Done),
                entry(2, LaunchQueueState::Done),
                entry(3, LaunchQueueState::Failed),
                entry(4, LaunchQueueState::Cancelled),
            ]),
            Some((2, 1, 1))
        );
    }

    /// A geração do primeiro lote de uma fila nova. Os testes usam o número
    /// direto porque é o que o dono recebe de `try_start`.
    const FIRST: u64 = 1;

    /// Fila pronta com as contas todas em `queued` — reservada, como no app.
    fn queue_with(user_ids: &[i64]) -> LaunchQueue {
        let mut queue = LaunchQueue::default();
        assert_eq!(queue.try_start(user_ids, 123, "job-abc", 1_000), Some(FIRST));
        queue
    }

    fn states(queue: &LaunchQueue) -> Vec<LaunchQueueState> {
        queue.entries.iter().map(|entry| entry.state).collect()
    }

    // ---- início / substituição do lote --------------------------------------

    #[test]
    fn a_fresh_queue_is_inactive_and_empty() {
        let queue = LaunchQueue::default();
        let snapshot = queue.snapshot();
        assert!(snapshot.entries.is_empty());
        assert!(!snapshot.active);
        assert_eq!(snapshot.place_id, 0);
        assert_eq!(snapshot.job_id, "");
    }

    #[test]
    fn starting_a_batch_queues_every_account_and_activates_the_queue() {
        let queue = queue_with(&[10, 20, 30]);
        let snapshot = queue.snapshot();
        assert!(snapshot.active);
        assert_eq!(snapshot.place_id, 123);
        assert_eq!(snapshot.job_id, "job-abc");
        assert_eq!(
            states(&queue),
            vec![
                LaunchQueueState::Queued,
                LaunchQueueState::Queued,
                LaunchQueueState::Queued
            ]
        );
        assert!(snapshot.entries.iter().all(|entry| entry.error.is_none()));
        assert!(snapshot
            .entries
            .iter()
            .all(|entry| entry.updated_at_ms == 1_000));
    }

    #[test]
    fn the_snapshot_keeps_the_original_account_order() {
        // Ordem de launch = ordem recebida do frontend; nada aqui reordena.
        let queue = queue_with(&[30, 10, 20, 7]);
        let ids: Vec<i64> = queue
            .snapshot()
            .entries
            .iter()
            .map(|entry| entry.user_id)
            .collect();
        assert_eq!(ids, vec![30, 10, 20, 7]);
    }

    #[test]
    fn starting_a_new_batch_replaces_the_previous_queue() {
        let mut queue = queue_with(&[1, 2, 3]);
        queue.set_state(1, LaunchQueueState::Launching, None, 1_100);
        queue.set_state(1, LaunchQueueState::Done, None, 1_200);
        assert!(queue.finish(FIRST));
        assert!(queue.release(FIRST, 1_300));

        assert_eq!(queue.try_start(&[9, 8], 777, "outro-job", 2_000), Some(2));

        let snapshot = queue.snapshot();
        assert!(snapshot.active);
        assert_eq!(snapshot.place_id, 777);
        assert_eq!(snapshot.job_id, "outro-job");
        let ids: Vec<i64> = snapshot.entries.iter().map(|entry| entry.user_id).collect();
        assert_eq!(ids, vec![9, 8]);
        assert_eq!(queue.state_of(1), None);
    }


    // ---- pedido remoto (celular): lote próprio e sem auto-close -----------------

    #[test]
    fn a_remote_request_never_passes_auto_close() {
        let remote = LaunchRequest { remote: true, ..request(1, "") };
        assert!(!effective_auto_close(true, &remote), "remote ignores the opt-in");
        assert!(effective_auto_close(true, &request(1, "")), "a click on the PC keeps it");
        assert!(!effective_auto_close(false, &request(1, "")));
        // O laço passa o pedido da entrada pelo filtro antes de chamar o Multi Roblox.
        let src = include_str!("launch.rs");
        let body = src.split("async fn run_launch_queue_windows(").nth(1).unwrap().split("\n\u{7d}\n").next().unwrap();
        assert!(body.contains("effective_auto_close(auto_close_multi_conflicts, &request)"));
        assert!(!body.contains("ensure_multi_roblox_enabled(auto_close_multi_conflicts"));
    }

    #[test]
    fn the_task_local_marks_requests_as_remote_with_their_own_batch() {
        assert_eq!(remote_launch_batch(), None);
        let seen = futures_lite_block(REMOTE_LAUNCH_BATCH.scope(77, async { remote_launch_batch() }));
        assert_eq!(seen, Some(77));
    }

    fn futures_lite_block<F: std::future::Future>(f: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread().build().unwrap().block_on(f)
    }

    #[test]
    fn revoking_a_remote_batch_keeps_a_pc_click_for_the_same_account() {
        let mut queue = LaunchQueue::default();
        let pc = LaunchRequest { batch: 5, ..request(1, "a") };
        assert_eq!(queue.admit(&[1, 2], &pc, 1_000), Admission::Started(FIRST));
        // O celular pede 2 e 3 em outro lote: a 2 já espera pelo clique do PC (não entra de novo).
        let phone = LaunchRequest { batch: 9, remote: true, ..request(1, "a") };
        assert_eq!(queue.admit(&[2, 3], &phone, 2_000), Admission::Appended { added: 1 });
        assert_eq!(queue.cancel_queued_in_batch(9, 3_000), 1);
        let states: Vec<_> = queue.entries.iter().map(|e| (e.user_id, e.state)).collect();
        assert_eq!(
            states,
            vec![
                (1, LaunchQueueState::Queued),
                (2, LaunchQueueState::Queued),
                (3, LaunchQueueState::Cancelled)
            ]
        );
    }

    #[test]
    fn a_remote_batch_drops_only_the_accounts_no_longer_allowed() {
        let mut queue = LaunchQueue::default();
        let pc = LaunchRequest { batch: 5, ..request(1, "a") };
        queue.admit(&[1], &pc, 1_000);
        let phone = LaunchRequest { batch: 9, remote: true, ..request(1, "a") };
        queue.admit(&[2, 3, 4], &phone, 2_000);
        // A 3 saiu do perfil; a 1 é do PC (outro lote) e fica mesmo "não permitida".
        assert_eq!(queue.cancel_queued_in_batch_where(9, 3_000, |id| id == 3 || id == 1), 1);
        let states: Vec<_> = queue.entries.iter().map(|e| (e.user_id, e.state)).collect();
        assert_eq!(
            states,
            vec![
                (1, LaunchQueueState::Queued),
                (2, LaunchQueueState::Queued),
                (3, LaunchQueueState::Cancelled),
                (4, LaunchQueueState::Queued)
            ]
        );
    }

    #[test]
    fn revoking_a_remote_batch_leaves_a_launching_account_alone() {
        let mut queue = LaunchQueue::default();
        let phone = LaunchRequest { batch: 9, remote: true, ..request(1, "a") };
        queue.admit(&[1, 2], &phone, 1_000);
        assert!(queue.set_state(1, LaunchQueueState::Launching, None, 1_500));
        assert_eq!(queue.cancel_queued_in_batch(9, 2_000), 1);
        assert_eq!(queue.state_of(1), Some(LaunchQueueState::Launching));
    }

    // ---- reserva da sequência -------------------------------------------------

    #[test]
    fn a_free_queue_accepts_a_new_sequence() {
        let mut queue = LaunchQueue::default();
        assert_eq!(queue.try_start(&[1, 2], 123, "job-abc", 1_000), Some(FIRST));
        assert!(queue.snapshot().active);
        assert!(queue.is_owner(FIRST));
        assert_eq!(states(&queue), vec![LaunchQueueState::Queued; 2]);
    }

    /// "Entrar seguindo o amigo" (14/10/2026): o link de entrada usa o
    /// usuário, e o `place_id` do pedido continua sendo o jogo dele.
    #[test]
    fn following_a_friend_targets_the_user_and_keeps_the_game() {
        let follow = LaunchRequest { place_id: 79546208627805, follow_user_id: Some(5017381491), ..LaunchRequest::default() };
        assert_eq!(follow_target(&follow), Some(5017381491));
        assert_eq!(follow.place_id, 79546208627805);
        assert_eq!(follow_target(&LaunchRequest::default()), None);
        for bad in [0, -1] {
            let request = LaunchRequest { follow_user_id: Some(bad), ..LaunchRequest::default() };
            assert_eq!(follow_target(&request), None, "{bad}");
        }
        // O sorteio de servidor nunca briga com "seguir".
        assert!(!should_shuffle_server(true, follow_target(&follow).is_some(), ""));
    }

    /// Pedido de launch com o alvo dado e o resto padrão.
    fn request(place_id: i64, job_id: &str) -> LaunchRequest {
        LaunchRequest {
            place_id,
            job_id: job_id.to_string(),
            ..LaunchRequest::default()
        }
    }

    fn ids(queue: &LaunchQueue) -> Vec<i64> {
        queue.entries.iter().map(|entry| entry.user_id).collect()
    }

    /// Fila aberta por um launch do usuário (`admit`), que aceita lote no fim.
    fn appendable_with(user_ids: &[i64]) -> LaunchQueue {
        let mut queue = LaunchQueue::default();
        assert_eq!(
            queue.admit(user_ids, &request(123, "job-abc"), 1_000),
            Admission::Started(FIRST)
        );
        queue
    }

    /// Item 17: a build velha fechou antes do jogo e o Roblox foi atualizado —
    /// a conta volta para a fila (só ela, só para o dono, nunca a que ainda
    /// espera a vez) e o pedido leva a escolha de build junto.
    #[test]
    fn an_account_whose_old_build_closed_goes_back_to_the_queue() {
        let mut queue = appendable_with(&[1, 2]);
        queue.set_state(1, LaunchQueueState::Launching, None, 1_100);
        queue.set_state(1, LaunchQueueState::Done, None, 1_200);
        assert!(!queue.requeue_for_roblox_update(FIRST + 1, 1, 1_300), "another sequence");
        assert!(!queue.requeue_for_roblox_update(FIRST, 2, 1_300), "still waiting its turn");
        assert!(queue.requeue_for_roblox_update(FIRST, 1, 1_300));
        let entry = queue.entries.iter().find(|e| e.user_id == 1).unwrap();
        assert_eq!(entry.state, LaunchQueueState::Queued);
        assert_eq!(entry.error.as_deref(), Some(ROBLOX_UPDATE_QUEUE_NOTE));
        let next = queue.next_or_finish(FIRST).expect("the account is picked again");
        assert_eq!(next.user_id, 1);
        let keep = LaunchRequest { build: LaunchBuildChoice { keep_installed: true, may_ask: true }, ..request(5, "") };
        assert_eq!(keep.clone().build, keep.build, "the choice travels with the request");
    }

    /// O servidor novo de um lote é escolhido para as contas **dele** que
    /// faltam, não para as de outro lote que entrou no fim da fila.
    #[test]
    fn the_queued_count_of_a_batch_ignores_other_batches() {
        let mut queue = LaunchQueue::default();
        let first = LaunchRequest { batch: 1, ..request(123, "job-abc") };
        assert_eq!(queue.admit(&[1, 2, 3], &first, 1_000), Admission::Started(FIRST));
        let second = LaunchRequest { batch: 2, ..request(777, "outro") };
        assert_eq!(queue.admit(&[9], &second, 1_100), Admission::Appended { added: 1 });
        queue.set_state(1, LaunchQueueState::Launching, None, 1_200);

        assert_eq!(queue.queued_in_batch_for(FIRST, 1), 2);
        assert_eq!(queue.queued_in_batch_for(FIRST, 2), 1);
        // Outra sequência não vê nada desta.
        assert_eq!(queue.queued_in_batch_for(FIRST + 1, 1), 0);
    }

    #[test]
    fn a_second_batch_is_appended_to_the_running_sequence() {
        // O dono lançou 3 contas no jogo A e, com a fila ainda andando, mais uma
        // no jogo B. Antes o segundo lote era recusado (com um toast fácil de
        // perder); agora entra no fim da mesma fila — continua uma sequência só,
        // então o mutex do Multi Roblox, o registro e o client settings seguem
        // sem disputa.
        let mut queue = appendable_with(&[1, 2, 3]);
        queue.set_state(1, LaunchQueueState::Launching, None, 1_100);

        assert_eq!(
            queue.admit(&[9], &request(777, "outro-job"), 2_000),
            Admission::Appended { added: 1 }
        );

        assert_eq!(ids(&queue), vec![1, 2, 3, 9]);
        assert_eq!(queue.state_of(1), Some(LaunchQueueState::Launching));
        assert_eq!(queue.state_of(9), Some(LaunchQueueState::Queued));
        // Mesma sequência: a geração não muda e a fila segue ativa.
        assert!(queue.is_owner(FIRST));
        let snapshot = queue.snapshot();
        assert!(snapshot.active);
        // O alvo do topo é o do lote que abriu a fila.
        assert_eq!(snapshot.place_id, 123);
        assert_eq!(snapshot.job_id, "job-abc");
    }

    #[test]
    fn two_batches_back_to_back_make_a_single_sequence() {
        // A corrida: nada acontece entre as duas chamadas. A primeira reserva a
        // sequência; a segunda entra no fim dela em vez de abrir outra.
        let mut queue = LaunchQueue::default();
        assert_eq!(
            queue.admit(&[1, 2], &request(123, "job-abc"), 1_000),
            Admission::Started(FIRST)
        );
        assert_eq!(
            queue.admit(&[3, 4], &request(123, "job-abc"), 1_001),
            Admission::Appended { added: 2 }
        );
        assert_eq!(ids(&queue), vec![1, 2, 3, 4]);
        assert!(queue.is_owner(FIRST));
    }

    #[test]
    fn a_single_account_launch_during_a_batch_is_appended_too() {
        let mut queue = LaunchQueue::default();
        assert_eq!(queue.admit(&[1], &request(123, "job-abc"), 1_000), Admission::Started(FIRST));
        assert_eq!(
            queue.admit(&[2], &request(123, "job-abc"), 1_100),
            Admission::Appended { added: 1 }
        );
        assert_eq!(ids(&queue), vec![1, 2]);
    }

    #[test]
    fn appended_entries_keep_their_own_target() {
        // Jogo A e depois jogo B: cada conta entra no jogo do lote dela, com as
        // opções dele (launch data, VIP, sorteio), como se tivesse sido lançada
        // sozinha.
        let mut queue = appendable_with(&[1, 2]);
        let game_b = LaunchRequest {
            place_id: 222,
            job_id: String::new(),
            launch_data: "dados-b".to_string(),
            follow_user: false,
            join_vip: true,
            link_code: "codigo-b".to_string(),
            shuffle_job: true,
            follow_user_id: None,
            unattended: false,
            batch: 0,
            remote: false,
            auto_server: None,
            build: LaunchBuildChoice::default(),
        };
        assert_eq!(queue.admit(&[3], &game_b, 2_000), Admission::Appended { added: 1 });

        let snapshot = queue.snapshot();
        assert_eq!(snapshot.entries[0].place_id, 123);
        assert_eq!(snapshot.entries[0].job_id, "job-abc");
        assert_eq!(snapshot.entries[2].place_id, 222);

        for uid in [1, 2] {
            let next = queue.next_or_finish(FIRST).expect("ainda há conta na fila");
            assert_eq!(next.user_id, uid);
            assert_eq!(next.request, request(123, "job-abc"));
            queue.set_state(uid, LaunchQueueState::Launching, None, 2_100);
            queue.set_state(uid, LaunchQueueState::Done, None, 2_200);
        }
        let next = queue.next_or_finish(FIRST).expect("a conta do jogo B");
        assert_eq!(next.user_id, 3);
        assert_eq!(next.request, game_b);
    }

    #[test]
    fn an_account_already_waiting_is_not_added_twice() {
        let mut queue = appendable_with(&[1, 2]);
        queue.set_state(1, LaunchQueueState::Launching, None, 1_100);

        // 1 está entrando e 2 esperando: só a 3 e a 4 são novas. E a 4 repetida
        // no mesmo lote entra uma vez só.
        assert_eq!(
            queue.admit(&[1, 2, 3, 4, 4], &request(777, "outro-job"), 2_000),
            Admission::Appended { added: 2 }
        );
        assert_eq!(ids(&queue), vec![1, 2, 3, 4]);
        // A que já esperava continua com o alvo do lote dela.
        assert_eq!(queue.entries[1].place_id, 123);

        // Tudo repetido: nada entra, e a fila não muda.
        assert_eq!(
            queue.admit(&[2, 3], &request(777, "outro-job"), 2_100),
            Admission::Appended { added: 0 }
        );
        assert_eq!(ids(&queue), vec![1, 2, 3, 4]);
    }

    /// Duplo clique (relato do dono, 15/10/2026): o segundo clique chegou um
    /// instante depois de o Roblox da primeira abrir — a conta já constava como
    /// `done` e era enfileirada de novo. Abriam duas janelas da MESMA conta e o
    /// Roblox derrubava uma ("Same account launched experience from different
    /// device", erro 276).
    #[test]
    fn an_account_opened_seconds_ago_and_still_running_is_not_opened_again() {
        let mut queue = appendable_with(&[1]);
        queue.set_state(1, LaunchQueueState::Launching, None, 1_100);
        queue.set_state(1, LaunchQueueState::Done, None, 1_200);

        assert_eq!(
            queue.admit_guarded(&[1], &request(123, "job-abc"), 2_200, &|_| true),
            Admission::Appended { added: 0 }
        );
        assert_eq!(queue.state_of(1), Some(LaunchQueueState::Done));
        assert_eq!(ids(&queue), vec![1]);
    }

    /// "Reiniciar" fecha o cliente e reabre na hora: sem cliente rodando a
    /// trava não vale, mesmo dentro da janela.
    #[test]
    fn a_closed_client_can_be_opened_again_right_away() {
        let mut queue = appendable_with(&[1]);
        queue.set_state(1, LaunchQueueState::Launching, None, 1_100);
        queue.set_state(1, LaunchQueueState::Done, None, 1_200);

        assert_eq!(
            queue.admit_guarded(&[1], &request(123, "job-abc"), 2_200, &|_| false),
            Admission::Appended { added: 1 }
        );
    }

    /// Passada a janela, abrir de novo é pedido de verdade (voltar a um jogo,
    /// trocar de servidor) e segue normal.
    #[test]
    fn after_the_guard_window_an_account_can_be_opened_again() {
        let mut queue = appendable_with(&[1]);
        queue.set_state(1, LaunchQueueState::Launching, None, 1_100);
        queue.set_state(1, LaunchQueueState::Done, None, 1_200);

        assert_eq!(
            queue.admit_guarded(&[1], &request(123, "job-abc"), 1_200 + RELAUNCH_GUARD_MS, &|_| true),
            Admission::Appended { added: 1 }
        );
    }

    /// No lote, só a conta recém-aberta é filtrada; as outras entram.
    #[test]
    fn the_guard_only_drops_the_accounts_that_were_just_opened() {
        let mut queue = appendable_with(&[1]);
        queue.set_state(1, LaunchQueueState::Launching, None, 1_100);
        queue.set_state(1, LaunchQueueState::Done, None, 1_200);

        assert_eq!(
            queue.admit_guarded(&[1, 2], &request(123, "job-abc"), 2_000, &|_| true),
            Admission::Appended { added: 1 }
        );
        assert_eq!(ids(&queue), vec![1, 2]);
    }

    #[test]
    fn an_account_that_already_finished_can_be_queued_again() {
        // A conta já entrou (ou falhou) neste lote e o usuário a manda para
        // outro jogo: ela volta para o fim da fila, sem linha duplicada.
        let mut queue = appendable_with(&[1, 2]);
        queue.set_state(1, LaunchQueueState::Launching, None, 1_100);
        queue.set_state(1, LaunchQueueState::Failed, Some("boom".into()), 1_200);

        assert_eq!(
            queue.admit(&[1], &request(777, "outro-job"), 2_000),
            Admission::Appended { added: 1 }
        );
        assert_eq!(ids(&queue), vec![2, 1]);
        assert_eq!(queue.state_of(1), Some(LaunchQueueState::Queued));
        assert!(queue.entries[1].error.is_none());
        assert_eq!(queue.entries[1].place_id, 777);
    }

    #[test]
    fn the_owner_takes_the_next_entry_from_the_shared_queue() {
        // O laço do dono não itera a lista que recebeu: a cada conta ele pede a
        // próxima à fila, então quem entrou no meio também é lançado.
        let mut queue = appendable_with(&[1]);
        let first = queue.next_or_finish(FIRST).expect("a 1");
        assert_eq!((first.user_id, first.index, first.total), (1, 0, 1));
        queue.set_state(1, LaunchQueueState::Launching, None, 1_100);

        queue.admit(&[2], &request(777, "outro-job"), 1_200);
        queue.set_state(1, LaunchQueueState::Done, None, 1_300);

        let second = queue.next_or_finish(FIRST).expect("a 2, que entrou no meio");
        assert_eq!((second.user_id, second.index, second.total), (2, 1, 2));
        assert_eq!(second.request.place_id, 777);
    }

    #[test]
    fn the_owner_skips_an_appended_entry_that_was_cancelled() {
        let mut queue = appendable_with(&[1]);
        queue.admit(&[2, 3], &request(777, "outro-job"), 1_100);
        assert!(queue.request_cancel(2, 1_200));
        queue.set_state(1, LaunchQueueState::Launching, None, 1_300);
        queue.set_state(1, LaunchQueueState::Done, None, 1_400);

        assert_eq!(queue.next_or_finish(FIRST).map(|next| next.user_id), Some(3));
    }

    #[test]
    fn stopping_the_queue_also_cancels_the_appended_entries() {
        let mut queue = appendable_with(&[1, 2]);
        queue.set_state(1, LaunchQueueState::Launching, None, 1_100);
        queue.admit(&[3, 4], &request(777, "outro-job"), 1_200);

        assert_eq!(queue.cancel_queued(1_300), 3);
        assert_eq!(queue.state_of(1), Some(LaunchQueueState::Launching));
        for uid in [2, 3, 4] {
            assert_eq!(queue.state_of(uid), Some(LaunchQueueState::Cancelled));
        }
    }

    #[test]
    fn the_sequence_finishes_only_when_nothing_is_left_queued() {
        let mut queue = appendable_with(&[1]);
        assert_eq!(queue.next_or_finish(FIRST).map(|next| next.user_id), Some(1));
        queue.set_state(1, LaunchQueueState::Launching, None, 1_100);
        queue.admit(&[2], &request(777, "outro-job"), 1_150);
        queue.set_state(1, LaunchQueueState::Done, None, 1_200);

        // A 2 entrou no meio: a fila não pode fechar.
        assert_eq!(queue.next_or_finish(FIRST).map(|next| next.user_id), Some(2));
        assert!(queue.snapshot().active);
        queue.set_state(2, LaunchQueueState::Launching, None, 1_300);
        queue.set_state(2, LaunchQueueState::Done, None, 1_400);

        // Nada mais na fila: fecha na mesma passada (sob o mesmo lock), para
        // nenhum lote entrar no fim de um laço que já decidiu sair.
        assert!(queue.next_or_finish(FIRST).is_none());
        assert!(!queue.snapshot().active);
        assert_eq!(
            queue.admit(&[3], &request(777, "outro-job"), 1_500),
            Admission::Closing,
            "o dono ainda não soltou a reserva: quem chega espera, não entra num laço que acabou"
        );
        assert_eq!(states(&queue), vec![LaunchQueueState::Done; 2]);

        assert!(queue.release(FIRST, 1_600));
        assert_eq!(queue.admit(&[3], &request(777, "outro-job"), 1_700), Admission::Started(2));
    }

    #[test]
    fn a_stale_owner_takes_nothing_and_closes_nothing() {
        let mut queue = appendable_with(&[1]);
        queue.set_state(1, LaunchQueueState::Launching, None, 1_100);
        queue.set_state(1, LaunchQueueState::Done, None, 1_200);
        assert!(queue.release(FIRST, 1_300));
        let second = match queue.admit(&[2], &request(777, "outro-job"), 1_400) {
            Admission::Started(generation) => generation,
            other => panic!("a fila estava livre: {other:?}"),
        };

        assert!(queue.next_or_finish(FIRST).is_none());
        assert!(queue.snapshot().active, "o lote novo continua ativo");
        assert_eq!(queue.next_or_finish(second).map(|next| next.user_id), Some(2));
    }

    #[test]
    fn close_all_stops_new_batches_from_joining_the_running_loop() {
        // "Close All Roblox": o laço vai cancelar o que sobrou quando acordar.
        // Um lote que chegasse nesse meio seria cancelado sem nunca ser tentado.
        let mut queue = appendable_with(&[1, 2]);
        queue.set_state(1, LaunchQueueState::Launching, None, 1_100);
        queue.close_to_appends();

        assert_eq!(queue.admit(&[9], &request(777, "outro-job"), 1_200), Admission::Closing);
        assert_eq!(ids(&queue), vec![1, 2]);
    }

    #[test]
    fn a_reconnect_sequence_does_not_take_appended_batches() {
        // A reconexão automática reserva com `try_start` e não tem laço para
        // lançar mais ninguém: um lote durante ela continua recusado (e a
        // reconexão, do lado dela, continua tentando de novo quando a fila está
        // ocupada).
        let mut queue = queue_with(&[1]);
        assert_eq!(queue.admit(&[2], &request(777, "outro-job"), 1_100), Admission::Busy);
        assert_eq!(ids(&queue), vec![1]);

        let mut queue = appendable_with(&[1]);
        assert_eq!(queue.try_start(&[2], 777, "outro-job", 1_100), None);
        assert_eq!(ids(&queue), vec![1]);
    }

    #[test]
    fn an_empty_batch_is_never_admitted() {
        let mut queue = LaunchQueue::default();
        assert_eq!(
            queue.admit(&[], &request(123, "job-abc"), 1_000),
            Admission::Appended { added: 0 }
        );
        assert!(!queue.is_owner(FIRST));
    }


    #[test]
    fn a_finished_account_does_not_free_the_queue_while_the_batch_still_runs() {
        // O cliente já abriu (`done`), mas o comando continua rodando — no
        // Windows ele ainda passa pelo perfil pós-launch, que dorme
        // `process.delay_ms` (1,5 s por padrão). Enquanto o dono não sair, a fila
        // continua reservada: inferir "livre" do estado das entradas era por onde
        // duas sequências acabavam rodando juntas.
        let mut queue = queue_with(&[1]);
        queue.set_state(1, LaunchQueueState::Launching, None, 1_100);
        queue.set_state(1, LaunchQueueState::Done, None, 1_200);

        assert_eq!(queue.try_start(&[2, 3], 777, "outro-job", 1_300), None);
    }

    #[test]
    fn a_new_sequence_is_accepted_only_after_the_owner_released() {
        let mut queue = queue_with(&[1, 2]);
        queue.set_state(1, LaunchQueueState::Launching, None, 1_100);
        queue.set_state(1, LaunchQueueState::Done, None, 1_200);
        queue.set_state(2, LaunchQueueState::Launching, None, 1_300);
        queue.set_state(2, LaunchQueueState::Failed, Some("boom".into()), 1_400);
        // Todas terminais, mas o laço ainda não voltou.
        assert_eq!(queue.try_start(&[9], 777, "outro-job", 1_500), None);

        assert!(queue.release(FIRST, 1_600));
        assert_eq!(queue.try_start(&[9], 777, "outro-job", 2_000), Some(2));
    }

    #[test]
    fn stopping_the_queue_does_not_release_the_reservation_by_itself() {
        // O usuário para a fila no Painel de Sessão: as contas restantes viram
        // `cancelled`, mas o laço pode estar dormindo o intervalo de espaçamento e
        // ainda vai acordar. Liberar aqui deixaria um lote novo entrar, os dois
        // lançariam em paralelo e, ao sair, o laço velho apagaria o lote novo.
        let mut queue = queue_with(&[1, 2, 3]);
        assert_eq!(queue.cancel_queued(1_400), 3);

        assert_eq!(queue.try_start(&[9], 777, "outro-job", 1_500), None);

        // Quem libera é a saída do dono.
        assert!(queue.release(FIRST, 1_600));
        assert_eq!(queue.try_start(&[9], 777, "outro-job", 1_700), Some(2));
    }

    #[test]
    fn a_stale_owner_leaving_never_touches_the_batch_that_came_after() {
        // O laço antigo saindo fazia `finish` + `release` na fila global: o lote
        // novo perdia o `active`, a primeira conta dele virava
        // `failed "Launch interrompido"` e o resto `cancelled` — sem nunca ter
        // sido tentado.
        let mut queue = queue_with(&[1]);
        queue.set_state(1, LaunchQueueState::Launching, None, 1_100);
        queue.set_state(1, LaunchQueueState::Done, None, 1_200);
        assert!(queue.release(FIRST, 1_300));

        let second = queue
            .try_start(&[2, 3], 777, "outro-job", 1_400)
            .expect("a fila está livre");
        assert_ne!(second, FIRST);

        // Tudo que o dono antigo tentar fazer agora é ignorado.
        assert!(!queue.release(FIRST, 1_500));
        assert!(!queue.finish(FIRST));
        assert!(!queue.set_state_owned(
            FIRST,
            2,
            LaunchQueueState::Failed,
            Some("boom".into()),
            1_500
        ));
        assert_eq!(queue.cancel_queued_owned(FIRST, 1_500), 0);

        let snapshot = queue.snapshot();
        assert!(snapshot.active, "o lote novo continua ativo");
        assert_eq!(states(&queue), vec![LaunchQueueState::Queued; 2]);
        assert!(snapshot.entries.iter().all(|entry| entry.error.is_none()));
        assert!(queue.is_owner(second));
    }

    #[test]
    fn a_stale_owner_stops_instead_of_launching_into_the_new_batch() {
        // A pergunta do laço ("fui cancelado?") era respondida pelo estado da
        // conta: num lote novo a entrada não existe, então a resposta era "não
        // fui" e ele lançava a conta em paralelo com o lote novo. Agora a
        // pergunta é pela geração.
        let mut queue = queue_with(&[1, 2, 3]);
        queue.set_state(1, LaunchQueueState::Launching, None, 1_100);
        queue.set_state(1, LaunchQueueState::Done, None, 1_200);
        queue.cancel_queued(1_300);
        assert!(queue.is_cancelled_for(FIRST, 2), "cancelada de verdade");
        assert!(queue.release(FIRST, 1_400));

        let second = queue
            .try_start(&[7, 8], 777, "outro-job", 1_500)
            .expect("a fila está livre");

        // O laço antigo acorda: toda conta é "cancelada" para ele, inclusive as
        // do lote novo — ele não abre mais cliente nenhum.
        assert!(queue.is_cancelled_for(FIRST, 2));
        assert!(queue.is_cancelled_for(FIRST, 7));
        // Para o dono atual, as contas dele seguem normais.
        assert!(!queue.is_cancelled_for(second, 7));
    }

    #[test]
    fn the_owner_is_the_only_one_who_can_write_to_the_queue() {
        let mut queue = queue_with(&[1]);
        assert!(queue.is_owner(FIRST));
        assert!(!queue.is_owner(FIRST + 1));
        assert!(!queue.set_state_owned(FIRST + 1, 1, LaunchQueueState::Launching, None, 1_100));
        assert_eq!(queue.state_of(1), Some(LaunchQueueState::Queued));
        assert!(queue.set_state_owned(FIRST, 1, LaunchQueueState::Launching, None, 1_200));
    }

    #[test]
    fn releasing_closes_every_account_that_never_reached_a_final_state() {
        // É o `Drop` da reserva: qualquer saída do launch (erro por conta, abort
        // do lote, cancelamento, `?` no meio) passa por aqui. Uma conta deixada
        // em `queued` ou `launching` ficaria para sempre assim no painel.
        let mut queue = queue_with(&[1, 2, 3]);
        queue.set_state(1, LaunchQueueState::Launching, None, 1_100);
        queue.set_state(1, LaunchQueueState::Done, None, 1_200);
        queue.set_state(2, LaunchQueueState::Launching, None, 1_300);

        assert!(queue.release(FIRST, 1_900));

        assert_eq!(
            states(&queue),
            vec![
                LaunchQueueState::Done,
                LaunchQueueState::Failed,
                LaunchQueueState::Cancelled
            ]
        );
        assert!(!queue.snapshot().active);
        assert!(!queue.is_owner(FIRST));
        assert_eq!(queue.try_start(&[9], 777, "outro-job", 2_000), Some(2));
    }

    #[test]
    fn releasing_twice_is_a_no_op() {
        // O `Drop` roda depois do `finish` explícito do fim do lote, e um lote
        // pode sair pelo `abort`: a segunda passagem não pode emitir evento nem
        // reescrever nada.
        let mut queue = queue_with(&[1]);
        queue.set_state(1, LaunchQueueState::Launching, None, 1_100);
        queue.set_state(1, LaunchQueueState::Done, None, 1_200);
        assert!(queue.finish(FIRST));
        assert!(queue.release(FIRST, 1_900));

        assert!(!queue.release(FIRST, 2_000));
        assert_eq!(queue.state_of(1), Some(LaunchQueueState::Done));
        assert_eq!(queue.entries[0].updated_at_ms, 1_200);
    }

    #[test]
    fn an_empty_batch_is_not_a_sequence_and_reserves_nothing() {
        // Lote sem conta nenhuma não tem o que disputar; travar a fila por causa
        // dele seria travar o app por nada. (Os comandos saem antes de chegar
        // aqui, e a fila também não aceita.)
        let mut queue = LaunchQueue::default();
        assert_eq!(queue.try_start(&[], 123, "job-abc", 1_000), None);
        assert!(!queue.is_owner(FIRST));
        assert_eq!(queue.try_start(&[1], 123, "job-abc", 1_100), Some(FIRST));
    }

    // ---- espera entre contas --------------------------------------------------

    #[test]
    fn the_queued_count_says_whether_the_batch_still_has_work() {
        let mut queue = queue_with(&[1, 2, 3]);
        assert_eq!(queue.queued_count_for(FIRST), 3);

        // A conta em voo não está mais `queued`, mas as duas seguintes estão.
        queue.set_state(1, LaunchQueueState::Launching, None, 1_100);
        assert_eq!(queue.queued_count_for(FIRST), 2);
        queue.set_state(1, LaunchQueueState::Done, None, 1_200);
        assert_eq!(queue.queued_count_for(FIRST), 2);
    }

    #[test]
    fn stopping_the_queue_leaves_nothing_queued_to_wait_for() {
        // É o que o laço olha para não dormir o intervalo de espaçamento depois de
        // o usuário parar a fila: sem isto ele dorme `AccountJoinDelay` inteiro
        // (configurável, até 3600 s) com o painel mostrando "0 na fila" e o app
        // recusando qualquer launch novo.
        let mut queue = queue_with(&[1, 2, 3]);
        queue.set_state(1, LaunchQueueState::Launching, None, 1_100);
        queue.set_state(1, LaunchQueueState::Done, None, 1_200);

        assert_eq!(queue.cancel_queued(1_300), 2);
        assert_eq!(queue.queued_count_for(FIRST), 0);
    }

    #[test]
    fn a_stale_batch_has_nothing_queued_to_wait_for() {
        // Um lote que já foi substituído não espera por nada: quem espera pelas
        // contas da fila atual é o dono dela.
        let mut queue = queue_with(&[1, 2]);
        queue.set_state(1, LaunchQueueState::Launching, None, 1_100);
        queue.set_state(1, LaunchQueueState::Done, None, 1_200);
        assert!(queue.release(FIRST, 1_300));
        let second = queue
            .try_start(&[7, 8, 9], 777, "outro-job", 1_400)
            .expect("a fila está livre");

        assert_eq!(queue.queued_count_for(FIRST), 0);
        assert_eq!(queue.queued_count_for(second), 3);
    }

    #[test]
    fn the_wait_between_accounts_ends_when_there_is_nothing_left_to_launch() {
        use std::time::Duration;
        let minute = Duration::from_secs(60);
        // Caso normal: sobra tempo, ninguém cancelou, há conta na fila.
        assert!(keep_waiting_for_next_account(minute, false, 2));
        // Fila parada pelo usuário: nada a esperar, mesmo com tempo sobrando —
        // era aqui que o app ficava preso com o painel dizendo "0 na fila".
        assert!(!keep_waiting_for_next_account(minute, false, 0));
        // "Close All Roblox" encurta a espera.
        assert!(!keep_waiting_for_next_account(minute, true, 2));
        // Tempo esgotado: segue para a próxima conta.
        assert!(!keep_waiting_for_next_account(Duration::ZERO, false, 2));
    }

    #[test]
    fn a_wait_slice_is_short_and_never_passes_what_is_left() {
        use std::time::Duration;
        // O intervalo de espaçamento inteiro num `sleep` só não dá chance de olhar
        // a fila. Cada fatia é curta o suficiente para o usuário não sentir, e a
        // última fatia nunca passa do que falta (senão o gap cresceria).
        //
        // Sem cobertura: que `wait_before_next_account` realmente durma em
        // fatias — ela recebe `&LaunchSequenceGuard`, que só existe com um
        // `AppHandle`, e trocar o corpo dela por um `sleep` único deixaria a
        // suíte verde.
        assert_eq!(next_wait_slice(Duration::from_secs(60)), WAIT_SLICE);
        assert_eq!(
            next_wait_slice(Duration::from_millis(80)),
            Duration::from_millis(80)
        );
        assert_eq!(next_wait_slice(Duration::ZERO), Duration::ZERO);
        assert!(
            WAIT_SLICE <= Duration::from_millis(500),
            "fatia grande demais: o painel e o botão de launch ficam mentindo por ela"
        );
    }

    // ---- cancelar UMA conta --------------------------------------------------

    #[test]
    fn cancelling_a_queued_account_marks_it_cancelled() {
        let mut queue = queue_with(&[1, 2, 3]);
        assert!(queue.request_cancel(2, 1_500));
        assert_eq!(queue.state_of(2), Some(LaunchQueueState::Cancelled));
        // As vizinhas não são tocadas.
        assert_eq!(queue.state_of(1), Some(LaunchQueueState::Queued));
        assert_eq!(queue.state_of(3), Some(LaunchQueueState::Queued));
    }

    #[test]
    fn the_loop_skips_an_account_cancelled_while_it_was_queued() {
        // É assim que o loop decide pular: a transição para `launching` de uma
        // conta cancelada é recusada.
        let mut queue = queue_with(&[1, 2]);
        queue.request_cancel(2, 1_500);
        assert!(!queue.set_state(2, LaunchQueueState::Launching, None, 1_600));
        assert_eq!(queue.state_of(2), Some(LaunchQueueState::Cancelled));
    }

    #[test]
    fn cancelling_a_launching_account_changes_nothing() {
        // Não dá para abortar no meio do auth ticket.
        let mut queue = queue_with(&[1]);
        queue.set_state(1, LaunchQueueState::Launching, None, 1_100);
        assert!(!queue.request_cancel(1, 1_200));
        assert_eq!(queue.state_of(1), Some(LaunchQueueState::Launching));
        assert_eq!(queue.entries[0].updated_at_ms, 1_100);
    }

    #[test]
    fn cancelling_an_account_that_already_launched_never_touches_its_client() {
        let mut queue = queue_with(&[1]);
        queue.set_state(1, LaunchQueueState::Launching, None, 1_100);
        queue.set_state(1, LaunchQueueState::Done, None, 1_200);
        assert!(!queue.request_cancel(1, 1_300));
        assert_eq!(queue.state_of(1), Some(LaunchQueueState::Done));
        assert_eq!(queue.entries[0].updated_at_ms, 1_200);
    }

    #[test]
    fn cancelling_an_account_outside_the_queue_returns_false() {
        let mut queue = queue_with(&[1, 2]);
        assert!(!queue.request_cancel(404, 1_500));
        assert_eq!(states(&queue).len(), 2);
    }

    #[test]
    fn cancelling_twice_only_counts_once() {
        let mut queue = queue_with(&[1]);
        assert!(queue.request_cancel(1, 1_500));
        assert!(!queue.request_cancel(1, 1_600));
        assert_eq!(queue.entries[0].updated_at_ms, 1_500);
    }

    // ---- parar a fila --------------------------------------------------------

    #[test]
    fn stopping_the_queue_only_cancels_the_accounts_still_queued() {
        let mut queue = queue_with(&[1, 2, 3, 4, 5]);
        queue.set_state(1, LaunchQueueState::Launching, None, 1_100);
        queue.set_state(1, LaunchQueueState::Done, None, 1_200);
        queue.set_state(2, LaunchQueueState::Launching, None, 1_300);
        queue.set_state(3, LaunchQueueState::Launching, None, 1_310);
        queue.set_state(3, LaunchQueueState::Failed, Some("boom".into()), 1_320);

        assert_eq!(queue.cancel_queued(1_400), 2);

        assert_eq!(queue.state_of(1), Some(LaunchQueueState::Done));
        assert_eq!(queue.state_of(2), Some(LaunchQueueState::Launching));
        assert_eq!(queue.state_of(3), Some(LaunchQueueState::Failed));
        assert_eq!(queue.state_of(4), Some(LaunchQueueState::Cancelled));
        assert_eq!(queue.state_of(5), Some(LaunchQueueState::Cancelled));
    }

    #[test]
    fn stopping_an_already_stopped_queue_cancels_nothing() {
        let mut queue = queue_with(&[1, 2]);
        assert_eq!(queue.cancel_queued(1_400), 2);
        assert_eq!(queue.cancel_queued(1_500), 0);
        assert_eq!(queue.entries[0].updated_at_ms, 1_400);
    }

    #[test]
    fn stopping_an_empty_queue_cancels_nothing() {
        let mut queue = LaunchQueue::default();
        assert_eq!(queue.cancel_queued(1_400), 0);
    }

    #[test]
    fn stopping_the_queue_keeps_the_error_of_an_account_that_already_failed() {
        let mut queue = queue_with(&[1, 2]);
        queue.set_state(1, LaunchQueueState::Launching, None, 1_100);
        queue.set_state(1, LaunchQueueState::Failed, Some("sem ticket".into()), 1_200);
        queue.cancel_queued(1_300);
        assert_eq!(queue.entries[0].error.as_deref(), Some("sem ticket"));
    }

    // ---- transições inválidas ------------------------------------------------

    #[test]
    fn a_terminal_state_is_never_overwritten() {
        for terminal in [
            LaunchQueueState::Done,
            LaunchQueueState::Failed,
            LaunchQueueState::Cancelled,
        ] {
            let mut queue = queue_with(&[1]);
            assert!(queue.set_state(1, terminal, Some("final".into()), 1_100));
            for attempt in [
                LaunchQueueState::Launching,
                LaunchQueueState::Done,
                LaunchQueueState::Failed,
                LaunchQueueState::Cancelled,
            ] {
                assert!(
                    !queue.set_state(1, attempt, Some("depois".into()), 1_200),
                    "{terminal:?} nao pode virar {attempt:?}"
                );
            }
            assert_eq!(queue.state_of(1), Some(terminal));
            assert_eq!(queue.entries[0].error.as_deref(), Some("final"));
            assert_eq!(queue.entries[0].updated_at_ms, 1_100);
        }
    }

    #[test]
    fn an_account_never_goes_back_to_queued() {
        let mut queue = queue_with(&[1]);
        queue.set_state(1, LaunchQueueState::Launching, None, 1_100);
        assert!(!queue.set_state(1, LaunchQueueState::Queued, None, 1_200));
        assert_eq!(queue.state_of(1), Some(LaunchQueueState::Launching));
        // Nem mesmo quem ainda está `queued` conta como transição.
        let mut fresh = queue_with(&[2]);
        assert!(!fresh.set_state(2, LaunchQueueState::Queued, None, 1_200));
    }

    #[test]
    fn a_repeated_state_is_not_a_transition() {
        let mut queue = queue_with(&[1]);
        queue.set_state(1, LaunchQueueState::Launching, None, 1_100);
        assert!(!queue.set_state(1, LaunchQueueState::Launching, None, 1_200));
        assert_eq!(queue.entries[0].updated_at_ms, 1_100);
    }

    #[test]
    fn marking_an_account_outside_the_queue_does_not_create_an_entry() {
        let mut queue = queue_with(&[1]);
        assert!(!queue.set_state(404, LaunchQueueState::Launching, None, 1_100));
        assert_eq!(queue.entries.len(), 1);
    }

    // ---- erro / fim ----------------------------------------------------------

    #[test]
    fn a_failed_account_keeps_its_error_message() {
        let mut queue = queue_with(&[1, 2]);
        queue.set_state(1, LaunchQueueState::Launching, None, 1_100);
        assert!(queue.set_state(
            1,
            LaunchQueueState::Failed,
            Some("Falha no auth ticket: 401".into()),
            1_200
        ));
        assert_eq!(
            queue.entries[0].error.as_deref(),
            Some("Falha no auth ticket: 401")
        );
        assert_eq!(queue.entries[0].updated_at_ms, 1_200);
        // A conta seguinte continua limpa.
        assert!(queue.entries[1].error.is_none());
    }

    #[test]
    fn a_successful_launch_has_no_error() {
        let mut queue = queue_with(&[1]);
        queue.set_state(1, LaunchQueueState::Launching, None, 1_100);
        queue.set_state(1, LaunchQueueState::Done, None, 1_200);
        assert!(queue.entries[0].error.is_none());
    }

    #[test]
    fn finishing_the_batch_deactivates_the_queue_but_keeps_the_entries() {
        let mut queue = queue_with(&[1, 2]);
        queue.set_state(1, LaunchQueueState::Launching, None, 1_100);
        queue.set_state(1, LaunchQueueState::Done, None, 1_200);
        assert!(queue.finish(FIRST));
        // Fechar o lote não solta a reserva: quem solta é o `Drop` do guard.
        assert!(queue.is_owner(FIRST));
        assert!(!queue.finish(FIRST), "fechar duas vezes não é transição");

        let snapshot = queue.snapshot();
        assert!(!snapshot.active);
        assert_eq!(snapshot.entries.len(), 2);
        assert_eq!(snapshot.entries[0].state, LaunchQueueState::Done);
    }

    // ---- contrato com o frontend ---------------------------------------------

    #[test]
    fn the_payload_serializes_with_the_names_the_ui_reads() {
        let mut queue = queue_with(&[42, 43]);
        queue.set_state(42, LaunchQueueState::Launching, None, 1_100);
        queue.set_state(42, LaunchQueueState::Failed, Some("boom".into()), 1_200);
        queue.request_cancel(43, 1_300);

        let json = serde_json::to_value(queue.snapshot()).unwrap();
        assert_eq!(json["active"], true);
        assert_eq!(json["placeId"], 123);
        assert_eq!(json["jobId"], "job-abc");
        assert_eq!(json["entries"][0]["userId"], 42);
        assert_eq!(json["entries"][0]["state"], "failed");
        assert_eq!(json["entries"][0]["error"], "boom");
        assert_eq!(json["entries"][0]["updatedAtMs"], 1_200);
        assert_eq!(json["entries"][1]["state"], "cancelled");
        assert!(json["entries"][1]["error"].is_null());
        // O alvo é por conta: a fila pode misturar jogos.
        assert_eq!(json["entries"][0]["placeId"], 123);
        assert_eq!(json["entries"][0]["jobId"], "job-abc");
        // O resto do pedido (launch data, código VIP) não vai para a tela.
        assert!(json["entries"][0].get("request").is_none());
        assert!(json["entries"][0].get("launchData").is_none());
    }

    #[test]
    fn every_state_serializes_lowercase() {
        for (state, expected) in [
            (LaunchQueueState::Queued, "queued"),
            (LaunchQueueState::Launching, "launching"),
            (LaunchQueueState::Done, "done"),
            (LaunchQueueState::Failed, "failed"),
            (LaunchQueueState::Cancelled, "cancelled"),
        ] {
            assert_eq!(serde_json::to_value(state).unwrap(), expected);
        }
    }

    // ---- lote completo de ponta a ponta --------------------------------------

    #[test]
    fn a_stopped_batch_ends_with_done_launching_and_cancelled_side_by_side() {
        // Lote de 4: a 1 entrou, a 2 está no auth quando o usuário aperta
        // "parar a fila". A 2 termina normalmente; 3 e 4 são puladas.
        let mut queue = queue_with(&[1, 2, 3, 4]);
        queue.set_state(1, LaunchQueueState::Launching, None, 1_100);
        queue.set_state(1, LaunchQueueState::Done, None, 1_200);
        queue.set_state(2, LaunchQueueState::Launching, None, 1_300);

        assert_eq!(queue.cancel_queued(1_400), 2);
        // A 2 segue e termina.
        assert!(queue.set_state(2, LaunchQueueState::Done, None, 1_500));
        assert!(queue.finish(FIRST));

        assert_eq!(
            states(&queue),
            vec![
                LaunchQueueState::Done,
                LaunchQueueState::Done,
                LaunchQueueState::Cancelled,
                LaunchQueueState::Cancelled
            ]
        );
        assert!(!queue.snapshot().active);
    }
}

#[cfg(test)]
mod launch_queue_pause_tests {
    use super::*;

    fn started(user_ids: &[i64]) -> (LaunchQueue, u64) {
        let mut queue = LaunchQueue::default();
        let Admission::Started(generation) = queue.admit(user_ids, &LaunchRequest::default(), 1_000) else {
            panic!("free queue starts");
        };
        (queue, generation)
    }

    fn order(queue: &LaunchQueue) -> Vec<i64> {
        queue.entries.iter().map(|entry| entry.user_id).collect()
    }

    /// Ideia 52: pausar a fila. A pausa aparece no snapshot (a tela mostra
    /// "Paused" e troca o botão) e não mexe em ninguém: a ordem fica.
    #[test]
    fn pausing_keeps_every_account_in_its_place() {
        let (mut queue, generation) = started(&[30, 10, 20]);
        assert!(queue.set_paused(true));
        assert!(queue.snapshot().paused);
        assert!(!queue.set_paused(true), "pausing twice changes nothing");
        assert_eq!(order(&queue), vec![30, 10, 20]);
        assert!(queue.entries.iter().all(|e| e.state == LaunchQueueState::Queued));
        // Um lote que chega durante a pausa entra no fim, como sempre.
        assert_eq!(queue.admit(&[5], &LaunchRequest::default(), 1_100), Admission::Appended { added: 1 });
        assert_eq!(order(&queue), vec![30, 10, 20, 5]);
        assert!(queue.set_paused(false));
        assert_eq!(queue.next_or_finish(generation).map(|n| n.user_id), Some(30));
    }

    #[test]
    fn a_paused_queue_is_waiting_only_while_someone_waits() {
        let (mut queue, generation) = started(&[1, 2]);
        queue.set_paused(true);
        assert!(queue.is_paused_for(generation));
        assert!(!queue.is_paused_for(generation + 1), "another batch is not paused by this one");
        queue.cancel_queued(1_200);
        assert_eq!(queue.queued_count_for(generation), 0);
    }

    #[test]
    fn a_new_batch_never_starts_paused() {
        let (mut queue, generation) = started(&[1]);
        queue.set_paused(true);
        assert!(queue.release(generation, 1_300));
        assert!(!queue.snapshot().paused, "the pause ends with its batch");
        assert!(matches!(queue.admit(&[2], &LaunchRequest::default(), 2_000), Admission::Started(_)));
        assert!(!queue.snapshot().paused);
    }

    #[test]
    fn nothing_to_pause_without_a_running_queue() {
        let mut queue = LaunchQueue::default();
        assert!(!queue.set_paused(true));
        assert!(!queue.snapshot().paused);
    }

    /// O laço espera a pausa antes de pegar a próxima conta, e de novo depois
    /// da espera de memória (a pausa pode ter chegado durante ela).
    #[test]
    fn the_queue_loop_honours_the_pause() {
        let source = include_str!("launch.rs");
        let body = source
            .split("async fn run_launch_queue_windows(")
            .nth(1)
            .and_then(|s| s.split("async fn launch_multiple(").next())
            .expect("queue loop");
        let pause = body.find("wait_while_launch_queue_paused(").expect("loop waits while paused");
        let next = body.find("sequence.next_or_finish()").expect("loop takes the next account");
        assert!(pause < next, "the pause is checked before taking the next account");
        assert!(body.contains("sequence.is_paused()"), "re-checked after the memory wait");
    }
}

#[cfg(test)]
mod launch_command_tests {
    use super::*;
    use std::time::Duration;

    fn version_keys(keys: &[Option<&str>]) -> HashSet<Option<String>> {
        keys.iter().map(|k| k.map(|v| v.to_string())).collect()
    }

    // ---- launch_target_description -----------------------------------------

    #[test]
    fn launch_target_description_names_a_public_server_when_nothing_is_set() {
        assert_eq!(launch_target_description(false, "", "").render(), "public server");
        assert_eq!(
            launch_target_description(false, "   ", "  \t ").render(),
            "public server"
        );
    }

    #[test]
    fn launch_target_description_names_the_job_id_of_a_specific_server() {
        assert_eq!(
            launch_target_description(false, "", "  job-123  ").render(),
            "server job-123"
        );
    }

    #[test]
    fn launch_target_description_prefers_vip_over_the_job_id() {
        assert_eq!(
            launch_target_description(true, "", "job-123").render(),
            "private/VIP server"
        );
        assert_eq!(
            launch_target_description(false, "CODE", "job-123").render(),
            "private/VIP server"
        );
    }

    /// Auditoria 08/12/2026 (V1): um Job ID `vip:<código>` ou um link privado
    /// é a chave do servidor; a linha do Console (que vai ao `RAMConsole.jsonl`)
    /// nunca o escreve.
    #[test]
    fn launch_target_description_never_writes_a_private_server_code() {
        for job in [
            "vip:ABCDEF123456",
            "VIP:abc",
            "https://www.roblox.com/games/1/x?privateServerLinkCode=SECRET1",
            "https://www.roblox.com/share?code=SECRET2&type=Server",
            "roblox://placeId=1&linkCode=SECRET3",
            "accessCode=SECRET4",
        ] {
            let text = launch_target_description(false, "", job).render();
            assert_eq!(text, "private/VIP server", "{job}");
        }
    }

    #[test]
    fn launch_target_description_keeps_unicode_job_ids_intact() {
        assert_eq!(
            launch_target_description(false, "", "サーバー").render(),
            "server サーバー"
        );
    }

    // ---- isolation_wipes_install / resolve_use_old_join --------------------

    #[test]
    fn isolation_wipes_install_only_for_full_mode_on_the_default_install() {
        assert!(isolation_wipes_install("Full", None));
        assert!(isolation_wipes_install("full", None));
        assert!(isolation_wipes_install("FULL", None));
    }

    #[test]
    fn isolation_wipes_install_is_false_for_a_pinned_version() {
        // A catalog version lives outside the wiped folder.
        assert!(!isolation_wipes_install("Full", Some("LIVE:version-aaa")));
    }

    #[test]
    fn isolation_wipes_install_is_false_for_every_lighter_mode() {
        for mode in ["Off", "Light", "Medium", "", "   ", "fullish"] {
            assert!(!isolation_wipes_install(mode, None), "mode {mode}");
        }
    }

    #[test]
    fn resolve_use_old_join_never_uses_old_join_when_the_install_is_wiped() {
        // Regression guard: old join points at an exe path that Full isolation
        // is about to delete, so the protocol handler has to take over.
        assert!(!resolve_use_old_join(true, true, None));
        assert!(!resolve_use_old_join(true, false, None));
    }

    #[test]
    fn resolve_use_old_join_follows_the_setting_on_the_default_install() {
        assert!(resolve_use_old_join(false, true, None));
        assert!(!resolve_use_old_join(false, false, None));
    }

    #[test]
    fn resolve_use_old_join_is_forced_on_for_a_pinned_version() {
        // A pinned build is never reachable through the protocol handler.
        assert!(resolve_use_old_join(false, false, Some("LIVE:version-aaa")));
        assert!(resolve_use_old_join(false, true, Some("LIVE:version-aaa")));
    }

    // ---- has_version_conflict ----------------------------------------------

    #[test]
    fn has_version_conflict_is_false_when_nothing_is_running() {
        assert!(!has_version_conflict(&version_keys(&[]), &None));
        assert!(!has_version_conflict(
            &version_keys(&[]),
            &Some("LIVE:version-aaa".to_string())
        ));
    }

    #[test]
    fn has_version_conflict_is_false_when_every_client_matches_the_target() {
        assert!(!has_version_conflict(&version_keys(&[None]), &None));
        assert!(!has_version_conflict(
            &version_keys(&[Some("LIVE:version-aaa")]),
            &Some("LIVE:version-aaa".to_string())
        ));
    }

    #[test]
    fn has_version_conflict_catches_a_client_on_another_version() {
        assert!(has_version_conflict(
            &version_keys(&[Some("LIVE:version-bbb")]),
            &Some("LIVE:version-aaa".to_string())
        ));
        // Default install running, pinned version requested.
        assert!(has_version_conflict(
            &version_keys(&[None]),
            &Some("LIVE:version-aaa".to_string())
        ));
        // Pinned version running, default install requested.
        assert!(has_version_conflict(
            &version_keys(&[Some("LIVE:version-aaa")]),
            &None
        ));
    }

    #[test]
    fn has_version_conflict_catches_a_mixed_set_of_clients() {
        assert!(has_version_conflict(
            &version_keys(&[Some("LIVE:version-aaa"), None]),
            &Some("LIVE:version-aaa".to_string())
        ));
    }

    // ---- toggle: abrir numa versão que já está aberta ------------------------

    /// Com duas versões abertas (o Auto Rejoin não checa conflito), a guarda
    /// estrita não aceita alvo nenhum. Com `Versions.AllowLaunchOnOpenVersion`
    /// ligado, abrir numa versão que já tem cliente aberto passa.
    #[test]
    fn the_toggle_lets_an_account_launch_on_a_version_that_is_already_open() {
        let mixed = version_keys(&[Some("LIVE:version-aaa"), None]);
        assert!(!version_guard_blocks(&mixed, &Some("LIVE:version-aaa".to_string()), true));
        assert!(!version_guard_blocks(&mixed, &None, true));
    }

    #[test]
    fn the_toggle_still_refuses_a_version_that_is_not_open() {
        assert!(version_guard_blocks(
            &version_keys(&[Some("LIVE:version-aaa"), None]),
            &Some("LIVE:version-bbb".to_string()),
            true
        ));
    }

    #[test]
    fn with_the_toggle_off_the_guard_stays_strict() {
        let mixed = version_keys(&[Some("LIVE:version-aaa"), None]);
        assert!(version_guard_blocks(&mixed, &Some("LIVE:version-aaa".to_string()), false));
        assert!(!version_guard_blocks(&version_keys(&[None]), &None, false));
    }

    /// A recusa aponta o toggle só quando ele resolveria: o alvo já está aberto.
    #[test]
    fn the_refusal_points_to_the_toggle_only_when_it_would_help() {
        let mixed = version_keys(&[Some("LIVE:version-aaa"), None]);
        let open = version_conflict_message(&mixed, &Some("LIVE:version-aaa".to_string()), false);
        assert!(open.contains("Settings > Versions"), "{open}");
        let closed = version_conflict_message(&mixed, &Some("LIVE:version-ccc".to_string()), false);
        assert!(!closed.contains("Settings > Versions"), "{closed}");
    }

    // ---- version_conflict_message -------------------------------------------

    /// O trecho da frase que diz **o que fechar**.
    fn versions_to_close(message: &str) -> &str {
        let start = message
            .find("close the clients on ")
            .map(|i| i + "close the clients on ".len())
            .unwrap_or_else(|| panic!("a frase não diz o que fechar: {message}"));
        let rest = &message[start..];
        &rest[..rest.find(" before launching").unwrap_or(rest.len())]
    }

    #[test]
    fn the_version_conflict_message_names_every_version_that_blocks() {
        let message = version_conflict_message(
            &version_keys(&[Some("LIVE:version-bbb"), None, Some("LIVE:version-aaa")]),
            &Some("LIVE:version-ccc".to_string()), false,
        );
        // Sem a lista, "feche o cliente" não diz qual fechar — e com duas chaves
        // distintas no tracker nenhum launch é aceito até o usuário fechar as
        // duas, então a lista é a única ação possível que a frase oferece.
        assert_eq!(
            versions_to_close(&message),
            "LIVE:version-aaa, LIVE:version-bbb, system install",
            "{message}"
        );
        // Ordem estável: a mesma frase para o mesmo conjunto, em qualquer
        // iteração do `HashSet`.
        assert_eq!(
            running_version_names(&version_keys(&[Some("b"), None, Some("a")])),
            vec!["a".to_string(), "b".to_string(), "system install".to_string()]
        );
    }

    /// O caso que motivou a lista (b5a2086): rodando `{None, Some(X)}` e o alvo
    /// é `Some(X)`. Para liberar o launch basta fechar os clientes da instalação
    /// do sistema — a frase antiga listava X junto e dizia "Close these
    /// clients", e o dono fechava sem necessidade clientes de outras contas,
    /// inclusive a principal.
    #[test]
    fn the_version_conflict_message_only_asks_to_close_the_clients_that_block() {
        let target = Some("LIVE:version-aaa".to_string());
        let message =
            version_conflict_message(&version_keys(&[Some("LIVE:version-aaa"), None]), &target, false);

        assert_eq!(versions_to_close(&message), "system install", "{message}");
        assert!(
            message.contains("This account launches on LIVE:version-aaa"),
            "a frase diz em que versão esta conta abre: {message}"
        );
        assert!(
            message.contains("Clients already on LIVE:version-aaa can stay open"),
            "e que os clientes da versão certa ficam: {message}"
        );
    }

    #[test]
    fn the_version_conflict_message_for_the_system_install_names_the_pinned_clients() {
        // O contrário: alvo na instalação do sistema, cliente aberto numa versão
        // fixada. Fecha-se a fixada; nada da instalação do sistema está aberto,
        // então a frase não promete que "clientes da versão certa ficam".
        let message = version_conflict_message(&version_keys(&[Some("LIVE:version-bbb")]), &None, false);
        assert_eq!(versions_to_close(&message), "LIVE:version-bbb", "{message}");
        assert!(message.contains("This account launches on system install"), "{message}");
        assert!(!message.contains("can stay open"), "{message}");
    }

    #[test]
    fn the_version_conflict_message_is_a_phrase_not_an_internal_code() {
        // O painel de sessão desenha `entry.error` cru e o toast do launch único
        // mostra o erro do backend: código interno na tela não diz nada a quem
        // clicou.
        let message =
            version_conflict_message(&version_keys(&[None]), &Some("LIVE:version-aaa".to_string()), false);
        assert!(!message.contains("version-conflict"), "{message}");
        assert!(message.contains("system install"), "{message}");
        assert!(message.split_whitespace().count() > 5, "{message}");
    }

    // ---- pid_wait_seconds ---------------------------------------------------

    #[test]
    fn pid_wait_seconds_allows_a_reinstall_when_isolation_wipes_the_client() {
        assert_eq!(pid_wait_seconds(true), 180);
        assert_eq!(pid_wait_seconds(false), 12);
    }

    // ---- effective_join_delay_seconds ---------------------------------------
    // Item 14 (dono, 06/12): o atraso segue o valor salvo, com piso técnico de
    // 1 s; o piso fixo de 8 s saiu.

    #[test]
    fn effective_join_delay_seconds_uses_the_saved_value_down_to_one() {
        assert_eq!(effective_join_delay_seconds(Some("3")), 3);
        assert_eq!(effective_join_delay_seconds(Some("1")), 1);
        assert_eq!(effective_join_delay_seconds(Some("0")), 1);
        assert_eq!(effective_join_delay_seconds(None), 8);
        assert_eq!(effective_join_delay_seconds(Some("-5")), 8);
        assert_eq!(effective_join_delay_seconds(Some("abc")), 8);
        assert_eq!(effective_join_delay_seconds(Some("30")), 30);
        assert_eq!(effective_join_delay_seconds(Some("3600")), 3600);
        assert_eq!(MIN_JOIN_GAP_SECS, 1);
    }

    #[test]
    fn fractional_delay_rounds_up_instead_of_falling_back_to_eight() {
        // O campo antigo tinha step=0.5 e gravava "2.5"; o get_int falhava e a
        // fila usava 8 s calada.
        assert_eq!(effective_join_delay_seconds(Some("2.5")), 3);
        assert_eq!(effective_join_delay_seconds(Some("8.5")), 9);
        assert_eq!(effective_join_delay_seconds(Some(" 4 ")), 4);
    }

    #[test]
    fn effective_join_delay_seconds_treats_a_negative_or_broken_setting_as_the_default() {
        // Regressão: o cast i64 -> u64 dava a volta e um AccountJoinDelay
        // negativo (INI editado à mão) virava `u64::MAX`. Valor inválido cai
        // no default, igual a chave ausente.
        assert_eq!(effective_join_delay_seconds(Some("-1")), 8);
        assert_eq!(effective_join_delay_seconds(Some("NaN")), 8);
        assert_eq!(effective_join_delay_seconds(Some("inf")), 8);
        assert_eq!(effective_join_delay_seconds(Some("-1")), effective_join_delay_seconds(None));
    }

    #[test]
    fn configured_join_delay_seconds_sanitizes_without_applying_the_floor() {
        // O caminho macOS usa o valor cru (piso próprio de 12 s só com
        // EnableMultiRbx), então a sanitização tem que viver fora do piso.
        assert_eq!(configured_join_delay_seconds(None), 8);
        assert_eq!(configured_join_delay_seconds(Some("3")), 3);
        assert_eq!(configured_join_delay_seconds(Some("0")), 0);
        assert_eq!(configured_join_delay_seconds(Some("-1")), 8);
        assert_eq!(configured_join_delay_seconds(Some("1e30")), 8);
    }

    // ---- launch_jitter_ms / next_account_wait -------------------------------

    #[test]
    fn launch_jitter_ms_stays_inside_300_to_1499_milliseconds() {
        for ms in [0_u32, 1, 499, 500, 999, 1199, 1200, 1400] {
            let jitter = launch_jitter_ms(ms);
            assert!(
                (300..=1499).contains(&jitter),
                "jitter {jitter} out of range for {ms}"
            );
        }
        assert_eq!(launch_jitter_ms(0), 300);
        assert_eq!(launch_jitter_ms(1199), 1499);
        assert_eq!(launch_jitter_ms(1200), 300);
    }

    #[test]
    fn next_account_wait_subtracts_the_time_already_spent() {
        let wait = next_account_wait(20, Duration::from_secs(8), 0);
        assert_eq!(wait, Duration::from_secs(12));
    }

    #[test]
    fn next_account_wait_keeps_a_minimum_residual_gap() {
        // Regression guard: when the account's own work ate the whole delay the
        // naive `target - elapsed` collapses to zero and the next auth-ticket
        // request fires back-to-back, which is what trips Roblox's captcha.
        let wait = next_account_wait(20, Duration::from_secs(20), 0);
        assert_eq!(wait, Duration::from_millis(MIN_RESIDUAL_GAP_MS));

        let wait = next_account_wait(20, Duration::from_secs(600), 0);
        assert_eq!(wait, Duration::from_millis(MIN_RESIDUAL_GAP_MS));
    }

    #[test]
    fn next_account_wait_always_adds_the_jitter_on_top() {
        let wait = next_account_wait(20, Duration::from_secs(8), 700);
        assert_eq!(wait, Duration::from_millis(12_700));

        let wait = next_account_wait(20, Duration::from_secs(60), 1499);
        assert_eq!(wait, Duration::from_millis(MIN_RESIDUAL_GAP_MS + 1499));
    }

    #[test]
    fn next_account_wait_is_never_shorter_than_the_residual_gap() {
        for delay in [0_u64, 1, 8, 20, 120] {
            for elapsed_s in [0_u64, 5, 20, 1000] {
                let wait = next_account_wait(delay, Duration::from_secs(elapsed_s), 300);
                assert!(
                    wait >= Duration::from_millis(MIN_RESIDUAL_GAP_MS),
                    "delay={delay} elapsed={elapsed_s} wait={wait:?}"
                );
            }
        }
    }

    // ---- shuffle_job_requested / should_shuffle_server -----------------------

    #[test]
    fn shuffle_job_requested_defaults_to_off_when_the_frontend_omits_the_flag() {
        // Compatibilidade: chamadas antigas de `launch_multiple` não mandam
        // `shuffleJob`. Campo ausente chega como `None` e não pode virar
        // "sortear" nem estourar a desserialização do comando.
        assert!(!shuffle_job_requested(None));
        assert!(!shuffle_job_requested(Some(false)));
        assert!(shuffle_job_requested(Some(true)));
    }

    #[test]
    fn should_shuffle_server_only_when_no_job_was_chosen() {
        assert!(should_shuffle_server(true, false, ""));
        assert!(should_shuffle_server(true, false, "   \t "));
        // Job ID explícito manda: o usuário escolheu o servidor.
        assert!(!should_shuffle_server(true, false, "job-123"));
        assert!(!should_shuffle_server(true, false, "vip:abc"));
    }

    #[test]
    fn should_shuffle_server_never_fights_follow_user() {
        // Seguir alguém já resolve o servidor; sortear aqui mandaria a conta
        // para outro lugar.
        assert!(!should_shuffle_server(true, true, ""));
    }

    #[test]
    fn should_shuffle_server_is_off_when_the_setting_is_off() {
        assert!(!should_shuffle_server(false, false, ""));
        assert!(!should_shuffle_server(false, true, "job-123"));
    }

    // ---- shuffle_server_index ------------------------------------------------

    #[test]
    fn shuffle_server_index_stays_inside_the_server_list() {
        for nanos in [0_u128, 1, 12_345, u128::MAX] {
            for len in [1_usize, 2, 7, 100] {
                assert!(shuffle_server_index(nanos, len) < len);
            }
        }
    }

    #[test]
    fn shuffle_server_index_is_deterministic_for_a_given_timestamp() {
        assert_eq!(shuffle_server_index(10, 4), shuffle_server_index(10, 4));
        assert_eq!(shuffle_server_index(10, 4), 2);
        assert_eq!(shuffle_server_index(0, 5), 0);
    }

    #[test]
    fn shuffle_server_index_of_a_single_server_is_always_zero() {
        assert_eq!(shuffle_server_index(u128::MAX, 1), 0);
    }

    // ---- pick_shuffle_server / ShuffleAssignments ---------------------------

    fn shuffle_server(id: &str, playing: i32, max_players: i32) -> api::roblox::ServerData {
        api::roblox::ServerData {
            id: id.to_string(),
            max_players,
            playing,
            player_tokens: Vec::new(),
            fps: 60.0,
            ping: None,
            name: None,
            vip_server_id: None,
            access_code: None,
        }
    }

    #[test]
    fn pick_shuffle_server_skips_servers_another_account_already_got() {
        // O bug: cada conta sorteava sozinha e duas caíam no mesmo servidor.
        let servers = vec![shuffle_server("a", 1, 10), shuffle_server("b", 1, 10)];
        let taken: std::collections::HashSet<String> = ["a".to_string()].into();
        for nanos in [0_u128, 1, 2, 3, 99] {
            assert_eq!(pick_shuffle_server(&servers, &taken, nanos).as_deref(), Some("b"));
        }
    }

    #[test]
    fn pick_shuffle_server_never_picks_a_full_server() {
        let servers = vec![shuffle_server("full", 10, 10), shuffle_server("ok", 3, 10)];
        let none = std::collections::HashSet::new();
        for nanos in [0_u128, 1, 7] {
            assert_eq!(pick_shuffle_server(&servers, &none, nanos).as_deref(), Some("ok"));
        }
    }

    #[test]
    fn pick_shuffle_server_reuses_a_server_only_when_every_one_was_taken() {
        // Jogo com poucos servidores: melhor repetir um do que cair no
        // servidor público que o Roblox escolher.
        let servers = vec![shuffle_server("a", 1, 10)];
        let taken: std::collections::HashSet<String> = ["a".to_string()].into();
        assert_eq!(pick_shuffle_server(&servers, &taken, 5).as_deref(), Some("a"));
    }

    #[test]
    fn pick_shuffle_server_gives_up_without_a_free_seat() {
        let servers = vec![shuffle_server("full", 10, 10), shuffle_server("bad", 0, 0)];
        let none = std::collections::HashSet::new();
        assert_eq!(pick_shuffle_server(&servers, &none, 0), None);
        assert_eq!(pick_shuffle_server(&[], &none, 0), None);
    }

    #[test]
    fn shuffle_assignments_spread_a_batch_over_different_servers() {
        let servers: Vec<_> = (0..5).map(|i| shuffle_server(&format!("s{i}"), 1, 10)).collect();
        let mut book = ShuffleAssignments::default();
        let now = std::time::Instant::now();
        let mut picked = std::collections::HashSet::new();
        for _ in 0..5 {
            // Mesmo "relógio" para todas: sem o livro, todas cairiam no mesmo.
            let job = book.pick(1, &servers, 0, now).expect("server");
            assert!(picked.insert(job), "two accounts got the same server");
        }
    }

    #[test]
    fn shuffle_assignments_are_per_game_and_expire() {
        let servers = vec![shuffle_server("a", 1, 10), shuffle_server("b", 1, 10)];
        let mut book = ShuffleAssignments::default();
        let now = std::time::Instant::now();
        assert_eq!(book.pick(1, &servers, 0, now).as_deref(), Some("a"));
        // Outro jogo não herda o que foi dado no primeiro.
        assert_eq!(book.pick(2, &servers, 0, now).as_deref(), Some("a"));
        // Passado o prazo, o servidor volta para o sorteio.
        let later = now + SHUFFLE_ASSIGNMENT_TTL + std::time::Duration::from_secs(1);
        assert_eq!(book.pick(1, &servers, 0, later).as_deref(), Some("a"));
    }

    // ---- window_rect_from_fields --------------------------------------------

    fn rect_fields(x: &str, y: &str, w: &str, h: &str) -> std::collections::HashMap<String, String> {
        let mut fields = std::collections::HashMap::new();
        fields.insert("Window_Position_X".to_string(), x.to_string());
        fields.insert("Window_Position_Y".to_string(), y.to_string());
        fields.insert("Window_Width".to_string(), w.to_string());
        fields.insert("Window_Height".to_string(), h.to_string());
        fields
    }

    #[test]
    fn window_rect_from_fields_reads_a_complete_rectangle() {
        assert_eq!(
            window_rect_from_fields(&rect_fields("100", "200", "1280", "720")),
            Some((100, 200, 1280, 720))
        );
    }

    #[test]
    fn window_rect_from_fields_accepts_negative_positions_for_secondary_monitors() {
        assert_eq!(
            window_rect_from_fields(&rect_fields("-1920", "-50", "800", "600")),
            Some((-1920, -50, 800, 600))
        );
    }

    // Relato (23/10/2026): com as janelas organizadas, "minimizar tudo" e abrir
    // duas contas à mão devolvia o tamanho pequeno padrão do Roblox. Uma janela
    // minimizada reporta (-32000, -32000, ~160x28) e o Watcher gravava isso como
    // o retângulo da conta; no launch seguinte a janela ia para -32000.

    #[test]
    fn window_rect_from_fields_ignores_a_minimized_placeholder() {
        assert_eq!(
            window_rect_from_fields(&rect_fields("-32000", "-32000", "160", "28")),
            None,
            "o retângulo de uma janela minimizada já gravado tem que ser ignorado"
        );
        assert_eq!(window_rect_from_fields(&rect_fields("-32000", "50", "800", "600")), None);
        assert_eq!(window_rect_from_fields(&rect_fields("50", "-32000", "800", "600")), None);
    }

    #[test]
    fn window_rect_is_usable_rejects_placeholders_and_nonsense_sizes() {
        assert!(window_rect_is_usable(100, 200, 1280, 720));
        // Monitor à esquerda e acima do principal: coordenadas negativas de verdade.
        assert!(window_rect_is_usable(-1920, -1080, 800, 600));
        assert!(window_rect_is_usable(-3840, 0, 1000, 700));
        assert!(!window_rect_is_usable(-32000, -32000, 160, 28));
        assert!(!window_rect_is_usable(-30000, 0, 800, 600));
        assert!(!window_rect_is_usable(0, 0, 0, 600));
        assert!(!window_rect_is_usable(0, 0, 800, -5));
        assert!(!window_rect_is_usable(0, 0, 100_000, 600));
    }

    #[test]
    fn window_rect_from_fields_returns_none_when_a_field_is_missing() {
        let mut fields = rect_fields("1", "2", "3", "4");
        fields.remove("Window_Height");
        assert_eq!(window_rect_from_fields(&fields), None);

        assert_eq!(
            window_rect_from_fields(&std::collections::HashMap::new()),
            None
        );
    }

    #[test]
    fn window_rect_from_fields_returns_none_when_a_field_is_unparsable() {
        // A half-applied rectangle would move the window somewhere random.
        assert_eq!(window_rect_from_fields(&rect_fields("1", "2", "", "4")), None);
        assert_eq!(
            window_rect_from_fields(&rect_fields("1", "2", "1280.5", "4")),
            None
        );
        assert_eq!(
            window_rect_from_fields(&rect_fields("1", "2", "99999999999999999999", "4")),
            None
        );
        assert_eq!(
            window_rect_from_fields(&rect_fields("１", "2", "3", "4")),
            None
        );
    }

    #[test]
    fn window_rect_from_fields_ignores_unrelated_fields() {
        let mut fields = rect_fields("1", "2", "3", "4");
        fields.insert("Note".to_string(), "hello".to_string());
        assert_eq!(window_rect_from_fields(&fields), Some((1, 2, 3, 4)));
    }

    // ---- platform-independent commands --------------------------------------

    #[test]
    fn list_display_monitors_returns_a_json_array() {
        let monitors = list_display_monitors().expect("listing monitors should not fail");
        assert!(monitors.is_array(), "expected an array, got {monitors}");
    }

    #[test]
    fn get_running_instances_never_fails() {
        let instances = get_running_instances().expect("listing instances should not fail");
        // Whatever the machine state, the tracker must answer with a list.
        assert!(instances.len() < 10_000);
    }

    #[test]
    fn next_account_and_cancel_launch_are_idempotent_signals() {
        // Both only flip tracker flags; calling them with nothing running is a
        // no-op that must still succeed.
        assert!(next_account().is_ok());
        // `cancel_launch` em si precisa de AppHandle; o que dá para exercitar
        // aqui é o sinal que ele levanta no tracker.
        signal_cancel_launch();
        signal_cancel_launch();
    }

    #[test]
    fn cmd_kill_roblox_reports_false_for_an_untracked_account() {
        assert_eq!(cmd_kill_roblox(-987_654_321).unwrap(), false);
    }

    #[test]
    fn focusing_an_account_unhides_it_first() {
        let src = include_str!("launch.rs");
        let body = &src[src.find("fn focus_roblox_window(").expect("fn")..];
        let body = &body[..body.find("
}
").expect("end")];
        let unhide = body.find("thumbs_unhide(user_id)").expect("unhide");
        let focus = body.find("focus_window").expect("focus");
        assert!(unhide < focus, "the window must reappear before it is focused");
    }

    #[test]
    fn focus_roblox_window_reports_false_for_an_untracked_account() {
        assert_eq!(focus_roblox_window(-987_654_321).unwrap(), false);
    }

    #[test]
    fn grid_arrange_result_serializes_its_two_counters() {
        let json = serde_json::to_value(GridArrangeResult {
            arranged: 3,
            total: 5,
        })
        .unwrap();
        assert_eq!(json["arranged"], 3);
        assert_eq!(json["total"], 5);
    }

    #[test]
    fn running_instance_serializes_the_fields_the_ui_reads() {
        let json = serde_json::to_value(RunningInstance {
            pid: 42,
            user_id: 7,
            browser_tracker_id: "12345".to_string(),
            adopted: true,
            health: Some(ClientHealthView {
                pid: 42,
                log_found: true,
                drop: Some(ClientDrop {
                    kind: DropKind::Kicked,
                    reason: None,
                    code: Some(267),
                    message: Some("bye".into()),
                    since_ms: 5,
                }),
                window_title: Some("Main — Roblox".into()),
                not_responding: true,
                in_game: false,
                wrong_account_user_id: None,
                server: None,
                challenge: false,
                destination: Some(JoinedDestination {
                    place_id: 1,
                    job_id: Some("job".into()),
                    ..JoinedDestination::default()
                }),
                exited: false,
            }),
            memory: Some(ClientMemoryView {
                memory_mb: Some(2500),
                limit_mb: Some(2048),
                over: true,
                trimmed_at_ms: Some(9),
            }),
            cpu: Some(ClientCpuView {
                applied: true,
                pending: false,
                failed: false,
                eco: true,
                cores: Some("efficiency".into()),
                lifted: false,
            }),
            usage: Some(ProcessUsage { cpu_percent: Some(12.5), ram_mb: 900, uptime_secs: 60 }),
        })
        .unwrap();
        assert_eq!(json["pid"], 42);
        // Medidor de processos (process_usage.rs), em camelCase como a UI lê.
        assert_eq!(json["usage"]["cpuPercent"], 12.5);
        assert_eq!(json["usage"]["ramMb"], 900);
        assert_eq!(json["usage"]["uptimeSecs"], 60);
        // Controle de CPU (cpu_control.rs), em camelCase como a UI lê.
        assert_eq!(json["cpu"]["applied"], true);
        assert_eq!(json["cpu"]["failed"], false);
        assert_eq!(json["cpu"]["eco"], true);
        assert_eq!(json["cpu"]["cores"], "efficiency");
        assert_eq!(json["cpu"]["lifted"], false);
        // Memória e limite (memory_ceiling.rs), em camelCase como a UI lê.
        assert_eq!(json["memory"]["memoryMb"], 2500);
        assert_eq!(json["memory"]["limitMb"], 2048);
        assert_eq!(json["memory"]["over"], true);
        assert_eq!(json["user_id"], 7);
        assert_eq!(json["browser_tracker_id"], "12345");
        // Cliente aberto pelo site e reconhecido pelo log (ver external_clients.rs).
        assert_eq!(json["adopted"], true);
        // A queda (client_health.rs) chega em camelCase, como a UI lê.
        assert_eq!(json["health"]["logFound"], true);
        assert_eq!(json["health"]["drop"]["kind"], "kicked");
        assert_eq!(json["health"]["drop"]["message"], "bye");
        assert_eq!(json["health"]["drop"]["sinceMs"], 5);
        assert_eq!(json["health"]["notResponding"], true);
        assert_eq!(json["health"]["inGame"], false);
        // O destino (Job ID) é só da reconexão: não vai para a tela.
        assert!(json["health"].get("destination").is_none());
        assert!(json["health"].get("exited").is_none());
    }
}

#[cfg(test)]
mod launch_join_wait_tests {
    use super::*;
    use std::time::Duration;

    /// Conta que levou 3 s para abrir (auth + PID), sem jitter.
    fn plan(delay: u64) -> JoinWaitPlan {
        join_wait_plan(delay, Duration::from_secs(3), 0)
    }

    #[test]
    fn the_plan_keeps_the_signal_floor_and_caps_at_20_seconds() {
        let p = plan(8);
        assert_eq!(p.floor, Duration::from_secs(5), "8 s from the start of the launch");
        assert_eq!(p.fixed, Duration::from_secs(5));
        assert_eq!(p.cap, Duration::from_secs(17), "20 s from the start of the launch");
        // Um AccountJoinDelay maior que o teto vira o teto.
        assert_eq!(plan(30).cap, Duration::from_secs(27));
    }

    #[test]
    fn join_wait_floor_never_exceeds_the_configured_delay() {
        // Item 14: um atraso abaixo de 8 s nunca é esticado para 8 s.
        let zero = Duration::from_secs(0);
        assert_eq!(join_wait_plan(3, zero, 0).floor, next_account_wait(3, zero, 0));
        assert_eq!(join_wait_plan(1, zero, 0).floor, next_account_wait(1, zero, 0));
        // Um atraso longo ainda pode ser cortado para 8 s pelo sinal de jogo.
        assert_eq!(join_wait_plan(30, zero, 0).floor, next_account_wait(8, zero, 0));
        assert_eq!(JOIN_SIGNAL_FLOOR_SECS, 8);
    }

    #[test]
    fn it_never_moves_on_before_the_floor_even_in_game() {
        let p = plan(8);
        assert!(!join_wait_done(Duration::from_secs(4), p, JoinSignal::InGame));
        assert!(join_wait_done(Duration::from_secs(5), p, JoinSignal::InGame));
    }

    #[test]
    fn in_game_moves_on_before_a_longer_configured_delay() {
        // AccountJoinDelay 30: a conta entrou com 12 s, a fila não espera os 30.
        let p = plan(30);
        assert!(join_wait_done(Duration::from_secs(9), p, JoinSignal::InGame));
        assert!(!join_wait_done(Duration::from_secs(9), p, JoinSignal::Loading));
    }

    #[test]
    fn still_loading_waits_until_the_cap() {
        let p = plan(8);
        assert!(!join_wait_done(Duration::from_secs(16), p, JoinSignal::Loading));
        assert!(join_wait_done(Duration::from_secs(17), p, JoinSignal::Loading));
    }

    #[test]
    fn without_a_log_it_is_the_fixed_wait_of_before() {
        let p = plan(12);
        assert!(!join_wait_done(Duration::from_secs(8), p, JoinSignal::NoLog));
        assert!(join_wait_done(p.fixed, p, JoinSignal::NoLog));
        assert_eq!(p.fixed, next_account_wait(12, Duration::from_secs(3), 0));
    }

    fn view(log_found: bool, in_game: bool, dropped: bool, exited: bool) -> ClientHealthView {
        ClientHealthView {
            pid: 1,
            log_found,
            drop: dropped.then(|| ClientDrop {
                kind: DropKind::Disconnected,
                reason: Some(DropReason::ConnectionLost),
                code: Some(277),
                message: None,
                since_ms: 0,
            }),
            window_title: None,
            not_responding: false,
            in_game,
            wrong_account_user_id: None,
            server: None,
            challenge: false,
            destination: None,
            exited,
        }
    }

    #[test]
    fn the_signal_comes_from_the_client_log() {
        assert_eq!(join_signal_from(None), JoinSignal::NoLog, "the monitor has not seen it yet");
        assert_eq!(join_signal_from(Some(&view(false, false, false, false))), JoinSignal::NoLog);
        assert_eq!(join_signal_from(Some(&view(true, false, false, false))), JoinSignal::Loading);
        assert_eq!(join_signal_from(Some(&view(true, true, false, false))), JoinSignal::InGame);
        // Caiu ou fechou antes de entrar: não vai entrar, vale a espera fixa.
        assert_eq!(join_signal_from(Some(&view(true, false, true, false))), JoinSignal::NoLog);
        assert_eq!(join_signal_from(Some(&view(true, false, false, true))), JoinSignal::NoLog);
    }
}

// Opção Aleatório da espera entre contas (docs/features/random-timing.md).
#[cfg(test)]
mod join_delay_random_tests {
    use super::*;

    #[test]
    fn an_ini_without_the_random_keys_keeps_the_fixed_delay() {
        let span = join_delay_span(8, false, "");
        assert!(!span.is_random());
        assert_eq!(span.pick(), 8);
        // A chave de máximo sozinha (interruptor desligado) também não muda nada.
        assert!(!join_delay_span(8, false, "40").is_random());
    }

    #[test]
    fn with_the_switch_on_the_gap_stays_between_the_delay_and_the_max() {
        let span = join_delay_span(8, true, "20");
        assert!(span.is_random());
        let picks: Vec<u64> = (0..300).map(|_| span.pick()).collect();
        assert!(picks.iter().all(|v| (8..=20).contains(v)));
        assert!(picks.iter().any(|v| *v != picks[0]));
    }

    #[test]
    fn a_max_not_above_the_delay_or_not_a_number_is_a_fixed_delay() {
        assert!(!join_delay_span(30, true, "10").is_random());
        assert!(!join_delay_span(30, true, "30").is_random());
        assert!(!join_delay_span(30, true, "").is_random());
        assert!(!join_delay_span(30, true, "soon").is_random());
    }

    #[test]
    fn the_technical_floor_holds_for_every_draw() {
        // O mínimo que entra no sorteio já passou pelo piso técnico (1 s).
        let floor = effective_join_delay_seconds(Some("0"));
        let span = join_delay_span(floor, true, "12");
        for _ in 0..300 {
            assert!(span.pick() >= MIN_JOIN_GAP_SECS);
        }
    }
}

// Contrato do lote B02 (docs/gpl-rewrite/specs/B02-launch-multiroblox-tracking.md, §13.1).
#[cfg(all(test, target_os = "windows"))]
#[path = "__contract__/b02_launch_contract_tests.rs"]
mod b02_launch_contract_tests;

// Decisões do dono para o B02 (17/11/2026): D1, D2, D5, D9.
#[cfg(all(test, target_os = "windows"))]
#[path = "__contract__/b02_decision_tests.rs"]
mod b02_decision_tests;
