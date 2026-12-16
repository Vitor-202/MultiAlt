//! Entrada do backend: junta os módulos, registra os comandos que a tela chama,
//! liga os plugins, cria as lojas e os laços de fundo, e cuida da saída do app.
//! O que cada peça faz está em `docs/gpl-rewrite/specs/B17-lib-rs.md`; as
//! regras de produto que valem aqui (fechar o app não fecha cliente do Roblox,
//! nada no boot impede de abrir) estão no CLAUDE.md.
//!
//! Os `commands/*.rs` não são módulos: entram por `include!` na raiz do crate,
//! e por isso enxergam os `use` daqui. Os testes de cada um ficam dentro do
//! próprio arquivo (`mod <nome>_tests`).

// A macro `log_msg!` precisa estar declarada antes de qualquer módulo que a use.
#[macro_use]
mod log_msg;

mod api;
mod chromium;
mod data;
mod discord_presence;
mod ipc_guard;
mod license;
// Mods de aparência (docs/features/mods.md), nas duas builds.
mod mods;
mod nav_guard;
#[cfg(feature = "nexus")]
mod nexus;
mod platform;
mod python;
mod roblox_log;
mod run_progress;
mod uninstall;
#[cfg(target_os = "windows")]
mod webview_recovery;
#[cfg(target_os = "windows")]
mod window_drag;

use std::path::Path;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use serde::Serialize;
use tauri::menu::{MenuBuilder, MenuItemBuilder};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, Wry};

use api::batch::ImageCache;
use log_msg::LogMsg;
use data::accounts::{get_account_data_path, AccountStore};
use data::{crypto, random_timing};
use data::game_lists::GameListsStore;
use data::launch_presets::LaunchPresetStore;
use data::scripts::ScriptStore;
use data::session_history::SessionHistoryStore;
use data::settings::{
    get_game_lists_path, get_launch_presets_path, get_scripts_path, get_session_history_path, get_settings_path,
    get_theme_path, get_theme_presets_path, SettingsStore, ThemePresetStore, ThemeStore,
};
use data::versions::{get_versions_catalog_path, VersionsCatalogStore};
use data::avatars::AvatarStore;
use data::settings::{get_avatars_path, get_notes_path};

// ── Comandos (fragmentos `include!`, ver o topo) ───────────────────────────
// Nas duas builds.
include!("commands/account_api.rs");
include!("commands/account_helpers.rs");
include!("commands/account_profile.rs");
include!("commands/afk.rs");
include!("commands/afk_point_picker.rs");
include!("commands/agreements.rs");
include!("commands/announcements.rs");
include!("commands/backups.rs");
include!("commands/botting.rs");
include!("commands/cleanup.rs");
include!("commands/cli.rs");
include!("commands/client_health.rs");
include!("commands/clipboard.rs");
include!("commands/closed_clients.rs");
include!("commands/diagnostics.rs");
include!("commands/drop_toast.rs");
include!("commands/external_clients.rs");
include!("commands/fastflag_allowlist.rs");
include!("commands/focus_follow.rs");
include!("commands/game_page.rs");
include!("commands/group_join.rs");
include!("commands/image_cache.rs");
include!("commands/installer_guard.rs");
include!("commands/isolation.rs");
include!("commands/keep_awake.rs");
include!("commands/launch.rs");
include!("commands/launch_batch_server.rs");
include!("commands/launch_memory.rs");
include!("commands/launch_retry.rs");
include!("commands/launch_rate_limit.rs");
include!("commands/autostart_args.rs");
include!("commands/auto_clicker.rs");
include!("commands/launch_presets.rs");
include!("commands/launch_shared.rs");
include!("commands/moderation.rs");
include!("commands/pc_specs.rs");
include!("commands/platform_info.rs");
include!("commands/problem_report.rs");
include!("commands/process_usage.rs");
include!("commands/quick_login.rs");
include!("commands/recent_games.rs");
include!("commands/recheck_invalid.rs");
include!("commands/reconnect.rs");
include!("commands/services.rs");
include!("commands/session_history.rs");
include!("commands/shake_stop.rs");
include!("commands/title_color.rs");
include!("commands/tray.rs");
include!("commands/updater.rs");
include!("commands/usage_report.rs");
include!("commands/versions.rs");
include!("commands/watcher.rs");
include!("commands/window_checkup.rs");
// Vaga fixa / fora da grade / preencher por conta e o "desfazer arrumação" (grátis).
include!("commands/window_layout.rs");
include!("commands/window_minimize.rs");
// Foto da janela de uma conta (pré-visualização do AFK clicks e do editor de gravações).
include!("commands/window_snapshot.rs");
// Conferir as sessões de todas as contas sozinho, de tempos em tempos (as duas builds, ligado por padrão).
include!("commands/session_watch.rs");
// Avatares grátis: catálogo, avatares salvos e o lote (as duas builds desde 03/12/2026).
include!("commands/avatars.rs");
// Página Notes: abas, PIN de tela, .txt (as duas builds).
include!("commands/notes.rs");
// Fileiras do Descobrir no formato da página Charts (as duas builds).
include!("commands/discover_charts.rs");
// Gêneros do Descobrir (lote RAM+, onda 7; as duas builds).
include!("commands/game_genres.rs");
// Página Mods: pacotes de aparência na pasta de versão do Roblox (as duas builds).
include!("commands/mods.rs");
// Actions › "Check Accounts" e "Make Friends" em lote (as duas builds desde 03/12/2026).
include!("commands/account_check.rs");
// Checagens automáticas desligadas por padrão: termos pendentes e varredura (lote RAM+, onda 6).
include!("commands/auto_checks.rs");
// "Check emails" em lote, e-mail mascarado (lote RAM+, onda 6).
include!("commands/email_check.rs");
include!("commands/friend_link.rs");
// Aba Webview da Choose Game: o roblox.com logado na conta (as duas builds desde 03/12/2026).
include!("commands/roblox_web.rs");
// Relatório "Check account" de uma conta (as duas builds desde 03/12/2026).
include!("commands/account_report.rs");
include!("commands/cpu_control.rs");
include!("commands/live_measure.rs");
include!("commands/exit_census.rs");
// Preview ao vivo da Sessão (grátis, 06/12/2026): motor DWM com dono `Session`.
include!("commands/session_preview.rs");
include!("commands/memory_ceiling.rs");
include!("commands/memory_growth.rs");

// Só na grátis: os moldes vazios que respondem no lugar dos arquivos PRO.
include!("commands/launch_settle_free_stub.rs");
include!("commands/advanced_client_settings_free_stub.rs");
include!("commands/recordings_free_stub.rs");
include!("commands/webhook_free_stub.rs");

/// Na grátis não há Live: nada a devolver ao fechar.
fn live_cleanup() {}

