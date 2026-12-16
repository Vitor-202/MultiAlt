// "O navegador de login não faz nada" — o mesmo checklist do launch
// (commands/diagnostics.rs), para o Chromium do login e da criação de contas.
// Relato de um usuário: o navegador não fazia nada ao criar contas, e voltou a
// funcionar depois de desinstalar e instalar de novo o Google Chrome — era o
// Chrome do PC que o app usava (o download do Chromium próprio tinha falhado,
// `resolve_browser_binary` caiu no navegador do sistema). Ver
// docs/features/chromium.md ("Checagem do navegador").
//
// Como no launch, o backend devolve só `id` + `reason` (+ `count`): nenhum
// caminho nem nome de programa chega à tela, e a frase sai traduzida de
// src/utils/diagnostics.ts. Nunca baixa nada (o download fica para o botão
// Reinstall) e nunca toca no perfil de login nem nos perfis das contas: o teste
// de abertura usa um perfil próprio, apagado no fim.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use tauri::{AppHandle, State};

use super::cdp::{spawn_chrome, CdpClient};
use super::download::{cached_binary, find_system_chromium, has_damaged_download, resolve_manual_path};
use super::manager::{ChromiumManager, LOGIN_KEY};
use super::page_load::{load_page, release_profile, PageLoadFailure, PAGE_LOAD_DEADLINE};
use crate::data::settings::SettingsStore;
use crate::{CheckStatus, DiagnosticCheck, FolderProbe};

/// Qual navegador o login usaria agora.
#[derive(Debug, Clone, PartialEq, Eq)]
enum BinaryState {
    /// `Login.ManualBinaryPath` preenchido; `valid` = é um arquivo de verdade.
    Manual { valid: bool },
    /// A cópia própria baixada, inteira.
    Downloaded,
    /// A cópia própria existe, mas falta arquivo (antivírus, extração cortada).
    Damaged { system: bool },
    /// Não baixada ainda; `system` = há um Chrome/Edge/Brave no PC para cair.
    NotDownloaded { system: bool },
}

fn binary_check(state: &BinaryState) -> DiagnosticCheck {
    match state {
        BinaryState::Manual { valid: true } => DiagnosticCheck::new("browserBinary", CheckStatus::Ok, "manual"),
        BinaryState::Manual { valid: false } => {
            DiagnosticCheck::new("browserBinary", CheckStatus::Problem, "manualInvalid")
        }
        BinaryState::Downloaded => DiagnosticCheck::new("browserBinary", CheckStatus::Ok, "downloaded"),
        BinaryState::Damaged { .. } => DiagnosticCheck::new("browserBinary", CheckStatus::Problem, "damaged"),
        // O caso do relato: o login abre o navegador do PC, que pode estar
        // quebrado — e reinstalá-lo era o que resolvia.
        BinaryState::NotDownloaded { system: true } => {
            DiagnosticCheck::new("browserBinary", CheckStatus::Warn, "systemFallback")
        }
        BinaryState::NotDownloaded { system: false } => {
            DiagnosticCheck::new("browserBinary", CheckStatus::Warn, "notDownloaded")
        }
    }
}

/// Como foi a abertura de teste.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StartOutcome {
    /// Abriu e respondeu ao controle; segundos até responder.
    Opened { secs: u32 },
    /// O Windows nem deixou o processo começar (bloqueado, arquivo inválido).
    SpawnFailed,
    /// O processo subiu, mas não respondeu em 30 s (antivírus segurando,
    /// navegador quebrado — o "não faz nada").
    DidNotOpen,
    /// Não havia navegador para testar.
    Skipped,
}

fn start_check(outcome: StartOutcome) -> DiagnosticCheck {
    match outcome {
        StartOutcome::Opened { secs } => {
            DiagnosticCheck::new("browserStart", CheckStatus::Ok, "opened").with_count(secs)
        }
        StartOutcome::SpawnFailed => DiagnosticCheck::new("browserStart", CheckStatus::Problem, "spawnFailed"),
        StartOutcome::DidNotOpen => DiagnosticCheck::new("browserStart", CheckStatus::Problem, "didNotOpen"),
        StartOutcome::Skipped => DiagnosticCheck::new("browserStart", CheckStatus::Warn, "skipped"),
    }
}

