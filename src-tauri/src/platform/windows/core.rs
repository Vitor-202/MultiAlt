/// Um `HANDLE` do Win32 guardado num estático ou num mapa compartilhado. O
/// handle em si é só um número para o kernel; quem o usa cuida da trava.
pub struct SendHandle(pub HANDLE);

// SAFETY: o handle não aponta para memória do processo; o acesso passa sempre
// por um `Mutex` de quem o guarda.
unsafe impl Send for SendHandle {}

/// Release signal for the dedicated thread that owns `ROBLOX_singletonMutex`.
/// Win32 mutex ownership is per-thread: ReleaseMutex only works on the thread
/// that acquired it, and the mutex is abandoned (and can be taken by a Roblox
/// client, re-enabling single-instance mode) if that thread exits. Tokio worker
/// and blocking threads give neither guarantee, so one long-lived thread
/// acquires, holds and releases it.
static MULTI_ROBLOX_HANDLE: Mutex<Option<std::sync::mpsc::Sender<()>>> = Mutex::new(None);
/// O `RobloxCookies.dat` aberto com compartilhamento zero (fix 773).
static ROBLOX_COOKIES_LOCK: Mutex<Option<SendHandle>> = Mutex::new(None);
/// Reserva experimental do nome `ROBLOX_singletonEvent` (ideia 3): um Mutex
/// **nosso** com esse nome. Enquanto ele existe, nenhum cliente consegue criar
/// o Event de instância única, e um teleporte não derruba outro cliente. Só
/// guardamos o handle — não é preciso ser dono do mutex, então qualquer thread
/// pode criar e fechar.
static SINGLETON_RESERVATION: Mutex<Option<SendHandle>> = Mutex::new(None);
/// A opção "Experimental: keep clients open across teleports"
/// (`General.ReserveSingletonEvent`), desligada por padrão.
static RESERVE_SINGLETON_EVENT: AtomicBool = AtomicBool::new(false);

/// Texto para as APIs `...W` do Win32: UTF-16 terminado em zero.
pub fn encode_wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    let mut wide: Vec<u16> = text.as_ref().encode_wide().collect();
    wide.push(0);
    wide
}

/// O rastreador de clientes do processo (um só, criado no primeiro uso).
pub fn tracker() -> &'static ProcessTracker {
    static SHARED: LazyLock<ProcessTracker> = LazyLock::new(ProcessTracker::new);
    &SHARED
}

/// Um `browsertrackerid` novo para a URL de launch: 12 dígitos, os 6 primeiros
/// entre 100000 e 174999 e os 6 últimos entre 100000 e 899999 (o formato que
/// o site do Roblox usa). A semente sai do `RandomState` da biblioteca padrão,
/// que é sorteada a cada chamada.
pub fn generate_browser_tracker_id() -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    hasher.write_u128(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|elapsed| elapsed.as_nanos())
            .unwrap_or_default(),
    );
    let seed = hasher.finish();
    let head = 100_000 + seed % 75_000;
    let tail = 100_000 + (seed >> 20) % 800_000;
    format!("{head}{tail}")
}

/// Sobe a thread dedicada e tenta tomar posse de `ROBLOX_singletonMutex`.
/// `Ok(None)` = o mutex está com outro processo (cliente aberto, RAM legado,
/// outra ferramenta). A thread só sobrevive se a posse for conquistada.
fn spawn_singleton_mutex_owner() -> Result<Option<std::sync::mpsc::Sender<()>>, String> {
    let (acquired_tx, acquired_rx) = std::sync::mpsc::channel::<Result<bool, String>>();
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
    std::thread::Builder::new()
        .name("multi-roblox-mutex".into())
        .spawn(move || {
            let name = encode_wide("ROBLOX_singletonMutex");
            // SAFETY: nome terminado em zero; o handle só vive nesta thread.
            let mutex = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
            if mutex.is_null() {
                let _ = acquired_tx.send(Err("Failed to create mutex".into()));
                return;
            }
            let wait = unsafe { WaitForSingleObject(mutex, 0) };
            // Um mutex abandonado (o dono anterior saiu sem soltar) também
            // passa a ser nosso.
            if wait != WAIT_OBJECT_0 && wait != WAIT_ABANDONED_0 {
                unsafe { CloseHandle(mutex) };
                let _ = acquired_tx.send(Ok(false));
                return;
            }
            let _ = acquired_tx.send(Ok(true));
            // Hold ownership until asked to release (or the sender is dropped).
            let _ = release_rx.recv();
            unsafe {
                ReleaseMutex(mutex);
                CloseHandle(mutex);
            }
        })
        .map_err(|e| format!("Failed to spawn mutex thread: {}", e))?;

    match acquired_rx.recv() {
        Ok(Ok(true)) => Ok(Some(release_tx)),
        Ok(Ok(false)) => Ok(None),
        Ok(Err(e)) => Err(e),
        Err(_) => Err("Mutex thread exited unexpectedly".into()),
    }
}

/// Garante que a thread dedicada esteja segurando `ROBLOX_singletonMutex`.
/// `Ok(true)` = já segurávamos ou acabamos de conquistar.
fn acquire_multi_roblox_mutex() -> Result<bool, String> {
    let mut handle = MULTI_ROBLOX_HANDLE.lock().map_err(|e| e.to_string())?;
    if handle.is_some() {
        return Ok(true);
    }
    match spawn_singleton_mutex_owner()? {
        Some(release_tx) => {
            *handle = Some(release_tx);
            Ok(true)
        }
        None => Ok(false),
    }
}

/// Habilita vários clientes Roblox simultâneos.
///
/// São duas travas diferentes, e elas **não** se substituem:
///
/// 1. `ROBLOX_singletonMutex` — trava legada. Só funciona preventivamente: se o
///    app pegar o mutex **antes** de qualquer cliente, os clientes seguintes
///    sobem sem instalar o modo instância única. Se um cliente já estiver
///    aberto (o usuário entrou pelo site), o mutex é dele e não há como tomá-lo
///    sem matar o processo — era exatamente aí que o app dizia "A Roblox client
///    is already running" ou matava os clientes do usuário.
/// 2. `ROBLOX_singletonEvent` — é o que o cliente **moderno** consulta ao subir:
///    se o nome existe, ele sinaliza a instância antiga e sai. Fechar esse
///    handle de fora (`singleton.rs`) apaga o nome sem tocar no processo: o
///    cliente aberto continua jogando e o próximo sobe normal. Verificado na
///    máquina do usuário, sem elevação.
///
/// Conclusão: para o cliente atual o **Event é o que importa**; o mutex fica
/// porque continua sendo a trava barata e preventiva (e builds antigas ainda
/// dependem dele). Por isso o mutex é mantido como estava e o fechamento do
/// Event entrou como etapa extra — inclusive no caminho de sucesso, para cobrir
/// o caso "app já segurava o mutex e o usuário abriu o jogo pelo site depois".
/// Sem cliente Roblox aberto a etapa nova não custa nada (sai na checagem de
/// pids) e o comportamento antigo é idêntico.
pub fn enable_multi_roblox() -> Result<bool, String> {
    match enable_multi_roblox_checked()? {
        MultiRobloxOutcome::Enabled
        | MultiRobloxOutcome::ProvidedByOtherProgram
        | MultiRobloxOutcome::EnabledDespiteProgram { .. } => Ok(true),
        MultiRobloxOutcome::Blocked => Ok(false),
        MultiRobloxOutcome::EventStillHeld { unreachable } => {
            Err(event_still_held_message(unreachable).to_string())
        }
        MultiRobloxOutcome::EventHeldByProgram { programs } => {
            Err(event_held_by_program_message(&programs))
        }
    }
}

/// O que `enable_multi_roblox_checked` concluiu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MultiRobloxOutcome {
    /// Pode abrir mais um cliente.
    Enabled,
    /// O caminho antigo do `Ok(false)`: quem segura o mutex não deu para
    /// destravar (RAM legado, outra ferramenta, ou cliente sem Event a fechar).
    Blocked,
    /// Outro programa (como o Real, outra ferramenta de várias
    /// instâncias) segura o `ROBLOX_singletonMutex` e nenhum cliente está
    /// aberto: o próximo cliente já sobe sem o modo instância única. Segue
    /// como `Enabled`, sem fechar nada.
    ProvidedByOtherProgram,
    /// Outro cliente **ainda** segura o `ROBLOX_singletonEvent` depois de
    /// fechar e reservar. Abrir agora faria esse cliente fechar: o launch não
    /// segue. `unreachable` = clientes cujo processo nem abriu (admin).
    EventStillHeld { unreachable: usize },
    /// A trava continua de pé porque **outro programa** (não um cliente) a
    /// segura. `programs` = os executáveis, para a mensagem.
    EventHeldByProgram { programs: String },
    /// Outro programa (Fishtrap, Real) segura a trava, mas **nenhum
    /// cliente do Roblox** a segura mais: o sinal do cliente novo não fecha
    /// ninguém. Segue como `Enabled` e avisa (`multi_roblox_notice`).
    EnabledDespiteProgram { programs: String },
}

/// Launch pulado porque outro cliente ainda segura o Event. Em inglês: o
/// frontend traduz (`launchErrorText` em src/utils/robloxErrors.ts, que lê
/// estas constantes do fonte no teste).
pub const MULTI_ROBLOX_EVENT_HELD: &str = "Another Roblox window could not be unlocked. Launching now would close it, so this launch was skipped.";
/// O mesmo, quando algum processo do Roblox nem pôde ser aberto — o motivo
/// mais comum é ele rodar como administrador.
pub const MULTI_ROBLOX_EVENT_HELD_ADMIN: &str = "Another Roblox window could not be unlocked (it may be running as administrator). Launching now would close it, so this launch was skipped.";

