import { afterEach, describe, expect, it, vi } from "vitest";
import {
  collectGroupNames,
  getFreshnessColor,
  groupLabel,
  MAX_ALIAS_LENGTH,
  orderGroupKeys,
  parseGroupName,
  parseAccountDate,
  parseGroupOrder,
  serializeGroupOrder,
  timeAgo,
} from "./types";
// A máscara mora em utils/accountName.ts; os casos daqui continuam valendo.
import { maskAccountName } from "./utils/accountName";
import { makeAccount } from "./test-utils/renderWithStore";

const NOW = new Date("2026-01-15T12:00:00.000Z").getTime();

function ago(ms: number) {
  return new Date(NOW - ms).toISOString();
}

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;

afterEach(() => {
  vi.useRealTimers();
});

describe("groupLabel", () => {
  // Tradução falsa: marca o que passou pelo t().
  const t = (key: string) => `<${key}>`;

  it("translates the groups the app creates by itself", () => {
    // O grupo das contas moderadas é gravado como "moderadas" (MODERATED_GROUP
    // no backend) e aparecia em português para todo mundo (relato do Discord).
    expect(groupLabel("moderadas", t)).toBe("<Moderated>");
    expect(groupLabel("Default", t)).toBe("<Default>");
    expect(groupLabel("", t)).toBe("<Default>");
  });

  it("shows the user's own groups as typed, without the order number", () => {
    expect(groupLabel("Alts", t)).toBe("Alts");
    expect(groupLabel("10 Alts", t)).toBe("Alts");
    expect(groupLabel("Moderadas", t)).toBe("Moderadas");
  });
});

describe("parseGroupName", () => {
  it("extracts a numeric sort prefix and strips it from the label", () => {
    expect(parseGroupName("10 Bots")).toEqual({ sortKey: 10, displayName: "Bots" });
    expect(parseGroupName("001 Mains")).toEqual({ sortKey: 1, displayName: "Mains" });
    expect(parseGroupName("7Alts")).toEqual({ sortKey: 7, displayName: "Alts" });
  });

  it("consumes the whitespace that follows the prefix", () => {
    expect(parseGroupName("3   Spaced")).toEqual({ sortKey: 3, displayName: "Spaced" });
  });

  it("falls back to a huge sort key for unprefixed groups", () => {
    expect(parseGroupName("Default")).toEqual({ sortKey: 999999, displayName: "Default" });
    expect(parseGroupName("")).toEqual({ sortKey: 999999, displayName: "" });
  });

  // O prefixo antigo parava em 3 digitos, entao "2024 Alts" virava "4 Alts" na
  // tela: o usuario digitava um ano e via o nome partido ao meio.
  it("takes the whole run of leading digits, not just three", () => {
    expect(parseGroupName("2024 Alts")).toEqual({ sortKey: 2024, displayName: "Alts" });
    expect(parseGroupName("1234 Group")).toEqual({ sortKey: 1234, displayName: "Group" });
  });

  it("keeps the original text when the prefix is the whole name", () => {
    expect(parseGroupName("42")).toEqual({ sortKey: 42, displayName: "42" });
  });
});

describe("timeAgo", () => {
  it("returns 'never' for an empty date", () => {
    expect(timeAgo("")).toBe("never");
  });

  it("formats minutes, hours and days", () => {
    vi.useFakeTimers();
    vi.setSystemTime(NOW);

    expect(timeAgo(ago(30_000))).toBe("now");
    expect(timeAgo(ago(5 * MINUTE))).toBe("5m");
    expect(timeAgo(ago(3 * HOUR))).toBe("3h");
    expect(timeAgo(ago(2 * DAY))).toBe("2d");
  });

  it("switches to months and years past the thresholds", () => {
    vi.useFakeTimers();
    vi.setSystemTime(NOW);

    expect(timeAgo(ago(31 * DAY))).toBe("1mo");
    expect(timeAgo(ago(200 * DAY))).toBe("6mo");
    expect(timeAgo(ago(400 * DAY))).toBe("1y");
  });

  it("clamps future dates to 'just now'", () => {
    vi.useFakeTimers();
    vi.setSystemTime(NOW);
    expect(timeAgo(new Date(NOW + HOUR).toISOString())).toBe("just now");
  });
});

/**
 * O backend grava as datas da conta em UTC **sem** o "Z" (`csharp_datetime`,
 * formato herdado do RAM). Lida como hora local, a data de quem jogou há
 * menos de 3 h (Brasília, UTC-3) caía no futuro e a linha dizia "just now"
 * (relato do dono, 26/10/2026: contas fechadas havia meia hora).
 */