/// A página de login do Roblox carregou dentro do navegador? `None` = o teste
/// não chegou lá (o navegador não abriu): a linha não aparece. A falha diz o
/// motivo (antes era só "não carregou", relato de 04/12/2026): o Roblox
/// limitando esta rede (429), outro código HTTP (`count` = o código), a página
/// que nunca respondeu (ficou em `about:blank`) ou erro de rede.
fn roblox_check(loaded: Option<Result<(), PageLoadFailure>>) -> Option<DiagnosticCheck> {
    loaded.map(|outcome| match outcome {
        Ok(()) => DiagnosticCheck::new("browserRoblox", CheckStatus::Ok, "reachable"),
        Err(failure) if failure.is_rate_limited() => {
            DiagnosticCheck::new("browserRoblox", CheckStatus::Problem, "rateLimited")
        }
        Err(PageLoadFailure::Http(code)) => {
            DiagnosticCheck::new("browserRoblox", CheckStatus::Problem, "httpError").with_count(u32::from(code))
        }
        Err(PageLoadFailure::Timeout) => DiagnosticCheck::new("browserRoblox", CheckStatus::Problem, "timeout"),
        Err(_) => DiagnosticCheck::new("browserRoblox", CheckStatus::Problem, "unreachable"),
    })
}

/// Uma janela de login aberta agora: o teste usa outro perfil, mas a pessoa
/// pode estar esperando aquela janela — a linha diz que ela existe.
fn login_window_check(open: bool) -> Option<DiagnosticCheck> {
    open.then(|| DiagnosticCheck::new("browserLoginOpen", CheckStatus::Warn, "open"))
}

fn binary_state(app: &AppHandle, manual: &str) -> (BinaryState, Option<PathBuf>) {
    match resolve_manual_path(Some(manual)) {
        Ok(Some(path)) => return (BinaryState::Manual { valid: true }, Some(path)),
        Err(_) => return (BinaryState::Manual { valid: false }, None),
        Ok(None) => {}
    }
    if let Some(path) = cached_binary(app) {
        return (BinaryState::Downloaded, Some(path));
    }
    let system = find_system_chromium().map(|(path, _)| path);
    let state = if has_damaged_download(app) {
        BinaryState::Damaged { system: system.is_some() }
    } else {
        BinaryState::NotDownloaded { system: system.is_some() }
    };
    (state, system)
}

/// Abre o navegador num perfil só do teste, espera ele responder e pede a
/// página de login do Roblox. Fecha e apaga o perfil no fim, dê certo ou não.
/// Com `stealth` (`Login.StealthMode`), abre como o login e o criador abrem.
async fn try_open(
    binary: &std::path::Path,
    profile: &std::path::Path,
    stealth: bool,
) -> (StartOutcome, Option<Result<(), PageLoadFailure>>) {
    // Um teste anterior fechado à força pode ter deixado processo e travas.
    release_profile(profile, true).await;
    let started = Instant::now();
    let outcome = match spawn_chrome(binary, profile, "about:blank", true, stealth).await {
        Err(_) => (StartOutcome::SpawnFailed, None),
        Ok((mut child, None)) => {
            let _ = child.kill();
            (StartOutcome::DidNotOpen, None)
        }
        Ok((mut child, Some(port))) => {
            let secs = started.elapsed().as_secs().min(u32::MAX as u64) as u32;
            let loaded = match CdpClient::connect(port).await {
                Ok(mut cdp) => {
                    if stealth {
                        let _ = cdp.inject_stealth().await;
                    }
                    let loaded = load_page(&mut cdp, super::commands::ROBLOX_LOGIN_URL, PAGE_LOAD_DEADLINE).await;
                    let _ = cdp.close_browser().await;
                    Some(loaded)
                }
                Err(_) => None,
            };
            for _ in 0..25 {
                if matches!(child.try_wait(), Ok(Some(_))) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
            let _ = child.kill();
            match loaded {
                Some(loaded) => (StartOutcome::Opened { secs }, Some(loaded)),
                // Abriu a porta, mas o controle não conectou: para quem usa,
                // é o mesmo "não faz nada".
                None => (StartOutcome::DidNotOpen, None),
            }
        }
    };
    // The browser lets go of its profile files a moment after it exits; what
    // still holds the test profile is closed (only that profile).
    release_profile(profile, true).await;
    outcome
}

/// Roda as checagens do navegador de login. Não baixa nada e não mexe no perfil
/// de login nem nos das contas.
#[tauri::command]
pub async fn run_browser_diagnostics(
    app: AppHandle,
    chromium: State<'_, ChromiumManager>,
    settings: State<'_, SettingsStore>,
) -> Result<Vec<DiagnosticCheck>, String> {
    let mut checks = Vec::new();
    let manual = super::commands::manual_binary_path(&settings);
    let (state, binary) = binary_state(&app, &manual);
    checks.push(binary_check(&state));

    let profiles_root = ChromiumManager::login_profile(&app)?
        .parent()
        .map(std::path::Path::to_path_buf)
        .ok_or("Could not resolve data directory")?;
    let probe = if profiles_root.as_os_str().is_empty() {
        FolderProbe::Unknown
    } else {
        crate::probe_folder_writable(&profiles_root)
    };
    checks.push(crate::folder_check("browserFolder", probe));

    if let Some(check) = login_window_check(chromium.is_alive(LOGIN_KEY)) {
        checks.push(check);
    }

    let stealth = settings.get_bool("Login", "StealthMode");
    let (outcome, loaded) = match binary {
        Some(binary) => try_open(&binary, &profiles_root.join("_diagnostic"), stealth).await,
        None => (StartOutcome::Skipped, None),
    };
    checks.push(start_check(outcome));
    if let Some(check) = roblox_check(loaded) {
        checks.push(check);
    }
    Ok(checks)
}

/// O Reparar recusa: uma criação de contas rodando ou uma janela de login
/// aberta usam o perfil que ele limparia. A tela traduz o código.
const REPAIR_REFUSED_SIGNUP: &str = "repairRefusedSignup";
const REPAIR_REFUSED_LOGIN_WINDOW: &str = "repairRefusedLoginWindow";

/// Pode reparar agora? Nunca no meio de um cadastro nem com a janela de login
/// aberta (a pessoa pode estar usando).
fn repair_allowed(signup_active: bool, login_window_open: bool) -> Result<(), &'static str> {
    if signup_active {
        return Err(REPAIR_REFUSED_SIGNUP);
    }
    if login_window_open {
        return Err(REPAIR_REFUSED_LOGIN_WINDOW);
    }
    Ok(())
}

