// Guarda do instalador do Roblox (ideia 61, pedido do dono: modal de
// confirmação). Ver docs/features/installer-guard.md.
//
// O instalador/atualizador do Roblox Player fecha **todos** os clientes abertos
// quando roda. Quando o app o vê começar com contas abertas, segura o processo
// (suspende) e pergunta: "Install now" (retoma) ou "Not now" (encerra o
// instalador; nenhum cliente fecha). Sem cliente aberto, não faz nada.
// Nunca reescreve o handler do protocolo, nunca fecha cliente.

/// De quanto em quanto tempo o app procura o instalador com contas abertas.
/// O instalador fecha os clientes logo que começa; 250 ms é o mesmo ritmo de
/// outro gerenciador que o barra (Foxems/LRAM, `GuardInstaller`).
const INSTALLER_GUARD_FAST_POLL: std::time::Duration = std::time::Duration::from_millis(250);

/// Sem conta aberta não há o que proteger: só arruma o estado, devagar.
const INSTALLER_GUARD_IDLE_POLL: std::time::Duration = std::time::Duration::from_secs(2);

/// Depois do "Install now", o instalador se recopia para o Temp e continua de
/// lá num processo novo (ver o doc): durante isto, instalador nenhum é
/// segurado de novo.
const INSTALLER_ALLOW_WINDOW: std::time::Duration = std::time::Duration::from_secs(10 * 60);

/// Um instalador segurado, como a tela o mostra (`roblox-installer-held`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct HeldInstaller {
    pid: u32,
    name: String,
    /// Quantos clientes do Roblox estão abertos (todos fechariam).
    clients: usize,
}

/// O que o guarda faz numa passada.
#[derive(Debug, Clone, PartialEq, Eq)]
enum InstallerGuardAction {
    /// Segurar este instalador e perguntar.
    Hold { pid: u32, name: String },
    /// Este instalador segurado saiu sozinho: tirar da tela.
    Gone { pid: u32 },
}

/// Estado puro do guarda (sem Windows): quem está segurado e quem a pessoa
/// já liberou.
#[derive(Debug, Default)]
struct InstallerGuard {
    held: Vec<HeldInstaller>,
    /// Pids que o app já tratou (liberados ou que não deu para segurar):
    /// não pergunta de novo pelo mesmo processo.
    handled: std::collections::HashSet<u32>,
    /// "Install now" vale para os instaladores que aparecerem até aqui.
    allow_until: Option<std::time::Instant>,
}

impl InstallerGuard {
    /// Uma passada: `installers` rodando agora, `tracked_clients` contas
    /// abertas que o app acompanha. Sem conta aberta, deixa rodar.
    fn step(
        &mut self,
        installers: &[(u32, String)],
        tracked_clients: usize,
        now: std::time::Instant,
    ) -> Vec<InstallerGuardAction> {
        let mut actions = Vec::new();
        let running: std::collections::HashSet<u32> = installers.iter().map(|(pid, _)| *pid).collect();
        // Quem saiu sozinho (a pessoa fechou, ou ele terminou) sai da tela.
        self.held.retain(|held| {
            let alive = running.contains(&held.pid);
            if !alive {
                actions.push(InstallerGuardAction::Gone { pid: held.pid });
            }
            alive
        });
        self.handled.retain(|pid| running.contains(pid));
        let allowed = self.allow_until.is_some_and(|until| now < until);
        if !allowed {
            self.allow_until = None;
        }
        for (pid, name) in installers {
            let known = self.handled.contains(pid) || self.held.iter().any(|h| h.pid == *pid);
            if known {
                continue;
            }
            if tracked_clients == 0 || allowed {
                // Nenhuma conta aberta (ou a pessoa mandou instalar): deixa rodar.
                self.handled.insert(*pid);
                continue;
            }
            actions.push(InstallerGuardAction::Hold { pid: *pid, name: name.clone() });
        }
        actions
    }

    /// O instalador foi segurado: entra na tela.
    fn held(&mut self, installer: HeldInstaller) {
        self.held.retain(|h| h.pid != installer.pid);
        self.held.push(installer);
    }

    /// Não deu para segurar (acesso negado, já saiu): não tenta de novo.
    fn could_not_hold(&mut self, pid: u32) {
        self.handled.insert(pid);
    }

    /// Resposta da pessoa. `true` se o pid estava segurado. "Install now"
    /// abre a janela em que os próximos instaladores passam direto.
    fn answer(&mut self, pid: u32, install: bool, now: std::time::Instant) -> bool {
        let before = self.held.len();
        self.held.retain(|h| h.pid != pid);
        if self.held.len() == before {
            return false;
        }
        self.handled.insert(pid);
        if install {
            self.allow_until = Some(now + INSTALLER_ALLOW_WINDOW);
        }
        true
    }

