
use std::time::Instant;

/// A velocidade que o app quer para um cliente.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) enum ClientSpeed {
    /// Prioridade normal, sem economia de energia, sem teto de CPU.
    Full,
    /// A política de fundo (`background_process_policy`): roda normal, só a
    /// memória cede.
    Background,
}

/// O cliente em uso depois desta olhada. `foreground`: o PID dono da janela em
/// primeiro plano; `ours`: os clientes que o app abriu.
///
/// Janela de fora (Discord, o próprio app, um cliente aberto pelo site) não
/// troca o cliente em uso: o último nosso continua sendo ele, enquanto existir.
fn next_active_pid(
    previous: Option<u32>,
    foreground: Option<u32>,
    ours: &std::collections::HashSet<u32>,
) -> Option<u32> {
    if let Some(pid) = foreground.filter(|pid| ours.contains(pid)) {
        return Some(pid);
    }
    previous.filter(|pid| ours.contains(pid))
}

/// A política dos clientes de fundo: a mesma velocidade da janela em uso
/// (prioridade normal, sem EcoQoS, timer do Windows intacto) — só a prioridade
/// de memória baixa, para o Windows tirar deles primeiro quando faltar RAM.
/// Vale mesmo com a política do perfil ligada: desacelerar o fundo atrasa o
/// jogo, e o servidor vê a conta "teleportar" quando ela volta.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn background_process_policy(_launch: &WindowsProcessPolicy) -> WindowsProcessPolicy {
    WindowsProcessPolicy {
        memory_priority: WindowsMemoryPriority::Low,
        ..full_speed_process_policy()
    }
}

/// A janela em uso: prioridade normal, economia de energia devolvida ao
/// Windows e memória normal — mesmo que o perfil peça `BackgroundMode`.
pub(crate) fn full_speed_process_policy() -> WindowsProcessPolicy {
    WindowsProcessPolicy {
        enabled: true,
        delay_ms: 0,
        // tudo no normal: sem modo de fundo, sem EcoQoS, timer como o cliente pedir
        priority_class: WindowsPriorityClass::Normal, memory_priority: WindowsMemoryPriority::Normal,
        background_mode: false, eco_qos: false, ignore_timer_resolution: false,
    }
}

/// O estado a devolver quando a opção desliga ou o app fecha: o que o launch
/// deu. Política do perfil se ligada, senão a toda velocidade; o teto do Job
/// volta se o perfil o tiver.
fn release_targets(launch: &WindowsOptimizationProfile) -> (WindowsProcessPolicy, Option<Option<u32>>) {
    let process = if launch.process.enabled {
        WindowsProcessPolicy {
            delay_ms: 0,
            ..launch.process.clone()
        }
    } else {
        full_speed_process_policy()
    };
    let cap = launch
        .experimental
        .enable_job_cpu_limit
        .then_some(Some(launch.experimental.job_cpu_limit_percent));
    (process, cap)
}

/// O perfil que o launch aplica quando a opção está ligada: a prioridade fica
/// com o laço (o cliente novo está na carência, a toda velocidade); o Job
/// (teto de CPU e de memória) continua sendo criado no launch.
pub(crate) fn launch_profile_under_focus_follow(
    profile: WindowsOptimizationProfile,
    follow_focus: bool,
) -> WindowsOptimizationProfile {
    let mut adjusted = profile;
    if follow_focus {
        // a prioridade passa a ser do laço; o resto do perfil fica igual
        adjusted.process.enabled = false;
    }
    adjusted
}

/// Build grátis: a opção é PRO e conta como desligada, com o que estiver
/// gravado (a chave nem é lida). Sem pergunta à licença: não há o que ligar.
pub(crate) fn focus_follow_enabled(_settings: &SettingsStore) -> bool {
    false
}

#[derive(Default)]
struct FocusFollowState {
    /// O laço já está valendo (a primeira olhada depois de ligar já passou).
    running: bool,
    active: Option<u32>,
    /// Até quando cada cliente está na carência.
    grace_until: HashMap<u32, Instant>,
    /// A última velocidade aplicada em cada cliente.
    applied: HashMap<u32, ClientSpeed>,
    /// O perfil com que cada cliente abriu (o launch avisa).
    launch_profiles: HashMap<u32, LaunchClientProfile>,
    /// O perfil com que a conta abriu da última vez: o cliente que o instalador
    /// do Roblox reabre (PID novo) volta a ele em vez de ficar sem teto.
    account_launch_profiles: HashMap<i64, LaunchClientProfile>,
    /// O arquivo dos perfis das contas já foi lido (uma vez por execução).
    account_profiles_loaded: bool,
}

