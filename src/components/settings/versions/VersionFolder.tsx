import { useState } from "react";
import { Check, Copy } from "lucide-react";
import { useTr } from "../../../i18n/text";
import { Button } from "../../ui/Button";
import { shortHash, type VersionEntry } from "./versionsShared";

export function versionIdOf(version: Pick<VersionEntry, "channel" | "versionHash">): string {
  return `${version.channel}:${version.versionHash}`;
}

/** O nome que a tela mostra para uma versão instalada. */
export function versionName(version: VersionEntry): string {
  return version.userLabel ?? `${version.channel} · ${version.displayVersion ?? shortHash(version.versionHash)}`;
}

/** A pasta da versão com um botão de copiar. */
export function VersionFolder({ path }: { path: string }) {
  const t = useTr();
  const [copied, setCopied] = useState(false);
  return (
    <div className="ver-folder">
      <code title={path}>{path}</code>
      <Button
        size="sm"
        variant="ghost"
        aria-label={t("Copy the folder")}
        onClick={() =>
          void navigator.clipboard
            ?.writeText(path)
            .then(() => setCopied(true))
            .catch(() => {})
        }
      >
        {copied ? <Check size={14} aria-hidden="true" /> : <Copy size={14} aria-hidden="true" />}
        {copied ? t("Copied") : t("Copy")}
      </Button>
    </div>
  );
}
