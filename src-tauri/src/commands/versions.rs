// Versões do Roblox instaladas pelo app: os comandos da tela "Roblox
// Versions" e de Settings › Versions, e o que desinstalar uma versão limpa
// (padrão e contas que a escolheram). Download, pastas e checagem de versão
// velha ficam em platform/windows/versions.rs; o catálogo em data/versions.rs.
// Regras em docs/features/roblox-versions.md.

/// O id de uma versão do catálogo: `"<canal>:<hash>"`, sem normalizar nada.
/// Quem divide usa o primeiro `:` (o canal nunca tem `:`).
pub fn version_id_of(channel: &str, version_hash: &str) -> String {
    let mut id = String::with_capacity(channel.len() + version_hash.len() + 1);
    id.push_str(channel);
    id.push(':');
    id.push_str(version_hash);
    id
}

/// Nomes que querem dizer "a produção do Roblox" no canal digitado à mão.
fn names_production_channel(channel: &str) -> bool {
    channel.is_empty() || ["live", "production"].iter().any(|alias| channel.eq_ignore_ascii_case(alias))
}

/// Canal de uma instalação nova: sem espaços nas pontas; em branco ou um nome
/// da produção (`live`, `production`, qualquer caixa) vira `LIVE`, o nome que
/// o CDN usa — assim `live` e `LIVE` não viram duas pastas e dois ids (D3 da
/// reescrita B04). Outro canal fica com a caixa que veio.
pub fn normalize_install_channel(channel: &str) -> String {
    let channel = channel.trim();
    if names_production_channel(channel) {
        "LIVE".to_string()
    } else {
        channel.to_string()
    }
}

pub fn normalize_install_version_hash(version_hash: &str) -> Result<String, String> {
    match version_hash.trim() {
        "" => Err("Version hash is required".to_string()),
        hash => Ok(hash.to_string()),
    }
}

/// Id da instalação (o que liga os eventos de progresso à linha da tela). Em
/// branco, um id novo pelo relógio.
pub fn normalize_install_id(install_id: &str, now: i64) -> String {
    let trimmed = install_id.trim();
    if trimmed.is_empty() {
        format!("install-{now}")
    } else {
        trimmed.to_string()
    }
}

/// Evento que avisa as telas que o catálogo ou o padrão (`Versions.DefaultVersion`)
/// mudou por um caminho que elas não acompanham (o diálogo "Roblox Versions",
/// o aviso de versão velha do launch). Settings › Versions relê os dois; sem
/// isso o seletor seguia mostrando uma versão desinstalada (E2E B04, 20/11/2026).
pub(crate) const VERSIONS_CHANGED_EVENT: &str = "versions-changed";

/// Emite `versions-changed`. Falha ao emitir não muda o resultado do comando.
pub(crate) fn announce_versions_changed<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    let _ = app.emit(VERSIONS_CHANGED_EVENT, ());
}

/// O valor de `Versions.DefaultVersion`: o id sem espaços, ou `""` para "a
/// instalação oficial do Roblox".
pub fn normalize_default_version(version_id: Option<String>) -> String {
    version_id.as_deref().map(str::trim).unwrap_or_default().to_string()
}

/// O campo `RobloxVersion` de uma conta: `None` apaga o campo.
pub fn normalize_account_version_override(version_id: Option<String>) -> Option<String> {
    let value = version_id?.trim().to_string();
    if value.is_empty() {
        None
    } else {
        Some(value)
    }
}

/// Há cliente aberto **nesta** versão do catálogo. `None` no conjunto é um
/// cliente na instalação oficial: nunca conta.
pub fn version_is_running(running_keys: &HashSet<Option<String>>, version_id: &str) -> bool {
    running_keys.iter().flatten().any(|key| key == version_id)
}

