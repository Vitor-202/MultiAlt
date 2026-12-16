pub mod client;
pub mod commands;
pub mod gate;
pub mod machine;
pub mod store;

pub mod trusted_time {
    pub fn observe_response(_response: &reqwest::Response) {}
}

pub mod anchor {
    pub const REGISTRY_KEY: &str = r"Software\MultiAlt\License";
}

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

static KEY_NOTICES: Mutex<Option<serde_json::Value>> = Mutex::new(None);

pub fn key_notices_raw() -> serde_json::Value {
    KEY_NOTICES.lock().unwrap_or_else(|p| p.into_inner()).clone().unwrap_or(serde_json::Value::Null)
}

fn set_key_notices(notices: Option<&serde_json::Value>) {
    *KEY_NOTICES.lock().unwrap_or_else(|p| p.into_inner()) = notices.filter(|v| v.is_array()).cloned();
}

pub const REFRESH_AFTER_SECS: i64 = 60 * 60;

pub const REFRESH_LOOP_SECS: u64 = 10 * 60;

pub const PRO_BUILD: bool = false;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub enum ProFeature {
    Live,
    PythonScripts,
    AccountCreator,
    Recordings,
    DiscordWebhook,
    Groups,
    BackgroundWindows,
    JsEditor,
    BatchActions,
    LaunchPresets,
    VipLinkCheck,
    SessionHistory,
    Backups,
    DropReport,
    Overlay,
    HideFromCapture,
    CustomGradient,
    UsageReport,
    LaunchSettle,
    PhoneRemote,
    AdvancedClientSettings,
    AvatarWardrobe,
    OutfitCodes,
    ExecutionOverlay,
    AutoClickerPro,
    LiveRecording,
}

impl ProFeature {
    pub fn code(self) -> &'static str {
        match self {
            ProFeature::Live => "live",
            ProFeature::PythonScripts => "python_scripts",
            ProFeature::AccountCreator => "account_creator",
            ProFeature::Recordings => "recordings",
            ProFeature::DiscordWebhook => "discord_webhook",
            ProFeature::Groups => "groups",
            ProFeature::BackgroundWindows => "background_windows",
            ProFeature::JsEditor => "js_editor",
            ProFeature::BatchActions => "batch_actions",
            ProFeature::LaunchPresets => "launch_presets",
            ProFeature::VipLinkCheck => "vip_link_check",
            ProFeature::SessionHistory => "session_history",
            ProFeature::Backups => "backups",
            ProFeature::DropReport => "drop_report",
            ProFeature::Overlay => "overlay",
            ProFeature::HideFromCapture => "hide_from_capture",
            ProFeature::CustomGradient => "custom_gradient",
            ProFeature::UsageReport => "usage_report",
            ProFeature::LaunchSettle => "launch_settle",
            ProFeature::PhoneRemote => "phone_remote",
            ProFeature::AdvancedClientSettings => "advanced_client_settings",
            ProFeature::AvatarWardrobe => "avatar_wardrobe",
            ProFeature::OutfitCodes => "outfit_codes",
            ProFeature::ExecutionOverlay => "execution_overlay",
            ProFeature::AutoClickerPro => "auto_clicker_pro",
            ProFeature::LiveRecording => "live_recording",
        }
    }
}

pub const PRO_REQUIRED: &str = "PRO_REQUIRED";

