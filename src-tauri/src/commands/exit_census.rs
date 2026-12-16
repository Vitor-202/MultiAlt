// Registro de saída: o que aconteceu com os clientes do Roblox quando o app
// fechou. Relato de usuário (12/2026): ao fechar o MultiAlt, às vezes duas das
// seis contas fecham junto. Nenhum gancho de saída fecha cliente (CLAUDE.md,
// `exit_cleanup_tests`), então falta prova de **quem** sai e **quando**.
//
// Ao fechar, antes de qualquer gancho, anota os clientes abertos (PID e hora de
// criação, para o Windows reaproveitar PID não enganar); depois dos ganchos
// espera `EXIT_CENSUS_WAIT` e confere quem continua vivo. Uma linha por
// fechamento em `ExitCensus.log`, na pasta de dados, com as últimas
// `EXIT_CENSUS_KEEP_LINES`. Só números: nenhum nome de conta, id ou caminho.
//
// Custo: com cliente aberto, o fechamento do app espera `EXIT_CENSUS_WAIT`
// (a janela já está escondida). Sem cliente aberto, nada muda.

/// Quanto esperar depois dos ganchos para ver quem saiu.
const EXIT_CENSUS_WAIT: Duration = Duration::from_secs(3);
/// Pausa entre um cliente devolvido e o próximo na saída (controle de CPU,
/// "seguir o foco", moldura das janelas): as mudanças não chegam a todos os
/// clientes de uma vez. Só conta entre clientes de fato mexidos.
pub(crate) const EXIT_RELEASE_PAUSE: Duration = Duration::from_millis(150);
/// O quanto, no total, as pausas entre clientes (as três de cima, somadas)
/// podem esperar na saída. Com 40 contas eram ~20 s com a janela já escondida,
/// e reabrir o app nesse meio caía na instância velha.
pub(crate) const EXIT_RELEASE_BUDGET: Duration = Duration::from_secs(3);
/// Quanto das pausas já foi gasto nesta saída (ms).
static EXIT_PAUSES_SPENT_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// A saída é de uma atualização: o instalador abre o app de novo logo em
/// seguida, então nada de esperar para anotar quem continua aberto.
static EXITING_FOR_UPDATE: AtomicBool = AtomicBool::new(false);

/// Quanto esperar agora: a pausa, ou o que sobrou do orçamento.
fn pause_within_budget(spent: Duration, pause: Duration, budget: Duration) -> Duration {
    pause.min(budget.saturating_sub(spent))
}

/// A pausa entre um cliente devolvido e o próximo, dentro do orçamento total
/// da saída (`EXIT_RELEASE_BUDGET`). Esgotado o orçamento, não espera mais.
pub(crate) fn exit_release_pause() {
    let spent = Duration::from_millis(EXIT_PAUSES_SPENT_MS.load(Ordering::SeqCst));
    let wait = pause_within_budget(spent, EXIT_RELEASE_PAUSE, EXIT_RELEASE_BUDGET);
    if wait.is_zero() {
        return;
    }
    EXIT_PAUSES_SPENT_MS.fetch_add(wait.as_millis() as u64, Ordering::SeqCst);
    std::thread::sleep(wait);
}

/// O app vai sair para instalar uma atualização (antes de `install`).
pub(crate) fn exit_for_update_begin() {
    EXITING_FOR_UPDATE.store(true, Ordering::SeqCst);
}

/// A instalação não saiu: a próxima saída é uma saída comum.
pub(crate) fn exit_for_update_cancel() {
    EXITING_FOR_UPDATE.store(false, Ordering::SeqCst);
}

/// O registro de saída só faz sentido numa saída comum e com cliente aberto.
fn exit_census_wanted(for_update: bool) -> bool {
    !for_update
}

/// Quantas linhas do arquivo ficam (as mais novas).
const EXIT_CENSUS_KEEP_LINES: usize = 40;
const EXIT_CENSUS_FILE: &str = "ExitCensus.log";

/// Quantos clientes cada gancho de saída mexeu de verdade (0 = nada a devolver).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct ExitTouches {
    cpu: usize,
    follow: usize,
    frames: usize,
    audio: usize,
    measure: usize,
}

impl ExitTouches {
    fn text(&self) -> String {
        format!(
            "touched: cpu {}, follow {}, frames {}, audio {}, measure {}",
            self.cpu, self.follow, self.frames, self.audio, self.measure
        )
    }
}

/// Um cliente aberto na hora de fechar.
#[derive(Debug, Clone, PartialEq, Eq)]
struct CensusClient {
    pid: u32,
    /// Hora de criação (ms desde 1970); `None` = não deu para ler.
    created_ms: Option<i64>,
    /// O app o acompanha (aberto por ele ou adotado).
    tracked: bool,
    /// Aberto fora do app e adotado.
    adopted: bool,
}

impl CensusClient {
    fn kind(&self) -> &'static str {
        match (self.tracked, self.adopted) {
            (true, false) => "app",
            (true, true) => "adopted",
            (false, _) => "outside",
        }
    }
}

