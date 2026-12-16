//! Abrir uma página do Roblox no navegador do app sem ficar carregando para
//! sempre, dizer **por que** não abriu e recuperar o navegador sozinho.
//!
//! Relato do dono (04/12/2026): depois de 8 contas criadas e um CAPTCHA
//! fechado, o criador ficou em `about:blank` com "Não foi possível abrir a
//! página de cadastro", e a checagem do navegador dizia que a página de login
//! do Roblox não carregava. O erro de verdade do navegador era jogado fora
//! (`net::ERR_*`, resposta HTTP, ou o `Page.navigate` que nunca respondia), e
//! não havia nova tentativa. Medido com o Chromium 158 do app: uma resposta
//! que trava deixa o `Page.navigate` sem resposta por minutos (a janela fica em
//! `about:blank`); um 429/403 sem corpo volta como
//! `net::ERR_HTTP_RESPONSE_CODE_FAILURE`, e um 429 com página volta "certo" —
//! nos dois casos o código HTTP pode ser lido depois em `performance`.
//!
//! Este arquivo é das duas edições: a checagem do navegador (grátis) e o
//! criador de contas (PRO) usam as mesmas peças. Ver docs/features/chromium.md.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::Value;

use super::cdp::CdpClient;

/// Teto de uma abertura de página. O `Page.navigate` de uma resposta travada
/// não volta nunca; o comando do CDP já desiste em 20 s, e este prazo cobre o
/// resto (ler o código HTTP).
pub(crate) const PAGE_LOAD_DEADLINE: Duration = Duration::from_secs(30);

/// Teto da leitura do código HTTP depois da navegação.
const STATUS_READ_CEILING: Duration = Duration::from_secs(5);

/// O código HTTP do documento atual (0 quando não há). Também funciona na
/// página de erro do Chromium depois de um `ERR_HTTP_RESPONSE_CODE_FAILURE`.
const READ_STATUS_SCRIPT: &str = "(function(){var e=performance.getEntriesByType('navigation')[0];return e&&e.responseStatus?e.responseStatus:0;})()";

/// Por que a página não abriu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PageLoadFailure {
    /// Nenhuma resposta no prazo: a conexão com o Roblox travou (a janela fica
    /// em `about:blank`) ou o navegador parou de responder.
    Timeout,
    /// O navegador fechou ou a conexão com ele caiu.
    BrowserGone,
    /// Erro de rede do Chromium (`net::ERR_...`), ou outro texto do navegador.
    Net(String),
    /// O Roblox respondeu com um código de erro (429 = limite de pedidos).
    Http(u16),
    /// A página abriu, mas o formulário esperado não apareceu.
    FormMissing,
}

impl PageLoadFailure {
    /// O Roblox está limitando pedidos desta rede (HTTP 429).
    pub(crate) fn is_rate_limited(&self) -> bool {
        matches!(self, Self::Http(429))
    }
}

/// O erro que `CdpClient::navigate` (ou o `send` dele) devolveu, classificado.
pub(crate) fn classify_navigate_error(error: &str) -> PageLoadFailure {
    if let Some(start) = error.find("net::ERR_") {
        let code: String = error[start..]
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == ':')
            .collect();
        return PageLoadFailure::Net(code);
    }
    let lower = error.to_ascii_lowercase();
    if lower.contains("stopped responding") || lower.contains("timed out") {
        return PageLoadFailure::Timeout;
    }
    if lower.contains("connection closed") || lower.contains("connection lost") {
        return PageLoadFailure::BrowserGone;
    }
    PageLoadFailure::Net(error.chars().take(120).collect())
}

/// Junta o resultado da navegação com o código HTTP lido depois.
///
/// - código >= 400 vence: é o que o Roblox disse (o 429 com página volta sem
///   erro na navegação, e o sem corpo volta como `ERR_HTTP_RESPONSE_CODE_FAILURE`);
/// - `ERR_ABORTED` é navegação trocada por outra (redirecionamento): não é
///   falha, quem decide é a espera pelo formulário.
pub(crate) fn decide_page_load(navigated: Result<(), PageLoadFailure>, status: Option<u16>) -> Result<(), PageLoadFailure> {
    if let Some(code) = status.filter(|code| *code >= 400) {
        return Err(PageLoadFailure::Http(code));
    }
    match navigated {
        Err(PageLoadFailure::Net(code)) if code == "net::ERR_ABORTED" => Ok(()),
        other => other,
    }
}

