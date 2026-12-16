// Comandos do servidor web local e do Nexus (com os moldes de quando a feature
// não entra na build), `export_nexus_lua`, e os comandos que só abrem um
// endereço fixo no navegador. Incluído na raiz do crate por `lib.rs`.

/// O repositório **público** (mesmo na versão paga): issues, estrela, docs.
const REPO_URL: &str = "https://github.com/luanmacea/MultiAlt";
const DISCORD_INVITE_URL: &str = "https://discord.gg/NPvyWgKbfH";

/// Os stores que o Tauri gerencia vivem até o processo acabar: o servidor web
/// os recebe como `'static`.
#[cfg(feature = "webserver")]
fn managed_for_app_lifetime<T>(store: &T) -> &'static T {
    // SAFETY: `store` é um estado gerenciado pelo Tauri (`app.manage`), que
    // nunca é removido nem solto enquanto o processo roda.
    unsafe { &*(store as *const T) }
}

// ---------------------------------------------------------------------------
// Web server
// ---------------------------------------------------------------------------

#[cfg(feature = "webserver")]
#[tauri::command]
async fn start_web_server(
    accounts: tauri::State<'_, AccountStore>,
    settings: tauri::State<'_, SettingsStore>,
) -> Result<u16, String> {
    let accounts = managed_for_app_lifetime(accounts.inner());
    let settings = managed_for_app_lifetime(settings.inner());
    api::server::start(accounts, settings).await
}

#[cfg(feature = "webserver")]
#[tauri::command]
fn stop_web_server() -> Result<(), String> {
    api::server::stop()
}

#[cfg(feature = "webserver")]
#[tauri::command]
fn get_web_server_status() -> serde_json::Value {
    serde_json::json!({ "running": api::server::is_running(), "port": api::server::get_port() })
}

#[cfg(not(feature = "webserver"))]
const WEB_SERVER_DISABLED: &str = "Web server is disabled in this build";

#[cfg(not(feature = "webserver"))]
#[tauri::command]
fn start_web_server() -> Result<u16, String> {
    Err(WEB_SERVER_DISABLED.to_string())
}

#[cfg(not(feature = "webserver"))]
#[tauri::command]
fn stop_web_server() -> Result<(), String> {
    Err(WEB_SERVER_DISABLED.to_string())
}

#[cfg(not(feature = "webserver"))]
#[tauri::command]
fn get_web_server_status() -> serde_json::Value {
    serde_json::json!({ "running": false, "port": 0 })
}

// ---------------------------------------------------------------------------
// Nexus
// ---------------------------------------------------------------------------

/// O `Nexus.lua` que vai dentro do binário.
#[cfg(feature = "nexus")]
pub(crate) fn nexus_lua_asset() -> &'static str {
    include_str!("../../assets/Nexus.lua")
}

#[cfg(feature = "nexus")]
#[tauri::command]
async fn start_nexus_server(app: tauri::AppHandle, settings: tauri::State<'_, SettingsStore>) -> Result<u16, String> {
    let port = nexus::port_or_default(settings.get_int("AccountControl", "NexusPort"));
    let allow_external = settings.get_bool("AccountControl", "AllowExternalConnections");
    nexus::websocket::nexus().start(port, allow_external, app).await
}

#[cfg(feature = "nexus")]
#[tauri::command]
fn stop_nexus_server() -> Result<(), String> {
    nexus::websocket::nexus().stop();
    Ok(())
}

#[cfg(feature = "nexus")]
#[tauri::command]
fn get_nexus_status() -> nexus::websocket::NexusStatus {
    nexus::websocket::nexus().get_status()
}

#[cfg(feature = "nexus")]
#[tauri::command]
fn get_nexus_accounts() -> Vec<nexus::websocket::AccountView> {
    nexus::websocket::nexus().get_accounts()
}

#[cfg(feature = "nexus")]
#[tauri::command]
fn add_nexus_account(username: String) -> Result<(), String> {
    nexus::websocket::nexus().add_account(&username)
}

#[cfg(feature = "nexus")]
#[tauri::command]
fn remove_nexus_accounts(usernames: Vec<String>) -> Result<(), String> {
    nexus::websocket::nexus().remove_accounts(&usernames);
    Ok(())
}

#[cfg(feature = "nexus")]
#[tauri::command]
fn update_nexus_account(account: nexus::websocket::AccountView) -> Result<(), String> {
    nexus::websocket::nexus().update_account(account);
    Ok(())
}

/// Leaves exactly `usernames` ticked (where commands go), in one save: the Control tab ticks ranges and "all".
#[cfg(feature = "nexus")]
#[tauri::command]
fn set_nexus_ticked(usernames: Vec<String>) -> Result<(), String> {
    nexus::websocket::nexus().set_ticked(&usernames);
    Ok(())
}

/// The Nexus script library (`NexusScripts.json`, 01/12/2026): the tabs of the Control tab's editor.
#[cfg(feature = "nexus")]
#[tauri::command]
fn get_nexus_scripts() -> Vec<nexus::websocket::NexusScript> {
    nexus::websocket::nexus().scripts()
}

/// Creates a script (`id` empty) or rewrites one; returns it as saved.
#[cfg(feature = "nexus")]
#[tauri::command]
fn save_nexus_script(id: Option<String>, name: String, content: String) -> Result<nexus::websocket::NexusScript, String> {
    nexus::websocket::nexus().save_script(id.as_deref(), &name, &content)
}

/// Deletes a script and takes it off every account that ran it on connect.
#[cfg(feature = "nexus")]
#[tauri::command]
fn delete_nexus_script(id: String) -> Result<(), String> {
    nexus::websocket::nexus().delete_script(&id)
}

/// The script `id` runs on connect for exactly `usernames`.
#[cfg(feature = "nexus")]
#[tauri::command]
fn set_nexus_script_accounts(id: String, usernames: Vec<String>) -> Result<(), String> {
    nexus::websocket::nexus().set_script_accounts(&id, &usernames)
}

/// The scripts (ids, in order) `username` runs on connect, from the account panel.
#[cfg(feature = "nexus")]
#[tauri::command]
fn set_nexus_account_scripts(username: String, ids: Vec<String>) -> Result<(), String> {
    nexus::websocket::nexus().set_account_scripts(&username, &ids)
}

#[cfg(feature = "nexus")]
#[tauri::command]
fn nexus_send_command(message: String) -> Result<(), String> {
    nexus::websocket::nexus().send_command(&message);
    Ok(())
}

#[cfg(feature = "nexus")]
#[tauri::command]
fn nexus_send_to_all(message: String) -> Result<(), String> {
    nexus::websocket::nexus().send_to_all(&message);
    Ok(())
}

#[cfg(feature = "nexus")]
#[tauri::command]
fn get_nexus_log() -> Vec<String> {
    nexus::websocket::nexus().get_log()
}

#[cfg(feature = "nexus")]
#[tauri::command]
fn clear_nexus_log() -> Result<(), String> {
    nexus::websocket::nexus().clear_log();
    Ok(())
}

#[cfg(feature = "nexus")]
#[tauri::command]
fn get_nexus_elements() -> Vec<nexus::websocket::CustomElement> {
    nexus::websocket::nexus().get_elements()
}

#[cfg(feature = "nexus")]
#[tauri::command]
fn set_nexus_element_value(name: String, value: String) -> Result<(), String> {
    nexus::websocket::nexus().set_element_value(&name, &value);
    Ok(())
}

/// A linha do `Nexus.lua` embutido que o export preenche com a senha.
#[cfg(feature = "nexus")]
const NEXUS_LUA_PASSWORD_LINE: &str = "local NEXUS_PASSWORD = \"\"";

/// O `Nexus.lua` com a senha do Nexus já preenchida (auditoria A-02). A senha
/// vai como string Lua de escapes decimais (`"\104\105"`): nenhum caractere
/// dela (aspas, `]]`, barra, quebra de linha) consegue sair da string. Senha
/// vazia: o arquivo sai igual ao embutido.
#[cfg(feature = "nexus")]
fn nexus_lua_with_password(asset: &str, password: &str) -> String {
    if password.is_empty() {
        return asset.to_string();
    }
    let literal: String = password.bytes().map(|b| format!("\\{b}")).collect();
    asset.replacen(NEXUS_LUA_PASSWORD_LINE, &format!("local NEXUS_PASSWORD = \"{literal}\""), 1)
}

