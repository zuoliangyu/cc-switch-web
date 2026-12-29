export function isTextEditableTarget(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;

  const tagName = target.tagName;
  return (
    tagName === "INPUT" ||
    tagName === "TEXTAREA" ||
    tagName === "SELECT" ||
    target.isContentEditable
  );
}

export const FULL_SCREEN_PANEL_ATTRIBUTE = "data-full-screen-panel";

/** 是否有全屏面板盖住下面的页面：被盖住的页面不应响应自己的全局快捷键。 */
export function hasOpenFullScreenPanel(): boolean {
  return document.querySelector(`[${FULL_SCREEN_PANEL_ATTRIBUTE}]`) !== null;
}
