/** A Roblox build installed by the app, as the Versions screens list it. */
export interface VersionEntry {
  /** Roblox channel and build hash (`version-…`), and the folder it lives in. */
  channel: string; versionHash: string; installPath: string;
  /** Version number Roblox reports, and the name the user gave it (if any). */
  displayVersion: string | null; userLabel: string | null;
  /** Kept on purpose even when outdated: opens without asking. Absent means false. */
  keepOutdated?: boolean;
}

/** The first eight characters of a build hash, ignoring a `version-` prefix. */
export function shortHash(hash: string): string {
  const bare = hash.startsWith("version-") ? hash.slice("version-".length) : hash;
  return bare.slice(0, 8);
}
