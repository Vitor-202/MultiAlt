// Handler dos protocolos `roblox-player:` e `roblox:` (o Play do site).
//
// Regra do dono (06/12/2026): o app nunca apaga a pasta de versão para a qual
// o handler aponta sem antes apontá-lo para outra versão instalada válida; sem
// outra, a pasta fica. E, ao abrir, um handler que aponta para um exe que não
// existe mais é reapontado para a build válida mais nova (sem nenhuma, fica
// como está e vai um aviso no log). Só se reescreve o comando que já existe em
// `HKCU\Software\Classes`, trocando apenas o caminho do exe; o canal do Roblox
// nunca é tocado. Ver docs/features/launch.md ("Handler do site").
//
// As decisões são funções puras (`plan_handler_before_delete`,
// `plan_handler_repair`, o parse do comando); o registro entra pelo trait
// `HandlerRegistry`, o que deixa os testes longe do registro de verdade.

/// As duas chaves do handler, relativas a `Software\Classes`.
const HANDLER_COMMAND_KEYS: [&str; 2] = [
    "Software\\Classes\\roblox-player\\shell\\open\\command",
    "Software\\Classes\\roblox\\shell\\open\\command",
];

/// O exe do Roblox que o handler oficial abre.
const ROBLOX_PLAYER_EXE_NAME: &str = "RobloxPlayerBeta.exe";

/// Um comando de handler lido do registro. `writable`: veio do HKCU (o app só
/// reescreve esse; o da máquina, em HKLM, nunca).
#[derive(Debug, Clone, PartialEq, Eq)]
struct HandlerEntry {
    key: &'static str,
    command: String,
    writable: bool,
}

trait HandlerRegistry {
    /// O comando de cada chave do handler que existe (HKCU primeiro, que é o
    /// que vale; senão o da máquina).
    fn entries(&self) -> Vec<HandlerEntry>;
    /// Regrava o valor padrão de uma chave que já existe em HKCU. `false` =
    /// não gravou.
    fn write(&self, key: &str, command: &str) -> bool;
}

// ── parse do comando ─────────────────────────────────────────────────────────

/// Onde está o caminho do exe dentro do comando (início, fim, entre aspas?).
/// Com aspas: até a aspa seguinte. Sem: até o primeiro `.exe`.
fn handler_exe_span(command: &str) -> Option<(usize, usize, bool)> {
    let lead = command.len() - command.trim_start().len();
    let rest = &command[lead..];
    if let Some(after) = rest.strip_prefix('"') {
        let end = after.find('"')?;
        if after[..end].trim().is_empty() {
            return None;
        }
        return Some((lead + 1, lead + 1 + end, true));
    }
    let end = rest.to_ascii_lowercase().find(".exe")? + ".exe".len();
    Some((lead, lead + end, false))
}

/// O exe que o comando abre.
fn handler_exe_path(command: &str) -> Option<PathBuf> {
    let (start, end, _) = handler_exe_span(command)?;
    Some(PathBuf::from(command[start..end].trim()))
}

/// O mesmo comando com outro exe: aspas e argumentos (`%1`) ficam como estão.
fn handler_command_with_exe(command: &str, exe: &std::path::Path) -> Option<String> {
    let (start, end, quoted) = handler_exe_span(command)?;
    let exe = exe.to_string_lossy();
    let replacement = if !quoted && exe.contains(' ') { format!("\"{exe}\"") } else { exe.into_owned() };
    Some(format!("{}{}{}", &command[..start], replacement, &command[end..]))
}

/// Caminho para comparar: sem `\\?\`, barras do Windows, minúsculo, sem barra
/// no fim.
fn handler_path_key(path: &std::path::Path) -> String {
    let text = path.to_string_lossy().replace('/', "\\");
    let text = text.strip_prefix("\\\\?\\").unwrap_or(&text);
    text.trim().trim_end_matches('\\').to_lowercase()
}

/// `path` é `folder` ou está dentro dela (por componente: `version-ab` não
/// contém `version-abc`).
fn handler_path_is_inside(path: &std::path::Path, folder: &std::path::Path) -> bool {
    let (path, folder) = (handler_path_key(path), handler_path_key(folder));
    !folder.is_empty() && (path == folder || path.starts_with(&format!("{folder}\\")))
}

fn is_roblox_player_exe(path: &std::path::Path) -> bool {
    path.file_name()
        .is_some_and(|name| name.to_string_lossy().eq_ignore_ascii_case(ROBLOX_PLAYER_EXE_NAME))
}

// ── abrir pelo bootstrapper padrão ───────────────────────────────────────────

/// Os exes do próprio Roblox: um handler que aponta para eles não é bootstrapper.
const ROBLOX_OWN_EXE_NAMES: [&str; 3] = [ROBLOX_PLAYER_EXE_NAME, "RobloxPlayerLauncher.exe", "RobloxPlayerInstaller.exe"];

