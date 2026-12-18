// Isolamento pré-launch (docs/features/isolation.md; especificação do
// comportamento em docs/gpl-rewrite/specs/B03-isolation.md).
//
// Antes de abrir o Roblox, apaga os rastros locais que o cliente deixa (cache,
// logs, a chave dele no HKCU, as pastas de instalação). Três regras valem acima
// de tudo aqui:
//
// 1. Com qualquer cliente, launcher ou instalador do Roblox aberto, nada roda
//    e nenhum processo é fechado.
// 2. Falha vira aviso no log do launch; quem decide isso é o launch, este
//    arquivo só devolve o que já tinha sido feito.
// 3. O canal do Roblox não é escrito: a chave do HKCU é apagada inteira e o app
//    nunca a recria.
//
// Desde a 3.3.0 o app não troca mais identificadores do PC (nem pede
// administrador): este arquivo só apaga arquivos e a chave do HKCU.

use std::path::Path;

// Outros arquivos de `platform::windows` (launch, avisos do launch, versão do
// Windows, versões) usam estes três nomes a partir daqui.
use tauri::Emitter;
use windows_sys::Win32::System::Registry::HKEY_LOCAL_MACHINE;

/// A chave do cliente no HKCU — a única que o app apaga direto.
pub const ROBLOX_HKCU_KEY: &str = "Software\\ROBLOX Corporation";
/// Fast flags pendentes valem só para o isolamento que as guardou (D10).
const PENDING_FAST_FLAGS_MAX_AGE: Duration = Duration::from_secs(15 * 60);

/// O quanto limpar antes do launch. Valor desconhecido vira `Off`: nunca se
/// apaga mais do que a pessoa escolheu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum IsolationMode {
    #[default]
    Off,
    Light,
    Medium,
    Full,
}

impl IsolationMode {
    #[allow(clippy::should_implement_trait)]
    pub fn from_str(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "light" => IsolationMode::Light,
            "medium" => IsolationMode::Medium,
            "full" => IsolationMode::Full,
            _ => IsolationMode::Off,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            IsolationMode::Off => "off",
            IsolationMode::Light => "light",
            IsolationMode::Medium => "medium",
            IsolationMode::Full => "full",
        }
    }

    /// Medium e Full apagam a chave do HKCU.
    fn clears_registry(self) -> bool {
        matches!(self, IsolationMode::Medium | IsolationMode::Full)
    }
}

fn preserve_by_default() -> bool {
    true
}

/// As opções do `[Isolation]` do INI. No JSON, o que falta fica desligado,
/// menos as duas preservações, que ficam ligadas.
#[derive(Debug, Clone, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IsolationOptions {
    #[serde(default)]
    pub mode: IsolationMode,
    #[serde(default)]
    pub include_studio: bool,
    #[serde(default = "preserve_by_default")]
    pub preserve_fast_flags: bool,
    #[serde(default = "preserve_by_default")]
    pub preserve_basic_settings: bool,
}

impl IsolationOptions {
    /// Há trabalho a fazer? Só com a limpeza ligada.
    pub fn does_anything(&self) -> bool {
        self.mode != IsolationMode::Off
    }
}

/// O que um isolamento fez (vai para a tela no evento `isolation-report`).
/// `failed_items` conta o que não deu para apagar (D5).
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IsolationReport {
    pub paths_cleaned: u32,
    pub bytes_freed: u64,
    pub skipped_reason: Option<String>,
    pub failed_items: u32,
}

/// A prévia ("Preview what gets wiped"): o que existe e seria apagado.
#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IsolationDryRunReport {
    pub paths: Vec<String>,
    pub registry_keys: Vec<String>,
}

/// Payload do evento `isolation-progress` (cartão de progresso da tela).
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct IsolationProgress<'a> {
    stage: &'a str,
    message: &'a str,
    paths_cleaned: u32,
    bytes_freed: u64,
    finished: bool,
}

fn emit_progress(app: &tauri::AppHandle, stage: &str, message: &str, so_far: &IsolationReport, finished: bool) {
    let payload = IsolationProgress {
        stage,
        message,
        paths_cleaned: so_far.paths_cleaned,
        bytes_freed: so_far.bytes_freed,
        finished,
    };
    let _ = app.emit("isolation-progress", payload);
}

// ── quem está aberto ─────────────────────────────────────────────────────────

/// Quantos clientes do jogo e quantos launchers/instaladores do Roblox estão
/// abertos agora: `(clients, launchers)`. É a leitura que decide o pulo do
/// isolamento e o portão das ferramentas de limpeza (`commands/cleanup.rs`).
/// O `apply_pre_launch` segue com a contagem inline: os testes de contrato o
/// leem como texto, e o caminho do launch não muda por causa da limpeza.
pub fn roblox_open_counts() -> (usize, usize) {
    let clients = get_roblox_pids().len();
    let mut launcher_pids = find_pids_for_exes(&["RobloxPlayerLauncher.exe"]);
    launcher_pids.extend(find_roblox_installers().into_iter().map(|(pid, _)| pid));
    launcher_pids.sort_unstable();
    launcher_pids.dedup();
    (clients, launcher_pids.len())
}

/// Por que o isolamento não roda agora (com o Roblox aberto agora), ou `None`
/// se pode rodar. Mesma regra do passo do launch, aberta para as ferramentas de limpeza.
pub fn current_isolation_skip_reason() -> Option<String> {
    let (clients, launchers) = roblox_open_counts();
    isolation_skip_reason(clients, launchers)
}

/// Por que o isolamento não roda agora, ou `None` se pode rodar. `clients` são
/// janelas do jogo; `launchers` são o launcher e o instalador do Roblox.
fn isolation_skip_reason(clients: usize, launchers: usize) -> Option<String> {
    match (clients, launchers) {
        (0, 0) => None,
        (1, _) => Some(
            "1 Roblox client is open. Isolation only runs with no client open, so it was skipped to keep them playing."
                .to_string(),
        ),
        (0, _) => Some("The Roblox launcher is running. Isolation was skipped so it is not interrupted.".to_string()),
        (many, _) => Some(format!(
            "{many} Roblox clients are open. Isolation only runs with no client open, so it was skipped to keep them playing."
        )),
    }
}

