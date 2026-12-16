import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { ChevronRight, Mail, Network, ShieldCheck, Star, Users } from "lucide-react";
import { useStore as useAppStore } from "../../store";
import { useConfirm as useConfirmDialog } from "../../hooks/usePrompt";
import { accountLabel } from "../../utils/accountName";
import { tr, useTr as useText } from "../../i18n/text";
import { failureRow, rowsFromFriendLink } from "../../utils/actionReport";
import { emailCheckRows, emailCheckSummary, type EmailCheckResult } from "../../utils/emailCheck";
import type { Account, FriendLinkState } from "../../types";
import { useSidePopoverFit } from "../ui/fitToViewport";

/**
 * Ações em lote grátis do menu Actions: "Check Accounts" e "Make Friends".
 * Nasceram PRO (`batch_actions`, 13/11/2026) e são grátis nas duas builds
 * desde 03/12/2026 (decisão do dono). O "Follow a user" e a troca de senha em
 * massa continuam PRO (BatchProActions.tsx), e usam daqui o campo do delay.
 */

/**
 * Faixa aceita para o delay entre pedidos de amizade, em segundos. É a mesma
 * do backend (`resolve_friend_delay_ms` limita a 500–60000 ms): um campo que
 * mostra 0,1 s enquanto o backend usa 0,5 s estaria mentindo.
 */
const FRIEND_DELAY_MIN_S = 0.5;
const FRIEND_DELAY_MAX_S = 60;
const FRIEND_DELAY_DEFAULT_S = 2.5;

/** A mensagem das linhas de sessão morta (com "Fazer login de novo" na janela). */
export function loginDetail() {
  return tr("Roblox ended this session. Sign in again to use the account.");
}

/**
 * Segundos entre pedidos de amizade. O ritmo é o que decide se o Roblox
 * aplica rate limit (ou pede captcha) no lote inteiro, e o controle existia
 * só na barra lateral de multi-seleção — que ninguém conseguia abrir e foi
 * apagada, deixando o valor editável apenas pelo INI.
 *
 * Guardado em `Friends.RequestDelayMs` (o mesmo que o backend já consultava
 * quando o pedido vem sem delay explícito): ajustar uma vez basta.
 */
export function useFriendDelay() {
  const store = useAppStore();
  const savedDelayMs = Number(store.settings?.Friends?.RequestDelayMs);
  const savedDelaySeconds =
    Number.isFinite(savedDelayMs) && savedDelayMs > 0 ? savedDelayMs / 1000 : FRIEND_DELAY_DEFAULT_S;
  const [friendDelay, setFriendDelay] = useState(String(savedDelaySeconds));

  // A tela pode abrir antes de as settings chegarem; quando chegam, o campo
  // acompanha — desde que o usuário ainda não tenha digitado nada nele.
  const delayTouchedRef = useRef(false);
  useEffect(() => {
    if (!delayTouchedRef.current) setFriendDelay(String(savedDelaySeconds));
  }, [savedDelaySeconds]);

  function clampedSeconds(): number {
    const parsed = parseFloat(friendDelay.replace(",", "."));
    return Number.isFinite(parsed)
      ? Math.min(Math.max(parsed, FRIEND_DELAY_MIN_S), FRIEND_DELAY_MAX_S)
      : savedDelaySeconds;
  }

  /** Fecha a edição: limita à faixa que o backend respeita e persiste. */
  function commit() {
    const seconds = clampedSeconds();
    setFriendDelay(String(seconds));
    delayTouchedRef.current = false;
    const ms = Math.round(seconds * 1000);
    if (ms === Math.round(savedDelaySeconds * 1000)) return;
    invoke("update_setting", { section: "Friends", key: "RequestDelayMs", value: String(ms) })
      .then(() => store.reloadSettings())
      .catch((e) => store.addToast(tr("Could not save: {{error}}", { error: String(e) })));
  }

  return {
    value: friendDelay,
    setValue(next: string) {
      delayTouchedRef.current = true;
      setFriendDelay(next);
    },
    commit,
    /** O que vai no `invoke`: o campo manda, já limitado. */
    ms: () => Math.round(clampedSeconds() * 1000),
  };
}

