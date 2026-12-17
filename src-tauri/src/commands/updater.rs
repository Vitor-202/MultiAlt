// Atualizador do app: de onde vem cada atualização (manifesto público para as
// grátis, servidor de licenças para as PRO), qual edição pode ser oferecida, e
// o par baixar/instalar que passa pela assinatura do plugin do Tauri.
//
// Entra na raiz do crate por `include!` em lib.rs, então tudo aqui é visível
// para os outros comandos (license_expiry.rs usa boa parte). Regras em
// docs/gpl-rewrite/specs/B12-updater.md e docs/development.md.
//
// ---- canais e edições -------------------------------------------------------

/// Canal de release que o app consulta. O `beta` também lê o `stable` e fica
/// com a mais nova (ver `select_preferred_update`).
const UPDATER_RELEASE_CHANNEL: &str = "beta";

// Uma edição só desde a 3.3.0 (decisão do dono, 16/12/2026): a grátis e a PRO.
// As instaladas até a 3.2.x consultam outros endereços (a antiga completa
// `<canal>-nexus-ws`, a antiga PRO padrão `pro-standard`); eles continuam
// entregando o instalador da edição única, pela publicação
// (.github/scripts/update-manifest-platforms.mjs) e pelo servidor de licenças.
// Lista congelada em `__contract__/fixtures/legacy_update_endpoints.json`.

/// A PRO. Era a PRO completa até a 3.2.x e é o endereço que ela consulta.
pub(crate) const PRO_FEATURE_CHANNEL: &str = "pro";
/// A grátis.
pub(crate) const FREE_FEATURE_CHANNEL: &str = "standard";

/// A edição deste binário, decidida na compilação.
pub(crate) const RUNNING_FEATURE_CHANNEL: &str = if false { PRO_FEATURE_CHANNEL } else { FREE_FEATURE_CHANNEL };

/// Códigos que a tela traduz quando o canal PRO não pode ser lido.
pub(crate) const LICENSE_ENDED: &str = "license_ended";
pub(crate) const LICENSE_REQUIRED: &str = "license_required";

const NO_PRO_BUILD: &str = "no_pro_build";

/// Texto do erro `ReleaseNotFound` do plugin: 404 ou manifesto ilegível.
const MISSING_MANIFEST_ERROR: &str = "Could not fetch a valid release JSON from the remote";

/// Onde o workflow de release publica os manifestos das edições grátis.
const FREE_MANIFEST_ROOT: &str = "https://raw.githubusercontent.com/luanmacea/MultiAlt/update-manifests";

const UPDATE_PROGRESS_EVENT: &str = "update-download-progress";
const DOWNLOAD_PROGRESS_INTERVAL: std::time::Duration = std::time::Duration::from_millis(100);

/// Nome do log do instalador MSI (citado pelo aviso de volta e pelo suporte).
const UPDATE_INSTALL_LOG_NAME: &str = "RAMUpdateInstall.log";

const TEST_VERSIONS_HEADER: &str = "X-MultiAlt-Test-Versions";

// Por que o app pede o instalador, para o painel do dono distinguir uma atualização, uma troca de edição e o "Update
// to PRO" de quem estava na grátis (duas cópias no mesmo PC liam como abuso). Só informação: o servidor não recusa nada por isso.
const DOWNLOAD_REASON_HEADER: &str = "X-MultiAlt-Download-Reason";
const FROM_EDITION_HEADER: &str = "X-MultiAlt-From-Edition";
const PORTABLE_HEADER: &str = "X-MultiAlt-Portable";

/// Por que um instalador PRO está sendo pedido.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DownloadReason {
    /// A checagem de atualização de sempre.
    Update,
    /// A PRO reinstalada pelo "Update to PRO" (mesmo caminho da troca de edição de antes).
    EditionSwitch,
    /// "Update to PRO" de quem roda uma build grátis.
    UpgradeToPro,
}

impl DownloadReason {
    fn as_header(self) -> &'static str {
        match self {
            DownloadReason::Update => "update",
            DownloadReason::EditionSwitch => "edition_switch",
            DownloadReason::UpgradeToPro => "upgrade_to_pro",
        }
    }
}

fn portable_header_value(portable: bool) -> &'static str {
    if portable {
        "1"
    } else {
        "0"
    }
}
/// Opção "Receive test versions" (Settings › Updates, seção General). Ausente
/// = ligada; só o texto `false` desliga.
const TEST_VERSIONS_SETTING: &str = "ReceiveTestVersions";

fn is_pro_channel(channel: &str) -> bool {
    channel == PRO_FEATURE_CHANNEL
}

/// Só a palavra `stable` (qualquer caixa, sem espaço em volta) é o stable.
fn normalize_updater_release_channel(raw: &str) -> &'static str {
    let wants_stable = raw.eq_ignore_ascii_case("stable");
    if wants_stable { "stable" } else { "beta" }
}

/// Vocabulário das edições, com os nomes antigos: as duas PRO de antes viram a
/// PRO, e todo o resto (inclusive a antiga completa, `nexus-ws`) a grátis.
fn normalize_updater_feature_channel(raw: &str) -> &'static str {
    match raw.to_ascii_lowercase().as_str() {
        "pro" | "pro-standard" | "pro-full" | "pro-nexus-ws" => PRO_FEATURE_CHANNEL,
        _ => FREE_FEATURE_CHANNEL,
    }
}

