//! Catálogo das builds do Roblox que o app instalou (`RAMVersions.json`) e as
//! duas primitivas de gravação durável que vários stores do app usam
//! (`write_all_synced` + `atomic_replace`): contas, chave do aparelho,
//! backups, presets, gravações, histórico de sessões.
//!
//! Regra do catálogo: um arquivo que existe e não dá para ler **nunca** é
//! sobrescrito — a lista em memória fica vazia e toda gravação é recusada até
//! a pessoa consertar ou restaurar o arquivo (ver docs/features/roblox-versions.md).

use serde::{Deserialize, Serialize};
use chrono::{DateTime, Utc};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Pasta de dados do app em `%LOCALAPPDATA%` (nome travado, ver
/// docs/rebrand-multialt.md).
const DATA_FOLDER: &str = "Roblox Account Manager";
const CATALOG_FILE: &str = "RAMVersions.json";
const UNREADABLE_CATALOG: &str =
    "Versions catalog could not be read; refusing to overwrite it. Fix or restore RAMVersions.json and restart.";

// ── gravação durável ────────────────────────────────────────────────────────

/// Grava `bytes` em `path` (cria ou trunca) e pede ao disco para confirmar.
/// `Ok(true)`: o `sync_all` confirmou. `Ok(false)`: os bytes foram escritos,
/// mas a confirmação falhou — quem chama só anota a degradação. Erro ao
/// criar ou escrever volta como `Err`.
#[must_use = "the caller decides what to do when the flush to disk was not confirmed"]
pub(crate) fn write_all_synced(path: &Path, bytes: &[u8]) -> std::io::Result<bool> {
    let mut out = fs::OpenOptions::new().write(true).create(true).truncate(true).open(path)?;
    out.write_all(bytes)?;
    out.flush()?;
    Ok(out.sync_all().is_ok())
}

/// Troca `dst` por `src` de uma vez (o destino que existe é substituído, o que
/// não existe é criado, e `src` deixa de existir). O `io::ErrorKind` do erro é
/// preservado: `reconnect.rs` e `vault_key.rs` decidem por ele.
#[cfg(windows)]
pub(crate) fn atomic_replace_io(src: &Path, dst: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
    };
    let wide = |p: &Path| -> Vec<u16> { p.as_os_str().encode_wide().chain(std::iter::once(0)).collect() };
    let (from, to) = (wide(src), wide(dst));
    // SAFETY: os dois caminhos são UTF-16 terminados em zero e vivem até o fim
    // da chamada.
    let moved = unsafe {
        MoveFileExW(from.as_ptr(), to.as_ptr(), MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH)
    };
    if moved == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(not(windows))]
pub(crate) fn atomic_replace_io(src: &Path, dst: &Path) -> std::io::Result<()> {
    fs::rename(src, dst)
}

/// `atomic_replace_io` com o erro em texto (no Windows, com o nome da chamada
/// que falhou na frente).
pub(crate) fn atomic_replace(src: &Path, dst: &Path) -> Result<(), String> {
    atomic_replace_io(src, dst).map_err(|err| {
        if cfg!(windows) {
            format!("MoveFileExW failed: {err}")
        } else {
            err.to_string()
        }
    })
}

// ── entradas do catálogo ────────────────────────────────────────────────────

/// Uma build instalada pelo app. O id é `"<canal>:<hash>"` em todo lugar
/// (padrão, campo `RobloxVersion` da conta, tracker, tela).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionEntry {
    pub channel: String,
    pub version_hash: String,
    pub binary_type: String,
    #[serde(default)]
    pub display_version: Option<String>,
    pub install_path: String,
    #[serde(default)]
    pub install_size_bytes: u64,
    #[serde(default)]
    pub installed_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub last_launched_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub user_label: Option<String>,
    /// A pessoa mantém esta versão de propósito, mesmo velha (a ferramenta dela só roda nela; cliente PRO,
    /// 01/12/2026): o launch e o Auto Rejoin abrem sem perguntar. Só vai para o arquivo quando ligado.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keep_outdated: bool,
}

impl VersionEntry {
    pub fn version_id(&self) -> String {
        format!("{}:{}", self.channel, self.version_hash)
    }

    /// A pasta gravada tem o `RobloxPlayerBeta.exe`. É a mesma regra do launch
    /// (sem o exe, a versão está "sem arquivos" e o launch segue para a
    /// próxima) e da lista de instaladas (`filesMissing`).
    pub fn has_player_exe(&self) -> bool {
        Path::new(&self.install_path).join("RobloxPlayerBeta.exe").is_file()
    }

    fn is(&self, channel: &str, version_hash: &str) -> bool {
        self.channel == channel && self.version_hash == version_hash
    }
}