// ── apagar ───────────────────────────────────────────────────────────────────

fn env_dir(name: &str) -> Option<std::path::PathBuf> {
    std::env::var_os(name).filter(|value| !value.is_empty()).map(std::path::PathBuf::from)
}

/// Tamanho somado de um arquivo ou de uma árvore, sem seguir links. Caminho
/// que não existe = 0.
fn dir_size(path: &Path) -> u64 {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return 0;
    };
    if meta.file_type().is_symlink() {
        return 0;
    }
    if !meta.is_dir() {
        return meta.len();
    }
    let Ok(entries) = std::fs::read_dir(path) else {
        return 0;
    };
    entries.flatten().map(|entry| dir_size(&entry.path())).sum()
}

/// Apaga um arquivo ou uma pasta inteira (sem lixeira) e conta no relatório.
/// Com `listing`, só anota o caminho (prévia) e não apaga nada. O que não existe
/// é ignorado; o que não sai conta em `failed_items` (D5).
fn wipe_path(path: &Path, report: &mut IsolationReport, listing: Option<&mut Vec<String>>) {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return;
    };
    if let Some(list) = listing {
        list.push(path.display().to_string());
        return;
    }
    let link = meta.file_type().is_symlink();
    let size = if link { 0 } else { dir_size(path) };
    let gone = if link {
        // Link ou junção: some o atalho, nunca o que ele aponta.
        std::fs::remove_dir(path).or_else(|_| std::fs::remove_file(path))
    } else if meta.is_dir() {
        std::fs::remove_dir_all(path)
    } else {
        std::fs::remove_file(path)
    };
    match gone {
        Ok(()) => {
            report.paths_cleaned += 1;
            report.bytes_freed += size;
        }
        Err(_) => report.failed_items += 1,
    }
}

/// Cada entrada de `dir` cujo nome começa com `prefix` (sem caixa). Pasta que
/// não abre não é erro.
fn wipe_glob_in_dir(dir: &Path, prefix: &str, report: &mut IsolationReport, mut listing: Option<&mut Vec<String>>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let wanted = prefix.to_lowercase();
    let mut matches: Vec<std::path::PathBuf> = entries
        .flatten()
        .filter(|item| item.file_name().to_string_lossy().to_lowercase().starts_with(&wanted))
        .map(|item| item.path())
        .collect();
    matches.sort();
    for target in matches {
        wipe_path(&target, report, listing.as_deref_mut());
    }
}

/// Dentro da pasta das versões instaladas pelo app? Essas nunca são apagadas.
fn is_under_ram_managed(path: &Path) -> bool {
    crate::data::versions::ram_managed_versions_root().is_some_and(|root| path.starts_with(&root))
}

/// Light: cache HTTP e logs do Roaming, `%TEMP%\Roblox*` e o prefetch do
/// cliente e do crash handler.
fn wipe_light(report: &mut IsolationReport, mut listing: Option<&mut Vec<String>>) {
    if let Some(roaming) = env_dir("APPDATA") {
        let roblox = roaming.join("Roblox");
        wipe_path(&roblox.join("http"), report, listing.as_deref_mut());
        wipe_path(&roblox.join("logs"), report, listing.as_deref_mut());
    }
    if let Some(temp) = env_dir("TEMP") {
        wipe_glob_in_dir(&temp, "Roblox", report, listing.as_deref_mut());
    }
    let windows_dir = env_dir("SystemRoot").unwrap_or_else(|| std::path::PathBuf::from("C:\\Windows"));
    let prefetch = windows_dir.join("Prefetch");
    if prefetch.is_dir() {
        for prefix in ["ROBLOXPLAYERBETA.EXE-", "ROBLOXCRASHHANDLER.EXE-"] {
            wipe_glob_in_dir(&prefetch, prefix, report, listing.as_deref_mut());
        }
    }
}

/// Medium: a chave do cliente no HKCU, inteira (canal junto). Nunca recriada.
fn delete_hkcu_roblox(report: &mut IsolationReport, listing: Option<&mut Vec<String>>) {
    use windows_sys::Win32::System::Registry::{RegDeleteTreeW, HKEY_CURRENT_USER};
    if let Some(list) = listing {
        list.push(format!("HKCU\\{}", ROBLOX_HKCU_KEY));
        return;
    }
    let key = encode_wide(ROBLOX_HKCU_KEY);
    // SAFETY: caminho UTF-16 terminado em NUL, vivo durante a chamada.
    let status = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, key.as_ptr()) };
    if status == 0 {
        report.paths_cleaned += 1;
    } else if status != ERROR_FILE_NOT_FOUND {
        report.failed_items += 1;
    }
}

