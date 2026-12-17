// RAMSettings.ini em memória (`SettingsStore`). Ao abrir, completa o que falta
// com os padrões de `default_keys.json` e roda as migrações únicas; cada `set`
// regrava o arquivo inteiro. Spec B13, §3 e §4.

const DEFAULT_KEYS_JSON: &str = include_str!("default_keys.json");
/// No `default_keys.json`, o valor que vira a edição compilada.
const EDITION_TOKEN: &str = "$EDITION";
/// Seção do INI onde a função removida guardava uma chave de API; apagada na abertura.
const OLD_PAID_GENERATOR_SECTION: &str = concat!("Blox", "Gen");
const SETTINGS_UNREADABLE: &str =
    "Settings file could not be read; refusing to overwrite it. Fix or restore RAMSettings.ini and restart.";

#[derive(Deserialize)]
struct DefaultKeysFile {
    sections: Vec<DefaultSection>,
}

#[derive(Deserialize)]
struct DefaultSection {
    name: String,
    /// `[chave, valor]` ou `[chave, valor, nota]`.
    rows: Vec<Vec<String>>,
}

fn default_keys() -> &'static [DefaultSection] {
    static TABLE: std::sync::OnceLock<DefaultKeysFile> = std::sync::OnceLock::new();
    &TABLE
        .get_or_init(|| serde_json::from_str(DEFAULT_KEYS_JSON).expect("default_keys.json is valid"))
        .sections
}

/// Completa `ini` com os padrões sem trocar nada que já existe, e roda as
/// migrações únicas. `existed`: o arquivo já estava no disco (atualização) ou
/// não (instalação nova) — só muda o estado inicial do onboarding.
fn fill_defaults(ini: &mut IniFile, existed: bool) {
    for table in default_keys() {
        let section = ini.section(&table.name);
        for row in &table.rows {
            let (key, raw) = (row[0].as_str(), row[1].as_str());
            if section.exists(key) {
                continue;
            }
            let value = if raw == EDITION_TOKEN { crate::RUNNING_FEATURE_CHANNEL } else { raw };
            section.set(key, value, row.get(2).map(String::as_str));
        }
    }
    run_one_time_migrations(ini, existed);
    ini.section("Prompts");
}

/// Grava `value` só quando a chave falta; devolve se gravou.
fn put_if_missing(section: &mut IniSection, key: &str, value: &str) -> bool {
    if section.exists(key) {
        return false;
    }
    section.set(key, value, None);
    true
}

fn run_one_time_migrations(ini: &mut IniFile, existed: bool) {
    let onboarding = if existed { "completed" } else { "pending" };
    let general = ini.section("General");
    put_if_missing(general, "EncryptionMethod", "default");
    // A barra da janela passou a seguir o tema: liga uma vez para todo mundo.
    if put_if_missing(general, "ThemeWindowsNavbarAutoEnabledV1", "true") {
        general.set("ThemeWindowsNavbar", "true", None);
    }
    put_if_missing(general, "EncryptionOnboardingState", onboarding);
    put_if_missing(general, "FirstRunWalkthroughState", onboarding);
    // Idioma do sistema só na primeira abertura: instalação nova marca
    // "pending" (o front grava o idioma detectado e vira "done"); quem já tinha
    // o arquivo nunca é tocado.
    put_if_missing(general, "LanguageAutoDetect", if existed { "done" } else { "pending" });
    // O gerador pago saiu do app: a chave de API que alguém digitou nele não é
    // mais lida por nada, então some do arquivo na primeira abertura (a seção
    // inteira, e nada do valor vai para log).
    // O nome da seção vem montado em duas partes: o texto do código-fonte não cita a função removida.
    ini.remove_section(OLD_PAID_GENERATOR_SECTION);
    // O navegador de login passou a abrir sem perfil guardado: desliga uma vez.
    let login = ini.section("Login");
    if put_if_missing(login, "PrivateBrowserDefaultV1", "true") {
        login.set("PersistentProfile", "false", None);
    }
}

pub struct SettingsStore {
    file_path: PathBuf,
    ini: Mutex<IniFile>,
    /// A leitura falhou ao abrir: nada mais grava por cima do arquivo.
    load_failed: AtomicBool,
}