fn effective_feature_channel(requested: &'static str, running: &'static str) -> &'static str {
    if is_pro_channel(running) {
        running
    } else {
        requested
    }
}

/// O que fazer com o canal PRO conforme o estado da licença.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProChannelAccess {
    Check,
    RefreshFirst,
    LicenseEnded,
    LicenseRequired,
}

fn pro_channel_access(license_state: &str) -> ProChannelAccess {
    match license_state {
        // Abaixo da versão mínima o servidor ainda entrega o manifesto: é a
        // atualização que resolve.
        "active" | "update_needed" => ProChannelAccess::Check,
        "refresh_needed" => ProChannelAccess::RefreshFirst,
        "expired" => ProChannelAccess::LicenseEnded,
        _ => ProChannelAccess::LicenseRequired,
    }
}

/// O "Update to PRO" quer a licença ativa; um passe velho é renovado antes
/// (decisão do dono, D8 da spec B12).
fn upgrade_license_access(license_state: &str) -> ProChannelAccess {
    match license_state {
        "active" => ProChannelAccess::Check,
        "refresh_needed" => ProChannelAccess::RefreshFirst,
        _ => ProChannelAccess::LicenseRequired,
    }
}

fn update_check_plan(
    edition: &'static str,
    allow_switch: bool,
    access: ProChannelAccess,
    free_twin: Option<&'static str>,
) -> Result<(&'static str, bool), &'static str> {
    if !is_pro_channel(edition) {
        return Ok((edition, allow_switch));
    }
    let refusal = match access {
        ProChannelAccess::Check | ProChannelAccess::RefreshFirst => return Ok((edition, allow_switch)),
        ProChannelAccess::LicenseEnded => LICENSE_ENDED,
        ProChannelAccess::LicenseRequired => LICENSE_REQUIRED,
    };
    match free_twin {
        Some(free) if !is_pro_channel(free) => Ok((free, false)),
        _ => Err(refusal),
    }
}

fn free_mode_update_channel() -> Option<&'static str> {
    None
}

fn license_state_now() -> &'static str {
    crate::license::init().status(crate::license::now_unix()).state
}

/// Renova o passe uma vez se `rule` pedir e devolve o veredito com o estado
/// novo (sem internet, o veredito pode continuar `RefreshFirst`).
async fn license_access_after_refresh(rule: fn(&str) -> ProChannelAccess) -> ProChannelAccess {
    let first = rule(license_state_now());
    if first != ProChannelAccess::RefreshFirst {
        return first;
    }
    // O resultado da renovação não importa: vale o estado que ficou.
    let _ = crate::license::init().refresh().await;
    rule(license_state_now())
}

/// Endereço do manifesto de um canal.
fn update_endpoint(release_channel: &str, feature_channel: &str) -> Result<reqwest::Url, String> {
    let address = if is_pro_channel(feature_channel) {
        // As três variáveis entre chaves duplas são trocadas pelo plugin.
        format!(
            "{}/v1/update/{}/{{{{target}}}}/{{{{arch}}}}/{{{{current_version}}}}",
            crate::license::client::LICENSE_API_BASE.trim_end_matches('/'),
            feature_channel
        )
    } else {
        format!("{FREE_MANIFEST_ROOT}/{release_channel}/latest.json")
    };
    reqwest::Url::parse(&address).map_err(|e| format!("Invalid updater endpoint: {e}"))
}

/// Quando a versão do manifesto vale como atualização: só mais nova, ou a
/// mesma quando a pessoa pediu para trocar de edição.
fn update_is_offered(
    current: &semver::Version,
    remote: &semver::Version,
    running_feature_channel: &str,
    wanted_feature_channel: &str,
    allow_edition_switch: bool,
) -> bool {
    use std::cmp::Ordering;
    match remote.cmp(current) {
        Ordering::Greater => true,
        Ordering::Equal => allow_edition_switch && running_feature_channel != wanted_feature_channel,
        Ordering::Less => false,
    }
}

fn parse_semver(raw: &str) -> Option<semver::Version> {
    let without_prefix = raw.trim().trim_start_matches('v');
    semver::Version::parse(without_prefix).ok()
}

// ---- versões de teste da PRO (beta testers) ----------------------------------

/// A build pede versões de teste? Só a PRO, e só com a opção não desligada.
fn test_versions_wanted(running_feature_channel: &str, setting: Option<&str>) -> bool {
    is_pro_channel(running_feature_channel) && !setting.is_some_and(|v| v.trim().eq_ignore_ascii_case("false"))
}

/// `update_is_offered` mais a regra das versões de teste: num canal PRO, uma
/// versão prerelease (`3.1.0-beta.1`) só vale quando a checagem pediu teste.
/// Sem downgrade: quem está num teste só sai dele para uma versão maior (a
/// stable do mesmo número, `3.1.0-beta.2 < 3.1.0`, já é maior).
fn offered_on_channel(
    current: &semver::Version,
    remote: &semver::Version,
    running_feature_channel: &str,
    wanted_feature_channel: &str,
    allow_edition_switch: bool,
    test_versions: bool,
) -> bool {
    update_is_offered(current, remote, running_feature_channel, wanted_feature_channel, allow_edition_switch)
        && (!is_pro_channel(wanted_feature_channel) || test_versions || remote.pre.is_empty())
}

/// A checagem com teste falhou: repetir só com a stable, menos quando o erro é
/// da licença (aí a stable falharia igual, e a tela trata o código).
fn retry_without_test_versions(message: &str) -> bool {
    message != LICENSE_REQUIRED && message != LICENSE_ENDED
}

