// Backend do Windows. Cada arquivo de `windows/` é `include!`-ado aqui, então
// todos dividem este escopo: os `use` abaixo valem para eles (quem precisa de
// algo só seu importa no próprio arquivo).

// ── std e crates ─────────────────────────────────────────────────────────────
use serde::Serialize;
use std::collections::HashMap;
use std::{ffi::OsStr, os::windows::ffi::OsStrExt};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    LazyLock, Mutex,
};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

// ── Win32 ────────────────────────────────────────────────────────────────────
use windows_sys::Win32::Foundation::{
    CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE, HWND, POINT, RECT,
    INVALID_HANDLE_VALUE, WAIT_ABANDONED_0, WAIT_OBJECT_0,
};
use windows_sys::Win32::Storage::FileSystem::{CreateFileW, FILE_ATTRIBUTE_NORMAL, OPEN_EXISTING};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CLASSES_ROOT, KEY_READ, REG_SZ,
};
use windows_sys::Win32::System::Threading::{
    CreateMutexW, OpenProcess, ReleaseMutex, TerminateProcess, WaitForSingleObject,
    CREATE_NO_WINDOW, PROCESS_QUERY_INFORMATION, PROCESS_TERMINATE, PROCESS_VM_READ,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetAncestor, GetForegroundWindow, GetWindowRect, GetWindowTextLengthW,
    GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
    SetForegroundWindow, ShowWindow, WindowFromPoint, GA_ROOT, SW_MINIMIZE, SW_RESTORE,
};
#[cfg(test)]
use windows_sys::Win32::UI::WindowsAndMessaging::MoveWindow;
use windows_sys::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO,
};

/// `MONITORINFO.dwFlags`: o monitor principal.
const MONITORINFOF_PRIMARY: u32 = 1;

// ── Launch, Multi Roblox e rastreamento (B02) ────────────────────────────────
include!("windows/core.rs");
include!("windows/singleton.rs");
include!("windows/tracker.rs");
include!("windows/process.rs");
include!("windows/launch.rs");
// Avisos do launch (ideia 41): handler do protocolo e processo da bandeja.
include!("windows/launch_warnings.rs");
// Handler `roblox-player:`/`roblox:`: guarda antes de apagar build e reparo ao abrir.
include!("windows/protocol_handler.rs");
// Instalador do Roblox: achar, segurar, soltar (ideia 61).
include!("windows/installer_guard.rs");
// O "quem entrou por último" do Roblox no appStorage.json (ideia 63).
include!("windows/app_storage.rs");
include!("windows/external_clients.rs");

// ── Versões, client settings, isolamento ─────────────────────────────────────
include!("windows/versions.rs");
include!("windows/client_settings.rs");
include!("windows/settings_restore.rs");
// Configurações avançadas do Roblox (lista permitida; aplicar no launch é PRO).
include!("windows/advanced_client_settings.rs");
include!("windows/isolation.rs");

// ── Janelas, foco, entrada e desempenho ─────────────────────────────────────
include!("windows/windowing.rs");
// Vaga fixa / fora da grade / preencher por conta e o "desfazer arrumação".
include!("windows/grid_rules.rs");
include!("windows/optimization.rs");
// Controle de CPU por cliente: modo de eficiência e núcleos (commands/cpu_control.rs).
include!("windows/cpu_policy.rs");
include!("windows/focus_follow.rs");
include!("windows/input.rs"); // SendInput do AFK: tecla e clique
include!("windows/hidden_focus.rs");
include!("windows/live_audio.rs");
include!("windows/memory_trim.rs");
// Miniaturas DWM (Live PRO e preview grátis da Sessão), com dono.
include!("windows/dwm_thumbs.rs");

// ── Leitura do sistema e avisos ──────────────────────────────────────────────
// Medição de uso das janelas (commands/usage_report.rs): só lê.
include!("windows/usage_probe.rs");
// Caixas de erro do cliente e crash dumps (autópsia das quedas): só lê.
include!("windows/dialogs.rs");
// Notificação do Windows pelo ícone da bandeja (aviso de queda).
include!("windows/notify.rs");
// Checkup das janelas (página Window management): só lê.
include!("windows/window_checkup.rs");
include!("windows/clipboard.rs");
// Caixa do Windows de salvar/abrir .txt (as notas).
include!("windows/file_dialog.rs");
// Mods: clientes do Roblox abertos de uma pasta de versão (só lê).
include!("windows/folder_processes.rs");
include!("windows/power.rs");
// Easy setup: CPU e placa de vídeo pelo registro (commands/pc_specs.rs).
include!("windows/pc_specs.rs");
// Settings › Checks and cleanup: processos presos e tamanho da limpeza (só lê).
include!("windows/cleanup_scan.rs");
// Cartão "Roblox client": atualização disponível e baixar a build nova numa pasta nova.
include!("windows/roblox_client_card.rs");
// Captura de janela: a foto da pré-visualização (AFK e gravações) e a
// automação Python (docs/features/python-automation.md).
#[cfg(feature = "window-snapshot")]
include!("windows/capture.rs");

/// O argumento do Explorer que abre a pasta com o arquivo marcado. Vai **cru** (`raw_arg`): passado por `arg`, o Rust
/// põe o `/select,...` inteiro entre aspas quando o caminho tem espaço (a pasta de dados tem), o Explorer não entende
/// e abre Documentos (relato do dono, 29/11/2026, no "Open folder" de Relatar um problema). Barra normal vira
/// contrabarra e o prefixo verbatim sai: o Explorer não aceita nenhum dos dois.
pub fn explorer_select_arg(path: &std::path::Path) -> String {
    format!("/select,\"{}\"", explorer_path(path))
}

fn explorer_path(path: &std::path::Path) -> String {
    let text = path.display().to_string().replace('/', "\\");
    text.strip_prefix(r"\\?\").map(str::to_string).unwrap_or(text)
}

/// Abre o Explorer com o arquivo marcado (ou só a pasta, quando `file` é `None`).
pub fn reveal_in_explorer(dir: &std::path::Path, file: Option<&std::path::Path>) -> std::io::Result<()> {
    use std::os::windows::process::CommandExt;
    let arg = match file {
        Some(file) => explorer_select_arg(file),
        None => format!("\"{}\"", explorer_path(dir)),
    };
    std::process::Command::new("explorer").raw_arg(arg).spawn().map(|_| ())
}

#[cfg(test)]
mod explorer_reveal_tests {
    use super::*;

    #[test]
    fn a_path_with_spaces_and_forward_slashes_still_selects_the_file() {
        let path = std::path::Path::new("C:/Users/x/AppData/Local/Roblox Account Manager/problem-reports/a b.zip");
        assert_eq!(
            explorer_select_arg(path),
            r#"/select,"C:\Users\x\AppData\Local\Roblox Account Manager\problem-reports\a b.zip""#
        );
    }

    #[test]
    fn the_verbatim_prefix_is_dropped() {
        assert_eq!(explorer_select_arg(std::path::Path::new(r"\\?\C:\data\x.txt")), r#"/select,"C:\data\x.txt""#);
    }
}