/// Nanossegundos do relógio de parede desde 1970. Serve para nomes que não se
/// repetem (pastas e arquivos temporários dos testes) e de semente quando a
/// fonte de aleatoriedade do sistema falha. Relógio antes de 1970 vira 0.
///
/// Nunca devolve o mesmo valor duas vezes no processo: o relógio do Windows
/// avança em passos de ~0,5 ms, e dois testes em paralelo recebiam o mesmo nome
/// de arquivo (mesmo `.json.tmp`), e um deles falhava ao gravar.
pub(crate) fn unix_nanos() -> u128 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static LAST: AtomicU64 = AtomicU64::new(0);
    let now = std::time::SystemTime::now();
    let wall = now.duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_nanos());
    // Parte baixa de 64 bits basta para ordenar; a alta vem do relógio.
    let high = wall >> 64;
    let low = wall as u64;
    let mut prev = LAST.load(Ordering::Relaxed);
    loop {
        let next = low.max(prev.saturating_add(1));
        match LAST.compare_exchange_weak(prev, next, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(_) => return (high << 64) | u128::from(next),
            Err(seen) => prev = seen,
        }
    }
}

/// O que o app desfaz do Multi Roblox quando fecha.
#[derive(Debug, PartialEq, Eq)]
enum ExitCleanup {
    /// Multi Roblox desligado: nao ha o que desfazer.
    Nothing,
    /// Solta o mutex do singleton e limpa o rastreamento, deixando os clientes
    /// abertos em paz.
    ReleaseSingleton,
}

/// Separado de [`cleanup_multi_roblox_on_exit`] para poder ser testado: o que
/// estava errado aqui era a decisao, nao a chamada das APIs do Windows.
///
/// `roblox_clients` entra de proposito e e **ignorado**. Era ele que mandava
/// fechar tudo quando havia mais de um cliente aberto — herdado do projeto
/// original, sem teste. Fica no parametro para o teste poder afirmar que
/// nenhuma quantidade volta a mudar a decisao.
fn exit_cleanup_plan(multi_rbx_enabled: bool, roblox_clients: usize) -> ExitCleanup {
    let _ = roblox_clients;
    if !multi_rbx_enabled {
        return ExitCleanup::Nothing;
    }
    ExitCleanup::ReleaseSingleton
}

/// A coarse Windows clock gave two parallel tests the same temp-file name.
#[cfg(test)]
mod unix_nanos_tests {
    use super::*;

    #[test]
    fn every_call_from_any_thread_returns_a_different_value() {
        let handles: Vec<_> = (0..4)
            .map(|_| std::thread::spawn(|| (0..5000).map(|_| unix_nanos()).collect::<Vec<_>>()))
            .collect();
        let mut all = std::collections::HashSet::new();
        for h in handles {
            for n in h.join().unwrap() {
                assert!(all.insert(n), "unix_nanos returned {n} twice");
            }
        }
    }
}

#[cfg(test)]
mod exit_cleanup_tests {
    use super::*;

    #[test]
    fn closing_the_app_never_closes_a_roblox_client() {
        // Relato do dono (28/09/2026): jogando na conta principal, aberta pelo
        // site, mais 4 alts abertas pelo RAM. Ao fechar o RAM, **todos** os
        // clientes fecharam — inclusive o que o RAM nunca abriu.
        //
        // Fechar o gerenciador nao pode tirar ninguem do jogo. Quem quer fechar
        // tudo tem o comando explicito (`cmd_kill_all_roblox`).
        for clientes in [0, 1, 2, 5, 12] {
            assert_eq!(
                exit_cleanup_plan(true, clientes),
                ExitCleanup::ReleaseSingleton,
                "com {} cliente(s) aberto(s)",
                clientes
            );
        }
    }

    #[test]
    fn with_multi_roblox_off_there_is_nothing_to_undo() {
        for clientes in [0, 1, 5] {
            assert_eq!(exit_cleanup_plan(false, clientes), ExitCleanup::Nothing);
        }
    }
}

/// O que fazer, ao fechar, com o que o launch mudou nos arquivos do Roblox
/// (ideia 21, `General.RestoreRobloxSettingsOnExit`).
#[derive(Debug, PartialEq, Eq)]
enum SettingsOnExit {
    /// Nada anotado, ou nada a fazer agora.
    Nothing,
    /// Devolve os valores do usuário.
    Restore,
    /// Um cliente do Roblox ainda roda — inclusive o aberto pelo site: ao
    /// fechar ele regrava esses arquivos com o que tem na memória, desfazendo a
    /// devolução. A anotação fica para a próxima vez que o app abrir e nenhum
    /// Roblox estiver rodando (`start_settings_restore_loop`). Nenhum cliente é
    /// fechado por isso.
    WaitForClients,
}

/// A devolução vale agora? A opção `General.RestoreRobloxSettingsOnExit`
/// decide, em qualquer edição: é **grátis** desde 28/11/2026 (pedido do dono;
/// antes era vantagem do PRO e a grátis nunca devolvia). A anotação é feita no
/// launch sempre, ligada ou não, para a devolução ter os valores de antes do app.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn settings_restore_enabled(option_on: bool) -> bool {
    option_on
}

/// `settings_restore_enabled` com a build, o INI e a licença de agora.
#[cfg(target_os = "windows")]
fn settings_restore_enabled_now(settings: &SettingsStore) -> bool {
    settings_restore_enabled(settings.get_bool("General", "RestoreRobloxSettingsOnExit"))
}

fn settings_on_exit_plan(enabled: bool, pending: bool, roblox_running: bool) -> SettingsOnExit {
    // Desligada, a anotação fica para quando a opção for ligada.
    if !pending || !enabled {
        return SettingsOnExit::Nothing;
    }
    if roblox_running {
        return SettingsOnExit::WaitForClients;
    }
    SettingsOnExit::Restore
}

#[cfg(test)]
mod settings_on_exit_tests {
    use super::*;

    #[test]
    fn with_no_client_of_the_app_running_the_users_settings_come_back() {
        assert_eq!(settings_on_exit_plan(true, true, false), SettingsOnExit::Restore);
    }

    #[test]
    fn a_client_the_app_opened_still_running_postpones_and_closes_nothing() {
        assert_eq!(settings_on_exit_plan(true, true, true), SettingsOnExit::WaitForClients);
    }

    /// Antes só contavam os clientes que o app abriu: com um jogo aberto pelo
    /// site, a devolução rodava por baixo dele e, quando ele fechava, regravava
    /// os valores otimizados que tinha na memória (13/10/2026). Quem chama
    /// passa "algum Roblox rodando", seja de quem for.
    #[test]
    fn a_client_opened_from_the_website_also_postpones() {
        let roblox_running = roblox_running_for_settings(&[4242]);
        assert_eq!(settings_on_exit_plan(true, true, roblox_running), SettingsOnExit::WaitForClients);
        assert!(!roblox_running_for_settings(&[]));
    }

