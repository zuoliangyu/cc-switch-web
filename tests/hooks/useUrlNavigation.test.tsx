import { cleanup, renderHook } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  parseUrlNavigation,
  stripUrlNavigation,
  useUrlNavigation,
} from "@/hooks/useUrlNavigation";

describe("parseUrlNavigation", () => {
  it("reads the app, intent and provider the tray put in the address", () => {
    expect(parseUrlNavigation("?app=codex")).toEqual({
      app: "codex",
      intent: undefined,
    });
    expect(parseUrlNavigation("?app=grokbuild&intent=add")).toEqual({
      app: "grokbuild",
      intent: "add",
    });
    expect(
      parseUrlNavigation("?app=claude&intent=needsRoute&providerId=a+b%26c"),
    ).toEqual({ app: "claude", intent: "needsRoute", providerId: "a b&c" });
    expect(parseUrlNavigation("?app=claude-desktop")).toEqual({
      app: "claude-desktop",
      intent: undefined,
    });
  });

  it("ignores unknown apps and intents, and needsRoute without a provider", () => {
    expect(parseUrlNavigation("")).toBeNull();
    expect(parseUrlNavigation("?app=nope")).toBeNull();
    expect(parseUrlNavigation("?intent=add")).toBeNull();
    expect(parseUrlNavigation("?app=codex&intent=delete")).toEqual({
      app: "codex",
      intent: undefined,
    });
    expect(parseUrlNavigation("?app=codex&intent=needsRoute")).toEqual({
      app: "codex",
    });
  });

  it("reads a settings section the tray problem rows open", () => {
    expect(parseUrlNavigation("?section=routing")).toEqual({
      section: "routing",
    });
    expect(parseUrlNavigation("?section=nope")).toBeNull();
    // 同时带应用时按应用跳
    expect(parseUrlNavigation("?app=codex&section=routing")).toEqual({
      app: "codex",
      intent: undefined,
    });
  });
});

describe("stripUrlNavigation", () => {
  it("removes only the navigation params", () => {
    expect(
      stripUrlNavigation(
        "http://127.0.0.1:8890/?app=codex&intent=add&keep=1#top",
      ),
    ).toBe("/?keep=1#top");
    expect(
      stripUrlNavigation("http://127.0.0.1:8890/?app=claude&providerId=x"),
    ).toBe("/");
    expect(
      stripUrlNavigation("http://127.0.0.1:8890/?section=routing&keep=1"),
    ).toBe("/?keep=1");
  });
});

describe("useUrlNavigation", () => {
  afterEach(() => {
    cleanup();
    window.history.replaceState(null, "", "/");
  });

  it("navigates once on start and clears the params from the address", () => {
    window.history.replaceState(
      null,
      "",
      "/?app=codex&intent=needsRoute&providerId=p1",
    );
    const onNavigate = vi.fn();
    const { rerender } = renderHook(() => useUrlNavigation(onNavigate));
    rerender();
    expect(onNavigate).toHaveBeenCalledTimes(1);
    expect(onNavigate).toHaveBeenCalledWith({
      app: "codex",
      intent: "needsRoute",
      providerId: "p1",
    });
    expect(window.location.search).toBe("");
  });

  it("clears unusable params without navigating", () => {
    window.history.replaceState(null, "", "/?app=nope&other=1");
    const onNavigate = vi.fn();
    renderHook(() => useUrlNavigation(onNavigate));
    expect(onNavigate).not.toHaveBeenCalled();
    expect(window.location.search).toBe("?other=1");
  });

  it("navigates to a settings section and clears it", () => {
    window.history.replaceState(null, "", "/?section=routing");
    const onNavigate = vi.fn();
    renderHook(() => useUrlNavigation(onNavigate));
    expect(onNavigate).toHaveBeenCalledWith({ section: "routing" });
    expect(window.location.search).toBe("");
  });

  it("does nothing on a plain address", () => {
    window.history.replaceState(null, "", "/?other=1");
    const replace = vi.spyOn(window.history, "replaceState");
    const onNavigate = vi.fn();
    renderHook(() => useUrlNavigation(onNavigate));
    expect(onNavigate).not.toHaveBeenCalled();
    expect(replace).not.toHaveBeenCalled();
    replace.mockRestore();
  });
});
