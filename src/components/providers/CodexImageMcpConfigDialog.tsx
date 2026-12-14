import { useEffect, useMemo, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import {
  Check,
  Eye,
  EyeOff,
  Image as ImageIcon,
  KeyRound,
  Loader2,
  Plus,
  RefreshCw,
  Search,
  Server,
  Sparkles,
} from "lucide-react";
import { toast } from "@/lib/toast";
import {
  codexDesktopApi,
  jimuAccountApi,
  type CodexImageAuthSource,
  type CodexImageMcpConfigView,
  type JimuApiKeySummary,
  type JimuGroup,
} from "@/lib/api";
import type { FetchedModel } from "@/lib/api/model-fetch";
import { cn } from "@/lib/utils";
import { extractErrorMessage } from "@/utils/errorUtils";
import { CODEX_IMAGE_MCP_CONFIG_QUERY_KEY } from "@/components/providers/CodexDesktopControls";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";

const DEFAULT_JIMU_BASE_URL = "https://api.jimu88.com/v1";
const COMMON_IMAGE_MODELS = [
  "gpt-image-1",
  "gpt-image-1.5",
  "chatgpt-image",
  "dall-e-3",
] as const;

const IMAGE_MODEL_HINT_RE =
  /image|gpt-image|chatgpt-image|dall-e|flux|imagen|midjourney|grok.*image|seedream|kolors|recraft|ideogram|wanx/i;

function isLikelyImageModel(modelId: string): boolean {
  return IMAGE_MODEL_HINT_RE.test(modelId);
}

function pickPreferredImageGroupId(groups: JimuGroup[]): number | null {
  if (groups.length === 0) return null;
  const byName = groups.find((g) => /image|img|draw|画|图/i.test(g.name));
  if (byName) return byName.id;
  const nonOpenAi = groups.find(
    (g) => g.platform.trim().toLowerCase() !== "openai",
  );
  return nonOpenAi?.id ?? groups[0].id;
}

function formatKeyOptionLabel(key: JimuApiKeySummary): string {
  const groupText = key.groupName ? `分组: ${key.groupName}` : "默认分组";
  const platformText = key.platform ? ` · ${key.platform}` : "";
  return `${key.name} · ${groupText}${platformText} · ${key.keyMasked}`;
}

export interface CodexImageMcpConfigDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  initialConfig?: CodexImageMcpConfigView;
}

