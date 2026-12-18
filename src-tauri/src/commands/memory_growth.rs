// Reiniciar o cliente cuja memória cresceu N vezes (ideia 56): vazamento de
// memória de jogo é o motivo comum de cliente travar depois de horas. Grátis
// nas duas builds desde 05/12/2026 (era PRO, `ProFeature::MemoryGrowthRestart`),
// desligado por padrão
// (`General.MemoryGrowthRestart`, N em `General.MemoryGrowthTimes`, padrão 3).
// Ver docs/features/watcher.md, "Reiniciar o cliente que vaza memória".
//
// Regras que não podem se perder:
// - Só cliente que o app abriu, nunca o do site; nunca a janela em uso; nunca
//   cliente de outra conta: o fechado é o da própria conta, pelo mesmo
//   `close_unhealthy` do teto de memória.
// - Só conta que **volta sozinha**: com a reconexão ligada (é ela que traz a
//   conta de volta ao mesmo servidor, `General.ReconnectSameServer`) e fora do
//   Auto Rejoin. Sem isso, fechar seria tirar a conta do jogo.
// - Um de cada vez: com outra reconexão em andamento, ou menos de 5 min depois
//   do último reinício, ninguém é fechado (a conta espera a vez).
// - A base é a memória depois de 2 min no jogo (carregado), a menor vista
//   desde então; o reinício pede N× a base por 1 min seguido.
//
// Entra nas duas builds; nenhum passo pede licença.

/// Tempo no jogo antes de a memória valer como base (o jogo carregando sobe e desce).
const MEMORY_GROWTH_SETTLE_MS: i64 = 120_000;
/// Acima de N× a base por este tempo seguido (um pico não conta).
const MEMORY_GROWTH_SUSTAIN_MS: i64 = 60_000;
/// Entre dois reinícios (de qualquer conta): um de cada vez.
const MEMORY_GROWTH_COOLDOWN_MS: i64 = 5 * 60_000;
/// N aceito: abaixo de 2× seria reiniciar cliente saudável.
const MEMORY_GROWTH_MIN_TIMES: u32 = 2;
const MEMORY_GROWTH_MAX_TIMES: u32 = 10;
const MEMORY_GROWTH_DEFAULT_TIMES: u32 = 3;

/// `General.MemoryGrowthTimes` → N (vazio ou ilegível: o padrão).
fn memory_growth_times(raw: &str) -> u32 {
    raw.trim()
        .parse::<u32>()
        .map(|n| n.clamp(MEMORY_GROWTH_MIN_TIMES, MEMORY_GROWTH_MAX_TIMES))
        .unwrap_or(MEMORY_GROWTH_DEFAULT_TIMES)
}

/// A regra roda? Opção ligada (só "true").
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn memory_growth_runs(setting: &str) -> bool {
    setting.trim() == "true"
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct GrowthWatch {
    pid: u32,
    in_game_since_ms: Option<i64>,
    baseline_mb: Option<u64>,
    over_since_ms: Option<i64>,
}

impl GrowthWatch {
    fn new(pid: u32) -> Self {
        Self { pid, in_game_since_ms: None, baseline_mb: None, over_since_ms: None }
    }
}

/// Um cliente nesta passada.
#[derive(Debug, Clone)]
struct GrowthClient {
    user_id: i64,
    pid: u32,
    memory_mb: Option<u64>,
    in_game: bool,
    /// Aberto pelo site: nunca é tocado.
    adopted: bool,
    /// A conta volta sozinha se fechar (reconexão ligada, fora do Auto Rejoin).
    comes_back: bool,
}

/// O cliente a reiniciar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct GrowthRestart {
    user_id: i64,
    baseline_mb: u64,
    memory_mb: u64,
}

#[derive(Debug, Default)]
struct MemoryGrowthMonitor {
    watches: HashMap<i64, GrowthWatch>,
    last_restart_ms: Option<i64>,
}