/// Full: Downloads, Logs e cada versão instalada do Roblox (fora as do app e,
/// sem `include_studio`, as do Studio), o ProgramData e o que Bloxstrap,
/// Fishstrap e Voidstrap guardam.
fn wipe_full_versions(include_studio: bool, report: &mut IsolationReport, mut listing: Option<&mut Vec<String>>) {
    let local = env_dir("LOCALAPPDATA");
    // (pasta Versions, se protege as versões do app)
    let mut version_roots: Vec<(std::path::PathBuf, bool)> = Vec::new();
    if let Some(local) = &local {
        let roblox = local.join("Roblox");
        wipe_path(&roblox.join("Downloads"), report, listing.as_deref_mut());
        wipe_path(&roblox.join("Logs"), report, listing.as_deref_mut());
        version_roots.push((roblox.join("Versions"), true));
    }
    for program_files in ["ProgramFiles", "ProgramFiles(x86)"] {
        if let Some(base) = env_dir(program_files) {
            version_roots.push((base.join("Roblox").join("Versions"), true));
        }
    }
    if let Some(data) = env_dir("PROGRAMDATA") {
        wipe_path(&data.join("Roblox"), report, listing.as_deref_mut());
    }
    if let Some(local) = &local {
        for launcher in ["Bloxstrap", "Fishstrap", "Voidstrap"] {
            let home = local.join(launcher);
            if !home.is_dir() {
                continue;
            }
            wipe_path(&home.join("Logs"), report, listing.as_deref_mut());
            wipe_path(&home.join("Downloads"), report, listing.as_deref_mut());
            version_roots.push((home.join("Versions"), false));
        }
    }
    let mut doomed: Vec<std::path::PathBuf> = Vec::new();
    for (root, guard_app_versions) in version_roots {
        let Ok(entries) = std::fs::read_dir(&root) else {
            continue;
        };
        let mut builds: Vec<std::path::PathBuf> =
            entries.flatten().map(|entry| entry.path()).filter(|path| path.is_dir()).collect();
        builds.sort();
        for build in builds {
            if guard_app_versions && is_under_ram_managed(&build) {
                continue;
            }
            let studio = build.join("RobloxStudioBeta.exe").exists();
            if studio && !include_studio {
                continue;
            }
            doomed.push(build);
        }
    }
    // A build que o Play do site abre sai só depois de o handler ir para uma
    // que fica (as do app); sem nenhuma, ela fica (protocol_handler.rs).
    let allowed = if listing.is_some() {
        let kept = roblox_builds_kept_by_handler_preview(&doomed);
        doomed.iter().filter(|b| !kept.contains(b)).cloned().collect()
    } else {
        roblox_builds_safe_to_delete(&doomed)
    };
    for build in allowed {
        wipe_path(&build, report, listing.as_deref_mut());
    }
}

// ── o que o Full guarda e devolve ────────────────────────────────────────────

/// As fast flags de uma versão, lidas antes do wipe.
struct FastFlagCopy {
    version: String,
    bytes: Vec<u8>,
    modified: SystemTime,
}

fn isolation_backup_dir() -> Option<std::path::PathBuf> {
    env_dir("LOCALAPPDATA").map(|local| local.join("Roblox Account Manager").join("IsolationBackup"))
}

fn pending_fast_flags_path() -> Option<std::path::PathBuf> {
    isolation_backup_dir().map(|dir| dir.join("PendingFastFlags.json"))
}

fn roblox_local_dir() -> Option<std::path::PathBuf> {
    env_dir("LOCALAPPDATA").map(|local| local.join("Roblox"))
}

/// O `ClientAppSettings.json` de cada versão do Roblox (as do app ficam de fora).
fn backup_fast_flags() -> Vec<FastFlagCopy> {
    let Some(versions) = roblox_local_dir().map(|roblox| roblox.join("Versions")) else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(&versions) else {
        return Vec::new();
    };
    let mut copies = Vec::new();
    for entry in entries.flatten() {
        let build = entry.path();
        if !build.is_dir() || is_under_ram_managed(&build) {
            continue;
        }
        let file = build.join("ClientSettings").join("ClientAppSettings.json");
        let Ok(bytes) = std::fs::read(&file) else {
            continue;
        };
        let modified = std::fs::metadata(&file).and_then(|meta| meta.modified()).unwrap_or(UNIX_EPOCH);
        copies.push(FastFlagCopy { version: entry.file_name().to_string_lossy().into_owned(), bytes, modified });
    }
    copies
}

/// Grava as cópias desta rodada em `dir`, apaga as das rodadas anteriores
/// (D10) e põe a mais recente como pendente. Devolve o caminho da pendente.
fn store_fast_flag_backups(dir: &Path, copies: &[FastFlagCopy]) -> Option<std::path::PathBuf> {
    const SUFFIX: &str = "-ClientAppSettings.json";
    let newest = copies.iter().max_by_key(|copy| copy.modified)?;
    std::fs::create_dir_all(dir).ok()?;
    let this_round: Vec<String> = copies.iter().map(|copy| format!("{}{SUFFIX}", copy.version)).collect();
    if let Ok(entries) = std::fs::read_dir(dir) {
        for old in entries.flatten() {
            let old_name = old.file_name().to_string_lossy().to_string();
            if old_name.ends_with(SUFFIX) && !this_round.contains(&old_name) && old.path().is_file() {
                let _ = std::fs::remove_file(old.path());
            }
        }
    }
    for (copy, name) in copies.iter().zip(&this_round) {
        let _ = std::fs::write(dir.join(name), &copy.bytes);
    }
    let pending = dir.join("PendingFastFlags.json");
    replace_file_contents(&pending, &newest.bytes).ok()?;
    Some(pending)
}

/// Troca o conteúdo de `path` de uma vez (arquivo `.tmp` ao lado e troca), e
/// só se mudou. `Ok(true)` = gravou (D11).
fn replace_file_contents(path: &Path, bytes: &[u8]) -> std::io::Result<bool> {
    if std::fs::read(path).is_ok_and(|current| current == bytes) {
        return Ok(false);
    }
    let mut staging = path.as_os_str().to_owned();
    staging.push(".tmp");
    let staging = std::path::PathBuf::from(staging);
    std::fs::write(&staging, bytes)?;
    if let Err(error) = crate::data::versions::atomic_replace_io(&staging, path) {
        let _ = std::fs::remove_file(&staging);
        return Err(error);
    }
    Ok(true)
}

fn basic_settings_path() -> Option<std::path::PathBuf> {
    roblox_local_dir().map(|roblox| roblox.join("GlobalBasicSettings_13.xml"))
}

fn backup_basic_settings() -> Option<Vec<u8>> {
    std::fs::read(basic_settings_path()?).ok()
}

/// Devolve o `GlobalBasicSettings_13.xml` lido antes do wipe.
fn restore_basic_settings(bytes: &[u8]) {
    let Some(path) = basic_settings_path() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = replace_file_contents(&path, bytes);
}

/// Pendente mais velha que o prazo é de um isolamento antigo (D10).
fn pending_is_stale(written: SystemTime, now: SystemTime) -> bool {
    now.duration_since(written).is_ok_and(|age| age > PENDING_FAST_FLAGS_MAX_AGE)
}

pub fn has_pending_fast_flags() -> bool {
    pending_fast_flags_path().is_some_and(|path| path.is_file())
}