    #[test]
    fn nothing_recorded_means_nothing_to_do() {
        for (enabled, running) in [(true, false), (true, true), (false, false)] {
            assert_eq!(settings_on_exit_plan(enabled, false, running), SettingsOnExit::Nothing);
        }
    }

    /// A opção decide, sem licença nenhuma (grátis desde 28/11/2026).
    #[test]
    fn the_option_decides_without_any_license() {
        assert!(settings_restore_enabled(true));
        assert!(!settings_restore_enabled(false));
        assert_eq!(settings_on_exit_plan(settings_restore_enabled(true), true, false), SettingsOnExit::Restore);
        assert_eq!(settings_on_exit_plan(settings_restore_enabled(true), true, true), SettingsOnExit::WaitForClients);
        assert_eq!(settings_on_exit_plan(settings_restore_enabled(false), true, false), SettingsOnExit::Nothing);
    }

    #[cfg(target_os = "windows")]
    fn restore_test_settings(name: &str) -> (SettingsStore, std::path::PathBuf) {
        let path = std::env::temp_dir().join(format!(
            "ram4-restore-{name}-{}-{}.ini",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        (SettingsStore::new(path.clone()), path)
    }

    /// Em qualquer build e com qualquer licença (inclusive nenhuma), a opção
    /// gravada decide.
    #[cfg(target_os = "windows")]
    #[test]
    fn every_build_follows_the_saved_option_whatever_the_license() {
        let (settings, path) = restore_test_settings("any");
        for forced in [Some(false), Some(true), None] {
            crate::license::set_test_pro(forced);
            settings.set("General", "RestoreRobloxSettingsOnExit", "false").unwrap();
            assert!(!settings_restore_enabled_now(&settings));
            settings.set("General", "RestoreRobloxSettingsOnExit", "true").unwrap();
            assert!(settings_restore_enabled_now(&settings));
        }
        crate::license::set_test_pro(None);
        let _ = std::fs::remove_file(&path);
    }

    /// Desligada, a anotação **fica**: ligar a opção depois devolve os valores
    /// de verdade do usuário. Antes ela era jogada fora e o launch nem anotava
    /// com a opção desligada — ligar mais tarde anotava os valores do app como
    /// "originais", e o jogo pelo site ficava na janela 520x420 (26/10/2026).
    #[test]
    fn with_the_option_off_what_was_recorded_is_kept_for_later() {
        assert_eq!(settings_on_exit_plan(false, true, false), SettingsOnExit::Nothing);
        assert_eq!(settings_on_exit_plan(false, true, true), SettingsOnExit::Nothing);
    }
}

/// O `Exit` chega depois do `ExitRequested`, já com o rastreamento vazio:
/// a decisão de devolver as configurações é tomada uma vez só por processo.
#[cfg(target_os = "windows")]
static SETTINGS_EXIT_DECIDED: AtomicBool = AtomicBool::new(false);

/// Ao fechar: devolve ao usuário o que o launch mudou nos arquivos do Roblox
/// (ideia 21), se a opção está ligada. Com qualquer Roblox aberto só
/// espera — a anotação fica para o laço da próxima abertura — e não fecha
/// nada. Roda antes da limpeza do Multi Roblox.
#[cfg(target_os = "windows")]
fn restore_roblox_settings_on_exit(app: &AppHandle<Wry>) {
    if SETTINGS_EXIT_DECIDED.swap(true, Ordering::SeqCst) {
        return;
    }
    let settings = app.state::<SettingsStore>();
    let enabled = settings_restore_enabled_now(&settings);
    let pending = platform::windows::has_pending_roblox_settings_restore();
    let any_roblox = roblox_running_for_settings(&platform::windows::get_roblox_pids());
    match settings_on_exit_plan(enabled, pending, any_roblox) {
        SettingsOnExit::Nothing => {}
        SettingsOnExit::WaitForClients => {
            eprintln!("Roblox is still running: the settings restore waits for the next start");
        }
        SettingsOnExit::Restore => {
            let files = platform::windows::restore_roblox_settings();
            eprintln!("Restored the user's Roblox settings ({files} file(s))");
        }
    }
}

/// Com o app aberto, uma olhada por segundo: quando a opção vale, há algo
/// anotado e nenhum Roblox roda (passada a folga do último launch), devolve
/// as configurações sem esperar o app fechar. O trabalho de disco vai para
/// uma thread de bloqueio, longe do runtime.
#[cfg(target_os = "windows")]
fn start_settings_restore_loop(app: AppHandle<Wry>) {
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(1)).await;
            let handle = app.clone();
            let _ = tauri::async_runtime::spawn_blocking(move || settings_restore_tick(&handle)).await;
        }
    });
}

#[cfg(target_os = "windows")]
fn settings_restore_tick(app: &AppHandle<Wry>) {
    use platform::windows as win;
    if !settings_restore_enabled_now(&app.state::<SettingsStore>()) || !win::has_pending_roblox_settings_restore() {
        return;
    }
    let any_roblox = roblox_running_for_settings(&win::get_roblox_pids());
    win::note_roblox_running_for_restore(any_roblox);
    let due = win::restore_watch_due(
        true,
        true,
        any_roblox,
        win::secs_since_last_settings_record(),
        win::roblox_seen_since_last_settings_record(),
    );
    if due {
        win::restore_roblox_settings();
    }
}

/// Algum cliente do Roblox aberto, de quem for (app, site, sessão anterior do
/// app): qualquer um deles regrava os arquivos ao fechar.
fn roblox_running_for_settings(roblox_pids: &[u32]) -> bool {
    !roblox_pids.is_empty()
}

/// Ao fechar, com o Multi Roblox ligado: tira cada conta do rastreamento e
/// solta o mutex. Os clientes continuam abertos — fechar o app não tira
/// ninguém do jogo (CLAUDE.md, `exit_cleanup_tests`).
#[cfg(target_os = "windows")]
fn cleanup_multi_roblox_on_exit(app: &AppHandle<Wry>) {
    let multi_on = app.state::<SettingsStore>().get_bool("General", "EnableMultiRbx");
    let tracker = platform::windows::tracker();
    let tracked = tracker.get_all();
    if exit_cleanup_plan(multi_on, tracked.len()) == ExitCleanup::Nothing {
        return;
    }
    for entry in &tracked {
        tracker.untrack(entry.user_id);
    }
    if let Err(e) = platform::windows::disable_multi_roblox() {
        eprintln!("Could not release the Multi Roblox lock: {e}");
    }
}

/// A mesma regra no macOS.
#[cfg(target_os = "macos")]
fn cleanup_multi_roblox_on_exit(app: &AppHandle<Wry>) {
    let multi_on = app.state::<SettingsStore>().get_bool("General", "EnableMultiRbx");
    let tracker = platform::macos::tracker();
    let tracked = tracker.get_all();
    if exit_cleanup_plan(multi_on, tracked.len()) == ExitCleanup::Nothing {
        return;
    }
    for entry in &tracked {
        tracker.untrack(entry.user_id);
    }
    if let Err(e) = platform::macos::disable_multi_roblox() {
        eprintln!("Could not release the Multi Roblox lock: {e}");
    }
}