const LAUNCH_PROFILES_FILE_NAME: &str = "RAMLaunchProfiles.json";

fn launch_profiles_path() -> std::path::PathBuf {
    crate::data::settings::get_runtime_data_dir().join(LAUNCH_PROFILES_FILE_NAME)
}

fn profile_to_text(profile: LaunchClientProfile) -> &'static str {
    match profile {
        LaunchClientProfile::Normal => "normal",
        LaunchClientProfile::BottingPlayer => "player",
        LaunchClientProfile::BottingBot => "bot",
    }
}

fn profile_from_text(text: &str) -> Option<LaunchClientProfile> {
    match text {
        "normal" => Some(LaunchClientProfile::Normal),
        "player" => Some(LaunchClientProfile::BottingPlayer),
        "bot" => Some(LaunchClientProfile::BottingBot),
        _ => None,
    }
}

/// Lê o arquivo; arquivo ausente, quebrado ou com valor desconhecido nunca
/// falha: o que não der para ler fica de fora (a conta cai no Normal).
fn read_launch_profiles(path: &std::path::Path) -> HashMap<i64, LaunchClientProfile> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return HashMap::new();
    };
    let Ok(raw) = serde_json::from_str::<HashMap<String, String>>(&text) else {
        return HashMap::new();
    };
    raw.into_iter()
        .filter_map(|(id, p)| Some((id.parse::<i64>().ok()?, profile_from_text(&p)?)))
        .collect()
}

/// Grava por arquivo temporário + troca atômica; falha de disco é ignorada
/// (o perfil continua na memória, e o launch nunca para por isso).
fn write_launch_profiles(path: &std::path::Path, map: &HashMap<i64, LaunchClientProfile>) {
    let raw: std::collections::BTreeMap<String, &str> =
        map.iter().map(|(id, p)| (id.to_string(), profile_to_text(*p))).collect();
    let Ok(text) = serde_json::to_string(&raw) else {
        return;
    };
    let tmp = path.with_extension("json.tmp");
    if std::fs::write(&tmp, text).is_ok() {
        let _ = crate::data::versions::atomic_replace_io(&tmp, path);
    }
}

/// Completa a memória com o que estava no disco (o que já está na memória vale mais).
fn ensure_account_profiles_loaded(state: &mut FocusFollowState) {
    if state.account_profiles_loaded {
        return;
    }
    state.account_profiles_loaded = true;
    for (id, profile) in read_launch_profiles(&launch_profiles_path()) {
        state.account_launch_profiles.entry(id).or_insert(profile);
    }
}

static FOCUS_FOLLOW: LazyLock<Mutex<FocusFollowState>> =
    LazyLock::new(|| Mutex::new(FocusFollowState::default()));

fn focus_follow_state() -> std::sync::MutexGuard<'static, FocusFollowState> {
    FOCUS_FOLLOW.lock().unwrap_or_else(|e| e.into_inner())
}

/// O launch avisa com que perfil (já resolvido) o cliente abriu — é dele que
/// sai a política de fundo e o estado a devolver.
pub(crate) fn remember_launch_profile(pid: u32, profile: LaunchClientProfile) {
    focus_follow_state().launch_profiles.insert(pid, profile);
}

/// O perfil pedido no último launch da conta (antes de `effective_launch_profile`).
pub(crate) fn remember_account_launch_profile(user_id: i64, profile: LaunchClientProfile) {
    let mut state = focus_follow_state();
    ensure_account_profiles_loaded(&mut state);
    if state.account_launch_profiles.insert(user_id, profile) != Some(profile) {
        write_launch_profiles(&launch_profiles_path(), &state.account_launch_profiles);
    }
}

/// O perfil guardado da conta, se ela já abriu um cliente por aqui.
pub(crate) fn account_launch_profile(user_id: i64) -> Option<LaunchClientProfile> {
    let mut state = focus_follow_state();
    ensure_account_profiles_loaded(&mut state);
    state.account_launch_profiles.get(&user_id).copied()
}