/// Outro programa segura a trava (o app não mexe nela). O nome do
/// programa vai no fim (`event_held_by_program_message`); o frontend traduz a
/// frase e mantém o nome.
pub const MULTI_ROBLOX_EVENT_HELD_BY_PROGRAM: &str = "Another program is holding the Roblox lock that allows several windows, so this launch was skipped. Close it and try again:";

pub fn event_held_by_program_message(programs: &str) -> String {
    format!("{MULTI_ROBLOX_EVENT_HELD_BY_PROGRAM} {programs}")
}

/// Quando abrir **fecharia** uma janela aberta, o app pergunta em vez de dar
/// erro (pedido do dono, 23/10/2026: confirmação é o padrão, nunca um erro que
/// trava). `kind`: `"admin"` — um cliente do Roblox como administrador ainda
/// segura o Event; `"program"` — um processo com nome de Roblox fora da lista
/// o segura; `"client-open"` — clientes abertos e o mutex não deu para tomar.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchAnywayQuestion {
    pub kind: String,
    pub programs: String,
}

pub fn launch_anyway_question(outcome: &MultiRobloxOutcome) -> Option<LaunchAnywayQuestion> {
    match outcome {
        MultiRobloxOutcome::EventStillHeld { .. } => Some(LaunchAnywayQuestion {
            kind: "admin".into(),
            programs: String::new(),
        }),
        MultiRobloxOutcome::EventHeldByProgram { programs } => Some(LaunchAnywayQuestion {
            kind: "program".into(),
            programs: programs.clone(),
        }),
        _ => None,
    }
}

/// Aviso do log quando a pessoa confirmou abrir mesmo assim.
pub const MULTI_ROBLOX_LAUNCHED_ANYWAY: &str = "You chose to open it anyway: the Roblox window that could not be unlocked may close.";

/// Aviso do launch que seguiu com outro programa segurando a trava.
pub const MULTI_ROBLOX_PROGRAM_NOTICE: &str = "Another program is also handling Roblox windows, so the launch went ahead anyway. If a window closes or does not open, close this program:";

/// O aviso para o log do launch, quando há algo a avisar.
pub fn multi_roblox_notice(outcome: &MultiRobloxOutcome) -> Option<String> {
    match outcome {
        MultiRobloxOutcome::EnabledDespiteProgram { programs } => {
            Some(format!("{MULTI_ROBLOX_PROGRAM_NOTICE} {programs}"))
        }
        _ => None,
    }
}

pub fn event_still_held_message(unreachable: usize) -> &'static str {
    if unreachable > 0 {
        MULTI_ROBLOX_EVENT_HELD_ADMIN
    } else {
        MULTI_ROBLOX_EVENT_HELD
    }
}

/// Como a camada de launch responde ao resultado. `Some` = responder já;
/// `None` = seguir o caminho antigo do `Ok(false)` (mensagem, ou o último
/// recurso opt-in `AutoCloseRobloxForMultiRbx`). O Event preso **só** vira
/// matança com essa opção ligada; desligada, o launch para com a mensagem.
pub fn held_event_response(
    outcome: MultiRobloxOutcome,
    auto_close_conflicts: bool,
) -> Option<Result<(), String>> {
    match outcome {
        MultiRobloxOutcome::Enabled
        | MultiRobloxOutcome::ProvidedByOtherProgram
        | MultiRobloxOutcome::EnabledDespiteProgram { .. } => Some(Ok(())),
        MultiRobloxOutcome::EventStillHeld { unreachable } if !auto_close_conflicts => {
            Some(Err(event_still_held_message(unreachable).to_string()))
        }
        // Matar clientes não solta a trava de outro programa: sempre explica.
        MultiRobloxOutcome::EventHeldByProgram { programs } => {
            Some(Err(event_held_by_program_message(&programs)))
        }
        MultiRobloxOutcome::EventStillHeld { .. } | MultiRobloxOutcome::Blocked => None,
    }
}

/// Decisão pura do `enable_multi_roblox_checked`, tomada **depois** de fechar
/// os Events e aplicar a reserva. `event_blocks` = o nome ainda existe e não é
/// a nossa reserva (`event_blocks_next_client`).
///
/// Com cliente Roblox aberto e o Event ainda preso, não abre — nem com o mutex
/// na nossa mão (antes o resultado do fechamento era ignorado nesse caminho),
/// nem tendo fechado *algum* Event (antes "fechei algum" bastava, mesmo com
/// outro cliente ainda segurando o dele).
fn multi_roblox_outcome(
    holds_mutex: bool,
    closed_now: usize,
    roblox_running: bool,
    event_blocks: bool,
    unreachable: usize,
) -> MultiRobloxOutcome {
    if roblox_running && event_blocks {
        return MultiRobloxOutcome::EventStillHeld { unreachable };
    }
    if holds_mutex || can_open_another_client(closed_now, roblox_running, event_blocks) {
        MultiRobloxOutcome::Enabled
    } else {
        MultiRobloxOutcome::Blocked
    }
}


/// Um executável que pode ser um cliente do Roblox fora da lista conhecida (um
/// cliente renomeado, uma cópia) ou um processo sem nome: com ele segurando a
/// trava, seguir poderia fechá-lo. O app da Microsoft Store (`Windows10Universal`)
/// ficou de fora de propósito: com esse nome no binário a edição completa passou
/// a ser marcada por um motor de análise (bissecção de 23/10/2026), e o
/// `find_roblox_pids_all` já não o reconhece como cliente.
fn holder_may_be_roblox_client(program: &str) -> bool {
    program.to_ascii_lowercase().contains("roblox")
}


/// A decisão final do Multi Roblox. **Regra nº 1 do projeto: abrir e jogar.**
/// O launch só para quando abrir **fecharia uma conta aberta** — um cliente do
/// Roblox que ainda segura o `ROBLOX_singletonEvent` e não pôde ser destravado
/// (rodando como administrador), ou um processo com nome de Roblox fora da
/// lista que segura o Event. Fora isso, entra:
///
/// - nenhum cliente do Roblox aberto → não há conta para fechar, seja quem for
///   que segure o mutex ou o Event (como o Real);
/// - clientes abertos e destravados, Event ainda de pé → quem segura é outro
///   programa (Fishtrap, Real): o sinal do cliente novo não chega a conta
///   nenhuma. Entra mesmo sem conseguir descobrir o nome do programa.
///
/// Até 23/10/2026 o "entra" dependia de achar o nome de quem segurava; sem ele,
/// o usuário do Real e o do Fishtrap continuavam bloqueados. O RAM legado
/// segurando o mutex conta como qualquer outro programa (era barrado até
/// 23/10/2026, sem proteger conta nenhuma).
fn resolve_multi_roblox_outcome(
    base: MultiRobloxOutcome,
    roblox_running: bool,
    event_blocks: bool,
    roblox_unreachable: usize,
    programs: &[String],
) -> MultiRobloxOutcome {
    use MultiRobloxOutcome::*;
    match base {
        Enabled | ProvidedByOtherProgram | EnabledDespiteProgram { .. } => return base,
        EventHeldByProgram { .. } => return base,
        EventStillHeld { unreachable } if unreachable > 0 || roblox_unreachable > 0 => {
            return EventStillHeld { unreachable: unreachable.max(roblox_unreachable) };
        }
        _ => {}
    }
    if !roblox_running {
        return ProvidedByOtherProgram;
    }
    if !event_blocks {
        return Enabled;
    }
    let joined = if programs.is_empty() { "another program".to_string() } else { programs.join(", ") };
    if programs.iter().any(|p| holder_may_be_roblox_client(p)) {
        EventHeldByProgram { programs: joined }
    } else {
        EnabledDespiteProgram { programs: joined }
    }
}

/// O Event seguiu de pé depois da limpeza (outro programa, cliente como
/// administrador): só confere de novo depois disto, porque a varredura lê a
/// tabela de handles do sistema inteiro.
const SINGLETON_GUARD_RETRY_MS: i64 = 30_000;

/// Limpeza do `ROBLOX_singletonEvent` em segundo plano. Relato de 08/11/2026: a
/// segunda conta aberta pelo navegador do app fechava a primeira. O launch do
/// app destrava antes de abrir; o Play do site não passa pelo app, então o
/// cliente novo encontrava o Event do anterior e o mandava sair.
#[derive(Debug, Default)]
struct SingletonGuard {
    next_scan_ms: i64,
}

impl SingletonGuard {
    /// Uma passada com o nome de pé. Devolve quantos handles fechou.
    fn pass(
        &mut self,
        now_ms: i64,
        client_starting: bool,
        close: impl FnOnce() -> SingletonCloseReport,
        still_blocks: impl FnOnce() -> bool,
    ) -> usize {
        // Fechar o Event de quem ainda está subindo pode fazê-lo sair.
        if client_starting || now_ms < self.next_scan_ms {
            return 0;
        }
        let report = close();
        if still_blocks() {
            self.next_scan_ms = now_ms + SINGLETON_GUARD_RETRY_MS;
        }
        report.closed
    }
}

static SINGLETON_GUARD: LazyLock<Mutex<SingletonGuard>> = LazyLock::new(|| Mutex::new(SingletonGuard::default()));

/// Mantém os clientes abertos destravados, para o próximo (aberto pelo site ou
/// pelo navegador da conta) não fechar o anterior. Nunca fecha cliente. Sem o
/// Event de pé custa só uma consulta pelo nome.
pub fn keep_roblox_clients_unlocked(now_ms: i64) -> usize {
    if !event_blocks_next_client(named_event_exists(ROBLOX_SINGLETON_EVENT), singleton_reservation_held()) {
        return 0;
    }
    let starting = roblox_client_is_starting();
    let Ok(mut guard) = SINGLETON_GUARD.lock() else {
        return 0;
    };
    guard.pass(now_ms, starting, close_roblox_singleton_handles, || {
        event_blocks_next_client(named_event_exists(ROBLOX_SINGLETON_EVENT), singleton_reservation_held())
    })
}

