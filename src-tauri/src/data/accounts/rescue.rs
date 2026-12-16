// Conta criada e não guardada (fiscalização v3, F-08, 21/11/2026).
//
// O criador de contas e o gerador fazem a conta nascer no Roblox **antes** de
// gravá-la. Se a gravação falha nesse ponto (gravação trancada depois de
// restaurar um backup, cofre que não abriu, antivírus segurando o arquivo), a
// senha só existia na memória e se perdia: conta criada pelo app não tem
// e-mail, então ela não volta por nenhum caminho.
//
// Duas defesas:
// - antes de começar um lote, `ensure_new_accounts_can_be_saved` recusa o
//   início quando a gravação já está recusando;
// - se mesmo assim a gravação falhar com a conta já criada,
//   `rescue_unsaved_account` grava usuário, senha e cookie num arquivo de
//   resgate em texto puro ao lado do `AccountData.json`
//   (`AccountData.unsaved-accounts.txt`, uma linha `usuario:senha:cookie` que o
//   Import Accounts › Import with cookies aceita de volta) **antes** de a tela
//   mostrar o erro, e devolve o que a tela precisa para mostrar usuário e senha.

/// Frase fixa do backend quando um lote nem começa porque as contas não podem
/// ser gravadas agora. A tela a troca pela tradução (`src/utils/unsavedAccounts.ts`
/// lê esta constante do fonte).
pub const NEW_ACCOUNTS_CANNOT_BE_SAVED: &str =
    "Account creation failed to start: new accounts can't be saved right now. Restart the app, then try again.";

/// Sufixo do arquivo de resgate: `AccountData.json` → `AccountData.unsaved-accounts.txt`.
pub const UNSAVED_ACCOUNTS_EXTENSION: &str = "unsaved-accounts.txt";

/// Uma conta que nasceu no Roblox e não entrou na lista. Vai para a tela (evento
/// `account-not-saved`) com usuário e senha; o cookie fica só no arquivo de
/// resgate, nunca no evento.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnsavedAccount {
    pub username: String,
    pub password: String,
    pub user_id: Option<i64>,
    /// Por que a gravação falhou.
    pub reason: String,
    /// Onde o resgate foi gravado (`None` se nem ele pôde ser gravado).
    pub rescue_file: Option<String>,
    /// Por que o arquivo de resgate não pôde ser gravado.
    pub rescue_error: Option<String>,
    /// "Conta possível": o cadastro não terminou à vista do app (navegador
    /// fechado, "Parar", tempo esgotado, app fechado no meio) e o cookie nunca
    /// apareceu. A conta **pode** existir no Roblox; o resgate leva usuário e
    /// senha do campo, sem cookie, para a pessoa tentar entrar.
    pub possible: bool,
}

/// Estado das contas novas para a tela (`get_new_accounts_save_state`).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NewAccountsSaveState {
    /// Um lote do criador ou do gerador pode começar agora.
    pub can_save: bool,
    /// Por que não (em inglês, do backend).
    pub reason: Option<String>,
    /// O arquivo de resgate que ficou de antes, se existe (só o caminho).
    pub rescue_file: Option<String>,
}

/// Cabeçalho do arquivo de resgate, escrito só quando ele é criado. Linhas que
/// começam com `#` são ignoradas pelo import.
const UNSAVED_ACCOUNTS_HEADER: &str = "\
# MultiAlt: accounts that were created on Roblox but could not be saved in the account list.
# Each account is one line: username:password:cookie
# Restart MultiAlt, import this file in Add > Import Accounts > Import with cookies,
# check that the accounts are in the list, then delete this file (it is not encrypted).
# Lines with only username:password (no cookie) are possible accounts: the sign-up ended
# before MultiAlt saw the account, so it may or may not exist. Try them in
# Add > Import Accounts > Import with user:pass.
";

/// Texto de uma linha só (motivo, usuário): quebra de linha viraria outra linha
/// do arquivo e o import a leria como conta.
fn single_line(text: &str) -> String {
    text.replace(['\r', '\n'], " ")
}