export function CodexImageMcpConfigDialog({
  open,
  onOpenChange,
  initialConfig,
}: CodexImageMcpConfigDialogProps) {
  const queryClient = useQueryClient();

  const {
    data: jimuStatus,
    isFetching: isRefreshingJimu,
  } = useQuery({
    queryKey: ["jimu-account-status"],
    queryFn: () => jimuAccountApi.getStatus(false),
    enabled: open,
    staleTime: 30_000,
    retry: false,
  });

  const allKeys = jimuStatus?.keys ?? [];
  const allGroups = jimuStatus?.groups ?? [];

  const [authSource, setAuthSource] =
    useState<CodexImageAuthSource>("follow_codex");
  const [model, setModel] = useState("chatgpt-image");
  const [selectedKeyId, setSelectedKeyId] = useState<number | null>(null);
  const [jimuBaseUrl, setJimuBaseUrl] = useState(DEFAULT_JIMU_BASE_URL);
  const [customBaseUrl, setCustomBaseUrl] = useState("");
  const [customApiKey, setCustomApiKey] = useState("");
  const [showCustomKey, setShowCustomKey] = useState(false);
  const [newKeyGroupId, setNewKeyGroupId] = useState<number | null>(null);
  const [newKeyName, setNewKeyName] = useState("JiMu_Now 生图");
  const [isCreatingKey, setIsCreatingKey] = useState(false);

  const [fetchedModels, setFetchedModels] = useState<FetchedModel[]>([]);
  const [modelSearch, setModelSearch] = useState("");
  const [isFetchingModels, setIsFetchingModels] = useState(false);
  const [isSaving, setIsSaving] = useState(false);

  useEffect(() => {
    if (!open) return;
    const cfg = initialConfig;
    setAuthSource(cfg?.authSource ?? "follow_codex");
    setModel(cfg?.model || cfg?.defaultModel || "chatgpt-image");
    setSelectedKeyId(cfg?.jimuKeyId ?? null);
    setJimuBaseUrl(
      cfg?.authSource === "jimu_key" && cfg.baseUrl
        ? cfg.baseUrl
        : DEFAULT_JIMU_BASE_URL,
    );
    setCustomBaseUrl(
      cfg?.authSource === "custom" ? (cfg.baseUrl ?? "") : "",
    );
    setCustomApiKey("");
    setShowCustomKey(false);
    setFetchedModels([]);
    setModelSearch("");
  }, [open, initialConfig]);

  useEffect(() => {
    if (!open) return;
    if (selectedKeyId == null && allKeys.length > 0) {
      const preferred =
        allKeys.find((k) => /image|img|画|图/i.test(k.groupName || "")) ??
        allKeys[0];
      setSelectedKeyId(preferred.id);
    }
  }, [open, allKeys, selectedKeyId]);

  useEffect(() => {
    if (!open) return;
    if (newKeyGroupId == null && allGroups.length > 0) {
      setNewKeyGroupId(pickPreferredImageGroupId(allGroups));
    }
  }, [open, allGroups, newKeyGroupId]);

  const sortedModels = useMemo(() => {
    const query = modelSearch.trim().toLowerCase();
    const filtered = fetchedModels.filter((item) =>
      query ? item.id.toLowerCase().includes(query) : true,
    );
    return [...filtered].sort((a, b) => {
      const aImg = isLikelyImageModel(a.id) ? 0 : 1;
      const bImg = isLikelyImageModel(b.id) ? 0 : 1;
      if (aImg !== bImg) return aImg - bImg;
      return a.id.localeCompare(b.id);
    });
  }, [fetchedModels, modelSearch]);

  const handleRefreshJimu = async () => {
    try {
      const next = await jimuAccountApi.getStatus(true);
      queryClient.setQueryData(["jimu-account-status"], next);
    } catch (err) {
      toast.error(extractErrorMessage(err) || "刷新 JiMu 账号状态失败");
    }
  };

  const handleCreateGroupKey = async () => {
    if (isCreatingKey) return;
    setIsCreatingKey(true);
    try {
      const created = await jimuAccountApi.createKey(
        newKeyName.trim() || "JiMu_Now 生图",
        newKeyGroupId ?? undefined,
      );
      setSelectedKeyId(created.id);
      await queryClient.invalidateQueries({
        queryKey: ["jimu-account-status"],
      });
      toast.success(
        `已新建生图密钥：${created.name}${created.groupName ? `（${created.groupName}）` : ""}`,
        { closeButton: true },
      );
    } catch (err) {
      toast.error(extractErrorMessage(err) || "创建 JiMu 密钥失败");
    } finally {
      setIsCreatingKey(false);
    }
  };

  const handleFetchModels = async () => {
    if (isFetchingModels) return;
    setIsFetchingModels(true);
    try {
      const list = await codexDesktopApi.fetchImageModels({
        authSource,
        jimuKeyId: authSource === "jimu_key" ? selectedKeyId : null,
        baseUrl:
          authSource === "jimu_key"
            ? jimuBaseUrl.trim() || null
            : authSource === "custom"
              ? customBaseUrl.trim() || null
              : null,
        apiKey: authSource === "custom" ? customApiKey.trim() || null : null,
      });
      setFetchedModels(list);
      if (list.length === 0) {
        toast.info("接口未返回可用模型，您也可以手动填写模型名称");
      } else {
        const firstImage = list.find((m) => isLikelyImageModel(m.id));
        if (firstImage && !model.trim()) {
          setModel(firstImage.id);
        }
        toast.success(`已拉取 ${list.length} 个模型`, { closeButton: true });
      }
    } catch (err) {
      toast.error(extractErrorMessage(err) || "拉取可用模型失败");
    } finally {
      setIsFetchingModels(false);
    }
  };

  const handleSave = async () => {
    if (isSaving) return;
    if (authSource === "jimu_key" && selectedKeyId == null) {
      toast.error("请选择一个 JiMu-API 分组密钥");
      return;
    }
    if (authSource === "custom" && !customBaseUrl.trim()) {
      toast.error("请填写自定义接口 Base URL");
      return;
    }

    setIsSaving(true);
    try {
      const saved = await codexDesktopApi.saveImageMcpConfig({
        authSource,
        model: model.trim() || null,
        jimuKeyId: authSource === "jimu_key" ? selectedKeyId : null,
        baseUrl:
          authSource === "jimu_key"
            ? jimuBaseUrl.trim() || null
            : authSource === "custom"
              ? customBaseUrl.trim() || null
              : null,
        apiKey: authSource === "custom" ? customApiKey.trim() || null : null,
      });
      queryClient.setQueryData(CODEX_IMAGE_MCP_CONFIG_QUERY_KEY, saved);
      toast.success(`生图配置已保存（模型: ${saved.model}），无需重启 Codex`, {
        closeButton: true,
      });
      onOpenChange(false);
    } catch (err) {
      toast.error(extractErrorMessage(err) || "保存生图 MCP 配置失败");
    } finally {
      setIsSaving(false);
    }
  };

  const hasSavedCustomKey =
    initialConfig?.authSource === "custom" && initialConfig.hasApiKey;

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-2xl p-0" zIndex="nested">
        <DialogHeader className="border-b border-border px-6 pb-4 pt-5">
          <DialogTitle className="flex items-center gap-2 text-[16px]">
            <ImageIcon className="h-4 w-4 text-rose-600 dark:text-rose-400" />
            <span>生图 MCP 模型与密钥配置</span>
          </DialogTitle>
          <DialogDescription>
            支持单独指定图片模型与分组密钥（如 JiMu 中转站专用生图分组），保存后立即生效，无需重启 Codex。
          </DialogDescription>
        </DialogHeader>

        <div className="flex-auto min-h-0 overflow-y-auto px-6 py-5">
          <div className="flex flex-col gap-5">
            {/* 1. 凭据与接口来源 */}
            <div className="flex flex-col gap-2.5">
              <Label className="text-[13px] font-semibold text-fg-1">
                生图接口与凭据来源
              </Label>
              <div
                role="tablist"
                aria-label="生图凭据来源"
                className="grid grid-cols-3 gap-2 rounded-xl border border-border bg-subtle p-1"
              >
                <button
                  type="button"
                  role="tab"
                  aria-selected={authSource === "jimu_key"}
                  onClick={() => setAuthSource("jimu_key")}
                  className={cn(
                    "flex items-center justify-center gap-1.5 rounded-lg px-3 py-2 text-[13px] font-medium transition-colors",
                    authSource === "jimu_key"
                      ? "bg-surface text-fg-1 shadow-sm"
                      : "text-fg-2 hover:text-fg-1",
                  )}
                >
                  <KeyRound className="h-3.5 w-3.5" />
                  <span>JiMu 分组密钥</span>
                </button>
                <button
                  type="button"
                  role="tab"
                  aria-selected={authSource === "custom"}
                  onClick={() => setAuthSource("custom")}
                  className={cn(
                    "flex items-center justify-center gap-1.5 rounded-lg px-3 py-2 text-[13px] font-medium transition-colors",
                    authSource === "custom"
                      ? "bg-surface text-fg-1 shadow-sm"
                      : "text-fg-2 hover:text-fg-1",
                  )}
                >
                  <Server className="h-3.5 w-3.5" />
                  <span>自定义接口</span>
                </button>
                <button
                  type="button"
                  role="tab"
                  aria-selected={authSource === "follow_codex"}
                  onClick={() => setAuthSource("follow_codex")}
                  className={cn(
                    "flex items-center justify-center gap-1.5 rounded-lg px-3 py-2 text-[13px] font-medium transition-colors",
                    authSource === "follow_codex"
                      ? "bg-surface text-fg-1 shadow-sm"
                      : "text-fg-2 hover:text-fg-1",
                  )}
                >
                  <Sparkles className="h-3.5 w-3.5" />
                  <span>跟随 Codex 线路</span>
                </button>
              </div>
            </div>

            {/* 2. 来源细节区 */}
            {authSource === "jimu_key" && (
              <div className="flex flex-col gap-3.5 rounded-xl border border-border bg-subtle p-4">
                <div className="flex items-center justify-between gap-2">
                  <div className="text-[13px] font-medium text-fg-1">
                    选择 JiMu 分组密钥（支持任意非 Codex 分组）
                  </div>
                  <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    disabled={isRefreshingJimu}
                    onClick={() => void handleRefreshJimu()}
                    className="h-7 gap-1 px-2.5 text-[12px]"
                  >
                    <RefreshCw
                      className={cn(
                        "h-3 w-3",
                        isRefreshingJimu && "animate-spin",
                      )}
                    />
                    <span>刷新密钥</span>
                  </Button>
                </div>

                {!jimuStatus?.loggedIn ? (
                  <div className="rounded-lg border border-border bg-surface px-3.5 py-3 text-[12.5px] leading-[1.6] text-fg-2">
                    当前尚未登录 JiMu-API 账号。请先在上方「JiMu-API 中转站」登录账号，再点击右上角「刷新密钥」即可选择生图分组密钥。
                  </div>
                ) : (
                  <>
                    <div className="flex flex-col gap-1.5">
                      <Label htmlFor="image-mcp-jimu-key-select">
                        已有密钥（全部 {allKeys.length} 个）
                      </Label>
                      {allKeys.length > 0 ? (
                        <Select
                          value={
                            selectedKeyId != null ? String(selectedKeyId) : ""
                          }
                          onValueChange={(val) =>
                            setSelectedKeyId(Number(val))
                          }
                        >
                          <SelectTrigger
                            id="image-mcp-jimu-key-select"
                            aria-label="选择 JiMu 分组密钥"
                          >
                            <SelectValue placeholder="请选择生图分组下的 API 密钥" />
                          </SelectTrigger>
                          <SelectContent>
                            {allKeys.map((k) => (
                              <SelectItem key={k.id} value={String(k.id)}>
                                {formatKeyOptionLabel(k)}
                              </SelectItem>
                            ))}
                          </SelectContent>
                        </Select>
                      ) : (
                        <div className="rounded-lg border border-border bg-surface px-3 py-2 text-[12.5px] text-fg-2">
                          当前账号下暂无可用密钥，可在下方选择生图分组直接新建。
                        </div>
                      )}
                    </div>

                    {allGroups.length > 0 && (
                      <div className="flex flex-col gap-2 rounded-lg border border-border bg-surface p-3">
                        <div className="text-[12px] font-medium text-fg-2">
                          还没有生图分组的密钥？按分组直接新建：
                        </div>
                        <div className="grid grid-cols-1 gap-2 sm:grid-cols-[1fr_140px_auto]">
                          <Select
                            value={
                              newKeyGroupId != null ? String(newKeyGroupId) : ""
                            }
                            onValueChange={(val) =>
                              setNewKeyGroupId(Number(val))
                            }
                          >
                            <SelectTrigger aria-label="新建密钥所属分组">
                              <SelectValue placeholder="选择生图分组" />
                            </SelectTrigger>
                            <SelectContent>
                              {allGroups.map((g) => (
                                <SelectItem key={g.id} value={String(g.id)}>
                                  {g.name}
                                  {g.platform ? ` (${g.platform})` : ""}
                                  {g.rateMultiplier != null
                                    ? ` · ${g.rateMultiplier}x`
                                    : ""}
                                </SelectItem>
                              ))}
                            </SelectContent>
                          </Select>
                          <Input
                            value={newKeyName}
                            onChange={(e) => setNewKeyName(e.target.value)}
                            placeholder="新密钥名称"
                            aria-label="新密钥名称"
                          />
                          <Button
                            type="button"
                            variant="outline"
                            disabled={isCreatingKey}
                            onClick={() => void handleCreateGroupKey()}
                            className="gap-1"
                          >
                            {isCreatingKey ? (
                              <Loader2 className="h-3.5 w-3.5 animate-spin" />
                            ) : (
                              <Plus className="h-3.5 w-3.5" />
                            )}
                            <span>新建密钥</span>
                          </Button>
                        </div>
                      </div>
                    )}

                    <div className="flex flex-col gap-1.5">
                      <Label htmlFor="image-mcp-jimu-base-url">
                        生图接口 Base URL（默认 JiMu 主站）
                      </Label>
                      <Input
                        id="image-mcp-jimu-base-url"
                        value={jimuBaseUrl}
                        onChange={(e) => setJimuBaseUrl(e.target.value)}
                        placeholder={DEFAULT_JIMU_BASE_URL}
                      />
                    </div>
                  </>
                )}
              </div>
            )}

            {authSource === "custom" && (
              <div className="flex flex-col gap-3 rounded-xl border border-border bg-subtle p-4">
                <div className="flex flex-col gap-1.5">
                  <Label htmlFor="image-mcp-custom-base-url">
                    接口 Base URL（OpenAI Images 协议）
                  </Label>
                  <Input
                    id="image-mcp-custom-base-url"
                    value={customBaseUrl}
                    onChange={(e) => setCustomBaseUrl(e.target.value)}
                    placeholder="https://api.example.com/v1"
                  />
                </div>
                <div className="flex flex-col gap-1.5">
                  <Label htmlFor="image-mcp-custom-api-key">API 密钥</Label>
                  <div className="relative">
                    <Input
                      id="image-mcp-custom-api-key"
                      type={showCustomKey ? "text" : "password"}
                      value={customApiKey}
                      onChange={(e) => setCustomApiKey(e.target.value)}
                      placeholder={
                        hasSavedCustomKey && initialConfig?.apiKeyMasked
                          ? `已保存 ${initialConfig.apiKeyMasked}（留空保持不变）`
                          : "sk-..."
                      }
                      className="pr-10"
                    />
                    <button
                      type="button"
                      aria-label={showCustomKey ? "隐藏密钥" : "显示密钥"}
                      onClick={() => setShowCustomKey((v) => !v)}
                      className="absolute inset-y-0 right-2 flex items-center text-fg-3 hover:text-fg-1"
                    >
                      {showCustomKey ? (
                        <EyeOff className="h-4 w-4" />
                      ) : (
                        <Eye className="h-4 w-4" />
                      )}
                    </button>
                  </div>
                </div>
              </div>
            )}

            {authSource === "follow_codex" && (
              <div className="rounded-xl border border-border bg-subtle px-4 py-3 text-[12.5px] leading-[1.6] text-fg-2">
                生图请求将动态复用当前 Codex 生效的{" "}
                <code className="rounded bg-surface px-1 py-0.5 text-[12px]">
                  config.toml
                </code>{" "}
                与{" "}
                <code className="rounded bg-surface px-1 py-0.5 text-[12px]">
                  auth.json
                </code>{" "}
                地址和密钥。如果您的中转站生图模型需要独立分组密钥，建议切换到「JiMu 分组密钥」。
              </div>
            )}

            {/* 3. 生图模型指定与拉取 */}
            <div className="flex flex-col gap-3 rounded-xl border border-border bg-subtle p-4">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <Label
                  htmlFor="image-mcp-model-input"
                  className="text-[13px] font-semibold text-fg-1"
                >
                  指定生图模型
                </Label>
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  disabled={isFetchingModels}
                  onClick={() => void handleFetchModels()}
                  className="h-7 gap-1.5 px-2.5 text-[12px]"
                >
                  {isFetchingModels ? (
                    <Loader2 className="h-3.5 w-3.5 animate-spin" />
                  ) : (
                    <RefreshCw className="h-3.5 w-3.5" />
                  )}
                  <span>拉取模型</span>
                </Button>
              </div>

              <Input
                id="image-mcp-model-input"
                value={model}
                onChange={(e) => setModel(e.target.value)}
                placeholder="例如 gpt-image-1 / chatgpt-image / dall-e-3"
              />

              <div className="flex flex-wrap items-center gap-1.5">
                <span className="text-[11.5px] text-fg-3">常用预设:</span>
                {COMMON_IMAGE_MODELS.map((preset) => {
                  const active = model.trim() === preset;
                  return (
                    <button
                      key={preset}
                      type="button"
                      onClick={() => setModel(preset)}
                      className={cn(
                        "inline-flex items-center gap-1 rounded-full border px-2.5 py-0.5 text-[11.5px] font-medium transition-colors",
                        active
                          ? "border-primary bg-surface text-fg-1 shadow-xs"
                          : "border-border bg-surface text-fg-2 hover:text-fg-1",
                      )}
                    >
                      {active && <Check className="h-3 w-3" />}
                      <span>{preset}</span>
                    </button>
                  );
                })}
              </div>

              {fetchedModels.length > 0 && (
                <div className="flex flex-col gap-2 border-t border-border pt-3">
                  <div className="relative">
                    <Search className="pointer-events-none absolute left-2.5 top-2.5 h-3.5 w-3.5 text-fg-3" />
                    <Input
                      value={modelSearch}
                      onChange={(e) => setModelSearch(e.target.value)}
                      placeholder="筛选拉取到的模型..."
                      className="h-8 pl-8 text-[12.5px]"
                    />
                  </div>
                  <div className="flex max-h-40 flex-wrap gap-1.5 overflow-y-auto pr-1">
                    {sortedModels.map((item) => {
                      const active = model.trim() === item.id;
                      const isImg = isLikelyImageModel(item.id);
                      return (
                        <button
                          key={item.id}
                          type="button"
                          onClick={() => setModel(item.id)}
                          className={cn(
                            "inline-flex items-center gap-1 rounded-lg border px-2.5 py-1 text-[12px] transition-colors",
                            active
                              ? "border-primary bg-inverse text-inverse-fg"
                              : isImg
                                ? "border-rose-300 bg-rose-50 text-rose-800 hover:bg-rose-100 dark:border-rose-800 dark:bg-rose-950 dark:text-rose-200"
                                : "border-border bg-surface text-fg-2 hover:text-fg-1",
                          )}
                        >
                          {active && <Check className="h-3 w-3" />}
                          <span>{item.id}</span>
                        </button>
                      );
                    })}
                    {sortedModels.length === 0 && (
                      <span className="text-[12px] text-fg-3">
                        无匹配模型，可直接在上方的输入框手动填写模型名。
                      </span>
                    )}
                  </div>
                </div>
              )}
            </div>
          </div>
        </div>

        <DialogFooter className="border-t border-border px-6 py-3.5 sm:justify-between">
          <span className="text-[12px] text-fg-3">
            配置写入本机，无需重启 Codex 即刻生效
          </span>
          <div className="flex items-center gap-2">
            <Button
              type="button"
              variant="outline"
              onClick={() => onOpenChange(false)}
            >
              取消
            </Button>
            <Button
              type="button"
              disabled={isSaving}
              onClick={() => void handleSave()}
            >
              {isSaving ? (
                <>
                  <Loader2 className="mr-1.5 h-3.5 w-3.5 animate-spin" />
                  <span>保存中...</span>
                </>
              ) : (
                "保存配置"
              )}
            </Button>
          </div>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
