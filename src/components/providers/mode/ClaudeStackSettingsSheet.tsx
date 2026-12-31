import { useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import {
  Sheet,
  SheetBody,
  SheetContent,
  SheetDescription,
  SheetFooter,
  SheetHeader,
  SheetTitle,
} from "@/components/ui/sheet";
import { Button } from "@/components/ui/button";
import {
  Select,
  SelectContent,
  SelectGroup,
  SelectItem,
  SelectLabel,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { HelpTip } from "@/components/ui/help-tip";
import { APP_DISPLAY_NAME } from "@/components/shell/AppGlyph";
import type { useAppMode } from "@/hooks/useAppMode";
import {
  STACK_ROLES,
  type StackRole,
  type StackRoleBinding,
  type StackRoleBindings,
  type StackRoleCandidate,
} from "@/types/proxy";

/** Select 里「跟随默认」那项的值；档位绑定用 U+001F 分隔 providerId 和 modelId */
const DEFAULT_VALUE = "__follow_default__";
const SEP = "\u001f";

/** 一档的选择：`null` 表示跟随当前默认供应商 */
type RolePick = StackRoleBinding | null;
type RoleDraft = Record<StackRole, RolePick>;

const emptyDraft = (): RoleDraft => ({
  haiku: null,
  sonnet: null,
  opus: null,
  fable: null,
});

const encodePick = (pick: RolePick): string =>
  pick ? `${pick.providerId}${SEP}${pick.modelId}` : DEFAULT_VALUE;

const samePick = (a: RolePick, b: RolePick): boolean =>
  encodePick(a) === encodePick(b);

const roleLabel = (role: StackRole): string =>
  role.charAt(0).toUpperCase() + role.slice(1);

interface ClaudeStackSettingsSheetProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  /** useAppMode("claude") 的结果：聚合视图和保存动作都从这里取 */
  state: ReturnType<typeof useAppMode>;
}

/**
 * Claude Code 聚合页签上的「聚合设置」（上游 53b32e78、cb338c4b）：四个档位分别用哪个模型，
 * 一次提交保存。没绑定的档位直接显示它实际会用的模型（默认供应商的），不让用户自己去推。
 * 保存的绑定失效时保留原值并提示，不悄悄改掉。
 */
export function ClaudeStackSettingsSheet({
  open,
  onOpenChange,
  state,
}: ClaudeStackSettingsSheetProps) {
  const { t } = useTranslation();
  const stack = state.data?.aggregation;

  const candidates = useMemo(
    () => stack?.roleCandidates ?? [],
    [stack?.roleCandidates],
  );
  // 后端按供应商连续排列；同一家的归成一组
  const groups = useMemo(() => {
    const byProvider = new Map<string, StackRoleCandidate[]>();
    for (const item of candidates) {
      const group = byProvider.get(item.providerId);
      if (group) group.push(item);
      else byProvider.set(item.providerId, [item]);
    }
    return [...byProvider.entries()];
  }, [candidates]);

  // 打开后按后端返回的绑定起稿；中途查询刷新不覆盖正在编辑的草稿，关掉再开重新起稿
  const [draft, setDraft] = useState<RoleDraft | null>(null);
  useEffect(() => {
    if (!open) {
      setDraft(null);
      return;
    }
    if (draft === null && stack) {
      const next = emptyDraft();
      for (const role of STACK_ROLES) {
        next[role] = stack.roleBindings?.[role] ?? null;
      }
      setDraft(next);
    }
  }, [open, stack, draft]);

  const dirty =
    draft !== null &&
    STACK_ROLES.some(
      (role) => !samePick(draft[role], stack?.roleBindings?.[role] ?? null),
    );

  const pickFor = (role: StackRole, value: string) => {
    const pick =
      value === DEFAULT_VALUE
        ? null
        : candidates.find((item) => encodePick(item) === value);
    // 已失效的旧绑定只用来显示，不能重新选
    if (pick === undefined) return;
    setDraft(
      (current) =>
        current && {
          ...current,
          [role]: pick && {
            providerId: pick.providerId,
            modelId: pick.modelId,
          },
        },
    );
  };

  const save = () => {
    if (!draft || !stack) return;
    const bindings: StackRoleBindings = {};
    for (const role of STACK_ROLES) {
      const pick = draft[role];
      if (pick) bindings[role] = pick;
    }
    // 等刷新结束才落定：候选和失效状态以服务端视图为准，刷新完再关面板
    void state
      .change({ kind: "roleBindings", bindings })
      .then(() => {
        // 契约重写会清掉 `/model` 保存的选择，提示重新选
        toast.success(t("provider.roleBindingsSaved"), {
          description: t("provider.stackReselectHint"),
          closeButton: true,
        });
        onOpenChange(false);
      })
      .catch(() => {});
  };

  return (
    <Sheet open={open} onOpenChange={onOpenChange}>
      <SheetContent width={420} closeLabel={t("common.close")}>
        <SheetHeader>
          <SheetTitle>{t("mode.stackSettings.title")}</SheetTitle>
          <SheetDescription>{APP_DISPLAY_NAME.claude}</SheetDescription>
        </SheetHeader>
        <SheetBody>
          <div className="flex flex-col gap-4">
            <div className="flex items-center gap-1">
              <h3 className="text-sm font-semibold text-foreground">
                {t("mode.roleBindingsTitle")}
              </h3>
              <HelpTip title={t("mode.roleBindingsTitle")}>
                {t("mode.roleBindingsLead")}
              </HelpTip>
            </div>
            {!stack && !state.isPending && (
              <p className="text-xs text-amber-600 dark:text-amber-400">
                {t("mode.roleBindingsUnavailable")}
              </p>
            )}
            {STACK_ROLES.map((role) => {
              const current = draft?.[role] ?? null;
              const selected =
                current &&
                candidates.find((candidate) => samePick(candidate, current));
              const defaultModel = stack?.roleDefaults?.[role];
              const defaultLabel = defaultModel
                ? t("mode.roleBindingDefaultModel", { model: defaultModel })
                : t("mode.roleBindingDefault");
              const invalidLabel =
                current &&
                `${current.modelId} · ${t("mode.roleBindingInvalidTag")}`;
              const invalid = current !== null && !selected;
              return (
                <div
                  key={role}
                  className="grid grid-cols-[64px_minmax(0,1fr)] items-center gap-x-2 gap-y-1.5"
                >
                  <span className="text-sm font-medium text-foreground">
                    {roleLabel(role)}
                  </span>
                  <Select
                    value={encodePick(current)}
                    onValueChange={(value) => pickFor(role, value)}
                    disabled={!draft || state.pending}
                  >
                    <SelectTrigger aria-label={roleLabel(role)}>
                      <SelectValue>
                        {current
                          ? (selected?.displayName ?? invalidLabel)
                          : defaultLabel}
                      </SelectValue>
                    </SelectTrigger>
                    <SelectContent>
                      <SelectItem value={DEFAULT_VALUE}>
                        {defaultLabel}
                      </SelectItem>
                      {groups.map(([providerId, models]) => (
                        <SelectGroup key={providerId}>
                          <SelectLabel className="text-xs font-medium text-muted-foreground">
                            {models[0].providerName}
                          </SelectLabel>
                          {models.map((candidate) => (
                            <SelectItem
                              key={candidate.modelId}
                              value={encodePick(candidate)}
                            >
                              {candidate.name}
                            </SelectItem>
                          ))}
                        </SelectGroup>
                      ))}
                      {invalid && (
                        <SelectItem value={encodePick(current)}>
                          {invalidLabel}
                        </SelectItem>
                      )}
                    </SelectContent>
                  </Select>
                  {invalid && (
                    <p className="col-start-2 text-xs text-amber-600 dark:text-amber-400">
                      {t("mode.roleBindingInvalid")}
                    </p>
                  )}
                </div>
              );
            })}
          </div>
        </SheetBody>
        <SheetFooter className="justify-between">
          <Button
            variant="ghost"
            size="compact"
            disabled={
              !draft ||
              STACK_ROLES.every((role) => draft[role] === null) ||
              state.pending
            }
            onClick={() => setDraft(emptyDraft())}
          >
            {t("mode.roleBindingsReset")}
          </Button>
          <Button
            size="compact"
            disabled={!stack || !dirty || state.pending}
            onClick={save}
          >
            {state.pending ? t("common.saving") : t("common.save")}
          </Button>
        </SheetFooter>
      </SheetContent>
    </Sheet>
  );
}
