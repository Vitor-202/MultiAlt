// Comandos Tauri das contas (spec do B01, §8). Nomes, argumentos e o JSON de
// resposta são contrato com a tela e com os scripts do usuário.

/// `<pasta de dados>/AccountData.json`.
pub fn get_account_data_path() -> PathBuf {
    crate::data::settings::get_runtime_data_dir().join("AccountData.json")
}

/// A lista de contas como a tela a recebe: **sem** cookie, senha nem histórico
/// de senhas, só os indicadores (`ScreenAccount`). Auditoria de 19/11/2026,
/// A-03: até aqui o `get_accounts` entregava as credenciais de todas as contas
/// ao WebView.
pub fn accounts_for_screen(store: &AccountStore) -> Result<Vec<ScreenAccount>, String> {
    Ok(store.get_all()?.iter().map(ScreenAccount::from).collect())
}

/// As contas para a tela (e, filtradas de novo, para os scripts do usuário).
/// Nenhuma credencial sai por aqui.
#[tauri::command]
pub fn get_accounts(state: tauri::State<'_, AccountStore>) -> Result<Vec<ScreenAccount>, String> {
    accounts_for_screen(&state)
}

#[cfg(test)]
mod screen_account_tests {
    use super::*;

    const COOKIE: &str = "_|WARNING:-DO-NOT-SHARE-THIS.|_SCREEN-COOKIE-MARKER";
    const PASSWORD: &str = "SCREEN-PASSWORD-MARKER";
    const OLD_PASSWORDS: [&str; 2] = ["SCREEN-OLD-MARKER-1", "SCREEN-OLD-MARKER-2"];
    /// O que nunca vai para a tela, pelo nome que tem no arquivo.
    const SECRET_KEYS: [&str; 3] = ["SecurityToken", "Password", "PasswordHistory"];
    /// O que vai no lugar.
    const INDICATOR_KEYS: [&str; 3] = ["HasCookie", "HasPassword", "PasswordHistoryCount"];

    fn temp_store(tag: &str) -> AccountStore {
        crypto::init();
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        AccountStore::new(std::env::temp_dir().join(format!("ram-screen-{tag}-{nanos}.json")))
    }

    /// Uma conta com todo campo preenchido (nada omitido no JSON).
    fn full_account(user_id: i64) -> Account {
        let mut account = Account::new(COOKIE.to_string(), format!("user{user_id}"), user_id);
        for old in OLD_PASSWORDS.iter().rev() {
            account.replace_password(old);
        }
        account.replace_password(PASSWORD);
        account.alias = "Main".into();
        account.description = "notes".into();
        account.group = "Farm".into();
        account.fields.insert("Note".into(), "hi".into());
        account.browser_tracker_id = "123456789012".into();
        account.human_check_at = Some("2026-11-19T10:00:00Z".into());
        account
    }

    fn screen_json(store: &AccountStore) -> serde_json::Value {
        serde_json::to_value(accounts_for_screen(store).unwrap()).unwrap()
    }

    /// Auditoria de 19/11/2026, A-03: o `get_accounts` entregava ao WebView o
    /// cookie, a senha e o histórico de senhas de todas as contas.
    #[test]
    fn the_account_list_for_the_screen_carries_no_credential() {
        let store = temp_store("no-secret");
        store.add(full_account(1)).unwrap();
        store.add(full_account(2)).unwrap();

        let json = screen_json(&store);
        let text = json.to_string();
        for secret in [COOKIE, PASSWORD, OLD_PASSWORDS[0], OLD_PASSWORDS[1], "SCREEN-COOKIE-MARKER"] {
            assert!(!text.contains(secret), "the screen got a credential: {secret}");
        }
        for account in json.as_array().unwrap() {
            for key in SECRET_KEYS {
                assert!(account.get(key).is_none(), "{key} went to the screen");
            }
        }
    }

    #[test]
    fn the_screen_gets_indicators_in_place_of_the_credentials() {
        let store = temp_store("indicators");
        store.add(full_account(1)).unwrap();
        // Quick Add por nome: sem cookie, sem senha.
        store.add(Account::new(String::new(), "bare".into(), 2)).unwrap();
        // Só espaços não é credencial.
        let mut blank = Account::new("   ".into(), "blank".into(), 3);
        blank.replace_password("  ");
        store.add(blank).unwrap();

        let json = screen_json(&store);
        assert_eq!(json[0]["HasCookie"], true);
        assert_eq!(json[0]["HasPassword"], true);
        assert_eq!(json[0]["PasswordHistoryCount"], 2);
        for index in [1, 2] {
            assert_eq!(json[index]["HasCookie"], false, "account {index}");
            assert_eq!(json[index]["HasPassword"], false, "account {index}");
            assert_eq!(json[index]["PasswordHistoryCount"], 0, "account {index}");
        }
    }

    /// Todo o resto sai igual ao que está no arquivo (a tela devolve a conta no
    /// `update_account`), e um campo novo no `Account` falha aqui até alguém
    /// decidir se ele é segredo ou se vai para a tela.
    #[test]
    fn every_other_field_reaches_the_screen_exactly_as_stored() {
        let store = temp_store("same-fields");
        store.add(full_account(1)).unwrap();
        let stored = serde_json::to_value(store.get_all().unwrap().remove(0)).unwrap();
        let screen = screen_json(&store)[0].clone();

        let mut expected: Vec<String> = stored
            .as_object()
            .unwrap()
            .keys()
            .filter(|key| !SECRET_KEYS.contains(&key.as_str()))
            .cloned()
            .chain(INDICATOR_KEYS.iter().map(|key| key.to_string()))
            .collect();
        expected.sort();
        let mut got: Vec<String> = screen.as_object().unwrap().keys().cloned().collect();
        got.sort();
        assert_eq!(got, expected);
        for key in got.iter().filter(|key| !INDICATOR_KEYS.contains(&key.as_str())) {
            assert_eq!(screen[key], stored[key], "{key}");
        }
    }

