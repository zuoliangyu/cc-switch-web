import { TablePagination, useClientPagination } from "./TablePagination";
import { useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@/components/ui/table";
import { Button } from "@/components/ui/button";
import { Alert, AlertDescription } from "@/components/ui/alert";
import { SearchField } from "@/components/ui/search-field";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import {
  useModelPricing,
  useDeleteModelPricing,
  usePricingSyncConfig,
} from "@/lib/query/usage";
import { PricingEditModal } from "./PricingEditModal";
import { normalizeModelCatalogSource, type ModelPricing } from "@/types/usage";
import { Plus, Pencil, Trash2, Loader2 } from "lucide-react";
import { toast } from "sonner";
import { proxyApi } from "@/lib/api/proxy";
import { ModelsDevAutoSyncPanel } from "./ModelsDevAutoSyncPanel";
import { APP_IDS_WITH, type AppIdWith } from "@/config/appSpecs";

/** 计费默认配置只管有路由用量管线的应用（`APP_SPECS` 的 `localProxy`） */
const PRICING_APPS = APP_IDS_WITH.localProxy;
type PricingApp = AppIdWith<"localProxy">;
type PricingModelSource = "request" | "response";

interface AppConfig {
  source: PricingModelSource;
}

type AppConfigState = Record<PricingApp, AppConfig>;

const WORD_SEPARATOR = /[\s\-._/]/;

/** text 在整串开头或任意一个词首（`-` `.` `_` `/` 空白之后）以 needle 开头。 */
function startsAtWordBoundary(text: string, needle: string): boolean {
  const value = text.toLowerCase();
  for (let i = 0; i <= value.length - needle.length; i++) {
    if (i > 0 && !WORD_SEPARATOR.test(value[i - 1])) continue;
    if (value.startsWith(needle, i)) return true;
  }
  return false;
}

/**
 * 定价表搜索：模型 ID 或显示名的整串开头或任意词首命中查询串（不区分大小写）。
 * `sonnet` 能命中 `claude-sonnet-4-5`，`net` 不会；查询串里可以带分隔符，
 * 如 `sonnet 4` 命中「Claude Sonnet 4.5」。
 * 空查询原样返回；完全等于某个模型 ID 的那条排到最前，回车编辑的就是它。
 */
export function filterPricingByPrefix(
  rows: readonly ModelPricing[],
  query: string,
): ModelPricing[] {
  const needle = query.trim().toLowerCase();
  if (!needle) return [...rows];
  const matches = rows.filter(
    (row) =>
      startsAtWordBoundary(row.modelId, needle) ||
      startsAtWordBoundary(row.displayName ?? "", needle),
  );
  const exact = matches.findIndex(
    (row) => row.modelId.toLowerCase() === needle,
  );
  if (exact > 0) matches.unshift(...matches.splice(exact, 1));
  return matches;
}

export function PricingConfigPanel() {
  const { t } = useTranslation();
  const { data: pricing, isLoading, error } = useModelPricing();
  const { data: syncState } = usePricingSyncConfig();
  const [isSwitchingSource, setIsSwitchingSource] = useState(false);
  // 没读到配置或正在切换时不知道该用哪家，先不给导入入口
  const catalogSource =
    syncState && !isSwitchingSource
      ? normalizeModelCatalogSource(syncState.config.source)
      : undefined;
  const deleteMutation = useDeleteModelPricing();
  const [editingModel, setEditingModel] = useState<ModelPricing | null>(null);
  const [isAddingNew, setIsAddingNew] = useState(false);
  const [deleteConfirm, setDeleteConfirm] = useState<string | null>(null);
  const [query, setQuery] = useState("");

  // 三个应用的配置状态
  const [appConfigs, setAppConfigs] = useState<AppConfigState>({
    claude: { source: "response" },
    codex: { source: "response" },
    gemini: { source: "response" },
    grokbuild: { source: "response" },
    agy: { source: "response" },
  });
  const [originalConfigs, setOriginalConfigs] = useState<AppConfigState | null>(
    null,
  );
  const [isConfigLoading, setIsConfigLoading] = useState(true);
  const [isSaving, setIsSaving] = useState(false);

  // 检查是否有改动
  const isDirty =
    originalConfigs !== null &&
    PRICING_APPS.some(
      (app) => appConfigs[app].source !== originalConfigs[app].source,
    );

  // 加载所有应用的配置
  useEffect(() => {
    let isMounted = true;

    const loadAllConfigs = async () => {
      setIsConfigLoading(true);
      try {
        const results = await Promise.all(
          PRICING_APPS.map(async (app) => {
            const source = await proxyApi.getPricingModelSource(app);
            return {
              app,
              source: (source === "request"
                ? "request"
                : "response") as PricingModelSource,
            };
          }),
        );

        if (!isMounted) return;

        const newState: AppConfigState = {
          claude: { source: "response" },
          codex: { source: "response" },
          gemini: { source: "response" },
          grokbuild: { source: "response" },
          agy: { source: "response" },
        };
        for (const result of results) {
          newState[result.app] = {
            source: result.source,
          };
        }
        setAppConfigs(newState);
        setOriginalConfigs(newState);
      } catch (error) {
        const message =
          error instanceof Error
            ? error.message
            : typeof error === "string"
              ? error
              : "Unknown error";
        toast.error(
          t("settings.globalProxy.pricingLoadFailed", { error: message }),
        );
      } finally {
        if (isMounted) setIsConfigLoading(false);
      }
    };

    loadAllConfigs();
    return () => {
      isMounted = false;
    };
  }, [t]);

  // 保存所有配置
  const handleSaveAll = async () => {
    setIsSaving(true);
    try {
      await Promise.all(
        PRICING_APPS.map((app) =>
          proxyApi.setPricingModelSource(app, appConfigs[app].source),
        ),
      );
      toast.success(t("settings.globalProxy.pricingSaved"));
      setOriginalConfigs({ ...appConfigs });
    } catch (error) {
      const message =
        error instanceof Error
          ? error.message
          : typeof error === "string"
            ? error
            : "Unknown error";
      toast.error(
        t("settings.globalProxy.pricingSaveFailed", { error: message }),
      );
    } finally {
      setIsSaving(false);
    }
  };

  const handleDelete = (modelId: string) => {
    deleteMutation.mutate(modelId, {
      onSuccess: () => setDeleteConfirm(null),
    });
  };

  const handleAddNew = (modelId = "") => {
    setIsAddingNew(true);
    setEditingModel({
      modelId,
      displayName: "",
      inputCostPerMillion: "0",
      outputCostPerMillion: "0",
      cacheReadCostPerMillion: "0",
      cacheCreationCostPerMillion: "0",
    });
  };

  const handleEdit = (model: ModelPricing) => {
    setIsAddingNew(false);
    setEditingModel(model);
  };

  const trimmedQuery = query.trim();
  const filteredRows = useMemo(
    () => filterPricingByPrefix(pricing ?? [], query),
    [pricing, query],
  );
  const pagination = useClientPagination(filteredRows, trimmedQuery);

  if (isLoading) {
    return (
      <div className="flex items-center justify-center p-4">
        <Loader2 className="h-5 w-5 animate-spin text-muted-foreground" />
      </div>
    );
  }

  if (error) {
    return (
      <Alert variant="destructive">
        <AlertDescription>
          {t("usage.loadPricingError")}: {String(error)}
        </AlertDescription>
      </Alert>
    );
  }

  return (
    <div className="space-y-6">
      {/* 全局计费默认配置 - 紧凑表格布局 */}
      <div className="space-y-2">
        <div className="flex items-center justify-between">
          <div>
            <h4 className="text-sm font-medium">
              {t("settings.globalProxy.pricingDefaultsTitle")}
            </h4>
            <p className="text-xs text-muted-foreground">
              {t("settings.globalProxy.pricingDefaultsDescription")}
            </p>
          </div>
          <Button
            onClick={handleSaveAll}
            disabled={isConfigLoading || isSaving || !isDirty}
            size="sm"
          >
            {isSaving ? (
              <>
                <Loader2 className="mr-1.5 h-3.5 w-3.5 animate-spin" />
                {t("common.saving")}
              </>
            ) : (
              t("common.save")
            )}
          </Button>
        </div>

        {isConfigLoading ? (
          <div className="flex items-center justify-center py-4">
            <Loader2 className="h-4 w-4 animate-spin text-muted-foreground" />
          </div>
        ) : (
          <div className="rounded-md border border-border/50 overflow-hidden">
            <table className="w-full text-sm">
              <thead>
                <tr className="border-b border-border/50 bg-muted/30">
                  <th className="px-3 py-2 text-left font-medium text-muted-foreground w-24">
                    {t("settings.globalProxy.pricingAppLabel")}
                  </th>
                  <th className="px-3 py-2 text-left font-medium text-muted-foreground">
                    {t("settings.globalProxy.pricingModelSourceLabel")}
                  </th>
                </tr>
              </thead>
              <tbody>
                {PRICING_APPS.map((app, idx) => (
                  <tr
                    key={app}
                    className={
                      idx < PRICING_APPS.length - 1
                        ? "border-b border-border/30"
                        : ""
                    }
                  >
                    <td className="px-3 py-1.5 font-medium">
                      {t(`apps.${app}`)}
                    </td>
                    <td className="px-3 py-1.5">
                      <Select
                        value={appConfigs[app].source}
                        onValueChange={(value) =>
                          setAppConfigs((prev) => ({
                            ...prev,
                            [app]: {
                              ...prev[app],
                              source: value as PricingModelSource,
                            },
                          }))
                        }
                        disabled={isSaving}
                      >
                        <SelectTrigger
                          aria-label={`${t(`apps.${app}`)} · ${t("settings.globalProxy.pricingModelSourceLabel")}`}
                          className="w-40"
                        >
                          <SelectValue />
                        </SelectTrigger>
                        <SelectContent>
                          <SelectItem value="response">
                            {t(
                              "settings.globalProxy.pricingModelSourceResponse",
                            )}
                          </SelectItem>
                          <SelectItem value="request">
                            {t(
                              "settings.globalProxy.pricingModelSourceRequest",
                            )}
                          </SelectItem>
                        </SelectContent>
                      </Select>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </div>

      {/* 分隔线 */}
      <div className="border-t border-border/50" />

      {/* 模型定价配置 */}
      <div className="space-y-4">
        <ModelsDevAutoSyncPanel onSourceSavingChange={setIsSwitchingSource} />

        <div className="flex flex-wrap items-center gap-2">
          <h4 className="text-sm font-medium text-muted-foreground">
            {t("usage.modelPricingDesc")} {t("usage.perMillion")}
          </h4>
          <div className="flex-1" />
          <SearchField
            value={query}
            onValueChange={setQuery}
            clearLabel={t("common.clear")}
            placeholder={t("usage.pricing.searchPlaceholder")}
            aria-label={t("usage.pricing.searchPlaceholder")}
            autoComplete="off"
            containerClassName="w-full sm:w-56"
            className="h-8"
            onKeyDown={(event) => {
              if (event.key !== "Enter") return;
              // WebKit 输入法回车确认候选词时 isComposing 已是 false，只剩 keyCode 229 可辨认
              if (
                event.nativeEvent.isComposing ||
                event.nativeEvent.keyCode === 229
              )
                return;
              event.preventDefault();
              if (!trimmedQuery) return;
              // 编辑页不接管焦点：先让搜索框失焦，免得后续按键还落在被挡住的搜索框上
              event.currentTarget.blur();
              if (filteredRows.length > 0) handleEdit(filteredRows[0]);
              else handleAddNew(trimmedQuery);
            }}
          />
          <Button
            onClick={(e) => {
              e.stopPropagation();
              handleAddNew();
            }}
            size="sm"
          >
            <Plus className="mr-1 h-4 w-4" />
            {t("common.add")}
          </Button>
        </div>

        <div className="space-y-4">
          {!pricing || pricing.length === 0 ? (
            <Alert>
              <AlertDescription>{t("usage.noPricingData")}</AlertDescription>
            </Alert>
          ) : filteredRows.length === 0 ? (
            <div className="flex flex-col items-center gap-2 rounded-md bg-card/60 px-4 py-8 text-sm text-muted-foreground shadow-sm">
              <span>
                {t("usage.pricing.noSearchMatch", { query: trimmedQuery })}
              </span>
              <Button
                type="button"
                variant="outline"
                size="sm"
                onClick={() => handleAddNew(trimmedQuery)}
              >
                <Plus className="mr-1 h-4 w-4" />
                {t("usage.pricing.addForQuery", { query: trimmedQuery })}
              </Button>
            </div>
          ) : (
            <div className="rounded-md bg-card/60 shadow-sm">
              <Table>
                <TableHeader>
                  <TableRow>
                    <TableHead>{t("usage.model")}</TableHead>
                    <TableHead>{t("usage.displayName")}</TableHead>
                    <TableHead>{t("usage.inputCost")}</TableHead>
                    <TableHead>{t("usage.outputCost")}</TableHead>
                    <TableHead>{t("usage.cacheReadCost")}</TableHead>
                    <TableHead>{t("usage.cacheWriteCost")}</TableHead>
                    <TableHead className="text-right">
                      {t("common.actions")}
                    </TableHead>
                  </TableRow>
                </TableHeader>
                <TableBody>
                  {pagination.pageRows.map((model) => (
                    <TableRow key={model.modelId}>
                      <TableCell className="font-mono text-sm">
                        {model.modelId}
                      </TableCell>
                      <TableCell>{model.displayName}</TableCell>
                      <TableCell className="font-mono text-sm">
                        ${model.inputCostPerMillion}
                      </TableCell>
                      <TableCell className="font-mono text-sm">
                        ${model.outputCostPerMillion}
                      </TableCell>
                      <TableCell className="font-mono text-sm">
                        ${model.cacheReadCostPerMillion}
                      </TableCell>
                      <TableCell className="font-mono text-sm">
                        ${model.cacheCreationCostPerMillion}
                      </TableCell>
                      <TableCell className="text-right">
                        <div className="flex justify-end gap-1">
                          <Button
                            variant="ghost"
                            size="icon"
                            onClick={() => handleEdit(model)}
                            title={t("common.edit")}
                          >
                            <Pencil className="h-4 w-4" />
                          </Button>
                          <Button
                            variant="ghost"
                            size="icon"
                            onClick={() => setDeleteConfirm(model.modelId)}
                            title={t("common.delete")}
                            className="text-destructive hover:text-destructive"
                          >
                            <Trash2 className="h-4 w-4" />
                          </Button>
                        </div>
                      </TableCell>
                    </TableRow>
                  ))}
                </TableBody>
              </Table>
              <TablePagination
                {...pagination}
                onPageChange={pagination.setPage}
              />
            </div>
          )}
        </div>
      </div>

      {editingModel && (
        <PricingEditModal
          open={!!editingModel}
          model={editingModel}
          isNew={isAddingNew}
          source={catalogSource}
          onClose={() => {
            setEditingModel(null);
            setIsAddingNew(false);
          }}
        />
      )}

      <Dialog
        open={!!deleteConfirm}
        onOpenChange={() => setDeleteConfirm(null)}
      >
        <DialogContent>
          <DialogHeader>
            <DialogTitle>{t("usage.deleteConfirmTitle")}</DialogTitle>
            <DialogDescription>
              {t("usage.deleteConfirmDesc")}
            </DialogDescription>
          </DialogHeader>
          <DialogFooter>
            <Button variant="outline" onClick={() => setDeleteConfirm(null)}>
              {t("common.cancel")}
            </Button>
            <Button
              variant="destructive"
              onClick={() => deleteConfirm && handleDelete(deleteConfirm)}
              disabled={deleteMutation.isPending}
            >
              {deleteMutation.isPending
                ? t("common.deleting")
                : t("common.delete")}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  );
}
