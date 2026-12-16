// Onde ficam os dados do app e como se chamam os arquivos. Os nomes são
// formato de dado (docs/rebrand-multialt.md): backups, migração e versões
// antigas dependem deles. Spec B13, §8.

pub const APP_DIR_NAME: &str = "Roblox Account Manager";
/// Arquivo ao lado do exe que liga o modo portátil (dados na pasta do exe).
pub const PORTABLE_MARKER: &str = "portable.txt";
/// Variável de ambiente que força a pasta de dados.
pub const DATA_DIR_ENV: &str = "RAM_DATA_DIR";

/// Arquivos de dados, na ordem em que a migração e os backups os tratam.
pub const DATA_FILES: &[&str] = &[
    "AccountData.json",
    "AccountData.key",
    "RAMSettings.ini",
    "RAMTheme.ini",
    "RAMThemePresets.json",
    "RAMScripts.json",
    "RAMAvatars.json",
    // Bloco de notas (página Notes): entra no backup.
    "RAMNotes.json",
    "RAMGameLists.json",
    "RAMLaunchPresets.json",
    "RAMRecordings.json",
    crate::data::session_history::SESSION_HISTORY_FILE_NAME,
    "AccountControlData.json",
    // Soma do resumo do dia no Discord (03/12/2026): restaurar não zera mais o dia.
    "RAMDiscordStats.json",
];

/// Pastas de dados (copiadas inteiras).
pub const DATA_DIRS: &[&str] = &["RAMThemeFonts", "python", "javascript"];

const THEME_FONTS_DIR_NAME: &str = "RAMThemeFonts";

/// A pasta do executável (ou a pasta atual, se não der para saber).
pub fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Esta cópia é a portátil (há `portable.txt` ao lado do exe, então a pasta de dados é a dele)? O atualizador conta
/// isso ao servidor de licenças junto com o motivo do download: duas cópias no mesmo PC, cada
/// uma com o seu `license.dat`, eram lidas como abuso.
pub fn is_portable_copy() -> bool {
    !cfg!(test) && exe_dir().join(PORTABLE_MARKER).exists()
}

fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// A pasta de dados foi forçada por `RAM_DATA_DIR` (não vazia)? Puro.
fn data_dir_forced_by(value: Option<&std::ffi::OsStr>) -> bool {
    value.is_some_and(|v| !v.is_empty())
}

/// Esta cópia roda com a pasta de dados forçada (testes, driver E2E, boot
/// check da release). Aí ela não passa os argumentos para o app já aberto no
/// PC (instância única): roda sozinha, na pasta dela.
pub fn data_dir_is_forced() -> bool {
    data_dir_forced_by(std::env::var_os(DATA_DIR_ENV).as_deref())
}

/// Pasta-base dos perfis do WebView2 quando a pasta de dados é forçada. Puro.
fn forced_webview_base_for(forced: Option<&std::ffi::OsStr>, data_dir: &Path) -> Option<PathBuf> {
    data_dir_forced_by(forced).then(|| data_dir.join("webview"))
}

/// Onde as janelas de uma cópia de teste guardam o perfil do WebView2
/// (localStorage, cache): `<RAM_DATA_DIR>/webview`. `None` no app normal, que
/// segue no perfil padrão. Sem isso, um teste mexia no estado da tela do dono
/// (filtros, abas, tema guardados no localStorage), porque o perfil padrão é
/// o mesmo para todo exe com o mesmo identificador.
pub fn forced_webview_base() -> Option<PathBuf> {
    forced_webview_base_for(std::env::var_os(DATA_DIR_ENV).as_deref(), &get_runtime_data_dir())
}

/// A pasta de dados do perfil do usuário, conforme o sistema.
pub fn app_data_root() -> Option<PathBuf> {
    let base = if cfg!(target_os = "windows") {
        env_path("LOCALAPPDATA")?
    } else if cfg!(target_os = "macos") {
        env_path("HOME")?.join("Library").join("Application Support")
    } else {
        env_path("XDG_DATA_HOME").or_else(|| env_path("HOME").map(|home| home.join(".local").join("share")))?
    };
    Some(base.join(APP_DIR_NAME))
}

/// Quem vence: a variável de ambiente (se não vazia), o modo portátil, o perfil
/// do usuário e, sem nada disso, a pasta do exe.
fn decide_data_dir(env_override: Option<PathBuf>, portable: bool, app_root: Option<PathBuf>, exe_dir: PathBuf) -> PathBuf {
    if let Some(forced) = env_override.filter(|p| !p.as_os_str().is_empty()) {
        return forced;
    }
    if portable {
        return exe_dir;
    }
    app_root.unwrap_or(exe_dir)
}