    /// O que a tela devolve ao editar (a conta sem credenciais, com os
    /// indicadores) volta a ser a conta inteira: as credenciais são as guardadas.
    #[test]
    fn an_edit_sent_back_by_the_screen_keeps_the_stored_credentials() {
        let store = temp_store("round-trip");
        store.add(full_account(1)).unwrap();
        let mut from_screen = screen_json(&store)[0].clone();
        from_screen["Alias"] = serde_json::json!("Renamed");
        // Uma tela (ou script) que invente credenciais não as grava.
        from_screen["SecurityToken"] = serde_json::json!("forged-cookie");
        from_screen["Password"] = serde_json::json!("forged-password");
        from_screen["PasswordHistory"] = serde_json::json!(["forged-old"]);

        let edited: Account = serde_json::from_value(from_screen).unwrap();
        assert!(apply_screen_edit(&store, edited).unwrap());

        let saved = store.get_all().unwrap().remove(0);
        assert_eq!(saved.alias, "Renamed");
        assert_eq!(saved.security_token, COOKIE);
        assert_eq!(saved.password, PASSWORD);
        assert_eq!(saved.password_history, OLD_PASSWORDS.map(String::from).to_vec());
    }

    /// Conta que não existe não é criada por uma edição (com as credenciais
    /// que a tela mandasse).
    #[test]
    fn an_edit_of_an_account_that_is_not_saved_writes_nothing() {
        let store = temp_store("unknown-edit");
        store.add(full_account(1)).unwrap();
        let ghost = Account::new("forged-cookie".into(), "ghost".into(), 99);
        assert!(!apply_screen_edit(&store, ghost).unwrap());
        assert_eq!(store.get_all().unwrap().len(), 1);
    }

    #[test]
    fn the_command_answers_with_the_screen_list() {
        let source = include_str!("commands.rs");
        let body = source.split("pub fn get_accounts(").nth(1).unwrap_or_default();
        let body = &body[..body.find("\n}\n").unwrap_or(body.len())];
        assert!(body.contains("Result<Vec<ScreenAccount>, String>"), "{body}");
        assert!(body.contains("accounts_for_screen("), "{body}");
        assert!(!body.contains("get_all()"), "{body}");
    }
}

/// Se ficou um arquivo de resgate de uma versão anterior (fiscalização v3,
/// F-08). Só leitura, e só o caminho.
#[tauri::command]
pub fn get_new_accounts_save_state(state: tauri::State<'_, AccountStore>) -> NewAccountsSaveState {
    state.new_accounts_save_state()
}

#[tauri::command]
pub fn save_accounts(state: tauri::State<'_, AccountStore>) -> Result<(), String> {
    state.save()
}

/// Adiciona (ou atualiza, pelo `UserID`) uma conta. A senha só entra direto
/// numa conta **nova**; numa que já existe, `AccountStore::add` a passa por
/// `replace_password` (vazia não apaga a guardada).
#[tauri::command]
pub fn add_account(
    state: tauri::State<'_, AccountStore>,
    security_token: String,
    username: String,
    user_id: i64,
    password: Option<String>,
) -> Result<(), String> {
    let mut account = Account::new(security_token, username, user_id);
    if let Some(password) = password {
        account.password = password;
    }
    state.add(account)
}

/// Conta apagada: o perfil de launch guardado dela (`RAMLaunchProfiles.json`)
/// sai junto. Só no Windows, onde ele existe.
fn forget_launch_profiles_of(user_ids: &[i64]) {
    #[cfg(target_os = "windows")]
    crate::platform::windows::forget_account_launch_profiles(user_ids);
    #[cfg(not(target_os = "windows"))]
    let _ = user_ids;
}

/// Remove uma conta (scripts chamam por este nome). O perfil guardado do site
/// dela (aba Webview) sai junto, à parte e sem nunca falhar a remoção.
#[tauri::command]
pub fn remove_account(
    app: tauri::AppHandle,
    state: tauri::State<'_, AccountStore>,
    user_id: i64,
) -> Result<bool, String> {
    let removed = state.remove(user_id)?;
    if removed {
        forget_launch_profiles_of(&[user_id]);
        crate::roblox_web::forget_accounts(&app, vec![user_id]);
    }
    Ok(removed)
}

/// O lote removido, para o toast poder desfazer.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all(serialize = "camelCase"))]
pub struct RemoveBatchResult {
    pub batch_id: u64,
    pub count: usize,
}

/// Remove um lote numa gravação só e guarda-o para o "Undo" do toast. O
/// `remove_account` (uma conta) continua para scripts e compatibilidade, e não
/// mexe no lote.
///
/// O perfil guardado do site de cada conta removida sai junto, à parte e sem
/// nunca falhar a remoção. Desfazer devolve a conta com o perfil vazio (o
/// cookie dela é plantado de novo ao abrir o site).
#[tauri::command]
pub fn remove_accounts(
    app: tauri::AppHandle,
    state: tauri::State<'_, AccountStore>,
    user_ids: Vec<i64>,
) -> Result<RemoveBatchResult, String> {
    let (batch_id, count) = state.remove_many(&user_ids)?;
    if count > 0 {
        let gone: Vec<i64> = user_ids
            .iter()
            .copied()
            .filter(|&id| matches!(state.account_by_id(id), Ok(None)))
            .collect();
        forget_launch_profiles_of(&gone);
        crate::roblox_web::forget_accounts(&app, gone);
    }
    Ok(RemoveBatchResult { batch_id, count })
}

/// Desfaz o lote `batch_id` de `remove_accounts` (só em memória: fechar o app
/// esquece). Lote já substituído por uma remoção mais nova (toast antigo) é
/// recusado com erro, em vez de desfazer o lote errado.
#[tauri::command]
pub fn undo_remove_accounts(
    state: tauri::State<'_, AccountStore>,
    batch_id: u64,
) -> Result<usize, String> {
    state.undo_remove(batch_id)
}