pub fn pro_required_error(feature: ProFeature) -> String {
    format!("{PRO_REQUIRED}:{}", feature.code())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Plan {
    Week,
    Month,
    Lifetime,
}

/// O que a tela mostra do passe guardado. Nesta edição ele só serve para
/// mostrar o estado e pedir o download da outra edição; nada aqui libera função.
#[derive(Debug, Clone, Deserialize)]
struct PassView {
    m: String,
    plan: Plan,
    #[serde(default)]
    lexp: Option<i64>,
    pexp: i64,
    iat: i64,
    nonce: String,
    #[serde(default)]
    beta: bool,
}

fn read_pass(token: &str) -> Option<PassView> {
    let (payload, _) = token.trim().split_once('.')?;
    serde_json::from_slice(&URL_SAFE_NO_PAD.decode(payload).ok()?).ok()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LicenseStatus {
    pub pro_build: bool,
    pub state: &'static str,
    pub reason: Option<&'static str>,
    pub plan: Option<Plan>,
    pub license_expires_at: Option<i64>,
    pub pass_expires_at: Option<i64>,
    pub checked_at: Option<i64>,
    pub refresh_due: bool,
    pub app_unlocked: bool,
    pub beta_tester: bool,
    pub free_mode: bool,
    pub had_key: bool,
    pub preparing: bool,
    /// O servidor confirmou o fim (chave vencida, 13/12/2026): quem renovou usa o botão "Já renovei".
    pub ended_confirmed: bool,
}

fn status_of(file: &store::LicenseFile, machine: &str, now: i64) -> LicenseStatus {
    let mut s = LicenseStatus {
        pro_build: false,
        state: "none",
        reason: None,
        plan: None,
        license_expires_at: None,
        pass_expires_at: None,
        checked_at: None,
        refresh_due: false,
        app_unlocked: true,
        beta_tester: false,
        free_mode: false,
        had_key: file.ever_had_key(),
        preparing: false,
        ended_confirmed: false,
    };
    let Some(token) = file.pass.as_deref() else {
        if file.blocked {
            s.state = "blocked";
        }
        return s;
    };
    let Some(p) = read_pass(token) else {
        s.state = "invalid";
        s.reason = Some("malformed");
        return s;
    };
    s.plan = Some(p.plan);
    s.beta_tester = p.beta;
    s.license_expires_at = p.lexp;
    s.pass_expires_at = Some(p.pexp);
    s.checked_at = Some(p.iat);
    s.state = if p.m != machine {
        s.reason = Some("wrong_machine");
        "invalid"
    } else if file.ended || p.lexp.is_some_and(|end| now >= end) {
        s.ended_confirmed = file.ended;
        "expired"
    } else if file.update_required_for.as_deref() == Some(app_version()) {
        "update_needed"
    } else if now >= p.pexp {
        s.refresh_due = true;
        "refresh_needed"
    } else {
        s.refresh_due = now - p.iat >= REFRESH_AFTER_SECS;
        "active"
    };
    s
}

pub fn now_unix() -> i64 {
    chrono::Utc::now().timestamp()
}

pub fn app_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

pub struct LicenseService {
    dir: PathBuf,
    machine: String,
    api_base: String,
    file: Mutex<store::LicenseFile>,
    network: tokio::sync::Mutex<()>,
}

impl LicenseService {
    pub fn new(dir: PathBuf, api_base: String, hardware_id: Option<String>) -> Self {
        let (mut file, _) = store::load_checked(&dir);
        if file.pass.is_some() {
            file.had_pass = true;
        }
        let machine = match hardware_id {
            Some(id) => id,
            None => {
                if file.install_id.is_none() {
                    file.install_id = Some(client::new_nonce());
                    let _ = store::save(&dir, &file);
                }
                format!("install:{}", file.install_id.clone().unwrap_or_default())
            }
        };
        Self { dir, machine, api_base, file: Mutex::new(file), network: tokio::sync::Mutex::new(()) }
    }

    pub fn status(&self, clock: i64) -> LicenseStatus {
        let file = self.file.lock().unwrap_or_else(|p| p.into_inner());
        status_of(&file, &self.machine, clock)
    }

    fn accept(&self, grant: &client::Grant, nonce: &str) -> Result<LicenseStatus, String> {
        let payload = read_pass(&grant.pass).ok_or_else(|| "malformed".to_string())?;
        if payload.nonce != nonce {
            return Err("nonce_mismatch".into());
        }
        if payload.m != self.machine {
            return Err("wrong_machine".into());
        }
        let mut next = self.file.lock().unwrap_or_else(|p| p.into_inner()).clone();
        next.pass = Some(grant.pass.clone());
        next.had_pass = true;
        next.data = grant.data.clone();
        next.ended = false;
        next.blocked = false;
        next.refund_hold = false;
        next.update_required_for = None;
        next.last_seen = payload.iat;
        let saved = store::save_retrying(&self.dir, &next);
        let mut file = self.file.lock().unwrap_or_else(|p| p.into_inner());
        *file = next;
        if let Err(error) = saved {
            crate::log_msg::record_launch_log(
                None,
                "warn",
                "license",
                &log_msg!("License: saving the renewed pass failed ({{error}}). The app keeps using it and tries to save it again before the next renewal.", error = error),
            );
        }
        set_key_notices(grant.notices.as_ref());
        let mut status = status_of(&file, &self.machine, now_unix());
        status.had_key = true;
        Ok(status)
    }

    pub async fn activate(&self, raw_key: &str) -> Result<LicenseStatus, String> {
        let key = client::normalize_key(raw_key).ok_or_else(|| "invalid_key_format".to_string())?;
        let _guard = self.network.lock().await;
        let nonce = client::new_nonce();
        let grant = client::activate(&self.api_base, &key, &self.machine, app_version(), &nonce)
            .await
            .map_err(|e| e.code())?;
        self.accept(&grant, &nonce)
    }

    pub async fn refresh(&self) -> Result<LicenseStatus, String> {
        let _guard = self.network.lock().await;
        let current = self.file.lock().unwrap_or_else(|p| p.into_inner()).pass.clone();
        let Some(current) = current else {
            return Ok(self.status(now_unix()));
        };
        let nonce = client::new_nonce();
        match client::refresh(&self.api_base, &current, &self.machine, app_version(), &nonce).await {
            Ok(grant) => self.accept(&grant, &nonce),
            Err(e) => Err(e.code()),
        }
    }

    pub fn current_pass(&self) -> Option<String> {
        self.file.lock().unwrap_or_else(|p| p.into_inner()).pass.clone()
    }
}

static SERVICE: OnceLock<LicenseService> = OnceLock::new();

pub fn init() -> &'static LicenseService {
    SERVICE.get_or_init(|| LicenseService::new(license_dir(), client::LICENSE_API_BASE.to_string(), machine::hardware_machine_id()))
}

fn license_dir() -> PathBuf {
    use crate::data::settings::{app_data_root, get_runtime_data_dir, DATA_DIR_ENV};
    let forced = std::env::var_os(DATA_DIR_ENV).is_some_and(|v| !v.is_empty());
    let dir = get_runtime_data_dir();
    if let Some(from) = app_data_root().filter(|root| !forced && *root != dir) {
        let (src, dst) = (from.join(store::FILE_NAME), dir.join(store::FILE_NAME));
        if src.is_file() && !dst.exists() && std::fs::create_dir_all(&dir).is_ok() {
            let _ = std::fs::copy(&src, &dst);
        }
    }
    dir
}

pub fn service() -> Option<&'static LicenseService> {
    SERVICE.get()
}