/// O bloco de uma conta no arquivo de resgate: um comentário com data, id e
/// motivo, e a linha que o import aceita.
fn unsaved_account_entry(username: &str, password: &str, cookie: &str, user_id: Option<i64>, reason: &str) -> String {
    let when = Utc::now().format("%Y-%m-%d %H:%M:%S UTC");
    let id = user_id.map_or_else(|| "unknown".to_string(), |id| id.to_string());
    format!(
        "# {when} | user id {id} | not saved: {}\n{}:{}:{}\n",
        single_line(reason),
        single_line(username),
        single_line(password),
        single_line(cookie)
    )
}

impl AccountStore {
    /// As contas novas podem ser gravadas agora? É o que o criador de contas e o
    /// gerador conferem **antes** de fazer uma conta nascer no Roblox: depois
    /// disso, uma gravação recusada custa a senha.
    ///
    /// Cobre as três recusas de `save_locked`: arquivo que não abriu
    /// (`load_failed`), gravação trancada até reiniciar (`write_block`) e cofre
    /// cifrado ainda trancado.
    pub fn ensure_new_accounts_can_be_saved(&self) -> Result<(), String> {
        match self.new_accounts_blocked_reason()? {
            Some(detail) => Err(format!("{NEW_ACCOUNTS_CANNOT_BE_SAVED} ({detail})")),
            None => Ok(()),
        }
    }

    /// Por que as contas novas não podem ser gravadas agora (`None` = podem).
    /// É o teste de [`ensure_new_accounts_can_be_saved`] sem a frase em volta.
    fn new_accounts_blocked_reason(&self) -> Result<Option<String>, String> {
        if self.load_failed.load(std::sync::atomic::Ordering::SeqCst) {
            return Ok(Some("the account file could not be loaded".to_string()));
        }
        if let Err(e) = self.ensure_writable() {
            return Ok(Some(e));
        }
        if self.needs_password()? {
            return Ok(Some("the accounts are locked".to_string()));
        }
        Ok(None)
    }

    /// O que a tela precisa saber sem tentar nada (só leitura): se um lote do
    /// criador ou do gerador pode começar (o botão Start fica desligado com o
    /// motivo, em vez de recusar só depois do clique) e se ficou um arquivo de
    /// resgate de uma sessão anterior (o lembrete da abertura). Só o caminho do
    /// arquivo: o conteúdo nunca é lido aqui.
    pub fn new_accounts_save_state(&self) -> NewAccountsSaveState {
        let reason = self.new_accounts_blocked_reason().unwrap_or_else(Some);
        let path = self.unsaved_accounts_path();
        NewAccountsSaveState {
            can_save: reason.is_none(),
            reason,
            rescue_file: path.is_file().then(|| path.display().to_string()),
        }
    }

    /// Onde fica o arquivo de resgate: ao lado do `AccountData.json`.
    pub fn unsaved_accounts_path(&self) -> PathBuf {
        self.file_path.with_extension(UNSAVED_ACCOUNTS_EXTENSION)
    }

    /// Acrescenta um bloco ao arquivo de resgate (cabeçalho só na criação),
    /// com `fsync`. Nunca sobrescreve.
    fn append_rescue_entry(&self, entry: &str) -> std::io::Result<()> {
        use std::io::Write;
        let path = self.unsaved_accounts_path();
        let fresh = !path.exists();
        let mut file = fs::OpenOptions::new().create(true).append(true).open(&path)?;
        if fresh {
            file.write_all(UNSAVED_ACCOUNTS_HEADER.as_bytes())?;
        }
        file.write_all(entry.as_bytes())?;
        file.sync_all()
    }

    /// Guarda no arquivo de resgate uma conta que nasceu no Roblox e não pôde
    /// ser gravada, e devolve o que a tela mostra. Nunca sobrescreve: acrescenta
    /// ao fim, com `fsync`. Se nem o resgate puder ser gravado, o motivo vem em
    /// `rescue_error` e a tela é a única cópia.
    pub fn rescue_unsaved_account(
        &self,
        username: &str,
        password: &str,
        cookie: &str,
        user_id: Option<i64>,
        reason: &str,
    ) -> UnsavedAccount {
        let path = self.unsaved_accounts_path();
        let entry = unsaved_account_entry(username, password, cookie, user_id, reason);
        let written = self.append_rescue_entry(&entry);
        // Nunca loga senha nem cookie: só que houve resgate e onde.
        match &written {
            Ok(()) => eprintln!("[accounts] created account not saved; rescued to {}", path.display()),
            Err(e) => eprintln!("[accounts] created account not saved and the rescue file failed: {e}"),
        }
        UnsavedAccount {
            username: username.to_string(),
            password: password.to_string(),
            user_id,
            reason: reason.to_string(),
            rescue_file: written.as_ref().ok().map(|_| path.display().to_string()),
            rescue_error: written.err().map(|e| e.to_string()),
            possible: false,
        }
    }
}