/// Conta apagada: o perfil guardado dela sai da memória e do arquivo.
pub(crate) fn forget_account_launch_profiles(user_ids: &[i64]) {
    let mut state = focus_follow_state();
    ensure_account_profiles_loaded(&mut state);
    let mut changed = false;
    for id in user_ids {
        changed |= state.account_launch_profiles.remove(id).is_some();
    }
    if changed {
        write_launch_profiles(&launch_profiles_path(), &state.account_launch_profiles);
    }
}

/// Simula o app fechado e reaberto: a memória some, só o que foi para o disco volta.
#[cfg(test)]
pub(crate) fn simulate_app_restart_for_launch_profiles() {
    let mut state = focus_follow_state();
    state.account_launch_profiles.clear();
    state.account_profiles_loaded = false;
}

/// O perfil que o launch registrou para este PID (para os testes).
#[cfg(test)]
pub(crate) fn launch_profile_of(pid: u32) -> Option<LaunchClientProfile> {
    focus_follow_state().launch_profiles.get(&pid).copied()
}

/// O launch acabou de mexer no processo (criou o Job com teto): a próxima
/// olhada reaplica a velocidade desejada em vez de confiar na última.
pub fn focus_follow_forget_applied(pid: u32) {
    focus_follow_state().applied.remove(&pid);
}

/// Os clientes que o app abriu: rastreados e não adotados.
fn launched_client_pids() -> std::collections::HashSet<u32> {
    tracker()
        .get_all()
        .into_iter()
        .filter(|p| !p.adopted)
        .map(|p| p.pid)
        .collect()
}

fn launch_optimization_for(
    settings: &SettingsStore,
    state: &FocusFollowState,
    pid: u32,
) -> WindowsOptimizationProfile {
    let profile = state
        .launch_profiles
        .get(&pid)
        .copied()
        .unwrap_or(LaunchClientProfile::Normal);
    load_optimization_profile(settings, profile)
}

/// A política que o laço grava, sem apagar o modo de eficiência que o controle
/// de CPU (commands/cpu_control.rs) ligou no cliente: a troca ao vivo sempre
/// grava a máscara de power throttling, e sem isto cada troca de janela o
/// desligaria por baixo do controle.
fn policy_keeping_cpu_control_eco(process: &WindowsProcessPolicy, cpu_control_eco: bool) -> WindowsProcessPolicy {
    WindowsProcessPolicy {
        eco_qos: process.eco_qos || cpu_control_eco,
        ..process.clone()
    }
}

/// A máscara de power throttling que o launch deu a este cliente: é para ela
/// que o modo de eficiência do controle de CPU volta quando desliga. Com a
/// otimização que segue o foco ligada, o laço manda na política e as duas
/// velocidades dele têm a máscara vazia.
pub(crate) fn launch_power_throttling_mask(settings: &SettingsStore, pid: u32) -> u32 {
    if focus_follow_enabled(settings) {
        return 0;
    }
    let state = focus_follow_state();
    let launch = launch_optimization_for(settings, &state, pid);
    if launch.process.enabled {
        power_throttling_mask(&launch.process)
    } else {
        0
    }
}

/// Aplica uma velocidade num cliente. O PID é conferido antes (o Windows
/// reaproveita PIDs: nunca mexer num processo que não é mais o Roblox).
fn apply_client_speed(
    pid: u32,
    process: &WindowsProcessPolicy,
    cap: Option<Option<u32>>,
    alive: &std::collections::HashSet<u32>,
) {
    if !alive.contains(&pid) {
        return;
    }
    let process = &policy_keeping_cpu_control_eco(process, crate::cpu_control_owns_eco(pid));
    if let Err(err) = apply_process_policy_live(pid, process) {
        eprintln!("[focus] PID {pid}: {err}");
    }
    // O controle de CPU da Session (PRO) manda no CPU do Job deste cliente:
    // devolver o teto do perfil por cima desfaria a escolha da pessoa.
    if let Some(cap) = cap.filter(|_| !crate::cpu_control_owns_job(pid)) {
        if let Err(err) = set_job_cpu_cap(pid, cap) {
            eprintln!("[focus] PID {pid}: {err}");
        }
    }
}

