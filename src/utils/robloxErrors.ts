import type { TOptions } from "i18next";

/**
 * O Windows recusa a segunda instância do Roblox quando o mutex do cliente já
 * está tomado, e o backend devolve isso como texto. Quando é esse o caso, a tela
 * oferece "Fechar todos os Roblox", que é a única saída — daí a necessidade de
 * reconhecer a mensagem.
 *
 * A deteção vivia copiada em três telas (`App`, a sidebar de multi-seleção — hoje
 * apagada — e `BottingDialog`), com o
 * mesmo par de substrings escrito à mão nos três: mudar a frase no Rust exigia
 * lembrar de todos. Agora é um lugar só, com teste.
 */
export function isMultiRobloxCloseProcessError(message: string | null | undefined): boolean {
  const text = (message ?? "").toLowerCase();
  if (text.includes("failed to enable multi roblox")) {
    return true;
  }
  return text.includes("multi roblox") && text.includes("close all roblox process");
}

/**
 * O código que o backend devolve quando o usuário dispara um launch com outro
 * em andamento (`LAUNCH_ALREADY_ACTIVE` em `commands/launch.rs`).
 *
 * Vem como código e não como frase porque a tradução é aqui: o Rust não tem o
 * catálogo do i18n.
 */
export const LAUNCH_ALREADY_ACTIVE_CODE = "launch-already-active";

/**
 * Duas sequências de launch não podem rodar juntas — elas disputariam o mutex
 * do Multi Roblox, o registro e o `ClientAppSettings.json`. Quando o backend
 * recusa, a tela tem de dizer isso com palavras, não despejar o código.
 */
export function isLaunchAlreadyActiveError(error: unknown): boolean {
  return String(error ?? "").includes(LAUNCH_ALREADY_ACTIVE_CODE);
}

/**
 * Marcador no começo do erro de launch quando o Roblox recusa o ticket porque a
 * conta está banida ou restrita (403 "User is moderated"). Mesmo valor de
 * `ACCOUNT_MODERATED_CODE` em `api/auth.rs`; o texto do Roblox vem depois dele.
 */
export const ACCOUNT_MODERATED_CODE = "account-moderated";

/** Frases do launch pulado pela checagem de moderação (`commands/moderation.rs`). */
const SKIPPED_BANNED_PREFIXES = ["Skipped: this account is banned", "Skipped: Roblox terminated this account"];

/**
 * O erro diz que a conta está banida ou restrita? Vale o marcador tipado (que
 * pode estar dentro de um texto maior, como o do Auto Rejoin) e o launch
 * pulado pela checagem de moderação.
 */
export function isAccountModeratedError(error: unknown): boolean {
  const text = String(error ?? "");
  return text.includes(ACCOUNT_MODERATED_CODE) || SKIPPED_BANNED_PREFIXES.some((prefix) => text.startsWith(prefix));
}

/** O texto do Roblox, sem o marcador: o que "Detalhes" e "Copy for support" mostram. */
export function moderatedErrorDetail(error: unknown): string {
  return String(error ?? "").replace(`${ACCOUNT_MODERATED_CODE}: `, "");
}

/** "<conta> está banida ou restrita…" (uma conta) ou "N contas…: A, B". */
export function moderatedNoticeText(names: readonly string[], t: (text: string, options?: TOptions) => string): string {
  if (names.length === 1) {
    return t("{{name}} is banned or restricted by Roblox, so it can't join games.", { name: names[0] });
  }
  return t("{{count}} accounts are banned or restricted by Roblox, so they can't join games: {{names}}", {
    count: names.length,
    names: names.join(", "),
  });
}

/** A segunda linha, que aponta para o botão "Open in browser". */
export function moderatedHintText(count: number, t: (text: string) => string): string {
  return count === 1
    ? t("Open it in the browser to see the reason and whether it can be fixed or appealed.")
    : t("Open each one in the browser to see the reason and whether it can be fixed or appealed.");
}

/**
 * O mesmo 403 "User is moderated" vem da trava "confirme que é humano"
 * (captcha). Com o estado lido do Roblox dizendo `locked`, o aviso não fala
 * em ban: diz o que fazer.
 */
export function lockedNoticeText(names: readonly string[], t: (text: string, options?: TOptions) => string): string {
  if (names.length === 1) {
    return t("Not a ban: Roblox wants you to confirm you're human on {{name}}.", { name: names[0] });
  }
  return t("Not a ban: Roblox wants you to confirm you're human on {{count}} accounts: {{names}}", {
    count: names.length,
    names: names.join(", "),
  });
}

/**
 * A conta foi para o grupo Moderated por uma trava "confirme que é humano"?
 * `state` é o estado do Roblox que vem no evento `account-moderated`.
 */
export function movedToModeratedIsLock(state: unknown): boolean {
  return state === "locked";
}

/** A segunda linha do aviso de trava. */
export function lockedHintText(count: number, t: (text: string) => string): string {
  return count === 1
    ? t("Open it in the browser, finish the check there, then try again.")
    : t("Open each one in the browser, finish the check there, then try again.");
}

const EVENT_HELD_ADMIN =
  "Another Roblox window could not be unlocked (it may be running as administrator). Launching now would close it, so this launch was skipped.";
const EVENT_HELD =
  "Another Roblox window could not be unlocked. Launching now would close it, so this launch was skipped.";
/** Outro programa (Fishtrap, Real) segura a trava; o nome dele vem depois. */
const EVENT_HELD_BY_PROGRAM =
  "Another program is holding the Roblox lock that allows several windows, so this launch was skipped. Close it and try again:";

/**
 * Erro de launch na língua da tela. As frases que o backend escreve em inglês
 * quando pula o launch porque outro cliente ainda segura o
 * `ROBLOX_singletonEvent` (`MULTI_ROBLOX_EVENT_HELD*` em
 * platform/windows/core.rs — o teste lê a lista do fonte do Rust) são
 * trocadas pela tradução, inclusive dentro de um texto maior. Erro inteiro
 * que é chave do catálogo também sai traduzido; o resto passa como veio.
 */
export function launchErrorText(error: unknown, t: (text: string) => string): string {
  const text = String(error ?? "");
  // Banida/restrita: a frase simples no lugar do JSON do Roblox (que continua
  // nos detalhes). O launch pulado já vem em frase, com data e nota.
  if (text.includes(ACCOUNT_MODERATED_CODE)) {
    return t("This account is banned or restricted by Roblox, so it can't join games.");
  }
  const held = [
    [EVENT_HELD_ADMIN, () => t("Another Roblox window could not be unlocked (it may be running as administrator). Launching now would close it, so this launch was skipped.")],
    [EVENT_HELD, () => t("Another Roblox window could not be unlocked. Launching now would close it, so this launch was skipped.")],
    [EVENT_HELD_BY_PROGRAM, () => t("Another program is holding the Roblox lock that allows several windows, so this launch was skipped. Close it and try again:")],
  ] as const;
  for (const [english, translated] of held) {
    if (text.includes(english)) return text.replace(english, translated());
  }
  // A fila soltou a conta sem terminar (`LaunchQueue::release`, commands/launch.rs).
  if (text === "The launch stopped before it finished") return t("The launch stopped before it finished");
  // Outro erro inteiro que é chave do catálogo sai traduzido; o resto, como
  // veio (o i18next devolve a própria chave quando ela falta).
  return t(text);
}
