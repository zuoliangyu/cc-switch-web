import * as React from "react";
import * as DialogPrimitive from "@radix-ui/react-dialog";
import { cn } from "@/lib/utils";

const Dialog = DialogPrimitive.Root;

const DialogTrigger = DialogPrimitive.Trigger;

const DialogPortal = DialogPrimitive.Portal;

const DialogClose = DialogPrimitive.Close;

const DialogOverlay = React.forwardRef<
  React.ElementRef<typeof DialogPrimitive.Overlay>,
  React.ComponentPropsWithoutRef<typeof DialogPrimitive.Overlay> & {
    zIndex?: "base" | "nested" | "alert" | "top";
  }
>(({ className, zIndex = "base", ...props }, ref) => {
  const zIndexMap = {
    base: "z-40",
    nested: "z-50",
    alert: "z-[60]",
    top: "z-[110]",
  };

  return (
    <DialogPrimitive.Overlay
      ref={ref}
      className={cn(
        "fixed inset-0 bg-black/50 backdrop-blur-sm",
        zIndexMap[zIndex],
        className,
      )}
      {...props}
    />
  );
});
DialogOverlay.displayName = DialogPrimitive.Overlay.displayName;

function isScrollableForWheel(node: Element, event: WheelEvent): boolean {
  const horizontal = Math.abs(event.deltaX) > Math.abs(event.deltaY);
  if (horizontal) {
    if (node.scrollWidth <= node.clientWidth + 0.5) return false;
    const { overflowX } = window.getComputedStyle(node);
    return overflowX === "auto" || overflowX === "scroll";
  }
  if (node.scrollHeight <= node.clientHeight + 0.5) return false;
  const { overflowY } = window.getComputedStyle(node);
  return overflowY === "auto" || overflowY === "scroll";
}

const DialogContent = React.forwardRef<
  React.ElementRef<typeof DialogPrimitive.Content>,
  React.ComponentPropsWithoutRef<typeof DialogPrimitive.Content> & {
    zIndex?: "base" | "nested" | "alert" | "top";
    variant?: "default" | "fullscreen";
    overlayClassName?: string;
  }
>(
  (
    {
      className,
      children,
      zIndex = "base",
      variant = "default",
      overlayClassName,
      ...props
    },
    ref,
  ) => {
    const zIndexMap = {
      base: "z-40",
      nested: "z-50",
      alert: "z-[60]",
      top: "z-[110]",
    };

    const variantClass = {
      // 用 inset-0 + m-auto 居中，不用 translate(-50%)：内容高度为奇数时 translate 会落在半像素上，
      // 1x 屏（非 Retina 外接显示器）上浏览器按半像素重采样，整个弹窗的文字和描边都发虚（上游 #9238）
      // h-fit 下可滚动的正文要用 flex-auto + min-h-0，别用 flex-1：WebKit（Safari）会把 flex-basis: 0% 的
      // 正文按 0 高计入，弹窗被压扁（Chromium 系浏览器不会，所以在 Chrome / Edge 里看着正常）
      default:
        "fixed inset-0 m-auto flex h-fit flex-col w-full max-w-lg max-h-[90vh] border border-border-default bg-background text-foreground shadow-lg duration-200 sm:rounded-lg",
      fullscreen:
        "fixed inset-0 flex flex-col w-screen h-screen translate-x-0 translate-y-0 bg-background text-foreground p-0 sm:rounded-none shadow-none",
    }[variant];

    // 弹窗里能滚的区域自己处理滚轮，不让外层的滚动锁定拦掉（上游 2e51075bd）
    const cleanupWheelRef = React.useRef<(() => void) | null>(null);
    const setRefs = React.useCallback(
      (node: React.ElementRef<typeof DialogPrimitive.Content> | null) => {
        cleanupWheelRef.current?.();
        cleanupWheelRef.current = null;
        if (node) {
          const onWheel = (event: WheelEvent) => {
            if (event.ctrlKey) return;
            for (
              let current: Element | null =
                event.target instanceof Element ? event.target : null;
              current;
              current = current.parentElement
            ) {
              if (isScrollableForWheel(current, event)) {
                event.stopPropagation();
                return;
              }
              if (current === node) break;
            }
          };
          node.addEventListener("wheel", onWheel, { passive: true });
          cleanupWheelRef.current = () => {
            node.removeEventListener("wheel", onWheel);
          };
        }
        if (typeof ref === "function") {
          ref(node);
        } else if (ref) {
          ref.current = node;
        }
      },
      [ref],
    );

    return (
      <DialogPortal>
        <DialogOverlay zIndex={zIndex} className={overlayClassName} />
        <DialogPrimitive.Content
          ref={setRefs}
          className={cn(variantClass, zIndexMap[zIndex], className)}
          onInteractOutside={(e) => {
            // 防止点击遮罩层关闭对话框
            e.preventDefault();
          }}
          {...props}
        >
          {children}
        </DialogPrimitive.Content>
      </DialogPortal>
    );
  },
);
DialogContent.displayName = DialogPrimitive.Content.displayName;

const DialogHeader = ({
  className,
  ...props
}: React.HTMLAttributes<HTMLDivElement>) => (
  <div
    className={cn(
      "flex flex-col space-y-1.5 text-center sm:text-left px-6 py-5 border-b border-border-default bg-muted/20 flex-shrink-0",
      className,
    )}
    {...props}
  />
);
DialogHeader.displayName = "DialogHeader";

const DialogFooter = ({
  className,
  ...props
}: React.HTMLAttributes<HTMLDivElement>) => (
  <div
    className={cn(
      "flex flex-col-reverse gap-2 sm:flex-row sm:justify-end sm:items-center px-6 py-5 border-t border-border-default bg-muted/20 flex-shrink-0",
      className,
    )}
    {...props}
  />
);
DialogFooter.displayName = "DialogFooter";

const DialogTitle = React.forwardRef<
  React.ElementRef<typeof DialogPrimitive.Title>,
  React.ComponentPropsWithoutRef<typeof DialogPrimitive.Title>
>(({ className, ...props }, ref) => (
  <DialogPrimitive.Title
    ref={ref}
    className={cn(
      "text-lg font-semibold leading-tight tracking-tight",
      className,
    )}
    {...props}
  />
));
DialogTitle.displayName = DialogPrimitive.Title.displayName;

const DialogDescription = React.forwardRef<
  React.ElementRef<typeof DialogPrimitive.Description>,
  React.ComponentPropsWithoutRef<typeof DialogPrimitive.Description>
>(({ className, ...props }, ref) => (
  <DialogPrimitive.Description
    ref={ref}
    className={cn("text-sm text-muted-foreground", className)}
    {...props}
  />
));
DialogDescription.displayName = DialogPrimitive.Description.displayName;

export {
  Dialog,
  DialogTrigger,
  DialogContent,
  DialogHeader,
  DialogFooter,
  DialogTitle,
  DialogDescription,
  DialogClose,
};
