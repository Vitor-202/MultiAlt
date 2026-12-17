import { describe, expect, it, vi } from "vitest";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import {
  assetDigests,
  cleanup,
  createClient,
  createDraft,
  discardDraft,
  discardDraftsExcept,
  SHELF_MARKER,
  discardDraftForRelease,
  expectedAssets,
  draftsWithTag,
  isCleanupTarget,
  isDownloadAllowed,
  isSignatureToMove,
  pickDraft,
  publishDraft,
  uploadFiles,
  requiredAssetNames,
  signaturesToBottom,
  verifyPublished,
  waitDraft,
} from "./release-draft.mjs";

const TAG = "v3.0.1";

/** API de mentira: guarda as releases em memória e registra cada chamada. */
function fakeApi(initial) {
  const state = { releases: structuredClone(initial), calls: [], bodies: [], nextId: 900 };
  const json = (data, status = 200) => ({ ok: status < 400, status, headers: new Map(), json: async () => data, arrayBuffer: async () => Buffer.from(String(data)) });
  const fetchImpl = vi.fn(async (url, init = {}) => {
    const method = init.method ?? "GET";
    const u = new URL(url);
    state.calls.push(`${method} ${u.pathname}`);
    if (method === "PATCH" && typeof init.body === "string") state.bodies.push(JSON.parse(init.body));
    let m;
    if (method === "GET" && u.pathname.endsWith("/releases")) return json(state.releases);
    if (method === "POST" && u.pathname.endsWith("/releases")) {
      const created = { id: state.nextId++, assets: [], created_at: "2026-12-11T10:00:00Z", ...JSON.parse(init.body) };
      state.releases.push(created);
      return json(created, 201);
    }
    if (method === "GET" && (m = /\/releases\/(\d+)$/.exec(u.pathname))) return json(state.releases.find((r) => r.id === Number(m[1])));
    if (method === "GET" && (m = /\/releases\/tags\/(.+)$/.exec(u.pathname))) {
      const hit = state.releases.find((r) => r.tag_name === decodeURIComponent(m[1]) && !r.draft);
      return hit ? json(hit) : json({}, 404);
    }
    if (method === "DELETE" && (m = /\/releases\/assets\/(\d+)$/.exec(u.pathname))) {
      for (const r of state.releases) r.assets = r.assets.filter((a) => a.id !== Number(m[1]));
      return json({}, 204);
    }
    if (method === "DELETE" && (m = /\/releases\/(\d+)$/.exec(u.pathname))) {
      state.releases = state.releases.filter((r) => r.id !== Number(m[1]));
      return json({}, 204);
    }
    if (method === "GET" && (m = /\/releases\/assets\/(\d+)$/.exec(u.pathname))) {
      return { ok: true, status: 200, headers: new Map(), arrayBuffer: async () => Buffer.from(`content-${m[1]}`) };
    }
    if (method === "POST" && (m = /\/releases\/(\d+)\/assets$/.exec(u.pathname))) {
      state.releases.find((r) => r.id === Number(m[1])).assets.push({ id: state.nextId++, name: u.searchParams.get("name") });
      return json({}, 201);
    }
    if (method === "PATCH" && (m = /\/releases\/(\d+)$/.exec(u.pathname))) {
      const r = state.releases.find((x) => x.id === Number(m[1]));
      Object.assign(r, JSON.parse(init.body));
      return json(r);
    }
    if (method === "HEAD") return json({}, state.headStatus ?? 200);
    throw new Error(`unexpected ${method} ${u.pathname}`);
  });
  const client = createClient({ token: "t0k", repository: "o/r", fetchImpl, wait: async () => {} });
  return { state, client };
}

const draft = (over = {}) => ({ id: 1, tag_name: TAG, draft: true, created_at: "2026-11-27T10:00:00Z", assets: [], ...over });
const published = (over = {}) => ({ id: 2, tag_name: "v3.0.0", draft: false, created_at: "2026-11-20T10:00:00Z", assets: [], ...over });