describe("parseAccountDate", () => {
  it("reads a date without a timezone as UTC, like the backend writes it", () => {
    expect(parseAccountDate("2026-10-26T07:40:00.123").toISOString()).toBe("2026-10-26T07:40:00.123Z");
    expect(parseAccountDate("2026-10-26T07:40:00").toISOString()).toBe("2026-10-26T07:40:00.000Z");
    // Com 7 casas (o formato do C#), também.
    expect(parseAccountDate("2020-01-02T03:04:05.1234567").toISOString()).toBe("2020-01-02T03:04:05.123Z");
  });

  it("keeps a date that already says its timezone", () => {
    expect(parseAccountDate("2026-10-26T07:40:00Z").toISOString()).toBe("2026-10-26T07:40:00.000Z");
    expect(parseAccountDate("2026-10-26T04:40:00-03:00").toISOString()).toBe("2026-10-26T07:40:00.000Z");
    expect(parseAccountDate("2026-10-26T10:40:00.5+03:00").toISOString()).toBe("2026-10-26T07:40:00.500Z");
  });

  it("makes timeAgo count from the backend's UTC date", () => {
    vi.useFakeTimers();
    vi.setSystemTime(NOW);
    const backend = new Date(NOW - 30 * MINUTE).toISOString().replace("Z", "");
    expect(timeAgo(backend)).toBe("30m");
  });
});

describe("getFreshnessColor", () => {
  it("leaves an account that was never used unpainted", () => {
    // Sem LastUse nao ha idade conhecida: pintar de vermelho fazia a conta
    // recem-importada parecer uma sessao quebrada.
    expect(getFreshnessColor("")).toBeNull();
  });

  it("returns null while the account is fresh", () => {
    vi.useFakeTimers();
    vi.setSystemTime(NOW);
    expect(getFreshnessColor(ago(0))).toBeNull();
    expect(getFreshnessColor(ago(19 * DAY))).toBeNull();
  });

  it("fades from amber to orange between 20 and 30 days", () => {
    vi.useFakeTimers();
    vi.setSystemTime(NOW);

    expect(getFreshnessColor(ago(20 * DAY))).toBe("rgb(255,204,77)");
    expect(getFreshnessColor(ago(25 * DAY))).toBe("rgb(252,160,50)");
    expect(getFreshnessColor(ago(30 * DAY))).toBe("rgb(249,115,22)");
    // past 30 days the ramp is clamped
    expect(getFreshnessColor(ago(100 * DAY))).toBe("rgb(249,115,22)");
  });

  it("never reaches the red reserved for an invalid session", () => {
    vi.useFakeTimers();
    vi.setSystemTime(NOW);

    for (const days of [20, 22, 25, 28, 30, 60, 365, 3650]) {
      const color = getFreshnessColor(ago(days * DAY));
      const channels = color?.match(/\d+/g)?.map(Number) ?? [];
      expect(channels).toHaveLength(3);
      // O vermelho de "sessao invalida" tem o verde perto de zero; o
      // envelhecimento tem que continuar legivelmente ambar/laranja.
      expect(channels[1]).toBeGreaterThanOrEqual(100);
    }
  });
});

describe("collectGroupNames", () => {
  // Fonte compartilhada: o `allGroups` da BottomActionBar sai daqui
  // (allGroups), e agora tambem pelos campos de texto livre que viram
  // <datalist> (GeneratorDialog). Mesma logica: valor cru de
  // `Group`, "Default" para vazio, ordenado, sem repetir.
  it("dedupes groups and defaults an empty group to Default", () => {
    const accounts = [
      makeAccount({ UserID: 1, Group: "Spare" }),
      makeAccount({ UserID: 2, Group: "Spare" }),
      makeAccount({ UserID: 3, Group: "" }),
      makeAccount({ UserID: 4, Group: "Alts" }),
    ];
    expect(collectGroupNames(accounts)).toEqual(["Alts", "Default", "Spare"]);
  });

  it("returns an empty list for no accounts", () => {
    expect(collectGroupNames([])).toEqual([]);
  });

  it("is case-sensitive — 'spare' and 'Spare' are different options", () => {
    // Backlog: digitar "spare" minusculo cria um grupo separado de "Spare"
    // porque o agrupamento e por texto literal. O datalist deve oferecer os
    // dois exatamente como estao, nao normalizar um no outro.
    const accounts = [makeAccount({ UserID: 1, Group: "Spare" }), makeAccount({ UserID: 2, Group: "spare" })];
    expect(collectGroupNames(accounts)).toEqual(["Spare", "spare"]);
  });

  it("keeps the leading number prefix intact — must NOT run values through parseGroupName", () => {
    // Bug de P0 que nao pode voltar: se a opcao oferecida fosse o displayName
    // de parseGroupName ("Alts" em vez de "10 Alts"), escolher a opcao do
    // datalist reescreveria a conta para um grupo diferente do que ela
    // realmente pertence, perdendo o prefixo de ordenacao.
    const accounts = [makeAccount({ UserID: 1, Group: "10 Alts" }), makeAccount({ UserID: 2, Group: "2024 Bots" })];
    expect(collectGroupNames(accounts)).toEqual(["10 Alts", "2024 Bots"]);
  });
});

