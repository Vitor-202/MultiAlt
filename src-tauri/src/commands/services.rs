// Comandos do servidor web local (com os moldes de quando a feature não entra
// na build) e os comandos que só abrem um endereço fixo no navegador. Incluído
// na raiz do crate por `lib.rs`.

/// O repositório **público** (mesmo na versão paga): issues, estrela, docs.
const REPO_URL: &str = "https://github.com/luanmacea/MultiAlt";
const DISCORD_INVITE_URL: &str = "https://discord.gg/NPvyWgKbfH";

/// Os stores que o Tauri gerencia vivem até o processo acabar: o servidor web
/// os recebe como `'static`.
#[cfg(feature = "webserver")]
fn managed_for_app_lifetime<T>(store: &T) -> &'static T {
    // SAFETY: `store` é um estado gerenciado pelo Tauri (`app.manage`), que
    // nunca é removido nem solto enquanto o processo roda.
    unsafe { &*(store as *const T) }
}

// ---------------------------------------------------------------------------
// Web server
// ---------------------------------------------------------------------------

#[cfg(feature = "webserver")]
#[tauri::command]
async fn start_web_server(
    accounts: tauri::State<'_, AccountStore>,
    settings: tauri::State<'_, SettingsStore>,
) -> Result<u16, String> {
    let accounts = managed_for_app_lifetime(accounts.inner());
    let settings = managed_for_app_lifetime(settings.inner());
    api::server::start(accounts, settings).await
}

#[cfg(feature = "webserver")]
#[tauri::command]
fn stop_web_server() -> Result<(), String> {
    api::server::stop()
}

#[cfg(feature = "webserver")]
#[tauri::command]
fn get_web_server_status() -> serde_json::Value {
    serde_json::json!({ "running": api::server::is_running(), "port": api::server::get_port() })
}

#[cfg(not(feature = "webserver"))]
const WEB_SERVER_DISABLED: &str = "Web server is disabled in this build";

#[cfg(not(feature = "webserver"))]
#[tauri::command]
fn start_web_server() -> Result<u16, String> {
    Err(WEB_SERVER_DISABLED.to_string())
}

#[cfg(not(feature = "webserver"))]
#[tauri::command]
fn stop_web_server() -> Result<(), String> {
    Err(WEB_SERVER_DISABLED.to_string())
}

#[cfg(not(feature = "webserver"))]
#[tauri::command]
fn get_web_server_status() -> serde_json::Value {
    serde_json::json!({ "running": false, "port": 0 })
}

// ---------------------------------------------------------------------------
// Endereços fixos no navegador
// ---------------------------------------------------------------------------

/// No Windows o endereço passa por `cmd /C start`: só vai para lá endereço
/// fixo, sem nada que o `cmd` leia como outro comando ou argumento.
fn url_is_safe_to_open(url: &str) -> bool {
    (url.starts_with("https://") || url.starts_with("http://"))
        && !url.chars().any(|c| c.is_whitespace() || c.is_control() || "&|^<>\"'%`".contains(c))
}

/// Abre `url` no navegador padrão, sem janela de console.
pub(crate) fn open_url_in_browser(url: &str) -> Result<(), String> {
    if !url_is_safe_to_open(url) {
        return Err(format!("Refusing to open this address: {url}"));
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let mut opener = std::process::Command::new("cmd");
        // `start` abre no programa padrão; o "" vazio é o título que ele espera
        opener.args(["/C", "start", "", url]).creation_flags(CREATE_NO_WINDOW);
        return opener
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("Failed to open URL: {e}"));
    }
    #[cfg(target_os = "macos")]
    {
        return std::process::Command::new("open")
            .arg(url)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("Failed to open URL: {e}"));
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        return std::process::Command::new("xdg-open")
            .arg(url)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("Failed to open URL: {e}"));
    }
    #[cfg(not(any(target_os = "windows", unix)))]
    {
        return Err("Opening URL is not supported on this platform".to_string());
    }
}

#[tauri::command]
fn open_repo_url() -> Result<(), String> {
    open_url_in_browser(REPO_URL)
}

#[tauri::command]
fn open_discord_invite() -> Result<(), String> {
    open_url_in_browser(DISCORD_INVITE_URL)
}

/// Os avisos de licença de terceiros (`THIRD-PARTY-NOTICES.md` na raiz, gerado por `bun run notices`), **dentro do
/// exe**: as licenças das dependências pedem o aviso em toda cópia distribuída, e o exe vai em toda cópia (MSI,
/// update, portátil). A tela mostra em Settings › App › Open-source licenses (jurídico, 02/12/2026).
const THIRD_PARTY_NOTICES: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../THIRD-PARTY-NOTICES.md"));

