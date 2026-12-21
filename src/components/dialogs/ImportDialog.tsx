import { useEffect, useRef, useState, type ChangeEvent, type DragEvent } from "react";
import { invoke } from "@tauri-apps/api/core";
import { FileUp } from "lucide-react";
import { usePrompt } from "../../hooks/usePrompt";
import { useTr } from "../../i18n/text";
import { useStore } from "../../store";
import { maskAccountName } from "../../utils/accountName";
import { importLines, parseImportLine, type ParsedImportLine } from "../../utils/cookies";
import { isEvanovarFileName, parseEvanovarFile } from "../../utils/evanovarImport";
import { Button } from "../ui/Button";
import { Dialog } from "../ui/Dialog";
import { PasswordCsvImport } from "./PasswordCsvImport";
import { useModalClose as useImportModalClose } from "../../hooks/useModalClose";

/**
 * Importar contas: por cookie, por usuário:senha, de um AccountData.json antigo
 * ou de um CSV de senhas.
 *
 * Regras de senha (CLAUDE.md, "Senha guardada nunca se perde"):
 * - o cookie é validado sozinho (`validate_cookie`); a senha da linha só viaja
 *   no `add_account`, e só quando a conta é nova;
 * - conta que já existe NUNCA passa pelo `add_account` daqui: nem a senha nem o
 *   cookie da linha a alteram, e o resultado diz isso;
 * - o nome guardado é o que o Roblox devolve, não o que veio digitado.
 */

export type ImportTab = "cookie" | "userpass" | "legacy" | "passwords";

interface ImportDialogProps {
  open: boolean;
  onClose: () => void;
  defaultTab?: ImportTab;
}

/** Uma linha da lista de resultados. */
interface ResultLine {
  text: string;
  ok: boolean;
}

/** O que o backend devolve ao ler um AccountData.json antigo. */
interface OldDataSummary {
  total: number;
  added: number;
  replaced: number;
  skipped: number;
}

/** Quem pediu a conta: o que a linha trouxe antes de o Roblox responder. */
interface CookieRequest {
  cookie: string;
  /** O nome digitado na linha (só para dizer qual linha falhou). */
  typedName: string;
  password: string;
  /** Posição entre as linhas não vazias, a partir de 1. */
  position: number;
}

/** Pausa entre um login `usuário:senha` e o próximo na importação (3.3.1): 8 s fixos (decisão do dono; eram 15 a 30 s sorteados). */
export const USERPASS_PAUSE_SECONDS = 8;

/**
 * Pausa entre um login `usuário:senha` e o próximo (3.3.1): `null` = 8 s fixos. Exportada para o teste encurtar (0 = sem pausa).
 */
export const IMPORT_PAUSE_SECONDS: { value: number | null } = { value: null };

const RESTRICTED_PREFIX = "Roblox is restricting this account";
const PASSWORD_REQUIRED = "IMPORT_PASSWORD_REQUIRED";
const PASSWORD_INCORRECT = "import password is incorrect";

/**
 * `AccountData.json` ou o export protegido (`AccountData-export-<data>.json`).
 * Recusa `.key`, `.json.bak` e qualquer outro nome.
 */
export function isAccountDataFileName(name: string): boolean {
  const lower = name.trim().toLowerCase();
  return lower.startsWith("accountdata") && lower.endsWith(".json");
}

/**
 * Linhas da caixa de texto que contam: não vazias, sem espaços nem `\r` nas
 * pontas e sem as de comentário (`#`: os cabeçalhos do `.txt` das contas dos
 * backups).
 */
const pastedLines = importLines;

