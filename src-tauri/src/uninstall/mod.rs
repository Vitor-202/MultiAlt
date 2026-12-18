//! Desinstalar escolhendo o que apagar (docs/features/uninstall.md).
//!
//! Este arquivo é a parte que **decide e apaga**: o inventário do que o app
//! deixa no PC, o plano de cada escolha ([`uninstall_plan`]) e a remoção com
//! trava ([`execute_plan`]). A tela e o resto da cerimônia (fechar a outra
//! instância, chamar o Windows Installer) ficam em [`app`].
//!
//! Regras que não podem ser quebradas:
//! - **"Manter meus dados" não apaga nada.** O plano dela é vazio.
//! - **Nada fora das pastas do app.** Todo alvo mora dentro de uma raiz que o
//!   app criou; caminho vazio, relativo, com `..`, raiz de disco, a pasta do
//!   usuário (ou uma pasta acima dela), `%LOCALAPPDATA%`/`%APPDATA%`/`%TEMP%`
//!   em si e qualquer coisa que um link (symlink/junção) leve para fora são
//!   recusados ([`check_target`]).
//! - **Link nunca é seguido.** Dentro de uma pasta apagada, um symlink ou
//!   junção sai como link; o que ele aponta fica intacto ([`remove_entry`]).
//! - **Pasta inteira só nas duas que são só do app**: a de dados no lugar
//!   padrão (`%LOCALAPPDATA%\Roblox Account Manager`) e as do Tauri
//!   (`%LOCALAPPDATA%`/`%APPDATA%\<identificador>`). Pasta de dados forçada
//!   (`RAM_DATA_DIR`) ou portátil (a do exe) só perde os arquivos que o app
//!   conhece pelo nome.
//! - **Com `RAM_DATA_DIR`, só a pasta forçada.** É o modo de teste: o perfil,
//!   o registro e as pastas do Tauri da instalação de verdade ficam intactos.
//! - **Nunca o Roblox.** `%LOCALAPPDATA%\Roblox`, as chaves dele no registro,
//!   os arquivos de configuração dele e as builds dele não entram no plano.
//! - Remoção é "o que der": cada alvo tem o seu resultado (apagado, não
//!   existia, falhou com o motivo, recusado), nada entra em pânico.

pub mod app;

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Component, Path, PathBuf};

/// O que a pessoa escolheu apagar. O padrão da tela é [`UninstallChoice::KeepData`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UninstallChoice {
    /// Só o programa sai; dados, contas e caches ficam.
    KeepData,
    /// As contas: o arquivo, a chave, as cópias, os backups (têm as contas
    /// dentro), os exports e os perfis de navegador com o login do Roblox.
    Accounts,
    /// Tudo o que o app deixou no PC.
    Everything,
}

/// O que cada alvo é, para a tela e o relatório.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Item {
    /// `AccountData.json`, a chave e os arquivos ao lado (cópias, temporários,
    /// "lembrar senha", contas não salvas, dados antigos do Nexus).
    AccountFile,
    /// `backups/`: cada zip leva o arquivo de contas e a chave.
    AccountBackups,
    /// `exports/`: exports de contas (com cookie e senha) e do histórico.
    AccountExports,
    /// Perfis do navegador de login e do Webview do roblox.com.
    BrowserProfiles,
    /// Cópia antiga do arquivo de contas ao lado do exe.
    LegacyAccountFile,
    /// A pasta de dados inteira (no lugar padrão).
    DataFolder,
    /// Um arquivo/pasta conhecido numa pasta de dados que não é só do app.
    DataFile,
    /// O que o app guarda da máquina no perfil (builds do Roblox que o app
    /// baixou, catálogo de versões, cópias do isolamento).
    MachineData,
    /// `%LOCALAPPDATA%\<identificador>`: dados do WebView2, navegador baixado,
    /// perfis, Python portátil.
    AppCache,
    /// `%APPDATA%\<identificador>`: posição e tamanho das janelas.
    WindowState,
    /// Pasta do perfil que ficou vazia depois do resto.
    EmptyFolder,
    /// `HKCU\Software\MultiAlt` (a âncora da licença).
    LicenseAnchor,
    /// Entrada "Iniciar com o Windows" (`HKCU\...\Run`).
    Autostart,
}

/// Um alvo do plano.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// `path` dentro de `root`. Com `path == root`, apaga o **conteúdo** da
    /// raiz (menos os nomes de `keep`) e a raiz se ela ficar vazia — só nas
    /// pastas que são do app inteiras ([`Roots::owns_whole`]).
    Path { item: Item, root: PathBuf, path: PathBuf, keep: Vec<String> },
    /// Tira a pasta só se estiver vazia (nunca apaga conteúdo).
    EmptyDir { item: Item, path: PathBuf },
    /// Um valor/chave fixo do registro do usuário.
    Registry { item: Item },
}

impl Target {
    pub fn item(&self) -> Item {
        match self {
            Target::Path { item, .. } | Target::EmptyDir { item, .. } | Target::Registry { item } => *item,
        }
    }

    pub fn path(&self) -> Option<&Path> {
        match self {
            Target::Path { path, .. } | Target::EmptyDir { path, .. } => Some(path),
            Target::Registry { .. } => None,
        }
    }
}

/// Onde o app guarda as coisas nesta máquina (tudo resolvido antes, sem efeito
/// colateral: o plano é puro).
#[derive(Debug, Clone, Default)]
pub struct UninstallPaths {
    /// A pasta de dados em uso.
    pub data_dir: PathBuf,
    /// `RAM_DATA_DIR` decidiu a pasta (modo de teste).
    pub data_dir_forced: bool,
    /// `%LOCALAPPDATA%\Roblox Account Manager`.
    pub profile_root: Option<PathBuf>,
    /// A pasta do exe (instalações antigas guardavam os dados ali).
    pub exe_dir: Option<PathBuf>,
    /// `%LOCALAPPDATA%\<identificador>` (Tauri `app_local_data_dir`).
    pub tauri_local: Option<PathBuf>,
    /// `%APPDATA%\<identificador>` (Tauri `app_config_dir`).
    pub tauri_config: Option<PathBuf>,
    /// Ainda há configurações do Roblox da pessoa para devolver: o diário e as
    /// cópias ficam, senão elas se perdem.
    pub keep_settings_restore: bool,
}