/// Ao fechar: grava a lista de contas se a última gravação tinha falhado (a
/// memória pode ter uma senha ou um cookie que o disco não tem). Sem falha
/// pendente não grava nada.
fn flush_accounts_on_exit(app: &AppHandle<Wry>) {
    let Some(store) = app.try_state::<AccountStore>() else {
        return;
    };
    match store.flush_unsaved_on_exit() {
        Some(Ok(())) => eprintln!("Saved the pending account changes before closing"),
        Some(Err(e)) => eprintln!("Could not save the pending account changes before closing: {e}"),
        None => {}
    }
}

/// Os ganchos de saída rodaram? O Tauri manda `ExitRequested` e depois `Exit`;
/// o que estiver aqui roda uma vez só, no primeiro dos dois que chegar.
static EXIT_HOOKS_DONE: AtomicBool = AtomicBool::new(false);

/// Tudo o que o app desfaz ao fechar, nesta ordem. Nada aqui fecha cliente do
/// Roblox: o mais forte é parar um **instalador** segurado sem resposta.
fn on_app_exit(app: &AppHandle<Wry>) {
    if EXIT_HOOKS_DONE.swap(true, Ordering::SeqCst) {
        return;
    }
    // Foto dos clientes abertos, antes de qualquer gancho (eles esvaziam o
    // rastreamento). Só registra: `ExitCensus.log` (commands/exit_census.rs).
    #[cfg(target_os = "windows")]
    let census = if exit_census_wanted(EXITING_FOR_UPDATE.load(Ordering::SeqCst)) {
        exit_census_snapshot()
    } else {
        // Saída para instalar atualização: o instalador reabre o app já; sem espera.
        Vec::new()
    };
    #[cfg(target_os = "windows")]
    let mut touches = ExitTouches::default();
    // Primeiro: gravação de contas que falhou e ainda não foi refeita. Não
    // fecha nada, só grava (RAM+ item B).
    flush_accounts_on_exit(app);
    python::shutdown_on_exit();
    live_cleanup();
    session_preview_cleanup();
    // O foco e o controle de CPU leem o rastreamento: vêm antes da limpeza
    // do Multi Roblox, que o esvazia.
    #[cfg(target_os = "windows")]
    {
        (touches.follow, touches.audio, touches.frames) = release_focus_follow_on_exit(app);
        // O teste do "medir ao vivo" em andamento volta antes de o controle de CPU soltar os clientes.
        touches.measure = live_measure_release_on_exit(app);
        touches.cpu = release_cpu_control_on_exit(app);
        restore_roblox_settings_on_exit(app);
        cleanup_multi_roblox_on_exit(app);
    }
    flush_usage_on_exit();
    #[cfg(target_os = "windows")]
    {
        keep_awake_release_on_exit();
        stop_held_installers_on_exit();
    }
    #[cfg(target_os = "macos")]
    cleanup_multi_roblox_on_exit(app);
    app.state::<chromium::ChromiumManager>().close_login_session();
    // Por último: espera um pouco e anota quem continua aberto.
    #[cfg(target_os = "windows")]
    exit_census_finish(app, census, &touches);
}

/// Estado do safe mode de vídeo como a tela recebe (`WebviewSafeModeState` em
/// `src/types.ts`).
#[derive(Serialize, Clone, Copy, Debug)]
struct SafeModeReport {
    /// Este boot está sem aceleração de vídeo.
    active: bool,
    /// A próxima abertura também vem em safe mode.
    sticky: bool,
}

/// A tela pintou o primeiro quadro: o watchdog do WebView2 pode descansar.
#[tauri::command]
fn frontend_painted() {
    #[cfg(target_os = "windows")]
    webview_recovery::mark_painted();
}

#[tauri::command]
fn get_webview_safe_mode() -> SafeModeReport {
    #[cfg(target_os = "windows")]
    {
        let now = webview_recovery::current_state();
        SafeModeReport { active: now.active, sticky: now.sticky }
    }
    #[cfg(not(target_os = "windows"))]
    {
        SafeModeReport { active: false, sticky: false }
    }
}

/// Sai do safe mode a pedido: apaga o marcador e reabre o app (as opções do
/// WebView2 deste boot já foram entregues e só valem de novo reabrindo).
#[tauri::command]
fn leave_webview_safe_mode(app: AppHandle<Wry>) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        webview_recovery::leave_safe_mode()?;
        // `restart()` não manda `RunEvent::Exit`: grava antes o pendente das contas.
        flush_accounts_on_exit(&app);
        app.restart();
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = app;
        Ok(())
    }
}

/// "Iniciar com o Windows". A entrada guarda o nome de antes do rebrand: com o
/// nome novo, quem já tinha a opção ligada ficaria com duas
/// (docs/rebrand-multialt.md).
fn autostart_plugin() -> tauri::plugin::TauriPlugin<Wry> {
    // `--autostart`: o app sabe que foi o Windows que o abriu
    // (commands/autostart_args.rs, preset de inicialização).
    tauri_plugin_autostart::Builder::new()
        .app_name("Roblox Account Manager")
        .arg(AUTOSTART_ARG)
        .build()
}

/// Janela do app numa cópia de teste (pasta de dados forçada): perfil do
/// WebView2 dentro da pasta dela, para o teste nunca mexer no localStorage do
/// app do dono. No app normal não muda nada.
pub(crate) fn with_test_webview_profile<'a, R: tauri::Runtime, M: Manager<R>>(
    builder: tauri::WebviewWindowBuilder<'a, R, M>,
) -> tauri::WebviewWindowBuilder<'a, R, M> {
    match data::settings::forced_webview_base() {
        Some(base) => builder.data_directory(base.join("EBWebView")),
        None => builder,
    }
}

/// A janela principal. Sai do tauri.conf.json (`create: false`) e é criada
/// aqui para passar por [`with_test_webview_profile`].
fn create_main_window(app: &AppHandle) -> tauri::Result<()> {
    let config = app
        .config()
        .app
        .windows
        .iter()
        .find(|w| w.label == "main")
        .cloned()
        .expect("tauri.conf.json has the main window");
    let builder = with_test_webview_profile(tauri::WebviewWindowBuilder::from_config(app, &config)?);
    // Cópia de teste dirigida por um driver (E2E, boot check): a janela nasce sem foco e é minimizada logo em
    // seguida, para o teste nunca ficar na frente de quem está jogando. Sem a variável, nada muda.
    let minimized = test_minimized_requested(std::env::var_os(TEST_MINIMIZED_ENV).as_deref(), data::settings::data_dir_is_forced());
    let builder = if minimized { builder.focused(false) } else { builder };
    let window = builder.build()?;
    if minimized {
        let _ = window.minimize();
    }
    Ok(())
}