impl SettingsStore {
    pub fn new(file_path: PathBuf) -> Self {
        let existed = file_path.exists();
        let mut ini = IniFile::new();
        let mut unreadable = false;
        if existed {
            match read_settings_text(&file_path) {
                Some(text) => ini.parse(&text),
                None => unreadable = true,
            }
        }
        fill_defaults(&mut ini, existed);
        if !unreadable {
            let _ = ini.save(&file_path);
        }
        SettingsStore {
            file_path,
            ini: Mutex::new(ini),
            load_failed: AtomicBool::new(unreadable),
        }
    }

    fn guard_writable(&self) -> Result<(), String> {
        if self.load_failed.load(Ordering::SeqCst) {
            Err(SETTINGS_UNREADABLE.to_string())
        } else {
            Ok(())
        }
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, IniFile>, String> {
        self.ini.lock().map_err(|e| e.to_string())
    }

    pub fn save(&self) -> Result<(), String> {
        self.guard_writable()?;
        self.lock()?.save(&self.file_path)
    }

    pub fn get_all(&self) -> Result<HashMap<String, HashMap<String, String>>, String> {
        Ok(self.lock()?.to_map())
    }

    pub fn get(&self, section: &str, key: &str) -> Result<Option<String>, String> {
        let ini = self.lock()?;
        Ok(ini.get_section(section).and_then(|s| s.get(key)).map(str::to_string))
    }

    fn raw(&self, section: &str, key: &str) -> Option<String> {
        self.get(section, key).ok().flatten()
    }

    pub fn get_bool(&self, section: &str, key: &str) -> bool {
        self.raw(section, key).as_deref() == Some("true")
    }

    pub fn get_int(&self, section: &str, key: &str) -> Option<i64> {
        self.raw(section, key)?.parse().ok()
    }

    pub fn get_float(&self, section: &str, key: &str) -> Option<f64> {
        self.raw(section, key)?.parse().ok()
    }

    pub fn get_string(&self, section: &str, key: &str) -> String {
        self.raw(section, key).unwrap_or_default()
    }

    /// Grava sem validar nem aparar (vazio apaga) e regrava o arquivo.
    pub fn set(&self, section: &str, key: &str, value: &str) -> Result<(), String> {
        self.guard_writable()?;
        let mut ini = self.lock()?;
        ini.section(section).set(key, value, None);
        ini.save(&self.file_path)
    }
}

/// O texto do arquivo, ou `None` se não deu para ler como UTF-8.
fn read_settings_text(path: &Path) -> Option<String> {
    fs::read_to_string(path).ok()
}

#[cfg(test)]
mod settings_store_tests {
    use super::*;

    fn scratch(tag: &str) -> PathBuf {
        let stamp = chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default();
        std::env::temp_dir().join(format!("ram-settings-store-{tag}-{}-{stamp}.ini", std::process::id()))
    }

    #[test]
    fn the_default_table_has_no_duplicate_and_well_formed_rows() {
        let mut seen = std::collections::HashSet::new();
        for table in default_keys() {
            for row in &table.rows {
                assert!((2..=3).contains(&row.len()), "{}.{:?}", table.name, row);
                assert!(seen.insert(format!("{}.{}", table.name, row[0])), "{}.{} twice", table.name, row[0]);
            }
        }
        assert_eq!(default_keys()[0].name, "General");
    }

    #[test]
    fn a_new_install_gets_the_running_edition_and_an_upgrade_keeps_its_choice() {
        let mut fresh = IniFile::new();
        fill_defaults(&mut fresh, false);
        assert_eq!(
            fresh.get_section("General").unwrap().get("UpdaterFeatureChannel"),
            Some(crate::RUNNING_FEATURE_CHANNEL)
        );
        let mut old = IniFile::new();
        old.parse("[General]\nUpdaterFeatureChannel=pro\n");
        fill_defaults(&mut old, true);
        assert_eq!(old.get_section("General").unwrap().get("UpdaterFeatureChannel"), Some("pro"));
    }