/// `enable_multi_roblox` com o motivo da recusa. Nunca fecha cliente: no
/// máximo fecha handles de Event e cria/fecha a reserva do app.
pub fn enable_multi_roblox_checked() -> Result<MultiRobloxOutcome, String> {
    // Um cliente aberto fora do app pode ter publicado o Event mesmo com o
    // mutex na nossa mão; limpar é barato e não fecha ninguém. Com o mutex
    // ocupado, é o que destrava antes de o chamador cair no último recurso de
    // matar clientes (`AutoCloseRobloxForMultiRbx`).
    let holds_mutex = acquire_multi_roblox_mutex()?;
    let report = close_roblox_singleton_handles();
    apply_singleton_reservation();
    let roblox_running = !find_roblox_pids_all().is_empty();
    let event_blocks = event_blocks_next_client(
        named_event_exists(ROBLOX_SINGLETON_EVENT),
        singleton_reservation_held(),
    );
    // Ainda de pé depois dos clientes: outro programa (Fishtrap, Real)
    // segura o nome. O app só diz quem é, para a pessoa fechar.
    let foreign_programs: Vec<String> = if event_blocks {
        find_foreign_roblox_singleton_holders()
            .into_iter()
            .map(|pid| exe_name_of(pid).unwrap_or_else(|| format!("PID {pid}")))
            .collect()
    } else {
        Vec::new()
    };
    let outcome = multi_roblox_outcome(
        holds_mutex,
        report.closed,
        roblox_running,
        event_blocks,
        report.unreachable,
    );
    let outcome = resolve_multi_roblox_outcome(
        outcome,
        roblox_running,
        event_blocks,
        report.unreachable,
        &foreign_programs,
    );
    match outcome {
        MultiRobloxOutcome::ProvidedByOtherProgram => {
            eprintln!(
                "Multi Roblox: ROBLOX_singletonMutex está com outro programa e nenhum cliente aberto; várias instâncias já liberadas, launch segue"
            );
            lock_roblox_cookies()?;
        }
        MultiRobloxOutcome::Enabled => {
            if !holds_mutex {
                // O mutex pode ter sido liberado nesse meio tempo; se não foi,
                // seguimos assim mesmo — sem o Event o cliente novo não desiste.
                let _ = acquire_multi_roblox_mutex()?;
            }
            lock_roblox_cookies()?;
        }
        MultiRobloxOutcome::EventStillHeld { unreachable } => {
            eprintln!(
                "Multi Roblox: {} ainda existe depois do fechamento ({} processo(s) inacessível(is)); launch pulado para não fechar o cliente aberto",
                ROBLOX_SINGLETON_EVENT, unreachable
            );
        }
        MultiRobloxOutcome::EnabledDespiteProgram { ref programs } => {
            eprintln!(
                "Multi Roblox: {} com outro programa ({}) e nenhum cliente; launch segue",
                ROBLOX_SINGLETON_EVENT, programs
            );
            if !holds_mutex {
                let _ = acquire_multi_roblox_mutex()?;
            }
            lock_roblox_cookies()?;
        }
        MultiRobloxOutcome::EventHeldByProgram { ref programs } => {
            eprintln!(
                "Multi Roblox: {} preso em outro programa ({}); launch pulado",
                ROBLOX_SINGLETON_EVENT, programs
            );
        }
        MultiRobloxOutcome::Blocked => {}
    }
    Ok(outcome)
}

/// Com o mutex nas mãos de outro processo: dá para abrir mais um cliente?
///
/// Sim se algum `ROBLOX_singletonEvent` foi fechado agora — **ou** se há
/// cliente aberto e o nome nem existe mais: ele já foi fechado numa leva
/// anterior, e os clientes que o recriaram saíram. Sem o Event o próximo
/// cliente não tem instância antiga para sinalizar e sobe normal; recusar aí
/// era barrar um launch que funcionaria (relato do dono, 28/09/2026: depois de
/// fechar as alts de uma leva, todo launch dava "A Roblox client is already
/// running").
///
/// Sem cliente Roblox aberto nada muda: quem segura o mutex é outra coisa (RAM
/// legado, outra ferramenta) e o chamador segue o caminho antigo.
fn can_open_another_client(closed_now: usize, roblox_running: bool, event_exists: bool) -> bool {
    closed_now > 0 || (roblox_running && !event_exists)
}

/// Um `ROBLOX_singletonEvent` (um Event de verdade) barra o próximo cliente,
/// a não ser que seja a **nossa** reserva. `named_event_exists` já ignora um
/// objeto de outro tipo com o mesmo nome (um Mutex), então `reserved_by_us`
/// fica como salvaguarda explícita do caso em que somos nós que seguramos o
/// nome.
fn event_blocks_next_client(name_exists: bool, reserved_by_us: bool) -> bool {
    name_exists && !reserved_by_us
}

/// O que fazer com a reserva do nome `ROBLOX_singletonEvent` agora.
#[derive(Debug, PartialEq, Eq)]
enum ReservationStep {
    /// Ligada e já reservada.
    Keep,
    /// Ligada, sem reserva e o nome livre: criar o Mutex antes que um cliente
    /// crie o Event.
    Create,
    /// Ligada, mas um cliente ainda segura o Event (não deu para fechar): não
    /// há como reservar agora; o método atual segue valendo.
    Wait,
    /// Desligada com reserva feita: soltar o nome.
    Release,
    Nothing,
}

fn reservation_step(enabled: bool, held: bool, event_exists_now: bool) -> ReservationStep {
    match (enabled, held) {
        (true, true) => ReservationStep::Keep,
        (true, false) if !event_exists_now => ReservationStep::Create,
        (true, false) => ReservationStep::Wait,
        (false, true) => ReservationStep::Release,
        (false, false) => ReservationStep::Nothing,
    }
}

/// Liga/desliga a reserva experimental. Desligar solta o nome na hora.
pub fn set_singleton_reservation_enabled(enabled: bool) {
    RESERVE_SINGLETON_EVENT.store(enabled, Ordering::SeqCst);
    if !enabled {
        release_singleton_reservation();
    }
}

pub fn singleton_reservation_enabled() -> bool {
    RESERVE_SINGLETON_EVENT.load(Ordering::SeqCst)
}

pub fn singleton_reservation_held() -> bool {
    matches!(SINGLETON_RESERVATION.lock().as_deref(), Ok(Some(_)))
}

/// Executa o passo de [`reservation_step`]. Nunca fecha cliente nenhum: no
/// máximo cria ou fecha um handle **nosso**.
fn apply_singleton_reservation() {
    let enabled = singleton_reservation_enabled();
    let held = singleton_reservation_held();
    let event_exists_now = enabled && !held && named_event_exists(ROBLOX_SINGLETON_EVENT);
    match reservation_step(enabled, held, event_exists_now) {
        ReservationStep::Create => {
            let _ = reserve_named_object(ROBLOX_SINGLETON_EVENT);
        }
        ReservationStep::Release => release_singleton_reservation(),
        ReservationStep::Keep | ReservationStep::Wait | ReservationStep::Nothing => {}
    }
}

/// Cria um Mutex (sem dono) com `name` e guarda o handle. `false` se o nome já
/// é de outro tipo de objeto (um Event de cliente) ou a API falhou.
fn reserve_named_object(name: &str) -> bool {
    let Ok(mut slot) = SINGLETON_RESERVATION.lock() else {
        return false;
    };
    if slot.is_some() {
        return true;
    }
    let wide = encode_wide(name);
    let handle = unsafe { CreateMutexW(std::ptr::null(), 0, wide.as_ptr()) };
    if handle.is_null() {
        return false;
    }
    *slot = Some(SendHandle(handle));
    eprintln!("Multi Roblox (experimental): {} reservado", name);
    true
}

fn release_singleton_reservation() {
    if let Ok(mut slot) = SINGLETON_RESERVATION.lock() {
        if let Some(SendHandle(h)) = slot.take() {
            unsafe { CloseHandle(h) };
        }
    }
}

/// Manda a thread dona soltar o `ROBLOX_singletonMutex` (ela solta e termina).
fn release_multi_roblox_mutex() {
    let sender = match MULTI_ROBLOX_HANDLE.lock() {
        Ok(mut slot) => slot.take(),
        Err(_) => None,
    };
    if let Some(release) = sender {
        let _ = release.send(());
    }
}

/// Solta tudo o que o Multi Roblox segura no processo: o mutex e o handle do
/// `RobloxCookies.dat`. Não fecha cliente nenhum.
pub fn release_multi_roblox_handle() {
    release_multi_roblox_mutex();
    let cookies = match ROBLOX_COOKIES_LOCK.lock() {
        Ok(mut slot) => slot.take(),
        Err(_) => None,
    };
    if let Some(SendHandle(handle)) = cookies {
        // SAFETY: o handle foi aberto por `lock_roblox_cookies` e saiu do estático.
        unsafe { CloseHandle(handle) };
    }
}

/// O app está segurando o `ROBLOX_singletonMutex` agora (diagnóstico).
pub fn this_process_holds_multi_roblox() -> bool {
    matches!(MULTI_ROBLOX_HANDLE.lock().as_deref(), Ok(Some(_)))
}

/// Multi Roblox desligado: solta o mutex e a reserva. O fix 773 continua (ele
/// vale com o Multi Roblox ligado ou não).
pub fn disable_multi_roblox() -> Result<(), String> {
    release_multi_roblox_mutex();
    // Multi Roblox desligado (ou o app fechando): a reserva experimental sai
    // junto. Só fecha o handle nosso; nenhum cliente é tocado.
    release_singleton_reservation();
    lock_roblox_cookies()
}