export function ImportDialog({ open, onClose, defaultTab = "cookie" }: ImportDialogProps) {
  const modal = useImportModalClose(open, onClose);
  const askPassword = usePrompt();
  const store = useStore();
  const t = useTr();

  const [tab, setTab] = useState<ImportTab>(defaultTab);
  const [text, setText] = useState("");
  const [results, setResults] = useState<ResultLine[]>([]);
  const [progress, setProgress] = useState<{ current: number; total: number } | null>(null);
  const [fileName, setFileName] = useState("");
  const [busy, setBusy] = useState(false);
  const [dragging, setDragging] = useState(false);
  /** Segundos que faltam para o próximo login da importação `usuário:senha`. */
  const [waitLeft, setWaitLeft] = useState<number | null>(null);

  const fileInput = useRef<HTMLInputElement | null>(null);
  // Cada abertura/troca de aba abre uma "geração": uma importação que ficou
  // para trás não escreve resultado na tela da seguinte.
  const generation = useRef(0);

  const clearAll = (nextTab: ImportTab) => {
    generation.current += 1;
    setTab(nextTab);
    setText("");
    setResults([]);
    setProgress(null);
    setFileName("");
    setBusy(false);
    setDragging(false);
    setWaitLeft(null);
  };

  useEffect(() => {
    if (open) clearAll(defaultTab);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open, defaultTab]);

  const shown = (name: string) => maskAccountName(name, store.hideUsernames, store.hiddenNameLetters);

  const failureText = (error: unknown): string => {
    const raw = String(error);
    return raw.startsWith(RESTRICTED_PREFIX)
      ? t(
          "Roblox is restricting this account (banned, warned or under review). Check it at roblox.com/not-approved, then add it again."
        )
      : raw;
  };

  /** Cria o "escritor" de resultados desta rodada. */
  const startRun = () => {
    const mine = generation.current;
    const alive = () => generation.current === mine;
    return {
      alive,
      push: (line: ResultLine) => {
        if (alive()) setResults((list) => [...list, line]);
      },
      progress: (current: number, total: number) => {
        if (alive()) setProgress({ current, total });
      },
    };
  };

  type Run = ReturnType<typeof startRun>;

  /** A pausa entre dois logins, com a contagem regressiva na tela. */
  async function pauseBetweenLogins(run: Run) {
    const seconds = IMPORT_PAUSE_SECONDS.value ?? USERPASS_PAUSE_SECONDS;
    for (let left = seconds; left > 0; left--) {
      if (run.alive()) setWaitLeft(left);
      await new Promise<void>((resolve) => setTimeout(resolve, 1000));
    }
    if (run.alive()) setWaitLeft(null);
  }

  /** O caminho único do cookie: validar, conferir se já existe, adicionar. */
  async function importCookie(request: CookieRequest, known: Set<number>, run: Run) {
    const who = request.typedName
      ? shown(request.typedName)
      : t("Line {{n}}", { n: request.position });
    try {
      const info = await invoke<{ user_id: number; name: string }>("validate_cookie", {
        cookie: request.cookie,
      });
      const name = shown(info.name);
      if (known.has(info.user_id)) {
        run.push({
          text: request.password
            ? t("{{name}} is already in the app; the password in this line was not stored", { name })
            : t("{{name}} is already in the app", { name }),
          ok: false,
        });
        return;
      }
      const payload: Record<string, unknown> = {
        securityToken: request.cookie,
        username: info.name,
        userId: info.user_id,
      };
      // Regra 3 das senhas (CLAUDE.md): a senha da linha só vale para a conta
      // cujo nome está nela. Cookie de outra conta entra, mas sem essa senha.
      const typed = request.typedName.trim().toLowerCase();
      const otherAccount = Boolean(request.password) && typed !== "" && typed !== info.name.toLowerCase();
      // A chave só existe quando há senha: vazia nunca pode apagar a guardada.
      if (request.password && !otherAccount) payload.password = request.password;
      await invoke("add_account", payload);
      known.add(info.user_id);
      if (otherAccount) {
        run.push({
          text: t(
            "Added {{name}} without the password: the cookie in this line belongs to {{name}}, not {{typed}}",
            { name, typed: shown(request.typedName) }
          ),
          ok: false,
        });
        return;
      }
      run.push({ text: t("Added {{name}}", { name }), ok: true });
    } catch (e) {
      run.push({ text: t("{{who}} — failed: {{error}}", { who, error: failureText(e) }), ok: false });
    }
  }

  const requestFrom = (parsed: ParsedImportLine, position: number): CookieRequest => ({
    cookie: parsed.cookie,
    typedName: parsed.username,
    password: parsed.password,
    position,
  });

  const knownIds = () => new Set(store.accounts.map((account) => account.UserID));

  async function runCookieTab() {
    const lines = pastedLines(text);
    if (lines.length === 0 || busy) return;
    const run = startRun();
    const known = knownIds();
    setBusy(true);
    setResults([]);
    for (let i = 0; i < lines.length; i++) {
      run.progress(i + 1, lines.length);
      const rawLine = lines[i];
      const parsed = parseImportLine(rawLine);
      if (parsed.kind === "userpass") {
        run.push({ text: t("Skipped {{name}}: no cookie in this line", { name: shown(parsed.username) }), ok: false });
        continue;
      }
      await importCookie(requestFrom(parsed, i + 1), known, run);
    }
    if (run.alive()) {
      await store.loadAccounts();
      setProgress(null);
      setBusy(false);
    }
  }

  async function runUserPassTab() {
    const lines = pastedLines(text);
    if (lines.length === 0 || busy) return;
    const run = startRun();
    const known = knownIds();
    setBusy(true);
    setResults([]);
    let loggedInOnce = false;
    for (let i = 0; i < lines.length; i++) {
      run.progress(i + 1, lines.length);
      const rawLine = lines[i];
      const parsed = parseImportLine(rawLine);
      if (parsed.kind === "cookie") {
        // A linha já traz a sessão: nada de navegador.
        await importCookie(requestFrom(parsed, i + 1), known, run);
      } else if (parsed.kind === "userpass") {
        // Logins seguidos demais trancam contas: pausa sorteada entre um e outro.
        if (loggedInOnce) await pauseBetweenLogins(run);
        loggedInOnce = true;
        try {
          const info = await invoke<{ user_id: number; name: string }>("import_userpass", {
            username: parsed.username,
            password: parsed.password,
          });
          run.push({ text: t("Added {{name}}", { name: shown(info.name) }), ok: true });
        } catch (e) {
          run.push({
            text: t("{{who}} — failed: {{error}}", { who: shown(parsed.username), error: failureText(e) }),
            ok: false,
          });
        }
      } else {
        run.push({ text: t("A line was skipped: write it as username:password"), ok: false });
      }
    }
    if (run.alive()) {
      await store.loadAccounts();
      setProgress(null);
      setBusy(false);
    }
  }

  /** `saved_accounts.json` do evanovar: cada conta entra pelo caminho do cookie. */
  async function importEvanovar(file: File, run: Run) {
    const parsed = parseEvanovarFile(await file.text());
    if (parsed.kind === "encrypted") {
      run.push({
        text: t(
          "This file is encrypted by the other manager. Turn its encryption off there, export again and import the new file."
        ),
        ok: false,
      });
      return;
    }
    if (parsed.kind === "invalid") {
      run.push({ text: t("This is not a saved_accounts.json file."), ok: false });
      return;
    }
    const known = knownIds();
    const total = parsed.accounts.length;
    for (let i = 0; i < total; i++) {
      const record = parsed.accounts[i];
      run.progress(i + 1, total);
      await importCookie(
        { cookie: record.cookie, typedName: record.username, password: record.password, position: i + 1 },
        known,
        run
      );
    }
    if (parsed.skippedWithoutCookie > 0) {
      run.push({
        text: t("Skipped {{count}} account(s) without a cookie", { count: parsed.skippedWithoutCookie }),
        ok: false,
      });
    }
    await store.loadAccounts();
  }

  /** `AccountData.json` antigo: o backend lê; a senha do arquivo é pedida quantas vezes for preciso. */
  async function importOldData(file: File, run: Run) {
    const fileData = Array.from(new Uint8Array(await file.arrayBuffer()));
    let password: string | null = null;
    let summary: OldDataSummary;
    for (;;) {
      try {
        summary = await invoke<OldDataSummary>("import_old_account_data", { fileData, password });
        break;
      } catch (e) {
        const raw = String(e);
        let question = "";
        if (raw.includes(PASSWORD_REQUIRED)) {
          question = t(
            "This AccountData.json is encrypted. Enter its password — or cancel, if it was never password-protected: a file locked with another installation's device key can only be imported together with that installation's AccountData.key."
          );
        } else if (raw.toLowerCase().includes(PASSWORD_INCORRECT)) {
          question = t("Wrong password. Type the password of this AccountData.json:");
        }
        if (!question) {
          run.push({ text: t("Failed: {{error}}", { error: raw }), ok: false });
          return;
        }
        // Sem `trim`: a senha vale como foi digitada.
        const answer = await askPassword(question, "", { masked: true });
        if (answer === null) {
          run.push({ text: t("Import cancelled"), ok: false });
          return;
        }
        password = answer;
      }
    }

    await store.loadAccounts();
    const lines: ResultLine[] = [];
    if (summary.added > 0) lines.push({ text: t("{{count}} account(s) added", { count: summary.added }), ok: true });
    if (summary.replaced > 0) {
      lines.push({ text: t("{{count}} account(s) already in the app were replaced", { count: summary.replaced }), ok: true });
    }
    if (summary.skipped > 0) {
      lines.push({ text: t("{{count}} repeated or broken record(s) left out", { count: summary.skipped }), ok: false });
    }
    if (summary.total === 0 || lines.length === 0) lines.push({ text: t("Nothing was imported"), ok: false });
    lines.forEach(run.push);
    store.addToast(t("Import done: {{added}} new, {{replaced}} replaced", { added: summary.added, replaced: summary.replaced }));
  }

  async function handleFile(file: File | undefined) {
    if (!file || busy) return;
    const run = startRun();
    setFileName(file.name);
    setResults([]);
    if (!isEvanovarFileName(file.name) && !isAccountDataFileName(file.name)) {
      run.push({ text: t("Pick an AccountData.json file"), ok: false });
      return;
    }
    setBusy(true);
    try {
      if (isEvanovarFileName(file.name)) await importEvanovar(file, run);
      else await importOldData(file, run);
    } catch (e) {
      run.push({ text: t("Failed: {{error}}", { error: String(e) }), ok: false });
    } finally {
      if (run.alive()) {
        setProgress(null);
        setBusy(false);
      }
    }
  }

  const onPickFile = (event: ChangeEvent<HTMLInputElement>) => {
    const file = event.target.files?.[0];
    // Zera o campo: escolher o mesmo arquivo de novo tem de disparar a leitura.
    event.target.value = "";
    void handleFile(file);
  };

  const onDropFile = (event: DragEvent<HTMLElement>) => {
    event.preventDefault();
    setDragging(false);
    void handleFile(event.dataTransfer.files?.[0]);
  };

  const onDropText = (event: DragEvent<HTMLTextAreaElement>) => {
    const dropped = event.dataTransfer.getData("text");
    event.preventDefault();
    if (!dropped.trim()) return;
    setText((current) => (current.trim() ? `${current.replace(/\s+$/, "")}\n${dropped}` : dropped));
  };

  const tabs: Array<[ImportTab, string]> = [
    ["cookie", t("Import with cookies")],
    ["userpass", t("Import with user:pass")],
    ["legacy", t("Bring in an old account file")],
    ["passwords", t("Passwords (CSV)")],
  ];

  const chooseTab = (next: ImportTab) => {
    if (busy || next === tab) return;
    clearAll(next);
  };

  if (!modal.visible) return null;

  const isTextTab = tab === "cookie" || tab === "userpass";
  const canRun = text.trim().length > 0 && !busy;
  const actionLabel =
    tab === "cookie"
      ? busy
        ? t("Importing...")
        : t("Import")
      : busy
        ? t("Signing in...")
        : t("Sign in and add");

  const footer = (
    <>
      <Button size="sm" variant="ghost" onClick={modal.handleClose}>
        {t("Close")}
      </Button>
      {isTextTab && (
        <Button
          size="sm"
          variant="tinted"
          disabled={!canRun}
          onClick={() => void (tab === "cookie" ? runCookieTab() : runUserPassTab())}
        >
          {actionLabel}
        </Button>
      )}
    </>
  );

  const footerStart = progress ? (
    <span role="status" className="text-[12px] theme-muted">
      {waitLeft !== null
        ? t("Next account in {{seconds}} s", { seconds: waitLeft })
        : t("Importing {{current}}/{{total}}...", { current: progress.current, total: progress.total })}
    </span>
  ) : undefined;

  return (
    <Dialog
      title={t("Import Accounts")}
      size="lg"
      maxHeight={640}
      closing={modal.closing}
      onClose={modal.handleClose}
      testId="import-dialog"
      bodyClassName="space-y-3"
      toolbar={
        <div className="ui-seg" role="group" aria-label={t("Import Accounts")}>
          {tabs.map(([id, label]) => (
            <button
              key={id}
              type="button"
              className="ui-seg-item"
              aria-pressed={tab === id}
              onClick={() => chooseTab(id)}
            >
              {label}
            </button>
          ))}
        </div>
      }
      footerStart={footerStart}
      footer={footer}
    >
      {tab === "cookie" && (
        <div className="space-y-2 text-[12px] theme-muted">
          <p>{t("Paste one .ROBLOSECURITY cookie per line, or one username:password:cookie per line.")}</p>
          <p>
            {t(
              "This cookie is the account's whole session: anyone holding it is signed in as that account, with no password and no 2-step verification. Treat it like the account itself."
            )}
          </p>
          <p>
            {t(
              "Where to find it: sign in to roblox.com in your browser, open DevTools (F12) › Application › Cookies › https://www.roblox.com and copy the .ROBLOSECURITY value."
            )}
          </p>
          <p className="text-amber-300/90">
            {t(
              "A username:password:cookie line also saves the password, which is more than the session: it can change the account's email and password, and signing out of every session does not revoke it. It is stored in AccountData.json, which is always encrypted: with this device's key, or with your app password if you set one."
            )}
          </p>
        </div>
      )}

      {tab === "userpass" && (
        <div className="space-y-2 text-[12px] theme-muted">
          <p>{t("One username:password per line. Each one signs in through its own secure browser window.")}</p>
          <p>
            {t(
              "A line that already carries the cookie (username:password:cookie) is imported straight away, with no browser."
            )}
          </p>
        </div>
      )}

      {isTextTab && (
        <textarea
          value={text}
          disabled={busy}
          rows={8}
          spellCheck={false}
          aria-label={tab === "cookie" ? t("Import with cookies") : t("Import with user:pass")}
          placeholder={tab === "cookie" ? t("or drag a cookie in here") : t("username:password")}
          onChange={(event) => setText(event.target.value)}
          onDragOver={(event) => event.preventDefault()}
          onDrop={onDropText}
          className="ui-field w-full resize-y font-mono text-xs"
        />
      )}

      {tab === "legacy" && (
        <div className="space-y-2">
          <p className="text-[12px] theme-muted">
            {t("Pick an AccountData.json from an older install; its accounts join the ones you have.")}
          </p>
          <div
            className={`flex flex-col items-center gap-2 rounded-xl border border-dashed px-4 py-6 text-center ${
              dragging ? "border-[var(--accent-color)]" : "theme-border"
            }`}
            onDragOver={(event) => {
              event.preventDefault();
              setDragging(true);
            }}
            onDragLeave={() => setDragging(false)}
            onDrop={onDropFile}
          >
            <FileUp size={20} strokeWidth={1.6} aria-hidden="true" className="theme-muted" />
            <Button size="sm" variant="secondary" disabled={busy} onClick={() => fileInput.current?.click()}>
              {t("Choose AccountData.json")}
            </Button>
            <span className="text-[11px] theme-muted">{t("Pick a file or drop it here")}</span>
            <input
              ref={fileInput}
              type="file"
              accept=".json,application/json"
              className="hidden"
              onChange={onPickFile}
            />
          </div>
          <p className="text-[12px] theme-muted">
            {fileName ? t("File: {{name}}", { name: fileName }) : t("Pick a file first")}
          </p>
          <p className="text-[11px] theme-muted">{t("Also accepts saved_accounts.json from the evanovar account manager.")}</p>
          {busy && <p className="text-[12px] theme-muted">{t("Opening the file and importing...")}</p>}
        </div>
      )}

      {tab === "passwords" && (
        <PasswordCsvImport onDone={(message) => setResults([{ text: message, ok: true }])} />
      )}

      {results.length > 0 && (
        <div
          role="log"
          className="max-h-48 space-y-0.5 overflow-y-auto rounded-xl border theme-border px-3 py-2 text-[12px]"
        >
          {results.map((line, index) => (
            <div
              key={index}
              data-ok={line.ok ? "true" : "false"}
              className={line.ok ? "text-emerald-400" : "text-red-400"}
            >
              {line.text}
            </div>
          ))}
        </div>
      )}
    </Dialog>
  );
}
