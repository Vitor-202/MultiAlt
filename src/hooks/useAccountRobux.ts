import { useState, useEffect } from "react";
import { invoke } from "@tauri-apps/api/core";

/**
 * Saldo de Robux para a coluna opcional da lista de contas. `get_robux` lê sem
 * renovar a sessão (`read_without_refresh`), uma conta por chamada; por isso:
 *
 * - só pede quando a coluna está ligada (nasce desligada);
 * - **uma conta por vez** (`ROBUX_CONCURRENCY`), com uma pausa sorteada de
 *   1–2 s entre uma e a próxima (21/12/2026): muitas leituras seguidas do
 *   mesmo IP ajudam o Roblox a ligar as contas (e travá-las);
 * - o valor fica na memória por `ROBUX_CACHE_MS`: trocar de visão ou rolar a
 *   lista não pede de novo ao Roblox.
 */
export const ROBUX_CONCURRENCY = 1;
export const ROBUX_CACHE_MS = 5 * 60_000;
/** Pausa mínima e máxima entre o fim de uma leitura e o começo da próxima. */
export const ROBUX_PAUSE_MIN_MS = 1_000;
export const ROBUX_PAUSE_MAX_MS = 2_000;

/** A pausa para um sorteio `roll` em [0, 1]: de 1 s a 2 s. */
export function robuxPauseMs(roll: number): number {
  const clamped = Math.min(1, Math.max(0, roll));
  return Math.round(ROBUX_PAUSE_MIN_MS + clamped * (ROBUX_PAUSE_MAX_MS - ROBUX_PAUSE_MIN_MS));
}

type Entry = { at: number; value: number | null };
const cache = new Map<number, Entry>();
const inFlight = new Map<number, Promise<number | null>>();
const waiters: Array<() => void> = [];
let active = 0;

export function clearRobuxCache(): void {
  cache.clear();
  inFlight.clear();
  waiters.length = 0;
  active = 0;
  nextAllowedAt = 0;
}

/** Antes disto a próxima leitura não sai (fim da anterior + pausa sorteada). */
let nextAllowedAt = 0;

async function withSlot<T>(run: () => Promise<T>): Promise<T> {
  if (active >= ROBUX_CONCURRENCY) await new Promise<void>((resolve) => waiters.push(resolve));
  active += 1;
  try {
    // A pausa vale também para quem chega depois (rolar a lista): conta do
    // fim da leitura anterior, não só para a fila.
    const wait = nextAllowedAt - Date.now();
    if (wait > 0) await new Promise<void>((resolve) => setTimeout(resolve, wait));
    return await run();
  } finally {
    nextAllowedAt = Date.now() + robuxPauseMs(Math.random());
    active -= 1;
    waiters.shift()?.();
  }
}

function fresh(userId: number): Entry | null {
  const hit = cache.get(userId);
  return hit && Date.now() - hit.at < ROBUX_CACHE_MS ? hit : null;
}

export function loadRobux(userId: number): Promise<number | null> {
  const hit = fresh(userId);
  if (hit) return Promise.resolve(hit.value);
  let pending = inFlight.get(userId);
  if (!pending) {
    pending = withSlot(() => invoke<number>("get_robux", { userId }))
      .then((value) => (typeof value === "number" && Number.isFinite(value) ? value : null))
      .catch(() => null)
      .then((value) => {
        cache.set(userId, { at: Date.now(), value });
        inFlight.delete(userId);
        return value;
      });
    inFlight.set(userId, pending);
  }
  return pending;
}

/** `undefined`: ainda lendo (ou desligado); `null`: não deu para ler. */
export function useAccountRobux(userId: number, enabled: boolean): number | null | undefined {
  const [value, setValue] = useState<number | null | undefined>(() => (enabled ? fresh(userId)?.value : undefined));
  useEffect(() => {
    if (!enabled) {
      setValue(undefined);
      return;
    }
    let alive = true;
    const hit = fresh(userId);
    setValue(hit ? hit.value : undefined);
    if (!hit) {
      void loadRobux(userId).then((next) => {
        if (alive) setValue(next);
      });
    }
    return () => {
      alive = false;
    };
  }, [userId, enabled]);
  return value;
}
