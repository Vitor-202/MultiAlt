import { useTr } from "../../../i18n/text";
import { useStore } from "../../../store";
import { invoke } from "@tauri-apps/api/core";
import { useState } from "react";
import { useConfirm } from "../../../hooks/usePrompt";
import type { Account } from "../../../types";
import { accountLabel } from "../../../utils/accountName";
import { refreshBlockedByClient } from "../../../utils/actionReport";
import { credentialErrorText } from "../../../utils/credentialErrors";
import { DialogSection } from "../../ui/Dialog";
import { UtilButton } from "../../ui/UtilButton";
import { UtilInput } from "../../ui/UtilInput";
import { AccountSessionsSection } from "../AccountSessionsSection";
import { errorToastText } from "./helpers";

/**
 * Estado do e-mail da conta: `undefined` = ainda lendo, `"error"` = a leitura
 * falhou (a tela mostra "Unknown").
 */
export type EmailState = boolean | "error" | undefined;

type Pending = "password" | "email" | "pin" | "signout" | null;

/**
 * A aba Security: sessões, PIN do Roblox e a Zona de Perigo (trocar a senha e o
 * e-mail da conta de verdade, no Roblox).
 *
 * Regras das credenciais (CLAUDE.md, "senha guardada nunca se perde"):
 * - esta tela nunca grava a senha de conta: só entrega o que foi digitado ao
 *   comando certo; quem guarda a nova é o backend, depois que o Roblox confirma;
 * - nenhuma troca sai sem a confirmação destrutiva;
 * - nova senha em branco (só espaços) nunca é enviada, mas a que é enviada vai
 *   exatamente como foi digitada.
 */