/// `General.GroupOrder` depois de renomear `from` para `to`, ou `None` quando
/// não há o que mudar (sem ordem manual, valor estragado, grupo fora da lista).
///
/// O nome novo fica **na posição do antigo**. Se `to` já estava na ordem (é uma
/// junção de grupos), o antigo só sai: o grupo de destino fica onde estava.
/// O valor é JSON, como o frontend grava (`serializeGroupOrder`).
pub fn rename_group_in_order(raw: &str, from: &str, to: &str) -> Option<String> {
    let order: Vec<String> = serde_json::from_str(raw).ok()?;
    let position = order.iter().position(|g| g == from)?;
    let mut next = order;
    if next.iter().any(|g| g == to) {
        next.remove(position);
    } else {
        next[position] = to.to_string();
    }
    serde_json::to_string(&next).ok()
}

/// `General.GroupColors` (um JSON `{"grupo":"#rrggbb"}`) depois de renomear
/// `from` para `to`: a cor vai com o grupo. Se `to` já tem cor (junção de
/// grupos), a do destino fica. `None` quando não há o que mudar.
pub fn rename_group_in_colors(raw: &str, from: &str, to: &str) -> Option<String> {
    let mut colors: std::collections::BTreeMap<String, String> = serde_json::from_str(raw).ok()?;
    let color = colors.remove(from)?;
    colors.entry(to.to_string()).or_insert(color);
    serde_json::to_string(&colors).ok()
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RenameGroupResult {
    pub renamed: usize,
    /// O `General.GroupColors` novo, quando a cor do grupo foi junto.
    pub group_colors: Option<String>,
    /// O `General.GroupDefaults` novo, quando os padrões do grupo foram junto
    /// (group_defaults.rs). Sem pô-lo nas settings em memória, a próxima
    /// edição na tela gravaria o mapa com o nome antigo de volta.
    pub group_defaults: Option<String>,
    /// O `General.GroupOrder` novo, quando mudou e foi gravado; o frontend o
    /// põe nas settings em memória sem reler o INI.
    pub group_order: Option<String>,
}

/// Renomeia um grupo (ou junta-o a outro já existente): as contas, numa gravação
/// só, e a entrada dele em `General.GroupOrder`. O grupo `Default` não se
/// renomeia. O estado "colapsado" dos grupos vive só na tela e é migrado lá.
#[tauri::command]
pub fn rename_group(
    state: tauri::State<'_, AccountStore>,
    settings: tauri::State<'_, crate::data::settings::SettingsStore>,
    presets: tauri::State<'_, crate::data::launch_presets::LaunchPresetStore>,
    from: String,
    to: String,
) -> Result<RenameGroupResult, String> {
    let to = to.trim().to_string();
    let renamed = state.rename_group(&from, &to)?;
    let mut group_order = None;
    let mut group_colors = None;
    let mut group_defaults = None;
    if renamed > 0 {
        let raw_defaults = settings.get_string("General", GROUP_DEFAULTS_KEY);
        if let Some(next) = rename_group_in_defaults(&raw_defaults, &from, &to) {
            match settings.set("General", GROUP_DEFAULTS_KEY, &next) {
                Ok(()) => group_defaults = Some(next),
                Err(e) => eprintln!("Não foi possível gravar os padrões do grupo renomeado: {}", e),
            }
        }
        let raw_colors = settings.get_string("General", "GroupColors");
        if let Some(next) = rename_group_in_colors(&raw_colors, &from, &to) {
            if settings.set("General", "GroupColors", &next).is_ok() {
                group_colors = Some(next);
            }
        }
        let raw = settings.get_string("General", "GroupOrder");
        if let Some(next) = rename_group_in_order(&raw, &from, &to) {
            // Falhar aqui não desfaz o rename: o grupo só perde o lugar da ordem
            // manual e vai para o fim, como um grupo novo.
            match settings.set("General", "GroupOrder", &next) {
                Ok(()) => group_order = Some(next),
                Err(e) => eprintln!("Não foi possível gravar a ordem dos grupos: {}", e),
            }
        }
        // Presets de grupo seguem o nome novo: sem isto o preset guarda o nome
        // antigo e o launch dele falha com "Group ... has no accounts". Falhar
        // aqui não desfaz o rename das contas (que é o principal), só vira log.
        if let Err(e) = presets.rename_group(&from, &to) {
            eprintln!("Não foi possível atualizar os presets do grupo renomeado: {}", e);
        }
    }
    Ok(RenameGroupResult {
        renamed,
        group_colors,
        group_defaults,
        group_order,
    })
}

/// Grava uma edição feita na tela (apelido, grupo, campos). Credenciais
/// nunca vêm da tela: cookie, senha e histórico são os guardados.
#[tauri::command]
pub fn update_account(state: tauri::State<'_, AccountStore>, account: Account) -> Result<bool, String> {
    apply_screen_edit(&state, account)
}

/// Define a conta principal (no máximo uma): `Some(id)` marca essa e limpa as
/// outras, `None` limpa todas. `false` quando o id não existe. Não mexe em credencial.
#[tauri::command]
pub fn set_main_account(state: tauri::State<'_, AccountStore>, user_id: Option<i64>) -> Result<bool, String> {
    state.set_main_account(user_id)
}

/// A edição que veio da tela, gravada com as credenciais **guardadas**. A tela
/// nem as recebe mais (`ScreenAccount`); o que vier no lugar delas (tela velha,
/// script) é descartado. Conta que não existe não é criada (`false`).
///
/// A troca acontece dentro do lock da lista (F-09): uma troca de senha que caia
/// durante a edição não é desfeita.
fn apply_screen_edit(store: &AccountStore, account: Account) -> Result<bool, String> {
    store.update_keeping_credentials(account)
}

/// Destranca o cofre com a senha da tela. Com `remember_hours` > 0, guarda a
/// senha para o "lembrar de mim" (só depois de ela ter aberto o cofre); sem,
/// esquece qualquer lembrete.
#[tauri::command]
pub fn unlock_accounts(
    state: tauri::State<'_, AccountStore>,
    password: String,
    remember_hours: Option<u64>,
) -> Result<(), String> {
    state.load_with_password(&password)?;
    // Ao abrir com o cofre trancado a poda das regras de grupo esperou (auditoria G2).
    state.notify_groups_loaded();

    // Só depois de destrancar: guardar uma senha que não abre nada seria pior
    // que não guardar nada.
    match remember_hours {
        Some(hours) if hours > 0 => {
            if let Err(e) = remember(&password, hours) {
                // O unlock valeu; o lembrete é conveniência.
                eprintln!("Não foi possível lembrar a senha: {}", e);
            }
        }
        _ => forget(),
    }
    Ok(())
}

/// Destranca com a senha lembrada, se houver uma válida.
///
/// Devolve `false` quando não há lembrete — a UI mostra a tela de senha. Um
/// lembrete que não destranca mais (senha trocada por fora, arquivo de outra
/// instalação) é **apagado**, para não ficar tentando para sempre.
#[tauri::command]
pub fn try_remembered_unlock(state: tauri::State<'_, AccountStore>) -> Result<bool, String> {
    let Some(password) = remembered_password() else {
        return Ok(false);
    };
    match state.load_with_password(&password) {
        Ok(()) => {
            state.notify_groups_loaded();
            Ok(true)
        }
        Err(_) => {
            forget();
            Ok(false)
        }
    }
}

/// Estado da caixa "lembrar de mim" para a tela de senha.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RememberState {
    /// `false` fora do Windows: sem proteção do SO, a caixa não aparece.
    pub supported: bool,
    /// Há um lembrete guardado agora.
    pub active: bool,
    pub default_hours: u64,
}