/// Onde a migração monta a cópia antes de ela ganhar o nome final: ao lado do
/// destino (mesmo disco, então a troca de nome é uma operação só). O que sobra
/// aqui é cópia interrompida, e a próxima migração a apaga e refaz.
fn migration_temp_path(dst: &Path) -> PathBuf {
    let name = dst.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    dst.with_file_name(format!(".{name}.migrating"))
}

fn remove_leftover(path: &Path) {
    if path.is_dir() {
        let _ = fs::remove_dir_all(path);
    } else if path.exists() {
        let _ = fs::remove_file(path);
    }
}

/// Grava no disco antes de trocar o nome: sem isso, uma queda de energia logo
/// depois da troca pode deixar o nome final apontando para conteúdo vazio.
fn copy_and_sync(src: &Path, dst: &Path) -> std::io::Result<()> {
    fs::copy(src, dst)?;
    fs::OpenOptions::new().write(true).open(dst)?.sync_all()
}

fn copy_tree_synced(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_tree_synced(&entry.path(), &target)?;
        } else {
            copy_and_sync(&entry.path(), &target)?;
        }
    }
    Ok(())
}

/// O arquivo só aparece com o nome `dst` depois de copiado por inteiro. Falhou
/// no meio: não fica nem `dst` nem o temporário.
fn copy_file_atomically(src: &Path, dst: &Path) -> std::io::Result<()> {
    let temp = migration_temp_path(dst);
    remove_leftover(&temp);
    let result = copy_and_sync(src, &temp).and_then(|()| fs::rename(&temp, dst));
    if result.is_err() {
        remove_leftover(&temp);
    }
    result
}

/// A pasta inteira é montada no temporário e só então ganha o nome `dst`.
fn copy_dir_atomically(src: &Path, dst: &Path) -> std::io::Result<()> {
    let temp = migration_temp_path(dst);
    remove_leftover(&temp);
    let result = if src.is_dir() {
        copy_tree_synced(src, &temp).and_then(|()| fs::rename(&temp, dst))
    } else {
        Err(std::io::Error::new(std::io::ErrorKind::NotFound, "source folder missing"))
    };
    if result.is_err() {
        remove_leftover(&temp);
    }
    result
}

fn same_place(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    matches!((a.canonicalize(), b.canonicalize()), (Ok(x), Ok(y)) if x == y)
}

/// Copia para `to` o que existe em `from` e ainda não existe em `to`. Nunca
/// sobrescreve nem apaga a origem. Devolve os nomes copiados (arquivos, depois
/// pastas).
///
/// Cada arquivo e cada pasta é montado num temporário ao lado e só ganha o nome
/// final quando está completo (03/12/2026): antes, uma cópia interrompida
/// deixava um `AccountData.json` pela metade com o nome certo, e o "não
/// sobrescreve" o mantinha assim para sempre. Um temporário que sobrou é cópia
/// interrompida: é apagado e a cópia é refeita.
pub fn migrate_data_files(from: &Path, to: &Path) -> Vec<String> {
    if same_place(from, to) || !from.exists() || fs::create_dir_all(to).is_err() {
        return Vec::new();
    }
    let mut copied = Vec::new();
    for name in DATA_FILES {
        let (src, dst) = (from.join(name), to.join(name));
        if src.is_file() && !dst.exists() && copy_file_atomically(&src, &dst).is_ok() {
            copied.push(name.to_string());
        }
    }
    for name in DATA_DIRS {
        let (src, dst) = (from.join(name), to.join(name));
        if src.is_dir() && !dst.exists() && copy_dir_atomically(&src, &dst).is_ok() {
            copied.push(name.to_string());
        }
    }
    copied
}

/// A pasta de dados deste processo: decidida uma vez, criada e completada com
/// o que estava na pasta do exe (instalações antigas guardavam tudo ali).
pub fn get_runtime_data_dir() -> PathBuf {
    static DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    DIR.get_or_init(|| {
        if cfg!(test) {
            // Teste nunca resolve a pasta de verdade, nem com `RAM_DATA_DIR`
            // (um `cargo test` roda com o app do dono aberto): pasta própria do
            // processo no temp, sem migração.
            let dir = std::env::temp_dir().join(format!("ram-test-data-{}", std::process::id()));
            let _ = fs::create_dir_all(&dir);
            return dir;
        }
        let exe = exe_dir();
        let portable = exe.join(PORTABLE_MARKER).exists();
        let dir = decide_data_dir(env_path(DATA_DIR_ENV), portable, app_data_root(), exe.clone());
        let _ = fs::create_dir_all(&dir);
        for name in migrate_data_files(&exe, &dir) {
            eprintln!("[data] migrated {name} from {} to {}", exe.display(), dir.display());
        }
        dir
    })
    .clone()
}

