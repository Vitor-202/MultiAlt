// ── Isolamento pré-launch: os comandos da tela e o passo do launch ──────────
//
// docs/features/isolation.md; especificação em
// docs/gpl-rewrite/specs/B03-isolation.md (§1.1, §7.4, §9). O trabalho de
// verdade fica em `platform/windows/isolation.rs`; aqui só se lê e grava o
// `[Isolation]` do INI e se decide a frase do log do launch. Nada aqui para um
// launch: o launch recebe o erro e segue (regra nº 1).
//
// Desde a 3.3.0 o app não troca mais identificadores do PC. As chaves antigas
// desse recurso no `[Isolation]` do INI ficam onde estão: nada aqui as lê, as
// grava ou as apaga; a tela só mostra o que elas guardaram.

/// O modo como fica gravado no INI. Qualquer valor desconhecido vira `Off`.
fn normalize_isolation_mode(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "light" => "Light",
        "medium" => "Medium",
        "full" => "Full",
        _ => "Off",
    }
}

/// As opções do `[Isolation]`. Interruptor só liga com o texto exato `true`;
/// as duas preservações ausentes (ou vazias) ficam ligadas. Só a limpeza tem
/// opção: uma chave antiga de troca de identificador no INI não liga nada.
#[cfg(windows)]
fn isolation_options_from_settings(settings: &SettingsStore) -> platform::windows::IsolationOptions {
    let preserved = |key: &str| match settings.get("Isolation", key) {
        Ok(Some(text)) if !text.is_empty() => text == "true",
        _ => true,
    };
    platform::windows::IsolationOptions {
        mode: platform::windows::IsolationMode::from_str(&settings.get_string("Isolation", "Mode")),
        include_studio: settings.get_bool("Isolation", "IncludeStudio"),
        preserve_fast_flags: preserved("PreserveFastFlags"),
        preserve_basic_settings: preserved("PreserveBasicSettings"),
    }
}

/// O passo do launch: lê o INI e roda o isolamento fora da thread async.
/// `Ok(None)` = nada ligado (limpeza desligada).
#[cfg(windows)]
pub(crate) async fn run_pre_launch_isolation(
    app: &tauri::AppHandle,
    settings: &SettingsStore,
) -> Result<Option<platform::windows::IsolationReport>, String> {
    let opts = isolation_options_from_settings(settings);
    if !opts.does_anything() {
        return Ok(None);
    }
    let handle = app.clone();
    let report = tokio::task::spawn_blocking(move || platform::windows::apply_pre_launch(&handle, &opts))
        .await
        .map_err(|error| format!("Isolation task panicked: {error}"))?;
    Ok(Some(report))
}

/// A linha do log quando o isolamento falhou (D14): com limpeza ligada, ela já
/// rodou antes do que falhou — "incompleto", não "pulado".
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn isolation_failure_log(settings: &SettingsStore, error: String) -> log_msg::LogMsg {
    let cleanup_on = normalize_isolation_mode(&settings.get_string("Isolation", "Mode")) != "Off";
    isolation_failure_line(cleanup_on, error)
}

#[cfg_attr(not(windows), allow(dead_code))]
fn isolation_failure_line(cleanup_ran: bool, error: String) -> log_msg::LogMsg {
    if cleanup_ran {
        log_msg!("Isolation incomplete: {{error}}", error = error)
    } else {
        log_msg!("Isolation skipped: {{error}}", error = error)
    }
}

/// Aviso do log quando algo não pôde ser apagado (D5). Nada falhou = nada a dizer.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn isolation_cleanup_warning(failed_items: u32) -> Option<log_msg::LogMsg> {
    (failed_items > 0).then(|| log_msg!("{{count}} item(s) could not be removed during isolation", count = failed_items))
}