/// Tira a versão de onde ela foi escolhida: o padrão (`Versions.DefaultVersion`)
/// e o campo `RobloxVersion` de cada conta. Nada mais da conta muda (cookie,
/// senha e histórico vêm do que está guardado). Usada pelo desinstalar e pelo
/// "usar a versão atual" do aviso de versão velha (`launch_shared.rs`).
pub(crate) fn stop_using_version(
    settings: &SettingsStore,
    accounts: &AccountStore,
    version_id: &str,
) -> Result<(), String> {
    if settings.get_string("Versions", "DefaultVersion") == version_id {
        // Volta para a instalação oficial do Roblox.
        let official = "";
        settings.set("Versions", "DefaultVersion", official)?;
    }
    let chose_it = |account: &data::accounts::Account| {
        account.fields.get("RobloxVersion").map(String::as_str) == Some(version_id)
    };
    for account in accounts.get_all()?.into_iter().filter(chose_it) {
        // Só o campo, dentro da trava (F-09); quem trocou de versão no meio fica com a nova.
        accounts.update_with(account.user_id, |account| {
            if chose_it(account) {
                account.fields.remove("RobloxVersion");
            }
        })?;
    }
    Ok(())
}

/// A entrada que o desinstalar vai tirar: a de canal e hash exatos (é o que a
/// tela manda) ou, sem ela, a do canal normalizado (D16 da reescrita B04: canal
/// em branco ou `live` acha a versão `LIVE`).
fn uninstall_target(
    catalog: &VersionsCatalogStore,
    channel: &str,
    version_hash: &str,
) -> (String, String, Option<data::versions::VersionEntry>) {
    if let Some(entry) = catalog.find(&version_id_of(channel, version_hash)) {
        return (channel.to_string(), version_hash.to_string(), Some(entry));
    }
    let normalized = normalize_install_channel(channel);
    let entry = catalog.find(&version_id_of(&normalized, version_hash));
    (normalized, version_hash.to_string(), entry)
}

/// Uma linha da lista de instaladas: a entrada do catálogo como está gravada
/// mais `filesMissing`, calculado na hora (nunca vai para o `RAMVersions.json`).
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledVersionView {
    #[serde(flatten)]
    pub entry: crate::data::versions::VersionEntry,
    /// A pasta não tem mais o `RobloxPlayerBeta.exe` (apagada, renomeada). A
    /// tela avisa; nada é apagado sozinho (E2E B04, 20/11/2026).
    pub files_missing: bool,
}

pub fn installed_versions_view(entries: Vec<crate::data::versions::VersionEntry>) -> Vec<InstalledVersionView> {
    entries
        .into_iter()
        .map(|entry| {
            let files_missing = !entry.has_player_exe();
            InstalledVersionView { entry, files_missing }
        })
        .collect()
}

#[tauri::command]
fn versions_list_installed(
    catalog: tauri::State<'_, VersionsCatalogStore>,
) -> Result<Vec<InstalledVersionView>, String> {
    Ok(installed_versions_view(catalog.list()))
}

/// A lista de versões do Roblox: `{ current, past, pastError?,
/// catalogWarning? }`. A build atual vem do clientsettings e a lista com
/// número e data do DeployHistory.txt; build com o hash escondido pelo Roblox
/// chega com `versionHash: null`. Sem o DeployHistory, só a atual e
/// `pastError`; sem o clientsettings, só o histórico e `catalogWarning`. Só
/// falha quando nenhum dos dois responde. Nunca fala com a lista de terceiros.
#[tauri::command]
async fn versions_list_remote() -> Result<serde_json::Value, String> {
    #[cfg(target_os = "windows")]
    {
        let remote = platform::windows::fetch_remote_catalog().await?;
        let mut out = serde_json::json!({
            "current": remote.current,
            "past": remote.past,
        });
        if let Some(error) = remote.past_error {
            out["pastError"] = serde_json::Value::String(error);
        }
        if let Some(warning) = remote.catalog_warning {
            out["catalogWarning"] = serde_json::Value::String(warning);
        }
        Ok(out)
    }
    #[cfg(not(target_os = "windows"))]
    {
        Err("Available on Windows only".to_string())
    }
}

/// "Check for updates" de Settings › Versions: cada versão do catálogo contra
/// a build atual do canal dela. Só lê.
#[tauri::command]
async fn versions_check_outdated(
    catalog: tauri::State<'_, VersionsCatalogStore>,
) -> Result<serde_json::Value, String> {
    #[cfg(target_os = "windows")]
    {
        let checks = platform::windows::check_catalog_versions(&catalog).await;
        serde_json::to_value(checks).map_err(|e| e.to_string())
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = catalog;
        Err("Available on Windows only".to_string())
    }
}