#[tauri::command]
fn get_third_party_notices() -> &'static str {
    THIRD_PARTY_NOTICES
}

#[tauri::command]
fn license_open_store() -> Result<(), String> {
    open_url_in_browser(crate::license::client::LICENSE_STORE_URL)
}

/// O formulário de issue de cada tipo. A tela escolhe o tipo, nunca o endereço.
fn feedback_form_url(kind: &str) -> Result<String, String> {
    let template = match kind {
        "bug" => "bug_report.yml",
        "idea" => "feature_request.yml",
        other => return Err(format!("Unknown feedback kind: {other}")),
    };
    Ok(format!("{REPO_URL}/issues/new?template={template}"))
}

#[tauri::command]
fn open_feedback_form(kind: String) -> Result<(), String> {
    open_url_in_browser(&feedback_form_url(&kind)?)
}

/// O nome da edição que vai no relatório, a partir do canal de features da build
/// (uma edição só desde a 3.3.0: a grátis ou a PRO).
fn edition_label(feature_channel: &str) -> &'static str {
    if feature_channel == PRO_FEATURE_CHANNEL {
        "PRO"
    } else {
        "standard"
    }
}

fn os_label() -> String {
    #[cfg(target_os = "windows")]
    {
        return platform::windows::os_version_label();
    }
    #[cfg(not(target_os = "windows"))]
    {
        return format!("{} {}", std::env::consts::OS, std::env::consts::ARCH);
    }
}

/// Versão, edição e sistema, para o relatório de problema e o formulário.
#[tauri::command]
fn get_report_environment(app: tauri::AppHandle) -> serde_json::Value {
    serde_json::json!({
        "version": app.package_info().version.to_string(),
        "edition": edition_label(RUNNING_FEATURE_CHANNEL),
        "os": os_label(),
    })
}

/// A barra de título das janelas no Windows: escura ou clara conforme o tema
/// do app (`General.ThemeWindowsNavbar` ligado), ou a do sistema (desligado).
#[tauri::command]
fn sync_windows_navbar_theme(
    app: tauri::AppHandle,
    settings: tauri::State<'_, SettingsStore>,
    theme: tauri::State<'_, ThemeStore>,
) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        let wanted = if settings.get_bool("General", "ThemeWindowsNavbar") {
            let dark = theme.get().map(|t| t.dark_top_bar).unwrap_or(true);
            Some(if dark { tauri::Theme::Dark } else { tauri::Theme::Light })
        } else {
            None
        };
        for window in app.webview_windows().values() {
            let _ = window.set_theme(wanted);
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (&app, &settings, &theme);
    }
    Ok(())
}

#[cfg(test)]
mod services_command_tests {
    use super::*;

    /// O exe leva os avisos de licença inteiros: os feitos à mão (ícone, fonte, WebView2, Rust, WiX), o aviso da
    /// MPL-2.0 e os textos gerados (scripts/notices.ts).
    #[test]
    fn the_exe_carries_the_third_party_notices() {
        let notices = get_third_party_notices();
        assert!(notices.starts_with("# Third-party notices"));
        for part in [
            "## Microsoft Edge WebView2 loader (SDK ",
            "## Microsoft Edge WebView2 Runtime bootstrapper (installer)",
            "## Rust standard library",
            "## Tauri installer template (WiX)",
            "## Mozilla Public License 2.0 components",
            "`option-ext`",
            "## Rust crates (",
            "## JavaScript packages (",
            "## License texts (",
        ] {
            assert!(notices.contains(part), "{part}");
        }
    }

    #[test]
    fn feedback_kinds_map_to_the_public_issue_forms() {
        assert_eq!(
            feedback_form_url("bug").unwrap(),
            "https://github.com/luanmacea/MultiAlt/issues/new?template=bug_report.yml"
        );
        assert_eq!(
            feedback_form_url("idea").unwrap(),
            "https://github.com/luanmacea/MultiAlt/issues/new?template=feature_request.yml"
        );
        for other in ["Bug", "", "https://evil.example", "bug&calc"] {
            assert_eq!(feedback_form_url(other), Err(format!("Unknown feedback kind: {other}")));
        }
    }