/// As pastas que nunca podem ser apagadas (nem elas, nem uma acima delas) e as
/// que podem conter uma pasta do app apagada inteira.
#[derive(Debug, Clone, Default)]
pub struct Guard {
    /// Pasta do usuário, `%LOCALAPPDATA%`, `%APPDATA%`, `%TEMP%`, Windows,
    /// Arquivos de Programas...
    pub forbidden: Vec<PathBuf>,
    /// Onde uma pasta do app pode morar para ser apagada inteira
    /// (`%LOCALAPPDATA%`, `%APPDATA%`).
    pub whole_parents: Vec<PathBuf>,
    /// Nomes das pastas que são só do app ([`paths::APP_DIR_NAME`] e o
    /// identificador do Tauri).
    pub whole_names: Vec<String>,
}

use crate::data::settings::{DATA_DIRS, DATA_FILES};

/// Arquivos das contas, dentro da pasta de dados. Os do lado do
/// `AccountData.json` saem da lista de limpeza do cofre (`store.rs`,
/// `vault_key.rs`, `rescue.rs`); `RAMUnlock.bin` abre o cofre ("lembrar
/// senha"); `AccountControlData.json` é a lista de contas do antigo Nexus
/// (saiu na 3.3.0; o arquivo fica no disco e só sai aqui, com os dados).
pub const ACCOUNT_FILES: &[&str] = &[
    "AccountData.json",
    "AccountData.key",
    "AccountData.json.bak",
    "AccountData.json.tmp",
    "AccountData.json.rekey.bak",
    "AccountData.key.tmp",
    "AccountData.key.probe",
    "AccountData.unsaved-accounts.txt",
    "AccountData.signup-pending.jsonl",
    // Cópias em rodízio do cofre (RAM+ item B, `save_safety.rs`): cifradas, mas
    // abrem com a mesma senha/chave; "Delete my accounts" tem que levá-las.
    "AccountData.json.1",
    "AccountData.json.2",
    "AccountData.json.3",
    "AccountData.json.4",
    "AccountData.json.5",
    "AccountData.json.copy.tmp",
    "RAMUnlock.bin",
    "AccountControlData.json",
];

/// Pastas com contas dentro: os backups (cada zip leva as contas e a chave) e
/// os exports (contas com cookie e senha, histórico em CSV).
pub const ACCOUNT_DIRS: &[(&str, Item)] = &[("backups", Item::AccountBackups), ("exports", Item::AccountExports)];

/// Perfis de navegador com o login do Roblox, dentro de `%LOCALAPPDATA%\<identificador>`.
/// `RobloxWeb/profiles/<userId>`: o perfil guardado do site de cada conta (aba
/// Webview, cookie incluído, desde 06/12/2026).
pub const BROWSER_PROFILE_DIRS: &[&str] = &["chromium-profiles", "RobloxWeb"];

/// Numa pasta de dados forçada (`RAM_DATA_DIR`), o WebView2 da cópia de teste
/// fica em `<pasta>/webview` (`forced_webview_base`), e os perfis do site
/// dentro dele: saem com as contas.
pub const FORCED_WEBVIEW_DIR: &str = "webview";

/// Cópias antigas das contas ao lado do exe (a migração copia, nunca move).
pub const LEGACY_ACCOUNT_FILES: &[&str] = &["AccountData.json", "AccountData.key", "AccountData.json.bak"];

/// Tudo o que o app grava na pasta de dados além de [`DATA_FILES`],
/// [`DATA_DIRS`], [`ACCOUNT_FILES`] e [`ACCOUNT_DIRS`]. Um teste confere que
/// todo ``get_runtime_data_dir()` seguido de `.join` com um nome literal` do código está aqui
/// (`every_file_the_app_writes_in_the_data_folder_is_known`).
pub const OTHER_DATA_NAMES: &[&str] = &[
    "license.dat",
    "RAMVersions.json",
    "RAMDiscordStats.json.tmp",
    "RAMReconnect.json",
    "RAMReconnect.json.tmp",
    // Última configuração do Auto Rejoin (a que o celular reaproveita).
    "RAMAutoRejoin.json",
    "RAMAutoRejoin.json.tmp",
    "RAMUsage.json",
    "RAMUsage.json.tmp",
    "RAMUpdateInstall.log",
    "FastFlagAllowlist.json",
    "FastFlagAllowlist.json.tmp",
    "ServerRegionCache.json",
    "ClientOverrideLedger.json",
    "edition-switch.attempts",
    "webview.safemode",
    // WebView2 de uma cópia de teste (`RAM_DATA_DIR`): o do app e os perfis do site.
    FORCED_WEBVIEW_DIR,
    "RAMLaunchPresets.json.bak",
    "logs",
    // Relatar um problema: o relatório e o zip dos logs do Roblox (29/11/2026).
    "problem-reports",
    // Modpacks da pessoa (commands/mods.rs, 06/12/2026).
    "Mods",
    SETTINGS_RESTORE_JOURNAL,
    SETTINGS_RESTORE_BACKUP,
];

/// O diário e as cópias das configurações do Roblox da pessoa que o app ainda
/// precisa devolver (`platform/windows/settings_restore.rs`).
pub const SETTINGS_RESTORE_JOURNAL: &str = "RobloxSettingsRestore.json";
pub const SETTINGS_RESTORE_BACKUP: &str = "RobloxSettingsBackup";

/// O que o app guarda da máquina sempre no perfil (mesmo com a pasta de dados
/// em outro lugar): builds do Roblox que **o app** baixou (as do próprio
/// Roblox, em `%LOCALAPPDATA%\Roblox`, nunca), cópias do isolamento, a última
/// build de produção e o catálogo de versões.
pub const MACHINE_NAMES: &[&str] = &["RobloxVersions", "IsolationBackup", "RobloxProductionBuild.txt", "RAMVersions.json"];

impl Guard {
    /// `root` é uma pasta que o app pode apagar inteira?
    pub fn owns_whole(&self, root: &Path) -> bool {
        let (Some(name), Some(parent)) = (root.file_name(), root.parent()) else {
            return false;
        };
        let name = name.to_string_lossy();
        self.whole_names.iter().any(|n| same_text(n, &name))
            && self.whole_parents.iter().any(|p| same_path(p, parent))
    }
}

