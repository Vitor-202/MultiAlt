import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { CircleCheck, Crown, ExternalLink, KeyRound, Loader2 } from "lucide-react";
import { useTr as useText } from "../i18n/text.ts";
import { Button } from "../components/ui/Button";
import { Dialog, DialogSection } from "../components/ui/Dialog";
import { useModalClose } from "../hooks/useModalClose";
import { DiscordGlyph } from "../components/layout/NavSidebar";
import { PRO_COMPILED } from "./compiledEdition";
type reloadIntoMode = any; const reloadIntoMode: any = undefined;
import { activateLicense, activationErrorText, type LicenseStatus } from "./license";
import { publishLicenseStatus } from "./licenseWatch";

/**
 * O desconto de nível do Discord só existe quando o bot manda o nível ao servidor (F-11 da fiscalização v3,
 * 21/11/2026). Até lá a loja não o anuncia (`STORE_DISCORD_LEVEL = "false"` no wrangler.toml do servidor) e
 * o app também não. Ligado em 29/11/2026, junto com a variável do servidor: o nível vem do Lurkr.
 */
export const DISCORD_LEVEL_DISCOUNT_LIVE = true;

type Phase = "idle" | "activating" | "upgrading";

export function PlansUnlock({ status, focusKeySeq }: { status: LicenseStatus | null; focusKeySeq: number }) {
  const t = useText();
  const [open, setOpen] = useState(false);
  const active = status?.state === "active";
  const { visible, closing, handleClose } = useModalClose(open, () => setOpen(false));

  useEffect(() => {
    // Só o pedido novo abre; a licença mudar não reabre a janela.
    if (focusKeySeq > 0 && !active) setOpen(true);
  }, [focusKeySeq]);

  let label: string;
  if (!active) label = t("Unlock PRO");
  else label = t("Update to PRO");

  return (
    <>
      <div className="plans-fab">
        <Button
          data-testid="plans-unlock-button"
          variant={"brand"}
          size="lg"
          aria-haspopup="dialog"
          aria-expanded={open}
          onClick={() => setOpen(true)}
        >
          {(
            <Crown size={16} strokeWidth={2.2} aria-hidden="true" />
          )}
          {label}
        </Button>
      </div>
      {visible ? <PlansUnlockDialog status={status} closing={closing} onClose={handleClose} /> : null}
    </>
  );
}

