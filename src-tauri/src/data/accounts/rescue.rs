// Arquivo de resgate e diário de cadastro que ficaram de versões anteriores
// (fiscalização v3, F-08, 21/11/2026).
//
// O criador de contas e o gerador saíram do app (3.3.0). Enquanto existiram,
// faziam a conta nascer no Roblox **antes** de gravá-la; se a gravação
// falhava, usuário, senha e cookie iam para `AccountData.unsaved-accounts.txt`
// (texto puro, uma linha `usuario:senha:cookie` que o Import with cookies
// aceita), e o cadastro em andamento ficava num diário
// (`AccountData.signup-pending.jsonl`). Conta criada pelo app não tem e-mail,
// então a senha que só existia ali **não volta por nenhum outro caminho**.
//
// Nada mais escreve esses arquivos, mas quem os tem de antes não pode perder o
// que há neles. O que sobrou aqui só **devolve**:
// - `recover_pending_signups` transforma um diário que ficou aberto numa "conta
//   possível" no arquivo de resgate (linha `usuario:senha`), na abertura;
// - `new_accounts_save_state` diz à tela se ainda existe um arquivo de resgate,
//   para o lembrete da abertura apontar o caminho (nunca o conteúdo).
// Nenhum arquivo é apagado sem ter sido resgatado, e o arquivo de resgate nunca.

/// Sufixo do arquivo de resgate: `AccountData.json` → `AccountData.unsaved-accounts.txt`.
pub const UNSAVED_ACCOUNTS_EXTENSION: &str = "unsaved-accounts.txt";

/// Uma conta possível que o resgate acabou de gravar (só para o log e os
/// testes: o app não a mostra mais; o lembrete da tela aponta o arquivo).
#[derive(Debug, Clone, PartialEq)]
pub struct UnsavedAccount {
    pub username: String,
    pub password: String,
    /// Por que ela está no resgate.
    pub reason: String,
    /// Onde o resgate foi gravado (`None` se nem ele pôde ser gravado).
    pub rescue_file: Option<String>,
    /// Por que o arquivo de resgate não pôde ser gravado.
    pub rescue_error: Option<String>,
}

/// O que a tela precisa saber sem tentar nada (`get_new_accounts_save_state`).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NewAccountsSaveState {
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

impl AccountStore {
    /// Só leitura: se ficou um arquivo de resgate de uma sessão anterior (o
    /// lembrete da abertura). Só o caminho do arquivo: o conteúdo nunca é lido aqui.
    pub fn new_accounts_save_state(&self) -> NewAccountsSaveState {
        let path = self.unsaved_accounts_path();
        NewAccountsSaveState { rescue_file: path.is_file().then(|| path.display().to_string()) }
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
}

// ── Conta possível e diário do cadastro que ficou aberto ────────────────────

/// Sufixo do diário do cadastro em andamento:
/// `AccountData.json` → `AccountData.signup-pending.jsonl`.
pub const SIGNUP_PENDING_EXTENSION: &str = "signup-pending.jsonl";

impl AccountStore {
    /// Onde fica o diário do cadastro em andamento: ao lado do `AccountData.json`.
    pub fn signup_pending_path(&self) -> PathBuf {
        self.file_path.with_extension(SIGNUP_PENDING_EXTENSION)
    }