/// Fix 773: abre o `RobloxCookies.dat` com compartilhamento zero e segura o
/// handle, para o cliente não regravar o arquivo no meio de outro login. Nunca
/// falha o launch: sem o arquivo, desligado (`no773fix.txt`) ou sem conseguir
/// abrir, segue sem a trava.
pub fn lock_roblox_cookies() -> Result<(), String> {
    let Ok(mut slot) = ROBLOX_COOKIES_LOCK.lock() else {
        return Ok(());
    };
    if slot.is_some() || is_773_fix_disabled() {
        return Ok(());
    }
    let Some(cookies) = get_roblox_cookies_path().filter(|path| path.is_file()) else {
        return Ok(());
    };
    let wide = encode_wide(cookies.as_os_str());
    // SAFETY: caminho terminado em zero; o handle fica guardado no estático.
    let handle = unsafe {
        CreateFileW(
            wide.as_ptr(),
            GENERIC_READ | GENERIC_WRITE,
            0,
            std::ptr::null(),
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            std::ptr::null_mut(),
        )
    };
    if handle.is_null() || handle == INVALID_HANDLE_VALUE {
        eprintln!("Warning: Could not lock RobloxCookies.dat for the 773 fix");
    } else {
        *slot = Some(SendHandle(handle));
    }
    Ok(())
}

/// `%LOCALAPPDATA%\Roblox\LocalStorage\RobloxCookies.dat`.
fn get_roblox_cookies_path() -> Option<PathBuf> {
    let local_app_data = std::env::var_os("LOCALAPPDATA")?;
    Some(
        PathBuf::from(local_app_data)
            .join("Roblox")
            .join("LocalStorage")
            .join("RobloxCookies.dat"),
    )
}

/// Um `no773fix.txt` ao lado do executável do app desliga o fix 773.
fn is_773_fix_disabled() -> bool {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|folder| folder.join("no773fix.txt")))
        .is_some_and(|flag| flag.exists())
}

/// A pasta de uma instalação do Roblox Player (a que tem o
/// `RobloxPlayerBeta.exe`). Só lê: build de produção já resolvida, o handler
/// do protocolo no registro e, por fim, a build mais nova de cada pasta
/// `Versions` conhecida.
pub fn get_roblox_path() -> Result<String, String> {
    // The registry handler can point at an account test-channel build (see
    // `launch_url`); prefer the production build once it has been resolved.
    if let Some(dir) = cached_production_player_dir() {
        return Ok(dir);
    }

    // O ícone do protocolo `roblox:` aponta para o exe da build registrada.
    if let Some(icon) = read_string_value(HKEY_CLASSES_ROOT as isize, "roblox\\DefaultIcon", "") {
        if let Some(folder) = std::path::Path::new(icon.trim()).parent().filter(|folder| folder.is_dir()) {
            return Ok(folder.to_string_lossy().into_owned());
        }
    }

    if let Ok(local_app_data) = std::env::var("LOCALAPPDATA") {
        let roaming = std::env::var("APPDATA").ok();
        for dir in candidate_versions_dirs(&local_app_data, roaming.as_deref()) {
            if let Some((_, path)) = scan_versions_dir(&dir) {
                return Ok(path);
            }
        }
    }
    Err("Roblox installation not found".to_string())
}

/// Varre uma pasta `Versions` (do Roblox oficial ou de um bootstrapper de
/// terceiros) e devolve a instalação válida mais recente nela, se houver.
/// Só conta subpasta `version-*` com o `RobloxPlayerBeta.exe`; "mais recente"
/// é a data de modificação do exe.
fn scan_versions_dir(versions: &std::path::Path) -> Option<(SystemTime, String)> {
    let mut newest: Option<(SystemTime, String)> = None;
    for entry in std::fs::read_dir(versions).ok()?.flatten() {
        let folder = entry.path();
        let is_build = folder
            .file_name()
            .map(|name| name.to_string_lossy().to_ascii_lowercase().starts_with("version-"))
            .unwrap_or(false);
        if !is_build {
            continue;
        }
        let Ok(meta) = std::fs::metadata(folder.join("RobloxPlayerBeta.exe")) else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let stamp = meta.modified().unwrap_or(UNIX_EPOCH);
        if newest.as_ref().map_or(true, |(best, _)| stamp > *best) {
            newest = Some((stamp, folder.to_string_lossy().into_owned()));
        }
    }
    newest
}

/// Pastas `Versions` candidatas para achar uma instalação do Roblox, na ordem
/// em que `get_roblox_path` deve procurar. `Roblox` vem sempre primeiro — a
/// instalação oficial ganha de qualquer bootstrapper de terceiros presente na
/// mesma máquina — e só depois as pastas de cada bootstrapper conhecido
/// ([`bootstrapper_folders`]), que instalam o `RobloxPlayerBeta.exe` na
/// própria pasta em vez de `%LOCALAPPDATA%\Roblox`.
fn candidate_versions_dirs(local_app_data: &str, roaming_app_data: Option<&str>) -> Vec<PathBuf> {
    let local = PathBuf::from(local_app_data);
    let roaming = roaming_app_data.map(PathBuf::from);
    let mut dirs = vec![local.join("Roblox").join("Versions")];
    for name in KNOWN_BOOTSTRAPPERS {
        for dir in bootstrapper_folder_paths(name, Some(&local), roaming.as_deref()) {
            if !dirs.contains(&dir) {
                dirs.push(dir);
            }
        }
    }
    dirs
}

/// Bootstrappers de terceiros que guardam as builds do Roblox em
/// `<pasta>\version-<hash>` (mesmo formato do oficial). Froststrap entrou em
/// 05/11/2026 (pedido do Discord); Corestrap em 02/12/2026 (o Bloxstrap mudou de
/// nome em 28/11/2026).
pub const KNOWN_BOOTSTRAPPERS: [&str; 5] = ["Bloxstrap", "Corestrap", "Fishstrap", "Voidstrap", "Froststrap"];

/// De qual `AppData` sai a pasta de um bootstrapper.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AppDataBase {
    /// `%LOCALAPPDATA%`
    Local,
    /// `%APPDATA%`
    Roaming,
}

/// Onde cada bootstrapper guarda as builds, na ordem em que o app procura
/// (ideia 72, 02/12/2026; conferido no código de cada um):
/// - Bloxstrap/Corestrap: quem atualizou continua em `Bloxstrap`, instalação
///   nova vai para `Corestrap` (`Installer.cs` 2.12.0 reinstala no lugar);
/// - Voidstrap: `RblxVersions` (`Paths.cs`), `Versions` nas versões antigas;
/// - Froststrap 2: `%APPDATA%\Froststrap\Versions` (`Paths.cs`, `DataRoot`),
///   o 1 usava `%LOCALAPPDATA%`.
fn bootstrapper_folders(name: &str) -> &'static [(AppDataBase, &'static str, &'static str)] {
    use AppDataBase::{Local, Roaming};
    match name {
        "Bloxstrap" => &[(Local, "Bloxstrap", "Versions"), (Local, "Corestrap", "Versions")],
        "Corestrap" => &[(Local, "Corestrap", "Versions"), (Local, "Bloxstrap", "Versions")],
        "Fishstrap" => &[(Local, "Fishstrap", "Versions")],
        "Voidstrap" => &[(Local, "Voidstrap", "RblxVersions"), (Local, "Voidstrap", "Versions")],
        "Froststrap" => &[(Roaming, "Froststrap", "Versions"), (Local, "Froststrap", "Versions")],
        _ => &[],
    }
}

/// As pastas de [`bootstrapper_folders`] montadas sobre os `AppData` desta
/// máquina (a base que faltar fica de fora).
fn bootstrapper_folder_paths(
    name: &str,
    local_app_data: Option<&std::path::Path>,
    roaming_app_data: Option<&std::path::Path>,
) -> Vec<PathBuf> {
    bootstrapper_folders(name)
        .iter()
        .filter_map(|(base, root, versions)| {
            let base = match base {
                AppDataBase::Local => local_app_data?,
                AppDataBase::Roaming => roaming_app_data?,
            };
            Some(base.join(root).join(versions))
        })
        .collect()
}

/// Entre as pastas candidatas, a que o launch usa: a primeira que tem uma
/// build completa; senão a primeira que existe; senão a primeira da lista (o
/// Console diz "sem a build" e abre a normal — regra nº 1).
fn pick_bootstrapper_folder(candidates: Vec<PathBuf>) -> Option<PathBuf> {
    candidates
        .iter()
        .find(|dir| scan_versions_dir(dir).is_some())
        .or_else(|| candidates.iter().find(|dir| dir.is_dir()))
        .or_else(|| candidates.first())
        .cloned()
}

/// `General.RobloxBuildSource`: de onde vem a build que o launch abre.
/// Vazio/`official` = a do próprio app (`%LOCALAPPDATA%\Roblox\Versions`); um
/// nome de [`KNOWN_BOOTSTRAPPERS`] (sem diferenciar maiúsculas) = a pasta
/// `Versions` dele; `custom` = `custom_path` (a pasta `Versions` ou a raiz do
/// bootstrapper — quem procura a build olha as duas). Nome desconhecido ou
/// `custom` sem caminho = `None` (cai na build normal; regra nº 1).
///
/// O exe do bootstrapper **nunca** é executado (ao se atualizar ele fecha todos
/// os clientes): o app abre o `RobloxPlayerBeta.exe` da pasta dele, que já tem
/// os mods e o `ClientAppSettings.json` que o bootstrapper gravou.
pub fn bootstrapper_versions_dir(
    source: &str,
    custom_path: &str,
    local_app_data: Option<&std::path::Path>,
    roaming_app_data: Option<&std::path::Path>,
) -> Option<(String, PathBuf)> {
    let source = source.trim();
    if source.eq_ignore_ascii_case("custom") {
        let path = custom_path.trim().trim_matches('"').trim();
        return (!path.is_empty()).then(|| ("Custom folder".to_string(), PathBuf::from(path)));
    }
    let name = KNOWN_BOOTSTRAPPERS
        .iter()
        .find(|known| known.eq_ignore_ascii_case(source))?;
    let folder = pick_bootstrapper_folder(bootstrapper_folder_paths(name, local_app_data, roaming_app_data))?;
    Some((name.to_string(), folder))
}

