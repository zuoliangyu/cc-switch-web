import i18n, { type BackendModule, type ResourceKey } from "i18next";
import { initReactI18next } from "react-i18next";

type Language = "zh" | "en" | "ja";

const DEFAULT_LANGUAGE: Language = "zh";

const isLanguage = (value: unknown): value is Language =>
  value === "zh" || value === "en" || value === "ja";

// 语言包按需加载：首屏只拉当前语言（和兜底的英文），其余语言切换时再取。
const LOCALE_LOADERS: Record<
  Language,
  () => Promise<{ default: ResourceKey }>
> = {
  en: () => import("./locales/en.json"),
  ja: () => import("./locales/ja.json"),
  zh: () => import("./locales/zh.json"),
};

const inFlightLoads = new Map<Language, Promise<ResourceKey>>();

const loadLocaleResource = (language: Language): Promise<ResourceKey> => {
  const existing = inFlightLoads.get(language);
  if (existing) return existing;
  const promise = LOCALE_LOADERS[language]()
    .then((module) => module.default)
    .finally(() => {
      inFlightLoads.delete(language);
    });
  inFlightLoads.set(language, promise);
  return promise;
};

// 已有该语言的资源包就不再加载。上游要求资源包非空才算加载过；Web 的单元测试
// 用空资源包让 t() 返回键名，按「有无资源包」判断才不会把真实语言包加载回来。
// 生产环境资源包只经语言包加载写入，两种判断等价。
const hasBundle = (language: Language): boolean =>
  i18n.hasResourceBundle(language, "translation");

export const ensureLocaleLoaded = async (language: Language): Promise<void> => {
  if (hasBundle(language)) return;
  const resource = await loadLocaleResource(language);
  i18n.addResourceBundle(language, "translation", resource, true, true);
};

const localeBackend: BackendModule = {
  type: "backend",
  init() {},
  read(language, _namespace, callback) {
    if (!isLanguage(language)) {
      callback(null, {});
      return;
    }
    loadLocaleResource(language)
      .then((resource) => callback(null, resource))
      .catch((error) => callback(error as Error, null));
  },
};

const getInitialLanguage = (): Language => {
  if (typeof window !== "undefined") {
    try {
      const stored = window.localStorage.getItem("language");
      if (isLanguage(stored)) {
        return stored;
      }
    } catch (error) {
      console.warn("[i18n] Failed to read stored language preference", error);
    }
  }

  const navigatorLang =
    typeof navigator !== "undefined"
      ? (navigator.language?.toLowerCase() ??
        navigator.languages?.[0]?.toLowerCase())
      : undefined;

  if (navigatorLang?.startsWith("zh")) {
    return "zh";
  }

  if (navigatorLang?.startsWith("ja")) {
    return "ja";
  }

  if (navigatorLang?.startsWith("en")) {
    return "en";
  }

  // 认得出浏览器语言、但界面没有这种语言（德、法、韩…）时用英文：英文大多数人能读，简中几乎不能
  return navigatorLang ? "en" : DEFAULT_LANGUAGE;
};

const initialLanguage = getInitialLanguage();

/** 初始语言（和兜底的英文）加载完成；入口等它再渲染，首帧即显示正确文案。 */
export const i18nReady: Promise<void> = i18n
  .use(localeBackend)
  .use(initReactI18next)
  .init({
    lng: initialLanguage, // 根据本地存储或系统语言按需加载初始语言
    fallbackLng: "en", // 如果缺少翻译则退回英文
    load: "currentOnly",
    partialBundledLanguages: true,

    interpolation: {
      escapeValue: false, // React 已经默认转义
    },

    react: {
      useSuspense: false,
    },

    // 开发模式下显示调试信息
    debug: false,
  })
  .then(async () => {
    await ensureLocaleLoaded(initialLanguage);
    if (initialLanguage !== "en") {
      await ensureLocaleLoaded("en");
    }
  });

/**
 * 用后端 settings.json 里保存的语言校正界面语言。
 *
 * 首屏语言取自 localStorage（同步可读），但它只是缓存：换浏览器、清空站点数据时
 * 都会读不到或读到旧值，界面就落到浏览器语言。拿到后端设置后再对一次，不一致时
 * 先加载该语言包再切换，并回写缓存。
 */
export const syncLanguageFromSettings = async (
  language?: string | null,
): Promise<void> => {
  if (!isLanguage(language)) return;

  await i18nReady;
  await ensureLocaleLoaded(language);
  if (i18n.language !== language) {
    await i18n.changeLanguage(language);
  }

  try {
    if (window.localStorage.getItem("language") !== language) {
      window.localStorage.setItem("language", language);
    }
  } catch (error) {
    console.warn("[i18n] Failed to persist language preference", error);
  }
};

export default i18n;
