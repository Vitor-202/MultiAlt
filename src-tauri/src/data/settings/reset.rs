
const SETTINGS_RESET_SPEC_JSON: &str = include_str!("reset_keys.json");
const SETTINGS_RESET_BACKUP_SUFFIX: &str = ".before-reset";

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SettingsResetSpec {
    reset: std::collections::BTreeMap<String, Vec<String>>,
    reset_pro_only: std::collections::BTreeMap<String, Vec<String>>,
    kept: std::collections::BTreeMap<String, Vec<String>>,
}

fn settings_reset_spec() -> &'static SettingsResetSpec {
    static SPEC: std::sync::OnceLock<SettingsResetSpec> = std::sync::OnceLock::new();
    SPEC.get_or_init(|| {
        serde_json::from_str(SETTINGS_RESET_SPEC_JSON).expect("reset_keys.json is valid")
    })
}

/// As chaves que o reset alcança nesta edição, em ordem estável.
fn settings_reset_scope(include_pro: bool) -> Vec<(String, String)> {
    let spec = settings_reset_spec();
    let mut out = Vec::new();
    let mut push = |map: &std::collections::BTreeMap<String, Vec<String>>| {
        for (section, keys) in map {
            for key in keys {
                out.push((section.clone(), key.clone()));
            }
        }
    };
    push(&spec.reset);
    if include_pro {
        push(&spec.reset_pro_only);
    }
    out
}

/// Mudanças que só valem depois de reabrir o app (o web server lê porta e
/// permissões ao subir).
fn settings_reset_needs_restart(section: &str, key: &str) -> bool {
    section == "WebServer" || (section == "Developer" && key == "EnableWebServer")
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsResetReport {
    /// `Section.Key` de cada chave cujo valor mudou.
    pub changed: Vec<String>,
    pub restart_needed: bool,
}

impl SettingsStore {
    fn reset_backup_path(&self) -> PathBuf {
        let mut name = self
            .file_path
            .file_name()
            .map(|n| n.to_os_string())
            .unwrap_or_else(|| "RAMSettings.ini".into());
        name.push(SETTINGS_RESET_BACKUP_SUFFIX);
        self.file_path.with_file_name(name)
    }

    /// Põe cada chave do escopo no valor que `target` dá (ou a remove) e grava.
    fn apply_reset_values(
        &self,
        include_pro: bool,
        target: impl Fn(&str, &str) -> Option<String>,
    ) -> Result<SettingsResetReport, String> {
        if self.load_failed.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(
                "Settings file could not be read; refusing to overwrite it. Fix or restore RAMSettings.ini and restart.".to_string(),
            );
        }
        let mut ini = self.ini.lock().map_err(|e| e.to_string())?;
        let mut changed = Vec::new();
        let mut restart_needed = false;
        for (section, key) in settings_reset_scope(include_pro) {
            let current = ini
                .get_section(&section)
                .and_then(|s| s.get(&key))
                .map(|v| v.to_string());
            let next = target(&section, &key).filter(|v| !v.trim().is_empty());
            if current == next {
                continue;
            }
            match &next {
                Some(value) => ini.section(&section).set(&key, value, None),
                None => ini.section(&section).remove(&key),
            }
            restart_needed |= settings_reset_needs_restart(&section, &key);
            changed.push(format!("{section}.{key}"));
        }
        if !changed.is_empty() {
            ini.save(&self.file_path)?;
        }
        Ok(SettingsResetReport {
            changed,
            restart_needed,
        })
    }

    /// Settings › Reset to default. Grava a cópia de antes e só então mexe.
    pub fn reset_settings_page(&self, include_pro: bool) -> Result<SettingsResetReport, String> {
        if self.load_failed.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(
                "Settings file could not be read; refusing to overwrite it. Fix or restore RAMSettings.ini and restart.".to_string(),
            );
        }
        {
            let ini = self.ini.lock().map_err(|e| e.to_string())?;
            ini.save(&self.reset_backup_path())
                .map_err(|e| format!("Could not back up the settings before resetting: {e}"))?;
        }
        let mut defaults = IniFile::new();
        // `true`: os marcadores de onboarding não entram no escopo, mas assim
        // o INI de referência é o de quem já usa o app.
        fill_defaults(&mut defaults, true);
        self.apply_reset_values(include_pro, |section, key| {
            defaults
                .get_section(section)
                .and_then(|s| s.get(key))
                .map(|v| v.to_string())
        })
    }

    /// "Undo" do toast: devolve as chaves do escopo ao que estava na cópia.
    pub fn undo_settings_reset(&self, include_pro: bool) -> Result<SettingsResetReport, String> {
        let raw = fs::read_to_string(self.reset_backup_path())
            .map_err(|_| "There is no settings reset to undo.".to_string())?;
        let mut before = IniFile::new();
        before.parse(&raw);
        self.apply_reset_values(include_pro, |section, key| {
            before
                .get_section(section)
                .and_then(|s| s.get(key))
                .map(|v| v.to_string())
        })
    }
}