    /// Os pids segurados, para soltar ao sair do app.
    fn take_all_held(&mut self) -> Vec<u32> {
        self.held.drain(..).map(|h| h.pid).collect()
    }

    /// Algum destes instaladores roda solto (não está segurado aqui)? O
    /// segurado está suspenso: não assume launch nenhum.
    fn installer_running_free(&self, installers: &[(u32, String)]) -> bool {
        installers.iter().any(|(pid, _)| !self.held.iter().any(|h| h.pid == *pid))
    }
}

static INSTALLER_GUARD: std::sync::LazyLock<std::sync::Mutex<InstallerGuard>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(InstallerGuard::default()));

fn with_installer_guard<R>(f: impl FnOnce(&mut InstallerGuard) -> R) -> R {
    let mut guard = INSTALLER_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    f(&mut guard)
}

/// Os instaladores segurados agora (a tela monta depois do evento).
#[tauri::command]
fn get_held_roblox_installers() -> Vec<HeldInstaller> {
    with_installer_guard(|guard| guard.held.clone())
}

/// "Install now" (`install = true`, retoma o instalador: ele fecha os
/// clientes, por escolha da pessoa) ou "Not now" (encerra o instalador;
/// nenhum cliente fecha).
#[tauri::command]
fn answer_roblox_installer(app: tauri::AppHandle, pid: u32, install: bool) -> bool {
    let answered = with_installer_guard(|guard| guard.answer(pid, install, std::time::Instant::now()));
    if !answered {
        return false;
    }
    #[cfg(target_os = "windows")]
    {
        if install {
            platform::windows::resume_installer(pid);
            emit_session_log(&app, "warn", "installer", "Roblox installer allowed: it will close the open Roblox windows");
        } else {
            platform::windows::stop_installer(pid);
            emit_session_log(&app, "info", "installer", "Roblox installer stopped: the open accounts keep playing");
        }
    }
    let _ = app.emit("roblox-installer-released", serde_json::json!({ "pid": pid }));
    true
}

/// Quantas contas que o app acompanha estão abertas agora (o tracker inclui
/// os clientes do site adotados).
#[cfg(target_os = "windows")]
fn installer_guard_tracked_clients(alive: &std::collections::HashSet<u32>) -> usize {
    platform::windows::tracker()
        .get_all()
        .iter()
        .filter(|p| alive.contains(&p.pid))
        .count()
}

/// O laço do guarda. Roda numa thread própria (só toolhelp e suspensão, nada
/// async), do começo ao fim do app.
#[cfg(target_os = "windows")]
fn start_installer_guard(app: tauri::AppHandle) {
    let _ = std::thread::Builder::new()
        .name("roblox-installer-guard".into())
        .spawn(move || loop {
            let alive: std::collections::HashSet<u32> = platform::windows::get_roblox_pids().into_iter().collect();
            // Nenhum cliente aberto: o instalador preso na pasta da versão escolhida (D1) não fecha nada; solta.
            if alive.is_empty() && platform::windows::has_installer_locks() {
                platform::windows::release_installer_locks();
            }
            let tracked = installer_guard_tracked_clients(&alive);
            let installers = platform::windows::find_roblox_installers();
            let now = std::time::Instant::now();
            let actions = with_installer_guard(|guard| guard.step(&installers, tracked, now));
            for action in actions {
                match action {
                    InstallerGuardAction::Hold { pid, name } => {
                        if platform::windows::suspend_installer(pid) {
                            let held = HeldInstaller { pid, name, clients: alive.len().max(tracked) };
                            with_installer_guard(|guard| guard.held(held.clone()));
                            emit_session_log(
                                &app,
                                "warn",
                                "installer",
                                log_msg!(
                                    "Roblox installer paused: it would close {{count}} open Roblox windows",
                                    count = held.clients
                                ),
                            );
                            let _ = app.emit("roblox-installer-held", &held);
                        } else {
                            with_installer_guard(|guard| guard.could_not_hold(pid));
                            emit_session_log(
                                &app,
                                "warn",
                                "installer",
                                "Roblox installer is running and could not be paused: it may close the open Roblox windows",
                            );
                        }
                    }
                    InstallerGuardAction::Gone { pid } => {
                        let _ = app.emit("roblox-installer-released", serde_json::json!({ "pid": pid }));
                    }
                }
            }
            let has_held = with_installer_guard(|guard| !guard.held.is_empty());
            std::thread::sleep(if tracked > 0 || has_held {
                INSTALLER_GUARD_FAST_POLL
            } else {
                INSTALLER_GUARD_IDLE_POLL
            });
        });
}