export function SecurityTab({ account, emailState }: { account: Account; emailState: EmailState }) {
  const t = useTr();
  const store = useStore();
  const confirm = useConfirm();
  const userId = account.UserID;
  const name = accountLabel(account, store);

  const [currentPassword, setCurrentPassword] = useState("");
  const [newPassword, setNewPassword] = useState("");
  const [newEmail, setNewEmail] = useState("");
  const [pin, setPin] = useState("");
  const [pending, setPending] = useState<Pending>(null);

  async function changePassword() {
    // Falta campo (ou a nova é só espaço): avisa em vez de calar.
    if (!currentPassword || !newPassword.trim()) {
      store.addToast(t("Fill in the current password and the new password first."), "warn");
      return;
    }
    const ok = await confirm(
      t(
        'Change the Roblox password for "{{account}}"? This changes the password on the real Roblox account, not just in this app, and cannot be undone from here.',
        { account: name }
      ),
      true
    );
    if (!ok) return;
    setPending("password");
    try {
      await invoke("change_password", { userId, currentPassword, newPassword });
      await store.loadAccounts().catch(() => {});
      store.addToast(t("Password changed"));
      setCurrentPassword("");
      setNewPassword("");
    } catch (e) {
      store.addToast(credentialErrorText(e, t));
    } finally {
      setPending(null);
    }
  }

  async function changeEmail() {
    if (!newEmail.trim() || !currentPassword) {
      store.addToast(t("Fill in the new email and the current password first."), "warn");
      return;
    }
    const ok = await confirm(
      t(
        'Change the Roblox email for "{{account}}" to {{email}}? This changes the email on the real Roblox account, not just in this app, and future account recovery goes to the new address.',
        { account: name, email: newEmail }
      ),
      true
    );
    if (!ok) return;
    setPending("email");
    try {
      // A chave é `password`, mas o valor é a senha ATUAL da conta.
      await invoke("change_email", { userId, password: currentPassword, newEmail });
      await store.loadAccounts().catch(() => {});
      store.addToast(t("Email changed"));
      setNewEmail("");
    } catch (e) {
      store.addToast(credentialErrorText(e, t));
    } finally {
      setPending(null);
    }
  }

  async function unlockPin() {
    if (pin.length !== 4) return;
    setPending("pin");
    try {
      const unlocked = await invoke<boolean>("unlock_pin", { userId, pin });
      await store.loadAccounts().catch(() => {});
      store.addToast(unlocked ? t("PIN unlocked") : t("Invalid PIN"));
      setPin("");
    } catch (e) {
      store.addToast(errorToastText(e, t));
    } finally {
      setPending(null);
    }
  }

  async function signOutOthers() {
    // Derruba as sessões abertas por desenho: só depois de a pessoa confirmar.
    if (!(await confirm(t("End every other session of this account?")))) return;
    setPending("signout");
    try {
      let ok: boolean;
      try {
        ok = await store.refreshCookie(userId);
      } catch (e) {
        if (!refreshBlockedByClient(e)) throw e;
        // A conta está jogando: acabar com as outras sessões pode derrubar o
        // cliente. Pergunta de novo, com o motivo; só com "sim" força.
        const playing = await confirm(
          t("This account is in game right now. Ending its other sessions can disconnect it. Continue?"),
          true
        );
        if (!playing) return;
        ok = await store.refreshCookie(userId, true);
      }
      store.addToast(ok ? t("The other sessions were ended") : t("Signing out failed"));
    } catch (e) {
      store.addToast(errorToastText(e, t));
    } finally {
      setPending(null);
    }
  }

  const emailChip =
    emailState === undefined ? (
      <span className="au-shimmer gl-shimmer" aria-hidden="true" />
    ) : emailState === "error" ? (
      <span className="ui-chip">{t("Unknown")}</span>
    ) : emailState ? (
      <span className="ui-chip acct-chip-ok">{t("Verified")}</span>
    ) : (
      <span className="ui-chip ui-chip-warn">{t("Not verified")}</span>
    );

  return (
    <>
      <DialogSection title="Sessions">
        <div className="dlg-stack">
          <AccountSessionsSection userId={userId} hidden={store.hideUsernames} />
          <div className="au-rows">
            <div className="au-row">
              <div className="au-row-text">
                <span className="au-row-label">{t("Sign out of other sessions")}</span>
                <span className="au-row-hint">
                  {t("Signs this account out on every other device and browser. This app gets a fresh session.")}
                </span>
              </div>
              <UtilButton onClick={signOutOthers} disabled={pending === "signout"}>
                Sign out
              </UtilButton>
            </div>
          </div>
        </div>
      </DialogSection>

      <DialogSection title="Roblox PIN">
        <div className="dlg-stack">
          <p className="dlg-note">
            {t(
              "This is the Roblox account PIN set on roblox.com, not this app's password and not the encryption password. Unlocking it lets this account's Roblox settings be changed again; Roblox decides how long that lasts and re-locks the account on its own."
            )}
          </p>
          <div className="dlg-inline au-narrow">
            <div className="dlg-grow">
              <UtilInput
                type="pin"
                value={pin}
                onChange={setPin}
                maxLength={4}
                placeholder="Roblox account PIN (4 digits)"
                onKeyDown={(event) => {
                  if (event.key === "Enter") void unlockPin();
                }}
              />
            </div>
            <UtilButton onClick={unlockPin} disabled={pin.length !== 4 || pending === "pin"}>
              Unlock
            </UtilButton>
          </div>
        </div>
      </DialogSection>

      <DialogSection title="Danger Zone" danger>
        <div className="dlg-stack">
          <div className="au-email-status">
            <span className="au-row-label">{t("Email")}</span>
            {emailChip}
          </div>
          <div className="au-narrow">
            <UtilInput type="password" value={currentPassword} onChange={setCurrentPassword} placeholder="Current Password" />
          </div>
          <div className="dlg-inline au-narrow">
            <div className="dlg-grow">
              <UtilInput type="password" value={newPassword} onChange={setNewPassword} placeholder="New Password" />
            </div>
            <UtilButton variant="danger" onClick={changePassword} disabled={pending === "password"}>
              Change Password
            </UtilButton>
          </div>
          <div className="dlg-inline au-narrow">
            <div className="dlg-grow">
              <UtilInput value={newEmail} onChange={setNewEmail} placeholder="New email (needs the current password)" />
            </div>
            <UtilButton variant="danger" onClick={changeEmail} disabled={pending === "email"}>
              Change Email
            </UtilButton>
          </div>
        </div>
      </DialogSection>
    </>
  );
}
