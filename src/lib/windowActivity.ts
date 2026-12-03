const HEARTBEAT_INTERVAL_MS = 3000;
const HEARTBEAT_DIM_MS = 300;

let initialized = false;
let heartbeatInterval: number | undefined;
let heartbeatReset: number | undefined;
const windowFocusListeners = new Set<() => void>();

function stopHeartbeat() {
  if (heartbeatInterval !== undefined) window.clearInterval(heartbeatInterval);
  if (heartbeatReset !== undefined) window.clearTimeout(heartbeatReset);
  heartbeatInterval = undefined;
  heartbeatReset = undefined;
  delete document.documentElement.dataset.statusHeartbeat;
}

function setWindowActive(active: boolean) {
  // 状态没变（如 focus 与 visibilitychange 先后到达）时不重启心跳。
  const previous = document.documentElement.dataset.windowActive;
  if (previous === String(active)) return;
  document.documentElement.dataset.windowActive = String(active);
  stopHeartbeat();
  if (!active) return;
  if (previous === "false") {
    windowFocusListeners.forEach((listener) => listener());
  }

  heartbeatInterval = window.setInterval(() => {
    document.documentElement.dataset.statusHeartbeat = "true";
    heartbeatReset = window.setTimeout(() => {
      delete document.documentElement.dataset.statusHeartbeat;
      heartbeatReset = undefined;
    }, HEARTBEAT_DIM_MS);
  }, HEARTBEAT_INTERVAL_MS);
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