/// Põe as fast flags pendentes na versão `build_dir`. Sem pendente, ou com uma
/// velha demais (que é apagada), devolve `false`.
pub fn apply_pending_fast_flags_to(build_dir: &Path) -> bool {
    match pending_fast_flags_path() {
        Some(pending) => move_pending_fast_flags(&pending, build_dir, SystemTime::now()),
        None => false,
    }
}

fn move_pending_fast_flags(pending: &Path, build_dir: &Path, now: SystemTime) -> bool {
    let Ok(meta) = std::fs::metadata(pending) else {
        return false;
    };
    if meta.modified().is_ok_and(|written| pending_is_stale(written, now)) {
        let _ = std::fs::remove_file(pending);
        return false;
    }
    let Ok(bytes) = std::fs::read(pending) else {
        return false;
    };
    let settings_dir = build_dir.join("ClientSettings");
    if std::fs::create_dir_all(&settings_dir).is_err() {
        return false;
    }
    if replace_file_contents(&settings_dir.join("ClientAppSettings.json"), &bytes).is_err() {
        return false;
    }
    let _ = std::fs::remove_file(pending);
    true
}

// ── leitura do registro e do PowerShell do sistema ───────────────────────────

/// Chave do registro aberta só para leitura; fecha ao sair de escopo.
struct ReadOnlyKey(windows_sys::Win32::System::Registry::HKEY);

impl ReadOnlyKey {
    fn open_under(parent: windows_sys::Win32::System::Registry::HKEY, path: &str, access: u32) -> Option<Self> {
        let wide = encode_wide(path);
        let mut opened: windows_sys::Win32::System::Registry::HKEY = std::ptr::null_mut();
        // SAFETY: caminho terminado em NUL; a chave aberta fica com o `ReadOnlyKey`.
        let status = unsafe { RegOpenKeyExW(parent, wide.as_ptr(), 0, access, &mut opened) };
        (status == 0).then_some(ReadOnlyKey(opened))
    }

    /// Um valor REG_SZ; qualquer outro tipo (ou ausência) = `None`.
    fn string_value(&self, name: &str) -> Option<String> {
        let wide = encode_wide(name);
        let mut kind = 0u32;
        let mut byte_len = 0u32;
        // SAFETY: primeira chamada só mede o valor.
        let measured = unsafe {
            RegQueryValueExW(self.0, wide.as_ptr(), std::ptr::null_mut(), &mut kind, std::ptr::null_mut(), &mut byte_len)
        };
        if measured != 0 || kind != REG_SZ {
            return None;
        }
        let mut units = vec![0u16; (byte_len as usize).div_ceil(2) + 1];
        let mut capacity = (units.len() * 2) as u32;
        // SAFETY: `units` tem `capacity` bytes.
        let read = unsafe {
            RegQueryValueExW(
                self.0,
                wide.as_ptr(),
                std::ptr::null_mut(),
                &mut kind,
                units.as_mut_ptr().cast::<u8>(),
                &mut capacity,
            )
        };
        if read != 0 || kind != REG_SZ {
            return None;
        }
        let end = units.iter().position(|unit| *unit == 0).unwrap_or(units.len());
        Some(String::from_utf16_lossy(&units[..end]))
    }
}

impl Drop for ReadOnlyKey {
    fn drop(&mut self) {
        // SAFETY: chave aberta por `open_under`.
        unsafe { RegCloseKey(self.0) };
    }
}

/// Um REG_SZ de qualquer chave (`root` é o HKEY raiz como inteiro, ex.
/// `HKEY_CURRENT_USER as isize`). Só leitura.
fn read_string_value(root: isize, path: &str, name: &str) -> Option<String> {
    ReadOnlyKey::open_under(root as windows_sys::Win32::System::Registry::HKEY, path, KEY_READ)?.string_value(name)
}

/// `<pasta do sistema>\WindowsPowerShell\v1.0\powershell.exe`. Puro.
fn powershell_under(system_dir: &Path) -> std::path::PathBuf {
    system_dir.join("WindowsPowerShell").join("v1.0").join("powershell.exe")
}

/// O `powershell.exe` do Windows pelo caminho absoluto (auditoria A-05). Pelo
/// nome solto, o Windows procura antes na pasta do exe do app e no `PATH`
/// (pastas que o usuário grava): um `powershell.exe` plantado ali seria o que
/// roda. A pasta do sistema vem do próprio Windows (`GetSystemDirectoryW`, o
/// `%SystemRoot%\System32`), não de variável de ambiente que o processo
/// herda. Sem o arquivo, erro (quem chama, como o `cleanup_scan`, trata).
fn system_powershell_path() -> Result<std::path::PathBuf, String> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
    let mut buffer = [0u16; 520];
    // SAFETY: buffer válido do tamanho informado.
    let written = unsafe { GetSystemDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
    if written == 0 || written >= buffer.len() {
        return Err("Could not find the Windows system folder to run PowerShell".to_string());
    }
    let system_dir = std::path::PathBuf::from(std::ffi::OsString::from_wide(&buffer[..written]));
    let program = powershell_under(&system_dir);
    if !program.is_file() {
        return Err(format!("PowerShell was not found at {}", program.display()));
    }
    Ok(program)
}

// ── as duas entradas: prévia e o passo do launch ────────────────────────────

/// O que o isolamento apagaria agora, sem apagar nada (mesmos passos do
/// launch, no modo lista). Não olha clientes abertos.
pub fn dry_run(opts: &IsolationOptions) -> Result<IsolationDryRunReport, String> {
    let mut preview = IsolationDryRunReport::default();
    let mut untouched = IsolationReport::default();
    match opts.mode {
        IsolationMode::Off => {}
        IsolationMode::Light => {
            wipe_light(&mut untouched, Some(&mut preview.paths));
        }
        IsolationMode::Medium => {
            wipe_light(&mut untouched, Some(&mut preview.paths));
            delete_hkcu_roblox(&mut untouched, Some(&mut preview.registry_keys));
        }
        IsolationMode::Full => {
            wipe_light(&mut untouched, Some(&mut preview.paths));
            delete_hkcu_roblox(&mut untouched, Some(&mut preview.registry_keys));
            wipe_full_versions(opts.include_studio, &mut untouched, Some(&mut preview.paths));
        }
    }
    Ok(preview)
}