#[tauri::command]
pub fn remembered_unlock_state() -> RememberState {
    RememberState {
        supported: can_remember(),
        active: can_remember() && remembered_unlock_path().exists(),
        default_hours: REMEMBER_DEFAULT_HOURS,
    }
}

#[tauri::command]
pub fn forget_remembered_unlock() -> Result<(), String> {
    forget();
    Ok(())
}

/// "Pass Lock": o cofre é protegido por senha do usuário.
#[tauri::command]
pub fn is_accounts_encrypted(state: tauri::State<'_, AccountStore>) -> Result<bool, String> {
    state.has_user_password()
}

/// A tela de senha tem que aparecer.
#[tauri::command]
pub fn needs_password(state: tauri::State<'_, AccountStore>) -> Result<bool, String> {
    state.needs_password()
}
/// Problema com o `AccountData.key` que o usuário precisa ver **hoje**.
///
/// `eprintln!` numa build GUI não vai a lugar nenhum, e um `.key` ilegível é
/// justamente o defeito que passa o dia inteiro invisível — a chave mestra está
/// em memória, tudo funciona — para virar lockout no boot seguinte. Este comando
/// é o que leva isso à tela.
#[tauri::command]
pub fn vault_key_warning(state: tauri::State<'_, AccountStore>) -> Option<VaultKeyWarning> {
    state.vault_key_warning()
}

/// Evento com cada mudança do aviso do `.key`. Payload: o aviso, ou `null`
/// quando ele sumiu. O frontend ouve pelo mesmo nome (`src/types.ts`).
pub const VAULT_KEY_WARNING_EVENT: &str = "vault-key-warning-changed";

/// Leva à janela, **na hora**, cada mudança do aviso do `.key`.
///
/// O comando `vault_key_warning` só responde quando a UI pergunta, e ela só
/// pergunta no boot, ao recarregar contas e quando trocar a criptografia falha.
/// Gravador de fundo não passa por nada disso: com o Auto Rejoin a noite inteira,
/// o `.key` que ficava ruim de madrugada virava aviso só no backend, e o dono
/// descobria no boot seguinte — o lockout que a faixa existe para evitar.
///
/// A thread é dela, e fala com o Tauri **fora** de qualquer lock do store: o
/// aviso muda dentro de `save_locked`, que roda segurando o lock de contas, e um
/// comando síncrono na thread principal (restaurar backup) pode estar esperando
/// justamente esse lock. O store só enfileira no canal, o que nunca bloqueia.
pub fn forward_vault_key_warning(app: &tauri::AppHandle, store: &AccountStore) {
    use tauri::Emitter;

    let changes = store.watch_key_warning();
    let app = app.clone();
    let spawned = std::thread::Builder::new()
        .name("vault-key-warning".to_string())
        .spawn(move || {
            for warning in changes {
                let _ = app.emit(VAULT_KEY_WARNING_EVENT, warning);
            }
        });
    if let Err(e) = spawned {
        // Sem a thread a faixa volta a ser lida só quando a UI pergunta; o app
        // segue funcionando.
        eprintln!("Não foi possível acompanhar o aviso da chave do vault: {}", e);
    }
}

/// Por que a última gravação do `AccountData.json` falhou (faixa vermelha,
/// `AccountSaveBanner`). `None` = a última gravação deu certo.
#[tauri::command]
pub fn account_save_failure(state: tauri::State<'_, AccountStore>) -> Option<AccountSaveFailure> {
    state.account_save_failure()
}

/// "Retry" da faixa vermelha: grava a lista de novo agora.
#[tauri::command]
pub fn retry_account_save(state: tauri::State<'_, AccountStore>) -> Result<(), String> {
    state.retry_save_now()
}

/// Evento com cada mudança da falha de gravação. Payload: a falha, ou `null`
/// quando voltou a gravar. O frontend ouve pelo mesmo nome (`src/types.ts`).
pub const ACCOUNT_SAVE_FAILURE_EVENT: &str = "account-save-failure-changed";