/// O plano de cada escolha. Puro: só lê `paths` e `guard`.
pub fn uninstall_plan(choice: UninstallChoice, paths: &UninstallPaths, guard: &Guard) -> Vec<Target> {
    let mut plan = Vec::new();
    if choice == UninstallChoice::KeepData {
        return plan;
    }
    let data = &paths.data_dir;
    let local_only = !paths.data_dir_forced;
    let named = |plan: &mut Vec<Target>, item: Item, root: &Path, name: &str| {
        plan.push(Target::Path { item, root: root.to_path_buf(), path: root.join(name), keep: Vec::new() });
    };

    // Contas: nas duas escolhas que apagam.
    for name in ACCOUNT_FILES {
        named(&mut plan, Item::AccountFile, data, name);
    }
    for (name, item) in ACCOUNT_DIRS {
        named(&mut plan, *item, data, name);
    }
    if local_only {
        if let Some(local) = &paths.tauri_local {
            for name in BROWSER_PROFILE_DIRS {
                named(&mut plan, Item::BrowserProfiles, local, name);
            }
        }
        if let Some(exe) = paths.exe_dir.as_ref().filter(|exe| !same_path(exe, data)) {
            for name in LEGACY_ACCOUNT_FILES {
                named(&mut plan, Item::LegacyAccountFile, exe, name);
            }
        }
    } else {
        // Cópia de teste: os logins do Roblox nos navegadores moram dentro da
        // pasta forçada.
        for name in BROWSER_PROFILE_DIRS {
            plan.push(Target::Path {
                item: Item::BrowserProfiles,
                root: data.clone(),
                path: data.join(FORCED_WEBVIEW_DIR).join(name),
                keep: Vec::new(),
            });
        }
    }

    if choice == UninstallChoice::Everything {
        let keep: Vec<String> = if paths.keep_settings_restore {
            vec![SETTINGS_RESTORE_JOURNAL.to_string(), SETTINGS_RESTORE_BACKUP.to_string()]
        } else {
            Vec::new()
        };
        if local_only && guard.owns_whole(data) {
            plan.push(Target::Path { item: Item::DataFolder, root: data.clone(), path: data.clone(), keep });
        } else {
            for name in known_data_names() {
                if !keep.iter().any(|k| same_text(k, name)) {
                    named(&mut plan, Item::DataFile, data, name);
                }
                // As lojas gravam pela cópia `.tmp` e guardam a anterior em `.bak`.
                if DATA_FILES.contains(&name) {
                    for suffix in [".bak", ".tmp"] {
                        named(&mut plan, Item::DataFile, data, &format!("{name}{suffix}"));
                    }
                }
            }
        }
        if local_only {
            if let Some(profile) = paths.profile_root.as_ref().filter(|p| !same_path(p, data)) {
                for name in MACHINE_NAMES {
                    named(&mut plan, Item::MachineData, profile, name);
                }
                plan.push(Target::EmptyDir { item: Item::EmptyFolder, path: profile.clone() });
            }
            if let Some(exe) = paths.exe_dir.as_ref().filter(|exe| !same_path(exe, data)) {
                // Só arquivos: pasta com o mesmo nome dentro da pasta do
                // programa pode ser do instalador.
                for name in DATA_FILES.iter().chain(["RAMVersions.json"].iter()) {
                    if !LEGACY_ACCOUNT_FILES.contains(name) {
                        named(&mut plan, Item::LegacyAccountFile, exe, name);
                    }
                }
            }
            for (dir, item) in [(&paths.tauri_local, Item::AppCache), (&paths.tauri_config, Item::WindowState)] {
                if let Some(dir) = dir.as_ref().filter(|d| guard.owns_whole(d)) {
                    plan.push(Target::Path { item, root: dir.clone(), path: dir.clone(), keep: Vec::new() });
                }
            }
            plan.push(Target::Registry { item: Item::LicenseAnchor });
            plan.push(Target::Registry { item: Item::Autostart });
        }
    }
    dedupe(plan)
}

/// Todos os nomes que o app grava na pasta de dados.
pub fn known_data_names() -> Vec<&'static str> {
    let mut names: Vec<&'static str> = Vec::new();
    for name in DATA_FILES
        .iter()
        .chain(DATA_DIRS)
        .chain(ACCOUNT_FILES)
        .chain(ACCOUNT_DIRS.iter().map(|(n, _)| n))
        .chain(OTHER_DATA_NAMES)
        .chain(MACHINE_NAMES)
    {
        if !names.iter().any(|n| same_text(n, name)) {
            names.push(name);
        }
    }
    names
}

/// Tira alvo repetido e o que já está dentro de uma pasta apagada inteira.
fn dedupe(plan: Vec<Target>) -> Vec<Target> {
    let wholes: Vec<PathBuf> = plan
        .iter()
        .filter_map(|t| match t {
            Target::Path { root, path, keep, .. } if root == path && keep.is_empty() => Some(path.clone()),
            _ => None,
        })
        .collect();
    let mut out: Vec<Target> = Vec::new();
    for target in plan {
        let covered = match &target {
            Target::Path { root, path, .. } if root != path => wholes.iter().any(|w| path_is_inside(path, w)),
            _ => false,
        };
        if !covered && !out.contains(&target) {
            out.push(target);
        }
    }
    out
}

// ── comparações (o Windows não diferencia maiúsculas) ───────────────────────

fn same_text(a: &str, b: &str) -> bool {
    if cfg!(windows) {
        a.eq_ignore_ascii_case(b) || a.to_lowercase() == b.to_lowercase()
    } else {
        a == b
    }
}

fn normal_parts(path: &Path) -> Vec<String> {
    path.components()
        .filter_map(|c| match c {
            Component::Prefix(p) => Some(p.as_os_str().to_string_lossy().to_string()),
            Component::Normal(n) => Some(n.to_string_lossy().to_string()),
            _ => None,
        })
        .map(|s| if cfg!(windows) { s.to_lowercase() } else { s })
        .collect()
}

fn same_path(a: &Path, b: &Path) -> bool {
    normal_parts(a) == normal_parts(b)
}

/// `path` é `base` ou fica dentro dela (comparação de texto, sem disco).
fn path_is_inside(path: &Path, base: &Path) -> bool {
    let (p, b) = (normal_parts(path), normal_parts(base));
    p.len() >= b.len() && p[..b.len()] == b[..]
}