impl MemoryGrowthMonitor {
    /// Uma passada. `foreground`: o PID da janela em uso. `busy`: outra
    /// reconexão em andamento. Devolve no máximo um cliente a reiniciar — o
    /// que mais cresceu. Puro.
    fn tick(
        &mut self,
        clients: &[GrowthClient],
        foreground: Option<u32>,
        times: u32,
        busy: bool,
        now_ms: i64,
    ) -> Option<GrowthRestart> {
        let present: HashSet<i64> = clients.iter().map(|c| c.user_id).collect();
        self.watches.retain(|uid, _| present.contains(uid));
        let mut candidates: Vec<GrowthRestart> = Vec::new();
        for client in clients.iter().filter(|c| !c.adopted) {
            let watch = self
                .watches
                .entry(client.user_id)
                .or_insert_with(|| GrowthWatch::new(client.pid));
            if watch.pid != client.pid {
                *watch = GrowthWatch::new(client.pid);
            }
            let Some(memory) = client.memory_mb.filter(|m| *m > 0) else {
                watch.over_since_ms = None;
                continue;
            };
            if !client.in_game {
                // Fora do jogo (carregando, teleporte, caído): a base fica, a
                // subida não conta.
                watch.in_game_since_ms = None;
                watch.over_since_ms = None;
                continue;
            }
            let since = *watch.in_game_since_ms.get_or_insert(now_ms);
            if now_ms - since < MEMORY_GROWTH_SETTLE_MS {
                continue;
            }
            let baseline = match watch.baseline_mb {
                Some(base) if base <= memory => base,
                _ => {
                    watch.baseline_mb = Some(memory);
                    memory
                }
            };
            if memory < baseline.saturating_mul(times as u64) {
                watch.over_since_ms = None;
                continue;
            }
            let over_since = *watch.over_since_ms.get_or_insert(now_ms);
            if now_ms - over_since >= MEMORY_GROWTH_SUSTAIN_MS
                && client.comes_back
                && foreground != Some(client.pid)
            {
                candidates.push(GrowthRestart { user_id: client.user_id, baseline_mb: baseline, memory_mb: memory });
            }
        }
        let cooling = self.last_restart_ms.is_some_and(|at| now_ms - at < MEMORY_GROWTH_COOLDOWN_MS);
        if busy || cooling {
            return None;
        }
        let chosen = candidates.into_iter().max_by(|a, b| {
            (a.memory_mb * b.baseline_mb)
                .cmp(&(b.memory_mb * a.baseline_mb))
                .then(b.user_id.cmp(&a.user_id))
        })?;
        self.last_restart_ms = Some(now_ms);
        self.watches.remove(&chosen.user_id);
        Some(chosen)
    }
}

/// Linha do Console do reinício (traduzível).
fn memory_growth_console_line(restart: &GrowthRestart) -> LogMsg {
    log_msg!(
        "Memory grew from {{baseline}} MB to {{memory}} MB since joining: restarting this client (it reconnects to the same game)",
        baseline = restart.baseline_mb,
        memory = restart.memory_mb
    )
}

#[cfg(target_os = "windows")]
static MEMORY_GROWTH_MONITOR: LazyLock<Mutex<MemoryGrowthMonitor>> =
    LazyLock::new(|| Mutex::new(MemoryGrowthMonitor::default()));