/// Leva à janela cada mudança da falha de gravação e liga o vigia que tenta de
/// novo (`retry_save_if_due`). Threads próprias, fora dos locks do store, pelo
/// mesmo motivo de `forward_vault_key_warning`.
pub fn watch_account_saves(app: &tauri::AppHandle, store: &AccountStore) {
    use tauri::{Emitter, Manager};

    let changes = store.watch_save_failure();
    let window = app.clone();
    let forwarded = std::thread::Builder::new()
        .name("account-save-failure".to_string())
        .spawn(move || {
            for failure in changes {
                let _ = window.emit(ACCOUNT_SAVE_FAILURE_EVENT, failure);
            }
        });
    if let Err(e) = forwarded {
        eprintln!("Could not follow failed account saves: {e}");
    }

    let watchdog = app.clone();
    let spawned = std::thread::Builder::new()
        .name("account-save-watchdog".to_string())
        .spawn(move || loop {
            std::thread::sleep(std::time::Duration::from_secs(2));
            let store = watchdog.state::<AccountStore>();
            if let Some(Err(e)) = store.retry_save_if_due(std::time::Instant::now()) {
                eprintln!("Account file still not saved: {e}");
            }
        });
    if let Err(e) = spawned {
        eprintln!("Could not start the account save watchdog: {e}");
    }
}

/// Troca o método de proteção: `Some(senha)` = Pass Lock, `None` = chave do
/// aparelho. Deu certo: a senha lembrada (se houver) deixa de valer.
#[tauri::command]
pub fn set_encryption_password(
    state: tauri::State<'_, AccountStore>,
    password: Option<String>,
) -> Result<(), String> {
    state.set_password(password.as_deref())?;
    forget();
    Ok(())
}
/// Tentativas erradas seguidas na tela "trancado por inatividade" (ideia 27)
/// e até quando a próxima fica recusada.
struct AppLockAttempts {
    failures: u32,
    blocked_until: Option<std::time::Instant>,
}

static APP_LOCK_ATTEMPTS: Mutex<AppLockAttempts> = Mutex::new(AppLockAttempts {
    failures: 0,
    blocked_until: None,
});

/// Espera depois de `failures` senhas erradas seguidas: as três primeiras são
/// livres (dedo errado), depois 5 s dobrando até 60 s.
fn app_lock_retry_delay_secs(failures: u32) -> u64 {
    if failures < 3 {
        return 0;
    }
    let doublings = (failures - 3).min(4);
    (5u64 << doublings).min(60)
}

/// Destranca a tela de inatividade. **Só confere a senha** — não relê as
/// contas, não troca a sessão, não para nada que esteja rodando.
#[tauri::command]
pub fn verify_app_password(state: tauri::State<'_, AccountStore>, password: String) -> Result<(), String> {
    check_app_password(&APP_LOCK_ATTEMPTS, std::time::Instant::now(), |p| state.verify_password(p), &password)
}

/// Erro do export legível quando o app tem senha e ela não veio: a tela pede
/// a senha e manda de novo.
pub const APP_PASSWORD_REQUIRED: &str = "APP_PASSWORD_REQUIRED";

/// Antes de um export que põe senhas e cookies num arquivo legível (o `.txt`
/// das contas dos backups): com senha no app, só sai com ela. Mesma conferência
/// (e o mesmo limite de tentativas) da tela de inatividade; sem senha no app
/// não há o que pedir.
pub fn confirm_app_password(state: &AccountStore, password: Option<&str>) -> Result<(), String> {
    confirm_app_password_with(
        &APP_LOCK_ATTEMPTS,
        state.has_user_password()?,
        |p| state.verify_password(p),
        password,
    )
}

fn confirm_app_password_with(
    attempts: &Mutex<AppLockAttempts>,
    has_password: bool,
    verify: impl Fn(&str) -> Result<bool, String>,
    password: Option<&str>,
) -> Result<(), String> {
    if !has_password {
        return Ok(());
    }
    match password.filter(|p| !p.trim().is_empty()) {
        Some(p) => check_app_password(attempts, std::time::Instant::now(), verify, p),
        None => Err(APP_PASSWORD_REQUIRED.to_string()),
    }
}

fn check_app_password(
    attempts: &Mutex<AppLockAttempts>,
    now: std::time::Instant,
    verify: impl Fn(&str) -> Result<bool, String>,
    password: &str,
) -> Result<(), String> {
    let mut slot = attempts.lock().map_err(|e| e.to_string())?;
    if let Some(until) = slot.blocked_until {
        if now < until {
            let wait = until.duration_since(now).as_secs().max(1);
            return Err(format!("Too many wrong passwords. Wait {wait} seconds and try again."));
        }
    }
    if verify(password)? {
        slot.failures = 0;
        slot.blocked_until = None;
        return Ok(());
    }
    slot.failures = slot.failures.saturating_add(1);
    let delay = app_lock_retry_delay_secs(slot.failures);
    slot.blocked_until = (delay > 0).then(|| now + std::time::Duration::from_secs(delay));
    Err("Wrong password.".to_string())
}