fn test_versions_header_value(test_versions: bool) -> &'static str {
    if test_versions {
        "on"
    } else {
        "off"
    }
}

/// O valor guardado de "Receive test versions" (sem store = padrão, ligada).
fn receive_test_versions_setting(handle: &tauri::AppHandle) -> Option<String> {
    tauri::Manager::try_state::<SettingsStore>(handle)?
        .get("General", TEST_VERSIONS_SETTING)
        .ok()
        .flatten()
}

// ---- estado entre checar, baixar e instalar --------------------------------

/// (atualização, canal de release, canal de recursos) da checagem que a achou.
type PendingUpdate = (tauri_plugin_updater::Update, String, String);

/// O que a última checagem escolheu e o pacote já baixado dela.
#[derive(Default)]
struct UpdaterRuntimeState {
    /// (chave do pacote, bytes já conferidos pelo plugin).
    downloaded_bytes: std::sync::Mutex<Option<(String, Vec<u8>)>>,
    /// `None` quando a última checagem não achou nada.
    pending_update: std::sync::Mutex<Option<PendingUpdate>>,
}

/// Identifica o pacote: bytes baixados para outra chave não são instalados.
fn update_payload_key(update: Option<&PendingUpdate>) -> Option<String> {
    update.map(|(found, release, feature)| {
        [
            found.version.as_str(),
            found.target.as_str(),
            found.download_url.as_str(),
            found.signature.as_str(),
            release.as_str(),
            feature.as_str(),
        ]
        .join("|")
    })
}

/// Entre o canal principal e o `stable` de reserva: o `stable` só vence com
/// as duas versões legíveis e a dele maior.
fn select_preferred_update(primary: Option<PendingUpdate>, fallback: Option<PendingUpdate>) -> Option<PendingUpdate> {
    let (Some(main), Some(spare)) = (&primary, &fallback) else {
        return primary.or(fallback);
    };
    if spare_is_newer(&main.0.version, &spare.0.version) {
        fallback
    } else {
        primary
    }
}

/// O `stable` de reserva só vence com as duas versões legíveis e a dele maior.
fn spare_is_newer(main: &str, spare: &str) -> bool {
    match (parse_semver(main), parse_semver(spare)) {
        (Some(main_version), Some(spare_version)) => spare_version > main_version,
        _ => false,
    }
}

/// Canal principal: "sem manifesto" é "nada para atualizar"; o resto sobe.
fn primary_channel_result<T>(result: Result<Option<T>, String>) -> Result<Option<T>, String> {
    match result {
        Err(message) if message.contains(MISSING_MANIFEST_ERROR) => Ok(None),
        other => other,
    }
}

/// Canal de reserva: nenhum erro dele derruba a checagem.
fn fallback_channel_result<T>(result: Result<Option<T>, String>) -> Result<Option<T>, String> {
    result.or_else(|message| {
        eprintln!("[updater] fallback channel ignored: {message}");
        Ok(None)
    })
}

/// O "Update to PRO" precisa de uma build: sem manifesto (404 do servidor de
/// licenças) ou sem atualização é `no_pro_build` (decisão do dono, D9).
fn pro_build_result<T>(result: Result<Option<T>, String>) -> Result<T, String> {
    match result {
        Ok(Some(found)) => Ok(found),
        Ok(None) => Err(NO_PRO_BUILD.to_string()),
        Err(message) if message.contains(MISSING_MANIFEST_ERROR) => Err(NO_PRO_BUILD.to_string()),
        Err(message) => Err(message),
    }
}

// ---- download e instalação ---------------------------------------------------

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct UpdaterCheckResponse {
    /// Canais da checagem que achou (o `stable` de reserva diz `stable`).
    release_channel: String,
    feature_channel: String,
    version: String,
    current_version: String,
    /// Data do manifesto (`Display` do plugin) e notas; vazias se faltarem.
    date: String,
    body: String,
}

#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct UpdateDownloadProgress {
    downloaded: u64,
    total: Option<u64>,
}

/// O plugin avisa a cada pedaço; a tela só precisa de um aviso a cada 100 ms
/// (e sempre do primeiro e do último).
#[derive(Default)]
struct DownloadProgressThrottle {
    last_emit: Option<std::time::Instant>,
}

impl DownloadProgressThrottle {
    fn should_emit(&mut self, now: std::time::Instant, finished: bool) -> bool {
        let due = match self.last_emit {
            None => true,
            Some(previous) => finished || now.saturating_duration_since(previous) >= DOWNLOAD_PROGRESS_INTERVAL,
        };
        if due {
            self.last_emit = Some(now);
        }
        due
    }
}

/// O MSI roda sem janela; o log detalhado é o que sobra quando ele falha. O
/// NSIS não entende `/l*v`.
fn update_installer_args(bundle: Option<tauri::utils::config::BundleType>, log_path: &std::path::Path) -> Vec<String> {
    if matches!(bundle, Some(tauri::utils::config::BundleType::Msi)) {
        vec!["/l*v".to_string(), format!("\"{}\"", log_path.display())]
    } else {
        Vec::new()
    }
}

fn update_install_log_path() -> std::path::PathBuf {
    crate::data::settings::get_runtime_data_dir().join(UPDATE_INSTALL_LOG_NAME)
}

