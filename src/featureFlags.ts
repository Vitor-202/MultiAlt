

type EnvValue = string | boolean | undefined;

/** Reads a build-time switch; anything unrecognised keeps the default. */
function parseBooleanEnv(raw: EnvValue, fallback: boolean): boolean {
  if (typeof raw === "boolean") return raw;
  const text = (raw ?? "").trim().toLowerCase();
  if (["1", "true", "yes", "on"].includes(text)) return true;
  if (["0", "false", "no", "off"].includes(text)) return false;
  return fallback;
}

/**
 * Página Web Server (API HTTP local). Anda com a feature Rust `webserver`, no
 * `standard` da edição única desde a 3.3.0. Desligada, o item some da barra.
 */
export const ENABLE_WEBSERVER = parseBooleanEnv(import.meta.env.VITE_ENABLE_WEBSERVER, true);

/**
 * Distribuir avatares salvos entre várias contas (aba Distribute da página
 * Avatars). Anda junto com a feature Rust `avatar-batch` (no `standard`).
 * Desligada, a aba só diz que a distribuição não está na build (ver
 * docs/features/avatars.md).
 */
export const ENABLE_AVATAR_BATCH = parseBooleanEnv(import.meta.env.VITE_ENABLE_AVATAR_BATCH, true);

/**
 * Botão "Help" no rodapé da barra lateral: abre o FAQ local (`FaqDialog`).
 * Esteve escondido de 08/10/2026 até a onda 8 do lote RAM+ (05/12/2026), que o
 * reaproveitou como FAQ; o passo a passo da primeira vez continua dentro do FAQ
 * e em Settings › App › "Open Walkthrough".
 *
 * Para esconder de novo: compile com `VITE_ENABLE_HELP_BUTTON=false`. Ver
 * docs/features/ui-layout.md.
 */
export const ENABLE_HELP_BUTTON = parseBooleanEnv(import.meta.env.VITE_ENABLE_HELP_BUTTON, true);

/**
 * Página "Groups" da barra lateral. Ficou escondida de 08/10 a 13/10/2026: a
 * entrada pela API esbarrava sempre num quebra-cabeça do Roblox, e no
 * navegador da conta o botão de entrar ficava atrás do aviso de termos novos.
 * Desde 13/10/2026 a entrada é pelo navegador da própria conta (medido com
 * contas de teste: entra sem pedir nada), e a página voltou.
 *
 * Para esconder de novo: compile com `VITE_ENABLE_GROUPS=false` ou troque o
 * padrão abaixo para `false`. Ver docs/features/groups.md.
 *
 * PRO desde 12/11/2026 (`groups`): esta flag só decide se o item aparece na
 * barra. Na build grátis ele aparece com o selo PRO e abre a tela de bloqueio
 * (App.tsx, `ProPage`); a página de verdade nem entra no bundle.
 */
export const ENABLE_GROUPS = parseBooleanEnv(import.meta.env.VITE_ENABLE_GROUPS, true);

/**
 * Modo "Roblox Player automation (Python)" da página Scripts. Anda junto com as
 * features Rust `python-scripts` / `python-dev-pipe`. Desligado, a página
 * Scripts fica só com a automação em JavaScript, sem o seletor de modo.
 * Ver docs/features/python-automation.md (desenho em docs/superpowers/specs).
 */
export const ENABLE_PYTHON_SCRIPTS = false;