#[cfg(test)]
mod app_lock_command_tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn fresh() -> Mutex<AppLockAttempts> {
        Mutex::new(AppLockAttempts { failures: 0, blocked_until: None })
    }

    #[test]
    fn the_wait_grows_after_three_wrong_passwords_and_has_a_ceiling() {
        assert_eq!(app_lock_retry_delay_secs(0), 0);
        assert_eq!(app_lock_retry_delay_secs(2), 0);
        assert_eq!(app_lock_retry_delay_secs(3), 5);
        assert_eq!(app_lock_retry_delay_secs(4), 10);
        assert_eq!(app_lock_retry_delay_secs(5), 20);
        assert_eq!(app_lock_retry_delay_secs(7), 60);
        assert_eq!(app_lock_retry_delay_secs(500), 60);
    }

    #[test]
    fn a_wrong_password_is_refused_and_the_right_one_unlocks() {
        let attempts = fresh();
        let verify = |p: &str| Ok(p == "certa");
        let now = Instant::now();
        assert_eq!(check_app_password(&attempts, now, verify, "errada"), Err("Wrong password.".into()));
        assert_eq!(check_app_password(&attempts, now, verify, "certa"), Ok(()));
        assert_eq!(attempts.lock().unwrap().failures, 0, "success resets the count");
    }

    #[test]
    fn while_waiting_even_the_right_password_is_refused() {
        let attempts = fresh();
        let verify = |p: &str| Ok(p == "certa");
        let now = Instant::now();
        for _ in 0..3 {
            let _ = check_app_password(&attempts, now, verify, "errada");
        }
        let err = check_app_password(&attempts, now + Duration::from_secs(1), verify, "certa").unwrap_err();
        assert!(err.contains("Wait"), "{err}");
        assert_eq!(
            check_app_password(&attempts, now + Duration::from_secs(6), verify, "certa"),
            Ok(())
        );
    }

    /// O `.txt` das contas dos backups: com senha no app, sem ela não sai, e
    /// errada conta no mesmo limite da tela de inatividade. Sem senha no app,
    /// nada é pedido.
    #[test]
    fn a_readable_export_needs_the_app_password_only_when_there_is_one() {
        let attempts = fresh();
        let verify = |p: &str| Ok(p == "certa");
        assert_eq!(confirm_app_password_with(&attempts, false, verify, None), Ok(()));
        assert_eq!(
            confirm_app_password_with(&attempts, true, verify, None),
            Err(APP_PASSWORD_REQUIRED.into())
        );
        assert_eq!(
            confirm_app_password_with(&attempts, true, verify, Some("  ")),
            Err(APP_PASSWORD_REQUIRED.into())
        );
        assert_eq!(
            confirm_app_password_with(&attempts, true, verify, Some("errada")),
            Err("Wrong password.".into())
        );
        assert_eq!(attempts.lock().unwrap().failures, 1);
        assert_eq!(confirm_app_password_with(&attempts, true, verify, Some("certa")), Ok(()));
    }

    #[test]
    fn a_vault_without_a_password_reports_the_error() {
        let attempts = fresh();
        let err = check_app_password(&attempts, Instant::now(), |_| Err("No app password is set.".into()), "x");
        assert_eq!(err, Err("No app password is set.".into()));
    }
}

#[tauri::command]
pub fn reorder_accounts(state: tauri::State<'_, AccountStore>, user_ids: Vec<i64>) -> Result<(), String> {
    state.reorder(&user_ids)
}

/// "Import Old Account Data": `file_data` são os bytes do arquivo escolhido.
#[tauri::command]
pub fn import_old_account_data(
    state: tauri::State<'_, AccountStore>,
    file_data: Vec<u8>,
    password: Option<String>,
) -> Result<OldAccountImportSummary, String> {
    state.import_old_account_data(&file_data, password.as_deref())
}

/// Nome do arquivo do export protegido. Começa com `AccountData` e termina em
/// `.json` de propósito: é o que o "Import AccountData.json" aceita
/// (`isAccountDataFileName` no [ImportDialog.tsx]).
fn account_export_file_name(now: chrono::DateTime<chrono::Local>) -> String {
    format!("AccountData-export-{}.json", now.format("%Y%m%d-%H%M%S"))
}

/// Nome do export **sem** senha: o mesmo começo (o import aceita) e o aviso no
/// nome, para quem achar o arquivo na pasta saber que ele não é protegido.
fn unprotected_account_export_file_name(now: chrono::DateTime<chrono::Local>) -> String {
    format!("AccountData-export-unprotected-{}.json", now.format("%Y%m%d-%H%M%S"))
}

/// Grava um export em `<pasta de dados>/exports/` e abre o Explorer com o
/// arquivo selecionado — o mesmo caminho do export do histórico; o app não tem
/// diálogo de salvar. Devolve o caminho.
pub fn save_account_export(data: &[u8], file_name: String) -> Result<String, String> {
    let dir = crate::data::settings::get_runtime_data_dir().join("exports");
    let path = write_export_file(&dir, data, &file_name)?;
    #[cfg(target_os = "windows")]
    {
        // `raw_arg` com aspas (reveal_in_explorer): com `arg` o Explorer abria Documentos quando o caminho tinha espaço.
        let _ = crate::platform::windows::reveal_in_explorer(&dir, Some(&path));
    }
    Ok(path.display().to_string())
}

/// Grava o export em `dir` sem nunca sobrescrever outro (decisão D9): dois
/// exports no mesmo segundo ganham `-2`, `-3`... antes da extensão (o nome
/// continua começando com `AccountData` e terminando em `.json`, como o import
/// pede; o `.txt` das contas dos backups segue a mesma regra). Temporário com
/// `fsync` e troca atômica: um export pela metade nunca fica com o nome final.
pub fn write_export_file(dir: &std::path::Path, data: &[u8], file_name: &str) -> Result<PathBuf, String> {
    fs::create_dir_all(dir).map_err(|e| format!("Could not create the exports folder: {e}"))?;
    let (stem, extension) = file_name.rsplit_once('.').unwrap_or((file_name, "json"));
    let mut path = dir.join(file_name);
    let mut copy = 2u32;
    while path.exists() {
        path = dir.join(format!("{stem}-{copy}.{extension}"));
        copy += 1;
    }
    let temp = path.with_extension(format!("{extension}.tmp"));
    crate::data::versions::write_all_synced(&temp, data).map_err(|e| {
        let _ = fs::remove_file(&temp);
        format!("Could not save the file: {e}")
    })?;
    crate::data::versions::atomic_replace(&temp, &path).map_err(|e| {
        let _ = fs::remove_file(&temp);
        format!("Could not save the file: {e}")
    })?;
    Ok(path)
}