// ── Conta possível e diário do cadastro em andamento (04/12/2026) ──────────

/// Sufixo do diário do cadastro em andamento:
/// `AccountData.json` → `AccountData.signup-pending.jsonl`.
pub const SIGNUP_PENDING_EXTENSION: &str = "signup-pending.jsonl";

impl AccountStore {
    /// Onde fica o diário do cadastro em andamento: ao lado do `AccountData.json`.
    pub fn signup_pending_path(&self) -> PathBuf {
        self.file_path.with_extension(SIGNUP_PENDING_EXTENSION)
    }

    /// Guarda no arquivo de resgate uma **conta possível**: o cadastro terminou
    /// sem o app ver o cookie (navegador fechado, "Parar", tempo esgotado, app
    /// fechado no meio), e a conta pode existir no Roblox. Vai a linha
    /// `usuario:senha`, **sem** `:` no fim (o Import with user:pass a aceita; com
    /// o `:` a senha viraria `senha:`), e um comentário dizendo o que fazer.
    /// Mesmo arquivo e mesmas garantias do [`Self::rescue_unsaved_account`].
    pub fn rescue_possible_account(&self, username: &str, password: &str, reason: &str) -> UnsavedAccount {
        let path = self.unsaved_accounts_path();
        let when = Utc::now().format("%Y-%m-%d %H:%M:%S UTC");
        let entry = format!(
            "# {when} | possible account (no cookie seen): {} | it may exist on Roblox: try logging in with Add > Import Accounts > Import with user:pass\n{}:{}\n",
            single_line(reason),
            single_line(username),
            single_line(password)
        );
        let written = self.append_rescue_entry(&entry);
        // Nunca loga senha: só que houve resgate e onde.
        match &written {
            Ok(()) => eprintln!("[accounts] possible account from an unfinished sign-up; rescued to {}", path.display()),
            Err(e) => eprintln!("[accounts] possible account from an unfinished sign-up; the rescue file failed: {e}"),
        }
        UnsavedAccount {
            username: username.to_string(),
            password: password.to_string(),
            user_id: None,
            reason: reason.to_string(),
            rescue_file: written.as_ref().ok().map(|_| path.display().to_string()),
            rescue_error: written.err().map(|e| e.to_string()),
            possible: true,
        }
    }