/// Uma passada no laço do monitor de quedas (a cada 2 s). Sem a opção,
/// esquece o acompanhamento e não faz nada.
#[cfg(target_os = "windows")]
fn memory_growth_pass(app: &tauri::AppHandle) -> Option<GrowthRestart> {
    let settings = app.state::<SettingsStore>();
    if !memory_growth_runs(&settings.get_string("General", "MemoryGrowthRestart")) {
        if let Ok(mut monitor) = MEMORY_GROWTH_MONITOR.lock() {
            *monitor = MemoryGrowthMonitor::default();
        }
        return None;
    }
    let tracked = platform::windows::tracker().get_all();
    if tracked.is_empty() {
        return None;
    }
    let times = memory_growth_times(&settings.get_string("General", "MemoryGrowthTimes"));
    let global_reconnect = settings.get_bool("General", "AutoReconnect");
    let accounts = app.state::<AccountStore>().get_all().unwrap_or_default();
    // Com os padrões do grupo da conta por baixo (group_defaults.rs).
    let group_defaults = data::accounts::GroupDefaults::load(&settings);
    let botting = current_botting_status();
    let views = CLIENT_HEALTH_VIEWS.lock().map(|v| v.clone()).unwrap_or_default();
    let clients: Vec<GrowthClient> = tracked
        .iter()
        .map(|p| {
            let account = accounts.iter().find(|a| a.user_id == p.user_id);
            let resolved = account.map(|a| group_defaults.resolve(a));
            let field = resolved.as_ref().and_then(|f| f.get("AutoReconnect")).map(String::as_str);
            GrowthClient {
                user_id: p.user_id,
                pid: p.pid,
                memory_mb: (!p.adopted).then(|| platform::windows::get_process_memory_mb(p.pid)).flatten(),
                in_game: views.get(&p.user_id).is_some_and(|v| v.pid == p.pid && v.in_game),
                adopted: p.adopted,
                comes_back: reconnect_enabled_now(field, global_reconnect)
                    && !managed_by_auto_rejoin(&botting, p.user_id),
            }
        })
        .collect();
    let foreground = platform::windows::window_pid(platform::windows::get_foreground_hwnd());
    let busy = reconnect_is_active();
    let restart = MEMORY_GROWTH_MONITOR
        .lock()
        .ok()?
        .tick(&clients, foreground, times, busy, chrono::Utc::now().timestamp_millis())?;
    platform::windows::tracker().close_unhealthy(restart.user_id).then_some(restart)
}

#[cfg(target_os = "windows")]
pub(crate) async fn memory_growth_tick(app: &tauri::AppHandle) {
    let handle = app.clone();
    let restart = tokio::task::spawn_blocking(move || memory_growth_pass(&handle))
        .await
        .ok()
        .flatten();
    if let Some(restart) = restart {
        emit_launch_log(app, restart.user_id, "warn", "memory-restart", memory_growth_console_line(&restart));
    }
}

#[cfg(test)]
mod memory_growth_tests {
    use super::*;

    const T0: i64 = 1_000_000;
    const SETTLED: i64 = T0 + MEMORY_GROWTH_SETTLE_MS;

    fn client(user_id: i64, pid: u32, memory: u64) -> GrowthClient {
        GrowthClient { user_id, pid, memory_mb: Some(memory), in_game: true, adopted: false, comes_back: true }
    }

    /// Joga até o fim da carência com `base` MB e devolve o monitor.
    fn settled(clients: &[GrowthClient]) -> MemoryGrowthMonitor {
        let mut m = MemoryGrowthMonitor::default();
        assert_eq!(m.tick(clients, None, 3, false, T0), None);
        assert_eq!(m.tick(clients, None, 3, false, SETTLED), None);
        m
    }

    #[test]
    fn a_client_that_grew_n_times_for_a_minute_is_restarted() {
        let mut m = settled(&[client(1, 10, 800)]);
        // 2,9×: ainda não.
        assert_eq!(m.tick(&[client(1, 10, 2_300)], None, 3, false, SETTLED + 10_000), None);
        // 3×: começa a contar o minuto.
        assert_eq!(m.tick(&[client(1, 10, 2_400)], None, 3, false, SETTLED + 20_000), None);
        assert_eq!(m.tick(&[client(1, 10, 2_500)], None, 3, false, SETTLED + 70_000), None);
        assert_eq!(
            m.tick(&[client(1, 10, 2_600)], None, 3, false, SETTLED + 80_000),
            Some(GrowthRestart { user_id: 1, baseline_mb: 800, memory_mb: 2_600 })
        );
    }

    #[test]
    fn a_short_spike_or_the_loading_does_not_count() {
        let mut m = MemoryGrowthMonitor::default();
        // Carregando: 300 MB e depois 2 GB — a base só vale depois de 2 min.
        m.tick(&[client(1, 10, 300)], None, 3, false, T0);
        m.tick(&[client(1, 10, 2_000)], None, 3, false, T0 + 60_000);
        m.tick(&[client(1, 10, 2_000)], None, 3, false, SETTLED);
        assert_eq!(m.watches[&1].baseline_mb, Some(2_000));
        // Pico de 30 s.
        m.tick(&[client(1, 10, 7_000)], None, 3, false, SETTLED + 10_000);
        m.tick(&[client(1, 10, 2_100)], None, 3, false, SETTLED + 40_000);
        assert_eq!(m.tick(&[client(1, 10, 7_000)], None, 3, false, SETTLED + 70_000), None);
    }