/// A linha do `Nexus.lua` embutido que o export preenche com o endereço quando
/// a porta não é a padrão (ideia 69, 02/12/2026).
#[cfg(feature = "nexus")]
const NEXUS_LUA_HOST_LINE: &str = "local NEXUS_HOST = \"\"";

/// O `Nexus.lua` como o export grava: com a senha e, se a porta configurada não
/// for a padrão, com `localhost:<porta>` no lugar do `localhost:5242` fixo. Na
/// porta padrão e sem senha, sai igual ao embutido.
#[cfg(feature = "nexus")]
fn nexus_lua_for(asset: &str, password: &str, port: u16) -> String {
    let script = nexus_lua_with_password(asset, password);
    if port == nexus::DEFAULT_PORT {
        return script;
    }
    script.replacen(NEXUS_LUA_HOST_LINE, &format!("local NEXUS_HOST = \"localhost:{port}\""), 1)
}

/// O que o app guarda do último `Nexus.lua` salvo: `<porta>:<16 hex do SHA-256
/// da senha>`. A senha não vai de novo para o INI; só dá para saber se mudou.
#[cfg(feature = "nexus")]
fn nexus_lua_fingerprint(port: u16, password: &str) -> String {
    use sha2::Digest;
    let digest = sha2::Sha256::digest(password.as_bytes());
    let hex: String = digest.iter().take(8).map(|b| format!("{b:02x}")).collect();
    format!("{port}:{hex}")
}

/// Situação do último `Nexus.lua` salvo frente à porta e à senha de agora.
#[derive(Debug, Default, Clone, PartialEq, Eq, serde::Serialize)]
struct NexusLuaState {
    /// Já foi salvo por esta versão do app (antes dela o app não guardava nada).
    exported: bool,
    /// Onde foi salvo da última vez.
    path: String,
    /// A porta com que o arquivo salvo conecta.
    exported_port: Option<u16>,
    /// O arquivo salvo conecta em outra porta: não vai conectar.
    port_changed: bool,
    /// A senha mudou depois do arquivo salvo: ele vai ser recusado.
    password_changed: bool,
    /// A pasta `autoexec` do executor onde o app grava e mantém o `Nexus.lua`
    /// (ideia 77); vazia = não usada.
    autoexec_path: String,
}

/// Compara o que foi gravado (`NexusLuaExported`) com a porta e a senha de agora.
/// Registro vazio ou ilegível: nada a avisar (quem salvou antes desta versão).
#[cfg(feature = "nexus")]
fn nexus_lua_state(recorded: &str, path: &str, port: u16, password: &str) -> NexusLuaState {
    let Some((saved_port, saved_hash)) = recorded.trim().split_once(':') else {
        return NexusLuaState::default();
    };
    let Ok(saved_port) = saved_port.parse::<u16>() else {
        return NexusLuaState::default();
    };
    let now = nexus_lua_fingerprint(port, password);
    let now_hash = now.split_once(':').map(|(_, h)| h).unwrap_or_default();
    NexusLuaState {
        exported: true,
        path: path.to_string(),
        exported_port: Some(saved_port),
        port_changed: saved_port != port,
        password_changed: saved_hash != now_hash,
        ..NexusLuaState::default()
    }
}

/// Grava o `Nexus.lua` na pasta de trabalho do processo e devolve o caminho.
/// Sai com a senha e a porta configuradas, e o app anota o que foi salvo para
/// avisar quando a porta ou a senha mudarem depois.
#[cfg(feature = "nexus")]
#[tauri::command]
fn export_nexus_lua(settings: tauri::State<'_, SettingsStore>) -> Result<String, String> {
    let dir = std::env::current_dir().map_err(|e| format!("Failed to read current directory: {e}"))?;
    let path = dir.join("Nexus.lua");
    let password = settings.get_string("AccountControl", "NexusPassword");
    let port = nexus::port_or_default(settings.get_int("AccountControl", "NexusPort"));
    let script = nexus_lua_for(nexus_lua_asset(), &password, port);
    std::fs::write(&path, script).map_err(|e| format!("Failed to write Nexus.lua: {e}"))?;
    let path = path.to_string_lossy().into_owned();
    // Anotar é só para o aviso: falhar aqui não desfaz o arquivo salvo.
    let _ = settings.set("AccountControl", "NexusLuaExported", &nexus_lua_fingerprint(port, &password));
    let _ = settings.set("AccountControl", "NexusLuaPath", &path);
    Ok(path)
}

/// O último `Nexus.lua` salvo ainda serve para a porta e a senha de agora?
/// Só lê as settings (nada de disco: a página chama a cada 2 s). Com a pasta
/// `autoexec` escolhida, quem cuida da cópia de lá é `sync_nexus_lua_autoexec`,
/// e o aviso da cópia salva à mão some (o executor roda a da pasta).
#[cfg(feature = "nexus")]
#[tauri::command]
fn get_nexus_lua_state(settings: tauri::State<'_, SettingsStore>) -> NexusLuaState {
    let mut state = nexus_lua_state(
        &settings.get_string("AccountControl", "NexusLuaExported"),
        &settings.get_string("AccountControl", "NexusLuaPath"),
        nexus::port_or_default(settings.get_int("AccountControl", "NexusPort")),
        &settings.get_string("AccountControl", "NexusPassword"),
    );
    let folder = settings.get_string("AccountControl", "ExecutorFolder");
    if !folder.trim().is_empty() {
        state.autoexec_path = folder.trim().to_string();
        state.port_changed = false;
        state.password_changed = false;
    }
    state
}

// ── Nexus.lua na pasta autoexec do executor (ideia 77, 02/12/2026) ──────────
//
// O passo que mais falhava era copiar o arquivo à mão para a pasta certa. A
// pessoa escolhe a pasta uma vez (o app sugere as que achar), e o app grava só
// `<autoexec>/Nexus.lua` — nada fora dela, nada executado de lá — e o regrava
// quando a porta ou a senha mudam. Nenhum nome de executor fica no binário: a
// busca olha pastas que têm uma subpasta `autoexec`.
//
// Portão de 02/12/2026 (bb5a7d33): o arquivo que a pessoa apagou não volta
// (só se avisa), dá para parar de manter (`forget_executor_folder`), e todo
// acesso a disco roda fora da thread principal, com teto de tempo.

/// O nome do arquivo que o app grava; nunca outro.
#[cfg(feature = "nexus")]
const AUTOEXEC_FILE: &str = "Nexus.lua";

/// Quanto uma operação de disco desta parte pode levar antes de desistir (pasta
/// em drive de rede que caiu, antivírus segurando o arquivo).
#[cfg(feature = "nexus")]
const AUTOEXEC_DISK_WINDOW: std::time::Duration = std::time::Duration::from_secs(4);

/// O caminho sem o prefixo `\\?\` que o `canonicalize` põe no Windows (fica no
/// INI e aparece na tela). Caminho de rede (`\\?\UNC\`) volta para `\\`.
#[cfg(feature = "nexus")]
fn plain_path(path: &std::path::Path) -> String {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{rest}");
    }
    text.strip_prefix(r"\\?\").unwrap_or(&text).to_string()
}