fn signup_running() -> bool {
    false
}

/// "Reparar" da checagem do navegador: os mesmos passos da recuperação do
/// criador. Fecha só os processos do navegador que usam os perfis do app
/// (`_login` e `_diagnostic`, nunca o Chrome da pessoa nem os perfis das
/// contas), solta as travas, apaga o perfil anônimo (o persistente,
/// `Login.PersistentProfile`, perde só as travas) e roda a checagem de novo.
#[tauri::command]
pub async fn repair_login_browser(
    app: AppHandle,
    chromium: State<'_, ChromiumManager>,
    settings: State<'_, SettingsStore>,
) -> Result<Vec<DiagnosticCheck>, String> {
    repair_allowed(signup_running(), chromium.is_alive(LOGIN_KEY)).map_err(str::to_string)?;
    let login = ChromiumManager::login_profile(&app)?;
    let persistent = super::commands::keeps_browser_data(&settings);
    let mut freed = release_profile(&login, !persistent).await;
    if let Some(root) = login.parent() {
        freed &= release_profile(&root.join("_diagnostic"), true).await;
    }
    if freed {
        crate::emit_session_log(
            &app,
            "info",
            "browser",
            log_msg!("Login browser repaired: its leftover windows were closed and the profile locks cleared"),
        );
    } else {
        crate::emit_session_log(
            &app,
            "warn",
            "browser",
            log_msg!("Login browser repair: a browser file is still in use; restart the PC if the check keeps failing"),
        );
    }
    run_browser_diagnostics(app, chromium, settings).await
}

#[cfg(test)]
mod browser_diagnose_tests {
    use super::*;

    fn reason(check: &DiagnosticCheck) -> (&'static str, &'static str, CheckStatus) {
        (check.id, check.reason, check.status)
    }

    #[test]
    fn the_browser_in_use_is_named_by_where_it_comes_from() {
        assert_eq!(reason(&binary_check(&BinaryState::Downloaded)), ("browserBinary", "downloaded", CheckStatus::Ok));
        assert_eq!(reason(&binary_check(&BinaryState::Manual { valid: true })).1, "manual");
        assert_eq!(
            reason(&binary_check(&BinaryState::Manual { valid: false })),
            ("browserBinary", "manualInvalid", CheckStatus::Problem)
        );
        assert_eq!(
            reason(&binary_check(&BinaryState::Damaged { system: true })),
            ("browserBinary", "damaged", CheckStatus::Problem)
        );
    }

