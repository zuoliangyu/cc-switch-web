import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import "./index.css";
import { i18nReady } from "./i18n";
import { QueryClientProvider } from "@tanstack/react-query";
import { ThemeProvider } from "@/components/theme-provider";
import { usageKeys } from "@/lib/query/usage";
import { queryClient } from "@/lib/query";
import { Toaster } from "@/components/ui/sonner";
import { UpdateProvider } from "@/contexts/UpdateContext";
import { AccessKeyGate } from "@/components/AccessKeyGate";
import {
  MODELS_DEV_SYNC_CONFIG_QUERY_KEY,
  getLastPricingSyncSource,
  syncModelsDevPricingOnStartup,
} from "@/lib/modelsDevAutoSync";
import { notifyBackgroundTaskFailed } from "@/lib/backgroundTaskNotice";
import { initializeWindowActivity } from "@/lib/windowActivity";
import { initializeInterfacePrefs } from "@/lib/interfacePrefs";

// 界面密度要在任何界面渲染之前用上，首屏不会先按紧凑尺寸画一遍
initializeInterfacePrefs();
initializeWindowActivity();

// 根据平台添加 body class，便于平台特定样式
try {
  const ua = navigator.userAgent || "";
  const plat = (navigator.platform || "").toLowerCase();
  const isMac = /mac/i.test(ua) || plat.includes("mac");
  if (isMac) {
    document.body.classList.add("is-mac");
  }
} catch {
  // 忽略平台检测失败
}

function renderApp() {
  ReactDOM.createRoot(document.getElementById("root")!).render(
    <React.StrictMode>
      <QueryClientProvider client={queryClient}>
        <ThemeProvider defaultTheme="system" storageKey="cc-switch-theme">
          <UpdateProvider>
            <AccessKeyGate>
              <App />
            </AccessKeyGate>
            <Toaster />
          </UpdateProvider>
        </ThemeProvider>
      </QueryClientProvider>
    </React.StrictMode>,
  );
}

function syncModelsDevPricing() {
  void syncModelsDevPricingOnStartup()
    .then((result) => {
      if (!result.skipped) {
        return Promise.all([
          queryClient.invalidateQueries({ queryKey: usageKeys.all }),
          queryClient.invalidateQueries({
            queryKey: MODELS_DEV_SYNC_CONFIG_QUERY_KEY,
          }),
        ]);
      }
    })
    .catch((error) => {
      // 离线或数据源暂时不可用不应阻塞页面启动，但要说清楚是哪个请求失败了。
      const source = getLastPricingSyncSource();
      console.warn(`[${source}] startup sync failed`, error);
      notifyBackgroundTaskFailed("modelsDevSync", error, { source });
      void queryClient.invalidateQueries({
        queryKey: MODELS_DEV_SYNC_CONFIG_QUERY_KEY,
      });
    });
}

// 语言包按需加载：等当前语言加载完再渲染，首帧即显示正确文案；
// 加载失败也照常渲染（缺的文案退回键名，好过白屏）。
void i18nReady
  .catch((error) => console.error("[i18n] failed to load locale", error))
  .finally(() => {
    renderApp();
    syncModelsDevPricing();
  });
