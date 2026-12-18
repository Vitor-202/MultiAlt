import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { NewAccountsSaveState } from "../types";

/**
 * Lê uma vez, ao montar, se ficou um arquivo de resgate de uma versão anterior
 * (fiscalização v3, F-08). `null` enquanto não chegou ou quando não deu para ler.
 */
export function useNewAccountsSaveState(): NewAccountsSaveState | null {
  const [state, setState] = useState<NewAccountsSaveState | null>(null);
  useEffect(() => {
    let disposed = false;
    invoke<NewAccountsSaveState>("get_new_accounts_save_state")
      .then((s) => {
        if (!disposed && s) setState(s);
      })
      .catch(() => {});
    return () => {
      disposed = true;
    };
  }, []);
  return state;
}