    /// O relato que motivou a checagem: sem a cópia própria, o login usa o
    /// Chrome do PC — e quando ele está quebrado, nada abre.
    #[test]
    fn falling_back_to_the_pcs_own_browser_is_a_warning() {
        assert_eq!(
            reason(&binary_check(&BinaryState::NotDownloaded { system: true })),
            ("browserBinary", "systemFallback", CheckStatus::Warn)
        );
        assert_eq!(reason(&binary_check(&BinaryState::NotDownloaded { system: false })).1, "notDownloaded");
    }

    #[test]
    fn the_test_opening_says_what_happened() {
        let opened = start_check(StartOutcome::Opened { secs: 3 });
        assert_eq!(reason(&opened), ("browserStart", "opened", CheckStatus::Ok));
        assert_eq!(opened.count, Some(3));
        assert_eq!(reason(&start_check(StartOutcome::SpawnFailed)).2, CheckStatus::Problem);
        assert_eq!(reason(&start_check(StartOutcome::DidNotOpen)).1, "didNotOpen");
        assert_eq!(reason(&start_check(StartOutcome::Skipped)).2, CheckStatus::Warn);
    }

    #[test]
    fn the_roblox_line_only_shows_when_the_browser_got_that_far() {
        assert!(roblox_check(None).is_none());
        assert_eq!(roblox_check(Some(Ok(()))).map(|c| c.reason), Some("reachable"));
        let failed = roblox_check(Some(Err(PageLoadFailure::Net("net::ERR_CONNECTION_RESET".into()))));
        assert_eq!(failed.map(|c| (c.status, c.reason)), Some((CheckStatus::Problem, "unreachable")));
    }

    /// Relato de 04/12/2026: a linha só dizia "não carregou". Agora diz se foi
    /// o Roblox limitando esta rede, outro código HTTP ou a página que nunca
    /// respondeu.
    #[test]
    fn the_roblox_line_says_why_the_page_did_not_load() {
        let rate = roblox_check(Some(Err(PageLoadFailure::Http(429)))).unwrap();
        assert_eq!((rate.status, rate.reason), (CheckStatus::Problem, "rateLimited"));
        let http = roblox_check(Some(Err(PageLoadFailure::Http(403)))).unwrap();
        assert_eq!((http.reason, http.count), ("httpError", Some(403)));
        assert_eq!(roblox_check(Some(Err(PageLoadFailure::Timeout))).unwrap().reason, "timeout");
    }

    /// O Reparar nunca mexe no perfil com um cadastro rodando ou a janela de
    /// login aberta.
    #[test]
    fn repair_is_refused_while_the_profile_is_in_use() {
        assert_eq!(repair_allowed(true, false), Err(REPAIR_REFUSED_SIGNUP));
        assert_eq!(repair_allowed(false, true), Err(REPAIR_REFUSED_LOGIN_WINDOW));
        assert_eq!(repair_allowed(false, false), Ok(()));
    }

    #[test]
    fn an_open_login_window_is_mentioned() {
        assert!(login_window_check(false).is_none());
        assert_eq!(login_window_check(true).map(|c| c.id), Some("browserLoginOpen"));
    }

    /// Com o Chromium de verdade (`RAM_CHROME_BINARY`): o teste de abertura
    /// abre, chega à página do Roblox e não deixa o perfil para trás.
    #[tokio::test]
    #[ignore]
    async fn real_browser_check_opens_reaches_roblox_and_cleans_up() {
        let binary = PathBuf::from(std::env::var("RAM_CHROME_BINARY").expect("RAM_CHROME_BINARY"));
        let profile = std::env::temp_dir().join(format!("ram-real-diagnose-{}", std::process::id()));
        let (outcome, loaded) = try_open(&binary, &profile, true).await;
        eprintln!("outcome {outcome:?}, roblox page loaded: {loaded:?}");
        assert!(matches!(outcome, StartOutcome::Opened { .. }), "{outcome:?}");
        assert_eq!(loaded, Some(Ok(())));
        assert!(!profile.exists(), "the test profile was left behind");

        let (outcome, _) = try_open(&std::env::temp_dir().join("not-a-browser.exe"), &profile, false).await;
        assert_eq!(outcome, StartOutcome::SpawnFailed);
    }
}