/// Com as duas horas lidas, só se forem iguais; sem uma delas vale o PID.
fn same_creation(before: Option<i64>, now: Option<i64>) -> bool {
    match (before, now) {
        (Some(before), Some(now)) => before == now,
        _ => true,
    }
}

/// O mesmo processo ainda está vivo? Com as duas horas lidas, o PID tem que ter
/// a mesma hora de criação (PID reaproveitado é outro processo).
fn census_still_alive(client: &CensusClient, alive_now: &[(u32, Option<i64>)]) -> bool {
    alive_now
        .iter()
        .any(|(pid, created)| *pid == client.pid && same_creation(client.created_ms, *created))
}

/// A linha do arquivo. `when` já vem formatado (UTC, RFC 3339).
fn census_line(
    when: &str,
    waited: Duration,
    before: &[CensusClient],
    alive_now: &[(u32, Option<i64>)],
    touches: &ExitTouches,
) -> String {
    let gone: Vec<&CensusClient> = before.iter().filter(|c| !census_still_alive(c, alive_now)).collect();
    let count = |kind: &str| before.iter().filter(|c| c.kind() == kind).count();
    let mut line = format!(
        "{when} exit: {} client(s) open (app {}, adopted {}, outside {}); after {} ms: {} alive, {} gone",
        before.len(),
        count("app"),
        count("adopted"),
        count("outside"),
        waited.as_millis(),
        before.len() - gone.len(),
        gone.len(),
    );
    if !gone.is_empty() {
        let list: Vec<String> = gone.iter().map(|c| format!("pid {} ({})", c.pid, c.kind())).collect();
        line.push_str(&format!(" [gone: {}]", list.join(", ")));
    }
    line.push_str("; ");
    line.push_str(&touches.text());
    line
}

/// Acrescenta `line` e mantém só as últimas `keep` linhas.
fn census_append(path: &std::path::Path, line: &str, keep: usize) -> std::io::Result<()> {
    let mut lines: Vec<String> = std::fs::read_to_string(path)
        .map(|text| text.lines().map(str::to_string).collect())
        .unwrap_or_default();
    lines.push(line.to_string());
    if lines.len() > keep {
        lines.drain(..lines.len() - keep);
    }
    std::fs::write(path, lines.join("\n") + "\n")
}

/// Foto dos clientes abertos, tirada antes dos ganchos (eles esvaziam o rastreamento).
#[cfg(target_os = "windows")]
fn exit_census_snapshot() -> Vec<CensusClient> {
    let tracked = platform::windows::tracker().get_all();
    platform::windows::get_roblox_pids()
        .into_iter()
        .map(|pid| {
            let entry = tracked.iter().find(|t| t.pid == pid);
            CensusClient {
                pid,
                created_ms: platform::windows::process_created_ms(pid),
                tracked: entry.is_some(),
                adopted: entry.is_some_and(|t| t.adopted),
            }
        })
        .collect()
}

/// Espera, confere quem ficou e grava a linha. Nunca fecha nada; qualquer falha
/// de disco só vai para o `eprintln`.
#[cfg(target_os = "windows")]
fn exit_census_finish(app: &AppHandle<Wry>, before: Vec<CensusClient>, touches: &ExitTouches) {
    if before.is_empty() {
        return;
    }
    // O app já está fechando: a espera não pode parecer janela travada.
    for window in app.webview_windows().values() {
        let _ = window.hide();
    }
    std::thread::sleep(EXIT_CENSUS_WAIT);
    let alive_now: Vec<(u32, Option<i64>)> = platform::windows::get_roblox_pids()
        .into_iter()
        .map(|pid| (pid, platform::windows::process_created_ms(pid)))
        .collect();
    let line = census_line(&chrono::Utc::now().to_rfc3339(), EXIT_CENSUS_WAIT, &before, &alive_now, touches);
    eprintln!("{line}");
    let path = data::settings::get_runtime_data_dir().join(EXIT_CENSUS_FILE);
    if let Err(e) = census_append(&path, &line, EXIT_CENSUS_KEEP_LINES) {
        eprintln!("Could not write {EXIT_CENSUS_FILE}: {e}");
    }
}

#[cfg(test)]
mod exit_census_tests {
    use super::*;

    fn client(pid: u32, created: Option<i64>, tracked: bool, adopted: bool) -> CensusClient {
        CensusClient { pid, created_ms: created, tracked, adopted }
    }

    #[test]
    fn the_pauses_of_the_exit_share_one_budget() {
        let (pause, budget) = (Duration::from_millis(150), Duration::from_secs(3));
        assert_eq!(pause_within_budget(Duration::ZERO, pause, budget), pause);
        assert_eq!(pause_within_budget(Duration::from_millis(2_900), pause, budget), Duration::from_millis(100));
        assert_eq!(pause_within_budget(budget, pause, budget), Duration::ZERO);
        assert_eq!(pause_within_budget(Duration::from_secs(9), pause, budget), Duration::ZERO);
        // 40 contas × 3 ganchos: o total nunca passa do orçamento.
        let mut spent = Duration::ZERO;
        for _ in 0..(39 * 3) {
            spent += pause_within_budget(spent, pause, budget);
        }
        assert_eq!(spent, budget);
    }