/// A pasta `autoexec` dentro de `folder` (ou a própria, se ela já é a
/// `autoexec`). Só caminho absoluto de uma pasta que existe; a `autoexec`
/// tem de existir também (o app não cria pasta em lugar que não é de executor).
/// O nome é conferido **depois** de resolver links: uma `autoexec` que é
/// junction para outra pasta é recusada (o arquivo iria parar lá).
#[cfg(feature = "nexus")]
fn autoexec_dir_of(folder: &str) -> Result<std::path::PathBuf, String> {
    let folder = folder.trim().trim_matches('"').trim();
    if folder.is_empty() {
        return Err("Choose your tool's folder first".to_string());
    }
    let path = std::path::Path::new(folder);
    if !path.is_absolute() {
        return Err(r"Use the full path of the folder (like C:\...\autoexec)".to_string());
    }
    let is_autoexec = |p: &std::path::Path| p.file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case("autoexec"));
    let resolved = std::fs::canonicalize(path).map_err(|_| "This folder does not exist".to_string())?;
    if !resolved.is_dir() {
        return Err("This is not a folder".to_string());
    }
    if is_autoexec(path) || is_autoexec(&resolved) {
        // A pasta escolhida já é a `autoexec`: o destino real também tem de ser.
        return if is_autoexec(&resolved) {
            Ok(resolved)
        } else {
            Err("This autoexec folder is a link to another folder. MultiAlt only writes inside the folder itself".to_string())
        };
    }
    let child = std::fs::read_dir(&resolved)
        .map_err(|e| format!("Could not read the folder: {e}"))?
        .flatten()
        .map(|entry| entry.path())
        .find(|p| p.is_dir() && is_autoexec(p))
        .ok_or_else(|| "There is no autoexec folder here. Choose the folder of your tool that has autoexec inside".to_string())?;
    let child_resolved = std::fs::canonicalize(&child).map_err(|e| format!("Could not read the autoexec folder: {e}"))?;
    if !is_autoexec(&child_resolved) || child_resolved.parent() != Some(resolved.as_path()) {
        return Err("This autoexec folder is a link to another folder. MultiAlt only writes inside the folder itself".to_string());
    }
    Ok(child_resolved)
}

/// Grava `script` em `<autoexec>/Nexus.lua`. Recusa quando o arquivo é um
/// atalho (link) para outro lugar: o app só escreve dentro da pasta escolhida.
#[cfg(feature = "nexus")]
fn write_autoexec_nexus_lua(autoexec: &std::path::Path, script: &str) -> Result<std::path::PathBuf, String> {
    let target = autoexec.join(AUTOEXEC_FILE);
    if let Ok(meta) = std::fs::symlink_metadata(&target) {
        if meta.file_type().is_symlink() || meta.is_dir() {
            return Err("Nexus.lua in this folder is a link or a folder: MultiAlt does not write over it".to_string());
        }
    }
    if target.parent() != Some(autoexec) {
        return Err("Refused to write outside the chosen folder".to_string());
    }
    std::fs::write(&target, script).map_err(|e| format!("Failed to write Nexus.lua: {e}"))?;
    Ok(target)
}

/// Teto da busca: quantas pastas ela pode listar, quantas entradas lê de cada
/// uma e até quando roda. Esgotou: devolve o que achou até ali.
#[cfg(feature = "nexus")]
struct ScanBudget {
    listings_left: usize,
    entries_per_listing: usize,
    deadline: std::time::Instant,
}

#[cfg(feature = "nexus")]
impl ScanBudget {
    fn standard() -> Self {
        ScanBudget {
            listings_left: 2_000,
            entries_per_listing: 300,
            deadline: std::time::Instant::now() + std::time::Duration::from_secs(3),
        }
    }

    /// As subpastas de `dir`, gastando uma listagem. `None` = acabou o teto.
    fn subfolders(&mut self, dir: &std::path::Path) -> Option<Vec<std::path::PathBuf>> {
        if self.listings_left == 0 || std::time::Instant::now() >= self.deadline {
            return None;
        }
        self.listings_left -= 1;
        let Ok(entries) = std::fs::read_dir(dir) else {
            return Some(Vec::new());
        };
        Some(
            entries
                .flatten()
                .take(self.entries_per_listing)
                .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
                .map(|e| e.path())
                .collect(),
        )
    }
}

/// Pastas `autoexec` prováveis: em cada base (AppData local e roaming, Área de
/// Trabalho, Documentos, Downloads), as subpastas (até dois níveis) que têm uma
/// `autoexec`, dentro do teto de `budget`.
#[cfg(feature = "nexus")]
fn scan_autoexec_folders(bases: &[std::path::PathBuf], budget: &mut ScanBudget) -> Vec<std::path::PathBuf> {
    let is_autoexec = |p: &std::path::Path| p.file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case("autoexec"));
    let mut found: Vec<std::path::PathBuf> = Vec::new();
    'bases: for base in bases {
        let Some(level1) = budget.subfolders(base) else { break };
        for dir in level1 {
            let Some(children) = budget.subfolders(&dir) else { break 'bases };
            if let Some(autoexec) = children.iter().find(|p| is_autoexec(p)) {
                found.push(autoexec.clone());
                continue;
            }
            // Um nível a mais: zips extraídos costumam ficar em `Pasta/Pasta/autoexec`.
            for child in children.into_iter().take(40) {
                let Some(grand) = budget.subfolders(&child) else { break 'bases };
                if let Some(autoexec) = grand.into_iter().find(|p| is_autoexec(p)) {
                    found.push(autoexec);
                }
            }
        }
    }
    found.sort();
    found.dedup();
    found.truncate(12);
    found
}

/// As pastas onde a busca olha, desta máquina.
#[cfg(feature = "nexus")]
fn autoexec_scan_bases() -> Vec<std::path::PathBuf> {
    let mut bases = Vec::new();
    for var in ["LOCALAPPDATA", "APPDATA"] {
        if let Some(dir) = std::env::var_os(var) {
            bases.push(std::path::PathBuf::from(dir));
        }
    }
    if let Some(home) = std::env::var_os("USERPROFILE") {
        let home = std::path::PathBuf::from(home);
        for sub in ["Desktop", "Documents", "Downloads"] {
            bases.push(home.join(sub));
        }
    }
    bases
}

/// O que a manutenção da cópia da pasta `autoexec` encontrou.
#[cfg(feature = "nexus")]
#[derive(Debug, Default, Clone, PartialEq, Eq, serde::Serialize)]
struct AutoexecSync {
    /// A pasta em uso; vazia = nenhuma escolhida.
    path: String,
    /// O `Nexus.lua` não está mais lá (a pessoa apagou, ou a pasta sumiu): o app
    /// **não** o recria, só avisa.
    missing: bool,
    /// Foi regravado agora (a porta ou a senha mudaram).
    rewritten: bool,
}

/// Regrava o `Nexus.lua` da pasta `autoexec` escolhida **só** quando a porta ou
/// a senha mudaram desde a última gravação e o arquivo ainda está lá. Arquivo
/// apagado não volta: vira `missing`.
#[cfg(feature = "nexus")]
fn sync_autoexec_nexus_lua(settings: &SettingsStore) -> AutoexecSync {
    let folder = settings.get_string("AccountControl", "ExecutorFolder");
    if folder.trim().is_empty() {
        return AutoexecSync::default();
    }
    let mut out = AutoexecSync { path: folder.trim().to_string(), ..AutoexecSync::default() };
    let Ok(autoexec) = autoexec_dir_of(&folder) else {
        out.missing = true;
        return out;
    };
    if !autoexec.join(AUTOEXEC_FILE).is_file() {
        out.missing = true;
        return out;
    }
    let password = settings.get_string("AccountControl", "NexusPassword");
    let port = nexus::port_or_default(settings.get_int("AccountControl", "NexusPort"));
    let print = nexus_lua_fingerprint(port, &password);
    if settings.get_string("AccountControl", "NexusLuaAutoexec") != print {
        let script = nexus_lua_for(nexus_lua_asset(), &password, port);
        if write_autoexec_nexus_lua(&autoexec, &script).is_ok() {
            let _ = settings.set("AccountControl", "NexusLuaAutoexec", &print);
            out.rewritten = true;
        }
    }
    out
}

/// Roda `work` numa thread de bloqueio, com o teto de `AUTOEXEC_DISK_WINDOW`:
/// nada de disco na thread principal (portão B2).
#[cfg(feature = "nexus")]
async fn off_main_thread<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
    match tokio::time::timeout(AUTOEXEC_DISK_WINDOW, tokio::task::spawn_blocking(work)).await {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(_)) => Err("The folder check stopped unexpectedly".to_string()),
        Err(_) => Err("The folder did not answer in time (a network drive?)".to_string()),
    }
}