/// Onde a build `version` pode estar dentro da pasta escolhida: direto nela (é a
/// `Versions`) ou em `Versions\` (é a raiz do bootstrapper).
pub fn bootstrapper_build_candidates(dir: &std::path::Path, version: &str) -> [PathBuf; 2] {
    [dir.join(version), dir.join("Versions").join(version)]
}

/// O `ClientAppSettings.json` da instalação padrão (a de `get_roblox_path`).
pub fn get_client_settings_file() -> Result<PathBuf, String> {
    let install = get_roblox_path()?;
    get_client_settings_file_in(&install)
}

/// Parte pura de `get_client_settings_file`: monta o caminho do
/// `ClientAppSettings.json` dentro de uma pasta base qualquer, em vez de sempre
/// resolver a build de produção. É o que deixa `patch_client_settings_for_launch`
/// (`commands/launch_shared.rs`) escrever no `ClientSettings` da versão que a
/// conta vai de fato abrir — `None` continua significando "a build padrão"
/// (é o caso do servidor HTTP local, que não tem conta no contexto).
/// Cria a pasta `ClientSettings` se faltar; o arquivo fica para o patch.
pub fn get_client_settings_file_in(base: &str) -> Result<PathBuf, String> {
    let folder = PathBuf::from(base).join("ClientSettings");
    if !folder.is_dir() {
        std::fs::create_dir_all(&folder).map_err(|e| format!("Failed to create ClientSettings: {}", e))?;
    }
    Ok(folder.join("ClientAppSettings.json"))
}

/// Versão do Windows para o resumo do "Reportar problema" (ideia 28), lida do
/// registro (`HKLM\...\Windows NT\CurrentVersion`) — a mesma leitura que o
/// isolamento já faz, sem API nova no binário.
pub fn os_version_label() -> String {
    const KEY: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
    let read = |name: &str| read_string_value(HKEY_LOCAL_MACHINE as _, KEY, name);
    format_windows_version(
        read("ProductName").as_deref(),
        read("DisplayVersion").as_deref(),
        read("CurrentBuild").as_deref(),
    )
}

/// Monta "Windows 11 Home (24H2, build 26200)". O `ProductName` do registro diz
/// "Windows 10" também no 11; a build (22000 ou mais) é o que separa os dois.
fn format_windows_version(product: Option<&str>, display: Option<&str>, build: Option<&str>) -> String {
    let build_number = build.and_then(|b| b.trim().parse::<u32>().ok());
    let mut name = product
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .unwrap_or("Windows")
        .to_string();
    if build_number.is_some_and(|b| b >= 22_000) && name.starts_with("Windows 10") {
        name = name.replacen("Windows 10", "Windows 11", 1);
    }
    let details: Vec<String> = [
        display.map(str::trim).filter(|d| !d.is_empty()).map(str::to_string),
        build_number.map(|b| format!("build {b}")),
    ]
    .into_iter()
    .flatten()
    .collect();
    if details.is_empty() {
        name
    } else {
        format!("{name} ({})", details.join(", "))
    }
}

#[cfg(test)]
mod os_version_label_tests {
    use super::*;

    #[test]
    fn windows_11_is_named_by_its_build_even_when_the_registry_says_10() {
        assert_eq!(
            format_windows_version(Some("Windows 10 Home Single Language"), Some("24H2"), Some("26200")),
            "Windows 11 Home Single Language (24H2, build 26200)"
        );
    }

    #[test]
    fn windows_10_stays_10() {
        assert_eq!(
            format_windows_version(Some("Windows 10 Pro"), Some("22H2"), Some("19045")),
            "Windows 10 Pro (22H2, build 19045)"
        );
    }

    #[test]
    fn missing_values_still_give_a_readable_label() {
        assert_eq!(format_windows_version(None, None, None), "Windows");
        assert_eq!(format_windows_version(Some(" "), None, Some("x")), "Windows");
        assert_eq!(format_windows_version(None, None, Some("22631")), "Windows (build 22631)");
    }

    #[test]
    fn the_label_of_this_machine_starts_with_windows() {
        assert!(os_version_label().starts_with("Windows"));
    }
}

#[cfg(test)]
mod client_settings_file_path_tests {
    use super::*;

    // Pasta temporária própria (sem dependência de `tempfile`), no mesmo
    // padrão usado pelos outros módulos de teste deste arquivo/crate. Nunca
    // chama `get_client_settings_file()`: essa resolve a instalação real do
    // Roblox e criaria pastas no disco do usuário.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!("ram4-clientsetfile-{}-{}-{}", tag, nanos, n));
            std::fs::create_dir_all(&dir).expect("temp dir");
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn get_client_settings_file_in_builds_the_path_inside_the_given_base() {
        let temp = TempDir::new("base");
        let base = temp.0.to_string_lossy().into_owned();

        let path = get_client_settings_file_in(&base).expect("path");

        assert_eq!(
            path,
            std::path::Path::new(&base)
                .join("ClientSettings")
                .join("ClientAppSettings.json")
        );
    }

    #[test]
    fn get_client_settings_file_in_gives_a_different_path_for_a_different_base() {
        let temp_a = TempDir::new("base-a");
        let temp_b = TempDir::new("base-b");
        let base_a = temp_a.0.to_string_lossy().into_owned();
        let base_b = temp_b.0.to_string_lossy().into_owned();

        let path_a = get_client_settings_file_in(&base_a).expect("path a");
        let path_b = get_client_settings_file_in(&base_b).expect("path b");

        assert_ne!(path_a, path_b);
    }
}

/// Pastas onde o launcher oficial e os bootstrappers de terceiros mais usados
/// guardam suas builds instaladas do Roblox. Bloxstrap, Fishstrap e Voidstrap
/// instalam o `RobloxPlayerBeta.exe` na própria pasta em vez de
/// `%LOCALAPPDATA%\Roblox`, então sem isso o app não os enxerga e o usuário
/// que só joga por um deles "não tem Roblox instalado".
///
/// A ordem importa: a instalação oficial (`Roblox`) vem sempre primeiro —
/// `get_roblox_path` para no primeiro diretório que tiver uma versão válida,
/// então a oficial ganha de qualquer bootstrapper de terceiros presente na
/// mesma máquina.
#[cfg(test)]
mod roblox_install_candidates_tests {
    use super::*;

    #[test]
    fn candidate_versions_dirs_puts_the_official_install_first() {
        let dirs = candidate_versions_dirs(r"C:\Users\alguem\AppData\Local", Some(r"C:\Users\alguem\AppData\Roaming"));
        let names: Vec<String> = dirs
            .iter()
            .map(|d| d.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            names,
            vec![
                r"C:\Users\alguem\AppData\Local\Roblox\Versions",
                r"C:\Users\alguem\AppData\Local\Bloxstrap\Versions",
                r"C:\Users\alguem\AppData\Local\Corestrap\Versions",
                r"C:\Users\alguem\AppData\Local\Fishstrap\Versions",
                r"C:\Users\alguem\AppData\Local\Voidstrap\RblxVersions",
                r"C:\Users\alguem\AppData\Local\Voidstrap\Versions",
                r"C:\Users\alguem\AppData\Roaming\Froststrap\Versions",
                r"C:\Users\alguem\AppData\Local\Froststrap\Versions",
            ]
        );
    }

    #[test]
    fn candidate_versions_dirs_joins_versions_under_each_launcher_root() {
        let dirs = candidate_versions_dirs(r"D:\Local", None);
        assert_eq!(dirs.len(), 7, "no %APPDATA%: the Roaming folder is left out");
        for dir in &dirs {
            assert!(dir.ends_with("Versions") || dir.ends_with("RblxVersions"));
            assert!(dir.starts_with(r"D:\Local"));
        }
    }

    #[test]
    fn candidate_versions_dirs_is_stable_for_an_empty_base() {
        // Nunca deveria acontecer (LOCALAPPDATA vazio), mas a função é pura e
        // não deve entrar em pânico nem mudar a ordem.
        let dirs = candidate_versions_dirs("", None);
        assert_eq!(dirs.len(), 7);
        assert_eq!(dirs[0], PathBuf::from("Roblox").join("Versions"));
        assert_eq!(dirs[4], PathBuf::from("Voidstrap").join("RblxVersions"));
        assert_eq!(dirs[6], PathBuf::from("Froststrap").join("Versions"));
    }
}

#[cfg(test)]
mod bootstrapper_source_tests {
    use super::*;

    fn local() -> PathBuf {
        PathBuf::from(r"C:\Users\alguem\AppData\Local")
    }

    fn roaming() -> PathBuf {
        PathBuf::from(r"C:\Users\alguem\AppData\Roaming")
    }

    #[test]
    fn the_official_source_uses_no_bootstrapper_folder() {
        for source in ["", "  ", "official", "Official"] {
            assert_eq!(bootstrapper_versions_dir(source, "", Some(&local()), Some(&roaming())), None, "{source:?}");
        }
    }