#[cfg(test)]
pub fn set_test_pro(_active: Option<bool>) {}

pub fn is_pro_active() -> bool {
    false
}

#[cfg_attr(not(test), expect(dead_code))]
pub fn require_pro(feature: ProFeature) -> Result<(), String> {
    Err(pro_required_error(feature))
}

pub fn spawn_refresh_loop() {
    tauri::async_runtime::spawn(async {
        loop {
            if let Some(svc) = service() {
                let st = svc.status(now_unix());
                if svc.current_pass().is_some() && (st.refresh_due || (st.state == "expired" && !st.ended_confirmed) || st.state == "update_needed") {
                    let _ = svc.refresh().await;
                }
            }
            tokio::time::sleep(std::time::Duration::from_secs(REFRESH_LOOP_SECS)).await;
        }
    });
}

#[cfg(test)]
mod free_license_tests {
    use super::*;

    fn token(machine: &str, iat: i64, pexp: i64, lexp: Option<i64>) -> String {
        let body = serde_json::json!({ "v": 1, "lid": "L", "m": machine, "plan": "month", "lexp": lexp, "pexp": pexp, "iat": iat, "minv": "0.0.0", "nonce": "n" });
        format!("{}.sig", URL_SAFE_NO_PAD.encode(body.to_string()))
    }

    fn file_with(pass: Option<String>) -> store::LicenseFile {
        store::LicenseFile { pass, ..Default::default() }
    }

    #[test]
    fn the_state_follows_the_stored_pass_and_never_unlocks_anything() {
        assert_eq!(status_of(&file_with(None), "pc", 100).state, "none");
        let active = status_of(&file_with(Some(token("pc", 100, 1_000, None))), "pc", 200);
        assert_eq!((active.state, active.pro_build, active.app_unlocked), ("active", false, true));
        assert_eq!(status_of(&file_with(Some(token("pc", 100, 1_000, None))), "pc", 1_000).state, "refresh_needed");
        assert_eq!(status_of(&file_with(Some(token("pc", 100, 1_000, Some(150)))), "pc", 200).state, "expired");
        assert_eq!(status_of(&file_with(Some(token("other", 100, 1_000, None))), "pc", 200).state, "invalid");
        assert!(!is_pro_active());
        assert_eq!(require_pro(ProFeature::Backups), Err("PRO_REQUIRED:backups".to_string()));
    }
}
