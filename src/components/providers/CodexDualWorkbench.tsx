import { useEffect, useMemo, useState } from "react";
import {
  ArrowLeftRight,
  CheckCircle2,
  Eye,
  EyeOff,
  KeyRound,
  Loader2,
  LogOut,
  Pencil,
  Plus,
  RotateCw,
  Terminal,
} from "lucide-react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { toast } from "@/lib/toast";
import type { Provider } from "@/types";
import type { AppMode } from "@/types/proxy";
import type { UsageRangeSelection } from "@/types/usage";
import {
  jimuAccountApi,
  providersApi,
  type AppId,
  type JimuAccountStatus,
  type JimuApiKeySummary,
  type JimuGroup,
} from "@/lib/api";
import { useUsageSummary } from "@/lib/query/usage";
import { useMoneyFormat } from "@/hooks/useMoneyFormat";
import { parseFiniteNumber } from "@/components/usage/format";
import { extractErrorMessage } from "@/utils/errorUtils";
import { extractProviderBaseUrl } from "@/utils/codexConfigUtils";
import { CODEX_OFFICIAL_PROVIDER_ID } from "@/utils/providerCapabilities";
import { ProviderIconBox } from "@/components/ProviderIconBox";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { HoverTip } from "@/components/ui/hover-tip";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { useCodexOauth } from "@/components/providers/forms/hooks/useCodexOauth";
import type { SwitchModeProps } from "@/components/providers/ProviderList";
import {
  CodexModelQuickField,
  CodexModelsDialog,
  useCodexFetchedModels,
} from "@/components/providers/CodexInlineModelList";
import { CodexEnhancementsSection } from "@/components/providers/CodexEnhancementsSection";

const JIMU_SITE_URL = "https://api.jimu88.com";
const OPENAI_OFFICIAL_URL = "https://chatgpt.com/codex";
const TODAY_USAGE_RANGE: UsageRangeSelection = { preset: "today" };

function isJimuEndpoint(url?: string): boolean {
  if (!url) return false;
  try {
    const parsed = new URL(url.trim());
    return (
      (parsed.protocol === "https:" || parsed.protocol === "http:") &&
      parsed.host.toLowerCase() === "api.jimu88.com"
    );
  } catch {
    return false;
  }
}

function sortGroupsForCreate(groups: JimuGroup[]): JimuGroup[] {
  const openaiGroups = groups.filter(
    (g) => g.platform.trim().toLowerCase() === "openai",
  );
  const otherGroups = groups.filter(
    (g) => g.platform.trim().toLowerCase() !== "openai",
  );
  return [...openaiGroups, ...otherGroups];
}

function formatGroupOptionLabel(group: JimuGroup): string {
  const platformText = group.platform ? ` (${group.platform})` : "";
  const rateText =
    group.rateMultiplier != null ? ` · ${group.rateMultiplier}×` : "";
  return `${group.name}${platformText}${rateText}`;
}

function pickInitialKeyId(
  status: JimuAccountStatus | undefined,
  keys: JimuApiKeySummary[],
): number | null {
  if (keys.length === 0) return null;
  if (
    status?.appliedKeyId != null &&
    keys.some((k) => k.id === status.appliedKeyId)
  ) {
    return status.appliedKeyId;
  }
  if (
    status?.selectedKeyId != null &&
    keys.some((k) => k.id === status.selectedKeyId)
  ) {
    return status.selectedKeyId;
  }
  return keys[0].id;
}

function formatUsdBalance(balance?: number): string {
  const val = Number.isFinite(balance) ? Number(balance) : 0;
  return `$${new Intl.NumberFormat("en-US", {
    minimumFractionDigits: 2,
    maximumFractionDigits: 2,
  }).format(val)}`;
}

export interface CodexDualWorkbenchProps {
  providers: Record<string, Provider>;
  currentProviderId: string;
  directId: string | null;
  activeMode: AppMode;
  appId: AppId;
  isLoading?: boolean;
  onSwitch: (
    provider: Provider,
    options?: { acknowledgedRouting?: boolean },
  ) => unknown;
  onEdit: (provider: Provider) => void;
  onDelete: (provider: Provider) => void;
  onDuplicate?: (provider: Provider) => void;
  onConfigureUsage?: (provider: Provider) => void;
  onOpenWebsite: (url: string) => void;
  onOpenTerminal?: (provider: Provider) => void;
  onCreate?: () => void;
  searchOpen?: boolean;
  onSearchOpenChange?: (open: boolean) => void;
  searchSlot?: HTMLElement | null;
  switchMode?: SwitchModeProps;
}