/// Os argumentos do comando do handler (o que vem depois do exe), com a URL no
/// lugar do `%1`. Sem `%1`, a URL vai no fim.
fn handler_arguments(command: &str, url: &str) -> Vec<String> {
    let Some((_, end, quoted)) = handler_exe_span(command) else {
        return Vec::new();
    };
    let tail = &command[end + usize::from(quoted)..];
    let mut args = Vec::new();
    let mut current = String::new();
    let (mut in_quotes, mut started) = (false, false);
    for c in tail.chars() {
        match c {
            '"' => {
                in_quotes = !in_quotes;
                started = true;
            }
            c if c.is_whitespace() && !in_quotes => {
                if started {
                    args.push(std::mem::take(&mut current));
                    started = false;
                }
            }
            c => {
                current.push(c);
                started = true;
            }
        }
    }
    if started {
        args.push(current);
    }
    let mut placed = false;
    for arg in &mut args {
        if arg.contains("%1") {
            *arg = arg.replace("%1", url);
            placed = true;
        }
    }
    if !placed {
        args.push(url.to_string());
    }
    args
}

/// O bootstrapper (Fishstrap, Bloxstrap...) que um comando de handler abre.
/// `None` = o comando abre o próprio Roblox, ou não tem exe legível.
fn bootstrapper_of_command(command: &str) -> Option<PathBuf> {
    let exe = handler_exe_path(command)?;
    // `rsplit` e não `file_name()`: o comando do registro sempre usa `\`.
    let text = exe.to_string_lossy().into_owned();
    let name = text.rsplit(['\\', '/']).next().unwrap_or_default();
    let own = name.is_empty() || ROBLOX_OWN_EXE_NAMES.iter().any(|known| known.eq_ignore_ascii_case(name));
    (!own).then_some(exe)
}

/// O bootstrapper padrão do Windows (dono do `roblox-player:`) e o comando
/// dele. `None` = não há, ou o exe sumiu.
fn default_bootstrapper() -> Option<(PathBuf, String)> {
    let entry = live_handler_registry()
        .entries()
        .into_iter()
        .find(|entry| entry.key == HANDLER_COMMAND_KEYS[0])?;
    let exe = bootstrapper_of_command(&entry.command)?;
    exe.is_file().then_some((exe, entry.command))
}

/// `General.LaunchThroughBootstrapper`, relida antes de cada launch.
static LAUNCH_THROUGH_BOOTSTRAPPER: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn set_launch_through_bootstrapper(on: bool) {
    LAUNCH_THROUGH_BOOTSTRAPPER.store(on, std::sync::atomic::Ordering::SeqCst);
}

/// O que o launch faz com "abrir pelo bootstrapper padrão".
#[derive(Debug, PartialEq, Eq)]
pub enum BootstrapperLaunch {
    /// Opção desligada: o app abre o `RobloxPlayerBeta.exe` ele mesmo.
    Off,
    /// O exe do bootstrapper que vai abrir o jogo.
    Through(PathBuf),
    /// Ligada, mas o Windows não tem bootstrapper: abre como sempre.
    NoneInstalled,
}

pub fn bootstrapper_launch() -> BootstrapperLaunch {
    if !LAUNCH_THROUGH_BOOTSTRAPPER.load(std::sync::atomic::Ordering::SeqCst) {
        return BootstrapperLaunch::Off;
    }
    match default_bootstrapper() {
        Some((exe, _)) => BootstrapperLaunch::Through(exe),
        None => BootstrapperLaunch::NoneInstalled,
    }
}

/// Entrega a URL ao bootstrapper padrão, como o Play do site. `None` = opção
/// desligada ou sem bootstrapper: quem chama segue o caminho normal.
fn launch_through_bootstrapper(url: &str) -> Option<Result<(), String>> {
    if !LAUNCH_THROUGH_BOOTSTRAPPER.load(std::sync::atomic::Ordering::SeqCst) {
        return None;
    }
    let (exe, command) = default_bootstrapper()?;
    let mut process = std::process::Command::new(&exe);
    process.args(handler_arguments(&command, url));
    if let Some(folder) = exe.parent() {
        process.current_dir(folder);
    }
    Some(
        process
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("Failed to launch {}: {}", exe.display(), e)),
    )
}

#[cfg(test)]
mod default_bootstrapper_tests {
    use super::*;

    #[test]
    fn the_url_takes_the_place_of_the_parameter() {
        let command = r#""D:\Blox\Fishtrap\Fishstrap.exe" -player "%1""#;
        assert_eq!(handler_arguments(command, "roblox-player:1+a"), ["-player", "roblox-player:1+a"]);
        assert_eq!(bootstrapper_of_command(command), Some(PathBuf::from(r"D:\Blox\Fishtrap\Fishstrap.exe")));
    }