/// Ao fechar o app: um instalador segurado não pode ficar parado para sempre
/// sem ninguém para responder. Encerra (como o "Not now"): nenhum cliente fecha.
#[cfg(target_os = "windows")]
fn stop_held_installers_on_exit() {
    for pid in with_installer_guard(|guard| guard.take_all_held()) {
        platform::windows::stop_installer(pid);
    }
}

/// O que fazer com a anotação "o instalador assumiu o launch desta conta"
/// (`note_installer_handoff`, que torna do app o próximo cliente da conta).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InstallerHandoffAction {
    Note,
    Clear,
    Nothing,
}

/// Auditoria de 05/12/2026: só anota quando o launch **não** achou o PID do
/// cliente (o instalador ficou com ele). Achou: o cliente do app está
/// rastreado, e uma anotação velha da conta sai, senão um cliente aberto pelo
/// site nos 20 min seguintes viraria do app e perderia a proteção de "aberto fora".
fn installer_handoff_action(installer_running_free: bool, detected_pid: Option<u32>) -> InstallerHandoffAction {
    match (installer_running_free, detected_pid) {
        (_, Some(_)) => InstallerHandoffAction::Clear,
        (true, None) => InstallerHandoffAction::Note,
        (false, None) => InstallerHandoffAction::Nothing,
    }
}

/// Ideia 41 (c): logo depois do spawn, o instalador do Roblox está rodando —
/// o cliente pediu outra build e passou o launch para ele. Quando ele termina,
/// o Roblox abre o jogo de novo sozinho, e pode voltar como outra conta. Só
/// avisa no log da conta; com contas abertas o guarda acima já o segura.
#[cfg(target_os = "windows")]
fn warn_if_installer_took_over(app: &tauri::AppHandle, user_id: i64, detected_pid: Option<u32>, browser_tracker_id: &str) {
    // O segurado pelo guarda (suspenso) não assumiu nada: o modal dele já avisa.
    let installers = platform::windows::find_roblox_installers();
    let running_free = with_installer_guard(|guard| guard.installer_running_free(&installers));
    match installer_handoff_action(running_free, detected_pid) {
        // O cliente que o instalador reabrir para esta conta continua do app
        // (a reconexão cuida dele), não "aberto fora do app".
        InstallerHandoffAction::Note => {
            platform::windows::note_installer_handoff(user_id, chrono::Utc::now().timestamp_millis(), browser_tracker_id)
        }
        InstallerHandoffAction::Clear => platform::windows::clear_installer_handoff(user_id),
        InstallerHandoffAction::Nothing => {}
    }
    if running_free {
        emit_launch_log(
            app,
            user_id,
            "warn",
            "installer",
            "Roblox's installer took over this launch: when it finishes, Roblox may open the game again by itself, possibly as another account",
        );
    }
}