/// Consulta um canal só. `test_versions` só vale nos canais PRO (cabeçalho
/// para o servidor e aceite de versão prerelease).
async fn check_update_for_channel(
    handle: &tauri::AppHandle,
    release: &str,
    edition: &str,
    allow_switch: bool,
    test_versions: bool,
    reason: DownloadReason,
) -> Result<Option<PendingUpdate>, String> {
    let endpoint = update_endpoint(release, edition)?;
    let mut builder = tauri_plugin_updater::UpdaterExt::updater_builder(handle);
    // No Windows o plugin sai com `process::exit(0)` depois deste gancho, sem
    // `RunEvent::Exit`: grava aqui o que estiver pendente das contas (RAM+ item
    // B; auditoria, 05/12/2026). O gancho padrão do plugin era só o
    // `cleanup_before_exit`, que continua.
    let exit_app = handle.clone();
    builder = builder.on_before_exit(move || {
        flush_accounts_on_exit(&exit_app);
        exit_app.cleanup_before_exit();
    });

    if is_pro_channel(edition) {
        let pass = crate::license::init()
            .current_pass()
            .ok_or_else(|| LICENSE_REQUIRED.to_string())?;
        builder = builder
            .header("Authorization", format!("Pass {pass}"))
            .map_err(|e| format!("Failed to configure updater: {e}"))?
            .header(TEST_VERSIONS_HEADER, test_versions_header_value(test_versions))
            .map_err(|e| format!("Failed to configure updater: {e}"))?
            .header(DOWNLOAD_REASON_HEADER, reason.as_header())
            .map_err(|e| format!("Failed to configure updater: {e}"))?
            .header(FROM_EDITION_HEADER, RUNNING_FEATURE_CHANNEL)
            .map_err(|e| format!("Failed to configure updater: {e}"))?
            .header(PORTABLE_HEADER, portable_header_value(crate::data::settings::is_portable_copy()))
            .map_err(|e| format!("Failed to configure updater: {e}"))?;
    }

    let wanted = edition.to_string();
    let updater = builder
        .version_comparator(move |current, remote| {
            offered_on_channel(&current, &remote.version, RUNNING_FEATURE_CHANNEL, &wanted, allow_switch, test_versions)
        })
        .endpoints(vec![endpoint])
        .map_err(|e| format!("Failed to configure updater endpoint: {e}"))?
        .installer_args(update_installer_args(tauri::utils::platform::bundle_type(), &update_install_log_path()))
        .build()
        .map_err(|e| format!("Failed to initialize updater: {e}"))?;

    let found = updater
        .check()
        .await
        .map_err(|e| format!("Failed to check for updates: {e}"))?;
    Ok(found.map(|update| (update, release.to_string(), edition.to_string())))
}

/// Checagem que pede as versões de teste e, se ela falhar por qualquer motivo
/// que não seja a licença, repete só com a stable (regra nº 1: o teste nunca
/// tira a atualização normal de ninguém). A falha fica só no log.
async fn check_with_test_fallback(
    handle: &tauri::AppHandle,
    release: &str,
    edition: &str,
    allow_switch: bool,
    test_versions: bool,
    reason: DownloadReason,
) -> Result<Option<PendingUpdate>, String> {
    if !test_versions {
        return check_update_for_channel(handle, release, edition, allow_switch, false, reason).await;
    }
    match check_update_for_channel(handle, release, edition, allow_switch, true, reason).await {
        Err(message) if retry_without_test_versions(&message) => {
            eprintln!("[updater] test-version check failed, checking the stable one only: {message}");
            check_update_for_channel(handle, release, edition, allow_switch, false, reason).await
        }
        other => other,
    }
}

fn lock_error(error: impl std::fmt::Display) -> String {
    error.to_string()
}

/// Guarda a atualização escolhida; os bytes baixados de outro pacote saem.
fn remember_pending_update(state: &UpdaterRuntimeState, chosen: Option<PendingUpdate>) -> Result<(), String> {
    let mut pending = state.pending_update.lock().map_err(lock_error)?;
    if update_payload_key(pending.as_ref()) != update_payload_key(chosen.as_ref()) {
        *state.downloaded_bytes.lock().map_err(lock_error)? = None;
    }
    *pending = chosen;
    Ok(())
}

// ---- comandos ----------------------------------------------------------------

#[tauri::command]
async fn check_for_updates_with_channels(
    handle: tauri::AppHandle,
    runtime: tauri::State<'_, UpdaterRuntimeState>,
    release_channel: Option<String>,
    feature_channel: Option<String>,
    allow_edition_switch: Option<bool>,
) -> Result<Option<UpdaterCheckResponse>, String> {
    let mut allow = allow_edition_switch.unwrap_or(false);
    let release = normalize_updater_release_channel(release_channel.as_deref().unwrap_or(UPDATER_RELEASE_CHANNEL));
    let asked = feature_channel
        .as_deref()
        .filter(|raw| !raw.trim().is_empty())
        .unwrap_or(RUNNING_FEATURE_CHANNEL);
    let mut edition = effective_feature_channel(normalize_updater_feature_channel(asked), RUNNING_FEATURE_CHANNEL);

    if is_pro_channel(edition) {
        // Sem internet o passe velho ainda vai; o servidor decide. Sem key
        // valendo, a grátis do mesmo tamanho (ou o erro, interruptor desligado).
        let access = license_access_after_refresh(pro_channel_access).await;
        (edition, allow) = update_check_plan(edition, allow, access, free_mode_update_channel()).map_err(String::from)?;
    }

    let test_versions = is_pro_channel(edition)
        && test_versions_wanted(RUNNING_FEATURE_CHANNEL, receive_test_versions_setting(&handle).as_deref());
    let reason = if allow { DownloadReason::EditionSwitch } else { DownloadReason::Update };
    let primary = primary_channel_result(check_with_test_fallback(&handle, release, edition, allow, test_versions, reason).await)?;
    let fallback = if release == "beta" && !is_pro_channel(edition) {
        fallback_channel_result(check_update_for_channel(&handle, "stable", edition, allow, false, reason).await)?
    } else {
        None
    };
    let chosen = select_preferred_update(primary, fallback);

    let response = chosen.as_ref().map(|(update, release_used, feature_used)| UpdaterCheckResponse {
        version: update.version.clone(),
        current_version: update.current_version.clone(),
        date: update.date.map(|d| d.to_string()).unwrap_or_default(),
        body: update.body.clone().unwrap_or_default(),
        release_channel: release_used.clone(),
        feature_channel: feature_used.clone(),
    });
    remember_pending_update(&runtime, chosen)?;
    Ok(response)
}