    /// Acrescenta um registro ao diário, com `fsync`. Cada registro começa com
    /// uma quebra de linha: uma escrita cortada por crash não emenda no próximo.
    fn append_signup_journal(&self, record: &SignupJournalRecord) -> Result<(), String> {
        use std::io::Write;
        let line = serde_json::to_string(record).map_err(|e| e.to_string())?;
        let mut file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.signup_pending_path())
            .map_err(|e| e.to_string())?;
        file.write_all(format!("\n{line}\n").as_bytes()).map_err(|e| e.to_string())?;
        file.sync_all().map_err(|e| e.to_string())
    }

    /// O criador vai digitar (ou já digitou) esta identidade no cadastro:
    /// usuário e senha do campo entram no diário **antes** de qualquer envio.
    /// Chamado de novo quando o campo muda; o último par da tentativa vale.
    pub fn journal_pending_signup(&self, id: &str, username: &str, password: &str) -> Result<(), String> {
        self.append_signup_journal(&SignupJournalRecord::Pending {
            id: id.to_string(),
            username: username.to_string(),
            password: password.to_string(),
        })
    }

    /// A tentativa acabou com a conta guardada (na lista ou no arquivo de
    /// resgate). Sem nenhuma outra aberta, o diário (senha em texto puro) sai.
    pub fn finish_pending_signup(&self, id: &str) {
        if let Err(e) = self.append_signup_journal(&SignupJournalRecord::Done { id: id.to_string() }) {
            eprintln!("[accounts] the pending sign-up journal could not be closed: {e}");
            return;
        }
        // Só com a leitura certa e nada aberto: um erro de leitura nunca apaga.
        if self.read_pending_signups().is_ok_and(|open| open.is_empty()) {
            let _ = fs::remove_file(self.signup_pending_path());
        }
    }

    /// As tentativas abertas do diário (sem `done`), na ordem em que
    /// começaram, cada uma com o último par visto.
    /// Lê o diário. Sem arquivo = nada aberto (`Ok(vazio)`); erro de leitura de
    /// verdade (antivírus segurando o arquivo) = `Err`, e quem chama não apaga
    /// nada. Bytes inválidos (crash no meio de um caractere acentuado) não
    /// derrubam as linhas inteiras: só a cortada é pulada.
    fn read_pending_signups(&self) -> std::io::Result<Vec<(String, String, String)>> {
        let bytes = match fs::read(self.signup_pending_path()) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        let text = String::from_utf8_lossy(&bytes);
        let mut open: Vec<(String, String, String)> = Vec::new();
        for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
            // Linha cortada por crash: pulada.
            let Ok(record) = serde_json::from_str::<SignupJournalRecord>(line) else { continue };
            match record {
                SignupJournalRecord::Pending { id, username, password } => {
                    match open.iter_mut().find(|(open_id, _, _)| *open_id == id) {
                        Some(entry) => *entry = (id, username, password),
                        None => open.push((id, username, password)),
                    }
                }
                SignupJournalRecord::Done { id } => open.retain(|(open_id, _, _)| *open_id != id),
            }
        }
        Ok(open)
    }

    /// Na abertura do app: cada cadastro que ficou aberto no diário (o app
    /// fechou ou caiu no meio) vira conta possível no arquivo de resgate. O
    /// diário só sai depois de **todos** gravados; se algum falhar, fica para
    /// a próxima abertura. Não precisa do cofre aberto.
    pub fn recover_pending_signups(&self) -> Vec<UnsavedAccount> {
        let open = match self.read_pending_signups() {
            Ok(open) => open,
            // Não deu para ler: o diário fica como está, para a próxima abertura.
            Err(e) => {
                eprintln!("[accounts] the pending sign-up journal could not be read; kept for the next start: {e}");
                return Vec::new();
            }
        };
        let kept: Vec<UnsavedAccount> = open
            .iter()
            .map(|(_, username, password)| {
                self.rescue_possible_account(username, password, "MultiAlt closed before the sign-up finished")
            })
            .collect();
        if kept.iter().all(|k| k.rescue_file.is_some()) && self.signup_pending_path().exists() {
            let _ = fs::remove_file(self.signup_pending_path());
        }
        kept
    }
}

/// Um registro do diário do cadastro em andamento (uma linha JSON).
#[derive(Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "lowercase")]
enum SignupJournalRecord {
    Pending { id: String, username: String, password: String },
    Done { id: String },
}

#[cfg(test)]
mod unsaved_account_rescue_tests {
    use super::*;