/// O número da versão ("0.748.0.7481526") que a instalação grava: o que a tela
/// mandou (o Browse sabe pela lista de versões) e, sem ele, o que a entrada já tinha
/// (reinstalar pelo hash não apaga o número). Linha antiga sem número segue
/// valendo: a tela mostra o hash curto.
pub fn display_version_for_install(given: Option<&str>, previous: Option<&VersionEntry>) -> Option<String> {
    given
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_string)
        .or_else(|| previous.and_then(|e| e.display_version.clone()))
}

/// O formato do `RAMVersions.json`. `installed` ausente (ou `{}`, ou `[]`) é
/// uma lista vazia.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct VersionsCatalogFile {
    #[serde(default)]
    pub installed: Vec<VersionEntry>,
}

/// Canal que pode virar nome de pasta e parte do id: 1 a 64 caracteres de
/// `[A-Za-z0-9_.-]`, sem ser `.` nem `..`. Sem `:` (quebraria o id) nem
/// separador de caminho.
pub(crate) fn channel_name_is_valid(channel: &str) -> bool {
    let allowed = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.');
    (1..=64).contains(&channel.len())
        && channel != "."
        && channel != ".."
        && channel.chars().all(allowed)
}

pub(crate) fn invalid_channel_message(channel: &str) -> String {
    format!("Invalid channel name: must be alphanumeric, underscore, hyphen, or dot (got {channel:?})")
}

// ── o store ─────────────────────────────────────────────────────────────────

struct CatalogState {
    file: VersionsCatalogFile,
    /// O arquivo existe e não pôde ser lido: nada grava por cima.
    unreadable: bool,
}

pub struct VersionsCatalogStore {
    pub(crate) file_path: PathBuf,
    state: Mutex<CatalogState>,
}

fn read_catalog(path: &Path) -> CatalogState {
    let empty = |unreadable| CatalogState { file: VersionsCatalogFile::default(), unreadable };
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return empty(false),
        Err(_) => return empty(true),
    };
    if text.trim().is_empty() {
        // Gravação interrompida pode deixar 0 byte: é um catálogo vazio.
        return empty(false);
    }
    match serde_json::from_str::<VersionsCatalogFile>(&text) {
        Ok(file) => CatalogState { file, unreadable: false },
        Err(_) => empty(true),
    }
}