/// Só com a licença PRO valendo o reset mexe nas chaves do PRO: a build grátis
/// e a PRO com a licença vencida nunca as reescrevem (pagar de novo traz tudo
/// como estava). Sempre falso na build grátis.
fn settings_reset_includes_pro() -> bool {
    crate::license::is_pro_active()
}

#[tauri::command]
pub fn reset_settings_to_default(
    state: tauri::State<'_, SettingsStore>,
) -> Result<SettingsResetReport, String> {
    let report = state.reset_settings_page(settings_reset_includes_pro());
    reapply_secure_dns(&state);
    report
}

#[tauri::command]
pub fn undo_settings_reset(
    state: tauri::State<'_, SettingsStore>,
) -> Result<SettingsResetReport, String> {
    let report = state.undo_settings_reset(settings_reset_includes_pro());
    reapply_secure_dns(&state);
    report
}

/// O reset e o desfazer mexem no INI por fora do `update_setting`: o DNS seguro
/// segue o que ficou gravado.
fn reapply_secure_dns(state: &SettingsStore) {
    let value = state
        .get(crate::api::secure_dns::SETTING_SECTION, crate::api::secure_dns::SETTING_KEY)
        .ok()
        .flatten()
        .unwrap_or_default();
    crate::api::secure_dns::apply_setting(&value);
}