    #[test]
    fn only_the_apps_own_clients_that_come_back_and_not_the_window_in_use() {
        let grow = |m: &mut MemoryGrowthMonitor, c: GrowthClient, fg: Option<u32>| {
            let big = GrowthClient { memory_mb: Some(5_000), ..c.clone() };
            m.tick(&[big.clone()], fg, 3, false, SETTLED + 10_000);
            m.tick(&[big], fg, 3, false, SETTLED + 80_000)
        };
        let site = GrowthClient { adopted: true, ..client(1, 10, 800) };
        let mut m = settled(&[site.clone()]);
        assert_eq!(grow(&mut m, site, None), None);

        let alone = GrowthClient { comes_back: false, ..client(1, 10, 800) };
        let mut m = settled(&[alone.clone()]);
        assert_eq!(grow(&mut m, alone, None), None, "it would just leave the game");

        let mut m = settled(&[client(1, 10, 800)]);
        assert_eq!(grow(&mut m, client(1, 10, 800), Some(10)), None, "the window in use");
    }

    #[test]
    fn one_at_a_time_and_never_during_another_reconnect() {
        let both = [client(1, 10, 800), client(2, 20, 1_000)];
        let mut m = settled(&both);
        let grown = [client(1, 10, 3_000), client(2, 20, 5_000)];
        m.tick(&grown, None, 3, false, SETTLED + 10_000);
        // Outra reconexão em andamento: espera.
        assert_eq!(m.tick(&grown, None, 3, true, SETTLED + 80_000), None);
        // Livre: só um, o que mais cresceu (5×).
        let first = m.tick(&grown, None, 3, false, SETTLED + 90_000).unwrap();
        assert_eq!(first.user_id, 2);
        // O outro espera os 5 min.
        assert_eq!(m.tick(&grown[..1], None, 3, false, SETTLED + 120_000), None);
        let second = m.tick(&grown[..1], None, 3, false, SETTLED + 90_000 + MEMORY_GROWTH_COOLDOWN_MS).unwrap();
        assert_eq!(second.user_id, 1);
    }

    #[test]
    fn a_new_client_of_the_account_starts_over() {
        let mut m = settled(&[client(1, 10, 800)]);
        m.tick(&[client(1, 11, 5_000)], None, 3, false, SETTLED + 10_000);
        assert_eq!(m.watches[&1].baseline_mb, None);
    }

    #[test]
    fn off_by_default_and_n_stays_between_2_and_10() {
        assert!(!memory_growth_runs(""));
        assert!(!memory_growth_runs("false"));
        assert!(memory_growth_runs("true"));
        assert_eq!(memory_growth_times(""), 3);
        assert_eq!(memory_growth_times("1"), 2);
        assert_eq!(memory_growth_times("50"), 10);
        assert_eq!(memory_growth_times("4"), 4);
    }

    /// Grátis desde 05/12/2026: sem licença nenhuma a opção ligada vale, e o
    /// arquivo e o passo no laço do monitor entram nas duas builds.
    #[test]
    fn memory_growth_restart_runs_without_a_license() {
        crate::license::set_test_pro(Some(false));
        assert!(memory_growth_runs("true"));
        crate::license::set_test_pro(None);
        assert!(!include_str!("memory_growth.rs").contains(concat!("is_pro", "_active")));
        let lib = include_str!("../lib.rs");
        assert!(lib.contains("include!(\"commands/memory_growth.rs\");"));
        assert!(!lib.contains("#[cfg(feature = \"pro\")]\ninclude!(\"commands/memory_growth.rs\");"));
        let health = include_str!("client_health.rs");
        assert!(!health.contains("#[cfg(feature = \"pro\")]\n            memory_growth_tick"));
    }
}