#[tauri::command]
async fn download_selected_update(
    handle: tauri::AppHandle,
    runtime: tauri::State<'_, UpdaterRuntimeState>,
) -> Result<(), String> {
    let pending = runtime
        .pending_update
        .lock()
        .map_err(lock_error)?
        .clone()
        .ok_or_else(|| "No pending update selected".to_string())?;
    let key = update_payload_key(Some(&pending)).unwrap_or_default();

    let mut received: u64 = 0;
    let mut throttle = DownloadProgressThrottle::default();
    let bytes = pending
        .0
        .download(
            |chunk, total| {
                received = received.saturating_add(chunk as u64);
                let finished = total.is_some_and(|size| received >= size);
                if throttle.should_emit(std::time::Instant::now(), finished) {
                    let progress = UpdateDownloadProgress { downloaded: received, total };
                    let _ = tauri::Emitter::emit(&handle, UPDATE_PROGRESS_EVENT, progress);
                }
            },
            || {},
        )
        .await
        .map_err(|e| format!("Failed to download update: {e}"))?;

    *runtime.downloaded_bytes.lock().map_err(lock_error)? = Some((key, bytes));
    Ok(())
}

/// O clique em instalar. A build grátis por cima de uma PRO sem key passa antes
/// pelas conferências da volta ao grátis (`free_update_install_guard`).
#[tauri::command]
async fn install_selected_update(runtime: tauri::State<'_, UpdaterRuntimeState>) -> Result<(), String> {
    free_update_install_guard(&runtime).await?;
    install_pending_update(&runtime)
}

/// A build grátis não instala nada por cima de uma PRO: nada a conferir.
async fn free_update_install_guard(_runtime: &UpdaterRuntimeState) -> Result<(), String> {
    Ok(())
}

/// Instala a atualização escolhida com os bytes já baixados dela. Quem chama
/// já fez as conferências do caminho dele.
fn install_pending_update(runtime: &UpdaterRuntimeState) -> Result<(), String> {
    let pending = runtime.pending_update.lock().map_err(lock_error)?;
    let Some(selected) = pending.as_ref() else {
        return Err("No pending update selected".to_string());
    };
    let downloaded = runtime.downloaded_bytes.lock().map_err(lock_error)?;
    let Some((key, bytes)) = downloaded.as_ref() else {
        return Err("No downloaded update found".to_string());
    };
    if update_payload_key(Some(selected)).as_deref() != Some(key.as_str()) {
        return Err("Downloaded update no longer matches selected channel/version. Download again.".to_string());
    }
    // No Windows o plugin fecha o app aqui e o instalador o abre de novo: a
    // saída não espera para anotar quem continua aberto (`exit_census.rs`).
    exit_for_update_begin();
    selected.0.install(bytes).map_err(|e| {
        exit_for_update_cancel();
        format!("Failed to install update: {e}")
    })
}

/// "Update to PRO" (página Plans): instala a PRO. Contas, settings e a pasta de
/// dados ficam.
#[tauri::command]
async fn license_upgrade_to_pro(
    handle: tauri::AppHandle,
    runtime: tauri::State<'_, UpdaterRuntimeState>,
) -> Result<(), String> {
    if license_access_after_refresh(upgrade_license_access).await != ProChannelAccess::Check {
        return Err(LICENSE_REQUIRED.to_string());
    }
    let target = PRO_FEATURE_CHANNEL;
    // Vindo da grátis, nunca uma versão de teste; na PRO, segue a opção.
    let test_versions = test_versions_wanted(RUNNING_FEATURE_CHANNEL, receive_test_versions_setting(&handle).as_deref());
    // Quem roda uma build grátis e clica em "Update to PRO" é outro caso de quem já está na PRO.
    let reason = if is_pro_channel(RUNNING_FEATURE_CHANNEL) { DownloadReason::EditionSwitch } else { DownloadReason::UpgradeToPro };
    let found = pro_build_result(check_with_test_fallback(&handle, "stable", target, true, test_versions, reason).await)?;

    *runtime.pending_update.lock().map_err(lock_error)? = Some(found);
    *runtime.downloaded_bytes.lock().map_err(lock_error)? = None;

    download_selected_update(handle, runtime.clone()).await?;
    install_pending_update(&runtime)
}