// ── Diagnóstico ao vivo do Setup (ideia 76, 02/12/2026) ─────────────────────

/// Uma conta da lista do Nexus e o que se sabe dela agora.
#[cfg(feature = "nexus")]
#[derive(Debug, Clone, serde::Serialize)]
struct NexusDiagnosisAccount {
    username: String,
    connected: bool,
    /// O nome que o executor mandou (`identifyexecutor()`); Nexus.lua antigo não manda.
    executor: Option<String>,
    /// O app tem um cliente do Roblox aberto para esta conta.
    client_open: bool,
    /// A última recusa desta conta (senha errada, script sem nome).
    refusal: Option<nexus::websocket::RefusalReason>,
}

#[cfg(feature = "nexus")]
#[derive(Debug, Clone, serde::Serialize)]
struct NexusDiagnosis {
    running: bool,
    port: u16,
    accounts: Vec<NexusDiagnosisAccount>,
    /// Quem tentou conectar e não está na lista.
    strangers: Vec<nexus::websocket::Refusal>,
}

/// Quantos nomes de fora da lista o diagnóstico mostra (os mais recentes).
#[cfg(feature = "nexus")]
const DIAGNOSIS_STRANGERS: usize = 20;

/// Para cada conta da lista: conectada (e por qual executor), cliente aberto
/// e última recusa; e quem tentou sem estar na lista.
#[cfg(feature = "nexus")]
#[tauri::command]
async fn get_nexus_diagnosis(
    settings: tauri::State<'_, SettingsStore>,
    accounts: tauri::State<'_, AccountStore>,
) -> Result<NexusDiagnosis, String> {
    let server = nexus::websocket::nexus();
    let status = server.get_status();
    let port = status.port.unwrap_or_else(|| nexus::port_or_default(settings.get_int("AccountControl", "NexusPort")));
    let connected = server.connected_executors();
    let refusals = server.recent_refusals();
    #[cfg(target_os = "windows")]
    let running_clients = platform::windows::tracker().get_all();
    let list = server.get_accounts();
    let listed: std::collections::HashSet<String> = list.iter().map(|a| a.username.to_ascii_lowercase()).collect();
    let rows = list
        .into_iter()
        .map(|view| {
            let name = view.username.clone();
            let user_id = accounts.user_id_by_username(&name).ok().flatten();
            #[cfg(target_os = "windows")]
            let client = user_id.and_then(|id| running_clients.iter().find(|c| c.user_id == id));
            #[cfg(target_os = "windows")]
            let client_open = client.is_some();
            #[cfg(not(target_os = "windows"))]
            let client_open = {
                let _ = user_id;
                false
            };
            NexusDiagnosisAccount {
                connected: connected.contains_key(&name),
                executor: connected.get(&name).cloned().flatten(),
                client_open,
                refusal: refusals.iter().find(|r| r.name.eq_ignore_ascii_case(&name)).map(|r| r.reason),
                username: name,
            }
        })
        .collect();
    let strangers = refusals
        .into_iter()
        .filter(|r| r.reason == nexus::websocket::RefusalReason::NotListed && !listed.contains(&r.name.to_ascii_lowercase()))
        .take(DIAGNOSIS_STRANGERS)
        .collect();
    Ok(NexusDiagnosis { running: status.running, port, accounts: rows, strangers })
}

/// "Test connection": conecta no Nexus como o Nexus.lua faria (com a senha de
/// agora) e espera o `ok` do servidor. Falhou: diz em que ponto.
#[cfg(feature = "nexus")]
#[tauri::command]
async fn nexus_test_connection(settings: tauri::State<'_, SettingsStore>) -> Result<u16, String> {
    use futures_util::StreamExt;
    let status = nexus::websocket::nexus().get_status();
    let configured = nexus::port_or_default(settings.get_int("AccountControl", "NexusPort"));
    let port = probe_port(status.running.then_some(status.port).flatten(), configured)?;
    let password = settings.get_string("AccountControl", "NexusPassword");
    let mut url = format!("ws://127.0.0.1:{port}/Nexus?probe=1");
    if !password.is_empty() {
        let encoded: String = password.bytes().map(|b| format!("%{b:02X}")).collect();
        url.push_str(&format!("&password={encoded}"));
    }
    let connect = tokio_tungstenite::connect_async(url);
    let (mut ws, _) = match tokio::time::timeout(std::time::Duration::from_secs(4), connect).await {
        Ok(Ok(pair)) => pair,
        Ok(Err(error)) => return Err(format!("Could not connect to port {port}: {error}")),
        Err(_) => return Err(format!("Port {port} did not answer in 4 s")),
    };
    let answer = tokio::time::timeout(std::time::Duration::from_secs(3), ws.next()).await;
    match answer {
        Ok(Some(Ok(tokio_tungstenite::tungstenite::Message::Text(text)))) if text.as_str() == "ok" => Ok(port),
        _ => Err(format!("Port {port} answered, but not like Nexus")),
    }
}

/// A porta que o "Test connection" testa: a **configurada**, que é a que o
/// Nexus.lua salvo usa. Com o servidor ouvindo em outra (a porta mudou com ele
/// ligado), o teste diz isso em vez de responder pela porta velha (teste no exe
/// de 02/12/2026).
#[cfg(feature = "nexus")]
fn probe_port(listening: Option<u16>, configured: u16) -> Result<u16, String> {
    match listening {
        None => Err("Nexus is off. Turn it on first".to_string()),
        Some(port) if port != configured => Err(format!(
            "Nexus is still listening on port {port}, not on {configured}. Restart Nexus to use the new port"
        )),
        Some(port) => Ok(port),
    }
}

/// Pastas `autoexec` achadas neste PC, para o Setup sugerir.
#[cfg(feature = "nexus")]
#[tauri::command]
async fn find_executor_autoexec_folders() -> Result<Vec<String>, String> {
    off_main_thread(move || {
        scan_autoexec_folders(&autoexec_scan_bases(), &mut ScanBudget::standard())
            .iter()
            .map(|p| plain_path(p))
            .collect()
    })
    .await
}

/// Grava o `Nexus.lua` na pasta `autoexec` de `folder` e guarda a escolha: daí
/// em diante o app o regrava quando a porta ou a senha mudam. Devolve o caminho
/// do arquivo.
#[cfg(feature = "nexus")]
#[tauri::command]
async fn install_nexus_lua(folder: String, settings: tauri::State<'_, SettingsStore>) -> Result<String, String> {
    let password = settings.get_string("AccountControl", "NexusPassword");
    let port = nexus::port_or_default(settings.get_int("AccountControl", "NexusPort"));
    let script = nexus_lua_for(nexus_lua_asset(), &password, port);
    let (autoexec, written) = off_main_thread(move || -> Result<_, String> {
        let autoexec = autoexec_dir_of(&folder)?;
        let written = write_autoexec_nexus_lua(&autoexec, &script)?;
        Ok((autoexec, written))
    })
    .await??;
    let _ = settings.set("AccountControl", "ExecutorFolder", &plain_path(&autoexec));
    let _ = settings.set("AccountControl", "NexusLuaAutoexec", &nexus_lua_fingerprint(port, &password));
    Ok(plain_path(&written))
}

/// Confere a cópia da pasta `autoexec`: regrava se a porta ou a senha mudaram,
/// avisa se ela sumiu. A página chama ao abrir e depois de salvar a porta ou a
/// senha — não no laço de 2 s.
#[cfg(feature = "nexus")]
#[tauri::command]
async fn sync_nexus_lua_autoexec(app: tauri::AppHandle) -> Result<AutoexecSync, String> {
    use tauri::Manager;
    off_main_thread(move || sync_autoexec_nexus_lua(&app.state::<SettingsStore>())).await
}

/// Para de manter o `Nexus.lua` na pasta `autoexec` (o arquivo que está lá fica:
/// é do executor; apagá-lo é com a pessoa).
#[cfg(feature = "nexus")]
#[tauri::command]
fn forget_executor_folder(settings: tauri::State<'_, SettingsStore>) -> Result<(), String> {
    settings.set("AccountControl", "ExecutorFolder", "")?;
    settings.set("AccountControl", "NexusLuaAutoexec", "")
}

