import { describe, expect, it, vi } from "vitest";
import {
  initializeWindowActivity,
  subscribeWindowFocus,
} from "@/lib/windowActivity";

let visible = true;

describe("initializeWindowActivity", () => {
  it("标签页隐藏后标记为不活动，且不启动任何定时器", () => {
    const setInterval = vi.spyOn(window, "setInterval");
    vi.spyOn(document, "hasFocus").mockReturnValue(true);
    Object.defineProperty(document, "visibilityState", {
      configurable: true,
      get: () => (visible ? "visible" : "hidden"),
    });

    initializeWindowActivity();
    expect(document.documentElement.dataset.windowActive).toBe("true");
    expect(setInterval).not.toHaveBeenCalled();
    setInterval.mockRestore();

    visible = false;
    document.dispatchEvent(new Event("visibilitychange"));
    expect(document.documentElement.dataset.windowActive).toBe("false");
  });

  it("状态没变时重复的焦点事件不通知回焦订阅者", () => {
    visible = true;
    document.dispatchEvent(new Event("visibilitychange"));
    expect(document.documentElement.dataset.windowActive).toBe("true");

    const onFocus = vi.fn();
    const off = subscribeWindowFocus(onFocus);
    window.dispatchEvent(new Event("focus"));
    document.dispatchEvent(new Event("visibilitychange"));
    off();
    expect(onFocus).not.toHaveBeenCalled();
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