describe("which release is touched", () => {
  it("draftsWithTag never returns a published release, even with the same tag", () => {
    const list = [published({ tag_name: TAG }), draft({ id: 5 }), draft({ id: 6, tag_name: "v9.9.9" })];
    expect(draftsWithTag(list, TAG).map((r) => r.id)).toEqual([5]);
  });

  it("pickDraft takes the newest draft and fails when there is none", () => {
    const list = [draft({ id: 5, created_at: "2026-11-27T09:00:00Z" }), draft({ id: 7, created_at: "2026-11-27T11:00:00Z" })];
    expect(pickDraft(list, TAG).id).toBe(7);
    expect(() => pickDraft([published({ tag_name: TAG })], TAG)).toThrow(/No draft/);
  });

  it("discardDraft deletes only drafts of the tag and leaves published releases alone", async () => {
    const { state, client } = fakeApi([published({ id: 2, tag_name: TAG }), draft({ id: 5 }), draft({ id: 6, tag_name: "v1.0.0" })]);
    await discardDraft(client, TAG, () => {});
    expect(state.releases.map((r) => r.id).sort()).toEqual([2, 6]);
    expect(state.calls.filter((c) => c.startsWith("DELETE"))).toEqual(["DELETE /repos/o/r/releases/5"]);
  });

  it("discardDraft with nothing to discard deletes nothing", async () => {
    const { state, client } = fakeApi([published({ id: 2, tag_name: TAG })]);
    await discardDraft(client, TAG, () => {});
    expect(state.calls.some((c) => c.startsWith("DELETE"))).toBe(false);
  });

  it("waitDraft gives up with a clear error", async () => {
    const { client } = fakeApi([]);
    await expect(waitDraft(client, TAG, { attempts: 2, delayMs: 0, log: () => {} })).rejects.toThrow(/did not show up/);
  });
});

describe("downloads and file names", () => {
  it("only latest.json and signatures can be downloaded (the download counter is the owner's metric)", async () => {
    expect(isDownloadAllowed("latest.json")).toBe(true);
    expect(isDownloadAllowed("zz-MultiAlt_3.0.1_Full-Setup.msi.sig")).toBe(true);
    expect(isDownloadAllowed("MultiAlt-Setup.msi")).toBe(false);
    expect(isDownloadAllowed("MultiAlt_3.0.1_x64_portable.exe")).toBe(false);
    const { client } = fakeApi([]);
    await expect(client.downloadAsset({ id: 1, name: "MultiAlt-Setup.msi" })).rejects.toThrow(/Refusing/);
  });

  it("cleanup targets and signatures to move", () => {
    expect(isCleanupTarget("latest.json")).toBe(true);
    expect(isCleanupTarget("MultiAlt_3.0.1_x64_en-US.msi")).toBe(true);
    expect(isCleanupTarget("MultiAlt_3.0.1_Full-Setup.msi")).toBe(false);
    expect(isCleanupTarget("MultiAlt-Setup.msi")).toBe(false);
    expect(isSignatureToMove("a.msi.sig")).toBe(true);
    expect(isSignatureToMove("zz-a.msi.sig")).toBe(false);
  });

  it("requiredAssetNames lists the portable files only with the switch on", () => {
    expect(requiredAssetNames({ version: "3.0.1", publishPortable: false })).toEqual(["MultiAlt-Setup.msi"]);
    expect(requiredAssetNames({ version: "3.0.1", publishPortable: true })).toEqual(["MultiAlt-Setup.msi", "MultiAlt_3.0.1_x64_portable.exe"]);
  });
});