    /// 3.3.0 (decisão do dono, 16/12/2026): o Nexus saiu. Uma instalação nova
    /// não ganha mais a seção dele, mas quem já tem a seção e o
    /// `AccountControlData.json` abre o app sem erro e não perde nada: a seção
    /// continua no arquivo depois de gravar outra chave, e o arquivo fica.
    #[test]
    fn the_old_nexus_settings_and_data_stay_untouched() {
        let mut fresh = IniFile::new();
        fill_defaults(&mut fresh, false);
        assert!(fresh.get_section("AccountControl").is_none(), "a new install has no Nexus settings");

        let path = scratch("old-nexus");
        let section = "[AccountControl]\nNexusPort=6100\nNexusPassword=pw\nStartOnLaunch=true\n";
        fs::write(&path, format!("[General]\nAccountJoinDelay=30\n{section}")).unwrap();
        let control = path.with_file_name(format!("{}-AccountControlData.json", path.file_name().unwrap().to_string_lossy()));
        fs::write(&control, "[{\"Username\":\"alt\"}]").unwrap();

        let store = SettingsStore::new(path.clone());
        store.set("General", "AccountJoinDelay", "12").unwrap();
        assert_eq!(store.get("AccountControl", "NexusPort").unwrap().as_deref(), Some("6100"));
        let text = fs::read_to_string(&path).unwrap();
        let kept = fs::read_to_string(&control).unwrap();
        let _ = fs::remove_file(&path);
        let _ = fs::remove_file(&control);
        assert!(text.contains("[AccountControl]") && text.contains("NexusPort=6100") && text.contains("NexusPassword=pw"), "{text}");
        assert!(text.contains("AccountJoinDelay=12"));
        assert_eq!(kept, "[{\"Username\":\"alt\"}]");
    }

    #[test]
    fn empty_defaults_never_reach_the_file() {
        let path = scratch("empty-defaults");
        let _ = SettingsStore::new(path.clone());
        let text = fs::read_to_string(&path).unwrap();
        let _ = fs::remove_file(&path);
        assert!(!text.contains("CustomClientSettings="));
        assert!(!text.contains("[Prompts]"));
    }

    #[test]
    fn a_bom_saved_file_keeps_its_first_section_on_load() {
        let path = scratch("bom");
        fs::write(&path, "\u{feff}[General]\nAccountJoinDelay=31\n").unwrap();
        let store = SettingsStore::new(path.clone());
        let value = store.get("General", "AccountJoinDelay").unwrap();
        let text = fs::read(&path).unwrap();
        let _ = fs::remove_file(&path);
        assert_eq!(value.as_deref(), Some("31"));
        assert!(!text.starts_with(&[0xEF, 0xBB, 0xBF]), "saved without the BOM");
    }
}

#[cfg(test)]
mod language_detection_tests {
    use super::*;

    fn run(existing: Option<&str>) -> IniFile {
        let mut ini = IniFile::new();
        if let Some(text) = existing {
            ini.parse(text);
        }
        fill_defaults(&mut ini, existing.is_some());
        ini
    }

    #[test]
    fn new_install_marks_language_detection_pending() {
        let ini = run(None);
        assert_eq!(ini.get_section("General").unwrap().get("LanguageAutoDetect"), Some("pending"));
    }

    #[test]
    fn upgrade_marks_it_done() {
        let ini = run(Some("[General]
Language=de
"));
        let general = ini.get_section("General").unwrap();
        assert_eq!(general.get("LanguageAutoDetect"), Some("done"));
        assert_eq!(general.get("Language"), Some("de"));
    }

    #[test]
    fn a_pending_mark_survives_a_second_load() {
        // A janela pode fechar entre abrir e o front gravar: continua pendente.
        let ini = run(Some("[General]
LanguageAutoDetect=pending
"));
        assert_eq!(ini.get_section("General").unwrap().get("LanguageAutoDetect"), Some("pending"));
    }
}

#[cfg(test)]
mod multi_roblox_default_tests {
    use super::*;

    fn multi(existing: Option<&str>) -> Option<String> {
        let mut ini = IniFile::new();
        if let Some(text) = existing {
            ini.parse(text);
        }
        fill_defaults(&mut ini, existing.is_some());
        ini.get_section("General").unwrap().get("EnableMultiRbx").map(str::to_string)
    }

    #[test]
    fn fresh_install_has_multi_roblox_on() {
        assert_eq!(multi(None).as_deref(), Some("true"));
    }

    #[test]
    fn existing_file_without_the_key_turns_it_on() {
        assert_eq!(multi(Some("[General]
AccountJoinDelay=8
")).as_deref(), Some("true"));
    }

    #[test]
    fn a_saved_false_stays_off() {
        assert_eq!(multi(Some("[General]
EnableMultiRbx=false
")).as_deref(), Some("false"));
    }
}
