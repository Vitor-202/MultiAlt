//! The browser windows the app opened, and what the login window captured.
//!
//! One process per Roblox account (keyed by user id) plus the login window
//! under `LOGIN_KEY`. Every lock here shrugs off poisoning: closing a window or
//! forgetting a captured cookie must still work after an old panic.

use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Child;
use std::sync::{Mutex, MutexGuard, PoisonError};

use tauri::AppHandle;

/// Key of the login window. No Roblox account can have this id.
pub const LOGIN_KEY: i64 = i64::MIN;

fn hold<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Ends a browser process and reaps it.
fn end_process(mut process: Child) {
    let _ = process.kill();
    let _ = process.wait();
}

#[derive(Default)]
pub struct ChromiumManager {
    windows: Mutex<HashMap<i64, Child>>,
    /// `.ROBLOSECURITY` caught by the Browser Login, until the UI collects it.
    captured_cookie: Mutex<Option<String>>,
    /// Password typed in the Browser Login, handed out once.
    captured_password: Mutex<Option<String>>,
    /// How many times the person asked to close the login window (Cancel, or
    /// closing it from the app). A sign-in remembers the count when it starts
    /// and stops when it grows, even if its window was not registered yet.
    login_cancels: std::sync::atomic::AtomicU64,
}

impl ChromiumManager {
    pub fn new() -> Self {
        Self::default()
    }

    /// `<app local data>/chromium-profiles`.
    pub fn profiles_root(app: &AppHandle) -> Result<PathBuf, String> {
        let browser_dir = super::download::chromium_dir(app)?;
        let base = browser_dir
            .parent()
            .ok_or_else(|| "Could not resolve data directory".to_string())?;
        Ok(base.join("chromium-profiles"))
    }

    /// The browser profile of one account.
    pub fn account_profile(app: &AppHandle, user_id: i64) -> Result<PathBuf, String> {
        Ok(Self::profiles_root(app)?.join(user_id.to_string()))
    }

    /// The profile of the login window.
    pub fn login_profile(app: &AppHandle) -> Result<PathBuf, String> {
        Ok(Self::profiles_root(app)?.join("_login"))
    }

    /// Remembers `process` as the window of `key`; an older one is closed.
    pub fn track(&self, key: i64, process: Child) {
        let replaced = hold(&self.windows).insert(key, process);
        if let Some(old) = replaced {
            end_process(old);
        }
    }

    /// Closes the window of `key`, if there is one.
    pub fn kill(&self, key: i64) {
        let removed = hold(&self.windows).remove(&key);
        if let Some(process) = removed {
            end_process(process);
        }
    }

    /// The window of `key` is tracked and still running.
    pub fn is_alive(&self, key: i64) -> bool {
        hold(&self.windows)
            .get_mut(&key)
            .is_some_and(|process| matches!(process.try_wait(), Ok(None)))
    }

    /// Process id of the tracked window (even after it exited, until `kill`).
    pub fn pid_of(&self, key: i64) -> Option<u32> {
        hold(&self.windows).get(&key).map(Child::id)
    }

    /// Closes the login window; what it captured stays.
    pub fn close_login_window(&self) {
        self.kill(LOGIN_KEY);
    }

    /// Closes the login window and forgets the captured cookie and password.
    /// The person asked to stop the sign-in: counted (for a sign-in whose
    /// window is still opening), then the window is closed.
    pub fn cancel_login(&self) {
        self.login_cancels.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.close_login_session();
    }

    /// Taken when a sign-in starts; see `login_cancelled_since`.
    pub fn login_cancel_mark(&self) -> u64 {
        self.login_cancels.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Was the sign-in that took `mark` cancelled since?
    pub fn login_cancelled_since(&self, mark: u64) -> bool {
        self.login_cancel_mark() != mark
    }

    pub fn close_login_session(&self) {
        self.kill(LOGIN_KEY);
        *hold(&self.captured_cookie) = None;
        *hold(&self.captured_password) = None;
    }

    pub fn set_login_cookie(&self, cookie: Option<String>) {
        *hold(&self.captured_cookie) = cookie;
    }

    pub fn login_cookie(&self) -> Option<String> {
        hold(&self.captured_cookie).clone()
    }

    pub fn set_login_password(&self, password: Option<String>) {
        *hold(&self.captured_password) = password;
    }

    /// The captured password, once: the second call gets `None`.
    pub fn take_login_password(&self) -> Option<String> {
        hold(&self.captured_password).take()
    }
}

#[cfg(test)]
mod chromium_manager_lock_tests {
    use super::*;

    #[test]
    fn a_poisoned_lock_still_lets_the_cookie_be_cleared() {
        let manager = std::sync::Arc::new(ChromiumManager::new());
        manager.set_login_cookie(Some("B09-POISON".into()));
        let poisoner = manager.clone();
        let _ = std::thread::spawn(move || {
            let _guard = poisoner.captured_cookie.lock().unwrap();
            panic!("poison the lock");
        })
        .join();
        assert!(manager.captured_cookie.is_poisoned());
        manager.close_login_session();
        assert_eq!(manager.login_cookie(), None);
    }
    /// Auditoria N1 (03/12/2026): o Cancelar que chega antes de o navegador da
    /// próxima conta ser registrado não achava janela para fechar. O pedido
    /// fica contado, e o login que começou antes dele o vê depois do `track`.
    #[test]
    fn a_cancel_is_seen_by_a_sign_in_that_started_before_it() {
        let manager = ChromiumManager::new();
        let mark = manager.login_cancel_mark();
        assert!(!manager.login_cancelled_since(mark));
        // Fechar a sessão por dentro (começo e fim de cada login) não é cancelar.
        manager.close_login_session();
        assert!(!manager.login_cancelled_since(mark));
        manager.cancel_login();
        assert!(manager.login_cancelled_since(mark));
        // Um login que começa depois do Cancelar não herda o pedido.
        assert!(!manager.login_cancelled_since(manager.login_cancel_mark()));
    }
}