#[cfg(test)]
mod settings_reset_tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct TestStore {
        store: SettingsStore,
    }

    impl Drop for TestStore {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.store.file_path);
            let _ = fs::remove_file(self.store.reset_backup_path());
        }
    }

    impl std::ops::Deref for TestStore {
        type Target = SettingsStore;
        fn deref(&self) -> &SettingsStore {
            &self.store
        }
    }

    fn store_with(name: &str, contents: &str) -> TestStore {
        let nanos = match SystemTime::now().duration_since(UNIX_EPOCH) { Ok(d) => d.as_nanos(), Err(_) => 0 };
        let path = std::env::temp_dir().join(format!("ram-settings-reset-{name}-{nanos}.ini"));
        fs::write(&path, contents).expect("seed ini");
        TestStore {
            store: SettingsStore::new(path),
        }
    }

    /// Um INI de quem mexeu em tudo: página Settings, chaves protegidas, PRO e
    /// coisas de outras páginas.
    const CUSTOMIZED: &str = "[General]\n\
        AccountJoinDelay=30\n\
        EnableMultiRbx=false\n\
        InterfaceScale=150\n\
        HiddenNameLetters=3\n\
        StartOnPCStartup=true\n\
        Language=pt\n\
        LockOnInactivity=true\n\
        LockAfterMinutes=7\n\
        UpdaterReleaseChannel=stable\n\
        UpdaterFeatureChannel=nexus-ws\n\
        UpdaterFeatureChannelChosen=true\n\
        AutoReconnect=true\n\
        EncryptionMethod=password\n\
        AccountListView=grid\n\
        GroupOrder=[\"a\",\"b\"]\n\
        UnlockFPS=true\n\
        MaxFPSValue=240\n\
        GridAutoFit=true\n\
        BottingBotClientWindowWidth=640\n\
        [Developer]\n\
        EnableWebServer=true\n\
        [WebServer]\n\
        WebServerPort=9000\n\
        Password=hunter2\n\
        [Isolation]\n\
        Mode=Full\n\
        SpoofMachineGuid=true\n\
        SpoofMacAddress=true\n\
        TargetAdapter=0007\n\
        BackupMachineGuid=1111-2222\n\
        BackupNetworkAddress=AABBCC\n\
        BackupAdapterId=0007\n\
        [Optimization]\n\
        NormalFastFlagsJson={\"FFlagX\":true}\n\
        MemoryLimit=4096\n\
        FollowFocus=true\n\
        [Webhook]\n\
        Url=https://discord.com/api/webhooks/1/abc\n\
        Enabled=true\n\
        [Afk]\n\
        ShakeToStop=true\n\
        Key=F\n";

    fn get(store: &SettingsStore, section: &str, key: &str) -> Option<String> {
        store.get(section, key).unwrap()
    }

    #[test]
    fn the_spec_lists_never_overlap_and_protect_the_secrets() {
        let spec = settings_reset_spec();
        let mut seen = std::collections::HashSet::new();
        for map in [&spec.reset, &spec.reset_pro_only, &spec.kept] {
            for (section, keys) in map {
                for key in keys {
                    assert!(seen.insert(format!("{section}.{key}")), "{section}.{key} listed twice");
                }
            }
        }
        let scope: std::collections::HashSet<String> = settings_reset_scope(true)
            .into_iter()
            .map(|(s, k)| format!("{s}.{k}"))
            .collect();
        for protected in [
            "General.Language",
            "General.LockOnInactivity",
            "General.LockAfterMinutes",
            "General.UpdaterReleaseChannel",
            "General.UpdaterFeatureChannel",
            "General.UpdaterFeatureChannelChosen",
            "General.EncryptionMethod",
            "General.EncryptionOnboardingState",
            "WebServer.Password",
            "Isolation.SpoofMachineGuid",
            "Isolation.SpoofMacAddress",
            "Isolation.TargetAdapter",
            "Isolation.BackupMachineGuid",
            "Isolation.BackupNetworkAddress",
            "Isolation.BackupAdapterId",
            "Webhook.Url",
        ] {
            assert!(!scope.contains(protected), "{protected} must never be reset");
        }
        for section in ["Webhook", "AccountControl", "Python", "Prompts", "Live", "Recordings"] {
            assert!(
                !scope.iter().any(|k| k.starts_with(&format!("{section}."))),
                "section {section} lives outside the Settings page"
            );
        }
    }

    /// 3.3.0: as chaves antigas da troca de MachineGuid/MAC não têm mais tela nem
    /// padrão; "Reset to default" não pode apagá-las (dado do usuário).
    #[test]
    fn reset_leaves_the_old_identifier_keys_in_the_ini() {
        let store = store_with("full", CUSTOMIZED);
        store.reset_settings_page(true).unwrap();
        for (key, value) in [
            ("SpoofMachineGuid", "true"),
            ("SpoofMacAddress", "true"),
            ("TargetAdapter", "0007"),
            ("BackupMachineGuid", "1111-2222"),
            ("BackupNetworkAddress", "AABBCC"),
            ("BackupAdapterId", "0007"),
        ] {
            assert_eq!(get(&store, "Isolation", key).as_deref(), Some(value), "Isolation.{key}");
        }
    }

    #[test]
    fn reset_puts_the_page_back_to_defaults_and_keeps_protected_and_other_data() {
        let store = store_with("full", CUSTOMIZED);
        let report = store.reset_settings_page(true).unwrap();

        // Voltou ao padrão (valor de instalação nova, ou ausente sem padrão).
        assert_eq!(get(&store, "General", "AccountJoinDelay").as_deref(), Some("8"));
        assert_eq!(get(&store, "General", "EnableMultiRbx").as_deref(), Some("true"));
        assert_eq!(get(&store, "General", "StartOnPCStartup").as_deref(), Some("false"));
        assert_eq!(get(&store, "General", "InterfaceScale"), None);
        assert_eq!(get(&store, "General", "HiddenNameLetters"), None);
        assert_eq!(get(&store, "Developer", "EnableWebServer").as_deref(), Some("false"));
        assert_eq!(get(&store, "WebServer", "WebServerPort").as_deref(), Some("7963"));
        assert_eq!(get(&store, "Isolation", "Mode").as_deref(), Some("Off"));
        assert_eq!(get(&store, "Afk", "ShakeToStop").as_deref(), Some("false"));
        assert_eq!(get(&store, "General", "UnlockFPS").as_deref(), Some("false"));
        assert_eq!(get(&store, "General", "MaxFPSValue").as_deref(), Some("120"));
        assert_eq!(get(&store, "General", "GridAutoFit").as_deref(), Some("false"));
        assert_eq!(get(&store, "General", "BottingBotClientWindowWidth").as_deref(), Some("1280"));
        assert_eq!(get(&store, "Optimization", "NormalFastFlagsJson"), None);
        assert_eq!(get(&store, "Optimization", "MemoryLimit"), None);

        // Guardado.
        for (section, key, value) in [
            ("General", "Language", "pt"),
            ("General", "LockOnInactivity", "true"),
            ("General", "LockAfterMinutes", "7"),
            ("General", "UpdaterReleaseChannel", "stable"),
            ("General", "UpdaterFeatureChannel", "nexus-ws"),
            ("General", "UpdaterFeatureChannelChosen", "true"),
            ("General", "AutoReconnect", "true"),
            ("General", "EncryptionMethod", "password"),
            ("General", "AccountListView", "grid"),
            ("General", "GroupOrder", "[\"a\",\"b\"]"),
            ("WebServer", "Password", "hunter2"),
            ("Isolation", "SpoofMachineGuid", "true"),
            ("Isolation", "BackupMachineGuid", "1111-2222"),
            ("Isolation", "BackupNetworkAddress", "AABBCC"),
            ("Webhook", "Url", "https://discord.com/api/webhooks/1/abc"),
            ("Webhook", "Enabled", "true"),
            ("Afk", "Key", "F"),
        ] {
            assert_eq!(get(&store, section, key).as_deref(), Some(value), "{section}.{key}");
        }

        assert!(report.changed.contains(&"General.AccountJoinDelay".to_string()));
        assert!(report.changed.contains(&"General.InterfaceScale".to_string()));
        assert!(!report.changed.contains(&"General.Language".to_string()));
        assert!(report.restart_needed, "web server port changed");

        // Gravou no arquivo, não só na memória.
        let reloaded = SettingsStore::new(store.file_path.clone());
        assert_eq!(reloaded.get_all().unwrap(), store.get_all().unwrap());
    }

    #[test]
    fn the_free_build_leaves_pro_keys_untouched() {
        let store = store_with("free", CUSTOMIZED);
        store.reset_settings_page(false).unwrap();
        assert_eq!(get(&store, "General", "AccountJoinDelay").as_deref(), Some("8"));
        // "Best size for each monitor" é grátis (03/12/2026): volta ao padrão.
        assert_eq!(get(&store, "General", "GridAutoFit").as_deref(), Some("false"));
        for (section, key, value) in [
            ("Optimization", "FollowFocus", "true"),
        ] {
            assert_eq!(get(&store, section, key).as_deref(), Some(value), "{section}.{key}");
        }
        // O teto de memória é grátis desde 05/12/2026: volta ao padrão também.
        assert_eq!(get(&store, "Optimization", "MemoryLimit"), None);
    }

    /// Os perfis de otimização vieram do projeto original e são grátis desde
    /// 14/11/2026: o reset da build grátis os põe no padrão também.
    #[test]
    fn the_free_build_resets_the_optimization_profiles() {
        let store = store_with("free-profiles", CUSTOMIZED);
        store.reset_settings_page(false).unwrap();
        for (section, key, customized) in [
            ("General", "UnlockFPS", "true"),
            ("General", "MaxFPSValue", "240"),
            ("General", "BottingBotClientWindowWidth", "640"),
            ("Optimization", "NormalFastFlagsJson", "{\"FFlagX\":true}"),
        ] {
            assert_ne!(get(&store, section, key).as_deref(), Some(customized), "{section}.{key}");
        }
    }

    #[test]
    fn pro_keys_are_reset_only_while_the_license_is_active() {
        crate::license::set_test_pro(Some(false));
        assert!(!settings_reset_includes_pro());
        crate::license::set_test_pro(None);
        if !false {
            assert!(!settings_reset_includes_pro());
        }
    }

    #[test]
    fn a_backup_is_written_before_resetting_and_undo_restores_every_value() {
        let store = store_with("undo", CUSTOMIZED);
        let before = store.get_all().unwrap();
        store.reset_settings_page(true).unwrap();

        let backup = fs::read_to_string(store.reset_backup_path()).expect("backup written");
        assert!(backup.contains("AccountJoinDelay=30"));
        assert!(backup.contains("InterfaceScale=150"));
        assert_ne!(store.get_all().unwrap(), before);

        let undo = store.undo_settings_reset(true).unwrap();
        assert!(undo.changed.contains(&"General.InterfaceScale".to_string()));
        assert_eq!(store.get_all().unwrap(), before);
        let reloaded = SettingsStore::new(store.file_path.clone());
        assert_eq!(reloaded.get_all().unwrap(), before);
    }

    #[test]
    fn undo_does_not_roll_back_what_other_pages_saved_after_the_reset() {
        let store = store_with("undo-other", CUSTOMIZED);
        store.reset_settings_page(true).unwrap();
        store.set("Webhook", "Enabled", "false").unwrap();
        store.set("General", "AccountListView", "list").unwrap();
        store.undo_settings_reset(true).unwrap();
        assert_eq!(get(&store, "Webhook", "Enabled").as_deref(), Some("false"));
        assert_eq!(get(&store, "General", "AccountListView").as_deref(), Some("list"));
        assert_eq!(get(&store, "General", "AccountJoinDelay").as_deref(), Some("30"));
    }

    #[test]
    fn resetting_an_untouched_install_changes_nothing() {
        let store = store_with("untouched", "");
        let before = store.get_all().unwrap();
        let report = store.reset_settings_page(true).unwrap();
        assert!(report.changed.is_empty(), "{:?}", report.changed);
        assert!(!report.restart_needed);
        assert_eq!(store.get_all().unwrap(), before);
    }

    #[test]
    fn undo_without_a_reset_is_an_error_and_changes_nothing() {
        let store = store_with("no-backup", CUSTOMIZED);
        let before = store.get_all().unwrap();
        assert!(store.undo_settings_reset(true).is_err());
        assert_eq!(store.get_all().unwrap(), before);
    }
}
