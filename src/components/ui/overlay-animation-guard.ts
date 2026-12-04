import * as React from "react";

const TRANSITION_LOCK_MS = 200;

export interface OverlayAnimationGuard {
  isTransitioning: () => boolean;
  beginTransition: () => void;
}

/** 浮层开关后 200ms 内锁住触发器（防连点），连点不会让浮层来回闪。Web 的浮层没有开关动画，只保留这段防连点。 */
export function useOverlayAnimationGuard(): OverlayAnimationGuard {
  const transitioningRef = React.useRef(false);
  const timerRef = React.useRef<number>();

  const clearTransition = React.useCallback(() => {
    transitioningRef.current = false;
    if (timerRef.current !== undefined) {
      window.clearTimeout(timerRef.current);
      timerRef.current = undefined;
    }
  }, []);

  const beginTransition = React.useCallback(() => {
    clearTransition();
    transitioningRef.current = true;
    timerRef.current = window.setTimeout(clearTransition, TRANSITION_LOCK_MS);
  }, [clearTransition]);

  React.useEffect(() => clearTransition, [clearTransition]);

  return React.useMemo(
    () => ({
      isTransitioning: () => transitioningRef.current,
      beginTransition,
    }),
    [beginTransition],
  );
}