/// Variável que só os drivers de teste ligam (`.github/scripts/spawn-minimized.mjs`).
const TEST_MINIMIZED_ENV: &str = "MULTIALT_TEST_MINIMIZED";

/// A janela principal abre minimizada e sem foco? Só com `MULTIALT_TEST_MINIMIZED=1` **e** a pasta de dados
/// forçada (`RAM_DATA_DIR`, ou seja, uma cópia de teste): num app de verdade, a variável sozinha não faz nada.
fn test_minimized_requested(flag: Option<&std::ffi::OsStr>, data_dir_forced: bool) -> bool {
    data_dir_forced && flag.is_some_and(|v| v == "1")
}

#[cfg(test)]
mod test_minimized_tests {
    use super::test_minimized_requested;
    use std::ffi::OsStr;

    #[test]
    fn only_a_forced_data_folder_with_the_flag_set_to_1_opens_minimized() {
        assert!(test_minimized_requested(Some(OsStr::new("1")), true));
        assert!(!test_minimized_requested(Some(OsStr::new("1")), false), "an installed app ignores the variable");
        assert!(!test_minimized_requested(None, true));
        assert!(!test_minimized_requested(Some(OsStr::new("0")), true));
        assert!(!test_minimized_requested(Some(OsStr::new("")), true));
    }
}

/// O contexto do app (config, ícones, telas embutidas): um só, para o app e
/// para a tela de desinstalação — a macro embute o frontend inteiro no exe.
fn app_context() -> tauri::Context<Wry> {
    tauri::generate_context!()
}