// ── a trava ─────────────────────────────────────────────────────────────────

/// Caminho sem `.`/`..`, absoluto e com algo além da raiz do disco.
fn plain_absolute(path: &Path) -> Result<(), String> {
    if path.as_os_str().is_empty() {
        return Err("empty path".into());
    }
    if !path.is_absolute() {
        return Err("relative path".into());
    }
    if path.components().any(|c| matches!(c, Component::ParentDir | Component::CurDir)) {
        return Err("path with . or ..".into());
    }
    if !path.components().any(|c| matches!(c, Component::Normal(_))) {
        return Err("drive root".into());
    }
    Ok(())
}

/// Pasta proibida (ou acima de uma)?
fn hits_forbidden(path: &Path, guard: &Guard) -> bool {
    guard.forbidden.iter().any(|f| path_is_inside(f, path))
}

/// Confere um alvo antes de mexer nele. `Err` = recusado, com o motivo.
pub fn check_target(root: &Path, path: &Path, guard: &Guard) -> Result<(), String> {
    plain_absolute(root)?;
    plain_absolute(path)?;
    if hits_forbidden(root, guard) || hits_forbidden(path, guard) {
        return Err("protected folder".into());
    }
    if !path_is_inside(path, root) {
        return Err("outside the app folder".into());
    }
    if same_path(path, root) && !guard.owns_whole(root) {
        return Err("not a folder of the app".into());
    }
    // No disco: a raiz não pode ser um link, e nada entre a raiz e o alvo
    // pode levar para fora dela.
    if let Ok(root_real) = fs::canonicalize(root) {
        let parent_real = root.parent().and_then(|p| fs::canonicalize(p).ok());
        let expected = parent_real.zip(root.file_name()).map(|(p, n)| p.join(n));
        if expected.is_some_and(|e| !same_path(&e, &root_real)) {
            return Err("the app folder is a link".into());
        }
        let guard_real = Guard {
            forbidden: guard.forbidden.iter().filter_map(|f| fs::canonicalize(f).ok()).collect(),
            ..Guard::default()
        };
        if hits_forbidden(&root_real, &guard_real) {
            return Err("protected folder".into());
        }
        // O próprio alvo pode ser um link (sai como link): confere o pai.
        let probe = match fs::symlink_metadata(path) {
            Ok(meta) if is_link(&meta) => path.parent().map(Path::to_path_buf),
            Ok(_) => Some(path.to_path_buf()),
            Err(_) => None,
        };
        if let Some(probe) = probe {
            match fs::canonicalize(&probe) {
                Ok(real) if path_is_inside(&real, &root_real) => {}
                Ok(_) => return Err("a link leads outside the app folder".into()),
                Err(e) => return Err(format!("could not resolve the path: {e}")),
            }
        }
    }
    Ok(())
}

// ── remoção ─────────────────────────────────────────────────────────────────

/// Symlink, junção ou outro ponto de nova análise: nunca seguido.
fn is_link(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        meta.file_type().is_symlink() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    {
        meta.file_type().is_symlink()
    }
}

fn link_is_dir(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
        meta.file_attributes() & FILE_ATTRIBUTE_DIRECTORY != 0
    }
    #[cfg(not(windows))]
    {
        let _ = meta;
        false
    }
}

/// O que aconteceu com um alvo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Outcome {
    Deleted,
    Missing,
    Failed,
    Refused,
    /// Ficou de propósito (ex.: entrada de outro programa).
    Kept,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TargetReport {
    pub item: Item,
    /// Caminho no disco, ou a chave do registro.
    pub path: String,
    pub outcome: Outcome,
    pub reason: Option<String>,
}

#[derive(Debug, Default)]
struct Removal {
    removed: usize,
    failed: usize,
    first_error: Option<String>,
}

impl Removal {
    fn fail(&mut self, path: &Path, e: std::io::Error) {
        self.failed += 1;
        if self.first_error.is_none() {
            self.first_error = Some(format!("{}: {e}", path.display()));
        }
    }
}

fn remove_file_forced(path: &Path) -> std::io::Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
            // Arquivo somente leitura (o Python portátil tem alguns).
            if let Ok(meta) = fs::symlink_metadata(path) {
                let mut perms = meta.permissions();
                #[allow(clippy::permissions_set_readonly_false)]
                perms.set_readonly(false);
                let _ = fs::set_permissions(path, perms);
            }
            fs::remove_file(path)
        }
        other => other,
    }
}

/// Apaga `path` sem seguir link. `keep`: nomes que ficam no primeiro nível.
fn remove_entry(path: &Path, keep: &[String], out: &mut Removal) {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
        Err(e) => return out.fail(path, e),
    };
    if is_link(&meta) {
        let result = if link_is_dir(&meta) { fs::remove_dir(path) } else { fs::remove_file(path) };
        return match result {
            Ok(()) => out.removed += 1,
            Err(e) => out.fail(path, e),
        };
    }
    if !meta.is_dir() {
        return match remove_file_forced(path) {
            Ok(()) => out.removed += 1,
            Err(e) => out.fail(path, e),
        };
    }
    match fs::read_dir(path) {
        Ok(entries) => {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().to_string();
                if keep.iter().any(|k| same_text(k, &name)) {
                    continue;
                }
                remove_entry(&entry.path(), &[], out);
            }
        }
        Err(e) => return out.fail(path, e),
    }
    let kept_something = !keep.is_empty() && keep.iter().any(|k| path.join(k).exists());
    if !kept_something {
        match fs::remove_dir(path) {
            Ok(()) => out.removed += 1,
            Err(e) => out.fail(path, e),
        }
    }
}

/// Bytes de `path` sem seguir link (o que a tela mostra). Para de contar em
/// `limit` entradas, para não travar numa pasta enorme.
pub fn measure(path: &Path) -> u64 {
    fn walk(path: &Path, budget: &mut usize) -> u64 {
        if *budget == 0 {
            return 0;
        }
        *budget -= 1;
        let Ok(meta) = fs::symlink_metadata(path) else { return 0 };
        if is_link(&meta) {
            return 0;
        }
        if !meta.is_dir() {
            return meta.len();
        }
        let Ok(entries) = fs::read_dir(path) else { return 0 };
        entries.flatten().map(|e| walk(&e.path(), budget)).sum()
    }
    let mut budget = 500_000;
    walk(path, &mut budget)
}

