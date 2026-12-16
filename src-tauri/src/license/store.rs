
use serde::{Serialize, Deserialize};
use std::path::{PathBuf, Path};

pub const FILE_NAME: &str = "license.dat";
const ENTROPY: &[u8] = b"multialt-license-store-v1";
const TAG_DPAPI: &[u8; 4] = b"MLD1";
const TAG_PLAIN: &[u8; 4] = b"MLP1";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LicenseFile {
    #[serde(default)]
    pub pass: Option<String>,
    #[serde(default)]
    pub last_seen: i64,
    #[serde(default)]
    pub install_id: Option<String>,
    #[serde(default)]
    pub ended: bool,
    #[serde(default)]
    pub data: Option<String>,
    #[serde(default)]
    pub update_required_for: Option<String>,
    #[serde(default)]
    pub blocked: bool,
    #[serde(default)]
    pub had_pass: bool,
    #[serde(default)]
    pub refund_hold: bool,
    #[serde(default)]
    pub keys: Vec<KeyRecord>,
}

#[allow(dead_code)]
pub const MAX_KEYS: usize = 10;

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyRecord {
    pub key: String,
    #[serde(default)]
    pub lid: Option<String>,
    #[serde(default)]
    pub added_at: i64,
    #[serde(default)]
    pub plan: Option<crate::license::Plan>,
    #[serde(default)]
    pub ends_at: Option<i64>,
}

impl std::fmt::Debug for KeyRecord {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KeyRecord")
            .field("key", &KeyRecord::masked_of(&self.key))
            .field("lid", &self.lid)
            .field("added_at", &self.added_at)
            .field("plan", &self.plan)
            .field("ends_at", &self.ends_at)
            .finish()
    }
}

impl KeyRecord {
    pub fn masked_of(key: &str) -> String {
        let head: String = key.chars().take(7).collect();
        format!("{head}…")
    }
    #[allow(dead_code)]
    pub fn masked(&self) -> String {
        Self::masked_of(&self.key)
    }
}

impl LicenseFile {
    pub fn ever_had_key(&self) -> bool {
        self.had_pass || self.pass.is_some() || self.ended || self.blocked
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileRead {
    Missing,
    Read,
    Unreadable,
}

pub fn path_in(dir: &Path) -> PathBuf {
    dir.join(FILE_NAME)
}

const PLAIN_ALLOWED: bool = !cfg!(target_os = "windows");

fn encode(file: &LicenseFile) -> Option<Vec<u8>> {
    let json = serde_json::to_vec(file).ok()?;
    match crate::data::crypto::dpapi_protect(&json, ENTROPY) {
        Some(sealed) => Some([TAG_DPAPI.as_slice(), &sealed].concat()),
        None if PLAIN_ALLOWED => Some([TAG_PLAIN.as_slice(), &json].concat()),
        None => None,
    }
}

fn decode(bytes: &[u8]) -> Option<LicenseFile> {
    if bytes.len() < 4 {
        return None;
    }
    let (tag, body) = bytes.split_at(4);
    let json = if tag == TAG_DPAPI {
        crate::data::crypto::dpapi_unprotect(body, ENTROPY)?
    } else if tag == TAG_PLAIN && PLAIN_ALLOWED {
        body.to_vec()
    } else {
        return None;
    };
    serde_json::from_slice(&json).ok()
}

#[cfg(test)]
pub fn load(dir: &Path) -> LicenseFile {
    load_checked(dir).0
}

pub fn load_checked(dir: &Path) -> (LicenseFile, FileRead) {
    match std::fs::read(path_in(dir)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (LicenseFile::default(), FileRead::Missing),
        Err(_) => (LicenseFile::default(), FileRead::Unreadable),
        Ok(bytes) => match decode(&bytes) {
            Some(file) => (file, FileRead::Read),
            None => (LicenseFile::default(), FileRead::Unreadable),
        },
    }
}

const SAVE_ATTEMPTS: u32 = 6;
const SAVE_PAUSE: std::time::Duration = std::time::Duration::from_millis(200);

pub fn save_retrying(dir: &Path, file: &LicenseFile) -> Result<(), String> {
    let mut last = String::new();
    for attempt in 0..SAVE_ATTEMPTS {
        match save(dir, file) {
            Ok(()) => return Ok(()),
            Err(e) => last = e,
        }
        if attempt + 1 < SAVE_ATTEMPTS {
            std::thread::sleep(SAVE_PAUSE);
        }
    }
    Err(last)
}

pub fn save(dir: &Path, file: &LicenseFile) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let target = path_in(dir);
    let tmp = dir.join(format!("{FILE_NAME}.tmp"));
    let bytes = encode(file).ok_or_else(|| "could not protect the license file".to_string())?;
    std::fs::write(&tmp, bytes).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &target).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        e.to_string()
    })
}