#[tauri::command]
fn get_running_feature_channel() -> &'static str {
    RUNNING_FEATURE_CHANNEL
}

#[cfg(test)]
mod updater_tests {
    use super::*;

    #[test]
    fn upgrade_to_pro_refreshes_an_old_pass_before_refusing() {
        assert_eq!(upgrade_license_access("active"), ProChannelAccess::Check);
        assert_eq!(upgrade_license_access("refresh_needed"), ProChannelAccess::RefreshFirst);
        for refused in ["update_needed", "expired", "none", "invalid", "blocked", ""] {
            assert_eq!(upgrade_license_access(refused), ProChannelAccess::LicenseRequired, "{refused:?}");
        }
    }

    #[test]
    fn upgrade_to_pro_reads_a_missing_pro_manifest_as_no_pro_build() {
        let missing = format!("Failed to check for updates: {MISSING_MANIFEST_ERROR}");
        assert_eq!(pro_build_result::<u8>(Err(missing)), Err(NO_PRO_BUILD.to_string()));
        assert_eq!(pro_build_result::<u8>(Ok(None)), Err(NO_PRO_BUILD.to_string()));
        assert_eq!(pro_build_result(Ok(Some(4u8))), Ok(4));
        let offline = "Failed to check for updates: error sending request".to_string();
        assert_eq!(pro_build_result::<u8>(Err(offline.clone())), Err(offline));
        assert_eq!(pro_build_result::<u8>(Err(LICENSE_REQUIRED.into())), Err(LICENSE_REQUIRED.to_string()));
    }

    #[test]
    fn a_broken_manifest_on_the_main_channel_still_means_no_update() {
        // Decisão do dono (D10): o plugin não separa 404 de JSON ruim; os dois
        // continuam sendo "nada para atualizar".
        let broken = format!("Failed to check for updates: {MISSING_MANIFEST_ERROR}");
        assert_eq!(primary_channel_result::<u8>(Err(broken)), Ok(None));
    }
}

/// Versões de teste da PRO (docs/pro/beta-testers.md).
#[cfg(test)]
mod pro_beta_updater_tests {
    use super::*;

    fn v(raw: &str) -> semver::Version {
        semver::Version::parse(raw).unwrap()
    }

    #[test]
    fn only_a_pro_build_asks_for_test_versions_and_the_option_starts_on() {
        for pro in [PRO_FEATURE_CHANNEL] {
            assert!(test_versions_wanted(pro, None), "{pro}");
            assert!(test_versions_wanted(pro, Some("true")));
            assert!(test_versions_wanted(pro, Some("")));
            assert!(!test_versions_wanted(pro, Some("false")));
            assert!(!test_versions_wanted(pro, Some(" FALSE ")));
        }
        for free in [FREE_FEATURE_CHANNEL] {
            assert!(!test_versions_wanted(free, None), "{free}");
            assert!(!test_versions_wanted(free, Some("true")));
        }
        assert_eq!(test_versions_header_value(true), "on");
        assert_eq!(test_versions_header_value(false), "off");
    }

    #[test]
    fn semver_orders_test_versions_below_their_stable() {
        assert!(v("3.1.0-beta.1") < v("3.1.0-beta.2"));
        assert!(v("3.1.0-beta.2") < v("3.1.0-beta.10"));
        assert!(v("3.1.0-beta.10") < v("3.1.0"));
        assert!(v("3.0.0") < v("3.1.0-beta.1"));
        assert_eq!(parse_semver("v3.1.0-beta.2"), Some(v("3.1.0-beta.2")));
    }

    #[test]
    fn a_test_version_is_offered_only_when_asked() {
        let pro = PRO_FEATURE_CHANNEL;
        assert!(!offered_on_channel(&v("3.0.0"), &v("3.1.0-beta.1"), pro, pro, false, false));
        assert!(offered_on_channel(&v("3.0.0"), &v("3.1.0-beta.1"), pro, pro, false, true));
        assert!(offered_on_channel(&v("3.1.0-beta.1"), &v("3.1.0-beta.2"), pro, pro, false, true));
        // A stable continua chegando a todo mundo.
        assert!(offered_on_channel(&v("3.0.0"), &v("3.0.1"), pro, pro, false, false));
        assert!(offered_on_channel(&v("3.0.0"), &v("3.0.1"), pro, pro, false, true));
        // As grátis não mudam (o manifesto público decide).
        assert!(offered_on_channel(&v("3.0.0"), &v("3.1.0-beta.1"), "standard", "standard", false, false));
    }

    #[test]
    fn the_stable_of_a_test_version_reaches_the_tester_without_a_downgrade() {
        let pro = PRO_FEATURE_CHANNEL;
        for test in [true, false] {
            assert!(offered_on_channel(&v("3.1.0-beta.2"), &v("3.1.0"), pro, pro, false, test), "{test}");
            assert!(offered_on_channel(&v("3.1.0-beta.2"), &v("3.2.0"), pro, pro, false, test));
            // Desligou o teste: fica na de teste até a stable dela sair.
            assert!(!offered_on_channel(&v("3.1.0-beta.2"), &v("3.0.0"), pro, pro, false, test));
            assert!(!offered_on_channel(&v("3.1.0-beta.2"), &v("3.1.0-beta.1"), pro, pro, false, test));
        }
    }