    /// Guarda no arquivo de resgate uma **conta possível**: o cadastro terminou
    /// sem o app ver o cookie, e a conta pode existir no Roblox. Vai a linha
    /// `usuario:senha`, **sem** `:` no fim (o Import with user:pass a aceita; com
    /// o `:` a senha viraria `senha:`), e um comentário dizendo o que fazer.
    fn rescue_possible_account(&self, username: &str, password: &str, reason: &str) -> UnsavedAccount {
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
            reason: reason.to_string(),
            rescue_file: written.as_ref().ok().map(|_| path.display().to_string()),
            rescue_error: written.err().map(|e| e.to_string()),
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
    /// fechou ou caiu no meio, numa versão anterior) vira conta possível no
    /// arquivo de resgate. O diário só sai depois de **todos** gravados; se algum
    /// falhar, fica para a próxima abertura. Não precisa do cofre aberto.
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

    /// O app não escreve mais no arquivo de resgate fora do resgate do diário:
    /// a única chamada que sobrou é a do diário que ficou aberto.
    #[test]
    fn the_rescue_file_is_appended_never_overwritten() {
        let store = temp_store("append");
        store.rescue_possible_account("one", "p1", "x");
        store.rescue_possible_account("two", "p2", "multi\nline");
        let text = fs::read_to_string(store.unsaved_accounts_path()).unwrap();
        assert!(text.contains("\none:p1\n") && text.contains("\ntwo:p2\n"), "{text}");
        assert_eq!(text.matches("could not be saved in the account list").count(), 1);
        assert!(text.contains("no cookie seen): multi line"), "{text}");
        assert_eq!(store.unsaved_accounts_path().file_name().unwrap(), "AccountData.unsaved-accounts.txt");
    }

    /// Na abertura seguinte a tela lembra do arquivo de resgate que ficou. Só o
    /// caminho: o conteúdo (senha) nunca sai.
    #[test]
    fn the_save_state_points_at_a_pending_rescue_file_without_its_contents() {
        let store = temp_store("pending");
        assert_eq!(store.new_accounts_save_state().rescue_file, None);
        store.rescue_possible_account("Perdida", "senha-secreta", "x");
        let state = store.new_accounts_save_state();
        let path = store.unsaved_accounts_path().display().to_string();
        assert_eq!(state.rescue_file.as_deref(), Some(path.as_str()));
        let json = serde_json::to_string(&state).unwrap();
        assert!(json.contains("\"rescueFile\""), "{json}");
        for secret in ["Perdida", "senha-secreta"] {
            assert!(!json.contains(secret), "{json}");
        }
    }

    /// Sem onde gravar o resgate, o motivo vem junto (e o diário fica).
    #[test]
    fn a_rescue_file_that_cannot_be_written_says_so() {
        let dir = std::env::temp_dir().join(format!(
            "ram-rescue-missing-{}",
            std::time::UNIX_EPOCH.elapsed().map_or(0, |d| d.as_nanos())
        ));
        let store = AccountStore::new(dir.join("no-such-folder").join("AccountData.json"));
        let unsaved = store.rescue_possible_account("u", "p", "x");
        assert!(unsaved.rescue_file.is_none());
        assert!(unsaved.rescue_error.is_some());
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

    /// Escreve o diário **como a versão anterior o deixava** (o app não o
    /// escreve mais): uma linha JSON por registro, cada uma depois de uma
    /// quebra de linha.
    fn write_journal(store: &AccountStore, records: &[serde_json::Value]) {
        use std::io::Write;
        let mut file = fs::OpenOptions::new().create(true).append(true).open(store.signup_pending_path()).unwrap();
        for record in records {
            file.write_all(format!("\n{record}\n").as_bytes()).unwrap();
        }
    }

    fn pending(id: &str, username: &str, password: &str) -> serde_json::Value {
        serde_json::json!({ "op": "pending", "id": id, "username": username, "password": password })
    }

    fn done(id: &str) -> serde_json::Value {
        serde_json::json!({ "op": "done", "id": id })
    }

    /// Uma conta possível vai como `usuario:senha`, sem `:` no fim: o Import
    /// with user:pass a aceita (e o `user:pass:` viraria a senha `pass:`).
    #[test]
    fn a_possible_account_is_written_as_user_pass_without_a_trailing_colon() {
        let store = temp_store("possible");
        let kept = store.rescue_possible_account("NovaConta", "senha:com:dois", "the browser window was closed");
        assert_eq!(kept.username, "NovaConta");
        assert_eq!(kept.password, "senha:com:dois");
        let path = store.unsaved_accounts_path();
        assert_eq!(kept.rescue_file.as_deref(), Some(path.display().to_string().as_str()));
        let text = fs::read_to_string(&path).unwrap();
        assert_eq!(account_lines(&text), vec!["NovaConta:senha:com:dois"], "{text}");
        assert!(text.contains("possible account"), "{text}");
        assert!(text.contains("Import with user:pass"), "{text}");
        assert!(text.contains("the browser window was closed"), "{text}");
    }

    /// O app fechou (ou caiu) no meio do cadastro, numa versão anterior: o
    /// diário que ficou vira, na abertura seguinte, uma conta possível no
    /// arquivo de resgate, e o diário sai. A senha guardada nele não se perde.
    #[test]
    fn a_leftover_pending_signup_becomes_a_possible_account_on_the_next_start() {
        let store = temp_store("leftover");
        write_journal(&store, &[pending("a1", "Criada", "Gerada123")]);
        assert!(store.signup_pending_path().exists());

        // "Reinício": outra instância do mesmo arquivo.
        let reopened = AccountStore::new(store.file_path.clone());
        let kept = reopened.recover_pending_signups();
        assert_eq!(kept.len(), 1);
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
        write_journal(&store, &[pending("a1", "Criada", "Gerada123"), pending("a1", "Criada", "Trocada456")]);
        let kept = store.recover_pending_signups();
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].password, "Trocada456");
    }