#[cfg(not(feature = "nexus"))]
const NEXUS_DISABLED: &str = "Nexus is disabled in this build";

#[cfg(not(feature = "nexus"))]
#[tauri::command]
fn start_nexus_server() -> Result<u16, String> {
    Err(NEXUS_DISABLED.to_string())
}

#[cfg(not(feature = "nexus"))]
#[tauri::command]
fn stop_nexus_server() -> Result<(), String> {
    Err(NEXUS_DISABLED.to_string())
}

#[cfg(not(feature = "nexus"))]
#[tauri::command]
fn get_nexus_status() -> serde_json::Value {
    serde_json::json!({ "running": false, "port": null, "connected_count": 0 })
}

#[cfg(not(feature = "nexus"))]
#[tauri::command]
fn get_nexus_accounts() -> Vec<serde_json::Value> {
    Vec::new()
}

#[cfg(not(feature = "nexus"))]
#[tauri::command]
fn add_nexus_account(username: String) -> Result<(), String> {
    let _ = username;
    Err(NEXUS_DISABLED.to_string())
}

#[cfg(not(feature = "nexus"))]
#[tauri::command]
fn remove_nexus_accounts(usernames: Vec<String>) -> Result<(), String> {
    let _ = usernames;
    Err(NEXUS_DISABLED.to_string())
}

#[cfg(not(feature = "nexus"))]
#[tauri::command]
fn update_nexus_account(account: serde_json::Value) -> Result<(), String> {
    let _ = account;
    Err(NEXUS_DISABLED.to_string())
}

#[cfg(not(feature = "nexus"))]
#[tauri::command]
fn set_nexus_ticked(usernames: Vec<String>) -> Result<(), String> {
    let _ = usernames;
    Err(NEXUS_DISABLED.to_string())
}

#[cfg(not(feature = "nexus"))]
#[tauri::command]
fn get_nexus_scripts() -> Vec<serde_json::Value> {
    Vec::new()
}

#[cfg(not(feature = "nexus"))]
#[tauri::command]
fn save_nexus_script(id: Option<String>, name: String, content: String) -> Result<serde_json::Value, String> {
    let _ = (id, name, content);
    Err(NEXUS_DISABLED.to_string())
}

#[cfg(not(feature = "nexus"))]
#[tauri::command]
fn delete_nexus_script(id: String) -> Result<(), String> {
    let _ = id;
    Err(NEXUS_DISABLED.to_string())
}

#[cfg(not(feature = "nexus"))]
#[tauri::command]
fn set_nexus_script_accounts(id: String, usernames: Vec<String>) -> Result<(), String> {
    let _ = (id, usernames);
    Err(NEXUS_DISABLED.to_string())
}

#[cfg(not(feature = "nexus"))]
#[tauri::command]
fn set_nexus_account_scripts(username: String, ids: Vec<String>) -> Result<(), String> {
    let _ = (username, ids);
    Err(NEXUS_DISABLED.to_string())
}

#[cfg(not(feature = "nexus"))]
#[tauri::command]
fn nexus_send_command(message: String) -> Result<(), String> {
    let _ = message;
    Err(NEXUS_DISABLED.to_string())
}

#[cfg(not(feature = "nexus"))]
#[tauri::command]
fn nexus_send_to_all(message: String) -> Result<(), String> {
    let _ = message;
    Err(NEXUS_DISABLED.to_string())
}

#[cfg(not(feature = "nexus"))]
#[tauri::command]
fn get_nexus_log() -> Vec<String> {
    Vec::new()
}

#[cfg(not(feature = "nexus"))]
#[tauri::command]
fn clear_nexus_log() -> Result<(), String> {
    Err(NEXUS_DISABLED.to_string())
}

#[cfg(not(feature = "nexus"))]
#[tauri::command]
fn get_nexus_elements() -> Vec<serde_json::Value> {
    Vec::new()
}

#[cfg(not(feature = "nexus"))]
#[tauri::command]
fn set_nexus_element_value(name: String, value: String) -> Result<(), String> {
    let _ = (name, value);
    Err(NEXUS_DISABLED.to_string())
}

#[cfg(not(feature = "nexus"))]
#[tauri::command]
fn export_nexus_lua() -> Result<String, String> {
    Err(NEXUS_DISABLED.to_string())
}

#[cfg(not(feature = "nexus"))]
#[tauri::command]
fn get_nexus_lua_state() -> NexusLuaState {
    NexusLuaState::default()
}

#[cfg(not(feature = "nexus"))]
#[tauri::command]
fn find_executor_autoexec_folders() -> Vec<String> {
    Vec::new()
}

#[cfg(not(feature = "nexus"))]
#[tauri::command]
fn get_nexus_diagnosis() -> serde_json::Value {
    serde_json::json!({ "running": false, "port": 0, "accounts": [], "strangers": [] })
}

#[cfg(not(feature = "nexus"))]
#[tauri::command]
async fn nexus_test_connection() -> Result<u16, String> {
    Err(NEXUS_DISABLED.to_string())
}

#[cfg(not(feature = "nexus"))]
#[tauri::command]
fn install_nexus_lua(folder: String) -> Result<String, String> {
    let _ = folder;
    Err(NEXUS_DISABLED.to_string())
}

#[cfg(not(feature = "nexus"))]
#[tauri::command]
fn forget_executor_folder() -> Result<(), String> {
    Err(NEXUS_DISABLED.to_string())
}

#[cfg(not(feature = "nexus"))]
#[tauri::command]
async fn sync_nexus_lua_autoexec() -> Result<serde_json::Value, String> {
    Err(NEXUS_DISABLED.to_string())
}

// ---------------------------------------------------------------------------
// Endereços fixos no navegador
// ---------------------------------------------------------------------------

/// No Windows o endereço passa por `cmd /C start`: só vai para lá endereço
/// fixo, sem nada que o `cmd` leia como outro comando ou argumento.
fn url_is_safe_to_open(url: &str) -> bool {
    (url.starts_with("https://") || url.starts_with("http://"))
        && !url.chars().any(|c| c.is_whitespace() || c.is_control() || "&|^<>\"'%`".contains(c))
}

/// Abre `url` no navegador padrão, sem janela de console.
pub(crate) fn open_url_in_browser(url: &str) -> Result<(), String> {
    if !url_is_safe_to_open(url) {
        return Err(format!("Refusing to open this address: {url}"));
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let mut opener = std::process::Command::new("cmd");
        // `start` abre no programa padrão; o "" vazio é o título que ele espera
        opener.args(["/C", "start", "", url]).creation_flags(CREATE_NO_WINDOW);
        return opener
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("Failed to open URL: {e}"));
    }
    #[cfg(target_os = "macos")]
    {
        return std::process::Command::new("open")
            .arg(url)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("Failed to open URL: {e}"));
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        return std::process::Command::new("xdg-open")
            .arg(url)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("Failed to open URL: {e}"));
    }
    #[cfg(not(any(target_os = "windows", unix)))]
    {
        return Err("Opening URL is not supported on this platform".to_string());
    }
}

#[tauri::command]
fn open_repo_url() -> Result<(), String> {
    open_url_in_browser(REPO_URL)
}

#[tauri::command]
fn open_discord_invite() -> Result<(), String> {
    open_url_in_browser(DISCORD_INVITE_URL)
}

/// Os avisos de licença de terceiros (`THIRD-PARTY-NOTICES.md` na raiz, gerado por `bun run notices`), **dentro do
/// exe**: as licenças das dependências pedem o aviso em toda cópia distribuída, e o exe vai em toda cópia (MSI,
/// update, portátil). A tela mostra em Settings › App › Open-source licenses (jurídico, 02/12/2026).
const THIRD_PARTY_NOTICES: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../THIRD-PARTY-NOTICES.md"));

#[tauri::command]
fn get_third_party_notices() -> &'static str {
    THIRD_PARTY_NOTICES
}