/// A mesma decisão de [`get_runtime_data_dir`], **sem efeito colateral**
/// (não cria a pasta nem migra nada): é o que a desinstalação usa para saber
/// onde estão os dados (docs/features/uninstall.md). Devolve a pasta e se
/// `RAM_DATA_DIR` a decidiu.
pub fn resolve_data_dir_for_uninstall() -> (PathBuf, bool) {
    let forced = env_path(DATA_DIR_ENV);
    let exe = exe_dir();
    let portable = exe.join(PORTABLE_MARKER).exists();
    let was_forced = forced.is_some();
    (decide_data_dir(forced, portable, app_data_root(), exe), was_forced)
}

fn in_data_dir(name: &str) -> PathBuf {
    get_runtime_data_dir().join(name)
}

pub fn get_settings_path() -> PathBuf {
    in_data_dir("RAMSettings.ini")
}

pub fn get_theme_path() -> PathBuf {
    in_data_dir("RAMTheme.ini")
}

pub fn get_theme_presets_path() -> PathBuf {
    in_data_dir("RAMThemePresets.json")
}

pub fn get_scripts_path() -> PathBuf {
    in_data_dir("RAMScripts.json")
}

pub fn get_game_lists_path() -> PathBuf {
    in_data_dir("RAMGameLists.json")
}

pub fn get_launch_presets_path() -> PathBuf {
    in_data_dir("RAMLaunchPresets.json")
}

pub fn get_session_history_path() -> PathBuf {
    in_data_dir(crate::data::session_history::SESSION_HISTORY_FILE_NAME)
}

pub fn get_theme_fonts_dir() -> PathBuf {
    in_data_dir(THEME_FONTS_DIR_NAME)
}

pub fn get_avatars_path() -> PathBuf {
    in_data_dir("RAMAvatars.json")
}

pub fn get_notes_path() -> PathBuf {
    in_data_dir("RAMNotes.json")
}

#[cfg(test)]
mod settings_paths_tests {
    use super::*;

    #[test]
    fn only_a_non_empty_override_forces_the_data_folder() {
        use std::ffi::OsStr;
        assert!(data_dir_forced_by(Some(OsStr::new("C:/tmp/test-data"))));
        assert!(!data_dir_forced_by(Some(OsStr::new(""))), "empty is ignored, like decide_data_dir");
        assert!(!data_dir_forced_by(None));
    }

    #[test]
    fn a_forced_copy_keeps_its_webview_profile_inside_its_data_folder() {
        use std::ffi::OsStr;
        let data = Path::new("C:/tmp/test-data");
        assert_eq!(
            forced_webview_base_for(Some(OsStr::new("C:/tmp/test-data")), data),
            Some(data.join("webview"))
        );
        assert_eq!(forced_webview_base_for(Some(OsStr::new("")), data), None);
        assert_eq!(forced_webview_base_for(None, data), None, "the normal app keeps the default profile");
    }

    #[test]
    fn an_empty_env_override_does_not_count() {
        let exe = PathBuf::from("/opt/app");
        assert_eq!(decide_data_dir(Some(PathBuf::from("")), true, None, exe.clone()), exe);
    }

    #[test]
    fn every_data_dir_is_listed_and_the_font_dir_is_one_of_them() {
        assert!(DATA_DIRS.contains(&THEME_FONTS_DIR_NAME));
        assert_eq!(DATA_FILES.len(), 14);
        assert!(DATA_FILES.contains(&"RAMSessionHistory.jsonl"));
        // A soma do resumo do Discord acompanha backup, restauração e migração.
        assert!(DATA_FILES.contains(&"RAMDiscordStats.json"));
    }

    /// Teste nunca resolve a pasta de dados de verdade (%LOCALAPPDATA%): um
    /// `cargo test` rodando com o app aberto não pode criar, migrar nem gravar
    /// nada em `RAMSettings.ini` e companhia do usuário. Vale com ou sem
    /// `RAM_DATA_DIR` no ambiente.
    #[test]
    fn tests_never_resolve_the_real_data_folder() {
        let dir = get_runtime_data_dir();
        let temp = std::env::temp_dir();
        assert!(dir.starts_with(&temp), "data dir in tests outside the temp folder: {}", dir.display());
        if let Some(real) = app_data_root() {
            assert!(!dir.starts_with(&real), "tests resolved the real data folder: {}", dir.display());
            assert!(!get_settings_path().starts_with(&real));
        }
        assert!(get_settings_path().starts_with(&dir));
    }

