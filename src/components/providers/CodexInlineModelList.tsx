import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent,
} from "react";
import { useQueryClient } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import {
  closestCenter,
  DndContext,
  KeyboardSensor,
  PointerSensor,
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
import {
  AlertCircle,
  Check,
  ChevronDown,
  GripVertical,
  Loader2,
  Plus,
  Trash2,
} from "lucide-react";
import { toast } from "@/lib/toast";
import { cn } from "@/lib/utils";
import type { CodexCatalogModel, CodexToolMode, Provider } from "@/types";
import { providersApi, type AppId } from "@/lib/api";
import { extractErrorMessage } from "@/utils/errorUtils";
import {
  extractCodexBaseUrl,
  extractCodexExperimentalBearerToken,
  extractCodexModelName,
  setCodexModelName,
  setCodexWireApi,
} from "@/utils/codexConfigUtils";
import { Button } from "@/components/ui/button";
import { HoverTip } from "@/components/ui/hover-tip";
import { Input } from "@/components/ui/input";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import {
  FetchedModelPicker,
  type FetchedModelSelection,
} from "@/components/providers/forms/FetchedModelPicker";
import {
  fetchModelsForConfig,
  modelFetchRequestHeaders,
  showFetchModelsError,
  type FetchedModel,
} from "@/lib/api/model-fetch";
import { codexPresetModelSources } from "@/config/presetModelMetadata";
import { resolveModelMetadata } from "@/lib/modelMetadata";
import { modelsDevQueryOptions } from "@/lib/modelsDev";
import { useModelMetadataFill } from "@/hooks/useModelMetadataFill";
import {
  fillCodexCatalogModel,
  metadataFilledAnything,
} from "@/components/providers/forms/modelMetadataFill";
import {
  REASONING_LEVELS as CODEX_REASONING_LEVELS,
  ReasoningLevelsPicker,
  formatReasoningLevelsLabel,
} from "@/components/providers/forms/shared/ReasoningLevelsPicker";
import { GptContextWindowHint } from "@/components/providers/forms/shared";
import { normalizeCodexCatalogModelsForSave } from "@/components/providers/forms/ProviderForm";
import {
  mapCodexCatalogModelForForm,
  migrateLegacyOfficialSpeedTiers,
} from "@/components/providers/forms/hooks/useCodexConfigState";
import { reorderCatalogRows } from "@/components/providers/forms/CodexFormFields";

interface CodexInlineModelListProps {
  provider?: Provider;
  appId: AppId;
  providerLabel?: string;
}

type CatalogRow = CodexCatalogModel & {
  rowId: string;
  isNew?: boolean;
};

const TIER_DEFAULT = "__default__";
const JIMU_DEFAULT_CODEX_BASE_URL = "https://api.jimu88.com/v1";
const verticalOnly: Modifier[] = [({ transform }) => ({ ...transform, x: 0 })];

function isPlainObject(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function createCatalogRow(
  seed?: Partial<CodexCatalogModel>,
  options?: { isNew?: boolean },
): CatalogRow {
  return {
    rowId: crypto.randomUUID(),
    model: seed?.model ?? "",
    displayName: seed?.displayName ?? "",
    contextWindow: seed?.contextWindow ?? "",
    ...(typeof seed?.fast === "boolean" ? { fast: seed.fast } : {}),
    ...(typeof seed?.lite === "boolean" ? { lite: seed.lite } : {}),
    ...(seed?.toolMode ? { toolMode: seed.toolMode } : {}),
    ...(seed?.supportsParallelToolCalls !== undefined
      ? { supportsParallelToolCalls: seed.supportsParallelToolCalls }
      : {}),
    ...(seed?.inputModalities ? { inputModalities: seed.inputModalities } : {}),
    ...(seed?.baseInstructions
      ? { baseInstructions: seed.baseInstructions }
      : {}),
    ...(seed?.reasoningLevels && seed.reasoningLevels.length > 0
      ? { reasoningLevels: seed.reasoningLevels }
      : {}),
    ...(seed?.defaultReasoningLevel
      ? { defaultReasoningLevel: seed.defaultReasoningLevel }
      : {}),
    ...(options?.isNew ? { isNew: true } : {}),
  };
}

function withCatalogRowModel(row: CatalogRow, model: string): CatalogRow {
  if (model.trim() === row.model.trim()) {
    return { ...row, model };
  }
  const { inputModalities: _previousModel, ...rest } = row;
  return { ...rest, model };
}

function withDefaultModelFirst<T extends CodexCatalogModel>(
  models: T[],
  defaultModel: string,
): T[] {
  const target = defaultModel.trim();
  const index = target
    ? models.findIndex((item) => item.model.trim() === target)
    : -1;
  if (index <= 0) return models;
  return [models[index], ...models.filter((_, i) => i !== index)];
}

function syncRowsPreservingIds(
  incoming: CodexCatalogModel[],
  current: CatalogRow[],
): CatalogRow[] {
  const idByModel = new Map<string, string>();
  for (const row of current) {
    const key = row.model.trim();
    if (key && !idByModel.has(key)) {
      idByModel.set(key, row.rowId);
    }
  }
  return incoming.map((item) => {
    const row = createCatalogRow(item);
    const existingId = idByModel.get(item.model.trim());
    return existingId ? { ...row, rowId: existingId } : row;
  });
}

function catalogRowsMatchModels(
  rows: CodexCatalogModel[],
  models: CodexCatalogModel[],
): boolean {
  if (rows.length !== models.length) return false;
  return rows.every((row, i) => {
    const incoming = models[i];
    return (
      row.model === (incoming.model ?? "") &&
      (row.displayName ?? "") === (incoming.displayName ?? "") &&
      String(row.contextWindow ?? "") ===
        String(incoming.contextWindow ?? "") &&
      (row.fast ?? null) === (incoming.fast ?? null) &&
      (row.lite ?? null) === (incoming.lite ?? null) &&
      (row.toolMode ?? null) === (incoming.toolMode ?? null) &&
      (row.supportsParallelToolCalls ?? null) ===
        (incoming.supportsParallelToolCalls ?? null) &&
      (row.baseInstructions ?? "") === (incoming.baseInstructions ?? "") &&
      JSON.stringify(row.inputModalities ?? []) ===
        JSON.stringify(incoming.inputModalities ?? []) &&
      JSON.stringify(row.reasoningLevels ?? []) ===
        JSON.stringify(incoming.reasoningLevels ?? []) &&
      (row.defaultReasoningLevel ?? "") ===
        (incoming.defaultReasoningLevel ?? "")
    );
  });
}

function formatContextCompact(value?: string | number): string {
  const raw = String(value ?? "").replace(/[^\d]/g, "");
  if (!raw) return "—";
  const tokens = Number.parseInt(raw, 10);
  if (!Number.isFinite(tokens) || tokens <= 0) return "—";
  const base = tokens % 1024 === 0 ? 1024 : 1000;
  if (tokens >= base * base) {
    return `${Number((tokens / (base * base)).toPrecision(3))}M`;
  }
  if (tokens >= base) {
    return `${Number((tokens / base).toPrecision(3))}K`;
  }
  return String(tokens);
}

function extractProviderModelState(provider?: Provider) {
  const settingsConfig = isPlainObject(provider?.settingsConfig)
    ? provider.settingsConfig
    : {};
  const configText =
    typeof settingsConfig.config === "string" ? settingsConfig.config : "";
  const authObj = isPlainObject(settingsConfig.auth) ? settingsConfig.auth : {};
  const rawApiKey =
    typeof authObj.OPENAI_API_KEY === "string" && authObj.OPENAI_API_KEY.trim()
      ? authObj.OPENAI_API_KEY.trim()
      : extractCodexExperimentalBearerToken(configText) || "";
  const rawBaseUrl =
    extractCodexBaseUrl(configText) ||
    (provider?.websiteUrl?.includes("jimu88.com")
      ? JIMU_DEFAULT_CODEX_BASE_URL
      : "");
  const defaultModel = extractCodexModelName(configText) || "";
  const modelCatalog = isPlainObject(settingsConfig.modelCatalog)
    ? settingsConfig.modelCatalog
    : undefined;
  const rawCatalogModels = Array.isArray(modelCatalog?.models)
    ? modelCatalog.models
    : [];
  const parsedModels = migrateLegacyOfficialSpeedTiers(
    rawCatalogModels
      .map(mapCodexCatalogModelForForm)
      .filter((item) => item.model.trim()),
    modelCatalog?.officialSpeedTiers === true,
  );
  const orderedModels = withDefaultModelFirst(parsedModels, defaultModel);
  const autoReviewModel =
    typeof modelCatalog?.autoReviewModel === "string"
      ? modelCatalog.autoReviewModel.trim()
      : "";
  const headerOverrides = provider?.meta?.localProxyRequestOverrides?.headers;
  const requestHeaders =
    headerOverrides && isPlainObject(headerOverrides)
      ? modelFetchRequestHeaders(JSON.stringify(headerOverrides))
      : undefined;

  return {
    configText,
    apiKey: rawApiKey,
    baseUrl: rawBaseUrl,
    defaultModel,
    models: orderedModels,
    autoReviewModel,
    isFullUrl: provider?.meta?.isFullUrl ?? false,
    customUserAgent: provider?.meta?.customUserAgent ?? "",
    requestHeaders,
  };
}

function summarizeFlags(row: CatalogRow): string[] {
  const flags: string[] = [];
  if (row.fast === true) flags.push("Fast 开");
  else if (row.fast === false) flags.push("Fast 关");
  if (row.lite === true) flags.push("Lite 开");
  else if (row.lite === false) flags.push("Lite 关");
  if (row.toolMode === "code_mode_only") flags.push("Code Mode");
  else if (row.toolMode === "direct") flags.push("直接调用");
  return flags;
}

interface SortableModelTableRowProps {
  row: CatalogRow;
  isFirst: boolean;
  canDrag: boolean;
  isExpanded: boolean;
  isSaving: boolean;
  validationError: string | null;
  isDirty: boolean;
  onToggleExpand: () => void;
  onDelete: () => void;
  onUpdate: (patch: Partial<CodexCatalogModel>) => void;
  onModelBlur: (modelId: string) => void;
  onSave: () => void;
  onDiscard: () => void;
}

function SortableModelTableRow({
  row,
  isFirst,
  canDrag,
  isExpanded,
  isSaving,
  validationError,
  isDirty,
  onToggleExpand,
  onDelete,
  onUpdate,
  onModelBlur,
  onSave,
  onDiscard,
}: SortableModelTableRowProps) {
  const {
    setNodeRef,
    setActivatorNodeRef,
    attributes,
    listeners,
    transform,
    transition,
    isDragging,
  } = useSortable({ id: row.rowId, disabled: !canDrag });

  const displayName = row.displayName?.trim() || row.model.trim() || "未命名模型";
  const modelText = row.model.trim() || "未填写模型 ID";
  const contextLabel = formatContextCompact(row.contextWindow);
  const levels = row.reasoningLevels ?? [];
  const formattedThinking =
    levels.length > 0 ? formatReasoningLevelsLabel(levels) : "";
  const thinkingParts = formattedThinking
    ? formattedThinking
        .split(",")
        .map((part) => part.trim())
        .filter(Boolean)
    : [];
  const flags = summarizeFlags(row);

  const handleInputKeyDown = (e: KeyboardEvent<HTMLInputElement>) => {
    if (e.key === "Enter" && !isSaving) {
      e.preventDefault();
      onSave();
    }
  };

  return (
    <div
      ref={setNodeRef}
      style={{
        transform: CSS.Translate.toString(transform),
        transition,
        position: "relative",
        zIndex: isDragging ? 20 : undefined,
      }}
      className={cn(
        !isFirst && "border-t border-border/70",
        isExpanded && "bg-muted/35",
        isDragging && "bg-surface shadow-v7-md",
      )}
    >
      <div className="grid grid-cols-[28px_minmax(0,1.2fr)_minmax(0,1.2fr)_96px_minmax(0,1.3fr)_112px_76px] items-center gap-3 px-4 py-3">
        <HoverTip content={canDrag ? "拖拽排序（首行为默认模型）" : undefined}>
          <button
            ref={setActivatorNodeRef}
            type="button"
            disabled={!canDrag}
            aria-label="拖拽排序"
            className="flex h-7 w-7 cursor-grab items-center justify-center rounded-md text-fg-3 transition-colors hover:bg-subtle hover:text-fg-1 active:cursor-grabbing disabled:cursor-default disabled:opacity-35"
            {...attributes}
            {...listeners}
          >
            <GripVertical className="h-4 w-4" />
          </button>
        </HoverTip>

        <div className="flex min-w-0 items-center gap-1.5">
          <span
            className={cn(
              "truncate text-[14px] font-semibold",
              row.displayName?.trim() || row.model.trim()
                ? "text-fg-1"
                : "text-fg-3",
            )}
            title={displayName}
          >
            {displayName}
          </span>
          {row.isNew && (
            <span className="shrink-0 rounded bg-warning-soft px-1.5 py-0.5 text-[11px] font-medium text-warning-text">
              待保存
            </span>
          )}
        </div>

        <span
          className={cn(
            "truncate font-mono text-[13px]",
            row.model.trim() ? "text-fg-2" : "text-fg-3",
          )}
          title={modelText}
        >
          {modelText}
        </span>

        <span className="font-mono text-[13px] tabular-nums text-fg-2">
          {contextLabel}
        </span>

        <div className="flex flex-wrap items-center gap-1.5">
          {thinkingParts.length > 0 ? (
            thinkingParts.map((part) =>
              part === "none" ? (
                <span
                  key={part}
                  className="rounded-[6px] border border-border px-[7px] py-[1px] text-[12px] text-fg-2"
                >
                  none
                </span>
              ) : (
                <span
                  key={part}
                  className="rounded-[6px] bg-subtle px-2 py-[2px] text-[12px] font-medium text-fg-1"
                >
                  {part}
                </span>
              ),
            )
          ) : (
            <span className="text-[12px] text-fg-3">默认</span>
          )}
        </div>

        <div className="min-w-0">
          {flags.length === 0 ? (
            <span className="text-[12px] text-fg-3">全部默认</span>
          ) : (
            <span
              className="block truncate text-[12px] font-medium text-fg-2"
              title={flags.join(" · ")}
            >
              {flags.join(" · ")}
            </span>
          )}
        </div>

        <div className="flex items-center justify-end gap-0.5">
          <HoverTip content={isExpanded ? "收起编辑" : "展开编辑"}>
            <button
              type="button"
              aria-label={isExpanded ? "收起编辑" : "展开编辑"}
              aria-expanded={isExpanded}
              onClick={onToggleExpand}
              className="flex h-8 w-8 items-center justify-center rounded-[8px] text-fg-2 transition-colors hover:bg-subtle hover:text-fg-1"
            >
              <ChevronDown
                className={cn(
                  "h-4 w-4 transition-transform duration-150",
                  isExpanded && "rotate-180",
                )}
              />
            </button>
          </HoverTip>
          <HoverTip content="删除模型">
            <button
              type="button"
              aria-label="删除模型"
              disabled={isSaving}
              onClick={onDelete}
              className="flex h-8 w-8 items-center justify-center rounded-[8px] text-fg-3 transition-colors hover:bg-subtle hover:text-danger-text disabled:opacity-45"
            >
              <Trash2 className="h-[15px] w-[15px]" />
            </button>
          </HoverTip>
        </div>
      </div>

      {isExpanded && (
        <div className="pb-[18px] pe-4 ps-[56px] pt-1">
          <div className="grid grid-cols-1 gap-x-4 gap-y-3 sm:grid-cols-2 lg:grid-cols-4">
            <label className="flex flex-col gap-1.5 text-[12px] text-fg-2">
              <span>菜单显示名</span>
              <Input
                value={row.displayName ?? ""}
                onChange={(e) => onUpdate({ displayName: e.target.value })}
                onKeyDown={handleInputKeyDown}
                placeholder="例如: gpt-5.4"
                className="h-9 rounded-[9px] border-border bg-surface text-[14px] text-fg-1"
              />
            </label>

            <label className="flex flex-col gap-1.5 text-[12px] text-fg-2">
              <span>实际请求模型</span>
              <Input
                value={row.model}
                onChange={(e) => onUpdate({ model: e.target.value })}
                onBlur={(e) => onModelBlur(e.target.value)}
                onKeyDown={handleInputKeyDown}
                placeholder="例如: gpt-5.4"
                className="h-9 rounded-[9px] border-border bg-surface font-mono text-[13px] text-fg-1"
              />
            </label>

            <label className="flex flex-col gap-1.5 text-[12px] text-fg-2">
              <span>上下文窗口</span>
              <Input
                type="number"
                min={1}
                inputMode="numeric"
                value={row.contextWindow ?? ""}
                onChange={(e) =>
                  onUpdate({
                    contextWindow: e.target.value.replace(/[^\d]/g, ""),
                  })
                }
                onKeyDown={handleInputKeyDown}
                placeholder="例如: 272000"
                className="h-9 rounded-[9px] border-border bg-surface font-mono text-[13px] tabular-nums text-fg-1"
              />
            </label>

            <div className="flex flex-col gap-1.5 text-[12px] text-fg-2">
              <span>思考等级</span>
              <div className="[&>button]:h-9 [&>button]:rounded-[9px] [&>button]:bg-surface">
                <ReasoningLevelsPicker
                  levels={row.reasoningLevels}
                  defaultLevel={row.defaultReasoningLevel}
                  ariaLabel="思考等级"
                  onLevelsChange={(nextLevels) =>
                    onUpdate({ reasoningLevels: nextLevels })
                  }
                  onDefaultLevelChange={(level) =>
                    onUpdate({ defaultReasoningLevel: level })
                  }
                />
              </div>
            </div>

            <div className="flex flex-col gap-1.5 text-[12px] text-fg-2">
              <span>Fast</span>
              <Select
                value={row.fast === undefined ? TIER_DEFAULT : String(row.fast)}
                onValueChange={(val) =>
                  onUpdate({
                    fast: val === TIER_DEFAULT ? undefined : val === "true",
                  })
                }
              >
                <SelectTrigger
                  aria-label="Fast"
                  className="h-9 rounded-[9px] border-border bg-surface text-[13px] text-fg-1"
                >
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  <SelectItem value={TIER_DEFAULT}>默认（关）</SelectItem>
                  <SelectItem value="true">开启</SelectItem>
                  <SelectItem value="false">关闭</SelectItem>
                </SelectContent>
              </Select>
            </div>

            <div className="flex flex-col gap-1.5 text-[12px] text-fg-2">
              <span>Lite</span>
              <Select
                value={row.lite === undefined ? TIER_DEFAULT : String(row.lite)}
                onValueChange={(val) =>
                  onUpdate({
                    lite: val === TIER_DEFAULT ? undefined : val === "true",
                  })
                }
              >
                <SelectTrigger
                  aria-label="Lite"
                  className="h-9 rounded-[9px] border-border bg-surface text-[13px] text-fg-1"
                >
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  <SelectItem value={TIER_DEFAULT}>默认（关）</SelectItem>
                  <SelectItem value="true">开启</SelectItem>
                  <SelectItem value="false">关闭</SelectItem>
                </SelectContent>
              </Select>
            </div>

            <div className="flex flex-col gap-1.5 text-[12px] text-fg-2">
              <span>工具模式</span>
              <Select
                value={row.toolMode ?? TIER_DEFAULT}
                onValueChange={(val) =>
                  onUpdate({
                    toolMode:
                      val === TIER_DEFAULT ? undefined : (val as CodexToolMode),
                  })
                }
              >
                <SelectTrigger
                  aria-label="工具模式"
                  className="h-9 rounded-[9px] border-border bg-surface text-[13px] text-fg-1"
                >
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  <SelectItem value={TIER_DEFAULT}>默认</SelectItem>
                  <SelectItem value="direct">直接调用</SelectItem>
                  <SelectItem value="code_mode_only">Code Mode</SelectItem>
                </SelectContent>
              </Select>
            </div>
          </div>

          <GptContextWindowHint
            modelId={row.model}
            contextWindow={row.contextWindow}
            className="mt-2.5"
          />

          {(isDirty || validationError) && (
            <div className="mt-3.5 flex flex-wrap items-center justify-between gap-3 border-t border-border/60 pt-3">
              <div className="text-[12px] text-danger-text">
                {validationError || (
                  <span className="text-fg-3">
                    当前行改动尚未写入本地配置文件
                  </span>
                )}
              </div>
              <div className="flex items-center gap-2">
                <Button
                  type="button"
                  variant="ghost"
                  size="compact"
                  disabled={isSaving}
                  onClick={onDiscard}
                >
                  放弃
                </Button>
                <Button
                  type="button"
                  size="compact"
                  disabled={isSaving}
                  onClick={onSave}
                  className="rounded-[9px] bg-inverse px-3.5 text-inverse-fg hover:bg-inverse-hover"
                >
                  {isSaving ? (
                    <Loader2 className="h-3.5 w-3.5 animate-spin" />
                  ) : (
                    <Check className="h-3.5 w-3.5" />
                  )}
                  保存修改
                </Button>
              </div>
            </div>
          )}
        </div>
      )}
    </div>
  );
}

export function CodexInlineModelList({
  provider,
  appId,
  providerLabel = "JiMu-API",
}: CodexInlineModelListProps) {
  const { t } = useTranslation();
  const queryClient = useQueryClient();

  const parsed = useMemo(() => extractProviderModelState(provider), [provider]);

  const [rows, setRows] = useState<CatalogRow[]>(() =>
    parsed.models.map((item) => createCatalogRow(item)),
  );
  const rowsRef = useRef(rows);
  rowsRef.current = rows;

  const [expandedRowId, setExpandedRowId] = useState<string | null>(null);
  const [fetchedModels, setFetchedModels] = useState<FetchedModel[]>([]);
  const [isFetchingModels, setIsFetchingModels] = useState(false);
  const [isSaving, setIsSaving] = useState(false);
  const [validationError, setValidationError] = useState<string | null>(null);

  const fetchSeqRef = useRef(0);
  const lastProviderIdRef = useRef<string | undefined>(provider?.id);
  const lastSyncedModelsRef = useRef<CodexCatalogModel[]>(parsed.models);

  // 本地行与当前已持久化模型的比对（含未填写完整的新增草稿行）
  const isDirty = useMemo(() => {
    if (rows.some((r) => r.isNew || !r.model.trim())) {
      return true;
    }
    return !catalogRowsMatchModels(rows, parsed.models);
  }, [rows, parsed.models]);

  // 上游 provider 切换或重新加载时，在无本地未保存编辑时同步（并清空过期模型拉取结果）
  useEffect(() => {
    fetchSeqRef.current += 1;
    setFetchedModels((prev) => (prev.length === 0 ? prev : []));
  }, [
    provider?.id,
    parsed.baseUrl,
    parsed.apiKey,
    parsed.isFullUrl,
    parsed.customUserAgent,
  ]);

  useEffect(() => {
    const providerChanged = lastProviderIdRef.current !== provider?.id;
    lastProviderIdRef.current = provider?.id;

    if (providerChanged) {
      lastSyncedModelsRef.current = parsed.models;
      const next = parsed.models.map((item) => createCatalogRow(item));
      rowsRef.current = next;
      setRows(next);
      setExpandedRowId(null);
      setValidationError(null);
      return;
    }

    if (catalogRowsMatchModels(parsed.models, lastSyncedModelsRef.current)) {
      return;
    }

    lastSyncedModelsRef.current = parsed.models;
    setRows((current) => {
      if (current.some((r) => r.isNew)) return current;
      if (catalogRowsMatchModels(current, parsed.models)) return current;
      const next = syncRowsPreservingIds(parsed.models, current);
      rowsRef.current = next;
      return next;
    });
  }, [provider?.id, parsed.models]);

  const fillModelMetadata = useModelMetadataFill({
    baseUrl: parsed.baseUrl,
    presets: codexPresetModelSources,
    prefetch: fetchedModels.length > 0,
  });

  const persistRows = useCallback(
    async (
      targetRows: CatalogRow[],
      options?: { successMessage?: string },
    ): Promise<boolean> => {
      if (!provider) return false;
      const hasBlankRow = targetRows.some((row) => !row.model.trim());
      if (hasBlankRow) {
        const blankRow = targetRows.find((row) => !row.model.trim());
        if (blankRow) {
          setExpandedRowId(blankRow.rowId);
        }
        setValidationError("请填写实际请求模型名称，或删除空白行");
        return false;
      }

      setValidationError(null);
      const normalizedModels = normalizeCodexCatalogModelsForSave(targetRows);
      const prevSettings = isPlainObject(provider.settingsConfig)
        ? { ...provider.settingsConfig }
        : {};
      const existingConfig =
        typeof prevSettings.config === "string" ? prevSettings.config : "";

      let nextConfig = existingConfig.trim()
        ? setCodexWireApi(existingConfig, "responses")
        : existingConfig;

      if (normalizedModels.length > 0) {
        nextConfig = setCodexModelName(nextConfig, normalizedModels[0].model);
        const nextCatalog: {
          models: CodexCatalogModel[];
          autoReviewModel?: string;
        } = {
          models: normalizedModels,
        };
        if (
          parsed.autoReviewModel &&
          normalizedModels.some((item) => item.model === parsed.autoReviewModel)
        ) {
          nextCatalog.autoReviewModel = parsed.autoReviewModel;
        }
        prevSettings.modelCatalog = nextCatalog;
      } else {
        delete prevSettings.modelCatalog;
      }
      prevSettings.config = nextConfig;

      setIsSaving(true);
      try {
        await providersApi.update(
          {
            ...provider,
            settingsConfig: prevSettings,
          },
          appId,
        );
        const savedRows = syncRowsPreservingIds(normalizedModels, targetRows);
        lastSyncedModelsRef.current = normalizedModels;
        rowsRef.current = savedRows;
        setRows(savedRows);
        setExpandedRowId((prev) =>
          prev && !savedRows.some((r) => r.rowId === prev) ? null : prev,
        );
        await Promise.all([
          queryClient.invalidateQueries({ queryKey: ["providers", appId] }),
          providersApi.updateTrayMenu().catch(() => {}),
        ]);
        toast.success(
          options?.successMessage ?? "模型列表已保存，重启 Codex 后生效",
          { closeButton: true },
        );
        return true;
      } catch (err) {
        toast.error(extractErrorMessage(err) || "保存模型列表失败");
        return false;
      } finally {
        setIsSaving(false);
      }
    },
    [appId, parsed.autoReviewModel, provider, queryClient],
  );

  const handleFetchModels = useCallback(() => {
    if (!provider || !parsed.baseUrl || !parsed.apiKey) {
      showFetchModelsError(null, t, {
        hasApiKey: !!parsed.apiKey,
        hasBaseUrl: !!parsed.baseUrl,
      });
      return;
    }

    const seq = ++fetchSeqRef.current;
    setIsFetchingModels(true);
    fetchModelsForConfig(
      parsed.baseUrl,
      parsed.apiKey,
      parsed.isFullUrl,
      undefined,
      parsed.customUserAgent || undefined,
      {
        requestHeaders: parsed.requestHeaders,
      },
    )
      .then((models) => {
        if (seq !== fetchSeqRef.current) return;
        setFetchedModels(models);
        if (models.length === 0) {
          toast.info(t("providerForm.fetchModelsEmpty"));
        }
      })
      .catch((err) => {
        if (seq !== fetchSeqRef.current) return;
        console.warn("[CodexInlineModelList] Failed to fetch models:", err);
        showFetchModelsError(err, t);
      })
      .finally(() => {
        if (seq === fetchSeqRef.current) {
          setIsFetchingModels(false);
        }
      });
  }, [parsed, provider, t]);

  const handleApplyFetchedSelection = useCallback(
    async ({ add, remove }: FetchedModelSelection) => {
      const removed = new Set(remove);
      const current = rowsRef.current.filter((r) => !r.isNew || r.model.trim());
      const kept = current.filter((row) => !removed.has(row.model.trim()));
      const existingIds = new Set(kept.map((row) => row.model.trim()));

      let modelsDev = queryClient.getQueryData(modelsDevQueryOptions.queryKey);
      if (!modelsDev && add.length > 0) {
        modelsDev = await queryClient
          .fetchQuery(modelsDevQueryOptions)
          .catch(() => undefined);
      }

      const presetSources = codexPresetModelSources();
      const additions = add
        .filter((id) => !existingIds.has(id))
        .map((id) => {
          const baseRow = createCatalogRow({ model: id, displayName: id });
          const metadata = resolveModelMetadata(id, {
            baseUrl: parsed.baseUrl,
            presets: presetSources,
            modelsDev,
          });
          return metadata
            ? fillCodexCatalogModel(baseRow, metadata, CODEX_REASONING_LEVELS)
            : baseRow;
        });

      const nextRows = [...kept, ...additions];
      rowsRef.current = nextRows;
      setRows(nextRows);
      await persistRows(nextRows);
    },
    [parsed.baseUrl, persistRows, queryClient],
  );

  const handleAddManualRow = useCallback(() => {
    if (!provider) return;
    setValidationError(null);
    const created = createCatalogRow(
      { model: "", displayName: "" },
      { isNew: true },
    );
    const nextRows = [...rowsRef.current, created];
    rowsRef.current = nextRows;
    setRows(nextRows);
    setExpandedRowId(created.rowId);
  }, [provider]);

  const handleUpdateRow = useCallback(
    (rowId: string, patch: Partial<CodexCatalogModel>) => {
      setValidationError(null);
      setRows((current) => {
        const next = current.map((row) =>
          row.rowId === rowId
            ? {
                ...(patch.model === undefined
                  ? row
                  : withCatalogRowModel(row, patch.model)),
                ...patch,
              }
            : row,
        );
        rowsRef.current = next;
        return next;
      });
    },
    [],
  );

  const handleModelBlur = useCallback(
    (rowId: string, rawModel: string) => {
      const modelId = rawModel.trim();
      if (!modelId) return;
      fillModelMetadata(
        modelId,
        (metadata) => {
          const currentRows = rowsRef.current;
          const target = currentRows.find((r) => r.rowId === rowId);
          if (target?.model.trim() !== modelId) return false;
          const filled = fillCodexCatalogModel(
            target,
            metadata,
            CODEX_REASONING_LEVELS,
          );
          if (!metadataFilledAnything(target, filled)) return false;
          const next = currentRows.map((r) => (r.rowId === rowId ? filled : r));
          rowsRef.current = next;
          setRows(next);
          return true;
        },
        { silent: true },
      );
    },
    [fillModelMetadata],
  );

  const handleDeleteRow = useCallback(
    async (rowId: string) => {
      const current = rowsRef.current;
      const target = current.find((r) => r.rowId === rowId);
      if (!target) return;
      const hadPendingEditsBeforeDelete = current.some(
        (r) => r.rowId !== rowId && (r.isNew || !r.model.trim()),
      );
      const remaining = current.filter((r) => r.rowId !== rowId);
      rowsRef.current = remaining;
      setRows(remaining);
      if (expandedRowId === rowId) {
        setExpandedRowId(null);
      }
      setValidationError(null);

      // 删除未保存的空白草稿且剩余行与已保存数据一致时，无需写库
      if (
        (target.isNew || !target.model.trim()) &&
        !hadPendingEditsBeforeDelete &&
        catalogRowsMatchModels(remaining, parsed.models)
      ) {
        return;
      }

      const remainingMatchSaved = catalogRowsMatchModels(
        remaining,
        parsed.models,
      );
      if (!remainingMatchSaved && !remaining.some((r) => r.isNew || !r.model.trim())) {
        await persistRows(remaining, { successMessage: "已删除模型，重启 Codex 后生效" });
      }
    },
    [expandedRowId, parsed.models, persistRows],
  );

  const handleDiscard = useCallback(() => {
    const reset = parsed.models.map((item) => createCatalogRow(item));
    rowsRef.current = reset;
    setRows(reset);
    setExpandedRowId(null);
    setValidationError(null);
  }, [parsed.models]);

  const handleSaveChanges = useCallback(async () => {
    await persistRows(rowsRef.current);
  }, [persistRows]);

  const dragSensors = useSensors(
    useSensor(PointerSensor, { activationConstraint: { distance: 4 } }),
    useSensor(KeyboardSensor, {
      coordinateGetter: sortableKeyboardCoordinates,
    }),
  );

  const handleDragEnd = useCallback(
    async ({ active, over }: DragEndEvent) => {
      if (!over) return;
      const hadUnsavedEdits = isDirty;
      const result = reorderCatalogRows(
        rowsRef.current,
        String(active.id),
        String(over.id),
        parsed.defaultModel || null,
      );
      if (!result) return;
      rowsRef.current = result.rows;
      setRows(result.rows);
      if (!hadUnsavedEdits && !result.rows.some((r) => r.isNew || !r.model.trim())) {
        await persistRows(result.rows, {
          successMessage: "已调整模型顺序，重启 Codex 后生效",
        });
      }
    },
    [isDirty, parsed.defaultModel, persistRows],
  );

  return (
    <section aria-labelledby="codex-inline-models-title" className="flex flex-col gap-3">
      <div className="flex flex-wrap items-end justify-between gap-3">
        <div className="min-w-0 flex-1">
          <div className="flex flex-wrap items-center gap-2">
            <h2
              id="codex-inline-models-title"
              className="m-0 text-[16px] font-semibold text-fg-1"
            >
              模型列表
            </h2>
            <span className="rounded-full bg-subtle px-2 py-[1px] text-[12px] font-semibold tabular-nums text-fg-2">
              {rows.length}
            </span>
            <span className="text-[12px] text-fg-3">· {providerLabel}</span>
            {isDirty && (
              <span className="rounded-full bg-warning-soft px-2 py-[1px] text-[11px] font-medium text-warning-text">
                未保存
              </span>
            )}
          </div>
          <div className="mt-1 flex items-center gap-1.5 text-[13px] text-fg-3">
            <AlertCircle className="h-3.5 w-3.5 shrink-0 text-warning" />
            <span>修改后需要重启 Codex 才会生效</span>
          </div>
        </div>

        <div className="flex flex-wrap items-center gap-2">
          {isDirty && provider && (
            <>
              <Button
                type="button"
                variant="ghost"
                size="sm"
                disabled={isSaving}
                onClick={handleDiscard}
                className="h-9 rounded-[10px] px-3 text-[13px]"
              >
                放弃
              </Button>
              <Button
                type="button"
                size="sm"
                disabled={isSaving}
                onClick={() => void handleSaveChanges()}
                className="h-9 gap-1.5 rounded-[10px] bg-inverse px-3.5 text-[13px] font-semibold text-inverse-fg hover:bg-inverse-hover"
              >
                {isSaving ? (
                  <Loader2 className="h-3.5 w-3.5 animate-spin" />
                ) : (
                  <Check className="h-3.5 w-3.5" />
                )}
                保存修改
              </Button>
            </>
          )}

          {provider && (
            <>
              <FetchedModelPicker
                models={fetchedModels}
                configuredModelIds={rows
                  .map((r) => r.model.trim())
                  .filter(Boolean)}
                onApply={(selection) =>
                  void handleApplyFetchedSelection(selection)
                }
                onFetch={handleFetchModels}
                isFetching={isFetchingModels || isSaving}
                metadataSource={{
                  baseUrl: parsed.baseUrl,
                  presets: codexPresetModelSources,
                }}
                triggerLabel="选择模型"
                triggerClassName="h-9 gap-1.5 rounded-[10px] border-border bg-surface px-3 text-[13px] font-medium text-fg-1 hover:bg-subtle"
              />
              <Button
                type="button"
                variant="outline"
                size="sm"
                disabled={isSaving}
                onClick={handleAddManualRow}
                className="h-9 gap-1.5 rounded-[10px] border-border bg-surface px-3 text-[13px] font-medium text-fg-1 hover:bg-subtle"
              >
                <Plus className="h-3.5 w-3.5" />
                手动添加
              </Button>
            </>
          )}
        </div>
      </div>

      {!provider ? (
        <div className="rounded-[16px] border border-dashed border-border bg-surface px-6 py-7 text-center text-[13px] text-fg-2">
          登录 JiMu 账号并一键应用密钥后，即可拉取并管理 {providerLabel} 模型列表。
        </div>
      ) : rows.length === 0 ? (
        <div className="rounded-[16px] border border-dashed border-border bg-surface px-6 py-8 text-center">
          <p className="m-0 text-[14px] font-medium text-fg-1">
            暂未配置自定义模型列表
          </p>
          <p className="mt-1 text-[13px] text-fg-3">
            点击上方「选择模型」从 {providerLabel} 自动拉取可用模型，或「手动添加」指定模型与思考等级。
          </p>
        </div>
      ) : (
        <div className="overflow-hidden rounded-[16px] border border-border bg-surface">
          <div className="overflow-x-auto">
            <div className="min-w-[760px]">
              <div className="grid grid-cols-[28px_minmax(0,1.2fr)_minmax(0,1.2fr)_96px_minmax(0,1.3fr)_112px_76px] items-center gap-3 border-b border-border/70 bg-muted/45 px-4 py-2.5 text-[12px] text-fg-3">
                <span />
                <span>菜单显示名</span>
                <span>实际请求模型</span>
                <span>上下文</span>
                <span>思考等级</span>
                <span>Fast / Lite / 工具</span>
                <span />
              </div>

              <DndContext
                sensors={dragSensors}
                modifiers={verticalOnly}
                collisionDetection={closestCenter}
                onDragEnd={(event) => void handleDragEnd(event)}
              >
                <SortableContext
                  items={rows.map((row) => row.rowId)}
                  strategy={verticalListSortingStrategy}
                >
                  {rows.map((row, index) => (
                    <SortableModelTableRow
                      key={row.rowId}
                      row={row}
                      isFirst={index === 0}
                      canDrag={rows.length > 1 && !isSaving}
                      isExpanded={expandedRowId === row.rowId}
                      isSaving={isSaving}
                      validationError={
                        expandedRowId === row.rowId ? validationError : null
                      }
                      isDirty={isDirty}
                      onToggleExpand={() =>
                        setExpandedRowId((prev) =>
                          prev === row.rowId ? null : row.rowId,
                        )
                      }
                      onDelete={() => void handleDeleteRow(row.rowId)}
                      onUpdate={(patch) => handleUpdateRow(row.rowId, patch)}
                      onModelBlur={(val) => handleModelBlur(row.rowId, val)}
                      onSave={() => void handleSaveChanges()}
                      onDiscard={handleDiscard}
                    />
                  ))}
                </SortableContext>
              </DndContext>
            </div>
          </div>
        </div>
      )}
    </section>
  );
}