/// O teto de CPU do Job que o launch deu a este cliente (perfil com "Enable
/// job CPU limit"), em %: é para ele que o controle de CPU da Session devolve
/// o cliente quando a pessoa volta ao normal. `None` = o perfil não tinha teto.
pub(crate) fn launch_job_cpu_cap_percent(settings: &SettingsStore, pid: u32) -> Option<u32> {
    let state = focus_follow_state();
    let launch = launch_optimization_for(settings, &state, pid);
    launch
        .experimental
        .enable_job_cpu_limit
        .then_some(launch.experimental.job_cpu_limit_percent)
}

/// Devolve todo cliente que o laço mexeu ao estado do launch e para.
/// Devolve quantos clientes foram de fato mexidos: quem já está a toda
/// velocidade e sem teto do perfil já está no estado do launch e não é tocado;
/// entre um cliente mexido e o próximo há uma pausa curta (ao fechar o app, as
/// mudanças não chegam a todos os clientes de uma vez).
fn release_locked(settings: &SettingsStore, state: &mut FocusFollowState) -> usize {
    let mut touched = 0;
    if !state.applied.is_empty() {
        let alive: std::collections::HashSet<u32> = get_roblox_pids().into_iter().collect();
        let pids: Vec<u32> = state.applied.keys().copied().collect();
        for pid in pids {
            let (process, cap) = release_targets(&launch_optimization_for(settings, state, pid));
            if release_is_a_no_op(state.applied.get(&pid).copied(), &process, cap) {
                continue;
            }
            if touched > 0 {
                crate::exit_release_pause();
            }
            apply_client_speed(pid, &process, cap, &alive);
            touched += 1;
        }
    }
    state.running = false;
    state.applied.clear();
    state.grace_until.clear();
    touched
}

/// O cliente já está no que a devolução aplicaria? (a toda velocidade, com a
/// política que o launch deu e sem teto de Job para devolver)
fn release_is_a_no_op(
    applied: Option<ClientSpeed>,
    process: &WindowsProcessPolicy,
    cap: Option<Option<u32>>,
) -> bool {
    applied == Some(ClientSpeed::Full) && cap.is_none() && *process == full_speed_process_policy()
}

/// Uma olhada: chamada a cada segundo pelo laço de `commands/focus_follow.rs`.
/// Serve à otimização que segue o foco e ao volume ao vivo (`live_audio.rs`),
/// que dividem o "cliente em uso".
pub fn focus_follow_tick(settings: &SettingsStore) {
    let follow = focus_follow_enabled(settings);
    let mute = mute_background_enabled(settings);
    let ours = launched_client_pids();

    let active = {
        let mut state = focus_follow_state();
        // Cliente que saiu do rastreamento: esquece (o PID pode voltar a outro
        // processo).
        state.applied.retain(|pid, _| ours.contains(pid));
        state.grace_until.retain(|pid, _| ours.contains(pid));
        state.launch_profiles.retain(|pid, _| ours.contains(pid));

        state.active = if follow || mute {
            let foreground = window_pid(unsafe { GetForegroundWindow() });
            next_active_pid(state.active, foreground, &ours)
        } else {
            None
        };

        // Build grátis: nenhum cliente vai para o fundo; só a devolução fica.
        #[cfg(not(test))]
        if state.running || !state.applied.is_empty() {
            release_locked(settings, &mut state);
        }
        state.active
    };

    live_audio_tick(mute, &ours, active);
}

/// Ao fechar o app: devolve os clientes ao estado do launch e desmuta o que o
/// app mutou.
pub fn release_focus_follow(settings: &SettingsStore) -> (usize, usize) {
    let followed = {
        let mut state = focus_follow_state();
        release_locked(settings, &mut state)
    };
    (followed, release_live_audio())
}

#[cfg(test)]
mod focus_follow_tests {
    use super::*;
    use std::collections::HashSet;

    fn set(pids: &[u32]) -> HashSet<u32> {
        pids.iter().copied().collect()
    }