    /// Pasta temporária própria de cada teste (apagada no fim pelo chamador).
    fn scratch(tag: &str) -> (PathBuf, PathBuf, PathBuf) {
        let root = std::env::temp_dir().join(format!("ram-migrate-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let (from, to) = (root.join("exe"), root.join("data"));
        fs::create_dir_all(&from).unwrap();
        fs::create_dir_all(&to).unwrap();
        (root, from, to)
    }

    /// Fork (03/12/2026): uma cópia interrompida (app fechado, antivírus, disco
    /// cheio) deixava `AccountData.json` pela metade **com o nome final**, e o
    /// "não sobrescreve quem já existe" a deixava assim para sempre. Agora a
    /// cópia vai para um temporário e só ganha o nome no fim: o que sobrou de uma
    /// cópia interrompida é o temporário, e a próxima abertura refaz.
    #[test]
    fn migration_redoes_a_copy_that_was_interrupted() {
        let (root, from, to) = scratch("interrupted-file");
        fs::write(from.join("AccountData.json"), "the whole vault").unwrap();
        fs::write(migration_temp_path(&to.join("AccountData.json")), "the who").unwrap();

        let copied = migrate_data_files(&from, &to);

        assert_eq!(copied, vec!["AccountData.json".to_string()]);
        assert_eq!(fs::read_to_string(to.join("AccountData.json")).unwrap(), "the whole vault");
        assert!(!migration_temp_path(&to.join("AccountData.json")).exists());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn migration_redoes_a_folder_copy_that_was_interrupted() {
        let (root, from, to) = scratch("interrupted-dir");
        fs::create_dir_all(from.join("python").join("lib")).unwrap();
        fs::write(from.join("python").join("main.py"), "print(1)").unwrap();
        fs::write(from.join("python").join("lib").join("util.py"), "x = 2").unwrap();
        let half = migration_temp_path(&to.join("python"));
        fs::create_dir_all(&half).unwrap();
        fs::write(half.join("main.py"), "pri").unwrap();

        let copied = migrate_data_files(&from, &to);

        assert_eq!(copied, vec!["python".to_string()]);
        assert_eq!(fs::read_to_string(to.join("python").join("main.py")).unwrap(), "print(1)");
        assert_eq!(fs::read_to_string(to.join("python").join("lib").join("util.py")).unwrap(), "x = 2");
        assert!(!half.exists());
        let _ = fs::remove_dir_all(root);
    }

    /// Cópia que falha no meio não deixa nada com o nome final (nem o temporário).
    #[test]
    fn a_failed_copy_leaves_neither_the_file_nor_a_temporary() {
        let (root, from, to) = scratch("failed-copy");
        // Origem que não dá para ler como arquivo: o `fs::copy` falha.
        fs::create_dir_all(from.join("not-a-file")).unwrap();
        let dst = to.join("AccountData.json");

        assert!(copy_file_atomically(&from.join("not-a-file"), &dst).is_err());
        assert!(!dst.exists());
        assert!(!migration_temp_path(&dst).exists());

        assert!(copy_dir_atomically(&from.join("missing-dir"), &to.join("python")).is_err());
        assert!(!to.join("python").exists());
        assert!(!migration_temp_path(&to.join("python")).exists());
        let _ = fs::remove_dir_all(root);
    }

    /// O que já existe no destino continua intocado (a pessoa pode ter mudado).
    #[test]
    fn migration_never_overwrites_what_is_already_there() {
        let (root, from, to) = scratch("keeps-existing");
        fs::write(from.join("RAMSettings.ini"), "old").unwrap();
        fs::write(to.join("RAMSettings.ini"), "mine").unwrap();
        fs::create_dir_all(from.join("javascript")).unwrap();
        fs::write(from.join("javascript").join("a.js"), "old").unwrap();
        fs::create_dir_all(to.join("javascript")).unwrap();

        assert!(migrate_data_files(&from, &to).is_empty());
        assert_eq!(fs::read_to_string(to.join("RAMSettings.ini")).unwrap(), "mine");
        assert!(!to.join("javascript").join("a.js").exists());
        assert!(fs::read_to_string(from.join("RAMSettings.ini")).is_ok(), "the source is never removed");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn migrating_from_a_missing_folder_does_nothing() {
        let nowhere = std::env::temp_dir().join(format!("ram-paths-missing-{}", std::process::id()));
        let target = std::env::temp_dir().join(format!("ram-paths-target-{}", std::process::id()));
        assert!(migrate_data_files(&nowhere, &target).is_empty());
        assert!(!target.exists());
    }
}
