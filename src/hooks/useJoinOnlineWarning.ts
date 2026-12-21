import { useCallback } from "react";
import { tr } from "../i18n/text";
import { useConfirmWithOptOut } from "./usePrompt";
import { invoke } from "@tauri-apps/api/core";
import { accountLabel } from "../utils/accountName";
import { useStore } from "../store";

/**
 * Asks before a join that would land on an account that is already online.
 *
 * Joining with an account that already has a Roblox session open (in a game,
 * in Studio, or just on the website) can kick that session out. The check
 * lists the accounts at risk by name, and lets the person continue, cancel, or
 * turn the warning off for good (`General.WarnOnOnlineJoin = "false"`).
 *
 * Since 3.3.1 it knows only what the app itself sees on this PC (`knownInGame`,
 * from its own client tracking) and **never asks Roblox** (no `get_presence`,
 * so no request with an account's cookie on every Play). An account that is
 * online somewhere else is no longer detected. It never blocks a join by itself.
 *
 * The phrases below are catalog keys written as plain string literals with
 * `{{placeholders}}` — the key extractor skips template literals, and a phrase
 * built with one would never be translated.
 */

/** How many "name (state)" items the several-accounts question spells out. */
const NAMED_IN_LIST = 4;

/** Presence type → catalog key of its label. */
export function presenceLabelKey(type: number): string {
  if (type === 3) return "In Studio";
  if (type === 2) return "In Game";
  if (type === 1) return "Online";
  return "Offline";
}

export function useJoinOnlineWarning() {
  const askWithOptOut = useConfirmWithOptOut();
  const store = useStore();
  // One function per screen; it reads the settings and accounts current at call time.
  return useCallback(
    async (userIds: number[], knownInGame: number[] = []): Promise<boolean> => {
      if (userIds.length === 0) return true;
      if (store.settings?.General?.WarnOnOnlineJoin === "false") return true;

      const ids = [...new Set(userIds)];
      // Only what this PC knows: an account the app itself has in a game (the
      // caller's list, plus every client the app tracks here).
      const presence = new Map<number, number>();
      for (const id of [...knownInGame, ...store.launchedByProgram]) {
        if (ids.includes(id)) presence.set(id, 2);
      }

      const atRisk = ids
        .map((id) => ({ id, type: presence.get(id) ?? 0 }))
        .filter((entry) => entry.type >= 1)
        .map((entry) => {
          const account = store.accounts.find((a) => a.UserID === entry.id);
          return {
            name: accountLabel(account, store, tr("User {{id}}", { id: entry.id })),
            state: tr(presenceLabelKey(entry.type)),
          };
        });
      if (atRisk.length === 0) return true;

      let message: string;
      if (atRisk.length === 1) {
        message = tr(
          "{{name}} is currently {{state}}. Joining can disconnect its existing Roblox session. Continue anyway?",
          { name: atRisk[0].name, state: atRisk[0].state }
        );
      } else {
        let list = atRisk
          .slice(0, NAMED_IN_LIST)
          .map((entry) => entry.name + " (" + entry.state + ")")
          .join(", ");
        if (atRisk.length > NAMED_IN_LIST) {
          list = tr("{{list}} and {{n}} more", { list, n: atRisk.length - NAMED_IN_LIST });
        }
        message = tr(
          "{{count}} selected accounts are already online: {{list}}. Joining can disconnect their existing Roblox sessions. Continue anyway?",
          { count: atRisk.length, list }
        );
      }

      // The labels go as catalog keys; the dialog translates them.
      const labels = { optOutLabel: "Don't show this warning again", confirmLabel: "Join Anyway", cancelLabel: "Cancel" };
      const answer = await askWithOptOut(message, labels);

      if (answer.confirmed && answer.dontShowAgain) {
        try {
          await invoke("update_setting", { section: "General", key: "WarnOnOnlineJoin", value: "false" });
        } catch {
          // The warning stays on; the join still goes ahead.
        }
        try {
          await store.reloadSettings();
        } catch {
          // Settings reload is best effort.
        }
        store.addToast("Online-join warning disabled", "info");
      }
      return answer.confirmed;
    },
    [store, askWithOptOut]
  );
}