    #[test]
    fn a_command_without_quotes_or_parameter_still_gets_the_url() {
        assert_eq!(handler_arguments(r"C:\A\Bloxstrap.exe -player %1", "u"), ["-player", "u"]);
        assert_eq!(handler_arguments(r#""C:\A B\Strap.exe""#, "u"), ["u"]);
    }

    #[test]
    fn robloxs_own_programs_are_not_a_bootstrapper() {
        for name in ["RobloxPlayerBeta.exe", "robloxplayerlauncher.exe", "RobloxPlayerInstaller.exe"] {
            assert_eq!(bootstrapper_of_command(&format!(r#""C:\R\{name}" %1"#)), None);
        }
        assert_eq!(bootstrapper_of_command(""), None);
    }
}

// ── decisões ─────────────────────────────────────────────────────────────────

/// O que fazer antes de apagar um lote de pastas de versão.
#[derive(Debug, Default, PartialEq, Eq)]
struct HandlerDeletePlan {
    /// Chaves a reapontar, com o exe novo.
    repoint: Vec<(&'static str, PathBuf)>,
    /// Pastas do lote que não podem sair (o handler fica nelas).
    keep: Vec<PathBuf>,
}

/// `candidates`: exes válidos (`RobloxPlayerBeta.exe` de builds instaladas), o
/// preferido primeiro. Um candidato dentro do próprio lote não serve.
fn plan_handler_before_delete(
    entries: &[HandlerEntry],
    to_delete: &[PathBuf],
    candidates: &[PathBuf],
) -> HandlerDeletePlan {
    let mut plan = HandlerDeletePlan::default();
    let replacement = candidates
        .iter()
        .find(|exe| !to_delete.iter().any(|folder| handler_path_is_inside(exe, folder)));
    for entry in entries {
        let Some(exe) = handler_exe_path(&entry.command) else {
            continue;
        };
        let Some(folder) = to_delete.iter().find(|folder| handler_path_is_inside(&exe, folder)) else {
            continue;
        };
        match replacement {
            Some(new_exe) if entry.writable && is_roblox_player_exe(&exe) => {
                plan.repoint.push((entry.key, new_exe.clone()));
            }
            _ => {
                if !plan.keep.contains(folder) {
                    plan.keep.push(folder.clone());
                }
            }
        }
    }
    plan
}

#[derive(Debug, PartialEq, Eq)]
enum HandlerRepair {
    /// O exe existe (ou o comando não tem exe legível): nada a fazer.
    Healthy,
    /// Aponta para um exe que sumiu e não é o do Roblox (ex.: um bootstrapper
    /// desinstalado), ou é o da máquina: o app não mexe.
    LeaveDangling(PathBuf),
    /// Sumiu e não há build válida para onde apontar.
    NothingInstalled(PathBuf),
    Repoint { from: PathBuf, to: PathBuf },
}

fn plan_handler_repair(entry: &HandlerEntry, exe_exists: &dyn Fn(&std::path::Path) -> bool, candidates: &[PathBuf]) -> HandlerRepair {
    let Some(exe) = handler_exe_path(&entry.command) else {
        return HandlerRepair::Healthy;
    };
    if exe_exists(&exe) {
        return HandlerRepair::Healthy;
    }
    if !entry.writable || !is_roblox_player_exe(&exe) {
        return HandlerRepair::LeaveDangling(exe);
    }
    match candidates.first() {
        Some(to) => HandlerRepair::Repoint { from: exe, to: to.clone() },
        None => HandlerRepair::NothingInstalled(exe),
    }
}

/// Ordem dos candidatos: a build preferida (a de produção já resolvida), depois
/// as instaladas da mais nova para a mais velha, sem repetir.
fn order_handler_candidates(preferred: Option<PathBuf>, mut found: Vec<(PathBuf, SystemTime)>) -> Vec<PathBuf> {
    found.sort_by(|a, b| b.1.cmp(&a.1));
    let mut ordered: Vec<PathBuf> = Vec::new();
    for exe in preferred.into_iter().chain(found.into_iter().map(|(exe, _)| exe)) {
        if !ordered.iter().any(|seen| handler_path_key(seen) == handler_path_key(&exe)) {
            ordered.push(exe);
        }
    }
    ordered
}

// ── execução (com o registro injetado) ───────────────────────────────────────

/// Reaponta o handler para fora de `to_delete` quando preciso e devolve as
/// pastas que podem ser apagadas. Gravação que falha mantém a pasta. Os
/// candidatos só são procurados quando o handler está numa das pastas.
fn clear_handler_from_with(
    registry: &dyn HandlerRegistry,
    to_delete: &[PathBuf],
    candidates: &dyn Fn() -> Vec<PathBuf>,
) -> Vec<PathBuf> {
    let entries = registry.entries();
    let touches = entries.iter().any(|entry| {
        handler_exe_path(&entry.command).is_some_and(|exe| to_delete.iter().any(|f| handler_path_is_inside(&exe, f)))
    });
    if !touches {
        return to_delete.to_vec();
    }
    let plan = plan_handler_before_delete(&entries, to_delete, &candidates());
    let mut keep = plan.keep;
    for (key, new_exe) in &plan.repoint {
        let entry = entries.iter().find(|e| e.key == *key);
        let written = entry
            .and_then(|e| handler_command_with_exe(&e.command, new_exe))
            .is_some_and(|command| registry.write(key, &command));
        let old_exe = entry.and_then(|e| handler_exe_path(&e.command));
        if written {
            eprintln!(
                "Roblox protocol handler moved to {} before removing the build it pointed to",
                new_exe.display()
            );
        } else if let Some(folder) = old_exe.and_then(|old| to_delete.iter().find(|f| handler_path_is_inside(&old, f))) {
            if !keep.contains(folder) {
                keep.push(folder.clone());
            }
        }
    }
    for folder in &keep {
        eprintln!(
            "Kept Roblox build {}: the Roblox website's Play button opens it and no other installed build could take its place",
            folder.display()
        );
    }
    to_delete
        .iter()
        .filter(|folder| !keep.contains(folder))
        .cloned()
        .collect()
}

/// Apaga uma pasta de build só depois do guarda. `Ok(false)` = ficou (o
/// handler aponta para ela e não há outra build).
fn remove_build_dir_with(
    registry: &dyn HandlerRegistry,
    candidates: &dyn Fn() -> Vec<PathBuf>,
    folder: &std::path::Path,
) -> std::io::Result<bool> {
    let folders = [folder.to_path_buf()];
    if clear_handler_from_with(registry, &folders, candidates).is_empty() {
        return Ok(false);
    }
    std::fs::remove_dir_all(folder)?;
    Ok(true)
}

fn repair_dangling_handler_with(
    registry: &dyn HandlerRegistry,
    exe_exists: &dyn Fn(&std::path::Path) -> bool,
    candidates: &[PathBuf],
) -> Vec<HandlerRepair> {
    let mut outcomes = Vec::new();
    for entry in registry.entries() {
        let outcome = plan_handler_repair(&entry, exe_exists, candidates);
        match &outcome {
            HandlerRepair::Healthy => {}
            HandlerRepair::LeaveDangling(exe) => eprintln!(
                "Roblox protocol handler ({}) points to {}, which no longer exists; left unchanged",
                entry.key,
                exe.display()
            ),
            HandlerRepair::NothingInstalled(exe) => eprintln!(
                "Roblox protocol handler ({}) points to {}, which no longer exists, and no installed Roblox build was found; left unchanged",
                entry.key,
                exe.display()
            ),
            HandlerRepair::Repoint { from, to } => {
                let written = handler_command_with_exe(&entry.command, to)
                    .is_some_and(|command| registry.write(entry.key, &command));
                if written {
                    eprintln!(
                        "Roblox protocol handler ({}) pointed to the missing {}; repaired to {}",
                        entry.key,
                        from.display(),
                        to.display()
                    );
                } else {
                    eprintln!("Could not repair the Roblox protocol handler ({})", entry.key);
                }
            }
        }
        outcomes.push(outcome);
    }
    outcomes
}

// ── o registro e as builds de verdade ────────────────────────────────────────

#[cfg_attr(test, allow(dead_code))]
struct LiveHandlerRegistry;

impl HandlerRegistry for LiveHandlerRegistry {
    fn entries(&self) -> Vec<HandlerEntry> {
        use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
        HANDLER_COMMAND_KEYS
            .iter()
            .filter_map(|key| {
                let user = read_string_value(HKEY_CURRENT_USER as isize, key, "")
                    .filter(|c| !c.trim().is_empty())
                    .map(|command| HandlerEntry { key, command, writable: true });
                user.or_else(|| {
                    read_string_value(HKEY_LOCAL_MACHINE as isize, key, "")
                        .filter(|c| !c.trim().is_empty())
                        .map(|command| HandlerEntry { key, command, writable: false })
                })
            })
            .collect()
    }

    fn write(&self, key: &str, command: &str) -> bool {
        write_hkcu_handler_command(key, command)
    }
}

/// Regrava o valor padrão de uma das duas chaves do handler em HKCU, só se a
/// chave já existe (nunca cria: criar no HKCU passaria por cima do handler da
/// máquina sem o `URL Protocol`).
fn write_hkcu_handler_command(key: &str, command: &str) -> bool {
    use windows_sys::Win32::System::Registry::{RegSetValueExW, HKEY_CURRENT_USER, KEY_SET_VALUE};
    if !HANDLER_COMMAND_KEYS.contains(&key) {
        return false;
    }
    let key_name = encode_wide(key);
    let value = encode_wide(command);
    let mut hkey: HKEY = std::ptr::null_mut();
    // SAFETY: nomes terminados em zero; a chave aberta é fechada no fim.
    unsafe {
        if RegOpenKeyExW(HKEY_CURRENT_USER, key_name.as_ptr(), 0, KEY_SET_VALUE, &mut hkey) != 0 {
            return false;
        }
        let status = RegSetValueExW(
            hkey,
            std::ptr::null(),
            0,
            REG_SZ,
            value.as_ptr() as *const u8,
            (value.len() * 2) as u32,
        );
        RegCloseKey(hkey);
        status == 0
    }
}

/// Exes válidos para o handler: a build de produção já resolvida (ou a gravada)
/// e as de `%LOCALAPPDATA%\Roblox\Versions`, depois as de produção do catálogo
/// do app (`RobloxVersions\LIVE|production\…`), da mais nova para a mais velha.
fn live_handler_candidates() -> Vec<PathBuf> {
    let modified = |dir: &std::path::Path| std::fs::metadata(dir).and_then(|m| m.modified()).ok();
    let preferred = LAST_RESOLVED_BUILD
        .lock()
        .ok()
        .and_then(|build| build.clone())
        .or_else(|| persisted_build_file().and_then(|file| read_persisted_build(&file)))
        .and_then(|version| roblox_versions_dir().map(|dir| dir.join(version)))
        .filter(|dir| build_folder_ready(dir))
        .map(|dir| dir.join(ROBLOX_PLAYER_EXE_NAME));
    let mut found = Vec::new();
    if let Some(dir) = roblox_versions_dir() {
        for version in installed_builds_newest_first(&dir) {
            let build = dir.join(&version);
            if let Some(time) = modified(&build) {
                found.push((build.join(ROBLOX_PLAYER_EXE_NAME), time));
            }
        }
    }
    let mut ordered = order_handler_candidates(preferred, found);
    let mut managed = Vec::new();
    if let Some(root) = crate::data::versions::ram_managed_versions_root() {
        for channel in std::fs::read_dir(&root).into_iter().flatten().flatten() {
            if !channel_is_production(&channel.file_name().to_string_lossy()) {
                continue;
            }
            for build in std::fs::read_dir(channel.path()).into_iter().flatten().flatten() {
                let path = build.path();
                if build_folder_ready(&path) {
                    if let Some(time) = modified(&path) {
                        managed.push((path.join(ROBLOX_PLAYER_EXE_NAME), time));
                    }
                }
            }
        }
    }
    for exe in order_handler_candidates(None, managed) {
        if !ordered.iter().any(|seen| handler_path_key(seen) == handler_path_key(&exe)) {
            ordered.push(exe);
        }
    }
    ordered
}

/// Nos testes nenhum caminho de produção lê ou grava o registro de verdade.
#[cfg(test)]
struct NoHandlerRegistry;

#[cfg(test)]
impl HandlerRegistry for NoHandlerRegistry {
    fn entries(&self) -> Vec<HandlerEntry> {
        Vec::new()
    }
    fn write(&self, _key: &str, _command: &str) -> bool {
        false
    }
}

#[cfg(not(test))]
fn live_handler_registry() -> &'static dyn HandlerRegistry {
    &LiveHandlerRegistry
}

#[cfg(test)]
fn live_handler_registry() -> &'static dyn HandlerRegistry {
    &NoHandlerRegistry
}

/// As pastas de `folders` que podem ser apagadas: reaponta o handler antes
/// quando ele está numa delas. Sem handler numa delas, nem procura candidatos.
pub(crate) fn roblox_builds_safe_to_delete(folders: &[PathBuf]) -> Vec<PathBuf> {
    clear_handler_from_with(live_handler_registry(), folders, &live_handler_candidates)
}

/// O que a prévia do isolamento mostra: as pastas que o handler seguraria
/// ficam de fora (sem gravar nada).
pub(crate) fn roblox_builds_kept_by_handler_preview(folders: &[PathBuf]) -> Vec<PathBuf> {
    let registry = live_handler_registry();
    let entries = registry.entries();
    if entries.is_empty() {
        return Vec::new();
    }
    plan_handler_before_delete(&entries, folders, &live_handler_candidates()).keep
}

/// Apaga uma pasta de build do Roblox passando pelo guarda do handler.
/// `Ok(false)` = a pasta ficou.
pub(crate) fn remove_roblox_build_dir(folder: &std::path::Path) -> std::io::Result<bool> {
    remove_build_dir_with(live_handler_registry(), &live_handler_candidates, folder)
}

/// Ao abrir o app: handler apontando para um exe que sumiu é reapontado para a
/// build válida mais nova; sem nenhuma, fica e vai um aviso no log.
pub fn repair_dangling_protocol_handler() {
    let registry = live_handler_registry();
    let entries = registry.entries();
    let dangling = entries
        .iter()
        .any(|entry| handler_exe_path(&entry.command).is_some_and(|exe| !exe.is_file()));
    if !dangling {
        return;
    }
    let candidates = live_handler_candidates();
    repair_dangling_handler_with(registry, &|exe| exe.is_file(), &candidates);
}

#[cfg(test)]
mod protocol_handler_tests {
    use super::*;
    use std::cell::RefCell;

    /// Registro de mentira: guarda as gravações e, a cada uma, se a pasta
    /// vigiada ainda existia naquele instante.
    struct FakeRegistry {
        entries: RefCell<Vec<HandlerEntry>>,
        writes: RefCell<Vec<(String, String)>>,
        watched: Option<PathBuf>,
        watched_existed_at_write: RefCell<Vec<bool>>,
        fail_writes: bool,
    }

    impl FakeRegistry {
        fn new(entries: Vec<HandlerEntry>) -> Self {
            Self {
                entries: RefCell::new(entries),
                writes: RefCell::new(Vec::new()),
                watched: None,
                watched_existed_at_write: RefCell::new(Vec::new()),
                fail_writes: false,
            }
        }
    }

    impl HandlerRegistry for FakeRegistry {
        fn entries(&self) -> Vec<HandlerEntry> {
            self.entries.borrow().clone()
        }
        fn write(&self, key: &str, command: &str) -> bool {
            if self.fail_writes {
                return false;
            }
            if let Some(dir) = &self.watched {
                self.watched_existed_at_write.borrow_mut().push(dir.exists());
            }
            self.writes.borrow_mut().push((key.to_string(), command.to_string()));
            for entry in self.entries.borrow_mut().iter_mut() {
                if entry.key == key {
                    entry.command = command.to_string();
                }
            }
            true
        }
    }

    struct Scratch(PathBuf);
    impl Scratch {
        fn new(tag: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "ram-handler-{tag}-{}-{}",
                std::process::id(),
                STAGING_SEQUENCE.fetch_add(1, Ordering::Relaxed)
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
        /// Uma build de mentira com o exe (arquivo vazio; nunca é aberto).
        fn build(&self, name: &str) -> PathBuf {
            let dir = self.0.join(name);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join(ROBLOX_PLAYER_EXE_NAME), b"").unwrap();
            dir
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn player_entry(exe: &std::path::Path) -> HandlerEntry {
        HandlerEntry {
            key: HANDLER_COMMAND_KEYS[0],
            command: format!("\"{}\" %1", exe.display()),
            writable: true,
        }
    }

    fn both_entries(exe: &std::path::Path) -> Vec<HandlerEntry> {
        let mut roblox = player_entry(exe);
        roblox.key = HANDLER_COMMAND_KEYS[1];
        vec![player_entry(exe), roblox]
    }

    #[test]
    fn command_parsing_handles_quotes_arguments_and_bare_paths() {
        let quoted = r#""C:\Users\A B\AppData\Local\Roblox\Versions\version-1\RobloxPlayerBeta.exe" %1"#;
        assert_eq!(
            handler_exe_path(quoted),
            Some(PathBuf::from(r"C:\Users\A B\AppData\Local\Roblox\Versions\version-1\RobloxPlayerBeta.exe"))
        );
        let bare = r"C:\R\Versions\version-2\RobloxPlayerBeta.EXE %1 --flag";
        assert_eq!(handler_exe_path(bare), Some(PathBuf::from(r"C:\R\Versions\version-2\RobloxPlayerBeta.EXE")));
        let spaced = r#"   "C:\R\RobloxPlayerBeta.exe"   "%1""#;
        assert_eq!(handler_exe_path(spaced), Some(PathBuf::from(r"C:\R\RobloxPlayerBeta.exe")));
        let bootstrapper = r#""C:\Users\x\AppData\Local\Bloxstrap\Bloxstrap.exe" -player "%1""#;
        assert_eq!(handler_exe_path(bootstrapper), Some(PathBuf::from(r"C:\Users\x\AppData\Local\Bloxstrap\Bloxstrap.exe")));
        for broken in ["", "   ", "\"unterminated", "\"\" %1", "no executable here %1"] {
            assert_eq!(handler_exe_path(broken), None, "{broken:?}");
        }
    }

    #[test]
    fn rewriting_changes_only_the_exe_path() {
        let new_exe = PathBuf::from(r"C:\Users\A B\Roblox\Versions\version-new\RobloxPlayerBeta.exe");
        assert_eq!(
            handler_command_with_exe(r#""C:\old\RobloxPlayerBeta.exe" %1"#, &new_exe).unwrap(),
            r#""C:\Users\A B\Roblox\Versions\version-new\RobloxPlayerBeta.exe" %1"#
        );
        // Sem aspas e com espaço no caminho novo: ganha aspas para não quebrar.
        assert_eq!(
            handler_command_with_exe(r"C:\old\RobloxPlayerBeta.exe %1", &new_exe).unwrap(),
            r#""C:\Users\A B\Roblox\Versions\version-new\RobloxPlayerBeta.exe" %1"#
        );
        assert_eq!(
            handler_command_with_exe(r"C:\old\RobloxPlayerBeta.exe %1", std::path::Path::new(r"C:\n\RobloxPlayerBeta.exe")).unwrap(),
            r"C:\n\RobloxPlayerBeta.exe %1"
        );
        assert_eq!(handler_command_with_exe("garbage", &new_exe), None);
    }

    #[test]
    fn inside_is_by_component_and_ignores_case_and_long_prefix() {
        let folder = std::path::Path::new(r"C:\R\Versions\version-ab");
        assert!(handler_path_is_inside(std::path::Path::new(r"c:\r\versions\VERSION-AB\RobloxPlayerBeta.exe"), folder));
        assert!(handler_path_is_inside(std::path::Path::new(r"\\?\C:\R\Versions\version-ab\RobloxPlayerBeta.exe"), folder));
        assert!(handler_path_is_inside(std::path::Path::new("C:/R/Versions/version-ab/RobloxPlayerBeta.exe"), folder));
        assert!(!handler_path_is_inside(std::path::Path::new(r"C:\R\Versions\version-abc\RobloxPlayerBeta.exe"), folder));
        assert!(!handler_path_is_inside(std::path::Path::new(r"C:\R\Versions\RobloxPlayerBeta.exe"), folder));
    }

    #[test]
    fn the_handler_folder_is_never_deleted_before_the_handler_moves() {
        let scratch = Scratch::new("move");
        let old = scratch.build("version-old");
        let new = scratch.build("version-new");
        let mut registry = FakeRegistry::new(both_entries(&old.join(ROBLOX_PLAYER_EXE_NAME)));
        registry.watched = Some(old.clone());
        let candidates = [old.join(ROBLOX_PLAYER_EXE_NAME), new.join(ROBLOX_PLAYER_EXE_NAME)];

        assert!(remove_build_dir_with(&registry, &|| candidates.to_vec(), &old).unwrap());

        assert!(!old.exists(), "deleted after the handler moved");
        let writes = registry.writes.borrow();
        assert_eq!(writes.len(), 2, "both roblox-player: and roblox: moved");
        for (_, command) in writes.iter() {
            assert_eq!(command, &format!("\"{}\" %1", new.join(ROBLOX_PLAYER_EXE_NAME).display()));
        }
        assert_eq!(*registry.watched_existed_at_write.borrow(), vec![true, true], "the folder still existed at each write");
    }

    #[test]
    fn with_no_other_valid_build_the_handler_folder_is_kept() {
        let scratch = Scratch::new("keep");
        let only = scratch.build("version-only");
        let registry = FakeRegistry::new(both_entries(&only.join(ROBLOX_PLAYER_EXE_NAME)));

        assert!(!remove_build_dir_with(&registry, &|| vec![only.join(ROBLOX_PLAYER_EXE_NAME)], &only).unwrap());
        assert!(!remove_build_dir_with(&registry, &Vec::new, &only).unwrap());

        assert!(only.join(ROBLOX_PLAYER_EXE_NAME).exists());
        assert!(registry.writes.borrow().is_empty());
    }

    #[test]
    fn a_failed_write_keeps_the_folder() {
        let scratch = Scratch::new("fail");
        let old = scratch.build("version-old");
        let new = scratch.build("version-new");
        let mut registry = FakeRegistry::new(vec![player_entry(&old.join(ROBLOX_PLAYER_EXE_NAME))]);
        registry.fail_writes = true;
        assert!(!remove_build_dir_with(&registry, &|| vec![new.join(ROBLOX_PLAYER_EXE_NAME)], &old).unwrap());
        assert!(old.exists());
    }

    #[test]
    fn a_folder_the_handler_does_not_use_is_deleted_without_writes() {
        let scratch = Scratch::new("other");
        let used = scratch.build("version-used");
        let unused = scratch.build("version-unused");
        let registry = FakeRegistry::new(both_entries(&used.join(ROBLOX_PLAYER_EXE_NAME)));
        assert!(remove_build_dir_with(&registry, &|| panic!("no candidate lookup when the handler is elsewhere"), &unused).unwrap());
        assert!(!unused.exists());
        assert!(used.exists());
        assert!(registry.writes.borrow().is_empty());
    }

    #[test]
    fn a_batch_never_moves_the_handler_into_another_folder_of_the_same_batch() {
        let a = PathBuf::from(r"C:\R\Versions\version-a");
        let b = PathBuf::from(r"C:\R\Versions\version-b");
        let managed = PathBuf::from(r"C:\L\RobloxVersions\LIVE\version-m\RobloxPlayerBeta.exe");
        let entries = vec![player_entry(&a.join(ROBLOX_PLAYER_EXE_NAME))];
        let batch = [a.clone(), b.clone()];

        let plan = plan_handler_before_delete(&entries, &batch, &[b.join(ROBLOX_PLAYER_EXE_NAME), managed.clone()]);
        assert_eq!(plan, HandlerDeletePlan { repoint: vec![(HANDLER_COMMAND_KEYS[0], managed)], keep: vec![] });

        let plan = plan_handler_before_delete(&entries, &batch, &[b.join(ROBLOX_PLAYER_EXE_NAME)]);
        assert_eq!(plan, HandlerDeletePlan { repoint: vec![], keep: vec![a.clone()] });
        let registry = FakeRegistry::new(entries);
        let only_b = b.join(ROBLOX_PLAYER_EXE_NAME);
        assert_eq!(clear_handler_from_with(&registry, &batch, &|| vec![only_b.clone()]), vec![b]);
    }

    #[test]
    fn a_machine_handler_or_a_bootstrapper_inside_the_folder_keeps_it() {
        let folder = PathBuf::from(r"C:\R\Versions\version-a");
        let candidate = PathBuf::from(r"C:\R\Versions\version-b\RobloxPlayerBeta.exe");
        let mut machine = player_entry(&folder.join(ROBLOX_PLAYER_EXE_NAME));
        machine.writable = false;
        let plan = plan_handler_before_delete(&[machine], &[folder.clone()], &[candidate.clone()]);
        assert_eq!(plan.keep, vec![folder.clone()]);
        let other = HandlerEntry {
            key: HANDLER_COMMAND_KEYS[0],
            command: format!("\"{}\" -player \"%1\"", folder.join("Bloxstrap.exe").display()),
            writable: true,
        };
        let plan = plan_handler_before_delete(&[other], &[folder.clone()], &[candidate]);
        assert_eq!(plan.keep, vec![folder]);
    }

    #[test]
    fn repair_points_a_dangling_handler_to_the_newest_valid_build() {
        let scratch = Scratch::new("repair");
        let older = scratch.build("version-older");
        let newer = scratch.build("version-newer");
        let gone = scratch.0.join("version-2c6fd5e09aaf4cfa").join(ROBLOX_PLAYER_EXE_NAME);
        let now = SystemTime::now();
        let candidates = order_handler_candidates(
            None,
            vec![
                (older.join(ROBLOX_PLAYER_EXE_NAME), now - Duration::from_secs(3600)),
                (newer.join(ROBLOX_PLAYER_EXE_NAME), now),
            ],
        );
        let registry = FakeRegistry::new(both_entries(&gone));

        let outcomes = repair_dangling_handler_with(&registry, &|exe| exe.is_file(), &candidates);

        let to = newer.join(ROBLOX_PLAYER_EXE_NAME);
        assert_eq!(outcomes, vec![
            HandlerRepair::Repoint { from: gone.clone(), to: to.clone() },
            HandlerRepair::Repoint { from: gone, to: to.clone() },
        ]);
        for entry in registry.entries() {
            assert_eq!(entry.command, format!("\"{}\" %1", to.display()));
        }
    }

    #[test]
    fn the_preferred_build_comes_first_and_nothing_repeats() {
        let now = SystemTime::now();
        let a = PathBuf::from(r"C:\R\version-a\RobloxPlayerBeta.exe");
        let b = PathBuf::from(r"C:\R\version-b\RobloxPlayerBeta.exe");
        let ordered = order_handler_candidates(Some(a.clone()), vec![(a.clone(), now - Duration::from_secs(9)), (b.clone(), now)]);
        assert_eq!(ordered, vec![a, b]);
    }

    #[test]
    fn repair_leaves_the_handler_alone_when_nothing_valid_is_installed() {
        let gone = PathBuf::from(r"C:\nowhere-ram-test\version-x\RobloxPlayerBeta.exe");
        let registry = FakeRegistry::new(vec![player_entry(&gone)]);
        let outcomes = repair_dangling_handler_with(&registry, &|exe| exe.is_file(), &[]);
        assert_eq!(outcomes, vec![HandlerRepair::NothingInstalled(gone)]);
        assert!(registry.writes.borrow().is_empty());
    }

    #[test]
    fn repair_never_touches_a_healthy_machine_or_foreign_handler() {
        let scratch = Scratch::new("healthy");
        let live = scratch.build("version-live");
        let candidate = [live.join(ROBLOX_PLAYER_EXE_NAME)];
        let healthy = FakeRegistry::new(vec![player_entry(&live.join(ROBLOX_PLAYER_EXE_NAME))]);
        assert_eq!(repair_dangling_handler_with(&healthy, &|exe| exe.is_file(), &candidate), vec![HandlerRepair::Healthy]);

        let gone = scratch.0.join("version-gone").join(ROBLOX_PLAYER_EXE_NAME);
        let mut machine_entry = player_entry(&gone);
        machine_entry.writable = false;
        let machine = FakeRegistry::new(vec![machine_entry]);
        assert_eq!(
            repair_dangling_handler_with(&machine, &|exe| exe.is_file(), &candidate),
            vec![HandlerRepair::LeaveDangling(gone)]
        );

        let foreign_exe = scratch.0.join("Bloxstrap").join("Bloxstrap.exe");
        let foreign = FakeRegistry::new(vec![HandlerEntry {
            key: HANDLER_COMMAND_KEYS[0],
            command: format!("\"{}\" -player \"%1\"", foreign_exe.display()),
            writable: true,
        }]);
        assert_eq!(
            repair_dangling_handler_with(&foreign, &|exe| exe.is_file(), &candidate),
            vec![HandlerRepair::LeaveDangling(foreign_exe)]
        );
        for registry in [&healthy, &machine, &foreign] {
            assert!(registry.writes.borrow().is_empty());
        }
    }

    #[test]
    fn only_the_two_handler_keys_can_be_written() {
        assert!(!write_hkcu_handler_command("Software\\ROBLOX Corporation\\Environments\\roblox-player\\Channel", "x"));
        assert!(!write_hkcu_handler_command("Software\\Classes\\roblox-player", "x"));
    }

    #[test]
    fn tests_never_reach_the_real_registry() {
        assert!(live_handler_registry().entries().is_empty());
        assert!(!live_handler_registry().write(HANDLER_COMMAND_KEYS[0], "x"));
    }
}