    fn temp_store(tag: &str) -> AccountStore {
        crypto::init();
        let nanos = std::time::UNIX_EPOCH.elapsed().map_or(0, |since| since.as_nanos());
        let dir = std::env::temp_dir().join(format!("ram-rescue-{tag}-{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        let store = AccountStore::new(dir.join("AccountData.json"));
        store.load().unwrap();
        store
    }

    /// F-08: com a gravação trancada à espera do reinício (backup restaurado),
    /// o lote não pode começar — a conta nasceria no Roblox sem ter onde ficar.
    #[test]
    fn new_accounts_are_refused_before_they_are_created_while_writes_wait_for_restart() {
        let store = temp_store("locked");
        assert!(store.ensure_new_accounts_can_be_saved().is_ok(), "cofre aberto e gravável: pode começar");
        store.lock_writes_until_restart("the account file was restored from a backup");
        let err = store.ensure_new_accounts_can_be_saved().unwrap_err();
        assert!(err.starts_with(NEW_ACCOUNTS_CANNOT_BE_SAVED), "{err}");
        assert!(err.contains("restored from a backup"), "{err}");
    }

    /// Arquivo que não abriu e cofre cifrado ainda trancado também recusam: são
    /// as outras duas recusas de `save_locked`.
    #[test]
    fn new_accounts_are_refused_when_the_file_did_not_load_or_the_vault_is_locked() {
        let broken = temp_store("broken");
        broken.mark_load_failed();
        assert!(broken.ensure_new_accounts_can_be_saved().is_err());

        let locked = temp_store("vault-locked");
        locked.add(Account::new("c".into(), "a".into(), 1)).unwrap();
        // Uma segunda instância do mesmo arquivo, sem a chave em memória.
        let reopened = AccountStore::new(locked.file_path.clone());
        assert!(reopened.needs_password().unwrap());
        assert!(reopened.ensure_new_accounts_can_be_saved().is_err());
    }

    /// F-08: a gravação falhou depois de a conta nascer. Usuário, senha e cookie
    /// vão para o arquivo de resgate, numa linha que o import aceita de volta.
    #[test]
    fn a_created_account_that_could_not_be_saved_is_written_to_the_rescue_file() {
        let store = temp_store("rescue");
        store.lock_writes_until_restart("the vault key file was restored from a backup");
        let mut account = Account::new("_|WARNING:-DO-NOT-SHARE-cookie".into(), "NovaConta".into(), 77);
        account.password = "senha:com:dois-pontos".into();
        let reason = store.add(account).unwrap_err();

        let unsaved = store.rescue_unsaved_account(
            "NovaConta",
            "senha:com:dois-pontos",
            "_|WARNING:-DO-NOT-SHARE-cookie",
            Some(77),
            &reason,
        );

        let path = store.unsaved_accounts_path();
        assert_eq!(path.file_name().unwrap(), "AccountData.unsaved-accounts.txt");
        assert_eq!(unsaved.rescue_file.as_deref(), Some(path.display().to_string().as_str()));
        assert!(unsaved.rescue_error.is_none());
        assert_eq!(unsaved.username, "NovaConta");
        assert_eq!(unsaved.password, "senha:com:dois-pontos");
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("\nNovaConta:senha:com:dois-pontos:_|WARNING:-DO-NOT-SHARE-cookie\n"), "{text}");
        assert!(text.contains("user id 77"), "{text}");
        let lines: Vec<&str> = text.lines().filter(|l| !l.starts_with('#')).collect();
        assert_eq!(lines.len(), 1, "fora dos comentários, só a linha da conta: {text}");
    }

    /// Uma segunda conta perdida no mesmo arquivo não apaga a primeira, e o
    /// cabeçalho não se repete.
    #[test]
    fn the_rescue_file_is_appended_never_overwritten() {
        let store = temp_store("append");
        store.rescue_unsaved_account("one", "p1", "c1", Some(1), "x");
        store.rescue_unsaved_account("two", "p2", "c2", None, "multi\nline");
        let text = fs::read_to_string(store.unsaved_accounts_path()).unwrap();
        assert!(text.contains("\none:p1:c1\n") && text.contains("\ntwo:p2:c2\n"), "{text}");
        assert_eq!(text.matches("could not be saved in the account list").count(), 1);
        assert!(text.contains("user id unknown | not saved: multi line"), "{text}");
    }

    /// F-08, acabamento: a tela sabe **antes** do clique que o lote não pode
    /// começar (o botão fica desligado com o motivo), pelo mesmo teste da recusa.
    #[test]
    fn the_save_state_says_why_new_accounts_cannot_be_saved() {
        let store = temp_store("state");
        let open = store.new_accounts_save_state();
        assert!(open.can_save);
        assert_eq!(open.reason, None);
        assert_eq!(open.rescue_file, None);

        store.lock_writes_until_restart("the account file was restored from a backup");
        let locked = store.new_accounts_save_state();
        assert!(!locked.can_save);
        let reason = locked.reason.expect("motivo");
        assert!(reason.contains("restored from a backup"), "{reason}");
        assert!(!reason.contains(NEW_ACCOUNTS_CANNOT_BE_SAVED), "só o motivo; a frase a tela traduz: {reason}");
        // A recusa do backend continua igual.
        assert!(store.ensure_new_accounts_can_be_saved().unwrap_err().starts_with(NEW_ACCOUNTS_CANNOT_BE_SAVED));
    }

    /// F-08, acabamento: na abertura seguinte a tela lembra do arquivo de
    /// resgate que ficou. Só o caminho: o conteúdo (senha, cookie) nunca sai.
    #[test]
    fn the_save_state_points_at_a_pending_rescue_file_without_its_contents() {
        let store = temp_store("pending");
        store.rescue_unsaved_account("Perdida", "senha-secreta", "_|WARNING:-cookie-secreto", Some(5), "x");
        let state = store.new_accounts_save_state();
        let path = store.unsaved_accounts_path().display().to_string();
        assert_eq!(state.rescue_file.as_deref(), Some(path.as_str()));
        let json = serde_json::to_string(&state).unwrap();
        assert!(json.contains("\"rescueFile\"") && json.contains("\"canSave\""), "{json}");
        for secret in ["Perdida", "senha-secreta", "cookie-secreto"] {
            assert!(!json.contains(secret), "{json}");
        }
    }

    /// Sem onde gravar o resgate, a tela vira a única cópia, e ela sabe disso.
    #[test]
    fn a_rescue_file_that_cannot_be_written_says_so() {
        let dir = std::env::temp_dir().join(format!(
            "ram-rescue-missing-{}",
            std::time::UNIX_EPOCH.elapsed().map_or(0, |d| d.as_nanos())
        ));
        let store = AccountStore::new(dir.join("no-such-folder").join("AccountData.json"));
        let unsaved = store.rescue_unsaved_account("u", "p", "c", Some(1), "x");
        assert!(unsaved.rescue_file.is_none());
        assert!(unsaved.rescue_error.is_some());
        assert_eq!(unsaved.password, "p");
    }
}

#[cfg(test)]
mod signup_pending_journal_tests {
    use super::*;