/// Bytes de um alvo (registro = 0; pasta inteira menos o que fica).
pub fn target_size(target: &Target) -> u64 {
    match target {
        Target::Path { root, path, keep, .. } if root == path => match fs::read_dir(path) {
            Ok(entries) => entries
                .flatten()
                .filter(|e| !keep.iter().any(|k| same_text(k, &e.file_name().to_string_lossy())))
                .map(|e| measure(&e.path()))
                .sum(),
            Err(_) => 0,
        },
        Target::Path { path, .. } => measure(path),
        _ => 0,
    }
}

/// Quem cuida dos alvos de registro (o Windows de verdade, ou um dublê).
pub trait RegistryCleaner {
    fn remove(&self, item: Item) -> (Outcome, Option<String>, String);
}

/// Executa o plano: cada alvo conferido e apagado, um resultado por alvo.
pub fn execute_plan(plan: &[Target], guard: &Guard, registry: &dyn RegistryCleaner) -> Vec<TargetReport> {
    plan.iter()
        .map(|target| match target {
            Target::Registry { item } => {
                let (outcome, reason, path) = registry.remove(*item);
                TargetReport { item: *item, path, outcome, reason }
            }
            Target::EmptyDir { item, path } => {
                let report = |outcome, reason| TargetReport { item: *item, path: path.display().to_string(), outcome, reason };
                if let Err(reason) = plain_absolute(path).and_then(|()| {
                    if hits_forbidden(path, guard) { Err("protected folder".to_string()) } else { Ok(()) }
                }) {
                    return report(Outcome::Refused, Some(reason));
                }
                match fs::symlink_metadata(path) {
                    Err(_) => report(Outcome::Missing, None),
                    Ok(meta) if is_link(&meta) || !meta.is_dir() => report(Outcome::Kept, Some("not a folder".into())),
                    Ok(_) => match fs::remove_dir(path) {
                        Ok(()) => report(Outcome::Deleted, None),
                        // Não vazia: fica, é o combinado.
                        Err(_) => report(Outcome::Kept, Some("folder not empty".into())),
                    },
                }
            }
            Target::Path { item, root, path, keep } => {
                let report = |outcome, reason| TargetReport { item: *item, path: path.display().to_string(), outcome, reason };
                if let Err(reason) = check_target(root, path, guard) {
                    return report(Outcome::Refused, Some(reason));
                }
                if fs::symlink_metadata(path).is_err() {
                    return report(Outcome::Missing, None);
                }
                let mut removal = Removal::default();
                remove_entry(path, keep, &mut removal);
                if removal.failed == 0 {
                    report(Outcome::Deleted, None)
                } else {
                    let reason = format!(
                        "{} item(s) could not be removed (in use?): {}",
                        removal.failed,
                        removal.first_error.unwrap_or_default()
                    );
                    report(Outcome::Failed, Some(reason))
                }
            }
        })
        .collect()
}

#[cfg(test)]
mod uninstall_plan_tests {
    use super::*;
    use crate::data::settings::APP_DIR_NAME;
    use std::time::{SystemTime, UNIX_EPOCH};

    const IDENT: &str = "com.luanmacea.roblox-account-manager";

    /// Uma "máquina" de mentira numa pasta temporária: perfil do usuário com
    /// `AppData\Local` e `AppData\Roaming`.
    struct Machine {
        base: PathBuf,
    }