    /// Nenhuma pasta existe (caminhos de mentira): fica a primeira candidata de cada um.
    #[test]
    fn a_known_bootstrapper_maps_to_its_first_folder_in_any_case() {
        for (source, name, dir) in [
            ("Voidstrap", "Voidstrap", local().join("Voidstrap").join("RblxVersions")),
            ("froststrap", "Froststrap", roaming().join("Froststrap").join("Versions")),
            (" BLOXSTRAP ", "Bloxstrap", local().join("Bloxstrap").join("Versions")),
            ("corestrap", "Corestrap", local().join("Corestrap").join("Versions")),
            ("Fishstrap", "Fishstrap", local().join("Fishstrap").join("Versions")),
        ] {
            let (label, found) = bootstrapper_versions_dir(source, "", Some(&local()), Some(&roaming())).expect(source);
            assert_eq!(label, name);
            assert_eq!(found, dir, "{source}");
        }
    }

    #[test]
    fn a_custom_folder_is_taken_as_typed_and_needs_a_path() {
        let (label, dir) =
            bootstrapper_versions_dir("custom", r#" "D:\Strap\Versions" "#, Some(&local()), None).unwrap();
        assert_eq!(label, "Custom folder");
        assert_eq!(dir, PathBuf::from(r"D:\Strap\Versions"));
        assert_eq!(bootstrapper_versions_dir("Custom", "   ", Some(&local()), None), None);
    }

    #[test]
    fn an_unknown_name_or_a_missing_appdata_falls_back_to_the_official_build() {
        assert_eq!(bootstrapper_versions_dir("Robloxstrap", "", Some(&local()), Some(&roaming())), None);
        assert_eq!(bootstrapper_versions_dir("Voidstrap", "", None, Some(&roaming())), None);
        assert_eq!(bootstrapper_versions_dir("Froststrap", "", None, None), None);
        // Froststrap 2 vive no Roaming: sem %LOCALAPPDATA% ainda acha.
        assert_eq!(
            bootstrapper_versions_dir("Froststrap", "", None, Some(&roaming())).map(|(_, d)| d),
            Some(roaming().join("Froststrap").join("Versions"))
        );
    }

    /// Pastas falsas no temp, uma por bootstrapper, com a build onde cada um
    /// guarda de verdade (ideia 72): a pasta escolhida é a que tem a build.
    #[test]
    fn the_folder_with_a_build_wins_for_each_bootstrapper() {
        let base = std::env::temp_dir().join(format!(
            "multialt-straps-{}-{}",
            std::process::id(),
            std::time::UNIX_EPOCH.elapsed().map_or(0, |d| d.as_nanos())
        ));
        let local = base.join("Local");
        let roaming = base.join("Roaming");
        let build = |dir: &std::path::Path| {
            let folder = dir.join("version-0123456789abcdef");
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join("RobloxPlayerBeta.exe"), b"x").unwrap();
        };
        // Corestrap novo, Bloxstrap que nunca atualizou (pasta vazia ao lado).
        std::fs::create_dir_all(local.join("Bloxstrap").join("Versions")).unwrap();
        build(&local.join("Corestrap").join("Versions"));
        // Voidstrap: só RblxVersions.
        build(&local.join("Voidstrap").join("RblxVersions"));
        // Froststrap 2 no Roaming, o 1 velho e vazio no Local.
        std::fs::create_dir_all(local.join("Froststrap").join("Versions")).unwrap();
        build(&roaming.join("Froststrap").join("Versions"));

        let pick = |source: &str| bootstrapper_versions_dir(source, "", Some(&local), Some(&roaming)).unwrap().1;
        assert_eq!(pick("Bloxstrap"), local.join("Corestrap").join("Versions"), "Bloxstrap renamed");
        assert_eq!(pick("Corestrap"), local.join("Corestrap").join("Versions"));
        assert_eq!(pick("Voidstrap"), local.join("Voidstrap").join("RblxVersions"));
        assert_eq!(pick("Froststrap"), roaming.join("Froststrap").join("Versions"));

        // Sem build em lugar nenhum: a pasta que existe ganha da que não existe.
        std::fs::create_dir_all(local.join("Fishstrap").join("Versions")).unwrap();
        assert_eq!(pick("Fishstrap"), local.join("Fishstrap").join("Versions"));

        // E a busca da instalação (get_roblox_path) passa pelas mesmas pastas.
        let candidates = candidate_versions_dirs(&local.to_string_lossy(), Some(&roaming.to_string_lossy()));
        for dir in [
            local.join("Corestrap").join("Versions"),
            local.join("Voidstrap").join("RblxVersions"),
            roaming.join("Froststrap").join("Versions"),
        ] {
            assert!(candidates.contains(&dir), "{dir:?}");
            assert!(scan_versions_dir(&dir).is_some(), "{dir:?}");
        }
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn the_build_is_looked_up_in_the_folder_itself_and_under_versions() {
        let dir = PathBuf::from(r"D:\Voidstrap");
        assert_eq!(
            bootstrapper_build_candidates(&dir, "version-abc"),
            [dir.join("version-abc"), dir.join("Versions").join("version-abc")]
        );
    }
}

#[cfg(test)]
mod browser_tracker_tests {
    use super::*;

    #[test]
    fn generate_browser_tracker_id_is_digits_only_and_of_the_expected_length() {
        for _ in 0..50 {
            let id = generate_browser_tracker_id();
            assert!(
                id.chars().all(|c| c.is_ascii_digit()),
                "expected digits only, got {id}"
            );
            assert!(
                (11..=13).contains(&id.len()),
                "unexpected length {} for {id}",
                id.len()
            );
            // Both halves are built with a +100000 floor, so neither can be
            // shorter than six digits nor start with a zero.
            assert!(!id.starts_with('0'), "unexpected leading zero in {id}");
        }
    }

    #[test]
    fn generate_browser_tracker_id_varies_between_calls() {
        let mut seen = std::collections::HashSet::new();
        for _ in 0..25 {
            seen.insert(generate_browser_tracker_id());
        }
        assert!(seen.len() > 1, "tracker ids should not be constant");
    }
}

#[cfg(test)]
mod singleton_reservation_tests {
    use super::*;

    #[test]
    fn with_the_option_off_nothing_is_reserved() {
        assert_eq!(reservation_step(false, false, false), ReservationStep::Nothing);
        assert_eq!(reservation_step(false, false, true), ReservationStep::Nothing);
    }

    #[test]
    fn on_and_free_creates_on_and_taken_waits() {
        assert_eq!(reservation_step(true, false, false), ReservationStep::Create);
        // Um cliente ainda segura o Event (não deu para fechar): espera.
        assert_eq!(reservation_step(true, false, true), ReservationStep::Wait);
        assert_eq!(reservation_step(true, true, true), ReservationStep::Keep);
        assert_eq!(reservation_step(true, true, false), ReservationStep::Keep);
    }

    #[test]
    fn turning_it_off_releases_the_name() {
        assert_eq!(reservation_step(false, true, false), ReservationStep::Release);
        assert_eq!(reservation_step(false, true, true), ReservationStep::Release);
    }

    #[test]
    fn our_own_reservation_does_not_block_the_next_client() {
        assert!(event_blocks_next_client(true, false));
        assert!(!event_blocks_next_client(true, true));
        assert!(!event_blocks_next_client(false, false));
        assert!(!event_blocks_next_client(false, true));
    }

    /// Com o nome reservado por um Mutex, ninguém consegue criar um Event com
    /// ele — é o que faz o cliente não achar a "instância antiga". Usa um nome
    /// de teste: o de verdade nunca é tocado aqui.
    #[test]
    fn a_reserved_name_cannot_be_created_as_an_event() {
        use windows_sys::Win32::System::Threading::CreateEventW;
        let name = format!("RAMTest_reserved_singletonEvent_{}", std::process::id());
        let wide = encode_wide(&name);
        let reservation = unsafe { CreateMutexW(std::ptr::null(), 0, wide.as_ptr()) };
        assert!(!reservation.is_null());

        let event = unsafe { CreateEventW(std::ptr::null(), 1, 0, wide.as_ptr()) };
        assert!(event.is_null(), "an Event was created over the reserved name");
        // Um Mutex com esse nome não é um Event de cliente: `named_event_exists`
        // não pode lê-lo como instância antiga (senão o app pularia o launch).
        // Quem a nossa própria reserva não barra é garantido por
        // `event_blocks_next_client(_, reserved_by_us = true)`.
        assert!(
            !named_event_exists(&name),
            "a Mutex of the same name is not a blocking Event"
        );

        unsafe { CloseHandle(reservation) };
        let event = unsafe { CreateEventW(std::ptr::null(), 1, 0, wide.as_ptr()) };
        assert!(!event.is_null(), "after the release the name is free again");
        unsafe { CloseHandle(event) };
    }

    #[test]
    fn releasing_without_a_reservation_is_harmless() {
        release_singleton_reservation();
        assert!(!singleton_reservation_held());
    }

    /// O padrão do processo é desligado: só o launch, lendo
    /// `General.ReserveSingletonEvent`, liga.
    #[test]
    fn the_process_starts_with_the_reservation_off() {
        let source = include_str!("core.rs");
        assert!(source.contains("static RESERVE_SINGLETON_EVENT: AtomicBool = AtomicBool::new(false);"));
    }
}

#[cfg(test)]
mod multi_roblox_decision_tests {
    use super::*;

    // ---- Cenários de verdade (rodar à mão, sem Roblox aberto) ----------------
    //
    //   cargo test --all-features real_singleton_scenario -- --ignored --test-threads=1
    //
    // Reproduzem os tickets com processos de verdade segurando os nomes globais
    // do Roblox: o Real (mutex + Event, nenhum cliente) e o Fishtrap (cliente
    // aberto + outro programa segurando o Event). Mexem nos nomes reais, então
    // ficam fora do `cargo test` normal.

