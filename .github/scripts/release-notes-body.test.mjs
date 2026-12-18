import { describe, expect, it } from "vitest";
import { buildReleaseBody } from "./release-notes-body.mjs";
import { releaseKindHeader } from "./release-kind.mjs";

const base = {
  kind: "mixed",
  channel: "stable",
  tag: "v1.2.3",
  version: "1.2.3",
  owner: "o",
  repo: "r",
  publishPortable: false,
  whatsNew: "",
  generatedBody: "",
  contributors: ["o"],
};

describe("buildReleaseBody", () => {
  it("stable without whatsNew and with no generated list says Maintenance update", () => {
    const body = buildReleaseBody(base);
    expect(body).toContain("## What's Changed\n\nMaintenance update.");
    expect(body.startsWith(releaseKindHeader("mixed"))).toBe(true);
  });

  it("uses the generated list when there is no whatsNew", () => {
    expect(buildReleaseBody({ ...base, generatedBody: "## What's Changed\n* a" })).toContain("## What's Changed\n* a");
  });

  it("with whatsNew puts the technical list in a details block", () => {
    const body = buildReleaseBody({ ...base, whatsNew: "- Fast", generatedBody: "* tech" });
    expect(body).toContain("## What's Changed\n\n- Fast\n\n<details>\n<summary>Technical details</summary>\n\n* tech\n\n</details>");
    expect(buildReleaseBody({ ...base, whatsNew: "- Fast" })).toContain("No technical list.");
  });

  it("beta starts with a NOTE after the kind header", () => {
    const body = buildReleaseBody({ ...base, channel: "beta" });
    expect(body).toContain(`${releaseKindHeader("mixed")}\n\n> [!NOTE]\n> Beta version:`);
    expect(buildReleaseBody(base)).not.toContain("[!NOTE]");
  });

  it("the Download link points at the tag's MultiAlt-Setup.msi", () => {
    expect(buildReleaseBody(base)).toContain("**[Download MultiAlt-Setup.msi](https://github.com/o/r/releases/download/v1.2.3/MultiAlt-Setup.msi)**");
  });

  it("the portable line appears only when the portable is published", () => {
    expect(buildReleaseBody({ ...base, publishPortable: true })).toContain("`MultiAlt_1.2.3_x64_portable.exe`: runs without installing");
    expect(buildReleaseBody(base)).not.toContain("portable");
  });

  it("lists contributors, one line each", () => {
    const body = buildReleaseBody({ ...base, contributors: ["a", "b"] });
    expect(body).toContain("## Contributors\n\n- @a\n- @b");
  });

  it("has no full installer any more (one edition since 3.3.0)", () => {
    expect(buildReleaseBody(base)).not.toMatch(/Full installer|Full-Setup|Nexus/);
  });

  it("matches the exact layout the release workflow publishes today", () => {
    const body = buildReleaseBody({ ...base, whatsNew: "- Fast", generatedBody: "* tech", contributors: ["o", "a"] });
    expect(body).toBe(
      [
        releaseKindHeader("mixed"),
        "",
        "## Download",
        "",
        "**[Download MultiAlt-Setup.msi](https://github.com/o/r/releases/download/v1.2.3/MultiAlt-Setup.msi)**",
        "",
        "- Run the file and follow the installer. No administrator rights needed.",
        "- Already installed? The app updates itself; you don't need to download anything.",
        "- Your accounts and settings stay where they are.",
        "",
        "<details>",
        "<summary>Other files</summary>",
        "",
        "- `zz-…sig`: signatures for the auto-updater. You don't need them.",
        "",
        "</details>",
        "",
        "## What's Changed",
        "",
        "- Fast",
        "",
        "<details>",
        "<summary>Technical details</summary>",
        "",
        "* tech",
        "",
        "</details>",
        "",
        "## Contributors",
        "",
        "- @o",
        "- @a",
      ].join("\n"),
    );
  });
});