    #[test]
    fn a_failed_test_check_falls_back_to_the_stable_unless_the_license_is_the_problem() {
        assert!(retry_without_test_versions("Failed to check for updates: error sending request"));
        assert!(retry_without_test_versions(&format!("Failed to check for updates: {MISSING_MANIFEST_ERROR}")));
        assert!(retry_without_test_versions("Failed to configure updater: bad header"));
        assert!(!retry_without_test_versions(LICENSE_REQUIRED));
        assert!(!retry_without_test_versions(LICENSE_ENDED));
    }

    #[test]
    fn the_download_reason_headers_keep_their_names_and_values() {
        // O servidor (server/license/src/app.ts) só aceita estes nomes e valores; outro texto vira "não informado".
        assert_eq!(DOWNLOAD_REASON_HEADER.to_ascii_lowercase(), "x-multialt-download-reason");
        assert_eq!(FROM_EDITION_HEADER.to_ascii_lowercase(), "x-multialt-from-edition");
        assert_eq!(PORTABLE_HEADER.to_ascii_lowercase(), "x-multialt-portable");
        assert_eq!(DownloadReason::Update.as_header(), "update");
        assert_eq!(DownloadReason::EditionSwitch.as_header(), "edition_switch");
        assert_eq!(DownloadReason::UpgradeToPro.as_header(), "upgrade_to_pro");
        assert_eq!(portable_header_value(true), "1");
        assert_eq!(portable_header_value(false), "0");
        // A edição de origem é o canal da própria build: o servidor conhece estes nomes.
        for channel in [PRO_FEATURE_CHANNEL, FREE_FEATURE_CHANNEL, RUNNING_FEATURE_CHANNEL] {
            assert!(["standard", "pro"].contains(&channel), "{channel}");
        }
    }

    #[test]
    fn the_setting_key_and_header_keep_their_names() {
        assert_eq!(TEST_VERSIONS_SETTING, "ReceiveTestVersions");
        assert_eq!(TEST_VERSIONS_HEADER.to_ascii_lowercase(), "x-multialt-test-versions");
    }
}

#[cfg(test)]
mod update_to_free_tests {
    use super::*;

    const FREE: Option<&'static str> = Some(FREE_FEATURE_CHANNEL);

    #[test]
    fn a_keyless_pro_build_checks_the_free_channel() {
        for allow in [true, false] {
            assert_eq!(update_check_plan(PRO_FEATURE_CHANNEL, allow, ProChannelAccess::LicenseEnded, FREE), Ok(("standard", false)));
            assert_eq!(update_check_plan(PRO_FEATURE_CHANNEL, allow, ProChannelAccess::LicenseRequired, FREE), Ok(("standard", false)));
        }
    }

    /// `active`, `update_needed` e `refresh_needed` (sem internet também)
    /// seguem no canal PRO: ninguém com key boa cai na grátis por falta de rede.
    #[test]
    fn a_valid_or_unconfirmed_key_keeps_the_pro_channel() {
        for state in ["active", "update_needed", "refresh_needed"] {
            let access = pro_channel_access(state);
            for allow in [true, false] {
                assert_eq!(update_check_plan(PRO_FEATURE_CHANNEL, allow, access, FREE), Ok((PRO_FEATURE_CHANNEL, allow)), "{state}");
            }
        }
        for state in ["expired", "none", "invalid", "blocked"] {
            assert!(update_check_plan(PRO_FEATURE_CHANNEL, false, pro_channel_access(state), FREE).is_ok_and(|(c, _)| c == "standard"));
        }
    }

    #[test]
    fn a_free_build_check_does_not_change() {
        for access in [ProChannelAccess::Check, ProChannelAccess::LicenseEnded, ProChannelAccess::LicenseRequired] {
            assert_eq!(update_check_plan(FREE_FEATURE_CHANNEL, true, access, None), Ok((FREE_FEATURE_CHANNEL, true)));
            assert_eq!(update_check_plan(FREE_FEATURE_CHANNEL, false, access, None), Ok((FREE_FEATURE_CHANNEL, false)));
        }
    }

    /// Interruptor desligado (ou build grátis): sem canal grátis, os erros de
    /// sempre.
    #[test]
    fn without_a_free_twin_the_license_errors_stay() {
        assert_eq!(update_check_plan(PRO_FEATURE_CHANNEL, false, ProChannelAccess::LicenseEnded, None), Err(LICENSE_ENDED));
        assert_eq!(update_check_plan(PRO_FEATURE_CHANNEL, true, ProChannelAccess::LicenseRequired, None), Err(LICENSE_REQUIRED));
        // Um "gêmeo" PRO nunca vale: a checagem só troca para uma grátis.
        assert_eq!(
            update_check_plan(PRO_FEATURE_CHANNEL, false, ProChannelAccess::LicenseEnded, Some(PRO_FEATURE_CHANNEL)),
            Err(LICENSE_ENDED)
        );
    }

    /// Só versão mais nova: a mesma é troca de edição, a mais velha nunca.
    #[test]
    fn only_a_newer_free_version_is_offered() {
        let v = |raw: &str| semver::Version::parse(raw).unwrap();
        let (free, allow) = update_check_plan(PRO_FEATURE_CHANNEL, true, ProChannelAccess::LicenseEnded, FREE).unwrap();
        assert!(!offered_on_channel(&v("3.0.0"), &v("3.0.0"), PRO_FEATURE_CHANNEL, free, allow, false), "same version");
        assert!(offered_on_channel(&v("3.0.0"), &v("3.0.1"), PRO_FEATURE_CHANNEL, free, allow, false), "newer");
        assert!(!offered_on_channel(&v("3.0.0"), &v("2.9.9"), PRO_FEATURE_CHANNEL, free, allow, false), "older");
    }
}