impl VersionsCatalogStore {
    pub fn new(file_path: PathBuf) -> Self {
        let state = read_catalog(&file_path);
        if state.unreadable {
            eprintln!("{} ({})", UNREADABLE_CATALOG, file_path.display());
        }
        Self { file_path, state: Mutex::new(state) }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, CatalogState> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Grava `file` (JSON indentado, `.tmp` + troca atômica). Só depois de o
    /// disco aceitar é que a memória passa a valer o novo conteúdo.
    fn commit(&self, state: &mut CatalogState, file: VersionsCatalogFile) -> Result<(), String> {
        if state.unreadable {
            return Err(UNREADABLE_CATALOG.to_string());
        }
        let text = serde_json::to_string_pretty(&file)
            .map_err(|e| format!("Failed to serialize the versions catalog: {e}"))?;
        if let Some(dir) = self.file_path.parent().filter(|d| !d.as_os_str().is_empty()) {
            fs::create_dir_all(dir).map_err(|e| format!("Failed to create the data folder: {e}"))?;
        }
        let tmp = self.file_path.with_extension("json.tmp");
        match write_all_synced(&tmp, text.as_bytes()) {
            Ok(true) => {}
            Ok(false) => eprintln!("Warning: versions catalog written but fsync could not be confirmed"),
            Err(e) => {
                let _ = fs::remove_file(&tmp);
                return Err(format!("Failed to write the versions catalog: {e}"));
            }
        }
        if let Err(e) = atomic_replace(&tmp, &self.file_path) {
            let _ = fs::remove_file(&tmp);
            return Err(format!("Failed to write the versions catalog: {e}"));
        }
        state.file = file;
        Ok(())
    }

    /// As entradas na ordem do arquivo.
    pub fn list(&self) -> Vec<VersionEntry> {
        self.lock().file.installed.clone()
    }

    /// Busca pelo id inteiro (`"<canal>:<hash>"`), sem curinga. Compara com o
    /// `version_id()` de cada entrada: assim uma entrada antiga com `:` no
    /// canal continua achável.
    pub fn find(&self, version_id: &str) -> Option<VersionEntry> {
        self.lock().file.installed.iter().find(|e| e.version_id() == version_id).cloned()
    }

    /// Acrescenta no fim, ou substitui no lugar a entrada de mesmo canal e hash.
    pub fn upsert(&self, entry: VersionEntry) -> Result<(), String> {
        if !channel_name_is_valid(&entry.channel) {
            return Err(invalid_channel_message(&entry.channel));
        }
        let mut state = self.lock();
        let mut next = state.file.clone();
        match next.installed.iter_mut().find(|e| e.is(&entry.channel, &entry.version_hash)) {
            Some(slot) => *slot = entry,
            None => next.installed.push(entry),
        }
        self.commit(&mut state, next)
    }

    /// `Ok(true)` quando tirou (e gravou); `Ok(false)` quando não havia nada a
    /// tirar (e não gravou).
    pub fn remove(&self, channel: &str, version_hash: &str) -> Result<bool, String> {
        let mut state = self.lock();
        let before = state.file.installed.len();
        let mut next = state.file.clone();
        next.installed.retain(|e| !e.is(channel, version_hash));
        if next.installed.len() == before {
            return Ok(false);
        }
        self.commit(&mut state, next).map(|()| true)
    }

    /// Apelido da versão. Em branco (ou `None`) apaga; o resto é guardado sem
    /// os espaços das pontas (D5 da reescrita B04).
    pub fn set_label(&self, channel: &str, version_hash: &str, label: Option<String>) -> Result<(), String> {
        let label = label.map(|l| l.trim().to_string()).filter(|l| !l.is_empty());
        let mut state = self.lock();
        let mut next = state.file.clone();
        let Some(entry) = next.installed.iter_mut().find(|e| e.is(channel, version_hash)) else {
            return Err("Version not found in catalog".to_string());
        };
        entry.user_label = label;
        self.commit(&mut state, next)
    }

    /// Liga ou desliga o "manter esta versão" (`keep_outdated`) da versão `version_id` (`"<canal>:<hash>"`).
    pub fn set_keep_outdated(&self, version_id: &str, keep: bool) -> Result<(), String> {
        let mut state = self.lock();
        let mut next = state.file.clone();
        let Some(entry) = next.installed.iter_mut().find(|e| e.version_id() == version_id) else {
            return Err("Version not found in catalog".to_string());
        };
        entry.keep_outdated = keep;
        self.commit(&mut state, next)
    }

    /// Anota que a versão acabou de abrir (o launch chama quando o PID
    /// aparece). Versão desconhecida ou falha de gravação: nada acontece.
    pub fn touch_launched(&self, channel: &str, version_hash: &str) {
        let mut state = self.lock();
        let mut next = state.file.clone();
        let Some(entry) = next.installed.iter_mut().find(|e| e.is(channel, version_hash)) else {
            return;
        };
        entry.last_launched_at = Some(Utc::now());
        if let Err(e) = self.commit(&mut state, next) {
            eprintln!("Could not record the launch of {channel}:{version_hash}: {e}");
        }
    }
}

// ── caminhos ────────────────────────────────────────────────────────────────

fn local_app_data_folder() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|local| PathBuf::from(local).join(DATA_FOLDER))
}

fn exe_folder() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf))
        .unwrap_or_default()
}

/// Onde as primeiras versões guardavam o catálogo: ao lado do executável.
pub(crate) fn legacy_versions_catalog_path() -> PathBuf {
    exe_folder().join(CATALOG_FILE)
}

/// Onde fica o catálogo e se o antigo ao lado do exe pode ser copiado para lá.
/// `RAM_DATA_DIR` (não vazio) vence: o catálogo mora na pasta forçada e nada
/// de fora entra nela (fiscalização v3, F-22 — com a pasta de teste o backup
/// lia e a restauração regravava o catálogo de verdade). Sem ele, a pasta do
/// app em `%LOCALAPPDATA%` e, sem essa, ao lado do exe.
fn decide_versions_catalog_path(forced: Option<PathBuf>, local_app: Option<PathBuf>) -> (PathBuf, bool) {
    if let Some(forced) = forced.filter(|p| !p.as_os_str().is_empty()) {
        return (forced.join(CATALOG_FILE), false);
    }
    match local_app {
        Some(folder) => (folder.join(CATALOG_FILE), true),
        None => (legacy_versions_catalog_path(), false),
    }
}

/// `%LOCALAPPDATA%\Roblox Account Manager\RAMVersions.json` (sem a variável,
/// ao lado do exe; com `RAM_DATA_DIR`, dentro dela). Na primeira vez, um
/// catálogo antigo ao lado do exe é **copiado** para a pasta do app (o original
/// fica onde estava).
pub fn get_versions_catalog_path() -> PathBuf {
    let forced = std::env::var_os(crate::data::settings::DATA_DIR_ENV).map(PathBuf::from);
    let (path, copy_legacy) = decide_versions_catalog_path(forced, local_app_data_folder());
    let legacy = legacy_versions_catalog_path();
    if copy_legacy && !path.exists() && legacy.is_file() {
        let Some(folder) = path.parent() else {
            return path;
        };
        let copied = fs::create_dir_all(folder).and_then(|()| fs::copy(&legacy, &path));
        if let Err(e) = copied {
            eprintln!("Could not copy the old {} next to the app: {e}", CATALOG_FILE);
        }
    }
    path
}