    impl Machine {
        fn new(tag: &str) -> Self {
            let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
            let base = std::env::temp_dir().join(format!("ram-uninstall-{tag}-{}-{nanos}", std::process::id()));
            fs::create_dir_all(base.join("AppData").join("Local")).unwrap();
            fs::create_dir_all(base.join("AppData").join("Roaming")).unwrap();
            Machine { base }
        }
        fn local(&self) -> PathBuf {
            self.base.join("AppData").join("Local")
        }
        fn roaming(&self) -> PathBuf {
            self.base.join("AppData").join("Roaming")
        }
        fn data(&self) -> PathBuf {
            self.local().join(APP_DIR_NAME)
        }
        fn guard(&self) -> Guard {
            Guard {
                forbidden: vec![self.base.clone(), self.local(), self.roaming()],
                whole_parents: vec![self.local(), self.roaming()],
                whole_names: vec![APP_DIR_NAME.to_string(), IDENT.to_string()],
            }
        }
        fn paths(&self) -> UninstallPaths {
            UninstallPaths {
                data_dir: self.data(),
                data_dir_forced: false,
                profile_root: Some(self.data()),
                exe_dir: Some(self.local().join("Programs").join("MultiAlt")),
                tauri_local: Some(self.local().join(IDENT)),
                tauri_config: Some(self.roaming().join(IDENT)),
                keep_settings_restore: false,
            }
        }
        fn write(&self, path: &Path, bytes: &[u8]) {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, bytes).unwrap();
        }
    }

    impl Drop for Machine {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.base);
        }
    }

    struct NoRegistry;
    impl RegistryCleaner for NoRegistry {
        fn remove(&self, item: Item) -> (Outcome, Option<String>, String) {
            (Outcome::Missing, None, format!("{item:?}"))
        }
    }

    fn paths_of(plan: &[Target]) -> Vec<PathBuf> {
        plan.iter().filter_map(|t| t.path().map(Path::to_path_buf)).collect()
    }

    #[test]
    fn keep_data_plans_nothing_and_deletes_nothing() {
        let m = Machine::new("keep");
        m.write(&m.data().join("AccountData.json"), b"[]");
        let plan = uninstall_plan(UninstallChoice::KeepData, &m.paths(), &m.guard());
        assert!(plan.is_empty());
        assert!(execute_plan(&plan, &m.guard(), &NoRegistry).is_empty());
        assert!(m.data().join("AccountData.json").exists());
    }

    #[test]
    fn accounts_takes_the_file_its_key_copies_backups_exports_and_browser_logins() {
        let m = Machine::new("accounts");
        let plan = uninstall_plan(UninstallChoice::Accounts, &m.paths(), &m.guard());
        let paths = paths_of(&plan);
        for name in [
            "AccountData.json", "AccountData.key", "AccountData.json.bak", "RAMUnlock.bin", "backups", "exports",
            "AccountData.json.1", "AccountData.json.5", "AccountData.json.copy.tmp",
        ] {
            assert!(paths.contains(&m.data().join(name)), "{name} missing from the plan");
        }
        assert!(paths.contains(&m.local().join(IDENT).join("chromium-profiles")));
        assert!(paths.contains(&m.local().join(IDENT).join("RobloxWeb")));
        assert!(paths.contains(&m.local().join("Programs").join("MultiAlt").join("AccountData.json")));
        // Nada além das contas: nem as opções, nem a pasta inteira, nem o registro.
        assert!(!paths.contains(&m.data().join("RAMSettings.ini")));
        assert!(!paths.contains(&m.data()));
        assert!(plan.iter().all(|t| !matches!(t, Target::Registry { .. })));
    }

    #[test]
    fn accounts_deletes_the_accounts_and_keeps_the_settings() {
        let m = Machine::new("accounts-run");
        m.write(&m.data().join("AccountData.json"), b"[]");
        m.write(&m.data().join("AccountData.key"), b"k");
        m.write(&m.data().join("backups").join("backup-1.zip"), b"zip");
        m.write(&m.data().join("RAMSettings.ini"), b"[General]");
        m.write(&m.local().join(IDENT).join("chromium-profiles").join("1").join("Cookies"), b"c");
        m.write(&m.local().join(IDENT).join("chromium").join("chrome.exe"), b"exe");
        let plan = uninstall_plan(UninstallChoice::Accounts, &m.paths(), &m.guard());
        let report = execute_plan(&plan, &m.guard(), &NoRegistry);
        assert!(report.iter().all(|r| r.outcome != Outcome::Failed && r.outcome != Outcome::Refused), "{report:#?}");
        assert!(!m.data().join("AccountData.json").exists());
        assert!(!m.data().join("AccountData.key").exists());
        assert!(!m.data().join("backups").exists());
        assert!(!m.local().join(IDENT).join("chromium-profiles").exists());
        assert!(m.data().join("RAMSettings.ini").exists());
        assert!(m.local().join(IDENT).join("chromium").join("chrome.exe").exists());
    }

    #[test]
    fn everything_takes_the_whole_owned_folders_and_the_registry() {
        let m = Machine::new("everything");
        let plan = uninstall_plan(UninstallChoice::Everything, &m.paths(), &m.guard());
        assert!(plan.contains(&Target::Path { item: Item::DataFolder, root: m.data(), path: m.data(), keep: vec![] }));
        let local = m.local().join(IDENT);
        assert!(plan.contains(&Target::Path { item: Item::AppCache, root: local.clone(), path: local, keep: vec![] }));
        let roaming = m.roaming().join(IDENT);
        assert!(plan.contains(&Target::Path { item: Item::WindowState, root: roaming.clone(), path: roaming, keep: vec![] }));
        assert!(plan.contains(&Target::Registry { item: Item::LicenseAnchor }));
        assert!(plan.contains(&Target::Registry { item: Item::Autostart }));
        // O que mora dentro de uma pasta apagada inteira não se repete.
        assert!(!paths_of(&plan).contains(&m.data().join("AccountData.json")));
        assert!(!paths_of(&plan).contains(&m.local().join(IDENT).join("chromium-profiles")));
    }

    #[test]
    fn everything_empties_the_machine() {
        let m = Machine::new("everything-run");
        m.write(&m.data().join("AccountData.json"), b"[]");
        m.write(&m.data().join("logs").join("a.log"), b"l");
        m.write(&m.data().join("some-future-file.json"), b"?");
        m.write(&m.local().join(IDENT).join("EBWebView").join("x"), b"w");
        m.write(&m.roaming().join(IDENT).join(".window-state.json"), b"{}");
        m.write(&m.local().join("Programs").join("MultiAlt").join("RAMSettings.ini"), b"old");
        m.write(&m.local().join("Programs").join("MultiAlt").join("MultiAlt.exe"), b"exe");
        let roblox = m.local().join("Roblox").join("GlobalBasicSettings_13.xml");
        m.write(&roblox, b"<roblox/>");
        let plan = uninstall_plan(UninstallChoice::Everything, &m.paths(), &m.guard());
        let report = execute_plan(&plan, &m.guard(), &NoRegistry);
        assert!(report.iter().all(|r| r.outcome != Outcome::Failed && r.outcome != Outcome::Refused), "{report:#?}");
        assert!(!m.data().exists());
        assert!(!m.local().join(IDENT).exists());
        assert!(!m.roaming().join(IDENT).exists());
        assert!(!m.local().join("Programs").join("MultiAlt").join("RAMSettings.ini").exists());
        // O programa sai pelo Windows Installer, não por aqui; o Roblox nunca.
        assert!(m.local().join("Programs").join("MultiAlt").join("MultiAlt.exe").exists());
        assert!(roblox.exists());
        assert!(m.local().exists() && m.roaming().exists());
    }

    #[test]
    fn a_pending_roblox_settings_restore_survives_everything() {
        let m = Machine::new("restore");
        m.write(&m.data().join(SETTINGS_RESTORE_JOURNAL), b"{}");
        m.write(&m.data().join(SETTINGS_RESTORE_BACKUP).join("a.xml"), b"x");
        m.write(&m.data().join("RAMSettings.ini"), b"x");
        let mut paths = m.paths();
        paths.keep_settings_restore = true;
        let plan = uninstall_plan(UninstallChoice::Everything, &paths, &m.guard());
        execute_plan(&plan, &m.guard(), &NoRegistry);
        assert!(m.data().join(SETTINGS_RESTORE_JOURNAL).exists());
        assert!(m.data().join(SETTINGS_RESTORE_BACKUP).join("a.xml").exists());
        assert!(!m.data().join("RAMSettings.ini").exists());
    }

    /// O perfil guardado do site de cada conta (aba Webview, com o cookie,
    /// desde 06/12/2026) sai nas duas escolhas que apagam.
    #[test]
    fn the_site_profiles_of_every_account_go_with_accounts_and_with_everything() {
        for choice in [UninstallChoice::Accounts, UninstallChoice::Everything] {
            let m = Machine::new("site-profiles");
            let profiles = m.local().join(IDENT).join("RobloxWeb").join("profiles");
            for id in ["1001", "1002"] {
                m.write(&profiles.join(id).join("EBWebView").join("Default").join("Cookies"), b"FAKE");
            }
            m.write(&profiles.join("pending-delete.txt"), b"1003\n");
            let plan = uninstall_plan(choice, &m.paths(), &m.guard());
            let report = execute_plan(&plan, &m.guard(), &NoRegistry);
            assert!(report.iter().all(|r| r.outcome != Outcome::Failed && r.outcome != Outcome::Refused), "{report:#?}");
            assert!(!profiles.join("1001").exists() && !profiles.join("1002").exists(), "{choice:?}");
            assert!(!profiles.exists(), "{choice:?}");
        }
    }

    /// Cópia de teste (`RAM_DATA_DIR`): os perfis do site ficam em
    /// `<pasta>/webview/RobloxWeb` e saem nas duas escolhas; o WebView2 da
    /// própria cópia só sai em "Delete everything".
    #[test]
    fn a_forced_data_folder_loses_its_site_profiles_with_accounts_and_with_everything() {
        for choice in [UninstallChoice::Accounts, UninstallChoice::Everything] {
            let m = Machine::new("forced-site");
            let forced = m.base.join("Desktop").join("test-data");
            let profile = forced.join("webview").join("RobloxWeb").join("profiles").join("1001");
            m.write(&profile.join("EBWebView").join("Default").join("Cookies"), b"FAKE");
            m.write(&forced.join("webview").join("EBWebView").join("x"), b"w");
            let real = m.local().join(IDENT).join("RobloxWeb").join("profiles").join("1001").join("Cookies");
            m.write(&real, b"REAL");
            let mut paths = m.paths();
            paths.data_dir = forced.clone();
            paths.data_dir_forced = true;
            let plan = uninstall_plan(choice, &paths, &m.guard());
            assert!(plan.iter().all(|t| t.path().is_some_and(|p| p.starts_with(&forced))), "{plan:#?}");
            let report = execute_plan(&plan, &m.guard(), &NoRegistry);
            assert!(report.iter().all(|r| r.outcome != Outcome::Failed && r.outcome != Outcome::Refused), "{report:#?}");
            assert!(!profile.exists(), "{choice:?}");
            assert_eq!(forced.join("webview").join("EBWebView").exists(), choice == UninstallChoice::Accounts, "{choice:?}");
            assert!(real.exists(), "the real install is never touched in test mode");
        }
    }

    #[test]
    fn a_forced_data_folder_only_loses_known_names_and_nothing_else_is_touched() {
        let m = Machine::new("forced");
        let forced = m.base.join("Desktop").join("test-data");
        m.write(&forced.join("AccountData.json"), b"[]");
        m.write(&forced.join("RAMSessionHistory.jsonl.bak"), b"old");
        m.write(&forced.join("my-notes.txt"), b"mine");
        m.write(&m.data().join("AccountData.json"), b"real");
        let mut paths = m.paths();
        paths.data_dir = forced.clone();
        paths.data_dir_forced = true;
        let plan = uninstall_plan(UninstallChoice::Everything, &paths, &m.guard());
        assert!(plan.iter().all(|t| t.path().is_some_and(|p| p.starts_with(&forced))), "{plan:#?}");
        execute_plan(&plan, &m.guard(), &NoRegistry);
        assert!(!forced.join("AccountData.json").exists());
        assert!(!forced.join("RAMSessionHistory.jsonl.bak").exists(), "the stores' .bak copies go too");
        assert!(forced.join("my-notes.txt").exists(), "unknown file in a shared folder");
        assert!(m.data().join("AccountData.json").exists(), "the real install is never touched in test mode");
    }

    #[test]
    fn a_portable_data_folder_is_never_deleted_whole() {
        let m = Machine::new("portable");
        let portable = m.base.join("Downloads");
        m.write(&portable.join("MultiAlt.exe"), b"exe");
        m.write(&portable.join("RAMSettings.ini"), b"x");
        m.write(&portable.join("holiday.jpg"), b"photo");
        let mut paths = m.paths();
        paths.data_dir = portable.clone();
        paths.exe_dir = Some(portable.clone());
        let plan = uninstall_plan(UninstallChoice::Everything, &paths, &m.guard());
        execute_plan(&plan, &m.guard(), &NoRegistry);
        assert!(!portable.join("RAMSettings.ini").exists());
        assert!(portable.join("holiday.jpg").exists());
        assert!(portable.join("MultiAlt.exe").exists());
    }

    #[test]
    fn hostile_paths_are_refused() {
        let m = Machine::new("hostile");
        let g = m.guard();
        let data = m.data();
        let cases: Vec<(&str, PathBuf, PathBuf)> = vec![
            ("empty", PathBuf::new(), PathBuf::new()),
            ("relative", PathBuf::from("Roblox Account Manager"), PathBuf::from("Roblox Account Manager/AccountData.json")),
            ("dotdot", data.clone(), data.join("..").join("..")),
            // `.` no meio some sozinho (`Path::components`): não é escape.
            ("dotdot at the end", data.clone(), data.join("logs").join("..")),
            ("drive root", PathBuf::from(if cfg!(windows) { "C:\\" } else { "/" }), PathBuf::from(if cfg!(windows) { "C:\\" } else { "/" })),
            ("user profile", m.base.clone(), m.base.clone()),
            ("above the profile", m.base.parent().unwrap().to_path_buf(), m.base.clone()),
            ("local appdata", m.local(), m.local()),
            ("outside the root", data.clone(), m.local().join("Roblox")),
            ("sibling with the same prefix", data.clone(), m.local().join(format!("{APP_DIR_NAME}2"))),
            ("whole folder not owned", m.base.join("Downloads"), m.base.join("Downloads")),
            ("owned name, wrong parent", m.base.join("Desktop").join(APP_DIR_NAME), m.base.join("Desktop").join(APP_DIR_NAME)),
        ];
        for (name, root, path) in cases {
            assert!(check_target(&root, &path, &g).is_err(), "{name} must be refused");
        }
        assert!(check_target(&data, &data, &g).is_ok());
        assert!(check_target(&data, &data.join("AccountData.json"), &g).is_ok());
    }

    #[test]
    fn a_refused_target_is_reported_and_left_alone() {
        let m = Machine::new("refused-report");
        let victim = m.base.join("Documents").join("taxes.pdf");
        m.write(&victim, b"pdf");
        let plan = vec![Target::Path { item: Item::DataFile, root: m.data(), path: victim.clone(), keep: vec![] }];
        let report = execute_plan(&plan, &m.guard(), &NoRegistry);
        assert_eq!(report[0].outcome, Outcome::Refused);
        assert!(report[0].reason.is_some());
        assert!(victim.exists());
    }

    #[test]
    fn missing_targets_are_reported_as_missing() {
        let m = Machine::new("missing");
        let plan = uninstall_plan(UninstallChoice::Accounts, &m.paths(), &m.guard());
        let report = execute_plan(&plan, &m.guard(), &NoRegistry);
        assert!(!report.is_empty());
        assert!(report.iter().all(|r| r.outcome == Outcome::Missing), "{report:#?}");
    }

    #[test]
    fn a_profile_folder_that_is_not_empty_stays() {
        let m = Machine::new("empty-dir");
        let mut paths = m.paths();
        paths.data_dir = m.base.join("portable");
        m.write(&m.data().join("RobloxVersions").join("v").join("RobloxPlayerBeta.exe"), b"exe");
        m.write(&m.data().join("someone-elses.txt"), b"x");
        let plan = uninstall_plan(UninstallChoice::Everything, &paths, &m.guard());
        let report = execute_plan(&plan, &m.guard(), &NoRegistry);
        assert!(!m.data().join("RobloxVersions").exists());
        assert!(m.data().join("someone-elses.txt").exists());
        assert!(report.iter().any(|r| r.item == Item::EmptyFolder && r.outcome == Outcome::Kept));
    }

    #[test]
    fn the_report_reaches_the_screen_in_camel_case() {
        let report = TargetReport { item: Item::AccountBackups, path: "p".into(), outcome: Outcome::Deleted, reason: None };
        assert_eq!(
            serde_json::to_value(report).unwrap(),
            serde_json::json!({ "item": "accountBackups", "path": "p", "outcome": "deleted", "reason": null })
        );
        assert_eq!(serde_json::to_value(UninstallChoice::KeepData).unwrap(), serde_json::json!("keepData"));
        let choice: UninstallChoice = serde_json::from_value(serde_json::json!("everything")).unwrap();
        assert_eq!(choice, UninstallChoice::Everything);
    }

    #[test]
    fn sizes_skip_links_and_kept_names() {
        let m = Machine::new("size");
        m.write(&m.data().join("a.bin"), &[0u8; 10]);
        m.write(&m.data().join(SETTINGS_RESTORE_JOURNAL), &[0u8; 5]);
        let whole = Target::Path { item: Item::DataFolder, root: m.data(), path: m.data(), keep: vec![SETTINGS_RESTORE_JOURNAL.into()] };
        assert_eq!(target_size(&whole), 10);
        assert_eq!(measure(&m.data()), 15);
    }

    /// Todo arquivo que o código grava na pasta de dados pelo nome tem de
    /// estar no inventário: senão "Apagar tudo" numa pasta que não é só do app
    /// deixaria o arquivo para trás sem ninguém saber.
    #[test]
    fn every_file_the_app_writes_in_the_data_folder_is_known() {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = Vec::new();
        fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
            for entry in fs::read_dir(dir).unwrap().flatten() {
                let p = entry.path();
                if p.is_dir() {
                    walk(&p, out);
                } else if p.extension().is_some_and(|e| e == "rs") {
                    out.push(p);
                }
            }
        }
        walk(&src, &mut files);
        let marker = ["get_runtime_data_dir()", ".join(\""].concat();
        let known = known_data_names();
        let mut unknown = Vec::new();
        for file in files {
            let text = fs::read_to_string(&file).unwrap_or_default();
            let production = text.split("#[cfg(test)]").next().unwrap_or_default();
            for (i, _) in production.match_indices(&marker) {
                let rest = &production[i + marker.len()..];
                let name = &rest[..rest.find('"').unwrap_or(0)];
                if !known.iter().any(|k| same_text(k, name)) {
                    unknown.push(format!("{}: {name}", file.display()));
                }
            }
        }
        assert!(unknown.is_empty(), "add these to OTHER_DATA_NAMES (and docs/features/uninstall.md): {unknown:#?}");
    }

    /// Junção dentro da pasta do app apontando para fora: sai a junção, o que
    /// ela aponta fica. Precisa do `mklink /J` (Windows, sem privilégio).
    #[cfg(windows)]
    #[test]
    fn a_junction_inside_the_folder_is_removed_without_following_it() {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let m = Machine::new("junction");
        let outside = m.base.join("Documents");
        m.write(&outside.join("precious.txt"), b"keep me");
        m.write(&m.data().join("AccountData.json"), b"[]");
        let link = m.data().join("logs");
        let status = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .arg(&link)
            .arg(&outside)
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .unwrap();
        assert!(status.status.success(), "mklink failed: {status:?}");
        let plan = uninstall_plan(UninstallChoice::Everything, &m.paths(), &m.guard());
        let report = execute_plan(&plan, &m.guard(), &NoRegistry);
        assert!(outside.join("precious.txt").exists(), "the junction target was followed: {report:#?}");
        assert!(!m.data().exists(), "{report:#?}");
    }

    /// A própria pasta do app é uma junção para a pasta do usuário: recusada
    /// inteira, nada é apagado.
    #[cfg(windows)]
    #[test]
    fn an_app_folder_that_is_a_junction_is_refused() {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let m = Machine::new("junction-root");
        let elsewhere = m.base.join("Documents");
        m.write(&elsewhere.join("AccountData.json"), b"not the app's");
        let status = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .arg(m.data())
            .arg(&elsewhere)
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .unwrap();
        assert!(status.status.success(), "mklink failed: {status:?}");
        for choice in [UninstallChoice::Accounts, UninstallChoice::Everything] {
            let plan = uninstall_plan(choice, &m.paths(), &m.guard());
            let report = execute_plan(&plan, &m.guard(), &NoRegistry);
            assert!(elsewhere.join("AccountData.json").exists(), "{choice:?}: {report:#?}");
            assert!(report.iter().any(|r| r.outcome == Outcome::Refused));
        }
        let _ = fs::remove_dir(m.data());
    }
}