/** O campo "Delay between requests (s)" dos dois submenus. */
export function FriendDelayField({ delay }: { delay: ReturnType<typeof useFriendDelay> }) {
  const t = useText();
  return (
    // Rótulo em cima: lado a lado com o campo, ele quebrava em três linhas
    // dentro do menu (medido na tela).
    <label className="flex flex-col gap-1 px-2.5 py-1.5 text-[12px] theme-muted">
      <span>{t("Delay between requests (s)")}</span>
      <input
        type="number"
        min={FRIEND_DELAY_MIN_S}
        max={FRIEND_DELAY_MAX_S}
        step={0.5}
        value={delay.value}
        onChange={(e) => delay.setValue(e.target.value)}
        onBlur={delay.commit}
        onKeyDown={(e) => {
          if (e.key === "Enter") delay.commit();
        }}
        title={t("Seconds to wait between two friend requests.")}
        className="sidebar-input w-full text-[12px] tabular-nums"
      />
    </label>
  );
}

/**
 * Ideia 9: sessão e banimento de cada conta selecionada, só leitura. Logo
 * abaixo, o "Check emails" (lote RAM+, onda 6): e-mail cadastrado e
 * verificado, no mesmo ritmo e com a mesma trava (um lote por vez); o
 * resultado vai para a janela de resultados das ações, com o endereço
 * mascarado, e nunca para o Console.
 */
export function CheckAccountsMenuItem({
  accounts,
  count,
  onClose,
}: {
  accounts: Account[];
  count: number;
  onClose: () => void;
}) {
  const t = useText();
  const store = useAppStore();
  const checkProgress = store.accountCheckProgress;
  const [emailBusy, setEmailBusy] = useState(false);

  async function checkEmails() {
    onClose();
    const ids = accounts.map((a) => a.UserID);
    if (ids.length === 0) return;
    setEmailBusy(true);
    store.startActionReport("check-emails", t("Check emails"), ids);
    try {
      const results = await invoke<EmailCheckResult[]>("check_accounts_email", { userIds: ids });
      store.finishActionReport({
        rows: emailCheckRows(results ?? [], loginDetail(), tr),
        summary: emailCheckSummary(results ?? [], tr),
      });
    } catch (e) {
      store.finishActionReport({
        rows: ids.map((userId) => failureRow(userId, e, loginDetail())),
        summary: tr("Email check failed: {{error}}", { error: String(e) }),
      });
    } finally {
      setEmailBusy(false);
    }
  }

  return (
    <>
      {/* Fica ao lado do Refresh Cookies, mas é o oposto dele: só lê, e não
          desloga ninguém — a segunda linha diz isso. */}
      <button
        onClick={() => {
          onClose();
          void store.checkAccounts(accounts.map((a) => a.UserID));
        }}
        disabled={!!checkProgress || emailBusy}
        className="ui-menu-item items-start"
      >
        <ShieldCheck size={15} strokeWidth={1.8} className="mt-0.5" />
        <span className="min-w-0">
          {checkProgress
            ? t("Checking {{done}}/{{total}}...", checkProgress)
            : t("Check Accounts ({{count}})", { count })}
          <span className="ui-hint block">{t("Session and ban status. Read-only: it doesn't sign anything out.")}</span>
        </span>
      </button>
      <button
        onClick={() => void checkEmails()}
        disabled={!!checkProgress || emailBusy}
        className="ui-menu-item items-start"
      >
        <Mail size={15} strokeWidth={1.8} className="mt-0.5" />
        <span className="min-w-0">
          {t("Check Emails ({{count}})", { count })}
          <span className="ui-hint block">{t("Whether each account has a verified email, shown masked. Read-only.")}</span>
        </span>
      </button>
    </>
  );
}

/**
 * Teto da malha (`MAX_MESH_PAIRS` = 45 no backend): 10 contas. Conta nova
 * mandando dezenas de pedidos tranca (investigação das contas trancadas,
 * 06/12/2026); a estrela não muda.
 */
export const MAX_MESH_ACCOUNTS = 10;