#[tauri::command]
async fn versions_install(
    app: tauri::AppHandle,
    install_id: String,
    channel: String,
    version_hash: String,
    label: Option<String>,
    display_version: Option<String>,
) -> Result<crate::data::versions::VersionEntry, String> {
    let channel = normalize_install_channel(&channel);
    let version_hash = normalize_install_version_hash(&version_hash)?;
    let install_id = normalize_install_id(&install_id, chrono::Utc::now().timestamp_millis());
    #[cfg(target_os = "windows")]
    {
        platform::windows::install_version(app, install_id, channel, version_hash, label, display_version).await
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (app, install_id, channel, version_hash, label, display_version);
        Err("Available on Windows only".to_string())
    }
}

/// Desinstala uma versão do catálogo. Com cliente aberto nela, **recusa** (não
/// fecha nada). Depois apaga a pasta, tira do catálogo e deixa de usá-la no
/// padrão e nas contas.
#[tauri::command]
fn versions_uninstall(
    app: tauri::AppHandle,
    catalog: tauri::State<'_, VersionsCatalogStore>,
    settings: tauri::State<'_, SettingsStore>,
    accounts: tauri::State<'_, AccountStore>,
    channel: String,
    version_hash: String,
) -> Result<(), String> {
    let (channel, version_hash, entry) = uninstall_target(&catalog, &channel, &version_hash);
    let version_id = version_id_of(&channel, &version_hash);
    #[cfg(target_os = "windows")]
    {
        // Só recusa, nunca fecha: o cliente aberto nessa versão é de alguém.
        let processes = crate::platform::windows::tracker();
        processes.cleanup_dead_processes();
        if version_is_running(&processes.running_version_keys(), &version_id) {
            return Err(
                "Cannot uninstall: this Roblox version is currently running. Close all accounts using it first."
                    .to_string(),
            );
        }
        let recorded = entry.as_ref().map(|e| e.install_path.as_str());
        if !platform::windows::uninstall_version_folder(recorded, &channel, &version_hash)? {
            eprintln!(
                "The files of {version_id} were left in place: its folder is outside the app's Roblox versions folder, or the Roblox website's Play button opens it and no other build could take its place."
            );
        }
    }
    #[cfg(not(target_os = "windows"))]
    let _ = &entry;
    catalog.remove(&channel, &version_hash)?;
    let result = stop_using_version(&settings, &accounts, &version_id);
    // Mesmo com erro no padrão/contas, o catálogo já mudou: a tela relê.
    announce_versions_changed(&app);
    result
}

#[tauri::command]
fn versions_set_default(
    app: tauri::AppHandle,
    settings: tauri::State<'_, SettingsStore>,
    version_id: Option<String>,
) -> Result<(), String> {
    settings.set("Versions", "DefaultVersion", &normalize_default_version(version_id))?;
    announce_versions_changed(&app);
    Ok(())
}

/// Versão própria de uma conta (campo `RobloxVersion`). Grava pela
/// `AccountStore::update` com a conta como está guardada: só o campo muda.
#[tauri::command]
fn versions_set_account_override(
    accounts: tauri::State<'_, AccountStore>,
    user_id: i64,
    version_id: Option<String>,
) -> Result<(), String> {
    let version = normalize_account_version_override(version_id);
    // Só o campo, dentro da trava (F-09).
    accounts
        .update_with(user_id, |account| match version {
            Some(id) => {
                account.fields.insert("RobloxVersion".to_string(), id);
            }
            None => {
                account.fields.remove("RobloxVersion");
            }
        })?
        .ok_or_else(|| "Account not found".to_string())
        .map(|_| ())
}

#[tauri::command]
fn versions_set_label(
    app: tauri::AppHandle,
    catalog: tauri::State<'_, VersionsCatalogStore>,
    channel: String,
    version_hash: String,
    label: Option<String>,
) -> Result<(), String> {
    catalog.set_label(&channel, &version_hash, label)?;
    announce_versions_changed(&app);
    Ok(())
}

