// "O que está ativo agora", numa fonte só, para a barra lateral (06/12/2026).
// Uma página com algo ligado ganha o ponto verde (o do Modo AFK, agora geral).
//
// Três tipos de entrada, todas baratas:
//  - o que a store já sabe (AFK/Auto Rejoin, avisos do Discord nas settings);
//  - marcas que a própria tela liga e desliga (`setActivity`): script rodando,
//    Mods aplicando. É também por onde entra a próxima função (gravação, auto
//    clicker...): uma linha em `ACTIVITIES` e quem manda chama `setActivity`;
//  - o que só o backend sabe, lido uma vez, nos eventos que ele já emite e,
//    para o que não emite, de tempos em tempos (`useBackendActivity`).
// Nada de leitura pesada: cada comando é um estado em memória do backend.
import { useEffect, useSyncExternalStore } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { ENABLE_WEBSERVER } from "../../featureFlags";
import type { AppPage } from "../../store";

export interface ActivityDef {
  page: AppPage;
  /** O que o leitor de tela diz (inglês, passa pelo `t`). */
  label: string;
  /** Função PRO: só conta com a licença ativa (na grátis a página está travada). */
  pro?: boolean;
}

/** Cada coisa que pode estar ativa e em qual página da barra ela aparece. */
export const ACTIVITIES = {
  afk: { page: "afk", label: "AFK is on" },
  webserver: { page: "webserver", label: "Web Server is on" },
  scripts: { page: "scripts", label: "A script is running" },
  pythonScripts: { page: "scripts", label: "A script is running", pro: true },
  avatars: { page: "avatars", label: "Avatars are being applied" },
  remote: { page: "remote", label: "Remote access is on", pro: true },
  discord: { page: "discord", label: "Discord alerts are on", pro: true },
  live: { page: "live", label: "The Live window is open", pro: true },
  mods: { page: "mods", label: "Mods are being applied" },
} as const satisfies Record<string, ActivityDef>;

export type ActivityKey = keyof typeof ACTIVITIES;

// ── Marcas das telas (store externa pequena) ────────────────────────────────
let flags: ReadonlySet<ActivityKey> = new Set();
const listeners = new Set<() => void>();

/** Liga ou desliga uma marca. Sem mudança, não avisa ninguém. */
export function setActivity(key: ActivityKey, on: boolean): void {
  if (flags.has(key) === on) return;
  const next = new Set(flags);
  if (on) next.add(key);
  else next.delete(key);
  flags = next;
  listeners.forEach((l) => l());
}

export function useActivityFlags(): ReadonlySet<ActivityKey> {
  return useSyncExternalStore(
    (listener) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    () => flags,
  );
}

/** Só para os testes. */
export function resetActivities(): void {
  flags = new Set();
  listeners.forEach((l) => l());
}

// ── A conta (pura) ──────────────────────────────────────────────────────────
/** As páginas com algo ativo e os motivos de cada uma, na ordem de `ACTIVITIES`. */
export function selectActiveNow(on: ReadonlySet<ActivityKey>, proActive: boolean): Map<AppPage, ActivityKey[]> {
  const result = new Map<AppPage, ActivityKey[]>();
  for (const key of Object.keys(ACTIVITIES) as ActivityKey[]) {
    if (!on.has(key)) continue;
    const def: ActivityDef = ACTIVITIES[key];
    if (def.pro && !proActive) continue;
    result.set(def.page, [...(result.get(def.page) ?? []), key]);
  }
  return result;
}

// ── O que só o backend sabe ─────────────────────────────────────────────────
const POLL_MS = 15_000;

/** Lê e devolve; falha (recurso fora desta edição, backend fechando) deixa a marca como estava. */
function safely(read: () => Promise<unknown>): () => void {
  return () => {
    read().catch(() => {});
  };
}

/**
 * Alimenta as marcas do backend. Lote de avatares, janela Live e execuções
 * Python (só na PRO) vêm dos eventos que o backend já emite, com uma leitura ao
 * montar. O Web Server não emite nada ao ligar: o estado é lido ao
 * montar, a cada troca de página (quem ligou numa página vê o ponto ao sair) e
 * a cada 15 s. Um lugar só, montado na barra lateral.
 */
export function useBackendActivity(activePage: string): void {
  useEffect(() => {
    let disposed = false;
    const unlisteners: Promise<() => void>[] = [];
    const watch = (event: string, onEvent: (payload: unknown) => void) => {
      unlisteners.push(listen(event, (e) => onEvent(e.payload)).catch(() => () => {}));
    };

    const avatars = safely(async () => {
      const s = await invoke<{ running?: boolean } | null>("get_avatar_batch_state");
      if (!disposed) setActivity("avatars", s?.running === true);
    });
    avatars();
    watch("avatar-batch-state", (p) => setActivity("avatars", (p as { running?: boolean } | null)?.running === true));
    return () => {
      disposed = true;
      unlisteners.forEach((p) => void p.then((fn) => fn()));
    };
  }, []);

  useEffect(() => {
    let disposed = false;
    const reads: (() => void)[] = [];
    if (ENABLE_WEBSERVER) {
      reads.push(
        safely(async () => {
          const s = await invoke<{ running?: boolean } | null>("get_web_server_status");
          if (!disposed) setActivity("webserver", s?.running === true);
        }),
      );
    }
    reads.forEach((r) => r());
    const timer = window.setInterval(() => reads.forEach((r) => r()), POLL_MS);
    return () => {
      disposed = true;
      window.clearInterval(timer);
    };
  }, [activePage]);
}