/// Abre `url` na aba do `cdp` com prazo, e diz por que não abriu.
pub(crate) async fn load_page(cdp: &mut CdpClient, url: &str, deadline: Duration) -> Result<(), PageLoadFailure> {
    let navigated = match tokio::time::timeout(deadline, cdp.navigate(url)).await {
        Err(_) => Err(PageLoadFailure::Timeout),
        Ok(Err(e)) => Err(classify_navigate_error(&e)),
        Ok(Ok(())) => Ok(()),
    };
    if matches!(navigated, Err(PageLoadFailure::Timeout | PageLoadFailure::BrowserGone)) {
        return navigated;
    }
    let status = match tokio::time::timeout(STATUS_READ_CEILING, cdp.eval(READ_STATUS_SCRIPT)).await {
        Ok(Ok(Value::Number(n))) => n.as_u64().and_then(|n| u16::try_from(n).ok()).filter(|n| *n > 0),
        _ => None,
    };
    decide_page_load(navigated, status)
}

/// O que fazer depois da falha número `failures` (1 = a primeira).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RecoveryStep {
    /// Tentar de novo no mesmo navegador.
    Retry,
    /// Fechar só o navegador que o app abriu, soltar as travas do perfil e
    /// abrir de novo.
    RestartBrowser,
    /// Abrir num perfil temporário novo (e dizer isso no Console).
    FreshProfile,
    /// Parar e mostrar o motivo.
    GiveUp,
}

/// A escada de recuperação. O limite do Roblox (429) para na hora: insistir só
/// estende o bloqueio. Página que abriu sem o formulário, ou outro código HTTP,
/// tenta uma vez mais. Rede travada ou navegador mudo sobe a escada inteira.
pub(crate) fn next_recovery_step(failures: u32, last: &PageLoadFailure) -> RecoveryStep {
    if last.is_rate_limited() {
        return RecoveryStep::GiveUp;
    }
    match last {
        PageLoadFailure::FormMissing | PageLoadFailure::Http(_) => {
            if failures <= 1 {
                RecoveryStep::Retry
            } else {
                RecoveryStep::GiveUp
            }
        }
        _ => match failures {
            0 | 1 => RecoveryStep::Retry,
            2 => RecoveryStep::RestartBrowser,
            3 => RecoveryStep::FreshProfile,
            _ => RecoveryStep::GiveUp,
        },
    }
}

/// Os arquivos de trava que o Chromium deixa no perfil quando é fechado à
/// força (e a porta de depuração da execução anterior).
pub(crate) const PROFILE_LOCK_FILES: [&str; 5] =
    ["lockfile", "SingletonLock", "SingletonCookie", "SingletonSocket", "DevToolsActivePort"];

/// Apaga as travas do perfil. Devolve quantas ainda ficaram (presas por um
/// processo vivo).
pub(crate) fn clear_profile_locks(profile: &Path) -> usize {
    PROFILE_LOCK_FILES
        .iter()
        .map(|name| profile.join(name))
        .filter(|path| match std::fs::remove_file(path) {
            Ok(()) => false,
            Err(e) => e.kind() != std::io::ErrorKind::NotFound,
        })
        .count()
}

/// O caminho como o Windows compara: barras normais e sem diferença de caixa.
fn comparable_path(text: &str) -> String {
    text.trim().trim_end_matches(['\\', '/']).replace('/', "\\").to_lowercase()
}

/// A linha de comando é de um processo do navegador que usa **este** perfil
/// (`--user-data-dir=<perfil>`, com ou sem aspas). Outro perfil — inclusive o
/// Chrome da pessoa — nunca casa.
pub(crate) fn command_line_uses_profile(command_line: &str, profile: &Path) -> bool {
    const FLAG: &str = "--user-data-dir=";
    let wanted = comparable_path(&profile.to_string_lossy());
    if wanted.is_empty() {
        return false;
    }
    let mut rest = command_line;
    while let Some(start) = rest.find(FLAG) {
        let after = &rest[start + FLAG.len()..];
        let value = if let Some(quoted) = after.strip_prefix('"') {
            quoted.split('"').next().unwrap_or_default()
        } else {
            after.split(' ').next().unwrap_or_default()
        };
        if comparable_path(value) == wanted {
            return true;
        }
        rest = after;
    }
    false
}