    /// Conta gravada (diário fechado): nada vira conta possível depois.
    #[test]
    fn a_finished_signup_leaves_nothing_to_recover() {
        let store = temp_store("finished");
        write_journal(&store, &[pending("a1", "Criada", "Gerada123"), done("a1")]);
        assert!(store.recover_pending_signups().is_empty());
        assert!(!store.unsaved_accounts_path().exists());
    }

    /// Fechar uma conta não apaga a outra que ainda está aberta no diário.
    #[test]
    fn finishing_one_signup_keeps_another_open_one() {
        let store = temp_store("two");
        write_journal(&store, &[pending("a1", "Um", "p1"), pending("a2", "Dois", "p2"), done("a1")]);
        let kept = store.recover_pending_signups();
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].username, "Dois");
    }

    /// Uma linha cortada pelo crash no meio da escrita não derruba as outras.
    #[test]
    fn a_torn_line_in_the_journal_is_skipped() {
        let store = temp_store("torn");
        write_journal(&store, &[pending("a1", "Inteira", "p1")]);
        {
            use std::io::Write;
            let mut f = fs::OpenOptions::new().append(true).open(store.signup_pending_path()).unwrap();
            f.write_all(br#"{"op":"pending","id":"a2","usern"#).unwrap();
        }
        write_journal(&store, &[pending("a3", "Depois", "p3")]);
        let names: Vec<String> = store.recover_pending_signups().into_iter().map(|k| k.username).collect();
        assert_eq!(names, vec!["Inteira".to_string(), "Depois".to_string()]);
    }

    /// Um crash no meio de um caractere acentuado deixa um byte solto no fim:
    /// as linhas inteiras antes dele continuam valendo (antes, a leitura do
    /// arquivo inteiro falhava e o diário era apagado sem resgatar nada).
    #[test]
    fn a_torn_multibyte_character_does_not_lose_the_earlier_entries() {
        let store = temp_store("torn-utf8");
        write_journal(&store, &[pending("a1", "Inteira", "senhaçã")]);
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
    /// apagado.
    #[test]
    fn a_journal_that_cannot_be_read_is_never_deleted() {
        let store = temp_store("unreadable");
        // Uma pasta no lugar do arquivo: a leitura falha sem ser "não existe".
        fs::create_dir(store.signup_pending_path()).unwrap();
        assert!(store.recover_pending_signups().is_empty());
        assert!(store.signup_pending_path().exists());
    }

    /// Sem onde gravar o resgate, o diário fica para a próxima abertura tentar.
    #[test]
    fn the_journal_stays_when_the_rescue_file_cannot_be_written() {
        let store = temp_store("blocked");
        write_journal(&store, &[pending("a1", "Criada", "p1")]);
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