/// Raiz das builds instaladas pelo app:
/// `%LOCALAPPDATA%\Roblox Account Manager\RobloxVersions`.
pub fn ram_managed_versions_root() -> Option<PathBuf> {
    local_app_data_folder().map(|folder| folder.join("RobloxVersions"))
}

#[cfg(test)]
mod versions_atomic_tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_dir(name: &str) -> PathBuf {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!("ram-versions-{name}-{nanos}"));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn atomic_replace_overwrites_an_existing_destination() {
        let dir = unique_dir("replace");
        let src = dir.join("RAMVersions.json.tmp");
        let dst = dir.join("RAMVersions.json");

        std::fs::write(&dst, "old contents").expect("write dst");
        std::fs::write(&src, "new contents").expect("write src");

        atomic_replace(&src, &dst).expect("atomic_replace");

        assert_eq!(std::fs::read_to_string(&dst).unwrap(), "new contents");
        assert!(!src.exists(), "the temp file must not survive the replace");

        let leftovers: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(leftovers, vec!["RAMVersions.json".to_string()]);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn atomic_replace_creates_the_destination_when_it_does_not_exist() {
        let dir = unique_dir("create");
        let src = dir.join("RAMVersions.json.tmp");
        let dst = dir.join("RAMVersions.json");

        std::fs::write(&src, "fresh").expect("write src");
        assert!(!dst.exists());

        atomic_replace(&src, &dst).expect("atomic_replace");

        assert_eq!(std::fs::read_to_string(&dst).unwrap(), "fresh");
        assert!(!src.exists());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn atomic_replace_fails_when_the_source_is_missing() {
        let dir = unique_dir("missing");
        let src = dir.join("does-not-exist.tmp");
        let dst = dir.join("RAMVersions.json");

        assert!(atomic_replace(&src, &dst).is_err());
        assert!(!dst.exists());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn version_id_joins_channel_and_hash() {
        let entry = VersionEntry {
            channel: "LIVE".into(),
            version_hash: "version-abc123".into(),
            display_version: None, binary_type: String::from("WindowsPlayer"),
            install_path: String::new(),
            install_size_bytes: 0,
            installed_at: None,
            last_launched_at: None,
            user_label: None,
            keep_outdated: false,
        };
        assert_eq!(entry.version_id(), "LIVE:version-abc123");
    }
}

#[cfg(test)]
mod versions_catalog_tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_path(name: &str) -> PathBuf {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        std::env::temp_dir().join(format!("ram-catalog-{name}-{nanos}.json"))
    }

    struct TestStore {
        store: VersionsCatalogStore,
    }

    impl Drop for TestStore {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.store.file_path);
            let _ = std::fs::remove_file(self.store.file_path.with_extension("json.tmp"));
        }
    }

    impl std::ops::Deref for TestStore {
        type Target = VersionsCatalogStore;
        fn deref(&self) -> &VersionsCatalogStore {
            &self.store
        }
    }

    fn store(name: &str) -> TestStore {
        TestStore {
            store: VersionsCatalogStore::new(temp_path(name)),
        }
    }

    fn entry(channel: &str, hash: &str) -> VersionEntry {
        VersionEntry {
            channel: channel.to_string(),
            version_hash: hash.to_string(),
            binary_type: "WindowsPlayer".to_string(),
            display_version: Some("1.2.3.4".to_string()),
            install_path: format!("C:\\versions\\{hash}"),
            install_size_bytes: 1234,
            installed_at: Some(Utc::now()),
            last_launched_at: None,
            user_label: None,
            keep_outdated: false,
        }
    }

    fn listed(store: &VersionsCatalogStore) -> Vec<String> {
        store.list().iter().map(|e| e.version_id()).collect()
    }

    // ---- número da versão na instalação ------------------------------------------

    /// E2E B04 (20/11/2026): o Browse mostrava "0.748.0.7481526", mas a
    /// instalação gravava `displayVersion: null` e a tela ficava com o hash.
    #[test]
    fn the_install_keeps_the_version_number_it_was_given_or_the_one_already_saved() {
        let mut saved = entry("LIVE", "version-a");
        saved.display_version = Some("0.700.1".to_string());
        assert_eq!(display_version_for_install(Some(" 0.748.0.7481526 "), None).as_deref(), Some("0.748.0.7481526"));
        assert_eq!(display_version_for_install(Some("0.748.0"), Some(&saved)).as_deref(), Some("0.748.0"));
        // Reinstalar pelo hash (sem número) não apaga o que já se sabia.
        assert_eq!(display_version_for_install(None, Some(&saved)).as_deref(), Some("0.700.1"));
        assert_eq!(display_version_for_install(Some("   "), Some(&saved)).as_deref(), Some("0.700.1"));
        assert_eq!(display_version_for_install(None, None), None);
    }

    #[test]
    fn a_row_saved_without_a_version_number_still_loads() {
        let file: VersionsCatalogFile = serde_json::from_str(
            r#"{"installed":[{"channel":"LIVE","versionHash":"version-a","binaryType":"WindowsPlayer","installPath":"C:/a"}]}"#,
        )
        .unwrap();
        assert_eq!(file.installed[0].display_version, None);
    }

    // ---- version_id ------------------------------------------------------------

    #[test]
    fn version_id_is_channel_colon_hash_and_round_trips_through_find() {
        let s = store("version-id");
        s.upsert(entry("LIVE", "version-abc123")).unwrap();
        s.upsert(entry("zintegration", "version-def456")).unwrap();

        for id in ["LIVE:version-abc123", "zintegration:version-def456"] {
            let found = s.find(id).unwrap_or_else(|| panic!("{id} should be found"));
            assert_eq!(found.version_id(), id);
        }
    }

    #[test]
    fn find_parses_only_the_first_colon_so_the_hash_may_contain_one() {
        let s = store("find-colon");
        s.upsert(entry("LIVE", "weird:hash")).unwrap();

        // find() compara o version_id() inteiro, então um hash com ':' continua
        // encontrável e um prefixo qualquer continua não casando.
        assert!(s.find("LIVE:weird:hash").is_some());
        assert!(s.find("LIVE:weird").is_none());
    }

    #[test]
    fn upsert_rejects_a_channel_that_would_break_the_version_id_round_trip() {
        // Antes: o canal com ':' entrava no catálogo e nunca mais era achado
        // (version_id() monta "canal:hash" e find() dividia no primeiro ':').
        // Agora a entrada é recusada, e o formato "canal:hash" — que já está
        // gravado em settings e é remontado no frontend — fica intacto.
        let s = store("upsert-bad-channel");

        for bad in ["weird:channel", "", "a/b", "..", ".", "a b", "canal\u{00e7}"] {
            let err = match s.upsert(entry(bad, "hash1")) {
                Ok(()) => panic!("{bad:?} deve ser recusado"),
                Err(e) => e,
            };
            assert!(err.starts_with("Invalid channel name:"), "{err}");
        }
        assert!(s.list().is_empty(), "nada inválido entra no catálogo");
        assert!(!s.file_path.exists(), "um upsert recusado não grava");

        // Um canal longo demais também é recusado; no limite ainda passa.
        assert!(s.upsert(entry(&"a".repeat(65), "hash1")).is_err());
        s.upsert(entry(&"a".repeat(64), "hash1")).unwrap();
        for good in ["LIVE", "zcanary", "z-integration_2.1"] {
            s.upsert(entry(good, "hash1")).unwrap();
            assert!(s.find(&format!("{good}:hash1")).is_some());
        }
    }

    #[test]
    fn find_still_matches_a_legacy_entry_whose_channel_contains_a_colon() {
        // Catálogos gravados antes da validação podem ter um canal com ':'.
        // A busca por version_id() inteiro recupera essas entradas em vez de
        // escondê-las para sempre.
        let s = store("find-legacy-colon");
        std::fs::write(
            &s.file_path,
            br#"{"installed":[{"channel":"weird:channel","versionHash":"hash1","binaryType":"WindowsPlayer","installPath":"C:\\x"}]}"#,
        )
        .unwrap();

        let reopened = VersionsCatalogStore::new(s.file_path.clone());
        let found = reopened
            .find("weird:channel:hash1")
            .expect("a entrada legada precisa ser encontrada");
        assert_eq!(found.channel, "weird:channel");
        assert_eq!(found.version_hash, "hash1");
    }

    #[test]
    fn find_returns_none_for_malformed_or_unknown_ids() {
        let s = store("find-none");
        s.upsert(entry("LIVE", "hash1")).unwrap();

        for id in ["", "LIVE", "nocolon", "OTHER:hash1", "LIVE:other", "live:hash1"] {
            assert!(s.find(id).is_none(), "{id:?} must not match");
        }
        // An empty channel or hash is matched literally, not treated as a wildcard.
        assert!(s.find(":hash1").is_none());
        assert!(s.find("LIVE:").is_none());
    }

    // ---- upsert / list ---------------------------------------------------------

    #[test]
    fn upsert_appends_new_entries_and_replaces_matching_channel_and_hash() {
        let s = store("upsert");
        s.upsert(entry("LIVE", "hash1")).unwrap();
        s.upsert(entry("LIVE", "hash2")).unwrap();
        s.upsert(entry("zcanary", "hash1")).unwrap();

        assert_eq!(
            listed(&s),
            vec!["LIVE:hash1", "LIVE:hash2", "zcanary:hash1"],
            "channel and hash together are the key"
        );

        let mut replacement = entry("LIVE", "hash1");
        replacement.install_size_bytes = 999;
        replacement.user_label = Some("Replaced".to_string());
        s.upsert(replacement).unwrap();

        assert_eq!(s.list().len(), 3, "a replacement must not append");
        let found = s.find("LIVE:hash1").unwrap();
        assert_eq!(found.install_size_bytes, 999);
        assert_eq!(found.user_label.as_deref(), Some("Replaced"));
        assert_eq!(listed(&s)[0], "LIVE:hash1", "the slot is kept");
    }

    #[test]
    fn upsert_persists_to_disk_without_leaving_a_temp_file() {
        let s = store("upsert-persist");
        s.upsert(entry("LIVE", "hash1")).unwrap();
        s.upsert(entry("LIVE", "hash2")).unwrap();

        assert!(!s.file_path.with_extension("json.tmp").exists());

        let reloaded = VersionsCatalogStore::new(s.file_path.clone());
        assert_eq!(listed(&reloaded), vec!["LIVE:hash1", "LIVE:hash2"]);
        assert_eq!(
            reloaded.find("LIVE:hash1").unwrap().display_version.as_deref(),
            Some("1.2.3.4")
        );
    }

    #[test]
    fn upsert_creates_the_parent_directory_when_it_is_missing() {
        let dir = temp_path("nested-dir").with_extension("");
        let path = dir.join("nested").join("RAMVersions.json");
        let s = VersionsCatalogStore::new(path.clone());

        s.upsert(entry("LIVE", "hash1")).unwrap();
        assert!(path.exists(), "{}", path.display());

        let _ = std::fs::remove_dir_all(&dir);
    }

    // ---- remove ----------------------------------------------------------------

    #[test]
    fn remove_reports_whether_it_hit_and_only_writes_when_it_did() {
        let s = store("remove");
        assert!(!s.remove("LIVE", "hash1").unwrap());
        assert!(!s.file_path.exists(), "a missed remove must not write");

        s.upsert(entry("LIVE", "hash1")).unwrap();
        s.upsert(entry("LIVE", "hash2")).unwrap();

        assert!(!s.remove("LIVE", "nope").unwrap());
        assert!(!s.remove("OTHER", "hash1").unwrap());
        assert_eq!(s.list().len(), 2);

        assert!(s.remove("LIVE", "hash1").unwrap());
        assert_eq!(listed(&s), vec!["LIVE:hash2"]);
        assert!(!s.remove("LIVE", "hash1").unwrap(), "removing twice misses");

        let reloaded = VersionsCatalogStore::new(s.file_path.clone());
        assert_eq!(listed(&reloaded), vec!["LIVE:hash2"]);
    }

    // ---- set_label -------------------------------------------------------------

    #[test]
    fn set_label_stores_trims_and_clears_labels() {
        let s = store("set-label");
        s.upsert(entry("LIVE", "hash1")).unwrap();

        s.set_label("LIVE", "hash1", Some("My Build".to_string())).unwrap();
        assert_eq!(s.find("LIVE:hash1").unwrap().user_label.as_deref(), Some("My Build"));

        // A blank label clears it instead of storing whitespace.
        s.set_label("LIVE", "hash1", Some("   ".to_string())).unwrap();
        assert_eq!(s.find("LIVE:hash1").unwrap().user_label, None);

        s.set_label("LIVE", "hash1", Some("Back".to_string())).unwrap();
        s.set_label("LIVE", "hash1", None).unwrap();
        assert_eq!(s.find("LIVE:hash1").unwrap().user_label, None);

        let reloaded = VersionsCatalogStore::new(s.file_path.clone());
        assert_eq!(reloaded.find("LIVE:hash1").unwrap().user_label, None);

        // "Manter esta versão" (01/12/2026): grava, relê e só vai para o arquivo quando ligado.
        s.set_keep_outdated("LIVE:hash1", true).unwrap();
        assert!(s.find("LIVE:hash1").unwrap().keep_outdated);
        assert!(std::fs::read_to_string(&s.file_path).unwrap().contains("\"keepOutdated\": true"));
        s.set_keep_outdated("LIVE:hash1", false).unwrap();
        assert!(!std::fs::read_to_string(&s.file_path).unwrap().contains("keepOutdated"));
        assert!(s.set_keep_outdated("LIVE:ghost", true).is_err());
    }

    #[test]
    fn set_label_errors_for_an_unknown_version() {
        let s = store("set-label-missing");
        s.upsert(entry("LIVE", "hash1")).unwrap();
        assert_eq!(
            s.set_label("LIVE", "nope", Some("x".to_string())).unwrap_err(),
            "Version not found in catalog"
        );
        assert_eq!(
            s.set_label("OTHER", "hash1", None).unwrap_err(),
            "Version not found in catalog"
        );
    }

    // ---- touch_launched --------------------------------------------------------

    #[test]
    fn touch_launched_stamps_the_entry_and_orders_most_recently_used_last() {
        let s = store("touch");
        s.upsert(entry("LIVE", "old")).unwrap();
        s.upsert(entry("LIVE", "new")).unwrap();
        assert!(s.find("LIVE:old").unwrap().last_launched_at.is_none());

        s.touch_launched("LIVE", "old");
        std::thread::sleep(std::time::Duration::from_millis(5));
        s.touch_launched("LIVE", "new");

        let old = s.find("LIVE:old").unwrap().last_launched_at.expect("old stamped");
        let new = s.find("LIVE:new").unwrap().last_launched_at.expect("new stamped");
        assert!(new > old, "the later launch must have the later timestamp");

        // Most-recently-used selection is a plain sort over that field.
        let mut all = s.list();
        all.sort_by_key(|e| e.last_launched_at);
        assert_eq!(all.last().unwrap().version_hash, "new");

        let reloaded = VersionsCatalogStore::new(s.file_path.clone());
        assert!(reloaded.find("LIVE:new").unwrap().last_launched_at.is_some());
    }

    #[test]
    fn touch_launched_is_a_silent_no_op_for_an_unknown_version() {
        let s = store("touch-missing");
        s.touch_launched("LIVE", "never-installed");
        assert!(
            !s.file_path.exists(),
            "a no-op touch must not create the catalog"
        );

        s.upsert(entry("LIVE", "hash1")).unwrap();
        s.touch_launched("OTHER", "hash1");
        assert!(s.find("LIVE:hash1").unwrap().last_launched_at.is_none());
    }

    // ---- loading ---------------------------------------------------------------

    #[test]
    fn new_starts_empty_when_the_catalog_file_is_missing() {
        let s = store("load-missing");
        assert!(s.list().is_empty());
        assert!(!s.file_path.exists(), "opening must not create the file");
    }

    #[test]
    fn new_accepts_a_catalog_without_the_installed_key_and_entry_defaults() {
        let s = store("load-minimal");
        std::fs::write(&s.file_path, b"{}").unwrap();
        let reopened = VersionsCatalogStore::new(s.file_path.clone());
        assert!(reopened.list().is_empty());

        std::fs::write(
            &s.file_path,
            br#"{"installed":[{"channel":"LIVE","versionHash":"h","binaryType":"WindowsPlayer","installPath":"C:\\x"}]}"#,
        )
        .unwrap();
        let reopened = VersionsCatalogStore::new(s.file_path.clone());
        let e = reopened.find("LIVE:h").expect("entry");
        assert_eq!(e.install_size_bytes, 0);
        assert_eq!(e.display_version, None);
        assert_eq!(e.installed_at, None);
        assert_eq!(e.last_launched_at, None);
        assert_eq!(e.user_label, None);
    }

    #[test]
    fn a_corrupt_catalog_file_is_never_overwritten() {
        // Comportamento antigo (corrigido): `new` caía em `unwrap_or_default()`
        // e a primeira gravação apagava as versões do usuário. Agora a falha de
        // leitura fica latcheada e toda gravação é recusada até o arquivo ser
        // consertado.
        let s = store("load-corrupt");
        let corrupt = br#"{"installed": [ broken"#;
        std::fs::write(&s.file_path, corrupt).unwrap();

        let reopened = VersionsCatalogStore::new(s.file_path.clone());
        assert!(reopened.list().is_empty(), "corrupt catalog is ignored");

        let err = reopened
            .upsert(entry("LIVE", "hash1"))
            .expect_err("gravar sobre um catálogo ilegível deve falhar");
        assert!(err.contains("refusing to overwrite"), "{err}");
        assert_eq!(
            std::fs::read(&s.file_path).unwrap(),
            corrupt.to_vec(),
            "o arquivo do usuário fica intacto"
        );

        // set_label e remove passam pelo mesmo latch.
        std::fs::write(&s.file_path, br#"{"installed":[{"channel":"LIVE","versionHash":"hash1","binaryType":"WindowsPlayer","installPath":"C:\\x"}]}"#).unwrap();
        let healthy = VersionsCatalogStore::new(s.file_path.clone());
        healthy.set_label("LIVE", "hash1", Some("ok".into())).unwrap();
        assert_eq!(healthy.list().len(), 1);
    }

    #[test]
    fn a_catalog_with_the_wrong_shape_latches_instead_of_starting_empty() {
        let s = store("load-wrong-shape");
        let wrong = br#"{"installed": "not-an-array"}"#;
        std::fs::write(&s.file_path, wrong).unwrap();

        let reopened = VersionsCatalogStore::new(s.file_path.clone());
        assert!(reopened.list().is_empty());
        assert!(
            reopened.remove("LIVE", "hash1").is_ok(),
            "um remove que não acha nada não grava, então não falha"
        );
        assert!(reopened.upsert(entry("LIVE", "hash1")).is_err());
        assert_eq!(std::fs::read(&s.file_path).unwrap(), wrong.to_vec());

        // `[]` não é corrupção: o serde aceita uma sequência para uma struct e
        // `installed` cai no default, então isso é um catálogo vazio gravável.
        std::fs::write(&s.file_path, b"[]").unwrap();
        let as_array = VersionsCatalogStore::new(s.file_path.clone());
        assert!(as_array.list().is_empty());
        as_array.upsert(entry("LIVE", "hash1")).expect("deve gravar");
    }

    #[test]
    fn an_empty_catalog_file_is_not_treated_as_corrupt() {
        // Uma gravação interrompida pode deixar 0 byte; isso é um catálogo
        // vazio legítimo e precisa continuar gravável.
        let s = store("load-empty-file");
        std::fs::write(&s.file_path, b"").unwrap();

        let reopened = VersionsCatalogStore::new(s.file_path.clone());
        assert!(reopened.list().is_empty());
        reopened.upsert(entry("LIVE", "hash1")).expect("deve gravar");
        assert_eq!(
            VersionsCatalogStore::new(s.file_path.clone()).list().len(),
            1
        );
    }

    // ---- serde -----------------------------------------------------------------

    #[test]
    fn version_entry_serializes_in_camel_case() {
        let mut e = entry("LIVE", "hash1");
        e.installed_at = None;
        let json = serde_json::to_value(&e).unwrap();
        for key in [
            "channel",
            "versionHash",
            "binaryType",
            "displayVersion",
            "installPath",
            "installSizeBytes",
            "installedAt",
            "lastLaunchedAt",
            "userLabel",
        ] {
            assert!(json.get(key).is_some(), "missing key {key} in {json}");
        }
        assert_eq!(json["versionHash"], "hash1");
        assert_eq!(json["installSizeBytes"], 1234);
    }

    #[test]
    fn versions_catalog_file_defaults_to_an_empty_install_list() {
        let parsed: VersionsCatalogFile = serde_json::from_str("{}").unwrap();
        assert!(parsed.installed.is_empty());
        assert!(VersionsCatalogFile::default().installed.is_empty());
        let json = serde_json::to_string(&VersionsCatalogFile::default()).unwrap();
        assert_eq!(json, r#"{"installed":[]}"#);
    }

    // ---- path helpers ----------------------------------------------------------

    #[test]
    fn legacy_versions_catalog_path_sits_next_to_the_executable() {
        let path = legacy_versions_catalog_path();
        assert_eq!(
            path.file_name().and_then(|n| n.to_str()),
            Some("RAMVersions.json")
        );
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|p| p.to_path_buf()))
            .unwrap();
        assert_eq!(path.parent(), Some(exe_dir.as_path()));
    }

    /// F-22 (fiscalização v3): com `RAM_DATA_DIR` o catálogo mora na pasta
    /// forçada, e o arquivo ao lado do exe nunca é copiado para lá — senão um
    /// teste com pasta própria lê e regrava o `RAMVersions.json` de verdade.
    #[test]
    fn a_forced_data_folder_holds_the_versions_catalog() {
        let forced = PathBuf::from("C:/teste/dados");
        let (path, copy_legacy) = decide_versions_catalog_path(
            Some(forced.clone()),
            Some(PathBuf::from("C:/Users/x/AppData/Local/Roblox Account Manager")),
        );
        assert_eq!(path, forced.join("RAMVersions.json"));
        assert!(!copy_legacy, "the forced folder never receives the catalog next to the exe");
    }

    #[test]
    fn without_a_forced_folder_the_catalog_stays_in_localappdata() {
        let local = PathBuf::from("C:/Users/x/AppData/Local/Roblox Account Manager");
        let (path, copy_legacy) = decide_versions_catalog_path(None, Some(local.clone()));
        assert_eq!(path, local.join("RAMVersions.json"));
        assert!(copy_legacy);

        let (path, copy_legacy) = decide_versions_catalog_path(Some(PathBuf::new()), Some(local.clone()));
        assert_eq!(path, local.join("RAMVersions.json"), "an empty RAM_DATA_DIR is ignored");
        assert!(copy_legacy);

        let (path, copy_legacy) = decide_versions_catalog_path(None, None);
        assert_eq!(path, legacy_versions_catalog_path());
        assert!(!copy_legacy);
    }

    #[test]
    fn ram_managed_versions_root_follows_localappdata() {
        match std::env::var_os("LOCALAPPDATA") {
            Some(local) => {
                let root = ram_managed_versions_root().expect("root");
                assert_eq!(
                    root,
                    std::path::Path::new(&local).join("Roblox Account Manager")
                        .join("RobloxVersions")
                );
            }
            None => assert!(ram_managed_versions_root().is_none()),
        }
    }
}