/// Os PIDs, de uma lista `pid<TAB>linha de comando`, dos processos que usam o
/// perfil.
pub(crate) fn pids_using_profile(listing: &str, profile: &Path) -> Vec<u32> {
    listing
        .lines()
        .filter_map(|line| {
            let (pid, command_line) = line.split_once('\t')?;
            let pid = pid.trim().parse::<u32>().ok()?;
            command_line_uses_profile(command_line, profile).then_some(pid)
        })
        .collect()
}

/// Fecha os processos do navegador que usam `profile` — só os do perfil do
/// app, nunca o Chrome da pessoa nem outro perfil. A linha de comando de outro
/// processo vem do WMI pelo PowerShell (sem código nativo novo), como em
/// `platform/windows/launch_warnings.rs`. Devolve quantos foram fechados.
#[cfg(windows)]
pub(crate) fn kill_processes_using_profile(profile: &Path) -> usize {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let Ok(output) = std::process::Command::new("powershell")
        .creation_flags(CREATE_NO_WINDOW)
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "Get-CimInstance Win32_Process | Where-Object { $_.CommandLine -like '*--user-data-dir=*' } | ForEach-Object { \"$($_.ProcessId)`t$($_.CommandLine)\" }",
        ])
        .output()
    else {
        return 0;
    };
    let listing = String::from_utf8_lossy(&output.stdout);
    let pids = pids_using_profile(&listing, profile);
    for pid in &pids {
        let _ = std::process::Command::new("taskkill")
            .creation_flags(CREATE_NO_WINDOW)
            .args(["/F", "/T", "/PID", &pid.to_string()])
            .output();
    }
    pids.len()
}

#[cfg(not(windows))]
pub(crate) fn kill_processes_using_profile(_profile: &Path) -> usize {
    0
}

/// Quanto esperar o navegador fechado soltar os arquivos do perfil (medido:
/// os processos filhos levam alguns segundos depois do principal).
const RELEASE_LIMIT: Duration = Duration::from_secs(8);
const RELEASE_STEP: Duration = Duration::from_millis(250);

/// Solta o perfil: fecha os processos que ainda o usam e apaga as travas; com
/// `wipe`, apaga o perfil inteiro (o perfil anônimo do login e do criador).
/// `true` quando o perfil ficou livre dentro do prazo.
pub(crate) async fn release_profile(profile: &Path, wipe: bool) -> bool {
    if !profile.exists() {
        return true;
    }
    kill_processes_using_profile(profile);
    let mut waited = Duration::ZERO;
    loop {
        let free = if wipe {
            match std::fs::remove_dir_all(profile) {
                Ok(()) => true,
                Err(e) => e.kind() == std::io::ErrorKind::NotFound,
            }
        } else {
            clear_profile_locks(profile) == 0
        };
        if free {
            return true;
        }
        if waited >= RELEASE_LIMIT {
            return false;
        }
        tokio::time::sleep(RELEASE_STEP).await;
        waited += RELEASE_STEP;
    }
}

/// Um perfil temporário novo, em `%TEMP%`, para a última tentativa. Quem o
/// abre o apaga no fim.
pub(crate) fn fresh_temp_profile() -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    std::env::temp_dir().join(format!("multialt-browser-{}-{nanos}", std::process::id()))
}

#[cfg(test)]
mod page_load_tests {
    use super::*;

    /// O relato: o erro do navegador era jogado fora. Cada forma que o
    /// `navigate` falha vira um motivo que dá para mostrar.
    #[test]
    fn each_navigate_error_becomes_a_reason() {
        assert_eq!(
            classify_navigate_error("The page did not load: net::ERR_CONNECTION_RESET"),
            PageLoadFailure::Net("net::ERR_CONNECTION_RESET".into())
        );
        assert_eq!(classify_navigate_error("Browser stopped responding"), PageLoadFailure::Timeout);
        assert_eq!(classify_navigate_error("Browser connection closed"), PageLoadFailure::BrowserGone);
        assert_eq!(classify_navigate_error("Browser connection lost: reset"), PageLoadFailure::BrowserGone);
        assert!(matches!(classify_navigate_error("something else"), PageLoadFailure::Net(_)));
    }