    #[test]
    fn an_update_exit_skips_the_census_and_a_normal_one_keeps_it() {
        assert!(!exit_census_wanted(true));
        assert!(exit_census_wanted(false));
        // O gancho de saída e o botão de instalar usam isto.
        let lib = include_str!("../lib.rs");
        let hook = &lib[lib.find("fn on_app_exit(").unwrap()..];
        let hook = &hook[..hook.find("\n}\n").unwrap()];
        assert!(hook.contains("exit_census_wanted(EXITING_FOR_UPDATE.load(Ordering::SeqCst))"));
        let updater = include_str!("updater.rs");
        let install = &updater[updater.find("fn install_pending_update(").unwrap()..];
        let begin = install.find("exit_for_update_begin()").expect("flag set before install");
        let call = install.find(".install(bytes)").expect("install");
        assert!(begin < call);
        assert!(install.contains("exit_for_update_cancel()"), "a failed install clears the flag");
    }

    #[test]
    fn every_exit_pause_goes_through_the_shared_budget() {
        for (name, src) in [
            ("cpu_control.rs", include_str!("cpu_control.rs")),
            ("focus_follow.rs", include_str!("../platform/windows/focus_follow.rs")),
            ("windowing.rs", include_str!("../platform/windows/windowing.rs")),
        ] {
            assert!(!src.contains("sleep(crate::EXIT_RELEASE_PAUSE)") && !src.contains("sleep(EXIT_RELEASE_PAUSE)"), "{name}");
            assert!(src.contains("exit_release_pause()"), "{name}");
        }
    }

    #[test]
    fn everyone_alive_is_reported_as_such() {
        let before = [client(10, Some(1), true, false), client(20, Some(2), true, true), client(30, None, false, false)];
        let alive = [(10, Some(1)), (20, Some(2)), (30, Some(3))];
        let line = census_line("T", Duration::from_secs(3), &before, &alive, &ExitTouches::default());
        assert_eq!(
            line,
            "T exit: 3 client(s) open (app 1, adopted 1, outside 1); after 3000 ms: 3 alive, 0 gone; touched: cpu 0, follow 0, frames 0, audio 0, measure 0"
        );
    }

    #[test]
    fn a_client_that_left_is_named_by_pid_and_kind() {
        let before = [client(10, Some(1), true, false), client(20, Some(2), false, false)];
        let line = census_line("T", Duration::from_secs(3), &before, &[(10, Some(1))], &ExitTouches::default());
        assert!(line.contains("1 alive, 1 gone [gone: pid 20 (outside)]"), "{line}");
    }

    #[test]
    fn a_reused_pid_is_not_the_same_client() {
        let before = [client(10, Some(1), true, false)];
        let line = census_line("T", Duration::from_secs(3), &before, &[(10, Some(999))], &ExitTouches::default());
        assert!(line.contains("0 alive, 1 gone"), "{line}");
        // Sem a hora de criação (não deu para ler) vale só o PID.
        let blind = [client(10, None, true, false)];
        assert!(census_line("T", Duration::from_secs(3), &blind, &[(10, Some(999))], &ExitTouches::default()).contains("1 alive, 0 gone"));
    }

    #[test]
    fn the_line_has_no_account_names_ids_or_paths() {
        let before = [client(10, Some(1), true, false)];
        let line = census_line("T", Duration::from_secs(3), &before, &[], &ExitTouches::default());
        for forbidden in ["user", "name", "\\", "/"] {
            assert!(!line.contains(forbidden), "`{forbidden}` in: {line}");
        }
    }

    #[test]
    fn the_file_keeps_only_the_newest_lines() {
        let dir = std::env::temp_dir().join(format!("ram-census-{}-{}", std::process::id(), unix_nanos()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(EXIT_CENSUS_FILE);
        for n in 0..7 {
            census_append(&path, &format!("line {n}"), 3).unwrap();
        }
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text, "line 4\nline 5\nline 6\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// O gancho de saída chama o registro e ele nunca mata processo.
    #[test]
    fn the_exit_hook_takes_the_photo_first_and_the_census_never_kills() {
        let lib = include_str!("../lib.rs");
        let hook = &lib[lib.find("fn on_app_exit(").expect("on_app_exit")..];
        let hook = &hook[..hook.find("\n}\n").expect("end")];
        let snapshot = hook.find("exit_census_snapshot()").expect("snapshot in on_app_exit");
        let cleanup = hook.find("cleanup_multi_roblox_on_exit(app)").expect("cleanup");
        let finish = hook.find("exit_census_finish(").expect("finish in on_app_exit");
        assert!(snapshot < cleanup && cleanup < finish, "photo before the hooks, check after them");
        let own = include_str!("exit_census.rs");
        let code = &own[..own.find("#[cfg(test)]").unwrap()];
        for word in ["kill", "Terminate", "taskkill"] {
            assert!(!code.replace("never kills", "").contains(word), "`{word}` in exit_census.rs");
        }
    }
}