describe("working on the draft by id", () => {
  it("the token is sent to the API but never shows in an error", async () => {
    const { client } = fakeApi([]);
    const err = await client.getPublishedByTag("nope").catch((e) => e);
    expect(err.message).toMatch(/404/);
    expect(err.message).not.toMatch(/t0k/);
  });

  it("cleanup removes the versioned MSI and latest.json from the draft and nothing else", async () => {
    const assets = ["latest.json", "MultiAlt_3.0.1_x64_en-US.msi", "MultiAlt-Setup.msi", "MultiAlt_3.0.1_Full-Setup.msi"].map((name, i) => ({ id: 10 + i, name }));
    const { state, client } = fakeApi([draft({ assets })]);
    await cleanup(client, TAG);
    expect(state.releases[0].assets.map((a) => a.name)).toEqual(["MultiAlt-Setup.msi", "MultiAlt_3.0.1_Full-Setup.msi"]);
  });

  it("signaturesToBottom re-uploads each signature as zz-<name> after everything else", async () => {
    const dir = mkdtempSync(path.join(tmpdir(), "multialt-sigs-"));
    try {
      const assets = ["a.msi.sig", "MultiAlt-Setup.msi", "b.msi.sig"].map((name, i) => ({ id: 20 + i, name }));
      const { state, client } = fakeApi([draft({ assets })]);
      await signaturesToBottom(client, TAG, dir);
      expect(state.releases[0].assets.map((a) => a.name)).toEqual(["MultiAlt-Setup.msi", "zz-a.msi.sig", "zz-b.msi.sig"]);
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });

  it("uploading a file with a name already on the draft replaces it", async () => {
    const dir = mkdtempSync(path.join(tmpdir(), "multialt-up-"));
    try {
      const file = path.join(dir, "MultiAlt-Setup.msi");
      writeFileSync(file, "x");
      const { state, client } = fakeApi([draft({ assets: [{ id: 30, name: "MultiAlt-Setup.msi" }] })]);
      await client.uploadAsset(state.releases[0], file);
      expect(state.releases[0].assets.map((a) => a.name)).toEqual(["MultiAlt-Setup.msi"]);
      expect(state.releases[0].assets[0].id).not.toBe(30);
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });
});

describe("publishing", () => {
  it("makes the draft public, latest, not a pre-release, and names the commit for the tag", async () => {
    const { state, client } = fakeApi([draft()]);
    await publishDraft(client, TAG, "abc123");
    expect(state.releases[0]).toMatchObject({ draft: false, prerelease: false, make_latest: "true", target_commitish: "abc123" });
  });

  it("the upload waits for a draft that the list does not show yet (the list lags right after the creation)", async () => {
    let calls = 0;
    const d = draft({ id: 5 });
    const uploaded = [];
    const client = {
      listReleases: async () => (++calls < 3 ? [] : [d]),
      uploadAsset: async (dr, f) => uploaded.push([dr.id, f]),
    };
    await uploadFiles(client, TAG, ["a.msi"], { attempts: 5, delayMs: 0 });
    expect(calls).toBe(3);
    expect(uploaded).toEqual([[5, "a.msi"]]);
    const never = { listReleases: async () => [], uploadAsset: async () => {} };
    await expect(uploadFiles(never, TAG, ["a.msi"], { attempts: 3, delayMs: 0 })).rejects.toThrow(/No draft/);
  });

  it("publishes the draft with the given id, and refuses when the newest draft is another one", async () => {
    const { state, client } = fakeApi([draft({ id: 7, created_at: "2026-12-11T10:00:00Z" }), draft({ id: 9, created_at: "2026-12-11T11:00:00Z" })]);
    await expect(publishDraft(client, TAG, "abc", 7)).rejects.toThrow(/not the draft that was checked/);
    expect(state.calls.some((c) => c.startsWith("PATCH"))).toBe(false);
    await publishDraft(client, TAG, "abc", 9);
    expect(state.releases.find((r) => r.id === 9).draft).toBe(false);
  });

  it("refuses when there is no draft (a published release is never patched)", async () => {
    const { state, client } = fakeApi([published({ tag_name: TAG })]);
    await expect(publishDraft(client, TAG, "abc")).rejects.toThrow(/No draft/);
    expect(state.calls.some((c) => c.startsWith("PATCH"))).toBe(false);
  });

  it("verify passes when every asset answers", async () => {
    const names = requiredAssetNames({ version: "3.0.1", publishPortable: false });
    const { client } = fakeApi([published({ tag_name: TAG, assets: names.map((name, i) => ({ id: i, name })) })]);
    await expect(verifyPublished(client, { repository: "o/r", tag: TAG, version: "3.0.1", publishPortable: false }, { delayMs: 0 })).resolves.toBeUndefined();
  });

  it("verify fails when an asset is missing or does not answer", async () => {
    const names = requiredAssetNames({ version: "3.0.1", publishPortable: false });
    const partial = fakeApi([published({ tag_name: TAG, assets: names.slice(0, -1).map((name, i) => ({ id: i, name })) })]);
    await expect(verifyPublished(partial.client, { repository: "o/r", tag: TAG, version: "3.0.1", publishPortable: false }, { delayMs: 0 })).rejects.toThrow(/lacks/);

    const dead = fakeApi([published({ tag_name: TAG, assets: names.map((name, i) => ({ id: i, name })) })]);
    dead.state.headStatus = 404;
    const spy = vi.spyOn(console, "error").mockImplementation(() => {});
    await expect(verifyPublished(dead.client, { repository: "o/r", tag: TAG, version: "3.0.1", publishPortable: false }, { attempts: 2, delayMs: 0 })).rejects.toThrow(/do not answer/);
    spy.mockRestore();
  });
});

describe("drafts for the shelf (fast release)", () => {
  it("expectedAssets lists the two files the free release has, nothing more (one edition since 3.3.0)", () => {
    expect(expectedAssets("3.2.1")).toEqual(["MultiAlt-Setup.msi", "zz-MultiAlt_3.2.1_x64_en-US.msi.sig"]);
  });

  it("createDraft posts a draft pinned to the sha and first discards the old draft of the same tag", async () => {
    const { state, client } = fakeApi([draft({ id: 5 }), published({ id: 2, tag_name: "v3.0.0" })]);
    const made = await createDraft(client, { tag: TAG, name: "MultiAlt 3.0.1", body: "text", sha: "abc123" }, () => {});
    expect(state.calls.indexOf("DELETE /repos/o/r/releases/5")).toBeGreaterThanOrEqual(0);
    const created = state.releases.find((r) => r.id === made.id);
    expect(created).toMatchObject({ tag_name: TAG, name: "MultiAlt 3.0.1", body: "text", draft: true, prerelease: false, target_commitish: "abc123" });
    expect(state.releases.some((r) => r.id === 5)).toBe(false);
    expect(state.releases.some((r) => r.id === 2)).toBe(true);
  });

  it("discardDraftsExcept removes only shelf drafts of other tags: it keeps the kept draft, every published release and any draft that is not a shelf", async () => {
    const { state, client } = fakeApi([
      draft({ id: 5, tag_name: "v3.2.1", body: `text\n${SHELF_MARKER}` }),
      draft({ id: 6, tag_name: "v3.2.2", body: `text\n${SHELF_MARKER}` }),
      draft({ id: 7, tag_name: "v3.2.3", body: "a Release-workflow draft" }),
      published({ id: 2, tag_name: "v3.2.0", body: SHELF_MARKER }),
    ]);
    await discardDraftsExcept(client, "v3.2.2", () => {});
    expect(state.releases.map((r) => r.id).sort()).toEqual([2, 6, 7]);
  });

  it("assetDigests returns the sha-256 hex without the prefix and throws when an asset has no digest", () => {
    expect(assetDigests({ assets: [{ name: "a.msi", digest: "sha256:ab12" }] })).toEqual({ "a.msi": "ab12" });
    expect(() => assetDigests({ assets: [{ name: "a.msi", digest: "sha256:ab12" }, { name: "b.msi" }] })).toThrow(/b\.msi.*digest/);
    expect(() => assetDigests({ assets: [{ name: "c.msi", digest: "md5:zz" }] })).toThrow(/c\.msi/);
  });

  it("the Release workflow never deletes a prepared shelf: it stops and says what to do", async () => {
    const { state, client } = fakeApi([draft({ id: 5, tag_name: "v3.2.2", body: `text\n${SHELF_MARKER}` })]);
    await expect(discardDraftForRelease(client, "v3.2.2", () => {})).rejects.toThrow(/shelf/i);
    expect(state.releases.map((r) => r.id)).toEqual([5]);
  });

  it("the Release workflow still discards its own leftover draft (no shelf mark)", async () => {
    const { state, client } = fakeApi([draft({ id: 6, tag_name: "v3.2.2", body: "leftover of a failed Release run" })]);
    await discardDraftForRelease(client, "v3.2.2", () => {});
    expect(state.releases).toEqual([]);
  });

  it("updateRelease patches the body and keeps the draft a draft", async () => {
    const { state, client } = fakeApi([draft({ id: 9, tag_name: "v3.2.2" })]);
    await client.updateRelease(9, { body: "new text", tag_name: "v3.2.2" });
    expect(state.bodies.at(-1)).toEqual({ body: "new text", tag_name: "v3.2.2" });
  });

  it("publishDraft patches with tag_name, target_commitish and draft:false", async () => {
    const { state, client } = fakeApi([draft({ tag_name: "v3.2.2" })]);
    await publishDraft(client, "v3.2.2", "abc");
    expect(state.bodies.at(-1)).toMatchObject({ tag_name: "v3.2.2", target_commitish: "abc", draft: false, make_latest: "true" });
  });
});