#[cfg(test)]
mod installer_guard_tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn installer(pid: u32) -> (u32, String) {
        (pid, "RobloxPlayerInstaller.exe".to_string())
    }

    #[test]
    fn with_no_account_open_the_installer_runs() {
        let mut guard = InstallerGuard::default();
        assert!(guard.step(&[installer(10)], 0, Instant::now()).is_empty());
        // E não é segurado depois, se uma conta abrir no meio: já estava rodando.
        assert!(guard.step(&[installer(10)], 2, Instant::now()).is_empty());
    }

    #[test]
    fn with_accounts_open_the_installer_is_held_once() {
        let mut guard = InstallerGuard::default();
        let now = Instant::now();
        assert_eq!(
            guard.step(&[installer(10)], 3, now),
            vec![InstallerGuardAction::Hold { pid: 10, name: "RobloxPlayerInstaller.exe".into() }]
        );
        guard.held(HeldInstaller { pid: 10, name: "RobloxPlayerInstaller.exe".into(), clients: 3 });
        assert!(guard.step(&[installer(10)], 3, now).is_empty(), "never asked twice");
    }

    #[test]
    fn install_now_lets_the_installer_relaunch_itself() {
        let mut guard = InstallerGuard::default();
        let now = Instant::now();
        guard.step(&[installer(10)], 3, now);
        guard.held(HeldInstaller { pid: 10, name: "RobloxPlayerInstaller.exe".into(), clients: 3 });
        assert!(guard.answer(10, true, now));
        // A cópia do Temp (pid novo) passa direto.
        assert!(guard.step(&[installer(11)], 3, now + Duration::from_secs(5)).is_empty());
        // Passada a janela, um instalador novo volta a perguntar.
        let later = now + INSTALLER_ALLOW_WINDOW + Duration::from_secs(1);
        assert_eq!(guard.step(&[installer(12)], 3, later).len(), 1);
    }

    #[test]
    fn not_now_does_not_open_the_allow_window() {
        let mut guard = InstallerGuard::default();
        let now = Instant::now();
        guard.step(&[installer(10)], 1, now);
        guard.held(HeldInstaller { pid: 10, name: "x".into(), clients: 1 });
        assert!(guard.answer(10, false, now));
        assert_eq!(guard.step(&[installer(20)], 1, now).len(), 1);
    }

    #[test]
    fn an_installer_that_went_away_leaves_the_screen() {
        let mut guard = InstallerGuard::default();
        let now = Instant::now();
        guard.step(&[installer(10)], 1, now);
        guard.held(HeldInstaller { pid: 10, name: "x".into(), clients: 1 });
        assert_eq!(guard.step(&[], 1, now), vec![InstallerGuardAction::Gone { pid: 10 }]);
        assert!(guard.held.is_empty());
        assert!(!guard.answer(10, true, now), "nothing left to answer");
    }

    #[test]
    fn one_that_could_not_be_held_is_not_retried() {
        let mut guard = InstallerGuard::default();
        let now = Instant::now();
        guard.step(&[installer(10)], 1, now);
        guard.could_not_hold(10);
        assert!(guard.step(&[installer(10)], 1, now).is_empty());
    }

    #[test]
    fn exit_releases_every_held_installer() {
        let mut guard = InstallerGuard::default();
        guard.held(HeldInstaller { pid: 10, name: "x".into(), clients: 1 });
        guard.held(HeldInstaller { pid: 11, name: "x".into(), clients: 1 });
        assert_eq!(guard.take_all_held(), vec![10, 11]);
        assert!(guard.held.is_empty());
    }

    /// Nada aqui reescreve o handler do protocolo nem fecha cliente: o único
    /// processo que o guarda encerra é o próprio instalador (`stop_installer`).
    /// Ideia 41 (c): o launch avulso e a fila avisam quando o instalador
    /// assumiu o launch, logo depois da espera pelo PID.
    #[test]
    fn launches_warn_when_the_installer_took_over() {
        let launch = include_str!("launch.rs");
        assert_eq!(launch.matches("warn_if_installer_took_over(").count(), 2);
    }

    /// Relato de 05/12/2026: o instalador ficou segurado (suspenso) 10 min e
    /// cada conta aberta nesse tempo ganhou "o instalador assumiu este launch",
    /// com o cliente abrindo normal. Segurado não assume nada: o aviso é só
    /// para instalador rodando solto.
    #[test]
    fn a_held_installer_did_not_take_over_the_launch() {
        let mut guard = InstallerGuard::default();
        guard.held(HeldInstaller { pid: 10, name: "x".into(), clients: 12 });
        assert!(!guard.installer_running_free(&[installer(10)]));
        assert!(guard.installer_running_free(&[installer(10), installer(11)]));
        assert!(!guard.installer_running_free(&[]));
    }

    /// Auditoria de 05/12/2026: com o PID do launch achado (o cliente do app
    /// está rastreado), anotar a passagem para o instalador fazia qualquer
    /// cliente da conta aberto nos 20 min seguintes (pelo site, por exemplo)
    /// virar do app e perder a proteção de "aberto fora". Só anota sem PID; e
    /// o cliente do app achado limpa uma anotação velha.
    #[test]
    fn the_installer_handoff_is_noted_only_when_the_launch_found_no_client() {
        assert_eq!(installer_handoff_action(true, None), InstallerHandoffAction::Note);
        assert_eq!(installer_handoff_action(true, Some(4242)), InstallerHandoffAction::Clear);
        assert_eq!(installer_handoff_action(false, Some(4242)), InstallerHandoffAction::Clear);
        assert_eq!(installer_handoff_action(false, None), InstallerHandoffAction::Nothing);
        // Os dois launches passam o PID que acharam.
        let launch = include_str!("launch.rs");
        assert!(launch.contains("warn_if_installer_took_over(&app, user_id, detected_pid, &browser_tracker_id)"));
        assert!(launch.contains("warn_if_installer_took_over(app, uid, acct_detected_pid, &browser_tracker_id)"));
    }

    #[test]
    fn the_guard_never_touches_clients_or_the_protocol_handler() {
        let source = include_str!("installer_guard.rs");
        let body = source.split("#[cfg(test)]").next().unwrap();
        for forbidden in ["kill_all_roblox", "kill_for_user", "kill_process", "roblox-player\\shell", "RegSetValue", "set_player_channel"] {
            assert!(!body.contains(forbidden), "installer guard must not use {forbidden}");
        }
    }
}