/// "Manter esta versão": abre mesmo velha, sem perguntar, no launch e no Auto Rejoin (ferramenta que só roda nela;
/// 01/12/2026). `keep = false` desfaz (Settings › Versions).
#[tauri::command]
fn versions_set_keep_outdated(
    app: tauri::AppHandle,
    catalog: tauri::State<'_, VersionsCatalogStore>,
    version_id: String,
    keep: bool,
) -> Result<(), String> {
    catalog.set_keep_outdated(version_id.trim(), keep)?;
    announce_versions_changed(&app);
    Ok(())
}

#[tauri::command]
fn versions_open_folder(
    catalog: tauri::State<'_, VersionsCatalogStore>,
    channel: String,
    version_hash: String,
) -> Result<(), String> {
    let entry = catalog
        .find(&version_id_of(&channel, &version_hash))
        .ok_or_else(|| "Version not found".to_string())?;
    #[cfg(target_os = "windows")]
    {
        let mut explorer = std::process::Command::new("explorer");
        explorer.arg(&entry.install_path);
        explorer.spawn().map(drop).map_err(|e| format!("Could not open folder: {e}"))
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = entry;
        Err("Available on Windows only".to_string())
    }
}

#[cfg(test)]
mod versions_command_tests {
    use super::*;

    /// O corpo de uma função do fonte: do nome até o primeiro `}` na coluna 0.
    fn fn_body<'a>(src: &'a str, signature: &str) -> &'a str {
        let start = src.find(signature).unwrap_or_else(|| panic!("{signature} not found"));
        let end = src[start..].find("\n}\n").map_or(src.len(), |i| start + i);
        &src[start..end]
    }

    /// E2E B04 (20/11/2026): desinstalar a versão padrão deixava Settings ›
    /// Versions mostrando a versão que já saiu. Todo caminho que muda o
    /// catálogo ou o padrão avisa a tela por `versions-changed`.
    #[test]
    fn every_change_to_the_catalog_or_the_default_announces_versions_changed() {
        assert_eq!(VERSIONS_CHANGED_EVENT, "versions-changed");
        let src = include_str!("versions.rs").replace("\r\n", "\n");
        for signature in [
            "fn versions_uninstall(",
            "fn versions_set_default(",
            "fn versions_set_label(",
            "fn versions_set_keep_outdated(",
        ] {
            assert!(
                fn_body(&src, signature).contains("announce_versions_changed(&app)"),
                "{signature} must announce versions-changed"
            );
        }
        let launch = include_str!("launch_shared.rs").replace("\r\n", "\n");
        let start = launch.find("OutdatedVersionChoice::SwitchToCurrent => {").expect("SwitchToCurrent arm");
        let arm = &launch[start..(start + 400).min(launch.len())];
        assert!(arm.contains("announce_versions_changed(app)"), "switching away from an outdated version must announce it");
    }

    #[test]
    fn version_id_of_joins_channel_and_hash_with_a_colon() {
        assert_eq!(version_id_of("LIVE", "version-abc123"), "LIVE:version-abc123");
        assert_eq!(version_id_of("", ""), ":");
    }

    #[test]
    fn version_id_of_round_trips_through_the_split_the_launcher_uses() {
        let id = version_id_of("zintegration", "version-deadbeef");
        let (channel, hash) = id.split_once(':').unwrap();
        assert_eq!(channel, "zintegration");
        assert_eq!(hash, "version-deadbeef");
    }

    #[test]
    fn normalize_install_channel_defaults_to_live_when_blank() {
        assert_eq!(normalize_install_channel(""), "LIVE");
        assert_eq!(normalize_install_channel("   "), "LIVE");
        assert_eq!(normalize_install_channel("\t\n"), "LIVE");
    }

    #[test]
    fn normalize_install_channel_trims_but_keeps_the_case() {
        assert_eq!(normalize_install_channel("  ZCanary "), "ZCanary");
        // D3 da reescrita B04 (16/11/2026): os nomes da produção viram `LIVE`
        // (antes `live` ficava como veio e virava outra pasta e outro id).
        assert_eq!(normalize_install_channel("live"), "LIVE");
    }

    #[test]
    fn normalize_install_version_hash_rejects_blank_input() {
        assert_eq!(
            normalize_install_version_hash("").unwrap_err(),
            "Version hash is required"
        );
        assert_eq!(
            normalize_install_version_hash("      ").unwrap_err(),
            "Version hash is required"
        );
    }

    #[test]
    fn normalize_install_version_hash_trims_a_valid_hash() {
        assert_eq!(
            normalize_install_version_hash("  version-abc123  ").unwrap(),
            "version-abc123"
        );
    }

    #[test]
    fn normalize_install_id_generates_a_time_based_id_when_blank() {
        assert_eq!(normalize_install_id("", 1_700_000_000_000), "install-1700000000000");
        assert_eq!(normalize_install_id("   ", 0), "install-0");
        assert_eq!(normalize_install_id("", -1), "install--1");
    }

    #[test]
    fn normalize_install_id_trims_a_caller_supplied_id() {
        assert_eq!(normalize_install_id("  my-install  ", 1), "my-install");
        assert_eq!(normalize_install_id("インストール", 1), "インストール");
    }

    fn running_keys(keys: &[Option<&str>]) -> HashSet<Option<String>> {
        keys.iter()
            .map(|k| k.map(|v| v.to_string()))
            .collect()
    }

    #[test]
    fn version_is_running_matches_only_the_exact_version_key() {
        let running = running_keys(&[Some("LIVE:version-aaa"), None]);
        assert!(version_is_running(&running, "LIVE:version-aaa"));
        assert!(!version_is_running(&running, "LIVE:version-bbb"));
        assert!(!version_is_running(&running, "live:version-aaa"));
        assert!(!version_is_running(&running, ""));
    }

    #[test]
    fn version_is_running_ignores_clients_on_the_default_install() {
        // `None` is "running the default Roblox install", which is never a
        // catalog version, so uninstalling a catalog build stays allowed.
        assert!(!version_is_running(&running_keys(&[None]), "LIVE:version-aaa"));
        assert!(!version_is_running(&running_keys(&[]), "LIVE:version-aaa"));
    }

    fn entry_in(dir: &std::path::Path, hash: &str) -> crate::data::versions::VersionEntry {
        crate::data::versions::VersionEntry {
            channel: "LIVE".to_string(),
            version_hash: hash.to_string(),
            binary_type: "WindowsPlayer".to_string(),
            display_version: None,
            install_path: dir.join(hash).to_string_lossy().into_owned(),
            install_size_bytes: 349 * 1024 * 1024,
            installed_at: None,
            last_launched_at: None,
            user_label: None,
            keep_outdated: false,
        }
    }

    /// E2E B04 (20/11/2026): a pasta da versão sumiu e a lista seguia com
    /// "349 MB" sem aviso. A lista diz `filesMissing` pela mesma regra do
    /// launch (sem `RobloxPlayerBeta.exe` = sem arquivos) e não apaga nada.
    #[test]
    fn the_installed_list_flags_a_version_whose_player_exe_is_gone() {
        let stamp = chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default();
        let dir = std::env::temp_dir().join(format!("versions-missing-{stamp}"));
        std::fs::create_dir_all(dir.join("version-here")).unwrap();
        std::fs::write(dir.join("version-here").join("RobloxPlayerBeta.exe"), b"x").unwrap();
        std::fs::create_dir_all(dir.join("version-empty")).unwrap();
        let entries = vec![entry_in(&dir, "version-here"), entry_in(&dir, "version-gone"), entry_in(&dir, "version-empty")];

        let view = installed_versions_view(entries.clone());
        let json = serde_json::to_value(&view).unwrap();
        let flags: Vec<_> = json.as_array().unwrap().iter().map(|v| v["filesMissing"].as_bool()).collect();
        assert_eq!(flags, vec![Some(false), Some(true), Some(true)]);
        // O resto da entrada vai como antes (mesmos campos, mesma ordem).
        assert_eq!(json[0]["versionHash"], "version-here");
        assert_eq!(json[1]["installSizeBytes"], 349 * 1024 * 1024);
        assert!(dir.join("version-empty").exists(), "listing never deletes anything");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn normalize_default_version_trims_and_maps_none_to_empty() {
        assert_eq!(normalize_default_version(None), "");
        assert_eq!(normalize_default_version(Some("  ".to_string())), "");
        assert_eq!(
            normalize_default_version(Some("  LIVE:version-aaa ".to_string())),
            "LIVE:version-aaa"
        );
    }

    #[test]
    fn normalize_account_version_override_clears_on_blank_or_none() {
        assert_eq!(normalize_account_version_override(None), None);
        assert_eq!(normalize_account_version_override(Some(String::new())), None);
        assert_eq!(
            normalize_account_version_override(Some("   \t ".to_string())),
            None
        );
    }

    #[test]
    fn normalize_account_version_override_trims_a_real_version_id() {
        assert_eq!(
            normalize_account_version_override(Some(" LIVE:version-aaa ".to_string())),
            Some("LIVE:version-aaa".to_string())
        );
    }
}

