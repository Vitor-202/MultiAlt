// Catálogo dos blocos da release, com o tempo previsto de cada um (fonte única: o workflow, o `release:prepare` e a
// tela única leem daqui). `where` diz onde o bloco roda: `open` (workflow do repositório aberto), `runner` (workflow
// PRO no runner do PC) ou `pc` (o próprio `release:prepare`). Código PRO nunca roda no aberto.

const b = (id, product, edition, where, phase, minutes) => ({ id, product, edition, where, phase, minutes });

export const RELEASE_BLOCKS = [
  // Tempos medidos no ensaio de 12/12/2026 (GitHub gratuito + PC do dono); `hi` é o teto do aviso LENTO.
  // Grátis, no workflow do aberto.
  b("meta", "free", null, "open", 1, [1, 2]),
  b("testes-frontend-win", "free", null, "open", 1, [8, 12]),
  b("build-padrao", "free", "standard", "open", 1, [8, 17]),
  b("abrir-padrao", "free", "standard", "open", 2, [2, 5]),
  b("pilha-padrao", "free", "standard", "open", 2, [1, 3]),
  b("prateleira-gratis", "free", null, "open", 3, [1, 2]),
  // Grátis, no PC (o canário e o scan são privados ou lentos demais para o runner).
  b("abrir-no-pc", "free", null, "pc", 4, [2, 5]),
  b("scan-gratis", "free", null, "pc", 4, [4, 9]),
  b("canario-gratis", "free", null, "pc", 4, [1, 3]),
  // PRO, no runner deste PC (os blocos andam em fila).
  b("build-pro-padrao", "pro", "standard", "runner", 1, [7, 15]),
  b("abrir-pro-padrao", "pro", "standard", "runner", 2, [1, 3]),
  b("pilha-pro-padrao", "pro", "standard", "runner", 2, [1, 3]),
  b("canario-pro-padrao", "pro", "standard", "runner", 2, [1, 3]),
  b("scan-pro-padrao", "pro", "standard", "runner", 2, [3, 10]),
  b("prateleira-pro", "pro", null, "runner", 3, [1, 3]),
];

export function blocksOf(product, where) {
  return RELEASE_BLOCKS.filter((x) => x.product === product && (where === undefined || x.where === where));
}

function blockById(id) {
  const found = RELEASE_BLOCKS.find((x) => x.id === id);
  if (!found) throw new Error(`Unknown release block: ${id}`);
  return found;
}

// O teto do bloco: o dobro do fim da faixa prevista.
export function timeoutFor(id) {
  return Math.ceil(blockById(id).minutes[1] * 2);
}

// Uma linha por bloco: `id | previsto lo–hi | levou N | ok|LENTO|falhou`.
export function timesTable(results) {
  return results
    .map((r) => {
      const [lo, hi] = blockById(r.id).minutes;
      const status = r.conclusion !== "success" ? "falhou" : r.minutes > hi ? "LENTO" : "ok";
      return `${r.id} | previsto ${lo}–${hi} | levou ${r.minutes} | ${status}`;
    })
    .join("\n");
}