function PlansUnlockDialog({
  status,
  closing,
  onClose,
}: {
  status: LicenseStatus | null;
  closing: boolean;
  onClose: () => void;
}) {
  const t = useText();
  const [key, setKey] = useState("");
  const [phase, setPhase] = useState<Phase>("idle");
  const [error, setError] = useState(null as string | null);
  const active = status?.state === "active";

  async function activate() {
    if (phase !== "idle" || !key.trim()) return;
    setPhase("activating");
    setError(null);
    try {
      // O resto da tela (a página, o aviso de renovação, Settings, a barra lateral) fica sabendo.
      const next = await activateLicense(key);
      publishLicenseStatus(next);
      setKey("");
      if (PRO_COMPILED && next?.appUnlocked === true && next.freeMode !== true && next.state === "active") {
        reloadIntoMode(false);
      }
    } catch (e) {
      setError(activationErrorText(String(e)));
    } finally {
      setPhase("idle");
    }
  }

  async function openStore() {
    setError(null);
    try {
      // O endereço da loja mora no backend (`LICENSE_STORE_URL`); a tela só pede para abrir.
      await invoke("license_open_store");
    } catch {
      setError("Couldn't open the purchase page.");
    }
  }

  async function upgrade() {
    if (phase !== "idle") return;
    setPhase("upgrading");
    setError(null);
    try {
      // O atualizador baixa, confere a assinatura, instala e reinicia o app.
      await invoke("license_upgrade_to_pro");
    } catch (e) {
      setError(String(e) === "network" ? activationErrorText("network") : "Couldn't download MultiAlt PRO. Try again.");
      setPhase("idle");
    }
  }

  return (
    <Dialog
      title={active ? t("MultiAlt PRO") : t("Unlock MultiAlt PRO")}
      icon={active ? <CircleCheck size={18} strokeWidth={2} /> : <Crown size={18} strokeWidth={2} />}
      size="md"
      onClose={onClose}
      closing={closing}
      trapFocus
      testId="plans-unlock-dialog"
    >
      {active ? (
        <DialogSection title={t("Your plan")}>
          <div data-testid="plans-active" className="plans-status">
            <CircleCheck size={20} strokeWidth={2} aria-hidden="true" className="shrink-0 text-[var(--status-ingame-ink)]" />
            <div className="min-w-0">
              <div className="plans-status-title">
                {t("Your PRO key is active on this PC.")}
              </div>
              <div className="plans-status-sub">
                {(
                  t("Update MultiAlt to the PRO version to use the PRO features.")
                )}
              </div>
            </div>
          </div>
          <div className="plans-unlock-row">
            {(
              <Button variant="brand" onClick={() => void upgrade()} disabled={phase !== "idle"}>
                {phase === "upgrading" ? <Loader2 size={14} className="animate-spin" aria-hidden="true" /> : null}
                {phase === "upgrading" ? t("Downloading MultiAlt PRO...") : t("Update to PRO")}
              </Button>
            )}
          </div>
        </DialogSection>
      ) : (
        <>
          <DialogSection title={t("Activate a key")}>
            <form
              className="plans-key"
              onSubmit={(e) => {
                e.preventDefault();
                void activate();
              }}
            >
              <label htmlFor="plans-key" className="plans-key-label">
                {t("Already have a key?")}
              </label>
              <div className="plans-key-row">
                <span className="plans-key-field">
                  <KeyRound size={15} strokeWidth={1.9} aria-hidden="true" />
                  <input
                    id="plans-key"
                    value={key}
                    onChange={(e) => setKey(e.target.value)}
                    placeholder="MA-XXXX-XXXX-XXXX-XXXX"
                    autoComplete="off"
                    spellCheck={false}
                    autoFocus
                    className="ui-field"
                  />
                </span>
                <Button type="submit" variant="secondary" disabled={phase !== "idle" || !key.trim()}>
                  {phase === "activating" ? <Loader2 size={13} className="animate-spin" aria-hidden="true" /> : null}
                  {t("Activate")}
                </Button>
              </div>
            </form>
          </DialogSection>

          <DialogSection title={t("Buy a key")}>
            <p className="dlg-note">{t("Prices and payment options are on the MultiAlt store website, which opens in your browser.")}</p>
            <div className="plans-unlock-row">
              <Button variant="brand" onClick={() => void openStore()}>
                {t("Buy PRO")}
                <ExternalLink size={14} strokeWidth={2.2} aria-hidden="true" />
              </Button>
            </div>
          </DialogSection>
        </>
      )}

      <DialogSection title={t("Discounts")}>
        <ul data-testid="plans-discounts" className="plans-discounts">
          {DISCORD_LEVEL_DISCOUNT_LIVE ? (
            <li>
              <span className="plans-discount-name">{t("Discord level")}</span>
              <span>{t("A discount that grows with your level in our Discord server. Your Discord account must be at least 2 months old.")}</span>
            </li>
          ) : null}
          <li>
            <span className="plans-discount-name">{t("Loyalty")}</span>
            <span>{t("A discount that grows with every month of uninterrupted PRO. The store shows the exact amount.")}</span>
          </li>
          <li>
            <span className="plans-discount-name">{t("Free keys")}</span>
            <span>{t("Invite friends with your referral link, or win one in our Discord giveaways.")}</span>
          </li>
        </ul>
        <p className="dlg-note">{t("Discounts add up to a limit. The store shows what you get.")}</p>
        <div className="plans-unlock-row">
          {/* Destacado (pedido do dono, 15/11/2026): em `ghost` sumia no fundo do diálogo. */}
          <Button size="sm" variant="tinted" onClick={() => void invoke("open_discord_invite").catch(() => {})}>
            <DiscordGlyph size={15} className="shrink-0" />
            {t("Join Discord")}
          </Button>
        </div>
      </DialogSection>

      {error ? (
        <p role="alert" className="plans-error">
          {t(error)}
        </p>
      ) : null}
    </Dialog>
  );
}