#[cfg(test)]
mod license_store_tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("multialt-license-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn a_saved_file_reads_back_the_same() {
        let dir = temp_dir("roundtrip");
        let file = LicenseFile {
            pass: Some("p.s".into()),
            last_seen: 42,
            install_id: Some("id".into()),
            ended: true,
            data: Some("d.s".into()),
            update_required_for: Some("2.0.0".into()),
            blocked: true,
            had_pass: true,
            refund_hold: true,
            keys: vec![KeyRecord { key: "MA-AAAA-BBBB-CCCC-DDDP".into(), lid: Some("lic".into()), added_at: 7, plan: Some(crate::license::Plan::Week), ends_at: Some(9) }],
        };
        save(&dir, &file).unwrap();
        assert_eq!(load(&dir), file);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_key_is_sealed_with_the_file_and_never_printed() {
        let dir = temp_dir("sealed-key");
        let key = "MA-ZQXW-BBBB-CCCC-DDDP";
        let file = LicenseFile { keys: vec![KeyRecord { key: key.into(), ..Default::default() }], ..Default::default() };
        save(&dir, &file).unwrap();
        let raw = std::fs::read(path_in(&dir)).unwrap();
        if cfg!(target_os = "windows") {
            assert!(!String::from_utf8_lossy(&raw).contains("ZQXW"));
        }
        assert_eq!(load(&dir).keys[0].key, key);
        let shown = format!("{file:?} {:?}", file.keys[0]);
        assert!(!shown.contains("ZQXW-") && !shown.contains("BBBB"), "{shown}");
        assert!(shown.contains("MA-ZQXW…"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_from_before_keys_were_kept_still_reads() {
        let old = br#"{"pass":"p.s","lastSeen":5,"hadPass":true}"#;
        let file: LicenseFile = serde_json::from_slice(old).unwrap();
        assert!(file.keys.is_empty());
        assert_eq!(file.pass.as_deref(), Some("p.s"));
    }

    fn stored(json: &[u8]) -> Vec<u8> {
        match crate::data::crypto::dpapi_protect(json, ENTROPY) {
            Some(sealed) => [TAG_DPAPI.as_slice(), &sealed].concat(),
            None => [TAG_PLAIN.as_slice(), json].concat(),
        }
    }

    #[test]
    fn a_file_from_before_the_ended_mark_still_loads() {
        let json = br#"{"pass":"p.s","lastSeen":7,"installId":null}"#;
        let file = decode(&stored(json)).unwrap();
        assert_eq!(file, LicenseFile { pass: Some("p.s".into()), last_seen: 7, ..Default::default() });
    }

    #[test]
    fn missing_or_corrupt_files_mean_no_license() {
        let dir = temp_dir("corrupt");
        assert_eq!(load(&dir), LicenseFile::default());
        std::fs::create_dir_all(&dir).unwrap();
        for junk in [&b""[..], b"xx", b"MLD1garbage", b"MLP1{not json", b"ZZZZ{}"] {
            std::fs::write(path_in(&dir), junk).unwrap();
            assert_eq!(load(&dir), LicenseFile::default(), "{junk:?}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_read_tells_a_missing_file_from_an_unreadable_one() {
        let dir = temp_dir("checked");
        assert_eq!(load_checked(&dir), (LicenseFile::default(), FileRead::Missing));
        std::fs::create_dir_all(&dir).unwrap();
        for junk in [&b""[..], b"xx", b"MLD1garbage", b"ZZZZ{}"] {
            std::fs::write(path_in(&dir), junk).unwrap();
            assert_eq!(load_checked(&dir), (LicenseFile::default(), FileRead::Unreadable), "{junk:?}");
        }
        let file = LicenseFile { last_seen: 5, install_id: Some("id".into()), ..Default::default() };
        save(&dir, &file).unwrap();
        assert_eq!(load_checked(&dir), (file.clone(), FileRead::Read));
        assert_eq!(load(&dir), file);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_without_a_pass_or_marks_never_had_a_key() {
        assert!(!LicenseFile::default().ever_had_key());
        assert!(!LicenseFile { last_seen: 9, install_id: Some("id".into()), ..Default::default() }.ever_had_key());
        assert!(LicenseFile { had_pass: true, ..Default::default() }.ever_had_key());
        assert!(LicenseFile { ended: true, ..Default::default() }.ever_had_key());
        assert!(LicenseFile { blocked: true, ..Default::default() }.ever_had_key());
        let old = decode(&stored(br#"{"pass":"p.s","lastSeen":7,"installId":null}"#)).unwrap();
        assert!(!old.had_pass);
        assert!(old.ever_had_key(), "a file from before the mark with a pass counts as having had one");
    }
}
