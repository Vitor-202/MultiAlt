import { useStore } from "../../store.tsx";
import { useTr } from "../../i18n/text.ts";
import type { UseSettingsReturn } from "../../hooks/useSettings";
import { ActionCard } from "./settingsParts";
import { SettingsPane } from "./settingsLayout";
import { SettingsGroup } from "./SettingsGroup";
import { StuckProcesses } from "./checks/StuckProcesses";
import { Cleanup } from "./checks/Cleanup";
import { RobloxClientCard, RobloxStatusRow } from "./checks/RobloxHealth";

/**
 * Settings › Checks and cleanup: os checklists num lugar só (pedido do dono,
 * 26/10/2026 — o do launch ficava em Launch e o do navegador em Accounts, e
 * ninguém achava) e, desde o lote RAM+ (onda 5), as ferramentas de rodar uma
 * vez: processos presos, limpeza, status do Roblox e o cartão do cliente. O
 * "Report a problem" das quedas fica só na página Session (pedido do dono,
 * 15/11/2026). `active`: a seção fica montada escondida (busca da página), e
 * nada é pedido ao backend até ela abrir.
 */
export function ChecksTab({ s, active }: { s: UseSettingsReturn; active: boolean }) {
  const t = useTr();
  const store = useStore();

  return (
    <SettingsPane>
      <SettingsGroup
        id="checks-checklists"
        title={t("Checks")}
        description={t("Something does nothing? Run the matching check: it says what is in the way and what to do.")}
      >
      {/* Ideia 16: a mesma checagem que a faixa de erro do launch abre. */}
      <ActionCard
        title={t("Launch does nothing?")}
        description={t(
          "Checks Roblox, folders, internet, stuck Roblox processes and Multi Roblox. It never closes anything."
        )}
        action={t("Run check")}
        onAction={() => store.setDiagnosticsOpen(true)}
      />
      {/* Um usuário relatou o navegador "não fazer nada" no login — era o
          Chrome do PC, usado quando o download falha. A checagem diz qual abre
          e se ele responde (chromium/diagnose.rs). */}
      <ActionCard
        title={t("Login browser does nothing?")}
        description={t(
          "Checks which browser logins use, whether it opens and answers, and whether the Roblox page loads. Downloads nothing."
        )}
        action={t("Run check")}
        onAction={() => store.setBrowserCheckOpen(true)}
      />
      </SettingsGroup>
      {/* TODO(D1): o cartão do cliente do Roblox (checks/RobloxHealth.tsx) vai
          para Settings › Startup › Roblox client quando a Frente D1 entrar na
          develop (ela mexe nesse arquivo). Até lá fica aqui, sem subgrupo. */}
      <div data-testid="roblox-health">
        <RobloxStatusRow active={active} />
        <RobloxClientCard s={s} active={active} />
      </div>
      <StuckProcesses s={s} />
      <Cleanup active={active} />
    </SettingsPane>
  );
}