/// O passo do launch. Ordem: quem está aberto → guardar (Full) → cache →
/// registro → versões → devolver o guardado. Nunca falha: o que não deu para
/// apagar vira `failed_items` no relatório (D5).
pub fn apply_pre_launch(app: &tauri::AppHandle, opts: &IsolationOptions) -> IsolationReport {
    let mut report = IsolationReport::default();
    if !opts.does_anything() {
        return report;
    }

    // Antes de tudo: com o jogo, o launcher ou o instalador aberto, nada roda (D4).
    let clients = get_roblox_pids().len();
    let mut launcher_pids = find_pids_for_exes(&["RobloxPlayerLauncher.exe"]);
    launcher_pids.extend(find_roblox_installers().into_iter().map(|(pid, _)| pid));
    launcher_pids.sort_unstable();
    launcher_pids.dedup();
    if let Some(reason) = isolation_skip_reason(clients, launcher_pids.len()) {
        emit_progress(app, "skipped", &reason, &report, true);
        report.skipped_reason = Some(reason);
        return report;
    }

    emit_progress(app, "starting", "Preparing pre-launch isolation", &report, false);

    let mut fast_flags = Vec::new();
    if opts.mode == IsolationMode::Full && opts.preserve_fast_flags {
        emit_progress(app, "preserving", "Backing up fast flags before wipe", &report, false);
        fast_flags = backup_fast_flags();
    }
    let basic_settings = if opts.mode == IsolationMode::Full && opts.preserve_basic_settings {
        backup_basic_settings()
    } else {
        None
    };

    if opts.mode != IsolationMode::Off {
        emit_progress(app, "wiping-cache", "Wiping HTTP cache, logs, prefetch entries", &report, false);
        wipe_light(&mut report, None);
    }
    if opts.mode.clears_registry() {
        emit_progress(app, "wiping-registry", "Removing HKCU\\Software\\ROBLOX Corporation", &report, false);
        delete_hkcu_roblox(&mut report, None);
    }
    if opts.mode == IsolationMode::Full {
        emit_progress(app, "wiping-versions", "Removing Roblox install Versions folders", &report, false);
        wipe_full_versions(opts.include_studio, &mut report, None);
    }
    if !fast_flags.is_empty() {
        emit_progress(app, "restoring", "Restoring preserved fast flag backups", &report, false);
        if let Some(dir) = isolation_backup_dir() {
            let _ = store_fast_flag_backups(&dir, &fast_flags);
        }
    }
    if let Some(bytes) = basic_settings {
        restore_basic_settings(&bytes);
    }

    let mut summary = format!("Cleaned {} path(s), freed {} MB", report.paths_cleaned, report.bytes_freed / 1024 / 1024);
    if report.failed_items > 0 {
        summary.push_str(&format!(". {} item(s) could not be removed", report.failed_items));
    }
    emit_progress(app, "finished", &summary, &report, true);
    report
}

#[cfg(test)]
mod win_isolation_tests {
    use super::*;

    // ── isolation_skip_reason ──────────────────────────────────────────────
    //
    // Ticket (21/10/2026): "6 Roblox process(es) already running" com 3
    // clientes abertos — cada cliente tem um RobloxCrashHandler.exe, e a conta
    // somava os dois. E um crash handler que sobrou sozinho barrava o
    // isolamento sem cliente nenhum aberto.

    #[test]
    fn the_skip_reason_counts_clients_not_processes() {
        let reason = isolation_skip_reason(3, 0).expect("skipped");
        assert!(reason.starts_with("3 Roblox clients are open"), "{reason}");
        let one = isolation_skip_reason(1, 0).expect("skipped");
        assert!(one.starts_with("1 Roblox client is open"), "{one}");
    }

    #[test]
    fn a_leftover_crash_handler_does_not_block_isolation() {
        // Só PlayerBeta e Launcher entram na conta: sem eles, roda.
        assert_eq!(isolation_skip_reason(0, 0), None);
    }

    #[test]
    fn the_roblox_launcher_still_blocks_isolation() {
        // O launcher pode estar instalando a build: apagar por baixo dele
        // quebraria o launch em andamento.
        let reason = isolation_skip_reason(0, 1).expect("skipped");
        assert!(reason.contains("launcher"), "{reason}");
    }