/// "Export accounts" protegido (ideia 38): as contas cifradas com a senha
/// escolhida agora.
///
/// `async` para o Argon2 (128 MiB) não rodar na thread da janela.
#[tauri::command(async)]
pub fn export_accounts_with_password(
    state: tauri::State<'_, AccountStore>,
    password: String,
) -> Result<String, String> {
    let data = state.export_with_password(&password)?;
    save_account_export(&data, account_export_file_name(chrono::Local::now()))
}

/// "Export accounts" **sem** senha (pedido do dono, 13/11/2026): o
/// `AccountData.json` em texto puro, que volta pelo "Import Old Account Data"
/// sem pedir nada. Não recebe senha nenhuma; a tela avisa e confirma antes.
#[tauri::command(async)]
pub fn export_accounts_without_password(
    state: tauri::State<'_, AccountStore>,
) -> Result<String, String> {
    let data = state.export_without_password()?;
    save_account_export(&data, unprotected_account_export_file_name(chrono::Local::now()))
}

#[cfg(test)]
mod account_export_command_tests {
    use super::*;

    /// O import recusa qualquer arquivo cujo nome não comece com `AccountData`;
    /// um export que ele não aceitasse seria um arquivo que ninguém abre.
    #[test]
    fn the_export_file_name_is_one_the_import_accepts() {
        let now = chrono::TimeZone::with_ymd_and_hms(&chrono::Local, 2026, 10, 15, 9, 5, 7).unwrap();
        let name = account_export_file_name(now);
        assert_eq!(name, "AccountData-export-20261015-090507.json");
        assert!(name.to_lowercase().starts_with("accountdata"));
        assert!(name.ends_with(".json"));
    }

    #[test]
    fn the_export_command_is_registered() {
        let lib = include_str!("../../lib.rs");
        assert!(lib.contains("data::accounts::export_accounts_with_password"));
        assert!(lib.contains("data::accounts::export_accounts_without_password"));
    }

    /// O arquivo sem senha também tem que passar no import, e o nome avisa quem
    /// o achar na pasta que ele não é protegido.
    #[test]
    fn the_unprotected_export_file_name_says_so_and_the_import_accepts_it() {
        let now = chrono::TimeZone::with_ymd_and_hms(&chrono::Local, 2026, 11, 13, 9, 5, 7).unwrap();
        let name = unprotected_account_export_file_name(now);
        assert_eq!(name, "AccountData-export-unprotected-20261113-090507.json");
        assert!(name.to_lowercase().starts_with("accountdata"));
        assert!(name.ends_with(".json"));
        assert_ne!(name, account_export_file_name(now));
    }
}

#[cfg(test)]
mod group_order_rename_tests {
    use super::*;