#[tauri::command]
fn license_open_store() -> Result<(), String> {
    open_url_in_browser(crate::license::client::LICENSE_STORE_URL)
}

/// O formulário de issue de cada tipo. A tela escolhe o tipo, nunca o endereço.
fn feedback_form_url(kind: &str) -> Result<String, String> {
    let template = match kind {
        "bug" => "bug_report.yml",
        "idea" => "feature_request.yml",
        other => return Err(format!("Unknown feedback kind: {other}")),
    };
    Ok(format!("{REPO_URL}/issues/new?template={template}"))
}

#[tauri::command]
fn open_feedback_form(kind: String) -> Result<(), String> {
    open_url_in_browser(&feedback_form_url(&kind)?)
}

/// O nome da edição que vai no relatório, a partir do canal de features da build.
fn edition_label(feature_channel: &str) -> &'static str {
    if feature_channel == PRO_FEATURE_CHANNEL {
        "PRO complete"
    } else if feature_channel == PRO_STANDARD_FEATURE_CHANNEL {
        "PRO standard"
    } else if feature_channel == "nexus-ws" {
        "complete"
    } else {
        "standard"
    }
}

fn os_label() -> String {
    #[cfg(target_os = "windows")]
    {
        return platform::windows::os_version_label();
    }
    #[cfg(not(target_os = "windows"))]
    {
        return format!("{} {}", std::env::consts::OS, std::env::consts::ARCH);
    }
}

/// Versão, edição e sistema, para o relatório de problema e o formulário.
#[tauri::command]
fn get_report_environment(app: tauri::AppHandle) -> serde_json::Value {
    serde_json::json!({
        "version": app.package_info().version.to_string(),
        "edition": edition_label(RUNNING_FEATURE_CHANNEL),
        "os": os_label(),
    })
}

/// A barra de título das janelas no Windows: escura ou clara conforme o tema
/// do app (`General.ThemeWindowsNavbar` ligado), ou a do sistema (desligado).
#[tauri::command]
fn sync_windows_navbar_theme(
    app: tauri::AppHandle,
    settings: tauri::State<'_, SettingsStore>,
    theme: tauri::State<'_, ThemeStore>,
) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        let wanted = if settings.get_bool("General", "ThemeWindowsNavbar") {
            let dark = theme.get().map(|t| t.dark_top_bar).unwrap_or(true);
            Some(if dark { tauri::Theme::Dark } else { tauri::Theme::Light })
        } else {
            None
        };
        for window in app.webview_windows().values() {
            let _ = window.set_theme(wanted);
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (&app, &settings, &theme);
    }
    Ok(())
}

#[cfg(test)]
mod services_command_tests {
    use super::*;

    /// O exe leva os avisos de licença inteiros: os feitos à mão (ícone, fonte, WebView2, Rust, WiX), o aviso da
    /// MPL-2.0 e os textos gerados (scripts/notices.ts).
    #[test]
    fn the_exe_carries_the_third_party_notices() {
        let notices = get_third_party_notices();
        assert!(notices.starts_with("# Third-party notices"));
        for part in [
            "## Microsoft Edge WebView2 loader (SDK ",
            "## Microsoft Edge WebView2 Runtime bootstrapper (installer)",
            "## Rust standard library",
            "## Tauri installer template (WiX)",
            "## Mozilla Public License 2.0 components",
            "`option-ext`",
            "## Rust crates (",
            "## JavaScript packages (",
            "## License texts (",
        ] {
            assert!(notices.contains(part), "{part}");
        }
    }

    #[test]
    fn feedback_kinds_map_to_the_public_issue_forms() {
        assert_eq!(
            feedback_form_url("bug").unwrap(),
            "https://github.com/luanmacea/MultiAlt/issues/new?template=bug_report.yml"
        );
        assert_eq!(
            feedback_form_url("idea").unwrap(),
            "https://github.com/luanmacea/MultiAlt/issues/new?template=feature_request.yml"
        );
        for other in ["Bug", "", "https://evil.example", "bug&calc"] {
            assert_eq!(feedback_form_url(other), Err(format!("Unknown feedback kind: {other}")));
        }
    }