    // ── helpers ────────────────────────────────────────────────────────────
    //
    // Nothing here may touch a real Roblox path or the registry: every
    // filesystem test runs inside a uniquely named folder under the OS temp
    // dir, and the registry is only ever exercised through the *dry-run*
    // branches, which build strings instead of calling RegDeleteTreeW.

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!("ram4-iso-{}-{}-{}", tag, nanos, n));
            std::fs::create_dir_all(&dir).expect("temp dir");
            Self(dir)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn base_options(mode: IsolationMode) -> IsolationOptions {
        IsolationOptions {
            mode,
            include_studio: false,
            preserve_fast_flags: true,
            preserve_basic_settings: true,
        }
    }

    // ── IsolationMode ──────────────────────────────────────────────────────

    #[test]
    fn isolation_mode_from_str_maps_every_known_value() {
        assert_eq!(IsolationMode::from_str("off"), IsolationMode::Off);
        assert_eq!(IsolationMode::from_str("light"), IsolationMode::Light);
        assert_eq!(IsolationMode::from_str("medium"), IsolationMode::Medium);
        assert_eq!(IsolationMode::from_str("full"), IsolationMode::Full);
    }

    #[test]
    fn isolation_mode_from_str_ignores_case_and_surrounding_whitespace() {
        assert_eq!(IsolationMode::from_str("  FULL  "), IsolationMode::Full);
        assert_eq!(IsolationMode::from_str("Medium"), IsolationMode::Medium);
        assert_eq!(IsolationMode::from_str("\tLiGhT\n"), IsolationMode::Light);
    }

    #[test]
    fn isolation_mode_from_str_falls_back_to_off_for_anything_unknown() {
        // Fail safe: an unrecognised setting must never silently enable a wipe.
        for value in ["", "   ", "nuclear", "ful", "light2", "0", "true"] {
            assert_eq!(
                IsolationMode::from_str(value),
                IsolationMode::Off,
                "{:?} should fall back to Off",
                value
            );
        }
    }

    #[test]
    fn isolation_mode_as_str_round_trips_through_from_str() {
        for mode in [
            IsolationMode::Off,
            IsolationMode::Light,
            IsolationMode::Medium,
            IsolationMode::Full,
        ] {
            assert_eq!(IsolationMode::from_str(mode.as_str()), mode);
        }
        assert_eq!(IsolationMode::Off.as_str(), "off");
        assert_eq!(IsolationMode::Light.as_str(), "light");
        assert_eq!(IsolationMode::Medium.as_str(), "medium");
        assert_eq!(IsolationMode::Full.as_str(), "full");
    }

    #[test]
    fn isolation_mode_serializes_in_lowercase() {
        let json = serde_json::to_string(&IsolationMode::Full).unwrap();
        assert_eq!(json, "\"full\"");
        let back: IsolationMode = serde_json::from_str("\"medium\"").unwrap();
        assert_eq!(back, IsolationMode::Medium);
    }

    // ── IsolationOptions::does_anything ────────────────────────────────────

    #[test]
    fn does_anything_is_false_only_for_a_fully_disabled_configuration() {
        let mut opts = base_options(IsolationMode::Off);
        assert!(!opts.does_anything());
        // Options that do not by themselves cause any work.
        opts.include_studio = true;
        opts.preserve_fast_flags = false;
        opts.preserve_basic_settings = false;
        assert!(!opts.does_anything());
    }

    #[test]
    fn does_anything_follows_only_the_cleanup_mode() {
        for mode in [IsolationMode::Light, IsolationMode::Medium, IsolationMode::Full] {
            assert!(base_options(mode).does_anything(), "{mode:?}");
        }
        assert!(!base_options(IsolationMode::Off).does_anything());
    }

    #[test]
    fn isolation_options_defaults_preserve_user_settings() {
        // Missing flags must default to "preserve", never to "wipe".
        let opts: IsolationOptions = serde_json::from_str(r#"{"mode":"full"}"#).unwrap();
        assert_eq!(opts.mode, IsolationMode::Full);
        assert!(opts.preserve_fast_flags);
        assert!(opts.preserve_basic_settings);
        assert!(!opts.include_studio);
    }

    // ── filesystem wipe helpers (temp dirs only) ───────────────────────────

    #[test]
    fn dir_size_sums_recursively_and_is_zero_for_a_missing_path() {
        let temp = TempDir::new("dirsize");
        assert_eq!(dir_size(&temp.path().join("nope")), 0);
        std::fs::write(temp.path().join("a"), vec![0u8; 7]).unwrap();
        let nested = temp.path().join("x").join("y");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::write(nested.join("b"), vec![0u8; 13]).unwrap();
        assert_eq!(dir_size(temp.path()), 20);
    }

    #[test]
    fn wipe_path_deletes_a_file_and_accounts_for_it() {
        let temp = TempDir::new("wipefile");
        let file = temp.path().join("cache.bin");
        std::fs::write(&file, vec![0u8; 128]).unwrap();

        let mut report: IsolationReport = Default::default();
        wipe_path(&file, &mut report, None);

        assert!(!file.exists());
        assert_eq!(report.paths_cleaned, 1);
        assert_eq!(report.bytes_freed, 128);
    }

    #[test]
    fn wipe_path_deletes_a_directory_tree_and_accounts_for_its_size() {
        let temp = TempDir::new("wipedir");
        let dir = temp.path().join("http");
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("a"), vec![0u8; 100]).unwrap();
        std::fs::write(dir.join("sub").join("b"), vec![0u8; 50]).unwrap();

        let mut report: IsolationReport = Default::default();
        wipe_path(&dir, &mut report, None);

        assert!(!dir.exists());
        assert_eq!(report.paths_cleaned, 1);
        assert_eq!(report.bytes_freed, 150);
    }

    #[test]
    fn wipe_path_is_a_no_op_for_a_path_that_does_not_exist() {
        let temp = TempDir::new("wipemissing");
        let mut report: IsolationReport = Default::default();
        wipe_path(&temp.path().join("missing"), &mut report, None);
        assert_eq!(report.paths_cleaned, 0);
        assert_eq!(report.bytes_freed, 0);
    }

    #[test]
    fn wipe_path_in_dry_mode_lists_the_path_and_deletes_nothing() {
        let temp = TempDir::new("wipedry");
        let file = temp.path().join("cache.bin");
        std::fs::write(&file, vec![0u8; 64]).unwrap();

        let mut report: IsolationReport = Default::default();
        let mut listed = Vec::new();
        wipe_path(&file, &mut report, Some(&mut listed));

        assert!(file.exists(), "dry run must not delete anything");
        assert_eq!(listed, vec![file.display().to_string()]);
        assert_eq!(report.paths_cleaned, 0);
        assert_eq!(report.bytes_freed, 0);
    }

    #[test]
    fn wipe_path_in_dry_mode_does_not_list_a_missing_path() {
        let temp = TempDir::new("wipedrymissing");
        let mut report: IsolationReport = Default::default();
        let mut listed = Vec::new();
        wipe_path(&temp.path().join("missing"), &mut report, Some(&mut listed));
        assert!(listed.is_empty());
    }

    #[test]
    fn wipe_glob_in_dir_matches_the_prefix_case_insensitively_and_leaves_the_rest() {
        let temp = TempDir::new("wipeglob");
        for name in [
            "RobloxCache1",
            "robloxcache2",
            "ROBLOXCACHE3",
            "KeepMe",
            "NotRoblox",
        ] {
            std::fs::write(temp.path().join(name), vec![0u8; 10]).unwrap();
        }

        let mut report: IsolationReport = Default::default();
        wipe_glob_in_dir(temp.path(), "Roblox", &mut report, None);

        assert!(!temp.path().join("RobloxCache1").exists());
        assert!(!temp.path().join("robloxcache2").exists());
        assert!(!temp.path().join("ROBLOXCACHE3").exists());
        assert!(temp.path().join("KeepMe").exists());
        assert!(temp.path().join("NotRoblox").exists());
        assert_eq!(report.paths_cleaned, 3);
        assert_eq!(report.bytes_freed, 30);
    }

    #[test]
    fn wipe_glob_in_dir_in_dry_mode_lists_matches_without_deleting() {
        let temp = TempDir::new("wipeglobdry");
        std::fs::write(temp.path().join("RobloxA"), b"x").unwrap();
        std::fs::write(temp.path().join("Other"), b"x").unwrap();

        let mut report: IsolationReport = Default::default();
        let mut listed = Vec::new();
        wipe_glob_in_dir(temp.path(), "roblox", &mut report, Some(&mut listed));

        assert!(temp.path().join("RobloxA").exists());
        assert_eq!(listed.len(), 1);
        assert!(listed[0].ends_with("RobloxA"));
    }

    #[test]
    fn wipe_glob_in_dir_is_a_no_op_for_an_unreadable_directory() {
        let temp = TempDir::new("wipeglobmissing");
        let mut report: IsolationReport = Default::default();
        wipe_glob_in_dir(&temp.path().join("nope"), "Roblox", &mut report, None);
        assert_eq!(report.paths_cleaned, 0);
    }

    #[test]
    fn is_under_ram_managed_only_matches_paths_inside_the_managed_versions_root() {
        let Some(root) = crate::data::versions::ram_managed_versions_root() else {
            return; // no LOCALAPPDATA in this environment
        };
        assert!(is_under_ram_managed(&root));
        assert!(is_under_ram_managed(&root.join("LIVE").join("version-aabb")));
        assert!(!is_under_ram_managed(Path::new(
            "C:\\Users\\x\\AppData\\Local\\Roblox\\Versions\\version-aabb"
        )));
        assert!(!is_under_ram_managed(Path::new("C:\\")));
        assert!(!is_under_ram_managed(&std::env::temp_dir()));
    }

    // ── registry helpers: dry-run branch only ──────────────────────────────

    #[test]
    fn delete_hkcu_roblox_in_dry_mode_only_names_the_key() {
        let mut report: IsolationReport = Default::default();
        let mut keys = Vec::new();
        delete_hkcu_roblox(&mut report, Some(&mut keys));
        assert_eq!(keys, vec![format!("HKCU\\{}", ROBLOX_HKCU_KEY)]);
        assert_eq!(report.paths_cleaned, 0);
    }

    #[test]
    fn dry_run_with_isolation_off_reports_nothing_to_do() {
        let report = dry_run(&base_options(IsolationMode::Off)).unwrap();
        assert!(report.paths.is_empty());
        assert!(report.registry_keys.is_empty());
    }

    // ── report plumbing ────────────────────────────────────────────

    #[test]
    fn isolation_report_serializes_in_camel_case() {
        let report = IsolationReport {
            paths_cleaned: 3,
            bytes_freed: 42,
            skipped_reason: Some("why".into()),
            ..Default::default()
        };
        let json = serde_json::to_value(&report).unwrap();
        assert_eq!(json["pathsCleaned"], 3);
        assert_eq!(json["bytesFreed"], 42);
        assert_eq!(json["skippedReason"], "why");
        assert!(json.get("machineGuidRotated").is_none() && json.get("macRotated").is_none());
    }
}