    #[test]
    fn the_saved_launch_profiles_round_trip_and_a_broken_file_reads_empty() {
        let dir = std::env::temp_dir().join(format!("ram-lp-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("profiles.json");
        let map = HashMap::from([(1, LaunchClientProfile::BottingBot), (2, LaunchClientProfile::BottingPlayer)]);
        write_launch_profiles(&path, &map);
        assert_eq!(read_launch_profiles(&path), map);
        std::fs::write(&path, "{ not json").unwrap();
        assert!(read_launch_profiles(&path).is_empty());
        std::fs::write(&path, r#"{"7":"bot","8":"weird","x":"bot"}"#).unwrap();
        assert_eq!(read_launch_profiles(&path), HashMap::from([(7, LaunchClientProfile::BottingBot)]));
        assert!(read_launch_profiles(&dir.join("missing.json")).is_empty());
    }

    // ── cliente em uso ─────────────────────────────────────────────────────

    #[test]
    fn the_focused_launched_client_becomes_the_active_one() {
        assert_eq!(next_active_pid(None, Some(20), &set(&[10, 20])), Some(20));
        assert_eq!(next_active_pid(Some(10), Some(20), &set(&[10, 20])), Some(20));
    }

    #[test]
    fn focusing_another_app_keeps_the_last_client_in_use() {
        // Alt-tab para o Discord (PID 999, não é nosso): o jogo que o usuário
        // acabou de deixar continua a toda velocidade.
        assert_eq!(next_active_pid(Some(10), Some(999), &set(&[10, 20])), Some(10));
        assert_eq!(next_active_pid(Some(10), None, &set(&[10, 20])), Some(10));
    }

    #[test]
    fn a_client_opened_from_the_website_is_never_the_active_one() {
        // O cliente adotado não entra em `ours`: focá-lo não promove nada — e
        // ele próprio nunca recebe política (não está em `ours`).
        assert_eq!(next_active_pid(None, Some(77), &set(&[10, 20])), None);
    }

    #[test]
    fn the_active_client_is_dropped_when_it_closes() {
        assert_eq!(next_active_pid(Some(10), Some(999), &set(&[20])), None);
    }

    // ── velocidade desejada ────────────────────────────────────────────────





    // ── plano de mudanças ──────────────────────────────────────────────────



    // ── políticas ──────────────────────────────────────────────────────────

    /// A janela de fundo ficava abaixo do normal, com EcoQoS e o timer grosso:
    /// o jogo atrasava, e ao voltar para ela o personagem "teleportava" (o
    /// cliente mandava ao servidor o atraso acumulado — teste do dono,
    /// 11/10/2026). Agora o fundo roda normal; só a memória cede.
    #[test]
    fn the_background_never_slows_the_game_down() {
        let heavy = WindowsProcessPolicy {
            enabled: true,
            delay_ms: 1500,
            priority_class: WindowsPriorityClass::Idle,
            background_mode: true,
            eco_qos: true,
            ignore_timer_resolution: true,
            memory_priority: WindowsMemoryPriority::VeryLow,
        };
        for launch in [WindowsProcessPolicy::default(), heavy] {
            let bg = background_process_policy(&launch);
            assert!(bg.enabled);
            assert_eq!(bg.priority_class, WindowsPriorityClass::Normal);
            assert!(!bg.background_mode);
            assert!(!bg.eco_qos);
            assert!(!bg.ignore_timer_resolution);
            assert_eq!(bg.memory_priority, WindowsMemoryPriority::Low);
            // Sem espera: a troca de janela tem que ser imediata.
            assert_eq!(bg.delay_ms, 0);
        }
    }


    #[test]
    fn full_speed_ignores_background_mode_and_eco_qos() {
        let full = full_speed_process_policy();
        assert_eq!(full.priority_class, WindowsPriorityClass::Normal);
        assert!(!full.background_mode);
        assert!(!full.eco_qos);
        assert!(!full.ignore_timer_resolution);
        assert_eq!(full.memory_priority, WindowsMemoryPriority::Normal);
    }


    #[test]
    fn turning_the_option_off_gives_each_client_back_what_the_launch_gave() {
        let mut profile = WindowsOptimizationProfile::default();
        let (process, cap) = release_targets(&profile);
        assert_eq!(process.priority_class, WindowsPriorityClass::Normal);
        assert!(!process.eco_qos);
        assert_eq!(cap, None);

        profile.process.enabled = true;
        profile.process.priority_class = WindowsPriorityClass::BelowNormal;
        profile.experimental.enable_job_cpu_limit = true;
        profile.experimental.job_cpu_limit_percent = 20;
        let (process, cap) = release_targets(&profile);
        assert_eq!(process.priority_class, WindowsPriorityClass::BelowNormal);
        assert_eq!(cap, Some(Some(20)));
    }

    #[test]
    fn with_the_option_on_the_launch_leaves_the_priority_to_the_loop_but_keeps_the_job() {
        let mut profile = WindowsOptimizationProfile::default();
        profile.process.enabled = true;
        profile.experimental.enable_job_memory_limit = true;

        let under = launch_profile_under_focus_follow(profile.clone(), true);
        assert!(!under.process.enabled);
        assert!(under.experimental.enable_job_memory_limit);

        let off = launch_profile_under_focus_follow(profile, false);
        assert!(off.process.enabled);
    }

    /// O laço do foco não apaga o modo de eficiência do controle de CPU, e sem
    /// ele grava a política como sempre.
    #[test]
    fn the_loop_keeps_the_efficiency_mode_the_cpu_control_turned_on() {
        let full = full_speed_process_policy();
        assert!(policy_keeping_cpu_control_eco(&full, true).eco_qos);
        assert_eq!(policy_keeping_cpu_control_eco(&full, false), full);
        let kept = policy_keeping_cpu_control_eco(&full, true);
        assert!(!kept.ignore_timer_resolution && kept.priority_class == WindowsPriorityClass::Normal);
    }

    #[test]
    fn the_option_is_off_by_default() {
        let path = std::env::temp_dir().join(format!(
            "ram4-focus-follow-{}-{}.ini",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let settings = SettingsStore::new(path.clone());
        crate::license::set_test_pro(Some(true));
        assert!(!focus_follow_enabled(&settings));
        settings.set("Optimization", "FollowFocus", "true").unwrap();
        assert_eq!(focus_follow_enabled(&settings), crate::license::PRO_BUILD);
        // Licença vencida (ou build grátis): desligada, com a opção gravada.
        crate::license::set_test_pro(Some(false));
        assert!(!focus_follow_enabled(&settings));
        assert!(settings.get_bool("Optimization", "FollowFocus"));
        crate::license::set_test_pro(None);
        let _ = std::fs::remove_file(&path);
    }
}

/// Auditoria de 19/11/2026, A-06: mandar os clientes para o fundo é PRO e o
/// código que faz isso só compila com o `pro`. Pelo fonte, nas duas builds.
#[cfg(test)]
mod focus_follow_free_build_tests {
}

// Suspeito de 14/12/2026 (relato: ao fechar o MultiAlt, às vezes duas de seis
// contas saem, e são contas diferentes a cada vez): a rajada de devoluções que
// o app faz na saída em todos os clientes que ele mexeu. Aqui, seis clientes de
// mentira (este binário de teste copiado como `RobloxPlayerBeta.exe`, cada um
// com uma janela escondida) recebem prioridade baixa, afinidade reduzida, modo
// eco, Job com peso e janela sem moldura; depois roda a devolução da saída com
// as funções de produção. Sem o Roblox real. Não prova nada sobre o
// anti-adulteração do Roblox: só que nenhuma devolução falha, mata ou
// atropela, e que a rajada agora é uma por vez e pula quem já está normal.
#[cfg(test)]
mod exit_release_burst_tests {
    use super::*;
    use crate::{
        CoreChoice, CoreMasks, CpuClient, CpuControl, CpuControlMonitor, CpuNotice, CpuOptions, CpuOs, WindowsCpuOs,
        CPU_STARTUP_GRACE_MS,
    };
    use std::process::{Child, Command, Stdio};
    use std::time::Duration;
    use windows_sys::Win32::System::Threading::{
        GetPriorityClass, OpenProcess, NORMAL_PRIORITY_CLASS, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DispatchMessageW, GetWindowLongW, PeekMessageW, TranslateMessage, GWL_STYLE, MSG,
        PM_REMOVE, WS_CAPTION, WS_OVERLAPPEDWINDOW,
    };

    const OUT_ENV: &str = "RAM_FAKE_WINDOW_OUT";
    const CLIENTS: usize = 6;

    /// O corpo do cliente de mentira: uma janela escondida e o laço de
    /// mensagens (sem ele, o `SetWindowPos` de outro processo travaria).
    #[test]
    fn fake_client_with_hidden_window() {
        let Ok(out) = std::env::var(OUT_ENV) else { return };
        let class = encode_wide("STATIC");
        let title = encode_wide("fake client");
        // SAFETY: classe do sistema; sem `WS_VISIBLE`, a janela nunca aparece.
        let hwnd = unsafe {
            CreateWindowExW(
                0, class.as_ptr(), title.as_ptr(), WS_OVERLAPPEDWINDOW, 0, 0, 300, 200,
                std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null(),
            )
        };
        assert!(!hwnd.is_null());
        std::fs::write(&out, (hwnd as isize).to_string()).unwrap();
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(90) {
            // SAFETY: laço de mensagens padrão da thread que criou a janela.
            unsafe {
                let mut msg: MSG = std::mem::zeroed();
                while PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        std::process::exit(0);
    }

    struct Fake {
        child: Child,
        hwnd: isize,
        pid: u32,
        affinity_before: u64,
    }

    /// O `WindowsCpuOs` de produção, só com os núcleos fixados (o PC de teste
    /// pode não ser híbrido).
    struct SplitCoresOs<'a>(WindowsCpuOs<'a>, CoreMasks);

    impl CpuOs for SplitCoresOs<'_> {
        fn is_roblox(&self, pid: u32) -> bool { self.0.is_roblox(pid) }
        fn launch_control(&self, pid: u32) -> CpuControl { self.0.launch_control(pid) }
        fn apply(&self, pid: u32, control: CpuControl) -> Result<(), String> { self.0.apply(pid, control) }
        fn core_masks(&self) -> CoreMasks { self.1 }
        fn apply_eco(&self, pid: u32, on: bool, base: u32) -> Result<(), String> { self.0.apply_eco(pid, on, base) }
        fn launch_eco_mask(&self, pid: u32) -> u32 { self.0.launch_eco_mask(pid) }
        fn affinity(&self, pid: u32) -> Option<u64> { self.0.affinity(pid) }
        fn apply_affinity(&self, pid: u32, mask: u64) -> Result<(), String> { self.0.apply_affinity(pid, mask) }
        fn pause_between_clients(&self) { self.0.pause_between_clients() }
    }

    fn priority_class(pid: u32) -> u32 {
        // SAFETY: handle aberto e fechado aqui.
        unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            assert!(!handle.is_null(), "pid {pid} should be openable");
            let class = GetPriorityClass(handle);
            CloseHandle(handle);
            class
        }
    }

    fn has_frame(hwnd: isize) -> bool {
        // SAFETY: janela de um processo nosso, ainda viva.
        (unsafe { GetWindowLongW(hwnd as HWND, GWL_STYLE) } as u32) & WS_CAPTION == WS_CAPTION
    }

    #[test]
    fn the_exit_return_reaches_six_altered_clients_one_by_one_and_none_dies() {
        let dir = std::env::temp_dir().join(format!("ram-burst-{}-{}", std::process::id(), crate::unix_nanos()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("RobloxPlayerBeta.exe");
        std::fs::copy(std::env::current_exe().unwrap(), &exe).unwrap();

        let mut fakes: Vec<Fake> = Vec::new();
        for n in 0..CLIENTS {
            let out = dir.join(format!("hwnd{n}.txt"));
            let child = Command::new(&exe)
                .args(["--exact", "platform::windows::exit_release_burst_tests::fake_client_with_hidden_window", "--nocapture", "--test-threads=1"])
                .env(OUT_ENV, &out)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .expect("spawn fake client");
            let deadline = Instant::now() + Duration::from_secs(30);
            let hwnd = loop {
                if let Some(h) = std::fs::read_to_string(&out).ok().and_then(|t| t.trim().parse::<isize>().ok()) {
                    break h;
                }
                assert!(Instant::now() < deadline, "fake client {n} never made its window");
                std::thread::sleep(Duration::from_millis(50));
            };
            let pid = child.id();
            let (own, system) = client_affinity(pid).expect("affinity of the fake");
            assert!(system.count_ones() >= 2, "the test needs at least two cores");
            fakes.push(Fake { child, hwnd, pid, affinity_before: own });
        }

        let settings_path = dir.join("settings.ini");
        let settings = SettingsStore::new(settings_path);
        let (own, _) = client_affinity(fakes[0].pid).unwrap();
        let half = own.count_ones() / 2;
        let performance = (0..64).filter(|b| own & (1u64 << b) != 0).take(half as usize).fold(0u64, |m, b| m | (1 << b));
        let masks = CoreMasks { performance, efficiency: own & !performance, split: true };

        // 1. Alterar: prioridade/memória em segundo plano (o "seguir o foco"), moldura
        //    tirada, e Job com peso + eco + afinidade reduzida (o controle de CPU).
        let alive: HashSet<u32> = get_roblox_pids().into_iter().collect();
        let launch = load_optimization_profile(&settings, LaunchClientProfile::Normal);
        {
            let mut state = focus_follow_state();
            for fake in &fakes {
                assert!(alive.contains(&fake.pid), "the copy must count as a Roblox client");
                apply_client_speed(fake.pid, &background_process_policy(&launch.process), None, &alive);
                state.applied.insert(fake.pid, ClientSpeed::Background);
                make_borderless(fake.hwnd as HWND, fake.pid);
            }
        }
        let os = SplitCoresOs(WindowsCpuOs { settings: &settings, alive: std::cell::OnceCell::new() }, masks);
        let clients: Vec<CpuClient> = fakes
            .iter()
            .enumerate()
            .map(|(i, f)| CpuClient {
                user_id: 9_000 + i as i64,
                pid: f.pid,
                desired: CpuControl::Weight(1),
                lifted: CpuControl::Weight(1),
                options: CpuOptions { eco: true, cores: CoreChoice::Efficiency, background_only: false },
            })
            .collect();
        let mut monitor = CpuControlMonitor::default();
        monitor.tick(&os, &clients, 1_000_000);
        let applied = monitor.tick(&os, &clients, 1_000_000 + CPU_STARTUP_GRACE_MS);
        assert!(
            applied.iter().all(|n| !matches!(n, CpuNotice::Failed { .. })),
            "the alterations themselves must work: {applied:?}"
        );
        for fake in &fakes {
            assert_ne!(priority_class(fake.pid), 0);
            assert!(!has_frame(fake.hwnd), "the window lost its frame");
            let (now, _) = client_affinity(fake.pid).unwrap();
            assert_ne!(now, fake.affinity_before, "the cores were reduced");
        }

        // 2. Fechar o app: as devoluções de produção, na ordem do `on_app_exit`.
        let started = Instant::now();
        let followed = {
            let mut state = focus_follow_state();
            release_locked(&settings, &mut state)
        };
        let frames = release_borderless_windows();
        let released = monitor.release_all(&os);
        let elapsed = started.elapsed();

        // 3. Nada falhou, nada morreu, tudo voltou, e foi um por vez.
        assert!(
            released.iter().all(|n| !matches!(n, CpuNotice::Failed { .. })),
            "no release may fail: {released:?}"
        );
        let cpu_touched = released.iter().map(CpuNotice::user_id).collect::<HashSet<_>>().len();
        assert_eq!((followed, frames, cpu_touched), (CLIENTS, CLIENTS, CLIENTS));
        for fake in &mut fakes {
            assert!(fake.child.try_wait().unwrap().is_none(), "pid {} must still be running", fake.pid);
            assert_eq!(priority_class(fake.pid), NORMAL_PRIORITY_CLASS, "priority back to normal");
            assert!(has_frame(fake.hwnd), "frame back");
            assert_eq!(client_affinity(fake.pid).unwrap().0, fake.affinity_before, "cores back");
        }
        let pauses = Duration::from_millis(150) * (3 * (CLIENTS as u32 - 1));
        assert!(elapsed >= pauses, "three hooks x {} pauses: took only {elapsed:?}", CLIENTS - 1);

        // 4. De novo, já no padrão: nada a devolver, nenhuma pausa.
        let again = Instant::now();
        let followed = {
            let mut state = focus_follow_state();
            release_locked(&settings, &mut state)
        };
        assert_eq!((followed, release_borderless_windows(), monitor.release_all(&os).len()), (0, 0, 0));
        assert!(again.elapsed() < Duration::from_millis(150), "nothing to return must cost no pause");

        for mut fake in fakes {
            let _ = fake.child.kill();
            let _ = fake.child.wait();
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Um cliente já a toda velocidade e sem teto não é tocado na saída.
    #[test]
    fn a_client_already_at_full_speed_is_skipped() {
        let settings = SettingsStore::new(std::env::temp_dir().join(format!("ram-skip-{}.ini", crate::unix_nanos())));
        let launch = load_optimization_profile(&settings, LaunchClientProfile::Normal);
        let (process, cap) = release_targets(&launch);
        assert!(release_is_a_no_op(Some(ClientSpeed::Full), &process, cap));
        assert!(!release_is_a_no_op(Some(ClientSpeed::Background), &process, cap));
        assert!(!release_is_a_no_op(None, &process, cap));
        assert!(!release_is_a_no_op(Some(ClientSpeed::Full), &process, Some(Some(50))));
    }
}
