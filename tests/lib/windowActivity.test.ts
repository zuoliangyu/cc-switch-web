import { afterEach, describe, expect, it, vi } from "vitest";
import {
  initializeWindowActivity,
  subscribeWindowFocus,
} from "@/lib/windowActivity";

let visible = true;

describe("initializeWindowActivity", () => {
  afterEach(() => vi.useRealTimers());

  it("标签页隐藏后停止状态心跳", () => {
    vi.useFakeTimers();
    vi.spyOn(document, "hasFocus").mockReturnValue(true);
    Object.defineProperty(document, "visibilityState", {
      configurable: true,
      get: () => (visible ? "visible" : "hidden"),
    });

    initializeWindowActivity();
    vi.advanceTimersByTime(3000);
    expect(document.documentElement.dataset.statusHeartbeat).toBe("true");

    visible = false;
    document.dispatchEvent(new Event("visibilitychange"));
    expect(document.documentElement.dataset.windowActive).toBe("false");
    expect(document.documentElement.dataset.statusHeartbeat).toBeUndefined();
  });

  it("状态没变时重复的焦点事件不重启心跳", () => {
    vi.useFakeTimers();
    visible = true;
    document.dispatchEvent(new Event("visibilitychange"));
    expect(document.documentElement.dataset.windowActive).toBe("true");

    vi.advanceTimersByTime(2000);
    window.dispatchEvent(new Event("focus"));
    document.dispatchEvent(new Event("visibilitychange"));
    vi.advanceTimersByTime(1000);
    expect(document.documentElement.dataset.statusHeartbeat).toBe("true");
  });

  it("页面从失焦回到激活时只通知一次回焦订阅者（合并 focus 与 visibilitychange）", () => {
    visible = true;
    const focused = vi.spyOn(document, "hasFocus").mockReturnValue(true);
    document.dispatchEvent(new Event("visibilitychange"));
    expect(document.documentElement.dataset.windowActive).toBe("true");

    const onFocus = vi.fn();
    const off = subscribeWindowFocus(onFocus);
    try {
      // 切到服务端终端（页面仍可见但失焦），再切回来：focus 与 visibilitychange 只触发一次
      focused.mockReturnValue(false);
      window.dispatchEvent(new Event("blur"));
      expect(onFocus).not.toHaveBeenCalled();

      focused.mockReturnValue(true);
      window.dispatchEvent(new Event("focus"));
      document.dispatchEvent(new Event("visibilitychange"));
      expect(onFocus).toHaveBeenCalledTimes(1);
    } finally {
      off();
    }

    focused.mockReturnValue(false);
    window.dispatchEvent(new Event("blur"));
    focused.mockReturnValue(true);
    window.dispatchEvent(new Event("focus"));
    expect(onFocus).toHaveBeenCalledTimes(1);
  });
});