// Decisões da reescrita B03 (spec, "Decisões (17/11/2026)"). Nada aqui toca o
// registro, a rede ou uma pasta do Roblox: só pasta temporária própria e a
// leitura deste arquivo.
#[cfg(test)]
mod b03_decision_isolation_tests {
    use super::*;
    use std::os::windows::fs::OpenOptionsExt;

    fn this_file() -> String {
        include_str!("isolation.rs").replace("\r\n", "\n")
    }

    fn body_of(name: &str) -> String {
        let source = this_file();
        let start = source.find(&format!("fn {name}(")).unwrap_or_else(|| panic!("fn {name}"));
        let rest = &source[start..];
        rest[..rest.find("\n}\n").expect("end of fn")].to_string()
    }

    struct Scratch(std::path::PathBuf);

    impl Scratch {
        fn new(tag: &str) -> Self {
            static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!("b03-decision-{tag}-{}-{n}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Scratch(dir)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Arquivo aberto sem compartilhar a exclusão: o Windows recusa apagá-lo.
    fn hold(path: &Path) -> std::fs::File {
        std::fs::OpenOptions::new().read(true).share_mode(0).open(path).unwrap()
    }

    fn copy(version: &str, bytes: &[u8], age_secs: u64) -> FastFlagCopy {
        FastFlagCopy {
            version: version.to_string(),
            bytes: bytes.to_vec(),
            modified: SystemTime::now() - Duration::from_secs(age_secs),
        }
    }

    #[test]
    fn d4_the_roblox_installer_also_skips_isolation() {
        let body = body_of("apply_pre_launch");
        let installers = body.find("find_roblox_installers()").expect("installers are counted");
        let check = body.find("isolation_skip_reason(").unwrap();
        assert!(installers < check);
    }

    #[test]
    fn d5_a_file_that_cannot_be_deleted_is_counted_not_hidden() {
        let scratch = Scratch::new("locked");
        let file = scratch.0.join("RobloxLocked.tmp");
        std::fs::write(&file, [1u8; 9]).unwrap();
        let tree = scratch.0.join("tree");
        std::fs::create_dir_all(&tree).unwrap();
        std::fs::write(tree.join("inner.bin"), [2u8; 4]).unwrap();

        let mut report: IsolationReport = Default::default();
        {
            let _file = hold(&file);
            let _inner = hold(&tree.join("inner.bin"));
            wipe_path(&file, &mut report, None);
            wipe_path(&tree, &mut report, None);
        }
        assert!(file.exists());
        assert_eq!(report.failed_items, 2);
        assert_eq!(report.paths_cleaned, 0);

        wipe_glob_in_dir(&scratch.0, "roblox", &mut report, None);
        assert!(!file.exists(), "released: it goes on the next try");
        assert_eq!(report.paths_cleaned, 1);
        assert_eq!(report.failed_items, 2);
    }

    #[test]
    fn d5_failures_reach_the_report_and_the_finished_message() {
        let report = IsolationReport { failed_items: 2, ..Default::default() };
        assert_eq!(serde_json::to_value(&report).unwrap()["failedItems"], 2);
        let registry = body_of("delete_hkcu_roblox");
        assert!(registry.contains("ERROR_FILE_NOT_FOUND"), "a key that is not there is not a failure");
        assert!(registry.contains("failed_items += 1"));
        assert!(body_of("apply_pre_launch").contains("item(s) could not be removed"));
    }

    #[test]
    fn d10_a_new_round_replaces_older_fast_flag_copies() {
        let scratch = Scratch::new("ffround");
        std::fs::write(scratch.0.join("version-old-ClientAppSettings.json"), b"old").unwrap();
        std::fs::write(scratch.0.join("notes.txt"), b"keep").unwrap();
        let copies = [copy("version-a", b"{\"a\":1}", 600), copy("version-b", b"{\"b\":2}", 5)];

        let pending = store_fast_flag_backups(&scratch.0, &copies).expect("pending written");
        assert!(!scratch.0.join("version-old-ClientAppSettings.json").exists(), "previous round pruned");
        assert!(scratch.0.join("notes.txt").exists(), "only fast-flag copies are pruned");
        assert_eq!(std::fs::read(scratch.0.join("version-a-ClientAppSettings.json")).unwrap(), b"{\"a\":1}");
        assert_eq!(std::fs::read(&pending).unwrap(), b"{\"b\":2}", "the newest becomes pending");
    }

    #[test]
    fn d10_a_round_that_read_nothing_keeps_the_previous_copies() {
        let scratch = Scratch::new("ffempty");
        std::fs::write(scratch.0.join("version-old-ClientAppSettings.json"), b"old").unwrap();
        assert!(store_fast_flag_backups(&scratch.0, &[]).is_none());
        assert!(scratch.0.join("version-old-ClientAppSettings.json").exists());
    }

    #[test]
    fn d10_pending_fast_flags_from_an_old_isolation_are_discarded() {
        let now = SystemTime::now();
        assert!(!pending_is_stale(now - Duration::from_secs(60), now));
        assert!(!pending_is_stale(now - Duration::from_secs(300), now), "the launch waits up to 240 s");
        assert!(pending_is_stale(now - Duration::from_secs(16 * 60), now));
        assert!(!pending_is_stale(now + Duration::from_secs(60), now), "a clock ahead is not stale");

        let scratch = Scratch::new("ffpending");
        let pending = scratch.0.join("PendingFastFlags.json");
        let build = scratch.0.join("version-new");
        std::fs::write(&pending, b"{\"x\":true}").unwrap();
        let written = std::fs::metadata(&pending).unwrap().modified().unwrap();

        assert!(!move_pending_fast_flags(&pending, &build, written + Duration::from_secs(3600)));
        assert!(!pending.exists(), "stale: thrown away");
        assert!(!build.join("ClientSettings").exists(), "and never applied");

        std::fs::write(&pending, b"{\"x\":true}").unwrap();
        assert!(move_pending_fast_flags(&pending, &build, SystemTime::now()));
        assert_eq!(std::fs::read(build.join("ClientSettings").join("ClientAppSettings.json")).unwrap(), b"{\"x\":true}");
        assert!(!pending.exists(), "applied once");
    }

    #[test]
    fn d11_files_are_replaced_in_one_step_and_only_when_changed() {
        let scratch = Scratch::new("atomic");
        let file = scratch.0.join("GlobalBasicSettings_13.xml");
        assert!(replace_file_contents(&file, b"<a/>").unwrap(), "created");
        assert!(!replace_file_contents(&file, b"<a/>").unwrap(), "same content: not rewritten");
        assert!(replace_file_contents(&file, b"<b/>").unwrap());
        assert_eq!(std::fs::read(&file).unwrap(), b"<b/>");
        let leftovers: Vec<_> = std::fs::read_dir(&scratch.0)
            .unwrap()
            .flatten()
            .filter(|entry| entry.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty(), "no staging file left behind");
        let restore = body_of("restore_basic_settings");
        assert!(restore.contains("replace_file_contents(") && !restore.contains("fs::write"));
    }

    /// Auditoria de 19/11/2026, A-05: o PowerShell era pedido pelo nome
    /// (`powershell.exe`), e o Windows procura o nome na pasta do próprio exe e
    /// no `PATH` antes da pasta do sistema. Um `powershell.exe` plantado numa
    /// pasta gravável pelo usuário seria o que roda. Quem ainda chama o
    /// PowerShell (o `cleanup_scan`) usa o caminho absoluto da pasta do
    /// sistema; sem ele, falha.
    #[test]
    fn a05_the_system_powershell_is_the_absolute_system_path() {
        let system_dir = std::path::Path::new(r"C:\Windows\System32");
        assert_eq!(
            powershell_under(system_dir),
            std::path::PathBuf::from(r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe")
        );
        let resolved = system_powershell_path().expect("this machine has the system PowerShell");
        assert!(resolved.is_absolute(), "{}", resolved.display());
        assert!(resolved.is_file(), "{}", resolved.display());
        assert!(resolved.ends_with(r"WindowsPowerShell\v1.0\powershell.exe"));

        let resolver = body_of("system_powershell_path");
        assert!(resolver.contains("GetSystemDirectoryW"), "the system folder comes from Windows, not from PATH");
        assert!(!resolver.contains("\"PATH\""));
    }

}

// Contrato do lote B03 (docs/gpl-rewrite/specs/B03-isolation.md, §12).
#[cfg(test)]
#[path = "__contract__/b03_isolation_contract_tests.rs"]
mod b03_isolation_contract_tests;
