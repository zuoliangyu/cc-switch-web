import { afterEach, describe, expect, it, vi } from "vitest";

import {
  deleteWebSkillRepoToken,
  getWebSkillRepoTokens,
  removeWebSkillRepo,
  setWebSkillRepoToken,
  toggleWebSkillApp,
  uninstallWebSkillUnified,
} from "@/lib/runtime/client/web";

describe("web runtime skill requests", () => {
  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it("encodes repo-based skill id when uninstalling", async () => {
    const fetchMock = vi.fn().mockResolvedValue(
      new Response(JSON.stringify({ backupPath: "/tmp/backup" }), {
        status: 200,
        headers: {
          "Content-Type": "application/json",
        },
      }),
    );

    vi.stubGlobal("fetch", fetchMock);

    await uninstallWebSkillUnified("owner/repo:adobe-automation");

    expect(fetchMock).toHaveBeenCalledWith(
      "/api/skills/uninstall",
      expect.objectContaining({
        method: "POST",
        body: JSON.stringify({
          id: "owner/repo:adobe-automation",
        }),
      }),
    );
  });

  it("sends repo-based skill id in request body when toggling app binding", async () => {
    const fetchMock = vi.fn().mockResolvedValue(
      new Response(JSON.stringify(true), {
        status: 200,
        headers: {
          "Content-Type": "application/json",
        },
      }),
    );

    vi.stubGlobal("fetch", fetchMock);

    await toggleWebSkillApp("owner/repo:adobe-automation", "claude", true);

    expect(fetchMock).toHaveBeenCalledWith(
      "/api/skills/apps/toggle",
      expect.objectContaining({
        method: "PUT",
        body: JSON.stringify({
          id: "owner/repo:adobe-automation",
          app: "claude",
          enabled: true,
        }),
      }),
    );
  });

  const jsonResponse = (value: unknown) =>
    new Response(JSON.stringify(value), {
      status: 200,
      headers: { "Content-Type": "application/json" },
    });

  it("encodes a nested GitLab group as one path segment when removing a repo", async () => {
    const fetchMock = vi.fn().mockResolvedValue(jsonResponse(true));
    vi.stubGlobal("fetch", fetchMock);

    await removeWebSkillRepo("group/sub", "skills");

    expect(fetchMock).toHaveBeenCalledWith(
      "/api/skills/repos/group%2Fsub/skills",
      expect.objectContaining({ method: "DELETE" }),
    );
  });

  it("keeps repo access tokens in the request body, never in the URL", async () => {
    const fetchMock = vi
      .fn()
      .mockResolvedValueOnce(
        jsonResponse({ hosts: ["gitlab.example.com"], secureStorage: false }),
      )
      .mockResolvedValueOnce(jsonResponse("gitlab.example.com:8443"))
      .mockResolvedValueOnce(jsonResponse("gitlab.example.com:8443"));
    vi.stubGlobal("fetch", fetchMock);

    await expect(getWebSkillRepoTokens()).resolves.toEqual({
      hosts: ["gitlab.example.com"],
      secureStorage: false,
    });
    await setWebSkillRepoToken("gitlab.example.com:8443", "glpat-secret");
    await deleteWebSkillRepoToken("gitlab.example.com:8443");

    expect(fetchMock.mock.calls[0][0]).toBe("/api/skills/repo-tokens");
    expect(fetchMock.mock.calls[1][0]).toBe("/api/skills/repo-tokens");
    expect(fetchMock.mock.calls[1][1]).toEqual(
      expect.objectContaining({
        method: "POST",
        body: JSON.stringify({
          host: "gitlab.example.com:8443",
          token: "glpat-secret",
        }),
      }),
    );
    expect(fetchMock.mock.calls[2][0]).toBe(
      "/api/skills/repo-tokens/gitlab.example.com%3A8443",
    );
    expect(fetchMock.mock.calls[2][1]).toEqual(
      expect.objectContaining({ method: "DELETE" }),
    );
  });
});