    #[test]
    fn only_fixed_addresses_reach_the_browser() {
        for url in [REPO_URL, DISCORD_INVITE_URL, crate::license::client::LICENSE_STORE_URL] {
            assert!(url_is_safe_to_open(url), "{url}");
        }
        assert!(url_is_safe_to_open(&feedback_form_url("bug").unwrap()));
        for bad in ["https://a.example/?x=1&calc", "https://a b", "file:///c:/x", "https://a\"b", "https://a^b", "https://a|b"] {
            assert!(!url_is_safe_to_open(bad), "{bad}");
            assert!(open_url_in_browser(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_edition_comes_from_the_feature_channel() {
        assert_eq!(edition_label(PRO_FEATURE_CHANNEL), "PRO");
        assert_eq!(edition_label("standard"), "standard");
        assert_eq!(edition_label("anything"), "standard");
    }

    #[cfg(not(feature = "webserver"))]
    #[test]
    fn without_the_web_server_its_commands_say_so() {
        assert_eq!(start_web_server(), Err("Web server is disabled in this build".to_string()));
        assert_eq!(stop_web_server(), Err("Web server is disabled in this build".to_string()));
        assert_eq!(get_web_server_status(), serde_json::json!({ "running": false, "port": 0 }));
    }

    #[cfg(feature = "webserver")]
    #[test]
    fn the_web_server_status_is_stopped_with_port_zero() {
        assert_eq!(get_web_server_status(), serde_json::json!({ "running": false, "port": 0 }));
    }

    /// 3.3.0 (decisão do dono, 16/12/2026): o app deixou de mostrar o Nexus e
    /// não lê, não grava nem apaga nada nas pastas de outros programas (o script que
    /// versões antigas puseram lá fica onde está). Nenhum código do app procura
    /// a pasta de execução automática, o script ou a pasta escolhida antes.
    #[test]
    fn no_code_path_touches_other_programs_folders() {
        fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for entry in std::fs::read_dir(dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    walk(&path, out);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    out.push(path);
                }
            }
        }
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = Vec::new();
        walk(&root, &mut files);
        assert!(files.len() > 100, "walked {} files", files.len());
        assert!(!root.join("nexus").exists(), "the Nexus module is gone");
        assert!(!root.join("../assets").join(["Nexus", ".lua"].concat()).exists(), "the embedded script is gone");
        // Montados por partes, para esta lista não achar a si mesma.
        let words = [["auto", "exec"].concat(), ["Nexus", ".lua"].concat(), ["Executor", "Folder"].concat(), ["Nexus", "Lua"].concat()];
        for file in files {
            let text = std::fs::read_to_string(&file).unwrap();
            for word in &words {
                assert!(!text.contains(word.as_str()), "{} still mentions {word}", file.display());
            }
        }
    }
}

/// Guarda do projeto todo: programa de console aberto pelo backend vai com
/// `CREATE_NO_WINDOW` (senão abre uma janela preta na tela do usuário). Varre
/// os `.rs` de `src/` atrás de `Command::new("<programa de console>")` e exige
/// `creation_flags` logo depois.
#[cfg(test)]
mod console_window_tests {
    use std::path::Path;

    /// Programas de console (com e sem `.exe`).
    const CONSOLE_PROGRAMS: &[&str] = &[
        "cmd", "powershell", "pwsh", "python", "py", "pythonw", "taskkill", "tasklist", "reg", "netsh",
        "wmic", "sc", "schtasks", "ipconfig", "getmac", "where", "whoami", "icacls", "attrib", "robocopy",
    ];
    /// Quantas linhas depois da criação o `creation_flags` pode aparecer.
    const WINDOW: usize = 20;

    fn rust_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                rust_files(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push(path);
            }
        }
    }

    /// O programa entre aspas logo depois de `Command::new(`, se houver.
    fn spawned_program(line: &str) -> Option<String> {
        let marker = ["Command", "::new(\""].concat();
        let start = line.find(&marker)? + marker.len();
        let rest = &line[start..];
        let program = &rest[..rest.find('"')?];
        Some(program.to_ascii_lowercase().trim_end_matches(".exe").to_string())
    }

    #[test]
    fn console_programs_are_started_without_a_window() {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = Vec::new();
        rust_files(&src, &mut files);
        assert!(files.len() > 50, "the scan must see the source tree ({} files)", files.len());

        let mut offenders = Vec::new();
        for file in &files {
            let text = std::fs::read_to_string(file).unwrap_or_default();
            let lines: Vec<&str> = text.lines().collect();
            for (i, line) in lines.iter().enumerate() {
                let Some(program) = spawned_program(line) else { continue };
                if !CONSOLE_PROGRAMS.contains(&program.as_str()) {
                    continue;
                }
                let end = (i + WINDOW).min(lines.len());
                if !lines[i..end].iter().any(|l| l.contains("creation_flags(")) {
                    offenders.push(format!("{}:{} ({program})", file.display(), i + 1));
                }
            }
        }
        assert!(offenders.is_empty(), "console programs started without CREATE_NO_WINDOW: {offenders:#?}");
    }

    #[test]
    fn the_scan_recognises_a_console_spawn() {
        let line = ["let c = std::process::", "Command", "::new(\"CMD.exe\")"].concat();
        assert_eq!(spawned_program(&line).as_deref(), Some("cmd"));
        assert_eq!(spawned_program("no spawn here"), None);
    }
}
