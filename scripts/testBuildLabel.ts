/**
 * O rótulo de build de teste da barra de título (src/buildInfo.ts, `__TEST_BUILD_LABEL__` no vite.config.ts).
 *
 * Só a build de teste (`bun run build:test`, scripts/buildTestPlan.ts) liga `MULTIALT_TEST_BUILD=1` e ganha o
 * rótulo ("v3.0.2 + test abc1234"). Qualquer outra build — a release do GitHub Actions, o `publish:pro` e o
 * `release:prepare` feitos neste PC — mostra só a versão. Até 03/12/2026 o rótulo valia para toda build fora do
 * GitHub Actions, e o PRO publicado (compilado aqui) aparecia como "test build" ao lado do selo.
 */
export const TEST_BUILD_ENV = "MULTIALT_TEST_BUILD";

export function testBuildLabel(env: Record<string, string | undefined>, git: (args: string) => string): string {
  if (env[TEST_BUILD_ENV] !== "1") return "";
  try {
    return `${git("describe --tags --abbrev=0")} + test ${git("rev-parse --short HEAD")}`;
  } catch {
    return "test build";
  }
}

/** O ambiente de uma build que vai ser publicada: sem a marca de teste, mesmo que o terminal a tenha deixado. */
export function releaseBuildEnv<T extends Record<string, string | undefined>>(env: T): T {
  const out = { ...env };
  delete out[TEST_BUILD_ENV];
  return out;
}