/// Põe as fast flags guardadas pelo Full na build nova assim que ela aparece:
/// a pasta mais recente de `Versions` com o cliente, a cada 2 s, até o prazo.
pub(crate) async fn apply_pending_fast_flags_when_ready(timeout: Duration) {
    #[cfg(windows)]
    {
        let Some(local) = std::env::var_os("LOCALAPPDATA") else {
            return;
        };
        let versions = std::path::PathBuf::from(local).join("Roblox").join("Versions");
        let give_up_at = std::time::Instant::now() + timeout;
        while platform::windows::has_pending_fast_flags() {
            let newest = std::fs::read_dir(&versions)
                .into_iter()
                .flatten()
                .flatten()
                .map(|folder| folder.path())
                .filter(|build| build.join("RobloxPlayerBeta.exe").is_file())
                .filter_map(|build| {
                    let changed = std::fs::metadata(&build).and_then(|meta| meta.modified()).ok()?;
                    Some((changed, build))
                })
                .max_by_key(|(changed, _)| *changed);
            if let Some((_, build)) = newest {
                if platform::windows::apply_pending_fast_flags_to(&build) {
                    return;
                }
            }
            if std::time::Instant::now() >= give_up_at {
                return;
            }
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
    }
    #[cfg(not(windows))]
    {
        let _ = timeout;
    }
}

// Comandos (IPC).

#[tauri::command]
fn isolation_get_status(settings: tauri::State<'_, SettingsStore>) -> Result<serde_json::Value, String> {
    // As opções como a tela as lê.
    #[cfg(windows)]
    let status = {
        let opts = isolation_options_from_settings(&settings);
        serde_json::json!({
            "platformSupported": true,
            "mode": opts.mode.as_str(),
            "includeStudio": opts.include_studio,
            "preserveFastFlags": opts.preserve_fast_flags,
            "preserveBasicSettings": opts.preserve_basic_settings,
        })
    };
    #[cfg(not(windows))]
    let status = {
        let _ = &settings;
        serde_json::json!({ "platformSupported": false })
    };
    Ok(status)
}

#[allow(clippy::too_many_arguments)]
#[tauri::command]
fn isolation_save(
    mode: String,
    include_studio: bool,
    preserve_fast_flags: bool,
    preserve_basic_settings: bool,
    settings: tauri::State<'_, SettingsStore>,
) -> Result<(), String> {
    // As quatro opções; as chaves antigas de identificadores nunca passam por aqui.
    let flag = |on: bool| if on { "true" } else { "false" };
    settings.set("Isolation", "Mode", normalize_isolation_mode(&mode))?;
    settings.set("Isolation", "IncludeStudio", flag(include_studio))?;
    settings.set("Isolation", "PreserveFastFlags", flag(preserve_fast_flags))?;
    settings.set("Isolation", "PreserveBasicSettings", flag(preserve_basic_settings))?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
#[tauri::command]
fn isolation_dry_run(
    mode: String,
    include_studio: bool,
    preserve_fast_flags: bool,
    preserve_basic_settings: bool,
) -> Result<serde_json::Value, String> {
    // A prévia do que seria apagado com estas opções (não apaga nada).
    #[cfg(not(windows))]
    {
        let _ = (mode, include_studio, preserve_fast_flags, preserve_basic_settings);
        return Err("Available on Windows only".to_string());
    }
    #[cfg(windows)]
    {
        let opts = platform::windows::IsolationOptions {
            mode: platform::windows::IsolationMode::from_str(&mode),
            include_studio,
            preserve_fast_flags,
            preserve_basic_settings,
        };
        let preview = platform::windows::dry_run(&opts)?;
        Ok(serde_json::json!({ "paths": preview.paths, "registryKeys": preview.registry_keys }))
    }
}

#[cfg(test)]
mod isolation_command_tests {
    use super::*;

    #[allow(dead_code)]
    fn temp_settings(tag: &str) -> SettingsStore {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::SystemTime::UNIX_EPOCH)
            .expect("clock after 1970")
            .as_nanos();
        SettingsStore::new(std::env::temp_dir().join(format!("ram-isolation-{tag}-{nanos}.ini")))
    }

    #[test]
    fn normalize_isolation_mode_canonicalizes_the_four_known_modes() {
        assert_eq!(normalize_isolation_mode("light"), "Light");
        assert_eq!(normalize_isolation_mode("medium"), "Medium");
        assert_eq!(normalize_isolation_mode("full"), "Full");
        assert_eq!(normalize_isolation_mode("off"), "Off");
    }

    #[test]
    fn normalize_isolation_mode_ignores_case_and_surrounding_space() {
        assert_eq!(normalize_isolation_mode("  FULL  "), "Full");
        assert_eq!(normalize_isolation_mode("MeDiUm"), "Medium");
        assert_eq!(normalize_isolation_mode("\tLight\n"), "Light");
    }

    #[test]
    fn normalize_isolation_mode_falls_back_to_off_for_anything_unknown() {
        // Fail closed: an unknown mode must never wipe more than the user asked.
        assert_eq!(normalize_isolation_mode(""), "Off");
        assert_eq!(normalize_isolation_mode("   "), "Off");
        assert_eq!(normalize_isolation_mode("nuclear"), "Off");
        assert_eq!(normalize_isolation_mode("ＦＵＬＬ"), "Off");
        assert_eq!(normalize_isolation_mode("full "), "Full");
        assert_eq!(normalize_isolation_mode("fullish"), "Off");
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn normalize_isolation_mode_round_trips_through_isolation_mode_from_str() {
        use platform::windows::IsolationMode;
        for (raw, expected) in [
            ("light", "light"),
            ("medium", "medium"),
            ("full", "full"),
            ("off", "off"),
            ("garbage", "off"),
        ] {
            let stored = normalize_isolation_mode(raw);
            assert_eq!(
                IsolationMode::from_str(stored).as_str(),
                expected,
                "mode {raw} did not survive the INI round-trip"
            );
        }
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn isolation_options_from_settings_uses_the_shipped_defaults() {
        let settings = temp_settings("defaults");
        let opts: platform::windows::IsolationOptions = isolation_options_from_settings(&settings);

        assert_eq!(opts.mode.as_str(), "off");
        assert!(!opts.include_studio);
        // Both preserve flags default to true so a first run never drops the
        // user's fast flags / basic settings.
        assert!(opts.preserve_fast_flags);
        assert!(opts.preserve_basic_settings);
        assert!(!opts.does_anything());
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn isolation_options_from_settings_maps_every_field() {
        let settings = temp_settings("mapped");
        settings.set("Isolation", "Mode", "Medium").unwrap();
        settings.set("Isolation", "IncludeStudio", "true").unwrap();
        settings.set("Isolation", "PreserveFastFlags", "false").unwrap();
        settings.set("Isolation", "PreserveBasicSettings", "false").unwrap();

        let opts: platform::windows::IsolationOptions = isolation_options_from_settings(&settings);
        assert_eq!(opts.mode.as_str(), "medium");
        assert!(opts.include_studio);
        assert!(!opts.preserve_fast_flags);
        assert!(!opts.preserve_basic_settings);
        assert!(opts.does_anything());
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn isolation_options_from_settings_treats_non_true_values_as_false() {
        let settings = temp_settings("loose-bools");
        settings.set("Isolation", "IncludeStudio", "yes").unwrap();

        let opts: platform::windows::IsolationOptions = isolation_options_from_settings(&settings);
        assert!(!opts.include_studio, "only the exact string 'true' enables a flag");
        settings.set("Isolation", "IncludeStudio", "TRUE").unwrap();
        assert!(!isolation_options_from_settings(&settings).include_studio);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn isolation_options_from_settings_defaults_preserve_flags_to_true_when_absent() {
        let untouched = temp_settings("untouched-preserve");
        let opts = isolation_options_from_settings(&untouched);
        assert!(opts.preserve_fast_flags);
        assert!(opts.preserve_basic_settings);

        // Writing an empty value deletes the INI key, so the flags fall back to
        // "preserve" rather than silently starting to wipe.
        let settings = temp_settings("empty-preserve");
        settings.set("Isolation", "PreserveFastFlags", "").unwrap();
        settings.set("Isolation", "PreserveBasicSettings", "").unwrap();
        assert_eq!(settings.get("Isolation", "PreserveFastFlags").unwrap(), None);
        let opts = isolation_options_from_settings(&settings);
        assert!(opts.preserve_fast_flags);
        assert!(opts.preserve_basic_settings);

        // Any stored value other than "true" means false.
        settings.set("Isolation", "PreserveFastFlags", "0").unwrap();
        settings.set("Isolation", "PreserveBasicSettings", "no").unwrap();
        let opts = isolation_options_from_settings(&settings);
        assert!(!opts.preserve_fast_flags);
        assert!(!opts.preserve_basic_settings);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn isolation_options_does_anything_only_when_something_is_enabled() {
        let settings = temp_settings("does-anything");
        assert!(!isolation_options_from_settings(&settings).does_anything());

        settings.set("Isolation", "IncludeStudio", "true").unwrap();
        assert!(!isolation_options_from_settings(&settings).does_anything(), "an option alone does no work");

        settings.set("Isolation", "Mode", "Light").unwrap();
        assert!(isolation_options_from_settings(&settings).does_anything());
    }

    /// 3.3.0: quem já trocou o MachineGuid/MAC e ainda tem `Spoof*=true` no INI
    /// não dispara mais nada (regra nº 1: o launch nunca depende disso) e o INI
    /// não é reescrito nem apagado por ler as opções, nem por gravar outra chave.
    #[cfg(target_os = "windows")]
    #[test]
    fn old_identifier_switches_in_the_ini_start_nothing_and_stay_untouched() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::SystemTime::UNIX_EPOCH)
            .expect("clock after 1970")
            .as_nanos();
        let path = std::env::temp_dir().join(format!("ram-isolation-old-switches-{nanos}.ini"));
        let settings = SettingsStore::new(path.clone());
        let old = [
            ("SpoofMachineGuid", "true"),
            ("SpoofMacAddress", "true"),
            ("TargetAdapter", "0007"),
            ("BackupMachineGuid", "0a1b2c3d-0000-4000-8000-0123456789ab"),
            ("BackupNetworkAddress", "AABBCCDDEEFF"),
            ("BackupAdapterId", "0007"),
        ];
        for (key, value) in old {
            settings.set("Isolation", key, value).unwrap();
        }
        let before = std::fs::read(&path).expect("ini written");

        let opts = isolation_options_from_settings(&settings);
        assert_eq!(opts.mode.as_str(), "off");
        assert!(!opts.does_anything(), "old Spoof* switches alone must not start an isolation step");
        assert_eq!(std::fs::read(&path).unwrap(), before, "reading the options never rewrites the INI");

        // Com a limpeza ligada, só a limpeza roda; as chaves antigas seguem lá.
        settings.set("Isolation", "Mode", "Light").unwrap();
        assert!(isolation_options_from_settings(&settings).does_anything());
        for (key, value) in old {
            assert_eq!(settings.get_string("Isolation", key), value, "{key} stays as the user had it");
        }

        // Reabrir o arquivo (como no próximo início do app) e gravar outra chave
        // também não apaga nem troca nenhuma delas.
        let reopened = SettingsStore::new(path.clone());
        reopened.set("Isolation", "IncludeStudio", "true").unwrap();
        for (key, value) in old {
            assert_eq!(reopened.get_string("Isolation", key), value, "{key} survives a reload and a save");
        }
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn apply_pending_fast_flags_when_ready_returns_immediately_with_nothing_pending() {
        // Nothing was queued by this test process, so the loop must exit on its
        // first check instead of burning the whole timeout.
        let started = std::time::Instant::now();
        apply_pending_fast_flags_when_ready(std::time::Duration::from_secs(30)).await;
        assert!(started.elapsed() < std::time::Duration::from_secs(5));
    }
}

// ── Login do Roblox no appStorage.json (ideia 63) ───────────────────────────
//
// O captcha mostrava o nome de outra conta: o cliente novo começa com o "quem
// entrou por último" que o anterior deixou no `appStorage.json`. Antes do
// launch, **sem nenhum cliente do Roblox aberto**, o app tira só as chaves de
// conta do arquivo (`platform::windows::APP_STORAGE_SIGN_IN_KEYS`). Com cliente
// aberto não mexe: ele lê e grava o mesmo arquivo, e o que acontece com a
// sessão dele não foi medido (a regra do isolamento). Opcional, ligado por
// padrão (`General.ClearRobloxSignInBeforeLaunch`). Nunca bloqueia o launch.

/// Limpar agora? Só com a opção ligada (ausente = ligada) e nada do Roblox
/// aberto.
fn should_clear_roblox_sign_in(setting: &str, roblox_in_use: bool) -> bool {
    setting.trim() != "false" && !roblox_in_use
}

/// O passo do launch: limpa e diz no log da conta. Falha vira aviso.
#[cfg(target_os = "windows")]
pub(crate) fn clear_roblox_sign_in_before_launch(app: &tauri::AppHandle, settings: &SettingsStore, user_id: i64) {
    let setting = settings.get_string("General", "ClearRobloxSignInBeforeLaunch");
    if !should_clear_roblox_sign_in(&setting, platform::windows::roblox_sign_in_state_in_use()) {
        return;
    }
    let Some(path) = platform::windows::app_storage_path() else {
        return;
    };
    match platform::windows::clear_app_storage_sign_in_at(&path) {
        Ok(0) => {}
        Ok(_) => emit_launch_log(
            app,
            user_id,
            "info",
            "isolation",
            "Cleared the last Roblox sign-in so this account starts clean",
        ),
        Err(error) => emit_launch_log(
            app,
            user_id,
            "warn",
            "isolation",
            log_msg!("Could not clear the last Roblox sign-in: {{error}}", error = error),
        ),
    }
}

#[cfg(test)]
mod sign_in_clear_tests {
    use super::*;

    #[test]
    fn it_clears_by_default_only_with_nothing_of_roblox_open() {
        assert!(should_clear_roblox_sign_in("", false), "missing key = on");
        assert!(should_clear_roblox_sign_in("true", false));
        assert!(!should_clear_roblox_sign_in("true", true), "a client is open: never touch the file");
        assert!(!should_clear_roblox_sign_in("false", false), "turned off");
    }

    /// Os caminhos que abrem cliente limpam antes do spawn: launch avulso (e a
    /// reconexão, que passa por ele), cada conta da fila e o Auto Rejoin.
    #[test]
    fn every_launch_path_clears_before_spawning() {
        let launch = include_str!("launch.rs");
        let single = launch
            .split("async fn launch_roblox_windows(")
            .nth(1)
            .and_then(|s| s.split("async fn launch_roblox(").next())
            .expect("launch_roblox_windows");
        let queue = launch
            .split("async fn run_launch_queue_windows(")
            .nth(1)
            .and_then(|s| s.split("async fn launch_multiple(").next())
            .expect("queue loop");
        let botting = include_str!("botting.rs");
        let cycle = botting
            .split("async fn launch_account_for_cycle(")
            .nth(1)
            .and_then(|s| s.split("#[cfg(test)]").next())
            .expect("Auto Rejoin");
        for (name, body) in [("single", single), ("queue", queue), ("Auto Rejoin", cycle)] {
            let clear = body.find("clear_roblox_sign_in_before_launch(").unwrap_or_else(|| panic!("{name}"));
            let spawn = body.find("let pids_before").unwrap_or_else(|| panic!("{name} spawn"));
            assert!(clear < spawn, "{name}: clear before the spawn");
        }
    }
}

// Decisões da reescrita B03 do lado do launch (spec, "Decisões (17/11/2026)").
// INI só em pasta temporária; o resto é leitura do fonte.
#[cfg(test)]
mod b03_decision_isolation_command_tests {
    use super::*;

    fn scratch_settings(tag: &str) -> (SettingsStore, std::path::PathBuf) {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::SystemTime::UNIX_EPOCH)
            .map(|elapsed| elapsed.as_nanos())
            .unwrap_or(0);
        let path = std::env::temp_dir().join(format!("b03-decision-{tag}-{}-{stamp}.ini", std::process::id()));
        (SettingsStore::new(path.clone()), path)
    }

    #[test]
    fn d14_a_failure_after_the_cleanup_is_logged_as_incomplete() {
        let line = isolation_failure_line(true, "UAC prompt was denied or PowerShell could not be launched".into());
        assert_eq!(line.render(), "Isolation incomplete: UAC prompt was denied or PowerShell could not be launched");
        let line = isolation_failure_line(false, "boom".into());
        assert_eq!(line.render(), "Isolation skipped: boom", "nothing was cleaned: it really was skipped");
    }

    #[test]
    fn d14_the_saved_mode_says_whether_the_cleanup_ran() {
        for (mode, expected) in [
            (None, "Isolation skipped: x"),
            (Some("Off"), "Isolation skipped: x"),
            (Some("nuclear"), "Isolation skipped: x"),
            (Some("Light"), "Isolation incomplete: x"),
            (Some("full"), "Isolation incomplete: x"),
        ] {
            let (settings, path) = scratch_settings("d14");
            if let Some(mode) = mode {
                settings.set("Isolation", "Mode", mode).unwrap();
            }
            assert_eq!(isolation_failure_log(&settings, "x".into()).render(), expected, "{mode:?}");
            let _ = std::fs::remove_file(path);
        }
    }

    #[test]
    fn d5_items_that_could_not_be_removed_become_a_warning() {
        assert!(isolation_cleanup_warning(0).is_none());
        let warning = isolation_cleanup_warning(3).expect("warning");
        assert_eq!(warning.render(), "3 item(s) could not be removed during isolation");
    }

    #[test]
    fn d5_d14_the_launch_logs_through_the_isolation_helpers() {
        let launch = include_str!("launch.rs").replace("\r\n", "\n");
        assert_eq!(launch.matches("isolation_failure_log(&settings, err)").count(), 2, "single launch and queue");
        assert_eq!(launch.matches("isolation_cleanup_warning(report.failed_items)").count(), 2);
        assert!(!launch.contains("log_msg!(\"Isolation skipped"), "the launch no longer picks the phrase itself");
    }
}

// Contrato do lote B03 (docs/gpl-rewrite/specs/B03-isolation.md, §12).
#[cfg(test)]
#[path = "__contract__/b03_isolation_commands_contract_tests.rs"]
mod b03_isolation_commands_contract_tests;