describe("maskAccountName", () => {
  it("returns the name untouched while Hidden is off", () => {
    expect(maskAccountName("ann", false, 2)).toBe("ann");
    expect(maskAccountName("ann", false, 0)).toBe("ann");
  });

  it("keeps only the configured preview letters while Hidden is on", () => {
    expect(maskAccountName("annabelle", true, 3)).toBe("ann********");
  });

  it("hides the whole name when no preview letters are configured", () => {
    expect(maskAccountName("annabelle", true, 0)).toBe("************");
  });

  it("hides the whole name when the preview would show all of it", () => {
    expect(maskAccountName("ann", true, 3)).toBe("************");
    expect(maskAccountName("ann", true, 9)).toBe("************");
  });

  it("masks a 240-character alias the same way as a short one", () => {
    // O alias agora aceita ate MAX_ALIAS_LENGTH caracteres — a mascara nao
    // pode vazar o tamanho real do nome escondendo mais ou menos estrelas.
    const longName = "a".repeat(MAX_ALIAS_LENGTH);
    expect(maskAccountName(longName, true, 3)).toBe("aaa********");
    expect(maskAccountName(longName, true, 0)).toBe("************");
  });
});

describe("MAX_ALIAS_LENGTH", () => {
  it("is 240 characters", () => {
    expect(MAX_ALIAS_LENGTH).toBe(240);
  });
});

/**
 * A ordem manual dos grupos vive em `General.GroupOrder`. Ela é guardada em
 * JSON porque nome de grupo é texto livre e pode conter vírgula — o separador
 * que as outras chaves de lista do INI usam.
 */
describe("parseGroupOrder", () => {
  it("lê a lista gravada, na ordem", () => {
    expect(parseGroupOrder('["Zeta","5 Mains","Alts, velhas"]')).toEqual([
      "Zeta",
      "5 Mains",
      "Alts, velhas",
    ]);
  });

  it("nome com vírgula sobrevive à volta completa", () => {
    const nomes = ["Alts, velhas", "Mains"];
    expect(parseGroupOrder(serializeGroupOrder(nomes))).toEqual(nomes);
  });

  it("valor estragado vira 'sem ordem manual' em vez de erro", () => {
    // A lista de contas não pode deixar de abrir por uma linha torta no INI.
    expect(parseGroupOrder(undefined)).toEqual([]);
    expect(parseGroupOrder("")).toEqual([]);
    expect(parseGroupOrder("Zeta,Mains")).toEqual([]);
    expect(parseGroupOrder('{"a":1}')).toEqual([]);
    expect(parseGroupOrder("[1,2]")).toEqual([]);
  });

  it("ignora repetido e vazio", () => {
    expect(parseGroupOrder('["Zeta","Zeta","","Mains"]')).toEqual(["Zeta", "Mains"]);
  });
});

describe("orderGroupKeys", () => {
  it("põe na frente o que foi arrastado, na ordem deixada", () => {
    expect(orderGroupKeys(["Zeta", "5 Mains", "20 Bots"], ["Zeta", "20 Bots"])).toEqual([
      "Zeta",
      "20 Bots",
      "5 Mains",
    ]);
  });

  it("sem ordem manual, mantém a regra antiga: prefixo numérico e depois alfabética", () => {
    expect(orderGroupKeys(["Zeta", "20 Bots", "5 Mains"], [])).toEqual([
      "5 Mains",
      "20 Bots",
      "Zeta",
    ]);
  });

  it("grupo novo entra no fim, não no meio onde ninguém o pôs", () => {
    expect(orderGroupKeys(["Zeta", "Mains", "Recem"], ["Zeta", "Mains"])).toEqual([
      "Zeta",
      "Mains",
      "Recem",
    ]);
  });

  it("grupo que não existe mais sai da ordem", () => {
    expect(orderGroupKeys(["Mains"], ["Apagado", "Mains"])).toEqual(["Mains"]);
  });
});