    fn temp_store(tag: &str) -> AccountStore {
        crypto::init();
        let nanos = std::time::UNIX_EPOCH.elapsed().map_or(0, |since| since.as_nanos());
        let dir = std::env::temp_dir().join(format!("ram-pending-{tag}-{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        let store = AccountStore::new(dir.join("AccountData.json"));
        store.load().unwrap();
        store
    }

    fn account_lines(text: &str) -> Vec<&str> {
        text.lines().filter(|l| !l.trim().is_empty() && !l.starts_with('#')).collect()
    }

    /// Uma conta possível vai como `usuario:senha`, sem `:` no fim: o Import
    /// with user:pass a aceita (e o `user:pass:` viraria a senha `pass:`).
    #[test]
    fn a_possible_account_is_written_as_user_pass_without_a_trailing_colon() {
        let store = temp_store("possible");
        let kept = store.rescue_possible_account("NovaConta", "senha:com:dois", "the browser window was closed");
        assert!(kept.possible);
        assert_eq!(kept.username, "NovaConta");
        assert_eq!(kept.password, "senha:com:dois");
        assert_eq!(kept.user_id, None);
        let path = store.unsaved_accounts_path();
        assert_eq!(kept.rescue_file.as_deref(), Some(path.display().to_string().as_str()));
        let text = fs::read_to_string(&path).unwrap();
        assert_eq!(account_lines(&text), vec!["NovaConta:senha:com:dois"], "{text}");
        assert!(text.contains("possible account"), "{text}");
        assert!(text.contains("Import with user:pass"), "{text}");
        assert!(text.contains("the browser window was closed"), "{text}");
    }

    /// O app fechou (ou caiu) no meio do cadastro: o diário que ficou vira, na
    /// abertura seguinte, uma conta possível no arquivo de resgate, e o diário
    /// sai.
    #[test]
    fn a_leftover_pending_signup_becomes_a_possible_account_on_the_next_start() {
        let store = temp_store("leftover");
        store.journal_pending_signup("a1", "Criada", "Gerada123").unwrap();
        assert!(store.signup_pending_path().exists());

        // "Reinício": outra instância do mesmo arquivo.
        let reopened = AccountStore::new(store.file_path.clone());
        let kept = reopened.recover_pending_signups();
        assert_eq!(kept.len(), 1);
        assert!(kept[0].possible);
        assert_eq!((kept[0].username.as_str(), kept[0].password.as_str()), ("Criada", "Gerada123"));
        let text = fs::read_to_string(reopened.unsaved_accounts_path()).unwrap();
        assert_eq!(account_lines(&text), vec!["Criada:Gerada123"], "{text}");
        assert!(!reopened.signup_pending_path().exists(), "the journal goes once rescued");
        assert!(reopened.recover_pending_signups().is_empty(), "never rescued twice");
    }

    /// A senha que vale é a última vista no campo (regra 4): a pessoa trocou a
    /// senha na tela depois do preenchimento.
    #[test]
    fn the_last_password_seen_for_a_signup_is_the_one_rescued() {
        let store = temp_store("latest");
        store.journal_pending_signup("a1", "Criada", "Gerada123").unwrap();
        store.journal_pending_signup("a1", "Criada", "Trocada456").unwrap();
        let kept = store.recover_pending_signups();
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].password, "Trocada456");
    }