    const POWERSHELL: &str = r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe";

    struct Holder(std::process::Child);
    impl Drop for Holder {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    fn hold(exe: &std::path::Path, script: &str) -> Holder {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let child = std::process::Command::new(exe)
            .args(["-NoProfile", "-NonInteractive", "-Command", script])
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("spawn holder");
        Holder(child)
    }

    fn wait_until(mut ok: impl FnMut() -> bool) {
        for _ in 0..100 {
            if ok() {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        panic!("condition never became true");
    }

    fn assert_launch_goes_ahead(outcome: &MultiRobloxOutcome) {
        assert_eq!(
            held_event_response(outcome.clone(), false),
            Some(Ok(())),
            "the launch was refused: {outcome:?}"
        );
    }

    const HOLD_EVENT: &str = "$e = New-Object System.Threading.EventWaitHandle($false, 'AutoReset', 'ROBLOX_singletonEvent'); Start-Sleep -Seconds 60";

    #[test]
    #[ignore]
    fn real_singleton_scenario_third_party_program_holds_mutex_and_event_with_no_client() {
        assert!(find_roblox_pids_all().is_empty(), "close every Roblox client first");
        release_multi_roblox_handle();
        let _real = hold(
            std::path::Path::new(POWERSHELL),
            &format!("$m = New-Object System.Threading.Mutex($true, 'ROBLOX_singletonMutex'); {HOLD_EVENT}"),
        );
        wait_until(|| named_event_exists(ROBLOX_SINGLETON_EVENT));
        let outcome = enable_multi_roblox_checked().expect("checked");
        eprintln!("Real scenario -> {outcome:?}");
        assert_launch_goes_ahead(&outcome);
        release_multi_roblox_handle();
    }

    #[test]
    #[ignore]
    fn real_singleton_scenario_open_client_plus_another_program_holding_the_event() {
        assert!(find_roblox_pids_all().is_empty(), "close every Roblox client first");
        release_multi_roblox_handle();
        // "Cliente do Roblox": uma cópia do PowerShell com o nome do cliente,
        // que cria o Event como o cliente de verdade faz.
        let dir = std::env::temp_dir().join(format!("ram-fake-roblox-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let fake = dir.join("RobloxPlayerBeta.exe");
        std::fs::copy(POWERSHELL, &fake).expect("copy");
        let mut client = hold(&fake, HOLD_EVENT);
        wait_until(|| !find_roblox_pids_all().is_empty() && named_event_exists(ROBLOX_SINGLETON_EVENT));
        // "Fishtrap": outro programa segurando o mesmo Event.
        let _fishtrap = hold(std::path::Path::new(POWERSHELL), HOLD_EVENT);
        std::thread::sleep(Duration::from_secs(2));

        let outcome = enable_multi_roblox_checked().expect("checked");
        eprintln!("Fishtrap scenario -> {outcome:?}");
        assert_launch_goes_ahead(&outcome);
        assert!(
            matches!(client.0.try_wait(), Ok(None)),
            "the open client must still be running"
        );
        release_multi_roblox_handle();
        drop(_fishtrap);
        let _ = client.0.kill();
        let _ = client.0.wait();
        std::mem::forget(client);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[ignore]
    fn real_singleton_scenario_only_an_open_client() {
        assert!(find_roblox_pids_all().is_empty(), "close every Roblox client first");
        release_multi_roblox_handle();
        let dir = std::env::temp_dir().join(format!("ram-fake-roblox2-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let fake = dir.join("RobloxPlayerBeta.exe");
        std::fs::copy(POWERSHELL, &fake).expect("copy");
        let mut client = hold(&fake, HOLD_EVENT);
        wait_until(|| !find_roblox_pids_all().is_empty() && named_event_exists(ROBLOX_SINGLETON_EVENT));
        let outcome = enable_multi_roblox_checked().expect("checked");
        eprintln!("Open client scenario -> {outcome:?}");
        assert_launch_goes_ahead(&outcome);
        assert!(!named_event_exists(ROBLOX_SINGLETON_EVENT), "the client's Event should be closed");
        assert!(matches!(client.0.try_wait(), Ok(None)), "the open client must still be running");
        release_multi_roblox_handle();
        let _ = client.0.kill();
        let _ = client.0.wait();
        std::mem::forget(client);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// O Play do site não passa pelo launch do app. Cliente falso segurando o
    /// nome de verdade: a passada em segundo plano destrava e ele segue vivo.
    #[test]
    #[ignore]
    fn real_singleton_scenario_a_client_opened_by_the_browser_is_unlocked_in_the_background() {
        assert!(find_roblox_pids_all().is_empty(), "close every Roblox client first");
        let dir = std::env::temp_dir().join(format!("ram-fake-roblox3-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let fake = dir.join("RobloxPlayerBeta.exe");
        std::fs::copy(POWERSHELL, &fake).expect("copy");
        let mut client = hold(&fake, HOLD_EVENT);
        wait_until(|| !find_roblox_pids_all().is_empty() && named_event_exists(ROBLOX_SINGLETON_EVENT));
        let now = || chrono::Utc::now().timestamp_millis();

        // Ainda subindo: não mexe.
        assert_eq!(keep_roblox_clients_unlocked(now()), 0);
        assert!(named_event_exists(ROBLOX_SINGLETON_EVENT));

        std::thread::sleep(Duration::from_secs(6));
        assert!(keep_roblox_clients_unlocked(now()) >= 1, "the Event should be closed");
        assert!(!named_event_exists(ROBLOX_SINGLETON_EVENT));
        assert!(matches!(client.0.try_wait(), Ok(None)), "the open client must still be running");

        let _ = client.0.kill();
        let _ = client.0.wait();
        std::mem::forget(client);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn closed(n: usize) -> SingletonCloseReport {
        SingletonCloseReport { closed: n, unreachable: 0 }
    }

    #[test]
    fn the_background_pass_unlocks_an_open_client() {
        let mut guard = SingletonGuard::default();
        assert_eq!(guard.pass(1_000, false, || closed(1), || false), 1);
    }

    #[test]
    fn the_background_pass_leaves_a_client_that_is_still_starting() {
        let mut guard = SingletonGuard::default();
        let close = || -> SingletonCloseReport { panic!("must not close") };
        assert_eq!(guard.pass(1_000, true, close, || true), 0);
    }

    /// Outro programa segurando o nome: nada de varrer o sistema a cada 2 s.
    #[test]
    fn the_background_pass_backs_off_when_something_else_holds_the_event() {
        let mut guard = SingletonGuard::default();
        assert_eq!(guard.pass(1_000, false, || closed(0), || true), 0);
        let close = || -> SingletonCloseReport { panic!("must wait") };
        assert_eq!(guard.pass(1_000 + SINGLETON_GUARD_RETRY_MS - 1, false, close, || true), 0);
        assert_eq!(guard.pass(1_000 + SINGLETON_GUARD_RETRY_MS, false, || closed(1), || false), 1);
    }

    /// Relato do dono (28/09/2026): a principal aberta pelo site, uma leva de
    /// alts entrou (o app fechou o `ROBLOX_singletonEvent` da principal) e,
    /// depois de ele fechar essas alts, todo launch passou a dar "A Roblox
    /// client is already running" — sem evento nenhum para fechar, o app
    /// entendia "não dá", embora o próximo cliente fosse subir normal.
    #[test]
    fn with_a_client_open_and_the_event_already_gone_another_client_can_open() {
        assert!(can_open_another_client(0, true, false));
    }

    #[test]
    fn closing_an_event_now_lets_another_client_open() {
        assert!(can_open_another_client(1, true, true));
        assert!(can_open_another_client(2, true, false));
    }

    /// O Event existe e não foi fechado (acesso negado, por exemplo): o próximo
    /// cliente sinalizaria o antigo e desistiria.
    #[test]
    fn an_event_that_could_not_be_closed_still_blocks() {
        assert!(!can_open_another_client(0, true, true));
    }

    /// Sem cliente Roblox aberto, quem segura o mutex é outra coisa (RAM
    /// legado, outra ferramenta): segue o caminho antigo, com a mensagem dele.
    #[test]
    fn without_a_roblox_client_the_old_path_decides() {
        assert!(!can_open_another_client(0, false, false));
        assert!(!can_open_another_client(0, false, true));
    }

    // Regressão (ideia 33): com o mutex na nossa mão, o resultado do
    // fechamento do Event era ignorado e o launch seguia; sem o mutex, "fechei
    // algum" liberava mesmo com outro cliente ainda segurando o Event (o
    // processo dele não abriu — Roblox rodando como administrador). O cliente
    // novo sinalizaria o antigo, e o antigo fecharia.

    #[test]
    fn holding_the_mutex_does_not_launch_over_an_event_another_client_still_holds() {
        assert_eq!(
            multi_roblox_outcome(true, 0, true, true, 1),
            MultiRobloxOutcome::EventStillHeld { unreachable: 1 }
        );
        assert_eq!(
            multi_roblox_outcome(true, 2, true, true, 0),
            MultiRobloxOutcome::EventStillHeld { unreachable: 0 }
        );
    }

    #[test]
    fn closing_one_event_does_not_count_while_another_is_still_held() {
        assert_eq!(
            multi_roblox_outcome(false, 1, true, true, 1),
            MultiRobloxOutcome::EventStillHeld { unreachable: 1 }
        );
    }

    #[test]
    fn with_the_event_gone_the_launch_goes_ahead() {
        assert_eq!(multi_roblox_outcome(true, 0, true, false, 0), MultiRobloxOutcome::Enabled);
        assert_eq!(multi_roblox_outcome(true, 0, false, false, 0), MultiRobloxOutcome::Enabled);
        assert_eq!(multi_roblox_outcome(false, 1, true, false, 0), MultiRobloxOutcome::Enabled);
        assert_eq!(multi_roblox_outcome(false, 0, true, false, 0), MultiRobloxOutcome::Enabled);
    }

    #[test]
    fn without_a_roblox_client_the_old_answers_stay() {
        // Mutex nosso e nenhum cliente Roblox: o Event (se existir) não é de
        // cliente nenhum, o launch segue como antes.
        assert_eq!(multi_roblox_outcome(true, 0, false, true, 0), MultiRobloxOutcome::Enabled);
        // Mutex de outro e nenhum cliente: o caminho antigo (RAM legado...).
        assert_eq!(multi_roblox_outcome(false, 0, false, false, 0), MultiRobloxOutcome::Blocked);
        assert_eq!(multi_roblox_outcome(false, 0, false, true, 0), MultiRobloxOutcome::Blocked);
    }

    // Relato (ticket, 21/10/2026): com o programa "Real" aberto, todo launch
    // dava "Could not acquire the Roblox singleton mutex". O Real segura o
    // mutex para ter várias instâncias ele mesmo; com outro programa dono do
    // mutex e nenhum cliente aberto, o próximo cliente já sobe sem o modo
    // instância única — recusar era barrar um launch que funcionaria.



    // Tickets de 22/10/2026 (Fishtrap, Real): outro programa segura o
    // `ROBLOX_singletonEvent`. A mensagem diz qual.

    // Pedido do dono (23/10/2026): com outro programa cuidando da trava, entrar
    // assim mesmo e só avisar. Seguro porque nenhum cliente do Roblox segura
    // mais o Event (os handles deles já foram fechados): o sinal do cliente
    // novo não tem para quem ir, então nenhuma conta aberta é fechada.




    // ---- resolve_multi_roblox_outcome: só bloqueia se uma conta fecharia ----

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    /// Ticket do Real (23/10/2026, versão de teste): nenhum Roblox aberto, o
    /// Real com o mutex **e** o Event, nome não achado → "Could not acquire the
    /// Roblox singleton mutex". Sem cliente aberto não há conta para fechar.
    #[test]
    fn with_no_roblox_client_open_the_launch_always_goes_ahead() {
        use MultiRobloxOutcome::*;
        for event_blocks in [false, true] {
            for programs in [names(&[]), names(&["Real.exe"]), names(&["PID 77"])] {
                assert_eq!(
                    resolve_multi_roblox_outcome(Blocked, false, event_blocks, 0, &programs),
                    ProvidedByOtherProgram,
                    "event_blocks={event_blocks} programs={programs:?}"
                );
            }
        }
    }

    /// Ticket do Fishtrap: main aberta pelo Fishtrap, app fechou o handle do
    /// cliente, o Event continua (o Fishtrap segura). Entra — mesmo sem saber
    /// o nome de quem segura.
    #[test]
    fn with_every_client_unlocked_another_holder_never_blocks() {
        use MultiRobloxOutcome::*;
        assert_eq!(
            resolve_multi_roblox_outcome(EventStillHeld { unreachable: 0 }, true, true, 0, &[]),
            EnabledDespiteProgram { programs: "another program".into() }
        );
        assert_eq!(
            resolve_multi_roblox_outcome(
                EventStillHeld { unreachable: 0 },
                true,
                true,
                0,
                &names(&["Fishtrap.exe"])
            ),
            EnabledDespiteProgram { programs: "Fishtrap.exe".into() }
        );
        assert_eq!(
            resolve_multi_roblox_outcome(Blocked, true, true, 0, &names(&["PID 9"])),
            EnabledDespiteProgram { programs: "PID 9".into() }
        );
        // Event sumiu: entra normal.
        assert_eq!(resolve_multi_roblox_outcome(Blocked, true, false, 0, &[]), Enabled);
    }

    /// Os únicos casos que param: abrir fecharia uma conta aberta.
    #[test]
    fn the_launch_stops_only_when_an_open_account_would_close() {
        use MultiRobloxOutcome::*;
        // Cliente do Roblox como administrador ainda segura o Event.
        assert_eq!(
            resolve_multi_roblox_outcome(EventStillHeld { unreachable: 1 }, true, true, 1, &[]),
            EventStillHeld { unreachable: 1 }
        );
        // Quem segura parece um cliente renomeado.
        assert_eq!(
            resolve_multi_roblox_outcome(Blocked, true, true, 0, &names(&["RobloxCopy.exe"])),
            EventHeldByProgram { programs: "RobloxCopy.exe".into() }
        );
        // RAM legado segurando o mutex, nenhum cliente: entra como com qualquer
        // outro programa (antes era barrado).
        assert_eq!(resolve_multi_roblox_outcome(Blocked, false, false, 0, &[]), ProvidedByOtherProgram);
        // O que já entrava continua entrando.
        assert_eq!(resolve_multi_roblox_outcome(Enabled, true, true, 0, &[]), Enabled);
    }

    #[test]
    fn a_launch_that_would_close_a_window_asks_instead_of_failing() {
        use MultiRobloxOutcome::*;
        assert_eq!(launch_anyway_question(&EventStillHeld { unreachable: 1 }).map(|q| q.kind), Some("admin".into()));
        let program = launch_anyway_question(&EventHeldByProgram { programs: "RobloxCopy.exe".into() }).unwrap();
        assert_eq!((program.kind.as_str(), program.programs.as_str()), ("program", "RobloxCopy.exe"));
        for fine in [Enabled, ProvidedByOtherProgram, Blocked, EnabledDespiteProgram { programs: "x".into() }] {
            assert_eq!(launch_anyway_question(&fine), None, "{fine:?}");
        }
    }

    #[test]
    fn going_ahead_despite_another_program_never_closes_anything() {
        let outcome = MultiRobloxOutcome::EnabledDespiteProgram { programs: "Real.exe".into() };
        for auto_close in [false, true] {
            assert_eq!(held_event_response(outcome.clone(), auto_close), Some(Ok(())));
        }
        assert!(multi_roblox_notice(&outcome).is_some_and(|n| n.ends_with("Real.exe")));
        assert_eq!(multi_roblox_notice(&MultiRobloxOutcome::Enabled), None);
    }

    #[test]
    fn a_lock_held_by_a_program_never_kills_roblox_clients() {
        // Fechar os clientes não solta a trava de outro programa: nem com o
        // opt-in ligado o launch mata alguém, só explica.
        let outcome = MultiRobloxOutcome::EventHeldByProgram { programs: "Real.exe".into() };
        for auto_close in [false, true] {
            let response = held_event_response(outcome.clone(), auto_close);
            let Some(Err(message)) = response else { panic!("expected an error") };
            assert!(message.starts_with(MULTI_ROBLOX_EVENT_HELD_BY_PROGRAM), "{message}");
            assert!(message.ends_with("Real.exe"), "{message}");
        }
    }

    #[test]
    fn a_mutex_held_by_another_program_never_closes_anything() {
        // Nem com o opt-in de fechar clientes ligado: segue direto.
        for auto_close in [false, true] {
            assert_eq!(
                held_event_response(MultiRobloxOutcome::ProvidedByOtherProgram, auto_close),
                Some(Ok(()))
            );
        }
    }

    #[test]
    fn the_message_says_why_when_a_client_could_not_be_opened() {
        assert_eq!(event_still_held_message(0), MULTI_ROBLOX_EVENT_HELD);
        assert_eq!(event_still_held_message(1), MULTI_ROBLOX_EVENT_HELD_ADMIN);
        assert!(MULTI_ROBLOX_EVENT_HELD_ADMIN.contains("administrator"));
        for message in [MULTI_ROBLOX_EVENT_HELD, MULTI_ROBLOX_EVENT_HELD_ADMIN] {
            assert!(message.contains("skipped"), "{message}");
        }
    }

    /// O Event preso só vira matança com a opção opt-in ligada; desligada, o
    /// launch para com a mensagem — nada é fechado.
    #[test]
    fn a_held_event_only_kills_with_the_opt_in_setting() {
        assert_eq!(
            held_event_response(MultiRobloxOutcome::EventStillHeld { unreachable: 1 }, false),
            Some(Err(MULTI_ROBLOX_EVENT_HELD_ADMIN.to_string()))
        );
        assert_eq!(
            held_event_response(MultiRobloxOutcome::EventStillHeld { unreachable: 0 }, true),
            None,
            "com AutoCloseRobloxForMultiRbx ligado segue o caminho antigo (o do opt-in)"
        );
        assert_eq!(held_event_response(MultiRobloxOutcome::Enabled, false), Some(Ok(())));
        assert_eq!(held_event_response(MultiRobloxOutcome::Blocked, false), None);
    }

    #[test]
    fn a_client_younger_than_five_seconds_is_waited_for() {
        let now = 1_000_000;
        assert_eq!(singleton_close_wait(now, &[]), Duration::ZERO);
        assert_eq!(singleton_close_wait(now, &[None]), Duration::ZERO);
        assert_eq!(singleton_close_wait(now, &[Some(now - 10_000)]), Duration::ZERO);
        assert_eq!(
            singleton_close_wait(now, &[Some(now - 10_000), Some(now - 1_500)]),
            Duration::from_millis(3_500)
        );
        // Relógio estranho (criado "no futuro") nunca espera mais que o teto.
        assert_eq!(singleton_close_wait(now, &[Some(now + 60_000)]), YOUNG_CLIENT_GRACE);
    }
}

// Contrato do lote B02 (docs/gpl-rewrite/specs/B02-launch-multiroblox-tracking.md, §13.1).
#[cfg(test)]
#[path = "__contract__/b02_multi_roblox_contract_tests.rs"]
mod b02_multi_roblox_contract_tests;