    #[test]
    fn only_fixed_addresses_reach_the_browser() {
        for url in [REPO_URL, DISCORD_INVITE_URL, crate::license::client::LICENSE_STORE_URL] {
            assert!(url_is_safe_to_open(url), "{url}");
        }
        assert!(url_is_safe_to_open(&feedback_form_url("bug").unwrap()));
        for bad in ["https://a.example/?x=1&calc", "https://a b", "file:///c:/x", "https://a\"b", "https://a^b", "https://a|b"] {
            assert!(!url_is_safe_to_open(bad), "{bad}");
            assert!(open_url_in_browser(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_edition_comes_from_the_feature_channel() {
        assert_eq!(edition_label("nexus-ws"), "complete");
        assert_eq!(edition_label(PRO_FEATURE_CHANNEL), "PRO complete");
        assert_eq!(edition_label(PRO_STANDARD_FEATURE_CHANNEL), "PRO standard");
        assert_eq!(edition_label("standard"), "standard");
        assert_eq!(edition_label("anything"), "standard");
    }

    #[cfg(not(feature = "webserver"))]
    #[test]
    fn without_the_web_server_its_commands_say_so() {
        assert_eq!(start_web_server(), Err("Web server is disabled in this build".to_string()));
        assert_eq!(stop_web_server(), Err("Web server is disabled in this build".to_string()));
        assert_eq!(get_web_server_status(), serde_json::json!({ "running": false, "port": 0 }));
    }

    #[cfg(feature = "webserver")]
    #[test]
    fn the_web_server_status_is_stopped_with_port_zero() {
        assert_eq!(get_web_server_status(), serde_json::json!({ "running": false, "port": 0 }));
    }

    #[cfg(not(feature = "nexus"))]
    #[test]
    fn without_nexus_its_commands_are_empty_or_refused() {
        assert_eq!(
            get_nexus_status(),
            serde_json::json!({ "running": false, "port": null, "connected_count": 0 })
        );
        assert!(get_nexus_accounts().is_empty());
        assert_eq!(export_nexus_lua(), Err("Nexus is disabled in this build".to_string()));
    }
}

/// Guarda do projeto todo: programa de console aberto pelo backend vai com
/// `CREATE_NO_WINDOW` (senão abre uma janela preta na tela do usuário). Varre
/// os `.rs` de `src/` atrás de `Command::new("<programa de console>")` e exige
/// `creation_flags` logo depois.
#[cfg(test)]
mod console_window_tests {
    use std::path::Path;

    /// Programas de console (com e sem `.exe`).
    const CONSOLE_PROGRAMS: &[&str] = &[
        "cmd", "powershell", "pwsh", "python", "py", "pythonw", "taskkill", "tasklist", "reg", "netsh",
        "wmic", "sc", "schtasks", "ipconfig", "getmac", "where", "whoami", "icacls", "attrib", "robocopy",
    ];
    /// Quantas linhas depois da criação o `creation_flags` pode aparecer.
    const WINDOW: usize = 20;

    fn rust_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                rust_files(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push(path);
            }
        }
    }

    /// O programa entre aspas logo depois de `Command::new(`, se houver.
    fn spawned_program(line: &str) -> Option<String> {
        let marker = ["Command", "::new(\""].concat();
        let start = line.find(&marker)? + marker.len();
        let rest = &line[start..];
        let program = &rest[..rest.find('"')?];
        Some(program.to_ascii_lowercase().trim_end_matches(".exe").to_string())
    }

    #[test]
    fn console_programs_are_started_without_a_window() {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = Vec::new();
        rust_files(&src, &mut files);
        assert!(files.len() > 50, "the scan must see the source tree ({} files)", files.len());

        let mut offenders = Vec::new();
        for file in &files {
            let text = std::fs::read_to_string(file).unwrap_or_default();
            let lines: Vec<&str> = text.lines().collect();
            for (i, line) in lines.iter().enumerate() {
                let Some(program) = spawned_program(line) else { continue };
                if !CONSOLE_PROGRAMS.contains(&program.as_str()) {
                    continue;
                }
                let end = (i + WINDOW).min(lines.len());
                if !lines[i..end].iter().any(|l| l.contains("creation_flags(")) {
                    offenders.push(format!("{}:{} ({program})", file.display(), i + 1));
                }
            }
        }
        assert!(offenders.is_empty(), "console programs started without CREATE_NO_WINDOW: {offenders:#?}");
    }

    #[test]
    fn the_scan_recognises_a_console_spawn() {
        let line = ["let c = std::process::", "Command", "::new(\"CMD.exe\")"].concat();
        assert_eq!(spawned_program(&line).as_deref(), Some("cmd"));
        assert_eq!(spawned_program("no spawn here"), None);
    }
}

// Auditoria A-02 (19/11/2026): o `Nexus.lua` exportado sai com a senha do
// Nexus (`AccountControl.NexusPassword`) já preenchida, e manda `password=` no
// handshake. Senha vazia: o arquivo sai igual ao embutido.
#[cfg(all(test, feature = "nexus"))]
mod nexus_lua_password_tests {
    use super::*;

    /// Lê de volta a string Lua `"\ddd\ddd..."` que o export grava.
    fn decode_lua_decimal(literal: &str) -> String {
        let inner = literal.trim().trim_start_matches('"').trim_end_matches('"');
        let bytes: Vec<u8> = inner.split('\\').filter(|p| !p.is_empty()).map(|p| p.parse::<u8>().unwrap()).collect();
        String::from_utf8(bytes).unwrap()
    }

    #[test]
    fn the_shipped_script_has_one_password_slot_and_sends_it_in_the_handshake() {
        let lua = nexus_lua_asset();
        assert_eq!(lua.matches(NEXUS_LUA_PASSWORD_LINE).count(), 1, "one empty slot");
        assert!(lua.contains("&password=%s"), "the handshake sends the password next to the name");
        assert!(lua.contains("env.Nexus_Password or NEXUS_PASSWORD"), "a script can still set it itself");
    }

    #[test]
    fn an_empty_password_leaves_the_script_as_shipped() {
        assert_eq!(nexus_lua_with_password(nexus_lua_asset(), ""), nexus_lua_asset());
    }

    #[test]
    fn the_password_is_written_as_a_lua_escape_that_reads_back_exactly() {
        for password in ["hunter22", "a\"b]]c\\d\n'e", "senha çé 密码"] {
            let lua = nexus_lua_with_password(nexus_lua_asset(), password);
            assert!(!lua.contains(NEXUS_LUA_PASSWORD_LINE), "the slot is filled");
            let line = lua.lines().find(|l| l.starts_with("local NEXUS_PASSWORD = ")).unwrap();
            let literal = &line["local NEXUS_PASSWORD = ".len()..];
            assert!(literal.chars().all(|c| c == '"' || c == '\\' || c.is_ascii_digit()), "{literal}");
            assert_eq!(decode_lua_decimal(literal), password);
        }
    }

    #[test]
    fn the_shipped_script_has_one_host_slot_used_before_the_default_port() {
        let lua = nexus_lua_asset();
        assert_eq!(lua.matches(NEXUS_LUA_HOST_LINE).count(), 1, "one empty slot");
        assert!(lua.contains("Host or (NEXUS_HOST ~= \"\" and NEXUS_HOST) or \"localhost:5242\""), "Connect(host) still wins");
    }

    #[test]
    fn the_default_port_leaves_the_host_slot_empty() {
        assert_eq!(nexus_lua_for(nexus_lua_asset(), "", nexus::DEFAULT_PORT), nexus_lua_asset());
    }

    #[test]
    fn another_port_is_written_into_the_exported_script() {
        let lua = nexus_lua_for(nexus_lua_asset(), "pw", 6000);
        assert!(lua.contains("local NEXUS_HOST = \"localhost:6000\""), "the port the app listens on");
        assert!(!lua.contains(NEXUS_LUA_HOST_LINE));
        assert!(!lua.contains(NEXUS_LUA_PASSWORD_LINE), "the password still goes in");
    }

    #[test]
    fn the_export_reads_the_port_and_records_what_it_saved() {
        let source = include_str!("services.rs");
        let export = &source[source.find("fn export_nexus_lua(settings").unwrap()..];
        let export = &export[..export.find("\n}\n").unwrap()];
        assert!(export.contains("\"AccountControl\", \"NexusPort\""), "{export}");
        assert!(export.contains("nexus_lua_for("), "{export}");
        assert!(export.contains("\"NexusLuaExported\""), "{export}");
    }

    #[test]
    fn nothing_recorded_means_nothing_to_warn_about() {
        for recorded in ["", "garbage", "x:abc", "70000:abc"] {
            assert_eq!(nexus_lua_state(recorded, "", 5242, "pw"), NexusLuaState::default(), "{recorded:?}");
        }
    }

    #[test]
    fn the_state_says_which_of_port_and_password_changed() {
        let saved = nexus_lua_fingerprint(5242, "old");
        let same = nexus_lua_state(&saved, "C:/x/Nexus.lua", 5242, "old");
        assert!(same.exported && !same.port_changed && !same.password_changed);
        assert_eq!(same.path, "C:/x/Nexus.lua");
        assert_eq!(same.exported_port, Some(5242));
        let moved = nexus_lua_state(&saved, "", 6000, "old");
        assert!(moved.port_changed && !moved.password_changed);
        let rekeyed = nexus_lua_state(&saved, "", 5242, "new");
        assert!(!rekeyed.port_changed && rekeyed.password_changed);
        let cleared = nexus_lua_state(&saved, "", 5242, "");
        assert!(cleared.password_changed, "removing the password also changes it");
    }

    #[test]
    fn the_fingerprint_never_carries_the_password() {
        let print = nexus_lua_fingerprint(5242, "hunter22");
        assert!(!print.contains("hunter22"));
        assert_eq!(print.len(), "5242:".len() + 16);
    }

    #[test]
    fn the_export_reads_the_password_from_the_settings() {
        let source = include_str!("services.rs");
        let export = &source[source.find("fn export_nexus_lua(settings").expect("export takes the settings")..];
        let export = &export[..export.find("\n}\n").unwrap()];
        assert!(export.contains("\"AccountControl\", \"NexusPassword\""), "{export}");
        // `nexus_lua_for` põe a senha (via `nexus_lua_with_password`) e a porta.
        assert!(export.contains("nexus_lua_for("), "{export}");
    }
}

// Ideia 77 (02/12/2026): o Nexus.lua na pasta autoexec do executor, sempre
// dentro da pasta escolhida, regravado só quando a porta ou a senha mudam, e
// nunca recriado depois que a pessoa o apagou (portão de bb5a7d33).
#[cfg(all(test, feature = "nexus"))]
mod nexus_autoexec_tests {
    use super::*;

    fn temp(tag: &str) -> std::path::PathBuf {
        let nanos = std::time::UNIX_EPOCH.elapsed().map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!("multialt-autoexec-{tag}-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn settings_in(dir: &std::path::Path) -> SettingsStore {
        SettingsStore::new(dir.join("RAMSettings.ini"))
    }

    #[test]
    fn the_folder_must_be_absolute_existing_and_have_an_autoexec() {
        let base = temp("validate");
        let executor = base.join("Exec");
        std::fs::create_dir_all(executor.join("AutoExec")).unwrap();
        std::fs::create_dir_all(base.join("Plain")).unwrap();
        assert!(autoexec_dir_of("").is_err());
        assert!(autoexec_dir_of(r"relative\autoexec").is_err());
        assert!(autoexec_dir_of(&base.join("Missing").to_string_lossy()).is_err());
        assert!(autoexec_dir_of(&base.join("Plain").to_string_lossy()).is_err(), "no autoexec inside: nothing is created");
        assert!(!base.join("Plain").join("autoexec").exists());
        let found = autoexec_dir_of(&format!("\"{}\"", executor.to_string_lossy())).unwrap();
        assert!(found.ends_with("AutoExec"), "{found:?}");
        let direct = autoexec_dir_of(&executor.join("AutoExec").to_string_lossy()).unwrap();
        assert_eq!(direct, found);
        let _ = std::fs::remove_dir_all(&base);
    }

    /// R1 do portão: uma `autoexec` que é junction para outra pasta é recusada,
    /// pelos dois caminhos (a pasta do executor e a própria `autoexec`).
    #[cfg(windows)]
    #[test]
    fn an_autoexec_junction_to_another_folder_is_refused() {
        use std::os::windows::process::CommandExt;
        let base = temp("junction");
        let elsewhere = base.join("Elsewhere");
        let executor = base.join("Exec");
        std::fs::create_dir_all(&elsewhere).unwrap();
        std::fs::create_dir_all(&executor).unwrap();
        let link = executor.join("autoexec");
        let made = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&link)
            .arg(&elsewhere)
            .creation_flags(0x0800_0000)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        if made {
            assert!(autoexec_dir_of(&executor.to_string_lossy()).is_err());
            assert!(autoexec_dir_of(&link.to_string_lossy()).is_err());
            assert!(!elsewhere.join("Nexus.lua").exists());
        }
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn only_nexus_lua_is_written_and_never_over_a_link_or_folder() {
        let base = temp("write");
        let autoexec = std::fs::canonicalize(&base).unwrap();
        let written = write_autoexec_nexus_lua(&autoexec, "-- hi").unwrap();
        assert_eq!(written, autoexec.join("Nexus.lua"));
        assert_eq!(std::fs::read_to_string(&written).unwrap(), "-- hi");
        let names: Vec<_> = std::fs::read_dir(&autoexec).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(names.len(), 1, "nothing else in the folder");
        std::fs::remove_file(&written).unwrap();
        std::fs::create_dir_all(autoexec.join("Nexus.lua")).unwrap();
        assert!(write_autoexec_nexus_lua(&autoexec, "x").is_err(), "a folder named Nexus.lua is left alone");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn the_scan_finds_folders_with_autoexec_one_or_two_levels_down() {
        let base = temp("scan");
        std::fs::create_dir_all(base.join("Zeta").join("autoexec")).unwrap();
        std::fs::create_dir_all(base.join("Volt-v2").join("Volt").join("autoexec")).unwrap();
        std::fs::create_dir_all(base.join("Nothing").join("bin")).unwrap();
        let found = scan_autoexec_folders(&[base.clone(), base.join("missing")], &mut ScanBudget::standard());
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(found.iter().all(|p| p.ends_with("autoexec")));
        let _ = std::fs::remove_dir_all(&base);
    }

    /// B2 do portão: a busca para quando o teto de listagens ou de tempo acaba.
    #[test]
    fn the_scan_stops_at_its_budget() {
        let base = temp("budget");
        for i in 0..30 {
            std::fs::create_dir_all(base.join(format!("Dir{i:02}")).join("autoexec")).unwrap();
        }
        let mut small = ScanBudget { listings_left: 5, entries_per_listing: 300, deadline: std::time::Instant::now() + std::time::Duration::from_secs(5) };
        let found = scan_autoexec_folders(&[base.clone()], &mut small);
        assert_eq!(small.listings_left, 0);
        assert_eq!(found.len(), 4, "one listing for the base, four for its folders: {found:?}");
        let mut late = ScanBudget { listings_left: 1_000, entries_per_listing: 300, deadline: std::time::Instant::now() };
        assert!(scan_autoexec_folders(&[base.clone()], &mut late).is_empty(), "out of time: nothing more");
        let mut narrow = ScanBudget { listings_left: 1_000, entries_per_listing: 3, deadline: std::time::Instant::now() + std::time::Duration::from_secs(5) };
        assert_eq!(scan_autoexec_folders(&[base.clone()], &mut narrow).len(), 3, "each listing reads at most 3 entries");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn the_autoexec_copy_follows_the_port_and_password_and_a_deleted_one_never_comes_back() {
        let base = temp("sync");
        let autoexec = base.join("Exec").join("autoexec");
        std::fs::create_dir_all(&autoexec).unwrap();
        let settings = settings_in(&base);
        assert_eq!(sync_autoexec_nexus_lua(&settings), AutoexecSync::default(), "nothing chosen: nothing written");

        // Escolhida, mas sem o arquivo: só avisa, não cria.
        settings.set("AccountControl", "ExecutorFolder", &autoexec.to_string_lossy()).unwrap();
        let state = sync_autoexec_nexus_lua(&settings);
        assert!(state.missing && !state.rewritten);
        let file = autoexec.join("Nexus.lua");
        assert!(!file.exists(), "a missing file is not recreated");

        // Com o arquivo lá, a troca de porta e de senha regrava.
        std::fs::write(&file, "-- old").unwrap();
        settings.set("AccountControl", "NexusPort", "6100").unwrap();
        assert!(sync_autoexec_nexus_lua(&settings).rewritten);
        assert!(std::fs::read_to_string(&file).unwrap().contains("local NEXUS_HOST = \"localhost:6100\""));
        assert!(!sync_autoexec_nexus_lua(&settings).rewritten, "nothing changed: nothing written");
        std::fs::write(&file, "-- edited by hand").unwrap();
        assert!(!sync_autoexec_nexus_lua(&settings).rewritten, "a hand edit stays while nothing changes");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "-- edited by hand");
        settings.set("AccountControl", "NexusPassword", "pw").unwrap();
        assert!(sync_autoexec_nexus_lua(&settings).rewritten);
        assert!(!std::fs::read_to_string(&file).unwrap().contains(NEXUS_LUA_PASSWORD_LINE), "password written too");

        // A pessoa apagou: fica apagado, mesmo com a senha mudando.
        std::fs::remove_file(&file).unwrap();
        settings.set("AccountControl", "NexusPassword", "pw2").unwrap();
        let state = sync_autoexec_nexus_lua(&settings);
        assert!(state.missing && !state.rewritten);
        assert!(!file.exists());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn the_stored_path_has_no_long_path_prefix() {
        assert_eq!(plain_path(std::path::Path::new(r"\\?\C:\Exec\autoexec")), r"C:\Exec\autoexec");
        assert_eq!(plain_path(std::path::Path::new(r"\\?\UNC\server\share\autoexec")), r"\\server\share\autoexec");
        assert_eq!(plain_path(std::path::Path::new(r"C:\x")), r"C:\x");
    }

    #[test]
    fn the_state_read_every_two_seconds_never_touches_the_disk() {
        let source = include_str!("services.rs");
        let get = &source[source.find("fn get_nexus_lua_state(settings").unwrap()..];
        let get = &get[..get.find("\n}\n").unwrap()];
        assert!(!get.contains("sync_autoexec") && !get.contains("std::fs") && !get.contains("autoexec_dir_of"), "{get}");
        for command in ["async fn find_executor_autoexec_folders(", "async fn install_nexus_lua(", "async fn sync_nexus_lua_autoexec("] {
            assert!(source.contains(command), "{command} runs off the main thread");
        }
    }
}

// O diagnóstico do Setup (ideia 76, 02/12/2026; sem comparação de versão desde 14/12/2026).
#[cfg(all(test, feature = "nexus"))]
mod nexus_diagnosis_tests {
    use super::*;

    #[test]
    fn the_test_uses_the_configured_port_and_says_when_the_server_listens_on_another() {
        assert_eq!(probe_port(Some(6000), 6000), Ok(6000));
        assert!(probe_port(None, 6000).unwrap_err().contains("off"));
        let moved = probe_port(Some(5242), 6000).unwrap_err();
        assert!(moved.contains("5242") && moved.contains("6000") && moved.contains("Restart"), "{moved}");
    }

    #[test]
    fn the_executor_name_is_cleaned_up() {
        use crate::nexus::websocket::shown_executor_for_tests as shown;
        assert_eq!(shown("Volt (v2.1)").as_deref(), Some("Volt (v2.1)"));
        assert_eq!(shown("evil\n\"<script>").as_deref(), Some("evilscript"));
        assert_eq!(shown("   ").as_deref(), None);
        assert_eq!(shown(&"x".repeat(80)).map(|s| s.len()), Some(40));
    }
}