/// Decisões da reescrita B04 (docs/gpl-rewrite/specs/B04-versions-windows-optimization.md,
/// "Decisões (16/11/2026)"): D3/D16 (canal da produção normalizado ao instalar e
/// ao desinstalar) e D5 (apelido sem espaços nas pontas).
#[cfg(test)]
mod b04_decision_versions_tests {
    use super::*;

    fn catalog(tag: &str) -> (VersionsCatalogStore, std::path::PathBuf) {
        let stamp = chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default();
        let dir = std::env::temp_dir().join(format!("b04-decision-{tag}-{stamp}"));
        std::fs::create_dir_all(&dir).unwrap();
        (VersionsCatalogStore::new(dir.join("RAMVersions.json")), dir)
    }

    fn entry(channel: &str, hash: &str) -> data::versions::VersionEntry {
        data::versions::VersionEntry {
            channel: channel.into(),
            version_hash: hash.into(),
            install_path: String::new(),
            display_version: None,
            binary_type: String::from("WindowsPlayer"),
            install_size_bytes: 0,
            installed_at: None,
            last_launched_at: None,
            user_label: None,
            keep_outdated: false,
        }
    }

    #[test]
    fn d3_every_name_of_production_installs_as_live() {
        for production in ["", "  ", "live", "LIVE", " Live ", "production", "PRODUCTION"] {
            assert_eq!(normalize_install_channel(production), "LIVE", "{production:?}");
        }
        assert_eq!(normalize_install_channel(" zcanary "), "zcanary");
        assert_eq!(normalize_install_channel("ZIntegration"), "ZIntegration");
    }