    /// Conta gravada (ou resgatada com cookie): o diário fecha e some; nada vira
    /// conta possível depois.
    #[test]
    fn a_finished_signup_leaves_nothing_to_recover() {
        let store = temp_store("finished");
        store.journal_pending_signup("a1", "Criada", "Gerada123").unwrap();
        assert!(store.signup_pending_path().exists());
        store.finish_pending_signup("a1");
        assert!(!store.signup_pending_path().exists());
        assert!(store.recover_pending_signups().is_empty());
        assert!(!store.unsaved_accounts_path().exists());
    }

    /// Fechar uma conta não apaga a outra que ainda está aberta no diário.
    #[test]
    fn finishing_one_signup_keeps_another_open_one() {
        let store = temp_store("two");
        store.journal_pending_signup("a1", "Um", "p1").unwrap();
        store.journal_pending_signup("a2", "Dois", "p2").unwrap();
        store.finish_pending_signup("a1");
        let kept = store.recover_pending_signups();
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].username, "Dois");
    }

    /// Uma linha cortada pelo crash no meio da escrita não derruba as outras.
    #[test]
    fn a_torn_line_in_the_journal_is_skipped() {
        let store = temp_store("torn");
        store.journal_pending_signup("a1", "Inteira", "p1").unwrap();
        {
            use std::io::Write;
            let mut f = fs::OpenOptions::new().append(true).open(store.signup_pending_path()).unwrap();
            f.write_all(br#"{"op":"pending","id":"a2","usern"#).unwrap();
        }
        store.journal_pending_signup("a3", "Depois", "p3").unwrap();
        let names: Vec<String> = store.recover_pending_signups().into_iter().map(|k| k.username).collect();
        assert_eq!(names, vec!["Inteira".to_string(), "Depois".to_string()]);
    }

    /// Um crash no meio de um caractere acentuado deixa um byte solto no fim:
    /// as linhas inteiras antes dele continuam valendo (antes, a leitura do
    /// arquivo inteiro falhava e o diário era apagado sem resgatar nada).
    #[test]
    fn a_torn_multibyte_character_does_not_lose_the_earlier_entries() {
        let store = temp_store("torn-utf8");
        store.journal_pending_signup("a1", "Inteira", "senhaçã").unwrap();
        {
            use std::io::Write;
            let mut f = fs::OpenOptions::new().append(true).open(store.signup_pending_path()).unwrap();
            f.write_all(b"\n{\"op\":\"pending\",\"id\":\"a2\",\"username\":\"\xC3").unwrap();
        }
        let kept = store.recover_pending_signups();
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].password, "senhaçã");
        assert!(!store.signup_pending_path().exists());
    }

    /// Diário que não dá para ler (antivírus segurando, por exemplo): nada é
    /// apagado, nem na abertura nem ao fechar uma tentativa.
    #[test]
    fn a_journal_that_cannot_be_read_is_never_deleted() {
        let store = temp_store("unreadable");
        // Uma pasta no lugar do arquivo: a leitura falha sem ser "não existe".
        fs::create_dir(store.signup_pending_path()).unwrap();
        assert!(store.recover_pending_signups().is_empty());
        assert!(store.signup_pending_path().exists());
        store.finish_pending_signup("a1");
        assert!(store.signup_pending_path().exists());
    }

    /// Sem onde gravar o resgate, o diário fica para a próxima abertura tentar.
    #[test]
    fn the_journal_stays_when_the_rescue_file_cannot_be_written() {
        let store = temp_store("blocked");
        store.journal_pending_signup("a1", "Criada", "p1").unwrap();
        fs::create_dir(store.unsaved_accounts_path()).unwrap();
        let kept = store.recover_pending_signups();
        assert_eq!(kept.len(), 1);
        assert!(kept[0].rescue_file.is_none());
        assert!(store.signup_pending_path().exists());
    }

    /// O diário (senha em texto puro) sai junto com as contas na desinstalação.
    #[test]
    fn the_journal_is_in_the_uninstall_list() {
        let name = format!("AccountData.{SIGNUP_PENDING_EXTENSION}");
        assert!(crate::uninstall::ACCOUNT_FILES.contains(&name.as_str()), "{name}");
    }
}