/** Make Friends: todas com todas (mesh) ou todas com uma principal (star). */
export function MakeFriendsMenu({
  accounts,
  count,
  open,
  onToggle,
  busy,
  busyLabel,
  setBusy,
  onClose,
}: {
  accounts: Account[];
  count: number;
  open: boolean;
  onToggle: () => void;
  busy: boolean;
  busyLabel: string;
  setBusy: (busy: boolean) => void;
  onClose: () => void;
}) {
  const t = useText();
  const store = useAppStore();
  const confirm = useConfirmDialog();
  const delay = useFriendDelay();

  async function handleMakeFriends(mode: "mesh" | "star", mainUserId: number | null) {
    onClose();
    if (count < 2) {
      store.addToast(t("Select at least 2 accounts."));
      return;
    }
    const reqCount = mode === "mesh" ? count * (count - 1) : Math.max(0, count - 1) * 2;
    if (
      reqCount > 30 &&
      !(await confirm(
        tr("This will send {{n}} friend requests (~{{min}} min). Roblox may rate-limit new accounts. Continue?", {
          n: reqCount,
          min: Math.ceil((reqCount * 2.5) / 60),
        })
      ))
    ) {
      return;
    }
    setBusy(true);
    const ids = accounts.map((a) => a.UserID);
    store.startActionReport("make-friends", t("Make friends"), ids);
    try {
      const res = await invoke<{
        pairsTotal: number;
        alreadyFriends: number;
        verifiedOk: number;
        failed: number;
      }>("make_selected_friends", {
        userIds: ids,
        mode,
        mainUserId: mode === "star" ? mainUserId : null,
        delayMs: delay.ms(),
      });
      const final = await invoke<FriendLinkState>("get_friend_link_state").catch(() => null);
      store.finishActionReport({
        ...(final?.accounts.length ? { rows: rowsFromFriendLink(final, loginDetail()) } : {}),
        summary: tr("Friends linked: {{ok}} formed, {{already}} already, {{fail}} failed (of {{total}} pairs)", {
          ok: res.verifiedOk,
          already: res.alreadyFriends,
          fail: res.failed,
          total: res.pairsTotal,
        }),
      });
    } catch (e) {
      store.finishActionReport({
        rows: ids.map((userId) => failureRow(userId, e, loginDetail())),
        summary: tr("Friend linking failed: {{error}}", { error: String(e) }),
      });
    } finally {
      setBusy(false);
    }
  }

  const fit = useSidePopoverFit(open, [count]);

  return (
    // Sem `relative`: abre pelo popover das ações e sai da lista que rola dele (fitToViewport.ts).
    <div>
      <button ref={fit.anchorRef} onClick={onToggle} disabled={busy} aria-expanded={open} className="ui-menu-item">
        <Users size={15} strokeWidth={1.8} />
        <span className="flex-1 min-w-0 truncate">{busy ? busyLabel : t("Make Friends ({{count}})", { count })}</span>
        <ChevronRight size={14} strokeWidth={2} className={`transition-transform ${open ? "rotate-180" : ""}`} />
      </button>
      {open && (
        <div ref={fit.boxRef} className="ui-popover rounded-xl absolute bottom-0 end-full z-40 p-1.5 w-60 animate-scale-in max-h-72 overflow-y-auto">
          <FriendDelayField delay={delay} />
          <div className="ui-menu-sep" />
          <button
            onClick={() => handleMakeFriends("mesh", null)}
            disabled={count > MAX_MESH_ACCOUNTS}
            className="ui-menu-item disabled:opacity-50"
          >
            <Network size={15} strokeWidth={1.8} />
            {t("Mesh - all friend all ({{n}} req)", { n: count * (count - 1) })}
          </button>
          {count > MAX_MESH_ACCOUNTS && (
            <p className="px-2 py-1 text-[11px] theme-muted">
              {t("Mesh works with up to {{max}} accounts. Use Star for more.", { max: MAX_MESH_ACCOUNTS })}
            </p>
          )}
          <div className="ui-menu-sep" />
          <div className="ui-menu-heading">{t("Star - pick main")}</div>
          {accounts.map((a) => (
            <button key={a.UserID} onClick={() => handleMakeFriends("star", a.UserID)} className="ui-menu-item">
              <Star size={15} strokeWidth={1.8} />
              <span className="truncate">{accountLabel(a, store)}</span>
            </button>
          ))}
        </div>
      )}
    </div>
  );
}