    #[test]
    fn the_new_name_takes_the_old_place_in_the_manual_order() {
        assert_eq!(
            rename_group_in_order(r#"["Zeta","Alts, velhas","Farm"]"#, "Alts, velhas", "Bots"),
            Some(r#"["Zeta","Bots","Farm"]"#.to_string())
        );
    }

    #[test]
    fn merging_into_a_group_already_in_the_order_drops_the_old_entry() {
        assert_eq!(
            rename_group_in_order(r#"["Zeta","Alts","Farm"]"#, "Alts", "Farm"),
            Some(r#"["Zeta","Farm"]"#.to_string())
        );
    }

    #[test]
    fn nothing_changes_without_a_manual_order_or_with_a_broken_one() {
        assert_eq!(rename_group_in_order("", "Alts", "Bots"), None);
        assert_eq!(rename_group_in_order("[]", "Alts", "Bots"), None);
        assert_eq!(rename_group_in_order(r#"["Farm"]"#, "Alts", "Bots"), None);
        assert_eq!(rename_group_in_order("not json", "Alts", "Bots"), None);
        assert_eq!(rename_group_in_order(r#"{"a":1}"#, "Alts", "Bots"), None);
    }

    #[test]
    fn non_ascii_names_stay_readable() {
        assert_eq!(
            rename_group_in_order(r#"["Ação"]"#, "Ação", "Contas é"),
            Some(r#"["Contas é"]"#.to_string())
        );
    }

    // A cor da barra de título do grupo (General.GroupColors) vai junto.
    #[test]
    fn the_group_color_follows_the_rename() {
        assert_eq!(
            rename_group_in_colors(r##"{"Farm":"#112233","Main":"#445566"}"##, "Farm", "Bots"),
            Some(r##"{"Bots":"#112233","Main":"#445566"}"##.to_string())
        );
    }

    #[test]
    fn merging_into_a_colored_group_keeps_the_color_of_the_destination() {
        assert_eq!(
            rename_group_in_colors(r##"{"Farm":"#112233","Main":"#445566"}"##, "Farm", "Main"),
            Some(r##"{"Main":"#445566"}"##.to_string())
        );
    }

    #[test]
    fn merging_into_an_uncolored_group_hands_over_the_color() {
        assert_eq!(
            rename_group_in_colors(r##"{"Farm":"#112233"}"##, "Farm", "Main"),
            Some(r##"{"Main":"#112233"}"##.to_string())
        );
    }

    #[test]
    fn a_group_without_a_color_or_a_broken_setting_changes_nothing() {
        assert_eq!(rename_group_in_colors("", "Farm", "Bots"), None);
        assert_eq!(rename_group_in_colors("{}", "Farm", "Bots"), None);
        assert_eq!(rename_group_in_colors(r##"{"Main":"#445566"}"##, "Farm", "Bots"), None);
        assert_eq!(rename_group_in_colors("not json", "Farm", "Bots"), None);
    }

    #[test]
    fn the_rename_command_is_registered() {
        let lib = include_str!("../../lib.rs");
        assert!(lib.contains("data::accounts::rename_group,"));
    }
}

#[cfg(test)]
mod account_remove_command_tests {
    /// Conta apagada não deixa o perfil de launch dela no arquivo (os dois comandos).
    #[test]
    fn both_remove_commands_forget_the_saved_launch_profile() {
        let source = include_str!("commands.rs");
        for name in ["pub fn remove_account(", "pub fn remove_accounts("] {
            let body = &source[source.find(name).unwrap()..];
            let body = &body[..body.find("
}
").unwrap()];
            assert!(body.contains("forget_launch_profiles_of("), "{name}");
        }
    }

    /// O "Undo" do toast depende dos dois comandos estarem na ponte.
    #[test]
    fn the_batch_remove_and_undo_commands_are_registered() {
        let lib = include_str!("../../lib.rs");
        assert!(lib.contains("data::accounts::remove_accounts,"));
        assert!(lib.contains("data::accounts::undo_remove_accounts,"));
        assert!(lib.contains("data::accounts::remove_account,"), "o comando antigo continua");
    }
}

#[cfg(test)]
mod vault_key_warning_event_tests {
    /// **A2 do checkup.** O canal do store (`watch_key_warning`) não vale nada se
    /// ninguém o ligar à janela. O `setup` do Tauri é o lugar que tem um
    /// `AppHandle` antes de qualquer gravação de fundo começar (Auto Rejoin,
    /// Watcher e servidor HTTP só existem depois dele).
    #[test]
    fn the_app_setup_forwards_every_warning_change_to_the_window() {
        let lib = include_str!("../../lib.rs");
        let setup = lib
            .split(".setup(|app|")
            .nth(1)
            .expect("lib.rs sem o .setup(|app| ...) do Tauri");
        assert!(
            setup.contains("forward_vault_key_warning("),
            "o aviso de uma gravação de fundo não chega à janela: o setup não liga o canal"
        );
    }

    /// RAM+ item B: a faixa de gravação que falhou e o vigia nascem no setup, e
    /// o fechamento do app grava o que estiver pendente antes de sair.
    #[test]
    fn the_app_setup_watches_saves_and_the_exit_flushes_them() {
        let lib = include_str!("../../lib.rs");
        let setup = lib.split(".setup(|app|").nth(1).expect("lib.rs sem o .setup(|app| ...)");
        assert!(setup.contains("watch_account_saves("), "no banner/watchdog wired in setup");
        let exit = lib.split("fn on_app_exit(").nth(1).expect("on_app_exit");
        let body = &exit[..exit.find("
}
").expect("end of on_app_exit")];
        assert!(body.contains("flush_accounts_on_exit(app)"), "{body}");
    }
}

#[cfg(test)]
mod account_path_tests {
    use super::*;

    #[test]
    fn get_account_data_path_lives_in_the_runtime_data_dir() {
        // Deixou de ser "ao lado do exe": os dados agora ficam no perfil do
        // usuário, para o executável poder ser movido de pasta.
        let path = get_account_data_path();
        assert_eq!(
            path.file_name().and_then(|n| n.to_str()),
            Some("AccountData.json")
        );
        assert!(path.is_absolute(), "{}", path.display());
        assert_eq!(
            path.parent(),
            Some(crate::data::settings::get_runtime_data_dir().as_path())
        );
        assert_eq!(get_account_data_path(), path, "the path is stable");
    }
}

/// Importar senhas de um CSV: a prévia. Não grava nada e não devolve senha
/// nenhuma (ver `password_import.rs`).
#[tauri::command]
pub fn preview_password_import(state: tauri::State<'_, AccountStore>, csv: String) -> Result<Vec<PasswordImportRow>, String> {
    state.preview_password_import(&csv)
}

/// Importar senhas de um CSV: grava as contas confirmadas na prévia, com o
/// casamento refeito agora e cada troca por `replace_password`.
#[tauri::command]
pub fn apply_password_import(
    state: tauri::State<'_, AccountStore>,
    csv: String,
    user_ids: Vec<i64>,
) -> Result<PasswordImportSummary, String> {
    state.apply_password_import(&csv, &user_ids)
}

/// Decisões da reescrita do B01 que mudam os comandos de conta.
#[cfg(test)]
mod b01_decision_tests_commands {
    use super::*;

    /// D9: dois exports no mesmo segundo não se sobrescrevem, e nenhum
    /// temporário sobra.
    #[test]
    fn d9_exports_never_overwrite_each_other_and_leave_no_temp_file() {
        let clock = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!("ram-b01-d9-{clock}"));
        let name = "AccountData-export-20261116-102030.json";
        let first = write_export_file(&dir, b"first", name).unwrap();
        let second = write_export_file(&dir, b"second", name).unwrap();
        let third = write_export_file(&dir, b"third", name).unwrap();
        assert_eq!(first.file_name().unwrap(), name);
        assert_eq!(second.file_name().unwrap(), "AccountData-export-20261116-102030-2.json");
        assert_eq!(third.file_name().unwrap(), "AccountData-export-20261116-102030-3.json");
        assert_eq!(fs::read(&first).unwrap(), b"first");
        assert_eq!(fs::read(&second).unwrap(), b"second");
        // O `.txt` das contas dos backups: a cópia ganha o número antes do `.txt`.
        let txt = "MultiAlt-backup-accounts-unprotected-20261116-102030.txt";
        assert_eq!(write_export_file(&dir, b"a", txt).unwrap().file_name().unwrap(), txt);
        assert_eq!(
            write_export_file(&dir, b"b", txt).unwrap().file_name().unwrap(),
            "MultiAlt-backup-accounts-unprotected-20261116-102030-2.txt"
        );
        let leftovers = fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .count();
        assert_eq!(leftovers, 0);
        let _ = fs::remove_dir_all(dir);
    }
}
