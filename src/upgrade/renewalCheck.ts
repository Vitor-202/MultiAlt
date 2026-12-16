import { invoke } from "@tauri-apps/api/core";
import { refreshLicense } from "./license";
import { reloadLicenseStatus } from "./licenseWatch";

/** Sem voltar à janela, a checagem sai depois deste tempo (quem renova no celular, ou deixa o navegador aberto). */
export const RENEWAL_CHECK_FALLBACK_MS = 5 * 60_000;
/** Voltar à janela antes disto não conta (o foco que o próprio navegador devolve ao abrir): espera a volta de verdade. */
export const RENEWAL_MIN_AWAY_MS = 10_000;

let disarm: (() => void) | null = null;

/**
 * Depois de abrir a página de renovar: UMA checagem automática, ao voltar o foco
 * para o app (depois de `RENEWAL_MIN_AWAY_MS`) ou, no máximo, `RENEWAL_CHECK_FALLBACK_MS` depois. Quem renova com a
 * mesma key volta ao PRO sem clicar em "Já renovei". Uma só vez por abertura da página: abrir de novo reinicia a
 * espera (nunca duas ao mesmo tempo), e a checagem não se repete sozinha — com o fim confirmado, o app não volta a
 * perguntar enquanto ninguém abrir a página ou clicar.
 */
export function armRenewalCheck(): void {
  disarm?.();
  const openedAt = Date.now();
  let timer: ReturnType<typeof setTimeout> | undefined;
  const stop = () => {
    window.removeEventListener("focus", onFocus);
    if (timer !== undefined) clearTimeout(timer);
    if (disarm === stop) disarm = null;
  };
  const run = () => {
    stop();
    void refreshLicense()
      .catch(() => undefined)
      .then(() => reloadLicenseStatus());
  };
  function onFocus() {
    if (Date.now() - openedAt >= RENEWAL_MIN_AWAY_MS) run();
  }
  window.addEventListener("focus", onFocus);
  timer = setTimeout(run, RENEWAL_CHECK_FALLBACK_MS);
  disarm = stop;
}

/** Cancela a checagem armada (nada a fazer se não há). */
export function cancelRenewalCheck(): void {
  disarm?.();
}

/** Abre a página de renovar/comprar pelo backend (o nome do comando vem de quem chama) e, se abriu, arma a checagem única de depois. */
export async function openRenewalPage(command: string): Promise<void> {
  await invoke(command);
  armRenewalCheck();
}
