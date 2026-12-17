// O texto da página da release, montado só com dados já lidos (sem rede). O workflow
// (release-prepare.yml) e o Lançar usam este módulo.
import { releaseKindHeader } from "./release-kind.mjs";

export function buildReleaseBody({ kind, channel, tag, version, owner, repo, publishPortable, whatsNew, generatedBody, contributors }) {
  // Linha de cima: só para beta, curta.
  const topNote =
    channel === "beta"
      ? "\n> [!NOTE]\n> Beta version: new things land here first. If something breaks, tell us in the issues.\n"
      : "";

  const otherFiles = [
    "<details>",
    "<summary>Other files</summary>",
    "",
    "- `zz-…sig`: signatures for the auto-updater. You don't need them.",
  ];
  if (publishPortable) {
    otherFiles.push(`- \`MultiAlt_${version}_x64_portable.exe\`: runs without installing, but does not update itself.`);
  }
  otherFiles.push("", "</details>");

  const download = [
    "## Download",
    "",
    `**[Download MultiAlt-Setup.msi](https://github.com/${owner}/${repo}/releases/download/${tag}/MultiAlt-Setup.msi)**`,
    "",
    "- Run the file and follow the installer. No administrator rights needed.",
    "- Already installed? The app updates itself; you don't need to download anything.",
    "- Your accounts and settings stay where they are.",
    "",
    ...otherFiles,
  ];

  const changesBlock = whatsNew
    ? ["## What's Changed", "", whatsNew, "", "<details>", "<summary>Technical details</summary>", "", generatedBody || "No technical list.", "", "</details>"].join("\n")
    : generatedBody || "## What's Changed\n\nMaintenance update.";

  const contributorsBlock = ["", "## Contributors", "", ...contributors.map((login) => `- @${login}`)].join("\n");

  return [releaseKindHeader(kind), topNote, ...download, "", changesBlock, contributorsBlock].join("\n");
}
