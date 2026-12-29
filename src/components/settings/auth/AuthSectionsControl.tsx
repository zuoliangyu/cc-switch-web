import { useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { useQueryClient } from "@tanstack/react-query";
import {
  DndContext,
  KeyboardSensor,
  PointerSensor,
  closestCenter,
  useSensor,
  useSensors,
  type DragEndEvent,
  type Modifier,
} from "@dnd-kit/core";
import {
  SortableContext,
  sortableKeyboardCoordinates,
  useSortable,
  verticalListSortingStrategy,
} from "@dnd-kit/sortable";
import { CSS } from "@dnd-kit/utilities";
import { GripVertical, RotateCcw, SlidersHorizontal } from "lucide-react";
import { toast } from "sonner";
import { ProviderIcon } from "@/components/ProviderIcon";
import { useAgyAccountSupported } from "@/components/providers/forms/AgyOAuthSection";
import { Button } from "@/components/ui/button";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import { Switch } from "@/components/ui/switch";
import { settingsApi, type AuthCenterTarget } from "@/lib/api";
import { useSettingsQuery } from "@/lib/query/queries";
import { cn } from "@/lib/utils";
import type { Settings } from "@/types";
import { extractErrorMessage } from "@/utils/errorUtils";
import {
  reorderAuthSections,
  resolveAuthSections,
  toggleAuthSectionHidden,
  type AuthSectionMeta,
} from "./authSectionOrder";

type AuthSectionPatch = Partial<
  Pick<Settings, "hiddenAuthSections" | "authSectionOrder">
>;

/** 只能竖着拖，且不拖出列表 */
const verticalDragModifiers: Modifier[] = [
  ({ transform, draggingNodeRect, containerNodeRect }) => {
    if (!draggingNodeRect || !containerNodeRect) {
      return { ...transform, x: 0 };
    }
    const minY = containerNodeRect.top - draggingNodeRect.top;
    const maxY = containerNodeRect.bottom - draggingNodeRect.bottom;
    return {
      ...transform,
      x: 0,
      y: Math.min(Math.max(transform.y, minY), maxY),
    };
  },
];

interface SortableSectionRowProps {
  section: AuthSectionMeta;
  visible: boolean;
  disabled: boolean;
  onToggle: (visible: boolean) => void;
}

function SortableSectionRow({
  section,
  visible,
  disabled,
  onToggle,
}: SortableSectionRowProps) {
  const { t } = useTranslation();
  const {
    attributes,
    listeners,
    setNodeRef,
    transform,
    transition,
    isDragging,
  } = useSortable({ id: section.target, disabled });

  return (
    <div
      ref={setNodeRef}
      style={{ transform: CSS.Transform.toString(transform), transition }}
      data-auth-section-row={section.target}
      className={cn(
        "flex items-center gap-2 rounded-md px-2 py-1.5 transition-colors hover:bg-muted",
        isDragging && "z-10 bg-muted shadow-sm ring-1 ring-border",
      )}
    >
      <button
        type="button"
        disabled={disabled}
        aria-label={t("authCenter.sections.dragHandle", {
          defaultValue: "拖动调整 {{service}} 顺序",
          service: section.name,
        })}
        className="flex h-6 w-5 shrink-0 cursor-grab items-center justify-center rounded text-muted-foreground hover:text-foreground active:cursor-grabbing disabled:pointer-events-none disabled:opacity-40"
        {...attributes}
        {...listeners}
      >
        <GripVertical className="h-3.5 w-3.5" strokeWidth={1.75} />
      </button>
      <span
        aria-hidden="true"
        className="flex h-5 w-5 shrink-0 items-center justify-center text-muted-foreground"
      >
        <ProviderIcon
          icon={section.iconName}
          name={section.name}
          size={16}
          showFallback
        />
      </span>
      <span
        className={cn(
          "min-w-0 flex-1 truncate text-sm",
          visible ? "text-foreground" : "text-muted-foreground",
        )}
      >
        {section.name}
      </span>
      <Switch
        aria-label={t("authCenter.sections.toggleLabel", {
          defaultValue: "显示 {{service}}",
          service: section.name,
        })}
        checked={visible}
        disabled={disabled}
        onCheckedChange={onToggle}
      />
    </div>
  );
}

export interface AuthSectionsControlProps {
  onHideSection?: (target: AuthCenterTarget) => void;
}

/** 授权中心页头的「管理分组」：开关各服务的卡片，拖动调整顺序。 */
export function AuthSectionsControl({
  onHideSection,
}: AuthSectionsControlProps = {}) {
  const { t } = useTranslation();
  const queryClient = useQueryClient();
  const { data: settings } = useSettingsQuery();
  const agySupported = useAgyAccountSupported();
  const [open, setOpen] = useState(false);
  // 连点几下时逐个保存：后一次以前一次存好的设置为底，不会互相覆盖
  const saveChainRef = useRef<Promise<void>>(Promise.resolve());
  const pendingSavesRef = useRef(0);
  const rollbackRef = useRef<Settings | undefined>(undefined);

  const { orderedEligible } = useMemo(
    () =>
      resolveAuthSections({
        visibleApps: settings?.visibleApps,
        managedApps: settings?.managedApps,
        appOrder: settings?.appOrder,
        authSectionOrder: settings?.authSectionOrder,
        hiddenAuthSections: settings?.hiddenAuthSections,
        agySupported,
      }),
    [
      settings?.visibleApps,
      settings?.managedApps,
      settings?.appOrder,
      settings?.authSectionOrder,
      settings?.hiddenAuthSections,
      agySupported,
    ],
  );

  const hiddenSet = useMemo(
    () => new Set(settings?.hiddenAuthSections ?? []),
    [settings?.hiddenAuthSections],
  );
  const hiddenEligibleCount = orderedEligible.filter((section) =>
    hiddenSet.has(section.target),
  ).length;
  const hasCustomization =
    (settings?.hiddenAuthSections?.length ?? 0) > 0 ||
    (settings?.authSectionOrder?.length ?? 0) > 0;

  const sensors = useSensors(
    useSensor(PointerSensor, { activationConstraint: { distance: 5 } }),
    useSensor(KeyboardSensor, {
      coordinateGetter: sortableKeyboardCoordinates,
    }),
  );

  const commitPatch = (
    buildPatch: (base: Settings) => AuthSectionPatch | null,
  ) => {
    void queryClient.cancelQueries({ queryKey: ["settings"] });
    const previous = queryClient.getQueryData<Settings>(["settings"]);
    if (pendingSavesRef.current === 0) {
      rollbackRef.current = previous;
    }
    if (previous) {
      const optimisticPatch = buildPatch(previous);
      if (optimisticPatch) {
        queryClient.setQueryData<Settings>(["settings"], {
          ...previous,
          ...optimisticPatch,
        });
      }
    }

    pendingSavesRef.current += 1;
    saveChainRef.current = saveChainRef.current.then(async () => {
      try {
        const current = await settingsApi.get();
        const patch = buildPatch(current);
        if (patch) {
          const nextSettings: Settings = { ...current, ...patch };
          await settingsApi.save(nextSettings);
          rollbackRef.current = nextSettings;
        }
      } catch (error) {
        if (rollbackRef.current && pendingSavesRef.current === 1) {
          queryClient.setQueryData(["settings"], rollbackRef.current);
        }
        toast.error(t("common.error"), {
          description: extractErrorMessage(error) || String(error),
        });
      } finally {
        pendingSavesRef.current -= 1;
        if (pendingSavesRef.current === 0) {
          rollbackRef.current = undefined;
          await queryClient.invalidateQueries({ queryKey: ["settings"] });
        }
      }
    });
  };

  const handleToggle = (target: AuthCenterTarget, visible: boolean) => {
    if (!settings) return;
    if (!visible) onHideSection?.(target);
    commitPatch((base) => ({
      hiddenAuthSections: toggleAuthSectionHidden(
        base.hiddenAuthSections,
        target,
        visible,
      ),
    }));
  };

  const handleDragEnd = ({ active, over }: DragEndEvent) => {
    if (!settings || !over || active.id === over.id) return;
    const visibleOrder = orderedEligible.map((section) => section.target);
    const reorder = (saved: readonly string[] | undefined) =>
      reorderAuthSections(
        visibleOrder,
        active.id as AuthCenterTarget,
        over.id as AuthCenterTarget,
        saved,
      );
    if (!reorder(settings.authSectionOrder)) return;
    commitPatch((base) => {
      const nextOrder = reorder(base.authSectionOrder);
      return nextOrder ? { authSectionOrder: nextOrder } : null;
    });
  };

  const handleReset = () => {
    if (!settings) return;
    commitPatch(() => ({
      hiddenAuthSections: undefined,
      authSectionOrder: undefined,
    }));
  };

  if (orderedEligible.length === 0) return null;

  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger asChild>
        <Button type="button" variant="ghost" size="sm" disabled={!settings}>
          <SlidersHorizontal className="h-4 w-4" />
          {t("authCenter.sections.button", { defaultValue: "管理分组" })}
          {hiddenEligibleCount > 0 && (
            <span className="rounded-full bg-muted px-1.5 text-[11px] text-muted-foreground">
              {orderedEligible.length - hiddenEligibleCount}/
              {orderedEligible.length}
            </span>
          )}
        </Button>
      </PopoverTrigger>
      <PopoverContent align="end" className="w-72 p-3">
        <div className="mb-2 flex items-start justify-between gap-2">
          <div className="min-w-0">
            <p className="m-0 text-sm font-medium text-foreground">
              {t("authCenter.sections.title", { defaultValue: "显示的服务" })}
            </p>
            <p className="m-0 mt-0.5 text-xs text-muted-foreground">
              {t("authCenter.sections.hint", {
                defaultValue: "拖拽调整顺序，开关控制显示或隐藏。",
              })}
            </p>
          </div>
          {hasCustomization && (
            <Button
              type="button"
              variant="ghost"
              size="compact"
              onClick={handleReset}
              className="shrink-0"
            >
              <RotateCcw className="h-3.5 w-3.5" />
              {t("authCenter.sections.reset", { defaultValue: "重置" })}
            </Button>
          )}
        </div>
        <DndContext
          sensors={sensors}
          modifiers={verticalDragModifiers}
          collisionDetection={closestCenter}
          onDragEnd={handleDragEnd}
        >
          <SortableContext
            items={orderedEligible.map((section) => section.target)}
            strategy={verticalListSortingStrategy}
          >
            <div className="flex max-h-80 flex-col gap-0.5 overflow-y-auto overflow-x-hidden">
              {orderedEligible.map((section) => (
                <SortableSectionRow
                  key={section.target}
                  section={section}
                  visible={!hiddenSet.has(section.target)}
                  disabled={!settings}
                  onToggle={(visible) => handleToggle(section.target, visible)}
                />
              ))}
            </div>
          </SortableContext>
        </DndContext>
      </PopoverContent>
    </Popover>
  );
}