export function CodexDualWorkbench({
  providers,
  currentProviderId,
  directId,
  activeMode,
  appId,
  onSwitch,
  onEdit,
  onOpenWebsite,
  onOpenTerminal,
}: CodexDualWorkbenchProps) {
  const queryClient = useQueryClient();
  const { moneyShort } = useMoneyFormat();
  const { data: todaySummary } = useUsageSummary(TODAY_USAGE_RANGE, undefined, {
    refetchInterval: 60_000,
  });
  const todayCost = parseFiniteNumber(todaySummary?.totalCost) ?? 0;
  const todayCostDisplay = moneyShort(todayCost);

  const { officialProvider, jimuProvider } = useMemo(() => {
    const entries = Object.values(providers);
    const official =
      providers[CODEX_OFFICIAL_PROVIDER_ID] ??
      entries.find((p) => p.category === "official");
    const jimu =
      providers["jimu-api"] ??
      entries.find(
        (p) =>
          p.id !== official?.id &&
          p.category !== "official" &&
          isJimuEndpoint(extractProviderBaseUrl(p.settingsConfig)),
      );
    return {
      officialProvider: official,
      jimuProvider: jimu,
    };
  }, [providers]);

  const activeDirectId =
    activeMode === "direct" ? (directId ?? currentProviderId) : null;
  const isJimuActive = Boolean(
    jimuProvider && activeDirectId === jimuProvider.id,
  );
  const isOfficialActive = Boolean(
    officialProvider && activeDirectId === officialProvider.id,
  );

  // ── JiMu-API 账号会话与密钥 ──
  const {
    data: jimuStatus,
    isLoading: isJimuLoading,
    isFetching: isJimuFetching,
    error: jimuStatusError,
    refetch: refetchJimuStatus,
  } = useQuery({
    queryKey: ["jimu-account-status"],
    queryFn: () => jimuAccountApi.getStatus(true),
    staleTime: 30_000,
    retry: 1,
  });

  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const [showPassword, setShowPassword] = useState(false);
  const [requires2fa, setRequires2fa] = useState(false);
  const [tempToken, setTempToken] = useState("");
  const [userEmailMasked, setUserEmailMasked] = useState("");
  const [totpCode, setTotpCode] = useState("");
  const [authError, setAuthError] = useState<string | null>(null);
  const [isLoggingIn, setIsLoggingIn] = useState(false);
  const [isLoggingOut, setIsLoggingOut] = useState(false);
  const [isCreatingKey, setIsCreatingKey] = useState(false);
  const [isApplying, setIsApplying] = useState(false);
  const [selectedKeyId, setSelectedKeyId] = useState<number | null>(null);
  const [selectedGroupId, setSelectedGroupId] = useState<number | null>(null);
  const [createKeyDialogOpen, setCreateKeyDialogOpen] = useState(false);
  const [newKeyName, setNewKeyName] = useState("JiMu_Now Codex");
  const [createKeyGroupId, setCreateKeyGroupId] = useState<number | null>(null);
  const [createDialogAction, setCreateDialogAction] = useState<
    "create" | "apply" | null
  >(null);
  const [modelsDialogOpen, setModelsDialogOpen] = useState(false);

  const { fetchedModels, isFetchingModels, fetchModels } =
    useCodexFetchedModels(jimuProvider);

  const usableKeys = useMemo(() => {
    const all = jimuStatus?.keys ?? [];
    return all.filter((k) => k.status.trim().toLowerCase() === "active");
  }, [jimuStatus?.keys]);

  const availableGroups = useMemo(
    () => sortGroupsForCreate(jimuStatus?.groups ?? []),
    [jimuStatus?.groups],
  );

  useEffect(() => {
    if (usableKeys.length === 0) {
      setSelectedKeyId(null);
      return;
    }
    setSelectedKeyId((prev) => {
      if (prev != null && usableKeys.some((k) => k.id === prev)) {
        return prev;
      }
      return pickInitialKeyId(jimuStatus, usableKeys);
    });
  }, [jimuStatus, usableKeys]);

  useEffect(() => {
    if (availableGroups.length === 0) {
      setSelectedGroupId(null);
      return;
    }
    setSelectedGroupId((prev) => {
      if (prev != null && availableGroups.some((g) => g.id === prev)) {
        return prev;
      }
      return availableGroups[0].id;
    });
  }, [availableGroups]);

  const effectiveKeyId = selectedKeyId ?? usableKeys[0]?.id ?? null;
  const selectedKey = useMemo(
    () => usableKeys.find((k) => k.id === effectiveKeyId) ?? usableKeys[0],
    [effectiveKeyId, usableKeys],
  );

  const invalidateJimuAndProviders = async () => {
    await Promise.all([
      queryClient.invalidateQueries({ queryKey: ["providers", appId] }),
      queryClient.invalidateQueries({ queryKey: ["jimu-account-status"] }),
    ]);
  };

  const applyKeyAndActivate = async (keyId: number) => {
    const saved = await jimuAccountApi.upsertProvider(keyId);
    await invalidateJimuAndProviders();
    if (activeDirectId !== saved.id) {
      await Promise.resolve(onSwitch(saved));
    } else {
      await providersApi.updateTrayMenu().catch(() => {});
      toast.success("已将所选 JiMu 密钥应用到 Codex", { closeButton: true });
    }
  };

  const handleLoginSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    setAuthError(null);
    setIsLoggingIn(true);
    try {
      if (requires2fa) {
        const nextStatus = await jimuAccountApi.login2fa(tempToken, totpCode);
        queryClient.setQueryData(["jimu-account-status"], nextStatus);
        setPassword("");
        setTotpCode("");
        setRequires2fa(false);
        setTempToken("");
        toast.success("JiMu 账号登录成功，已拉取密钥", { closeButton: true });
      } else {
        const res = await jimuAccountApi.login(email, password);
        if (res.requires2fa && res.tempToken) {
          setRequires2fa(true);
          setTempToken(res.tempToken);
          setUserEmailMasked(res.userEmailMasked || email);
          return;
        }
        if (res.status) {
          queryClient.setQueryData(["jimu-account-status"], res.status);
        } else {
          await refetchJimuStatus();
        }
        setPassword("");
        toast.success("JiMu 账号登录成功，已拉取密钥", { closeButton: true });
      }
    } catch (err) {
      setAuthError(extractErrorMessage(err) || "登录失败，请检查邮箱和密码");
    } finally {
      setIsLoggingIn(false);
    }
  };

  const handleLogout = async () => {
    setIsLoggingOut(true);
    try {
      await jimuAccountApi.logout();
      setRequires2fa(false);
      setTotpCode("");
      setAuthError(null);
      await queryClient.invalidateQueries({
        queryKey: ["jimu-account-status"],
      });
      toast.success("已退出 JiMu 账号", { closeButton: true });
    } catch (err) {
      toast.error(extractErrorMessage(err) || "退出登录失败");
    } finally {
      setIsLoggingOut(false);
    }
  };

  const selectedCreateGroup = useMemo(
    () =>
      availableGroups.find((g) => g.id === createKeyGroupId) ??
      availableGroups[0] ??
      null,
    [availableGroups, createKeyGroupId],
  );

  const openCreateKeyDialog = () => {
    setNewKeyName("JiMu_Now Codex");
    setCreateKeyGroupId(selectedGroupId ?? availableGroups[0]?.id ?? null);
    setCreateKeyDialogOpen(true);
  };

  const handleCreateKey = async (
    andApply: boolean,
    options?: { name?: string; groupId?: number | null },
  ): Promise<boolean> => {
    setIsCreatingKey(true);
    setCreateDialogAction(andApply ? "apply" : "create");
    try {
      const resolvedName = options?.name?.trim() || "JiMu_Now Codex";
      const resolvedGroupId =
        options && "groupId" in options
          ? (options.groupId ?? null)
          : selectedGroupId;
      const created = await jimuAccountApi.createKey(
        resolvedName,
        resolvedGroupId ?? undefined,
      );
      setSelectedKeyId(created.id);
      if (andApply) {
        await applyKeyAndActivate(created.id);
      } else {
        await queryClient.invalidateQueries({
          queryKey: ["jimu-account-status"],
        });
        toast.success(
          `已新建密钥：${created.name}${created.groupName ? `（${created.groupName}）` : ""}`,
          { closeButton: true },
        );
      }
      return true;
    } catch (err) {
      toast.error(extractErrorMessage(err) || "创建 JiMu 密钥失败");
      return false;
    } finally {
      setIsCreatingKey(false);
      setCreateDialogAction(null);
    }
  };

  const handleOneClickApply = async () => {
    if (effectiveKeyId == null) return;
    setIsApplying(true);
    try {
      await applyKeyAndActivate(effectiveKeyId);
    } catch (err) {
      toast.error(extractErrorMessage(err) || "应用 JiMu 密钥失败");
    } finally {
      setIsApplying(false);
    }
  };

  // ── OpenAI 官方账号与一键切换 ──
  const {
    accounts: oauthAccounts,
    defaultAccountId,
    isPolling: isOauthPolling,
    isAddingAccount: isOauthAdding,
    isSettingDefaultAccount,
    deviceCode,
    error: oauthError,
    addAccount: addOauthAccount,
    retryAuth: retryOauth,
    cancelAuth: cancelOauth,
    setDefaultAccount: setDefaultOauthAccount,
  } = useCodexOauth("browser");

  const defaultOauthAccount =
    oauthAccounts.find((a) => a.id === defaultAccountId) ?? oauthAccounts[0];

  const isSelectedKeyCurrentlyApplied =
    isJimuActive &&
    effectiveKeyId != null &&
    jimuStatus?.appliedKeyId === effectiveKeyId;

  const isLoggedIn = Boolean(jimuStatus?.loggedIn && jimuStatus.user);

  return (
    <div className="mx-auto flex w-full max-w-[980px] flex-col gap-6 pb-4">
      {/* 主卡片：JiMu-API 中转站 */}
      <section
        aria-label="当前线路"
        className="overflow-hidden rounded-[16px] border border-border bg-surface shadow-[0_1px_2px_rgba(24,24,27,0.04),0_12px_32px_-16px_rgba(24,24,27,0.12)]"
      >
        <div className="flex flex-wrap items-center gap-3.5 px-6 py-5">
          <ProviderIconBox
            icon="jimu"
            name="JiMu-API 中转站"
            className="h-11 w-11 rounded-[12px] bg-subtle text-fg-1"
            iconClassName="!h-11 !w-11"
            fallbackClassName="bg-subtle text-fg-1"
          />
          <div className="min-w-0 flex-1 basis-[210px]">
            <div className="flex flex-wrap items-center gap-2">
              <h2 className="m-0 text-[17px] font-semibold tracking-[-0.01em] text-fg-1">
                JiMu-API 中转站
              </h2>
              <span className="rounded-[6px] bg-subtle px-[7px] py-[2px] text-[11px] font-medium text-fg-2">
                中转
              </span>
              {isJimuActive && (
                <span className="inline-flex items-center gap-1.5 rounded-full bg-success-soft px-[9px] py-[2px] text-[12px] font-semibold text-success-text">
                  <span className="h-1.5 w-1.5 rounded-full bg-success" />
                  使用中
                </span>
              )}
            </div>
            <button
              type="button"
              onClick={() => onOpenWebsite(JIMU_SITE_URL)}
              className="mt-0.5 block max-w-full truncate text-left font-mono text-[12.5px] text-fg-3 underline-offset-[3px] hover:text-fg-1 hover:underline"
              title={JIMU_SITE_URL}
            >
              {JIMU_SITE_URL}
            </button>
          </div>

          {isLoggedIn && jimuStatus?.user && (
            <div className="flex flex-wrap items-center gap-y-2">
              <div className="min-w-0 pr-4">
                <div className="flex items-center gap-1 text-[12px] text-fg-3">
                  <span>账户</span>
                  <HoverTip content="退出登录">
                    <button
                      type="button"
                      aria-label="退出登录"
                      disabled={isLoggingOut}
                      onClick={() => void handleLogout()}
                      className="flex h-[18px] w-[18px] items-center justify-center rounded-[5px] text-fg-3 transition-colors hover:bg-subtle hover:text-danger-text disabled:opacity-50"
                    >
                      {isLoggingOut ? (
                        <Loader2 className="h-3 w-3 animate-spin" />
                      ) : (
                        <LogOut className="h-3 w-3" strokeWidth={2.2} />
                      )}
                    </button>
                  </HoverTip>
                </div>
                <div
                  className="mt-0.5 max-w-[220px] truncate whitespace-nowrap text-[14px] font-medium text-fg-1"
                  title={
                    jimuStatus.user.email || jimuStatus.user.username || ""
                  }
                >
                  {jimuStatus.user.email || jimuStatus.user.username}
                </div>
              </div>

              <div className="border-l border-border/70 px-4">
                <div className="flex items-center gap-1 text-[12px] text-fg-3">
                  <span>余额</span>
                  <HoverTip content="刷新余额">
                    <button
                      type="button"
                      aria-label="刷新余额"
                      disabled={isJimuFetching}
                      onClick={() => void refetchJimuStatus()}
                      className="flex h-[18px] w-[18px] items-center justify-center rounded-[5px] text-fg-3 transition-colors hover:bg-subtle hover:text-fg-1 disabled:opacity-50"
                    >
                      <RotateCw
                        className={
                          isJimuFetching ? "h-3 w-3 animate-spin" : "h-3 w-3"
                        }
                        strokeWidth={2.4}
                      />
                    </button>
                  </HoverTip>
                </div>
                <div className="mt-0.5 text-[18px] font-semibold leading-tight tracking-[-0.01em] tabular-nums text-fg-1">
                  {formatUsdBalance(jimuStatus.user.balance)}
                </div>
              </div>

              <div className="border-l border-border/70 pl-4 pr-1">
                <div className="text-[12px] text-fg-3">今日消耗</div>
                <div className="mt-0.5 text-[18px] font-semibold leading-tight tracking-[-0.01em] tabular-nums text-fg-1">
                  {todayCostDisplay}
                </div>
              </div>
            </div>
          )}

          <div className="flex shrink-0 items-center gap-1">
            {isJimuActive && jimuProvider && onOpenTerminal && (
              <HoverTip content="在终端中打开 Codex">
                <button
                  type="button"
                  onClick={() => onOpenTerminal(jimuProvider)}
                  aria-label="在终端中打开"
                  className="flex h-9 w-9 items-center justify-center rounded-[9px] text-fg-2 transition-colors hover:bg-subtle hover:text-fg-1"
                >
                  <Terminal className="h-[17px] w-[17px]" />
                </button>
              </HoverTip>
            )}
            {jimuProvider && (
              <HoverTip content="编辑供应商">
                <button
                  type="button"
                  onClick={() => onEdit(jimuProvider)}
                  aria-label="编辑供应商"
                  className="flex h-9 w-9 items-center justify-center rounded-[9px] text-fg-2 transition-colors hover:bg-subtle hover:text-fg-1"
                >
                  <Pencil className="h-4 w-4" />
                </button>
              </HoverTip>
            )}
          </div>
        </div>

        {isLoggedIn && jimuStatus?.user ? (
          <>
            {/* API 密钥 & 模型双列选择区 */}
            <div className="grid grid-cols-1 items-start gap-5 border-t border-border/70 px-6 py-5 md:grid-cols-2">
              <div className="min-w-0">
                {usableKeys.length > 0 ? (
                  <div className="flex flex-col gap-2.5">
                    <div className="flex flex-wrap items-baseline gap-2">
                      <Label
                        htmlFor="jimu-key-select"
                        className="text-[13px] font-semibold text-fg-1"
                      >
                        API 密钥
                      </Label>
                      <span className="text-[12px] text-fg-3">
                        自动拉取 · {usableKeys.length} 个可用
                      </span>
                      <button
                        type="button"
                        disabled={isCreatingKey || isApplying}
                        onClick={openCreateKeyDialog}
                        className="ms-auto inline-flex items-center gap-1 text-[13px] font-medium text-fg-2 transition-colors hover:text-fg-1 disabled:opacity-50"
                      >
                        {isCreatingKey ? (
                          <Loader2 className="h-3.5 w-3.5 animate-spin" />
                        ) : (
                          <Plus className="h-3.5 w-3.5" />
                        )}
                        新建密钥
                      </button>
                    </div>

                    <Select
                      value={
                        effectiveKeyId != null
                          ? String(effectiveKeyId)
                          : undefined
                      }
                      onValueChange={(val) => setSelectedKeyId(Number(val))}
                    >
                      <SelectTrigger
                        id="jimu-key-select"
                        className="h-12 w-full rounded-[12px] border-border bg-surface px-3.5 text-fg-1 hover:bg-subtle"
                      >
                        <div className="flex min-w-0 flex-1 items-center gap-3">
                          <KeyRound className="h-4 w-4 shrink-0 text-fg-3" />
                          <SelectValue placeholder="选择一个 JiMu 密钥">
                            {selectedKey && (
                              <span className="flex min-w-0 items-center gap-2">
                                <span className="truncate font-semibold text-fg-1">
                                  {selectedKey.name}
                                </span>
                                <span className="shrink-0 font-mono text-[13px] text-fg-2">
                                  {selectedKey.keyMasked}
                                </span>
                                {selectedKey.rateMultiplier != null && (
                                  <span
                                    title="计费倍率"
                                    className="shrink-0 rounded-[6px] bg-subtle px-2 py-[1px] text-[12px] text-fg-2"
                                  >
                                    {selectedKey.rateMultiplier}×
                                  </span>
                                )}
                                {selectedKey.groupName &&
                                  selectedKey.groupName !==
                                    selectedKey.name && (
                                    <span className="hidden max-w-[88px] shrink-0 truncate rounded-[6px] bg-subtle px-2 py-[1px] text-[11px] text-fg-3 xl:inline">
                                      {selectedKey.groupName}
                                    </span>
                                  )}
                              </span>
                            )}
                          </SelectValue>
                        </div>
                      </SelectTrigger>
                      <SelectContent>
                        {usableKeys.map((item) => (
                          <SelectItem key={item.id} value={String(item.id)}>
                            <div className="flex flex-wrap items-center gap-2.5">
                              <span className="font-semibold text-fg-1">
                                {item.name}
                              </span>
                              <span className="font-mono text-[13px] text-fg-2">
                                {item.keyMasked}
                              </span>
                              {item.rateMultiplier != null && (
                                <span
                                  title="计费倍率"
                                  className="rounded-[6px] bg-subtle px-2 py-[1px] text-[12px] text-fg-2"
                                >
                                  {item.rateMultiplier}×
                                </span>
                              )}
                              {item.groupName && (
                                <span className="rounded-[6px] bg-subtle px-2 py-[1px] text-[11px] text-fg-3">
                                  {item.groupName}
                                </span>
                              )}
                            </div>
                          </SelectItem>
                        ))}
                      </SelectContent>
                    </Select>
                  </div>
                ) : (
                  <div className="space-y-3 rounded-[12px] border border-dashed border-border-strong bg-muted/35 p-4">
                    <div className="flex items-center gap-2 text-[14px] font-medium text-fg-1">
                      <KeyRound className="h-4 w-4 text-fg-2" />
                      当前账号下暂无可用 API 密钥
                    </div>
                    <p className="m-0 text-[13px] text-fg-3">
                      点击下方按钮可自动为你创建专属 Codex 密钥并立即应用生效。
                    </p>
                    {availableGroups.length > 0 && (
                      <div className="space-y-1.5">
                        <Label
                          htmlFor="jimu-group-select"
                          className="text-[12px] text-fg-2"
                        >
                          选择分组
                        </Label>
                        <Select
                          value={
                            selectedGroupId != null
                              ? String(selectedGroupId)
                              : undefined
                          }
                          onValueChange={(val) =>
                            setSelectedGroupId(Number(val))
                          }
                        >
                          <SelectTrigger
                            id="jimu-group-select"
                            className="h-10 rounded-[10px] border-border bg-surface"
                          >
                            <SelectValue placeholder="选择可用分组" />
                          </SelectTrigger>
                          <SelectContent>
                            {availableGroups.map((g) => (
                              <SelectItem key={g.id} value={String(g.id)}>
                                {formatGroupOptionLabel(g)}
                              </SelectItem>
                            ))}
                          </SelectContent>
                        </Select>
                      </div>
                    )}
                  </div>
                )}
              </div>

              <div className="min-w-0">
                <CodexModelQuickField
                  provider={jimuProvider}
                  appId={appId}
                  fetchedModels={fetchedModels}
                  isFetchingModels={isFetchingModels}
                  onFetchModels={fetchModels}
                  onOpenManager={() => setModelsDialogOpen(true)}
                />
              </div>
            </div>

            {/* 底部状态与一键应用条 */}
            <div className="flex flex-wrap items-center justify-between gap-3 border-t border-border/70 bg-muted/45 px-6 py-3">
              {isSelectedKeyCurrentlyApplied ? (
                <div className="flex flex-wrap items-center gap-2.5">
                  <CheckCircle2 className="h-4 w-4 shrink-0 text-success-text" />
                  <span className="text-[13px] font-medium text-success-text">
                    已写入本地并生效
                  </span>
                  {jimuStatus.appliedKeyMasked && (
                    <span className="font-mono text-[12.5px] text-fg-2">
                      {jimuStatus.appliedKeyMasked}
                    </span>
                  )}
                </div>
              ) : (
                <>
                  <span className="text-[13px] text-fg-2">
                    {usableKeys.length === 0
                      ? "暂无可用密钥，可直接一键生成专属 Codex 密钥。"
                      : isJimuActive
                        ? "已选其他密钥，点击右侧按钮切换并写入本地配置。"
                        : jimuStatus.appliedKeyMasked
                          ? `当前使用其他线路 · 本地已存密钥 ${jimuStatus.appliedKeyMasked}`
                          : "点击右侧按钮将此密钥一键写入 Codex 并启用。"}
                  </span>
                  {usableKeys.length > 0 ? (
                    <Button
                      type="button"
                      size="sm"
                      disabled={isApplying || effectiveKeyId == null}
                      onClick={() => void handleOneClickApply()}
                      className="h-9 gap-1.5 rounded-[10px] bg-inverse px-4 text-[13px] font-semibold text-inverse-fg hover:bg-inverse-hover"
                    >
                      {isApplying && (
                        <Loader2 className="h-3.5 w-3.5 animate-spin" />
                      )}
                      {isJimuActive ? "切换此密钥并应用" : "一键应用到 Codex"}
                    </Button>
                  ) : (
                    <Button
                      type="button"
                      size="sm"
                      disabled={isCreatingKey || isApplying}
                      onClick={() => void handleCreateKey(true)}
                      className="h-9 gap-1.5 rounded-[10px] bg-inverse px-4 text-[13px] font-semibold text-inverse-fg hover:bg-inverse-hover"
                    >
                      {(isCreatingKey || isApplying) && (
                        <Loader2 className="h-3.5 w-3.5 animate-spin" />
                      )}
                      一键创建 JiMu 密钥并应用
                    </Button>
                  )}
                </>
              )}
            </div>
          </>
        ) : (
          <form onSubmit={(e) => void handleLoginSubmit(e)}>
            <div className="space-y-4 border-t border-border/70 px-6 py-5">
              {!requires2fa ? (
                <div className="grid grid-cols-1 gap-4 md:grid-cols-2">
                  <div className="space-y-1.5">
                    <Label htmlFor="jimu-login-email" className="text-[12px]">
                      JiMu 账号邮箱
                    </Label>
                    <Input
                      id="jimu-login-email"
                      type="email"
                      placeholder="例如 name@qq.com"
                      value={email}
                      onChange={(e) => setEmail(e.target.value)}
                      disabled={isLoggingIn}
                      className="h-10 rounded-[10px]"
                      required
                    />
                  </div>
                  <div className="space-y-1.5">
                    <Label
                      htmlFor="jimu-login-password"
                      className="text-[12px]"
                    >
                      登录密码
                    </Label>
                    <div className="relative">
                      <Input
                        id="jimu-login-password"
                        type={showPassword ? "text" : "password"}
                        placeholder="输入 JiMu-API 账号密码"
                        className="h-10 rounded-[10px] pe-9"
                        value={password}
                        onChange={(e) => setPassword(e.target.value)}
                        disabled={isLoggingIn}
                        required
                      />
                      <button
                        type="button"
                        onClick={() => setShowPassword((prev) => !prev)}
                        className="absolute right-2.5 top-1/2 -translate-y-1/2 text-fg-3 hover:text-fg-1"
                        aria-label={showPassword ? "隐藏密码" : "显示密码"}
                      >
                        {showPassword ? (
                          <EyeOff className="h-4 w-4" />
                        ) : (
                          <Eye className="h-4 w-4" />
                        )}
                      </button>
                    </div>
                  </div>
                </div>
              ) : (
                <div className="space-y-2.5">
                  <p className="m-0 text-[13px] text-fg-2">
                    账号{" "}
                    <span className="font-medium text-fg-1">
                      {userEmailMasked}
                    </span>{" "}
                    开启了两步验证，请输入动态验证码：
                  </p>
                  <div className="flex flex-wrap items-center gap-3">
                    <Input
                      type="text"
                      inputMode="numeric"
                      placeholder="6 位两步验证码"
                      value={totpCode}
                      onChange={(e) => setTotpCode(e.target.value)}
                      disabled={isLoggingIn}
                      className="h-10 max-w-xs rounded-[10px] font-mono"
                      required
                    />
                    <button
                      type="button"
                      onClick={() => {
                        setRequires2fa(false);
                        setTotpCode("");
                        setAuthError(null);
                      }}
                      className="text-[13px] text-fg-2 underline-offset-2 hover:text-fg-1 hover:underline"
                    >
                      返回重新输入账号密码
                    </button>
                  </div>
                </div>
              )}

              {(authError || jimuStatusError) && (
                <p className="m-0 rounded-[10px] bg-danger-soft px-3 py-2 text-[13px] text-danger-text">
                  {authError ||
                    extractErrorMessage(jimuStatusError) ||
                    "读取登录状态失败"}
                </p>
              )}
            </div>

            <div className="flex flex-wrap items-center justify-between gap-3 border-t border-border/70 bg-muted/45 px-6 py-3.5">
              <div className="flex flex-wrap items-center gap-4 text-[13px] text-fg-2">
                <button
                  type="button"
                  onClick={() => onOpenWebsite(JIMU_SITE_URL)}
                  className="hover:text-fg-1 hover:underline"
                >
                  注册 / 充值
                </button>
                {jimuProvider && !isJimuActive && (
                  <button
                    type="button"
                    onClick={() => void onSwitch(jimuProvider)}
                    className="font-medium text-fg-1 underline-offset-2 hover:underline"
                  >
                    使用本地已有配置
                  </button>
                )}
                {jimuProvider && (
                  <button
                    type="button"
                    onClick={() => setModelsDialogOpen(true)}
                    className="hover:text-fg-1 hover:underline"
                  >
                    管理模型
                  </button>
                )}
              </div>

              <Button
                type="submit"
                size="sm"
                disabled={isLoggingIn || isJimuLoading}
                className="h-9 gap-1.5 rounded-[10px] bg-inverse px-4 text-[13px] font-semibold text-inverse-fg hover:bg-inverse-hover"
              >
                {isLoggingIn ? (
                  <>
                    <Loader2 className="h-3.5 w-3.5 animate-spin" />
                    正在登录并拉取密钥...
                  </>
                ) : requires2fa ? (
                  "验证并登录"
                ) : (
                  "登录 JiMu 账号并自动拉取密钥"
                )}
              </Button>
            </div>
          </form>
        )}
      </section>

      <CodexEnhancementsSection />

      {/* 其他线路分隔线 */}
      <div className="mt-1 flex items-center gap-2.5">
        <span className="text-[12px] font-semibold tracking-[0.06em] text-fg-3">
          其他线路
        </span>
        <span className="h-px flex-1 bg-border" />
      </div>

      {/* OpenAI Official 卡片 */}
      <section
        aria-label="OpenAI Official"
        className="overflow-hidden rounded-[16px] border border-border bg-surface"
      >
        <div className="flex flex-wrap items-center gap-3.5 px-6 py-5">
          <ProviderIconBox
            icon="openai"
            name="OpenAI Official"
            className="h-11 w-11 rounded-[12px] bg-subtle text-fg-1"
            fallbackClassName="bg-subtle text-fg-1"
          />
          <div className="min-w-0 flex-1">
            <div className="flex flex-wrap items-center gap-2">
              <h2 className="m-0 text-[17px] font-semibold tracking-[-0.01em] text-fg-1">
                OpenAI Official
              </h2>
              <span className="rounded-[6px] bg-subtle px-[7px] py-[2px] text-[11px] font-medium text-fg-2">
                官方
              </span>
              {isOfficialActive && (
                <span className="inline-flex items-center gap-1.5 rounded-full bg-success-soft px-[9px] py-[2px] text-[12px] font-semibold text-success-text">
                  <span className="h-1.5 w-1.5 rounded-full bg-success" />
                  使用中
                </span>
              )}
            </div>
            <button
              type="button"
              onClick={() =>
                onOpenWebsite(
                  officialProvider?.websiteUrl || OPENAI_OFFICIAL_URL,
                )
              }
              className="mt-0.5 block max-w-full truncate text-left font-mono text-[12.5px] text-fg-3 underline-offset-[3px] hover:text-fg-1 hover:underline"
              title={OPENAI_OFFICIAL_URL}
            >
              {OPENAI_OFFICIAL_URL}
            </button>
          </div>

          <div className="flex shrink-0 items-center gap-1">
            {isOfficialActive && officialProvider && onOpenTerminal && (
              <HoverTip content="在终端中打开 Codex">
                <button
                  type="button"
                  onClick={() => onOpenTerminal(officialProvider)}
                  aria-label="在终端中打开"
                  className="flex h-9 w-9 items-center justify-center rounded-[9px] text-fg-2 transition-colors hover:bg-subtle hover:text-fg-1"
                >
                  <Terminal className="h-[17px] w-[17px]" />
                </button>
              </HoverTip>
            )}
            {officialProvider && (
              <HoverTip content="编辑供应商">
                <button
                  type="button"
                  onClick={() => onEdit(officialProvider)}
                  aria-label="编辑供应商"
                  className="flex h-9 w-9 items-center justify-center rounded-[9px] text-fg-2 transition-colors hover:bg-subtle hover:text-fg-1"
                >
                  <Pencil className="h-4 w-4" />
                </button>
              </HoverTip>
            )}
          </div>
        </div>

        <div className="border-t border-border/70 px-6 py-4">
          <div className="flex flex-wrap items-center gap-4">
            <div className="min-w-0 flex-1">
              <div className="text-[14px] font-semibold text-fg-1">
                {defaultOauthAccount
                  ? defaultOauthAccount.login
                  : "本机 ChatGPT / Codex 登录"}
              </div>
              <div className="mt-0.5 text-[13px] text-fg-3">
                {oauthAccounts.length > 0
                  ? `已接入 ${oauthAccounts.length} 个托管 ChatGPT 账号`
                  : "复用本地 Codex 官方凭据，或登录新账号"}
              </div>
            </div>

            <Button
              type="button"
              variant="outline"
              size="sm"
              disabled={isOauthAdding}
              onClick={() => addOauthAccount()}
              className="h-[38px] gap-1.5 rounded-[10px] border-border bg-surface px-3.5 text-[13px] font-medium text-fg-1 hover:bg-subtle"
            >
              {isOauthAdding ? (
                <Loader2 className="h-3.5 w-3.5 animate-spin" />
              ) : (
                <Plus className="h-3.5 w-3.5" />
              )}
              {oauthAccounts.length > 0 ? "添加账号" : "登录账号"}
            </Button>
          </div>

          {oauthAccounts.length > 1 && (
            <div className="mt-3.5 space-y-1.5">
              <Label
                htmlFor="codex-official-account-select"
                className="text-[12px] text-fg-2"
              >
                默认官方账号
              </Label>
              <Select
                value={defaultOauthAccount?.id}
                onValueChange={(val) => setDefaultOauthAccount(val)}
                disabled={isSettingDefaultAccount}
              >
                <SelectTrigger
                  id="codex-official-account-select"
                  className="h-10 rounded-[10px] border-border bg-surface"
                >
                  <SelectValue placeholder="选择默认官方账号" />
                </SelectTrigger>
                <SelectContent>
                  {oauthAccounts.map((acc) => (
                    <SelectItem key={acc.id} value={acc.id}>
                      {acc.login}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </div>
          )}

          {isOauthPolling && (
            <div className="mt-3 flex items-center justify-between gap-2 rounded-[10px] border border-border bg-muted/45 px-3 py-2 text-[13px] text-fg-2">
              <span className="flex items-center gap-2">
                <Loader2 className="h-3.5 w-3.5 animate-spin text-fg-1" />
                正在等待浏览器完成授权
                {deviceCode?.user_code ? ` (${deviceCode.user_code})` : ""}...
              </span>
              <button
                type="button"
                onClick={cancelOauth}
                className="font-medium text-fg-1 hover:underline"
              >
                取消
              </button>
            </div>
          )}

          {oauthError && !isOauthPolling && (
            <div className="mt-3 flex items-center justify-between gap-2 rounded-[10px] bg-danger-soft px-3 py-2 text-[13px] text-danger-text">
              <span className="truncate">{oauthError}</span>
              <button
                type="button"
                onClick={retryOauth}
                className="shrink-0 font-medium underline"
              >
                重试
              </button>
            </div>
          )}
        </div>

        <div className="flex flex-wrap items-center justify-between gap-4 border-t border-border/70 bg-muted/45 px-6 py-3.5">
          {officialProvider ? (
            isOfficialActive ? (
              <>
                <div className="flex items-center gap-2">
                  <CheckCircle2 className="h-4 w-4 shrink-0 text-success-text" />
                  <span className="text-[13px] font-medium text-success-text">
                    当前已启用 OpenAI 官方通道 · 使用中
                  </span>
                </div>
                {onOpenTerminal && (
                  <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    onClick={() => onOpenTerminal(officialProvider)}
                    className="h-[38px] gap-1.5 rounded-[10px] border-border bg-surface px-3.5 text-[13px] font-medium text-fg-1 hover:bg-subtle"
                  >
                    <Terminal className="h-3.5 w-3.5" />
                    打开终端
                  </Button>
                )}
              </>
            ) : (
              <>
                <p className="m-0 flex-1 text-[13px] text-fg-2">
                  使用 ChatGPT Plus / Pro 或 OpenAI 官方通道直连 Codex，可随时与
                  JiMu-API 一键互切。
                </p>
                <Button
                  type="button"
                  size="sm"
                  onClick={() => void onSwitch(officialProvider)}
                  className="h-[38px] gap-2 rounded-[10px] bg-inverse px-4 text-[13px] font-semibold text-inverse-fg hover:bg-inverse-hover"
                >
                  <ArrowLeftRight className="h-3.5 w-3.5" />
                  切换到 OpenAI 官方
                </Button>
              </>
            )
          ) : (
            <p className="m-0 flex-1 text-[13px] text-fg-2">
              内置 OpenAI 官方配置尚未就绪，请稍候或重启应用。
            </p>
          )}
        </div>
      </section>

      <CodexModelsDialog
        open={modelsDialogOpen}
        onOpenChange={setModelsDialogOpen}
        provider={jimuProvider}
        appId={appId}
        providerLabel="JiMu-API"
        fetchedModels={fetchedModels}
        isFetchingModels={isFetchingModels}
        onFetchModels={fetchModels}
      />

      <Dialog open={createKeyDialogOpen} onOpenChange={setCreateKeyDialogOpen}>
        <DialogContent className="max-w-md p-0" zIndex="nested">
          <DialogHeader className="border-b border-border px-6 pb-4 pt-5">
            <DialogTitle className="flex items-center gap-2 text-[16px]">
              <KeyRound className="h-4 w-4 text-fg-2" />
              <span>新建 API 密钥</span>
            </DialogTitle>
            <DialogDescription>
              选择该密钥所属的 JiMu 分组并填写名称，可仅创建或直接应用到 Codex。
            </DialogDescription>
          </DialogHeader>

          <div className="flex-auto min-h-0 space-y-4 overflow-y-auto px-6 py-5">
            <div className="space-y-1.5">
              <Label htmlFor="jimu-create-key-group">所属分组</Label>
              {availableGroups.length > 0 ? (
                <>
                  <Select
                    value={
                      createKeyGroupId != null ? String(createKeyGroupId) : ""
                    }
                    onValueChange={(val) => {
                      const nextId = Number(val);
                      setCreateKeyGroupId(nextId);
                      setSelectedGroupId(nextId);
                    }}
                  >
                    <SelectTrigger
                      id="jimu-create-key-group"
                      aria-label="新密钥所属分组"
                    >
                      <SelectValue placeholder="请选择分组" />
                    </SelectTrigger>
                    <SelectContent>
                      {availableGroups.map((g) => (
                        <SelectItem key={g.id} value={String(g.id)}>
                          {formatGroupOptionLabel(g)}
                        </SelectItem>
                      ))}
                    </SelectContent>
                  </Select>
                  {selectedCreateGroup?.description?.trim() && (
                    <p className="m-0 text-[12px] text-fg-3">
                      {selectedCreateGroup.description.trim()}
                    </p>
                  )}
                </>
              ) : (
                <div className="rounded-lg border border-border bg-subtle px-3 py-2 text-[12.5px] text-fg-2">
                  账号未返回分组列表，将由服务端按默认分组创建。
                </div>
              )}
            </div>

            <div className="space-y-1.5">
              <Label htmlFor="jimu-create-key-name">密钥名称</Label>
              <Input
                id="jimu-create-key-name"
                value={newKeyName}
                onChange={(e) => setNewKeyName(e.target.value)}
                placeholder="JiMu_Now Codex"
              />
            </div>
          </div>

          <DialogFooter className="border-t border-border px-6 py-3.5">
            <Button
              type="button"
              variant="outline"
              disabled={isCreatingKey || isApplying}
              onClick={() => setCreateKeyDialogOpen(false)}
            >
              取消
            </Button>
            <Button
              type="button"
              variant="outline"
              disabled={isCreatingKey || isApplying}
              onClick={() => {
                void (async () => {
                  const ok = await handleCreateKey(false, {
                    name: newKeyName,
                    groupId: createKeyGroupId,
                  });
                  if (ok) setCreateKeyDialogOpen(false);
                })();
              }}
            >
              {createDialogAction === "create" && (
                <Loader2 className="mr-1.5 h-3.5 w-3.5 animate-spin" />
              )}
              仅创建
            </Button>
            <Button
              type="button"
              disabled={isCreatingKey || isApplying}
              onClick={() => {
                void (async () => {
                  const ok = await handleCreateKey(true, {
                    name: newKeyName,
                    groupId: createKeyGroupId,
                  });
                  if (ok) setCreateKeyDialogOpen(false);
                })();
              }}
              className="bg-inverse text-inverse-fg hover:bg-inverse-hover"
            >
              {createDialogAction === "apply" && (
                <Loader2 className="mr-1.5 h-3.5 w-3.5 animate-spin" />
              )}
              创建并应用
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  );
}