    /// Medido no Chromium 158: 429 sem corpo = `ERR_HTTP_RESPONSE_CODE_FAILURE`,
    /// 429 com página = navegação "certa". O código lido depois decide.
    #[test]
    fn the_http_status_read_after_the_navigation_wins() {
        let code_failure = Err(PageLoadFailure::Net("net::ERR_HTTP_RESPONSE_CODE_FAILURE".into()));
        assert_eq!(decide_page_load(code_failure, Some(429)), Err(PageLoadFailure::Http(429)));
        assert_eq!(decide_page_load(Ok(()), Some(429)), Err(PageLoadFailure::Http(429)));
        assert_eq!(decide_page_load(Ok(()), Some(403)), Err(PageLoadFailure::Http(403)));
        assert_eq!(decide_page_load(Ok(()), Some(200)), Ok(()));
        assert_eq!(decide_page_load(Ok(()), None), Ok(()));
        let reset = Err(PageLoadFailure::Net("net::ERR_CONNECTION_RESET".into()));
        assert_eq!(decide_page_load(reset.clone(), None), reset);
    }

    #[test]
    fn a_superseded_navigation_is_not_a_failure() {
        let aborted = Err(PageLoadFailure::Net("net::ERR_ABORTED".into()));
        assert_eq!(decide_page_load(aborted, None), Ok(()));
    }

    #[test]
    fn only_429_is_rate_limiting() {
        assert!(PageLoadFailure::Http(429).is_rate_limited());
        assert!(!PageLoadFailure::Http(403).is_rate_limited());
        assert!(!PageLoadFailure::Timeout.is_rate_limited());
    }

    /// Nunca carregar para sempre: tenta de novo, depois reabre o navegador,
    /// depois um perfil novo, e só então desiste.
    #[test]
    fn a_stuck_page_climbs_the_whole_ladder() {
        let stuck = PageLoadFailure::Timeout;
        assert_eq!(next_recovery_step(1, &stuck), RecoveryStep::Retry);
        assert_eq!(next_recovery_step(2, &stuck), RecoveryStep::RestartBrowser);
        assert_eq!(next_recovery_step(3, &stuck), RecoveryStep::FreshProfile);
        assert_eq!(next_recovery_step(4, &stuck), RecoveryStep::GiveUp);
        let net = PageLoadFailure::Net("net::ERR_CONNECTION_RESET".into());
        assert_eq!(next_recovery_step(2, &net), RecoveryStep::RestartBrowser);
        assert_eq!(next_recovery_step(2, &PageLoadFailure::BrowserGone), RecoveryStep::RestartBrowser);
    }

    /// Insistir com o Roblox limitando só estende o bloqueio.
    #[test]
    fn rate_limiting_stops_at_once() {
        assert_eq!(next_recovery_step(1, &PageLoadFailure::Http(429)), RecoveryStep::GiveUp);
    }

    #[test]
    fn a_page_without_the_form_or_another_http_error_retries_once() {
        assert_eq!(next_recovery_step(1, &PageLoadFailure::FormMissing), RecoveryStep::Retry);
        assert_eq!(next_recovery_step(2, &PageLoadFailure::FormMissing), RecoveryStep::GiveUp);
        assert_eq!(next_recovery_step(1, &PageLoadFailure::Http(403)), RecoveryStep::Retry);
        assert_eq!(next_recovery_step(2, &PageLoadFailure::Http(403)), RecoveryStep::GiveUp);
    }