/// Sobe o app. Chamado pelo `main.rs`.
pub fn run() {
    // `MultiAlt.exe --uninstall`: só a tela de desinstalação, antes de
    // qualquer outra coisa (nem as contas são carregadas). Ver
    // docs/features/uninstall.md.
    if uninstall::app::wants_uninstall(&std::env::args().collect::<Vec<_>>()) {
        uninstall::app::run_uninstall_app(app_context());
        return;
    }
    // `--quit-for-uninstall` sem outra cópia aberta: não há o que fechar (com
    // uma aberta, o plugin de instância única entrega o pedido a ela).
    if uninstall::app::nothing_to_quit_for_uninstall(&std::env::args().collect::<Vec<_>>()) {
        return;
    }
    // Última chance de ajustar os argumentos do WebView2 (safe mode de vídeo).
    #[cfg(target_os = "windows")]
    crate::webview_recovery::prepare_environment();
    crypto::init();

    // O cofre ilegível ou com senha não impede de abrir: a tela mostra o que
    // aconteceu e pede o que faltar.
    let accounts = AccountStore::new(get_account_data_path());
    if let Err(e) = accounts.load() {
        eprintln!("Warning: Failed to load accounts: {e}");
    }
    // Um cadastro do criador que o app fechou (ou caiu) no meio: o usuário e a
    // senha do diário viram "conta possível" no arquivo de resgate (não
    // precisa do cofre aberto), e o lembrete da tela aponta o arquivo.
    let _ = accounts.recover_pending_signups();
    match accounts.needs_password() {
        Ok(true) => eprintln!("Encrypted account file detected, password required"),
        Ok(false) => {}
        Err(e) => eprintln!("Warning: Failed to check encryption: {e}"),
    }

    let builder = tauri::Builder::default();
    // A instância única vem primeiro (exigência do plugin). A segunda
    // cópia não abre janela: devolve a primeira à frente e passa os
    // argumentos (`MultiAlt.exe --launch ...`). Com a pasta de dados forçada
    // (`RAM_DATA_DIR`: testes, driver E2E, boot check) a cópia roda sozinha:
    // nunca entrega nada ao app aberto no PC, que tem outra pasta (04/12/2026).
    let builder = if data::settings::data_dir_is_forced() {
        builder
    } else {
        builder.plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            // A tela de desinstalação pede para esta cópia fechar (caminho
            // normal: nenhum cliente do Roblox fecha junto).
            if uninstall::app::wants_quit_for_uninstall(&args) {
                app.exit(0);
                return;
            }
            show_main_window(app);
            handle_cli_args(app, &args);
        }))
    };
    let app = builder
        .plugin(
            tauri_plugin_window_state::Builder::new()
                .with_filter(ipc_guard::tracks_window_state)
                .build(),
        )
        .plugin(autostart_plugin())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        // As janelas do app só navegam dentro do app (auditoria A-03).
        .plugin(nav_guard::plugin())
        .manage(accounts)
        .manage(SettingsStore::new(get_settings_path()))
        .manage(ThemeStore::new(get_theme_path()))
        .manage(ThemePresetStore::new(get_theme_presets_path()))
        .manage(ScriptStore::new(get_scripts_path()))
        .manage(GameListsStore::new(get_game_lists_path()))
        .manage(LaunchPresetStore::new(get_launch_presets_path()))
        .manage(SessionHistoryStore::new(get_session_history_path()))
        .manage(VersionsCatalogStore::new(get_versions_catalog_path()))
        .manage(ImageCache::new())
        .manage(UpdaterRuntimeState::default())
        .manage(chromium::ChromiumManager::new())
        .on_page_load(|webview, payload| {
            // Recarregar a tela principal fecha a aba Webview aberta.
            roblox_web::on_main_page_load(webview, payload);
        })
        .setup(|app| {
            license::init();
            license::gate::reevaluate(license::now_unix(), false);
            license::spawn_refresh_loop();
            // O Console das últimas 24 h volta para a tela (e passa a ir para o arquivo).
            log_msg::init_launch_log_file(&data::settings::get_runtime_data_dir());
            // DNS seguro (Settings › App › Network) logo depois da licença (que é sempre o primeiro passo), antes das outras chamadas de rede.
            if let Ok(Some(value)) = app.state::<SettingsStore>().get(api::secure_dns::SETTING_SECTION, api::secure_dns::SETTING_KEY) {
                api::secure_dns::apply_setting(&value);
            }
            // Erros de rede com a cadeia inteira na página Console (ticket 0051), sem cookie.
            let net_app = app.handle().clone();
            api::net_diag::set_sink(Box::new(move |level, line| emit_session_log(&net_app, level, "network", line)));
            create_main_window(app.handle())?;
            // Conferir as sessões sozinho (as duas builds, ligado por padrão).
            start_session_watch(app.handle().clone());
            start_auto_checks(app.handle().clone());

            // Avatares salvos (as duas builds desde 03/12/2026).
            app.manage(AvatarStore::new(get_avatars_path()));
            // Bloco de notas (as duas builds).
            app.manage(data::notes::NotesStore::new(get_notes_path()));

            #[cfg(target_os = "windows")]
            {
                let first_frame_deadline = app.handle().clone();
                webview_recovery::start_watchdog(first_frame_deadline);
                platform::windows::set_build_install_app_handle(app.handle().clone());
            }
            data::accounts::forward_vault_key_warning(app.handle(), &app.state::<AccountStore>());
            data::accounts::watch_account_saves(app.handle(), &app.state::<AccountStore>());
            // Perfis do site (aba Webview) de contas removidas que o WebView2
            // ainda segurava: saem agora, antes de qualquer webview do site.
            roblox_web::sweep_on_start(app.handle());
            // Fecha o que a execução anterior deixou aberto antes de o
            // monitor de quedas começar a anotar.
            start_session_history(app.handle());
            #[cfg(target_os = "windows")]
            {
                start_external_client_scanner(app.handle().clone());
                start_client_health_monitor(app.handle().clone());
                start_installer_guard(app.handle().clone());
            }
            #[cfg(target_os = "windows")]
            {
                start_focus_follow_loop(app.handle().clone());
                start_grid_snap_loop();
                start_settings_restore_loop(app.handle().clone());
            }
            // `MultiAlt.exe --launch ...` com o app fechado: o pedido espera a
            // tela buscá-lo (`take_cli_command`).
            handle_cli_args(app.handle(), &std::env::args().collect::<Vec<_>>());
            // A entrada "Iniciar com o Windows" de quem já a tinha ganha o
            // `--autostart`; e, aberto por ela, o preset de inicialização (PRO)
            // espera o atraso, as contas e a licença (commands/autostart_args.rs).
            refresh_autostart_entry(app.handle());
            start_startup_preset(app.handle().clone());
            // Settings › Checks and cleanup: presos e build nova, os dois
            // intervalos opcionais (desligados por padrão; nunca no launch).
            start_cleanup_loops(app.handle().clone());
            #[cfg(target_os = "windows")]
            start_caption_color_loop(app.handle().clone());

            let settings = app.state::<SettingsStore>();
            // Perfis anônimos do navegador que sobraram: apagados sem segurar o boot.
            if !chromium::commands::keeps_browser_data(&settings) {
                let login = chromium::ChromiumManager::login_profile(app.handle());
                if let Some(profiles) = login.ok().and_then(|p| p.parent().map(Path::to_path_buf)) {
                    std::thread::spawn(move || chromium::commands::wipe_private_profiles(&profiles));
                }
            }

            // Bandeja. Sem ela o app abre do mesmo jeito (regra nº 1): a falha
            // só vai para o log.
            match build_tray_menu(app.handle()) {
                Ok(menu) => {
                    let mut tray = TrayIconBuilder::with_id(TRAY_ID)
                        .tooltip("MultiAlt")
                        .menu(&menu)
                        .show_menu_on_left_click(false)
                        .on_menu_event(|app, event| handle_tray_menu_event(app, event.id().as_ref()))
                        .on_tray_icon_event(|tray, event| {
                            if let TrayIconEvent::Click {
                                button: MouseButton::Left,
                                button_state: MouseButtonState::Up,
                                ..
                            } = event
                            {
                                show_main_window(tray.app_handle());
                            }
                        });
                    if let Some(icon) = app.default_window_icon().cloned() {
                        tray = tray.icon(icon);
                    }
                    if let Err(e) = tray.build(app) {
                        eprintln!("Tray icon unavailable: {e}");
                    }
                }
                Err(e) => eprintln!("Tray menu unavailable: {e}"),
            }

            // Handler do Play do site apontando para uma build que sumiu: volta
            // para uma instalada (sem nenhuma, só avisa no log). Nunca toca o canal.
            #[cfg(target_os = "windows")]
            tauri::async_runtime::spawn_blocking(platform::windows::repair_dangling_protocol_handler);

            // A lista de FastFlags permitidas se atualiza sozinha; o launch nunca espera.
            #[cfg(target_os = "windows")]
            tauri::async_runtime::spawn(api::fastflag_allowlist::refresh_daily());

            #[cfg(feature = "nexus")]
            if settings.get_bool("AccountControl", "StartOnLaunch") {
                let port = nexus::port_or_default(settings.get_int("AccountControl", "NexusPort"));
                let open_to_lan = settings.get_bool("AccountControl", "AllowExternalConnections");
                let handle = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    match nexus::websocket::nexus().start(port, open_to_lan, handle).await {
                        Ok(bound) => eprintln!("Nexus server started on port {bound}"),
                        Err(e) => eprintln!("Failed to start Nexus server: {e}"),
                    }
                });
            }

            #[cfg(feature = "webserver")]
            if settings.get_bool("Developer", "EnableWebServer") {
                // As lojas gerenciadas vivem até o processo acabar
                // (`managed_for_app_lifetime`, em commands/services.rs).
                let accounts = managed_for_app_lifetime(app.state::<AccountStore>().inner());
                let ini = managed_for_app_lifetime(settings.inner());
                tauri::async_runtime::spawn(async move {
                    match api::server::start(accounts, ini).await {
                        Ok(bound) => eprintln!("Web server started on port {bound}"),
                        Err(e) => eprintln!("Failed to start web server: {e}"),
                    }
                });
            }
            Ok(())
        })
        .invoke_handler(ipc_guard::guarded(tauri::generate_handler![
            // lib.rs
            frontend_painted,
            get_webview_safe_mode,
            leave_webview_safe_mode,
            // chromium/commands.rs
            chromium::commands::close_login_browser,
            chromium::commands::ensure_browser,
            chromium::commands::extract_browser_cookie,
            chromium::commands::extract_browser_login_password,
            chromium::commands::import_userpass,
            chromium::commands::is_browser_ready,
            chromium::commands::open_account_browser,
            chromium::commands::open_login_browser,
            chromium::commands::relogin_account,
            // chromium/diagnose.rs
            chromium::diagnose::run_browser_diagnostics,
            chromium::diagnose::repair_login_browser,
            // commands/account_api.rs
            batch_thumbnails,
            block_user,
            change_email,
            change_password,
            check_pin,
            check_place_access,
            get_account_email_verified,
            get_account_game_location,
            get_asset_details,
            get_asset_thumbnails,
            get_auth_ticket,
            get_avatar_headshots,
            get_blocked_users,
            get_csrf_token,
            get_online_friends,
            get_online_friends_for_accounts,
            get_outfit_details,
            get_outfits,
            get_place_details,
            get_presence,
            get_private_server_invite_privacy,
            get_private_servers,
            get_robux,
            get_server_regions,
            get_servers,
            get_universe_places,
            get_user_info,
            get_user_profile_card,
            join_game,
            join_game_instance,
            list_servers_ranked,
            lookup_user,
            parse_private_server_link_code,
            pick_server,
            purchase_product,
            quick_login_enter_code,
            quick_login_validate_code,
            refresh_cookie,
            resolve_join_link,
            search_games,
            send_friend_request,
            set_avatar,
            set_display_name,
            set_follow_privacy,
            set_private_server_invite_privacy,
            set_profile_description,
            start_server_scan,
            stop_server_scan,
            unblock_all_users,
            unblock_user,
            unlock_pin,
            validate_cookie,
            // commands/account_check.rs
            check_accounts,
            check_accounts_email,
            // commands/account_profile.rs
            get_account_age_voice,
            get_account_sessions,
            // commands/account_report.rs
            check_account_report,
            get_account_report,
            // commands/afk.rs
            afk_capture_point,
            // commands/afk_point_picker.rs
            afk_point_picker_done,
            afk_trigger_now,
            afk_note_app_activity,
            get_afk_keys,
            get_afk_mode_status,
            set_afk_accounts,
            start_afk_mode,
            stop_afk_mode,
            // commands/agreements.rs
            accept_account_terms,
            check_account_terms,
            check_accounts_terms,
            // commands/announcements.rs
            get_announcements,
            get_key_notices,
            open_announcement_link,
            // commands/auto_clicker.rs
            get_auto_clicker_status,
            start_auto_clicker,
            stop_auto_clicker,
            // commands/avatar_batch.rs
            avatar_apply_batch,
            avatar_cancel_batch,
            avatar_copy_to_accounts,
            get_avatar_batch_state,
            // commands/mods.rs
            mods_apply,
            mods_import,
            mods_inspect,
            mods_list,
            mods_remove_pack,
            mods_reorder,
            mods_restore,
            mods_set_enabled,
            // commands/notes.rs
            notes_clear_pin,
            notes_export_txt,
            notes_get,
            notes_import_txt,
            notes_lock,
            notes_save,
            notes_set_pin,
            notes_unlock,
            // commands/avatars.rs
            avatar_delete,
            avatar_free_catalog,
            avatar_list_saved,
            avatar_save,
            // commands/game_genres.rs
            get_game_genres,
            // commands/discover_charts.rs
            get_discover_sort_content,
            get_discover_sorts,
            // commands/backups.rs
            backups_info,
            create_backup,
            delete_backup,
            export_backup_accounts_txt,
            list_backups,
            open_backups_folder,
            restore_backup,
            preview_backup_restore,
            // commands/botting.rs
            add_botting_accounts,
            botting_account_action,
            get_botting_mode_status,
            set_botting_player_accounts,
            start_botting_mode,
            stop_botting_mode,
            // commands/cli.rs
            take_cli_command,
            // commands/clipboard.rs
            copy_account_secret,
            read_account_secret,
            redact_saved_secrets,
            // commands/closed_clients.rs
            dismiss_closed_client,
            get_closed_clients,
            // commands/cpu_control.rs
            get_cpu_control_info,
            // commands/live_measure.rs
            live_measure_start,
            live_measure_status,
            live_measure_cancel,
            // commands/diagnostics.rs
            diagnose_mutex_holder,
            kill_legacy_ram_processes,
            run_launch_diagnostics,
            // commands/external_clients.rs
            focus_client_window,
            get_unidentified_clients,
            identify_external_client,
            // commands/fastflag_allowlist.rs
            get_fastflag_allowlist,
            preview_fast_flags,
            // commands/friend_link.rs
            get_friend_link_state,
            make_selected_friends,
            // commands/game_page.rs
            game_page_cmd::game_page_open_link,
            game_page_cmd::get_game_page,
            game_page_cmd::get_server_player_faces,
            // commands/group_join.rs
            join_group,
            // commands/image_cache.rs
            batched_get_avatar_headshots,
            batched_get_game_icon,
            batched_get_game_info,
            batched_get_image,
            clear_image_cache,
            get_cached_thumbnail,
            invalidate_avatar_headshots,
            // commands/installer_guard.rs
            answer_roblox_installer,
            get_held_roblox_installers,
            // commands/isolation.rs
            isolation_dry_run,
            isolation_get_status,
            isolation_list_adapters,
            isolation_restore_network_identifiers,
            isolation_save,
            // commands/launch.rs
            answer_wrong_account_queue,
            arrange_windows_grid,
            cancel_account_launch,
            cancel_launch,
            cmd_apply_fps_unlock,
            cmd_disable_multi_roblox,
            cmd_enable_multi_roblox,
            cmd_get_roblox_path,
            cmd_kill_all_roblox,
            cmd_kill_roblox,
            focus_roblox_window,
            get_launch_queue,
            get_launch_log,
            clear_launch_log,
            get_cleanup_gate,
            find_stuck_processes,
            close_stuck_processes,
            measure_cleanup,
            run_cleanup,
            get_roblox_status,
            get_roblox_client_card,
            download_roblox_update,
            get_running_instances,
            launch_multiple,
            launch_roblox,
            list_display_monitors,
            next_account,
            set_launch_queue_paused,
            stop_launch_queue,
            // commands/launch_memory.rs
            answer_launch_low_memory,
            get_launch_low_memory,
            // commands/launch_presets.rs
            delete_launch_preset,
            get_launch_presets,
            save_launch_preset,
            // commands/launch_shared.rs
            answer_multi_roblox_confirm,
            answer_multi_roblox_off,
            answer_outdated_version_confirm,
            answer_roblox_build_unsupported,
            answer_roblox_update_confirm,
            answer_version_conflict_confirm,
            // commands/session_preview.rs
            session_preview_set,
            session_preview_clear,
            // commands/moderation.rs
            check_account_moderation,
            check_account_standing,
            // commands/pc_specs.rs
            get_pc_specs,
            // commands/process_usage.rs
            get_system_usage,
            // commands/platform_info.rs
            get_platform_capabilities,
            // commands/problem_report.rs
            export_roblox_logs,
            get_problem_report,
            open_problem_report_folder,
            save_problem_report,
            // commands/quick_login.rs
            add_by_quick_login_cancel,
            add_by_quick_login_poll,
            add_by_quick_login_start,
            // commands/recent_games.rs
            get_recent_games_for_accounts,
            // commands/recheck_invalid.rs
            recheck_account_session,
            // commands/reconnect.rs
            get_auto_reconnect_status,
            retry_auto_reconnect,
            stop_auto_reconnect,
            // commands/roblox_web.rs
            roblox_web::roblox_web_close,
            roblox_web::roblox_web_cool,
            roblox_web::roblox_web_go,
            roblox_web::roblox_web_leave,
            roblox_web::roblox_web_nav,
            roblox_web::roblox_web_open,
            roblox_web::roblox_web_preload,
            roblox_web::roblox_web_prewarm,
            roblox_web::roblox_web_set_bounds,
            roblox_web::roblox_web_set_theme,
            roblox_web::roblox_web_set_zoom,
            roblox_web::roblox_web_site_presence,
            // discord_presence.rs
            discord_presence::get_discord_presence_status,
            discord_presence::set_discord_presence,
            discord_presence::stop_discord_presence,
            // commands/services.rs
            add_nexus_account,
            clear_nexus_log,
            export_nexus_lua,
            find_executor_autoexec_folders,
            forget_executor_folder,
            get_nexus_accounts,
            get_nexus_elements,
            get_nexus_diagnosis,
            get_nexus_log,
            get_nexus_lua_state,
            get_nexus_status,
            get_report_environment,
            get_web_server_status,
            install_nexus_lua,
            license_open_store,
            nexus_send_command,
            nexus_test_connection,
            nexus_send_to_all,
            open_discord_invite,
            get_third_party_notices,
            open_feedback_form,
            open_repo_url,
            remove_nexus_accounts,
            set_nexus_element_value,
            set_nexus_ticked,
            get_nexus_scripts,
            save_nexus_script,
            delete_nexus_script,
            set_nexus_script_accounts,
            set_nexus_account_scripts,
            start_nexus_server,
            start_web_server,
            stop_nexus_server,
            sync_nexus_lua_autoexec,
            stop_web_server,
            sync_windows_navbar_theme,
            update_nexus_account,
            // commands/session_history.rs
            clear_session_history,
            delete_game_session,
            get_current_sessions,
            get_drop_report,
            get_game_sessions,
            get_last_places,
            get_session_history,
            resolve_root_place,
            save_history_export,
            undo_delete_game_session,
            // commands/tray.rs
            set_app_locked,
            // commands/updater.rs
            check_for_updates_with_channels,
            download_selected_update,
            get_running_feature_channel,
            install_selected_update,
            license_upgrade_to_pro,
            // commands/usage_report.rs
            clear_usage_data,
            get_usage_data,
            get_usage_summary,
            // commands/versions.rs
            versions_check_outdated,
            versions_install,
            versions_list_installed,
            versions_list_remote,
            versions_open_folder,
            versions_set_account_override,
            versions_set_default,
            versions_set_label,
            versions_set_keep_outdated,
            versions_uninstall,
            // commands/watcher.rs
            start_watcher,
            stop_watcher,
            // commands/window_checkup.rs
            plan_window_grid,
            run_window_checkup,
            // commands/window_layout.rs
            set_account_window_placement,
            undo_window_arrange,
            window_arrange_undo_available,
            bring_all_windows_to_front,
            set_account_window_shrunk,
            account_window_shrunk,
            // commands/window_minimize.rs
            minimize_all_except,
            // commands/window_snapshot.rs
            window_snapshot,
            // data/accounts/commands.rs
            data::accounts::add_account,
            data::accounts::apply_password_import,
            data::accounts::export_accounts_with_password,
            data::accounts::export_accounts_without_password,
            data::accounts::forget_remembered_unlock,
            data::accounts::get_accounts,
            data::accounts::get_new_accounts_save_state,
            data::accounts::import_old_account_data,
            data::accounts::is_accounts_encrypted,
            data::accounts::needs_password,
            data::accounts::preview_password_import,
            data::accounts::remembered_unlock_state,
            data::accounts::remove_account,
            data::accounts::remove_accounts,
            data::accounts::rename_group,
            data::accounts::reorder_accounts,
            data::accounts::save_accounts,
            data::accounts::set_encryption_password,
            data::accounts::start_over_forgotten_password,
            data::accounts::try_remembered_unlock,
            data::accounts::undo_remove_accounts,
            data::accounts::unlock_accounts,
            data::accounts::update_account,
            data::accounts::set_main_account,
            data::accounts::vault_key_warning,
            data::accounts::account_save_failure,
            data::accounts::retry_account_save,
            data::accounts::verify_app_password,
            // data/game_lists.rs
            data::game_lists::get_game_lists,
            data::game_lists::save_game_lists,
            // data/scripts.rs
            data::scripts::delete_script,
            data::scripts::get_scripts,
            data::scripts::save_script,
            // data/settings/commands.rs
            data::settings::delete_theme_preset,
            data::settings::export_theme_preset_file,
            data::settings::get_all_settings,
            data::settings::get_setting,
            data::settings::get_theme,
            data::settings::get_theme_presets,
            data::settings::import_theme_font_asset,
            data::settings::import_theme_font_bytes,
            data::settings::import_theme_preset_bytes,
            data::settings::import_theme_preset_file,
            data::settings::resolve_theme_font_asset,
            data::settings::save_theme_preset,
            data::settings::update_setting,
            data::settings::update_theme,
            // data/settings/reset.rs
            data::settings::reset_settings_to_default,
            data::settings::undo_settings_reset,
            // data/settings/share_code.rs
            data::settings::export_settings_code,
            data::settings::preview_settings_code,
            data::settings::apply_settings_code,
            // license/commands.rs
            license::commands::license_activate,
            license::commands::license_refresh,
            license::commands::license_status,
            // uninstall/app.rs
            uninstall::app::start_uninstall,
            // python/commands.rs
            python::commands::python_clear_dashboard,
            python::commands::python_create_script,
            python::commands::python_delete_script,
            python::commands::python_fs_create,
            python::commands::python_fs_delete,
            python::commands::python_fs_read,
            python::commands::python_fs_read_image,
            python::commands::python_fs_rename,
            python::commands::python_fs_tree,
            python::commands::python_fs_write,
            python::commands::python_get_dashboard,
            python::commands::python_get_logs,
            python::commands::python_get_run_configs,
            python::commands::python_inspector_capture,
            python::commands::python_install_runtime,
            python::commands::python_list_default_blocks,
            python::commands::python_list_global_functions,
            python::commands::python_list_runs,
            python::commands::python_list_scripts,
            python::commands::python_open_in_editor,
            python::commands::python_open_workspace_folder,
            python::commands::python_read_default_block,
            python::commands::python_read_script,
            python::commands::python_reinstall_runtime,
            python::commands::python_restore_default_block,
            python::commands::python_runtime_status,
            python::commands::python_save_asset,
            python::commands::python_save_run_config,
            python::commands::python_set_developer_mode,
            python::commands::python_start_run,
            python::commands::python_stop_all_runs,
            python::commands::python_stop_run,
            python::commands::python_workspace_info,
            python::commands::python_write_default_block,
            python::commands::python_write_script,
        ]))
        .build(app_context())
        .expect("error while building the MultiAlt app");

    // Fechar a janela principal encerra o app; os ganchos de saída rodam no
    // primeiro destes dois eventos.
    app.run(|app, event| match event {
        tauri::RunEvent::ExitRequested { .. } => on_app_exit(app),
        tauri::RunEvent::Exit => on_app_exit(app),
        _ => {}
    });
}

// Contrato do lote B17 (docs/gpl-rewrite/specs/B17-lib-rs.md, §10). Fica no fim.
#[cfg(test)]
#[path = "commands/__contract__/b17_lib_contract_tests.rs"]
mod b17_lib_contract_tests;
