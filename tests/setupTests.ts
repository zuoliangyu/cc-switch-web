import "@testing-library/jest-dom";
import { afterAll, afterEach, beforeAll, vi } from "vitest";
import { cleanup, configure } from "@testing-library/react";
import i18n from "i18next";
import { initReactI18next } from "react-i18next";
import { server } from "./msw/server";
import { resetProviderState } from "./msw/state";
import "./msw/runtimeMocks";

// findBy* / waitFor 默认只等 1 秒。Linux 容器里满核并行跑全量（pnpm verify:docker）时，
// 页面首屏常要更久，按 1 秒会随机超时；Windows 本机感觉不到。放宽到 5 秒，通过的用例不受影响。
configure({ asyncUtilTimeout: 5000 });

// 没有 MSW handler 的请求让发出它的用例失败：只打警告的话，组件会悄悄走进报错分支，用例照样通过。
const unhandledRequests: string[] = [];

beforeAll(async () => {
  server.listen({
    onUnhandledRequest: (request) => {
      unhandledRequests.push(`${request.method} ${request.url}`);
    },
  });
  // 用空语言包初始化，用例里的 t() 稳定返回键名。应用的 i18n 模块（`@/i18n`）按需加载
  // 语言包：这里显式关掉 partialBundledLanguages（init 会沿用上一次的选项），切换语言时
  // 就不会经 backend 把真实语言包加载回来；`ensureLocaleLoaded` 见到已有的空资源包也不加载。
  await i18n.use(initReactI18next).init({
    lng: "zh",
    fallbackLng: "zh",
    partialBundledLanguages: false,
    resources: {
      zh: { translation: {} },
      en: { translation: {} },
    },
    interpolation: {
      escapeValue: false,
    },
  });
});

afterEach(() => {
  cleanup();
  resetProviderState();
  server.resetHandlers();
  vi.clearAllMocks();
  // 页面数据的本地缓存（src/lib/localCache.ts）和用量页记住的选择不能从一个用例带到下一个
  for (const key of Object.keys(localStorage)) {
    if (
      key.startsWith("cc-switch-cache:") ||
      key.startsWith("cc-switch.usage.")
    )
      localStorage.removeItem(key);
  }
  const unhandled = unhandledRequests.splice(0);
  if (unhandled.length > 0) {
    throw new Error(
      `Requests without an MSW handler (add one to tests/msw/handlers.ts or server.use it in the test)` +
        `（请在 tests/msw/handlers.ts 补默认 handler，或在用例里 server.use）:\n${unhandled.join("\n")}`,
    );
  }
});

afterAll(() => {
  server.close();
});