    /// Só o navegador do perfil do app: o Chrome da pessoa e outro perfil
    /// nunca casam.
    #[test]
    fn only_processes_of_this_profile_match() {
        let profile = Path::new(r"C:\Users\x\AppData\Local\app\chromium-profiles\_login");
        assert!(command_line_uses_profile(
            r#""C:\b\chrome.exe" --user-data-dir=C:\Users\x\AppData\Local\app\chromium-profiles\_login --no-first-run about:blank"#,
            profile
        ));
        assert!(command_line_uses_profile(
            r#"chrome.exe --type=renderer --user-data-dir="C:\Users\X\AppData\Local\app\chromium-profiles\_login" --lang=en-US"#,
            profile
        ));
        assert!(command_line_uses_profile(
            "chrome.exe --user-data-dir=C:/Users/x/AppData/Local/app/chromium-profiles/_login",
            profile
        ));
        assert!(!command_line_uses_profile(
            r#"chrome.exe --user-data-dir=C:\Users\x\AppData\Local\app\chromium-profiles\_login2"#,
            profile
        ));
        assert!(!command_line_uses_profile(r#""C:\Program Files\Google\Chrome\chrome.exe""#, profile));
        assert!(!command_line_uses_profile(
            r#"chrome.exe --user-data-dir="C:\Users\x\AppData\Local\Google\Chrome\User Data""#,
            profile
        ));
        assert!(!command_line_uses_profile("chrome.exe --user-data-dir=", Path::new("")));
    }

    #[test]
    fn the_process_listing_is_read_line_by_line() {
        let profile = Path::new(r"C:\p\_login");
        let listing = "10\tchrome.exe --user-data-dir=C:\\p\\_login\n11\tchrome.exe --user-data-dir=C:\\other\nbad line\n12\tchrome.exe --type=gpu --user-data-dir=\"C:\\p\\_login\"\n";
        assert_eq!(pids_using_profile(listing, profile), vec![10, 12]);
    }

    /// O perfil deixado por um fechamento à força: as travas saem, o resto fica.
    #[test]
    fn the_locks_of_a_forced_close_are_cleared() {
        let profile = std::env::temp_dir().join(format!("ram-page-load-locks-{}", std::process::id()));
        std::fs::create_dir_all(profile.join("Default")).unwrap();
        for name in PROFILE_LOCK_FILES {
            std::fs::write(profile.join(name), "x").unwrap();
        }
        std::fs::write(profile.join("Default").join("Preferences"), "{}").unwrap();
        assert_eq!(clear_profile_locks(&profile), 0);
        for name in PROFILE_LOCK_FILES {
            assert!(!profile.join(name).exists(), "{name} ficou");
        }
        assert!(profile.join("Default").join("Preferences").exists());
        std::fs::remove_dir_all(&profile).unwrap();
    }

    #[tokio::test]
    async fn releasing_a_profile_wipes_it_or_only_its_locks() {
        let base = std::env::temp_dir().join(format!("ram-page-load-release-{}", std::process::id()));
        let wiped = base.join("wiped");
        let kept = base.join("kept");
        for dir in [&wiped, &kept] {
            std::fs::create_dir_all(dir.join("Default")).unwrap();
            std::fs::write(dir.join("SingletonLock"), "x").unwrap();
            std::fs::write(dir.join("Default").join("Cookies"), "x").unwrap();
        }
        assert!(release_profile(&wiped, true).await);
        assert!(!wiped.exists());
        assert!(release_profile(&kept, false).await);
        assert!(!kept.join("SingletonLock").exists());
        assert!(kept.join("Default").join("Cookies").exists(), "persistent profile keeps its data");
        assert!(release_profile(&base.join("missing"), true).await);
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn the_temp_profile_is_new_and_under_temp() {
        let a = fresh_temp_profile();
        std::thread::sleep(Duration::from_millis(2));
        let b = fresh_temp_profile();
        assert_ne!(a, b);
        assert!(a.starts_with(std::env::temp_dir()));
    }

    /// Com o Chromium de verdade (`RAM_CHROME_BINARY`): um servidor que aceita
    /// e nunca responde deixava a janela em `about:blank` para sempre. Agora
    /// a abertura volta `Timeout` no prazo, e o navegador é fechado **pelo
    /// perfil** (sem o handle do processo) e o perfil sai inteiro.
    #[tokio::test]
    #[ignore]
    async fn real_stalled_page_times_out_and_the_profile_is_released() {
        let binary = PathBuf::from(std::env::var("RAM_CHROME_BINARY").expect("RAM_CHROME_BINARY"));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move {
            let mut held = Vec::new();
            while let Ok((socket, _)) = listener.accept().await {
                held.push(socket);
            }
        });
        let profile = std::env::temp_dir().join(format!("ram-real-stalled-{}", std::process::id()));
        let (child, debug_port) = super::super::cdp::spawn_chrome(&binary, &profile, "about:blank", true, false)
            .await
            .expect("spawn");
        let mut cdp = CdpClient::connect(debug_port.expect("port")).await.expect("connect");
        let started = std::time::Instant::now();
        let outcome = load_page(&mut cdp, &format!("http://127.0.0.1:{port}/"), PAGE_LOAD_DEADLINE).await;
        eprintln!("outcome {outcome:?} after {:?}", started.elapsed());
        assert_eq!(outcome, Err(PageLoadFailure::Timeout));
        assert!(started.elapsed() <= PAGE_LOAD_DEADLINE + Duration::from_secs(2));
        drop(cdp);
        drop(child);
        assert!(release_profile(&profile, true).await, "the profile was not released");
        assert!(!profile.exists());
        server.abort();
    }
}