    #[test]
    fn d16_uninstall_finds_the_live_entry_by_any_production_name() {
        let (store, dir) = catalog("d16");
        store.upsert(entry("LIVE", "version-aa")).unwrap();
        for typed in ["", "live", " LIVE "] {
            let (channel, hash, found) = uninstall_target(&store, typed, "version-aa");
            assert_eq!((channel.as_str(), hash.as_str()), ("LIVE", "version-aa"), "{typed:?}");
            assert!(found.is_some(), "{typed:?}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn d16_an_old_lowercase_entry_is_still_removed_by_its_own_channel() {
        let (store, dir) = catalog("d16-legacy");
        std::fs::write(
            &store.file_path,
            r#"{"installed":[{"channel":"live","versionHash":"version-bb","binaryType":"WindowsPlayer","installPath":"C:/x"}]}"#,
        )
        .unwrap();
        let store = VersionsCatalogStore::new(store.file_path.clone());
        let (channel, _, found) = uninstall_target(&store, "live", "version-bb");
        assert_eq!(channel, "live");
        assert!(found.is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn d5_the_nickname_is_saved_without_surrounding_spaces() {
        let (store, dir) = catalog("d5");
        store.upsert(entry("LIVE", "version-cc")).unwrap();
        store.set_label("LIVE", "version-cc", Some("  Pre-Hyperion \t".into())).unwrap();
        assert_eq!(store.find("LIVE:version-cc").unwrap().user_label.as_deref(), Some("Pre-Hyperion"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

// Contrato do lote B04 (docs/gpl-rewrite/specs/B04-versions-windows-optimization.md, §12).
#[cfg(test)]
#[path = "__contract__/b04_versions_contract_tests.rs"]
mod b04_versions_contract_tests;