/// Uma edição só (3.3.0, decisão do dono de 16/12/2026): toda instalada, de
/// qualquer edição e canal, chega à edição única pelo endereço que já consulta,
/// e o app novo só consulta os canais da edição única. Os endereços antigos
/// estão congelados em `__contract__/fixtures/legacy_update_endpoints.json`
/// (os testes da publicação e do servidor leem o mesmo arquivo).
#[cfg(test)]
mod single_edition_migration_tests {
    use super::*;

    const LEGACY: &str = include_str!("__contract__/fixtures/legacy_update_endpoints.json");

    struct Installed {
        edition: String,
        release: String,
        url: String,
    }

    fn installed() -> Vec<Installed> {
        let doc: serde_json::Value = serde_json::from_str(LEGACY).expect("legacy fixture is JSON");
        doc["installed"]
            .as_array()
            .expect("installed list")
            .iter()
            .map(|e| Installed {
                edition: e["edition"].as_str().unwrap().to_string(),
                release: e["release"].as_str().unwrap().to_string(),
                url: e["url"].as_str().unwrap().to_string(),
            })
            .collect()
    }

    fn v(raw: &str) -> semver::Version {
        semver::Version::parse(raw).unwrap()
    }

    #[test]
    fn the_matrix_covers_every_installed_edition_on_both_release_channels() {
        let all = installed();
        for edition in ["standard", "nexus-ws", "pro", "pro-standard"] {
            for release in ["stable", "beta"] {
                assert_eq!(all.iter().filter(|i| i.edition == edition && i.release == release).count(), 1, "{edition} × {release}");
            }
        }
    }

    /// O código antigo é fixo: com o manifesto do endereço dele em 3.3.0, a
    /// regra de oferta (a mesma desde a 2.x) oferece a 3.3.0 na checagem
    /// automática, sem pedido de troca de edição.
    #[test]
    fn every_old_install_is_offered_the_single_edition_from_its_own_address() {
        for old in ["3.0.0", "3.1.0", "3.2.1", "3.2.1-beta.1"] {
            for i in installed() {
                let running = i.edition.as_str();
                // Na PRO o trilho beta é o das versões de teste (cabeçalho ligado).
                let test_versions = i.release == "beta";
                assert!(
                    offered_on_channel(&v(old), &v("3.3.0"), running, running, false, test_versions),
                    "{old} {running} {}",
                    i.release
                );
            }
        }
    }

    /// O `beta` também lê o `stable`: com os dois em 3.3.0, fica a 3.3.0.
    #[test]
    fn beta_and_stable_on_the_same_version_still_offer_it() {
        assert!(!spare_is_newer("3.3.0", "3.3.0"));
        assert!(spare_is_newer("3.2.1", "3.3.0"));
        assert!(!spare_is_newer("3.3.0", "3.2.1"));
    }

    #[test]
    fn the_new_app_consults_only_the_single_edition_channels() {
        assert!(["standard", "pro"].contains(&RUNNING_FEATURE_CHANNEL), "{RUNNING_FEATURE_CHANNEL}");
        let legacy = installed();
        // Uma setting antiga (INI) pode pedir qualquer nome velho de edição.
        let asked = ["", "standard", "nexus-ws", "nexus", "full", "Full", "pro", "pro-standard", "pro-full", "pro-nexus-ws", "lixo"];
        for raw in asked {
            let edition = effective_feature_channel(normalize_updater_feature_channel(raw), RUNNING_FEATURE_CHANNEL);
            assert!(["standard", "pro"].contains(&edition), "{raw:?} -> {edition}");
            for release in ["stable", "beta"] {
                let url = update_endpoint(release, edition).unwrap().to_string();
                assert!(!url.contains("nexus-ws") && !url.contains("pro-standard"), "{raw:?}: {url}");
                // E o endereço é um dos que as instaladas já consultam.
                assert!(legacy.iter().any(|i| i.url == url), "{raw:?}: {url}");
            }
        }
        for free in ["", "standard", "nexus-ws", "nexus", "full", "lixo"] {
            assert_eq!(normalize_updater_feature_channel(free), "standard", "{free:?}");
        }
        for pro in ["pro", "PRO", "pro-standard", "pro-full", "pro-nexus-ws"] {
            assert_eq!(normalize_updater_feature_channel(pro), PRO_FEATURE_CHANNEL, "{pro:?}");
        }
        assert_eq!(PRO_FEATURE_CHANNEL, "pro");
    }

    /// "Update to PRO" e a volta para a grátis só têm um destino cada.
    #[test]
    fn upgrade_and_downgrade_have_a_single_target() {
        assert_eq!(normalize_updater_feature_channel(RUNNING_FEATURE_CHANNEL), RUNNING_FEATURE_CHANNEL);
        assert_eq!(update_check_plan(PRO_FEATURE_CHANNEL, false, ProChannelAccess::LicenseEnded, Some(FREE_FEATURE_CHANNEL)), Ok(("standard", false)));
        assert_eq!(FREE_FEATURE_CHANNEL, "standard");
    }
}

// Contrato do lote B12 (docs/gpl-rewrite/specs/B12-updater.md, §14.1).
#[cfg(test)]
#[path = "__contract__/b12_updater_contract_tests.rs"]
mod b12_updater_contract_tests;
