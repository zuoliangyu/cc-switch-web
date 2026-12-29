let initialized = false;
const windowFocusListeners = new Set<() => void>();

function setWindowActive(active: boolean) {
  // 状态没变（如 focus 与 visibilitychange 先后到达）时不重复通知。
  const previous = document.documentElement.dataset.windowActive;
  if (previous === String(active)) return;
  document.documentElement.dataset.windowActive = String(active);
  if (active && previous === "false") {
    windowFocusListeners.forEach((listener) => listener());
  }
}

/**
 * 页面从失焦或隐藏回到激活状态时通知调用方。
 * 复用 initializeWindowActivity 合并后的 focus / blur / visibilitychange，避免同一轮回焦
 * 重复触发；未初始化时（如单元测试）回退到原生 window focus 事件。
 */
export function subscribeWindowFocus(listener: () => void): () => void {
  windowFocusListeners.add(listener);
  const onFallbackFocus = () => {
    if (!initialized) listener();
  };
  window.addEventListener("focus", onFallbackFocus);
  return () => {
    windowFocusListeners.delete(listener);
    window.removeEventListener("focus", onFallbackFocus);
  };
}

export function initializeWindowActivity() {
  if (initialized) return;
  initialized = true;

  const update = () =>
    setWindowActive(
      document.visibilityState === "visible" && document.hasFocus(),
    );
  update();
  window.addEventListener("focus", update);
  window.addEventListener("blur", update);
  document.addEventListener("visibilitychange", update);
}
