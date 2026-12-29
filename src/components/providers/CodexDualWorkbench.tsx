import { useEffect, useMemo, useRef, useState } from "react";
import {
  ArrowLeftRight,
  Check,
  ChevronDown,
  Cpu,
  Download,
  KeyRound,
  Loader2,
  LogIn,
  LogOut,
  MoreHorizontal,
  Pencil,
  Play,
  Plus,
  RotateCw,
  SlidersHorizontal,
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
import { cn } from "@/lib/utils";
import appLogo from "@/assets/icons/logo.png";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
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
  CodexModelsDialog,
  formatContextCompact,
  getCompactReasoningSummary,
  useCodexFetchedModels,
  useCodexModelQuickState,
  type SelectableModel,
} from "@/components/providers/CodexInlineModelList";
import {
  openChatGptDownloadPage,
  useCodexDesktopAction,
  useCodexDesktopStatus,
  useCodexEnhancementsDirty,
} from "@/components/providers/CodexDesktopControls";
import { CodexEnhancementsSection } from "@/components/providers/CodexEnhancementsSection";
import { JimuAuthPanel } from "@/components/providers/JimuAuthPanel";
import { JimuRechargeDialog } from "@/components/providers/JimuRechargeDialog";

const TODAY_USAGE_RANGE: UsageRangeSelection = { preset: "today" };

type WorkbenchLine = "jimu" | "openai";

// 静默兼容 v1.0.11 存量 api2.jimu88.com 配置，防止老用户升级后丢失 JiMu 供应商识别
function isJimuEndpoint(url?: string): boolean {
  if (!url) return false;
  try {
    const parsed = new URL(url.trim());
    const host = parsed.hostname.toLowerCase();
    return (
      (parsed.protocol === "https:" || parsed.protocol === "http:") &&
      (host === "api.jimu88.com" || host === "api2.jimu88.com")
    );
  } catch {
    return false;
  }
}

function pickRecommendedModelId(models: SelectableModel[]): string | null {
  if (models.length === 0) return null;
  const exact = models.find(
    (item) => item.model.trim().toLowerCase() === "gpt-5.4",
  );
  if (exact) return exact.model;
  const primary = models.find((item) => {
    const id = item.model.trim().toLowerCase();
    if (id.includes("mini") || id.includes("spark")) return false;
    return /^gpt-6|^gpt-5.*codex|^gpt-5/.test(id);
  });
  return (primary ?? models[0]).model;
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

  // ── 线路页签状态（仅在真实直连提供商变化时同步，避免用户切页签看登录表单时跳回） ──
  const [selectedLine, setSelectedLine] = useState<WorkbenchLine>(() =>
    isOfficialActive ? "openai" : "jimu",
  );
  const prevActiveDirectIdRef = useRef(activeDirectId);
  useEffect(() => {
    if (prevActiveDirectIdRef.current === activeDirectId) return;
    prevActiveDirectIdRef.current = activeDirectId;
    if (isOfficialActive) {
      setSelectedLine("openai");
    } else if (isJimuActive) {
      setSelectedLine("jimu");
    }
  }, [activeDirectId, isJimuActive, isOfficialActive]);

  // ── 本机 Codex 客户端运行状态与操作 ──
  const {
    data: desktopStatus,
    isFetching: isDesktopFetching,
    refetch: refetchDesktopStatus,
  } = useCodexDesktopStatus();
  const { busyAction, isBusy, runAction } = useCodexDesktopAction();
  const [enhancementsDirty, setEnhancementsDirty] = useCodexEnhancementsDirty();

  const notInstalled =
    desktopStatus !== undefined && !desktopStatus.installed;
  const installed = !notInstalled;
  const running = installed && Boolean(desktopStatus?.running);

  const prevRunningRef = useRef<boolean | undefined>(undefined);
  useEffect(() => {
    const currentRunning = desktopStatus?.running;
    if (prevRunningRef.current === true && currentRunning === false) {
      setEnhancementsDirty(false);
    }
    prevRunningRef.current = currentRunning;
  }, [desktopStatus?.running, setEnhancementsDirty]);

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

  const setupSectionRef = useRef<HTMLElement | null>(null);
  const [isLoggingOut, setIsLoggingOut] = useState(false);
  const [isCreatingKey, setIsCreatingKey] = useState(false);
  const [isApplying, setIsApplying] = useState(false);
  const [selectedKeyId, setSelectedKeyId] = useState<number | null>(null);
  const [selectedGroupId, setSelectedGroupId] = useState<number | null>(null);
  const [keyPopoverOpen, setKeyPopoverOpen] = useState(false);
  const [modelPopoverOpen, setModelPopoverOpen] = useState(false);
  const [createKeyDialogOpen, setCreateKeyDialogOpen] = useState(false);
  const [newKeyName, setNewKeyName] = useState("JiMu_Now Codex");
  const [createKeyGroupId, setCreateKeyGroupId] = useState<number | null>(null);
  const [createDialogAction, setCreateDialogAction] = useState<
    "create" | "apply" | null
  >(null);
  const [modelsDialogOpen, setModelsDialogOpen] = useState(false);
  const [rechargeDialogOpen, setRechargeDialogOpen] = useState(false);

  const { fetchedModels, isFetchingModels, fetchModels } =
    useCodexFetchedModels(jimuProvider);
  const {
    selectableModels,
    activeModelId,
    activeModel,
    isUpdating: isUpdatingModel,
    selectDefaultModel,
  } = useCodexModelQuickState(jimuProvider, appId);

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

  const applyKeyAndActivate = async (
    keyId: number,
    successToast?: string,
  ) => {
    const saved = await jimuAccountApi.upsertProvider(keyId);
    await invalidateJimuAndProviders();
    if (activeDirectId !== saved.id) {
      await Promise.resolve(onSwitch(saved));
    } else {
      await providersApi.updateTrayMenu().catch(() => {});
      toast.success(successToast ?? "已将所选 JiMu 密钥应用到 Codex", {
        closeButton: true,
      });
    }
    if (running) {
      setEnhancementsDirty(true);
    }
  };

  const handleAuthSuccess = async (nextStatus?: JimuAccountStatus | null) => {
    if (nextStatus) {
      queryClient.setQueryData(["jimu-account-status"], nextStatus);
    } else {
      await refetchJimuStatus();
    }
  };

  const handleLogout = async () => {
    setIsLoggingOut(true);
    try {
      await jimuAccountApi.logout();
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

  const handleApplyKeyById = async (
    keyId: number,
    successToast?: string,
  ) => {
    setIsApplying(true);
    try {
      await applyKeyAndActivate(keyId, successToast);
    } catch (err) {
      toast.error(extractErrorMessage(err) || "应用 JiMu 密钥失败");
    } finally {
      setIsApplying(false);
    }
  };

  const handleOneClickApply = async () => {
    if (effectiveKeyId == null) return;
    await handleApplyKeyById(effectiveKeyId);
  };

  const handlePickKey = async (keyId: number) => {
    setKeyPopoverOpen(false);
    setSelectedKeyId(keyId);
    if (isJimuActive && jimuStatus?.appliedKeyId === keyId) {
      return;
    }
    await handleApplyKeyById(keyId);
  };

  const handleSelectModel = async (nextModelId: string) => {
    setModelPopoverOpen(false);
    const updated = await selectDefaultModel(nextModelId);
    if (updated && running) {
      setEnhancementsDirty(true);
    }
  };

  const handleSelectLine = async (targetLine: WorkbenchLine) => {
    setSelectedLine(targetLine);
    if (targetLine === "openai") {
      if (officialProvider && !isOfficialActive) {
        await Promise.resolve(onSwitch(officialProvider));
        if (running) {
          setEnhancementsDirty(true);
        }
      }
      return;
    }

    // 切回 JiMu 时仅恢复用户此前已应用过的配置，绝不自动选中或应用新密钥
    if (
      !isJimuActive &&
      Boolean(jimuStatus?.loggedIn && jimuStatus.user) &&
      jimuProvider &&
      jimuStatus?.appliedKeyId != null
    ) {
      await Promise.resolve(onSwitch(jimuProvider));
      if (running) {
        setEnhancementsDirty(true);
      }
    }
  };

  const focusAuthSection = () => {
    setupSectionRef.current?.scrollIntoView({
      behavior: "smooth",
      block: "center",
    });
    const input = document.querySelector<HTMLInputElement>(
      "#jimu-login-email, #jimu-register-email",
    );
    input?.focus();
  };

  const focusKeyPicker = () => {
    setupSectionRef.current?.scrollIntoView({
      behavior: "smooth",
      block: "center",
    });
    setKeyPopoverOpen(true);
  };

  const handleRedetectDesktop = async () => {
    const res = await refetchDesktopStatus();
    if (!res.data?.installed) {
      toast.info("暂未检测到 Codex 客户端，请先完成安装", {
        closeButton: true,
      });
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
  const isJimuKeyReady =
    isJimuActive &&
    (isSelectedKeyCurrentlyApplied || Boolean(jimuStatus?.appliedKeyId));

  const recommendedModelId = useMemo(
    () => pickRecommendedModelId(selectableModels),
    [selectableModels],
  );
  const activeModelDisplay =
    activeModel?.displayName?.trim() || activeModel?.model || "";

  type HeroStage =
    | "not_installed"
    | "running"
    | "need_login"
    | "need_create_key"
    | "need_select_key"
    | "need_enable_official"
    | "ready";

  const heroStage: HeroStage = notInstalled
    ? "not_installed"
    : running
      ? "running"
      : selectedLine === "jimu" && !isJimuLoading && !isLoggedIn
        ? "need_login"
        : selectedLine === "jimu" && isLoggedIn && !isJimuKeyReady
          ? usableKeys.length === 0
            ? "need_create_key"
            : "need_select_key"
          : selectedLine === "openai" && officialProvider && !isOfficialActive
            ? "need_enable_official"
            : "ready";

  const jimuSubText = activeModelDisplay
    ? `已连接 JiMu-API · ${activeModelDisplay}`
    : "已连接 JiMu-API";

  const heroTitle =
    heroStage === "not_installed"
      ? "先安装 Codex 客户端"
      : heroStage === "running"
        ? "Codex 正在运行"
        : heroStage === "need_login"
          ? "先登录 JiMu 账号"
          : heroStage === "need_create_key"
            ? "新建一个 API 密钥"
            : heroStage === "need_select_key"
              ? "选择要使用的 API 密钥"
              : heroStage === "need_enable_official"
                ? "启用 OpenAI 官方账号"
                : "一切就绪，可以开始了";

  const heroSub =
    heroStage === "not_installed"
      ? "安装官方桌面客户端后，即可在这里一键启动"
      : heroStage === "running"
        ? selectedLine === "openai"
          ? "正在使用 OpenAI 官方账号"
          : jimuSubText
        : heroStage === "need_login"
          ? "登录或注册后，选择 API 密钥即可启动 Codex"
          : heroStage === "need_create_key"
            ? "按分组创建并应用密钥后，即可一键启动 Codex"
            : heroStage === "need_select_key"
              ? "选好对应分组的密钥后，即可一键启动 Codex"
              : heroStage === "need_enable_official"
                ? "使用你自己的 ChatGPT Plus / Pro 账号直连"
                : selectedLine === "openai"
                  ? defaultOauthAccount
                    ? `当前使用 OpenAI 官方 · ${defaultOauthAccount.login}`
                    : "当前使用 OpenAI 官方账号"
                  : jimuSubText;

  const steps =
    selectedLine === "openai"
      ? [
          { done: installed, label: installed ? "客户端已安装" : "安装客户端" },
          {
            done: isOfficialActive,
            label: isOfficialActive ? "官方模式已启用" : "启用官方模式",
          },
          {
            done: oauthAccounts.length > 0,
            label: oauthAccounts.length > 0 ? "官方账号已托管" : "登录官方账号",
          },
        ]
      : [
          { done: installed, label: installed ? "客户端已安装" : "安装客户端" },
          { done: isLoggedIn, label: isLoggedIn ? "账号已登录" : "登录账号" },
          { done: isJimuKeyReady, label: isJimuKeyReady ? "密钥已就绪" : "选择密钥" },
        ];

  return (
    <div className="mx-auto flex w-full max-w-[680px] flex-col gap-4 pb-4">
      {/* Hero：Codex 状态与主启动入口 */}
      <section
        aria-label="Codex 状态"
        className="flex flex-col items-center gap-1.5 rounded-[20px] border border-border bg-surface px-7 pb-5 pt-6 text-center shadow-[0_12px_32px_-20px_rgba(24,24,27,0.18)] dark:shadow-[0_12px_32px_-20px_rgba(0,0,0,0.45)]"
      >
        <img
          src={appLogo}
          alt="JiMu_Now"
          draggable={false}
          className="h-[60px] w-[60px] shrink-0 rounded-[14px]"
        />
        <h1 className="m-0 mt-2.5 text-[22px] font-bold tracking-[-0.01em] text-fg-1">
          {heroTitle}
        </h1>
        <p className="m-0 text-[14px] text-fg-3">{heroSub}</p>

        <div className="mt-4 flex flex-wrap justify-center gap-2">
          {heroStage === "not_installed" ? (
            <>
              <Button
                type="button"
                onClick={() => void openChatGptDownloadPage()}
                className="h-12 gap-2.5 rounded-[12px] bg-inverse px-7 text-[15px] font-semibold text-inverse-fg shadow-[0_8px_20px_-10px_rgba(24,24,27,0.6)] hover:bg-inverse-hover"
              >
                <Download className="h-[17px] w-[17px]" strokeWidth={2.4} />
                下载客户端
              </Button>
              <Button
                type="button"
                variant="outline"
                disabled={isDesktopFetching}
                onClick={() => void handleRedetectDesktop()}
                className="h-12 gap-1.5 rounded-[12px] border border-border bg-surface px-[18px] text-[14px] font-medium text-fg-1 hover:bg-subtle"
              >
                {isDesktopFetching && (
                  <Loader2 className="h-4 w-4 animate-spin" />
                )}
                我已安装
              </Button>
            </>
          ) : heroStage === "running" ? (
            <>
              <Button
                type="button"
                variant="outline"
                disabled={isBusy}
                onClick={() => void runAction("restart")}
                className="h-12 gap-2 rounded-[12px] border border-border bg-surface px-[22px] text-[15px] font-semibold text-fg-1 hover:bg-subtle"
              >
                {busyAction === "restart" ? (
                  <Loader2 className="h-4 w-4 animate-spin" />
                ) : (
                  <RotateCw className="h-4 w-4" strokeWidth={2.2} />
                )}
                重启
              </Button>
              <Button
                type="button"
                variant="outline"
                disabled={isBusy}
                onClick={() => void runAction("stop")}
                className="h-12 gap-1.5 rounded-[12px] border border-border bg-surface px-[18px] text-[14px] font-medium text-fg-2 hover:bg-subtle hover:text-fg-1"
              >
                {busyAction === "stop" && (
                  <Loader2 className="h-4 w-4 animate-spin" />
                )}
                停止
              </Button>
            </>
          ) : heroStage === "need_login" ? (
            <Button
              type="button"
              onClick={focusAuthSection}
              className="h-12 gap-2.5 rounded-[12px] bg-inverse px-7 text-[15px] font-semibold text-inverse-fg shadow-[0_8px_20px_-10px_rgba(24,24,27,0.6)] hover:bg-inverse-hover"
            >
              <LogIn className="h-[17px] w-[17px]" strokeWidth={2.2} />
              登录 / 注册账号
            </Button>
          ) : heroStage === "need_create_key" ? (
            <Button
              type="button"
              disabled={isCreatingKey || isApplying}
              onClick={openCreateKeyDialog}
              className="h-12 gap-2.5 rounded-[12px] bg-inverse px-7 text-[15px] font-semibold text-inverse-fg shadow-[0_8px_20px_-10px_rgba(24,24,27,0.6)] hover:bg-inverse-hover"
            >
              <Plus className="h-[17px] w-[17px]" strokeWidth={2.4} />
              新建 API 密钥
            </Button>
          ) : heroStage === "need_select_key" ? (
            <Button
              type="button"
              disabled={isApplying || isCreatingKey}
              onClick={focusKeyPicker}
              className="h-12 gap-2.5 rounded-[12px] bg-inverse px-7 text-[15px] font-semibold text-inverse-fg shadow-[0_8px_20px_-10px_rgba(24,24,27,0.6)] hover:bg-inverse-hover"
            >
              <KeyRound className="h-[17px] w-[17px]" strokeWidth={2.2} />
              去选择 API 密钥
            </Button>
          ) : heroStage === "need_enable_official" && officialProvider ? (
            <Button
              type="button"
              onClick={() => void onSwitch(officialProvider)}
              className="h-12 gap-2.5 rounded-[12px] bg-inverse px-7 text-[15px] font-semibold text-inverse-fg shadow-[0_8px_20px_-10px_rgba(24,24,27,0.6)] hover:bg-inverse-hover"
            >
              <ArrowLeftRight className="h-[17px] w-[17px]" strokeWidth={2.2} />
              启用官方账号
            </Button>
          ) : (
            <Button
              type="button"
              disabled={isBusy}
              onClick={() => void runAction("launch")}
              className="h-12 gap-2.5 rounded-[12px] bg-inverse px-8 text-[15px] font-semibold text-inverse-fg shadow-[0_8px_20px_-10px_rgba(24,24,27,0.6)] hover:bg-inverse-hover"
            >
              {busyAction === "launch" ? (
                <Loader2 className="h-4 w-4 animate-spin" />
              ) : (
                <Play className="h-[15px] w-[15px] fill-current" />
              )}
              一键启动 Codex
            </Button>
          )}
        </div>

        <ol
          aria-label="准备情况"
          className="m-0 mt-4 flex w-full list-none flex-wrap justify-center gap-6 border-t border-border/60 px-0 pb-0 pt-3 text-[13px]"
        >
          {steps.map((step) => (
            <li
              key={step.label}
              className={cn(
                "flex items-center gap-1.5",
                step.done ? "text-fg-2" : "text-fg-3",
              )}
            >
              <span
                aria-hidden="true"
                className={cn(
                  "flex h-4 w-4 shrink-0 items-center justify-center rounded-full",
                  step.done
                    ? "bg-[#10B981]"
                    : "bg-[#D4D4D8] dark:bg-zinc-600",
                )}
              >
                <Check className="h-2.5 w-2.5 text-white" strokeWidth={3.5} />
              </span>
              <span>{step.label}</span>
            </li>
          ))}
        </ol>
      </section>

      {/* 运行中变更提醒条 */}
      {running && enhancementsDirty && (
        <div
          role="status"
          className="flex items-center gap-2.5 rounded-[12px] border border-amber-200 bg-[#FFFBEB] py-2 pe-2 ps-3.5 dark:border-amber-800/70 dark:bg-amber-950/70"
        >
          <span className="min-w-0 flex-1 text-[13px] text-[#78350F] dark:text-amber-100">
            设置已更改，重启 Codex 后生效
          </span>
          <Button
            type="button"
            size="sm"
            disabled={isBusy}
            onClick={() => void runAction("restart")}
            className="h-[30px] gap-1.5 rounded-[8px] bg-inverse px-3 text-[12.5px] font-semibold text-inverse-fg hover:bg-inverse-hover"
          >
            {busyAction === "restart" && (
              <Loader2 className="h-3 w-3 animate-spin" />
            )}
            立即重启
          </Button>
        </div>
      )}

      {/* Setup：单主路径 JiMu-API 设置 / 官方模式面板 */}
      <section
        ref={setupSectionRef}
        aria-label="使用设置"
        className="flex flex-col gap-3.5 rounded-[16px] border border-border bg-surface px-[18px] py-4"
      >
        {selectedLine === "jimu" ? (
          <div className="flex flex-wrap items-center gap-3">
            <div className="min-w-0 flex-1 leading-[1.3]">
              <h2 className="m-0 text-[14px] font-semibold text-fg-1">
                JiMu-API
              </h2>
              <p className="m-0 mt-0.5 truncate text-[12px] text-fg-3">
                {isLoggedIn && jimuStatus?.user
                  ? jimuStatus.user.email || jimuStatus.user.username
                  : "登录账号后选择 API 密钥即可开始"}
              </p>
            </div>

            <div className="ms-auto flex items-center gap-2.5">
              {isLoggedIn && jimuStatus?.user && (
                <>
                  <div className="text-right leading-[1.25]">
                    <span className="block text-[11.5px] text-fg-3">
                      余额 · 今日 {todayCostDisplay}
                    </span>
                    <span className="text-[16px] font-bold tabular-nums text-fg-1">
                      {formatUsdBalance(jimuStatus.user.balance)}
                    </span>
                  </div>
                  <button
                    type="button"
                    onClick={() => setRechargeDialogOpen(true)}
                    className="flex h-8 items-center rounded-[8px] bg-subtle px-3 text-[13px] font-semibold text-fg-1 transition-colors hover:bg-selected"
                  >
                    充值
                  </button>
                </>
              )}
              <DropdownMenu>
                <DropdownMenuTrigger asChild>
                  <button
                    type="button"
                    aria-label="账号与更多"
                    className="flex h-8 w-8 items-center justify-center rounded-[8px] text-fg-3 transition-colors hover:bg-subtle hover:text-fg-1"
                  >
                    <MoreHorizontal className="h-4 w-4" />
                  </button>
                </DropdownMenuTrigger>
                <DropdownMenuContent align="end" className="min-w-[210px]">
                  {isLoggedIn && jimuStatus?.user && (
                    <>
                      <DropdownMenuLabel className="truncate font-normal text-fg-2">
                        {jimuStatus.user.email || jimuStatus.user.username}
                      </DropdownMenuLabel>
                      <DropdownMenuSeparator />
                      <DropdownMenuItem
                        disabled={isJimuFetching}
                        onSelect={() => void refetchJimuStatus()}
                      >
                        <RotateCw
                          className={cn(
                            "mr-2 h-3.5 w-3.5",
                            isJimuFetching && "animate-spin",
                          )}
                        />
                        刷新余额与密钥
                      </DropdownMenuItem>
                    </>
                  )}
                  {officialProvider && (
                    <DropdownMenuItem
                      onSelect={() => void handleSelectLine("openai")}
                    >
                      <ArrowLeftRight className="mr-2 h-3.5 w-3.5" />
                      切换到 OpenAI 官方账号
                    </DropdownMenuItem>
                  )}
                  {jimuProvider && (
                    <>
                      {(isLoggedIn || Boolean(officialProvider)) && (
                        <DropdownMenuSeparator />
                      )}
                      {isJimuActive && onOpenTerminal && (
                        <DropdownMenuItem
                          onSelect={() => onOpenTerminal(jimuProvider)}
                        >
                          <Terminal className="mr-2 h-3.5 w-3.5" />
                          在终端中打开
                        </DropdownMenuItem>
                      )}
                      <DropdownMenuItem onSelect={() => onEdit(jimuProvider)}>
                        <Pencil className="mr-2 h-3.5 w-3.5" />
                        编辑高级配置
                      </DropdownMenuItem>
                    </>
                  )}
                  {isLoggedIn && (
                    <>
                      <DropdownMenuSeparator />
                      <DropdownMenuItem
                        disabled={isLoggingOut}
                        onSelect={() => void handleLogout()}
                        className="text-danger-text focus:text-danger-text"
                      >
                        {isLoggingOut ? (
                          <Loader2 className="mr-2 h-3.5 w-3.5 animate-spin" />
                        ) : (
                          <LogOut className="mr-2 h-3.5 w-3.5" />
                        )}
                        退出登录
                      </DropdownMenuItem>
                    </>
                  )}
                </DropdownMenuContent>
              </DropdownMenu>
            </div>
          </div>
        ) : (
          <div className="flex flex-wrap items-center gap-3">
            <div className="min-w-0 flex-1 leading-[1.3]">
              <h2 className="m-0 text-[14px] font-semibold text-fg-1">
                OpenAI 官方账号
              </h2>
              <p className="m-0 mt-0.5 truncate text-[12px] text-fg-3">
                Plus / Pro 官方直连，无需 API 密钥
              </p>
            </div>
            <Button
              type="button"
              variant="outline"
              size="sm"
              onClick={() => void handleSelectLine("jimu")}
              className="h-8 gap-1.5 rounded-[8px] border-border bg-surface px-3 text-[12.5px] font-semibold text-fg-1 hover:bg-subtle"
            >
              <ArrowLeftRight className="h-3.5 w-3.5" />
              切回 JiMu-API
            </Button>
          </div>
        )}

        {selectedLine === "jimu" ? (
          isLoggedIn && jimuStatus?.user ? (
            <>
              <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                {/* 左侧：API 密钥选择器 */}
                <Popover open={keyPopoverOpen} onOpenChange={setKeyPopoverOpen}>
                  <PopoverTrigger asChild>
                    <button
                      type="button"
                      aria-haspopup="listbox"
                      aria-label="选择 API 密钥"
                      disabled={isApplying || isCreatingKey}
                      className={cn(
                        "flex h-[46px] min-w-0 items-center gap-2.5 rounded-[11px] border bg-surface px-3 text-left text-fg-1 transition-colors hover:bg-subtle disabled:opacity-60",
                        usableKeys.length > 0 && !isJimuKeyReady
                          ? "border-amber-300/80 dark:border-amber-700/70"
                          : "border-border",
                      )}
                    >
                      <span
                        aria-hidden="true"
                        className="flex h-7 w-7 shrink-0 items-center justify-center rounded-[8px] bg-[#FEF3C7] text-[#B45309] dark:bg-amber-950/70 dark:text-amber-300"
                      >
                        <KeyRound className="h-[15px] w-[15px]" strokeWidth={2.2} />
                      </span>
                      <span className="min-w-0 flex-1 leading-[1.25]">
                        <span className="block truncate text-[11.5px] text-fg-3">
                          {usableKeys.length > 0
                            ? !isJimuKeyReady
                              ? `密钥 · ${usableKeys.length} 个可用（待应用）`
                              : `密钥 · ${usableKeys.length} 个可用`
                            : "密钥 · 暂无可用"}
                        </span>
                        <span className="flex min-w-0 items-center gap-1.5 text-[13.5px] font-semibold text-fg-1">
                          {selectedKey ? (
                            <>
                              <span className="truncate">{selectedKey.name}</span>
                              <span className="shrink-0 font-mono text-[12px] font-normal text-fg-3">
                                {selectedKey.keyMasked}
                              </span>
                            </>
                          ) : (
                            <span className="truncate">点击新建 API 密钥</span>
                          )}
                        </span>
                      </span>
                      {isApplying ? (
                        <Loader2 className="h-[15px] w-[15px] shrink-0 animate-spin text-fg-3" />
                      ) : (
                        <ChevronDown
                          aria-hidden="true"
                          className="h-[15px] w-[15px] shrink-0 text-fg-3"
                        />
                      )}
                    </button>
                  </PopoverTrigger>
                  <PopoverContent
                    align="start"
                    className="w-[330px] overflow-hidden rounded-[14px] border-border bg-popover p-0 shadow-v7-md"
                  >
                    <div className="flex items-center justify-between border-b border-border/70 px-3.5 py-2.5">
                      <span className="text-[12.5px] font-semibold text-fg-1">
                        API 密钥
                      </span>
                      <button
                        type="button"
                        disabled={isCreatingKey || isApplying}
                        onClick={() => {
                          setKeyPopoverOpen(false);
                          openCreateKeyDialog();
                        }}
                        className="inline-flex items-center gap-1 rounded-[7px] px-2 py-1 text-[12px] font-medium text-fg-2 transition-colors hover:bg-subtle hover:text-fg-1"
                      >
                        <Plus className="h-3.5 w-3.5" />
                        新建密钥
                      </button>
                    </div>
                    {usableKeys.length > 0 ? (
                      <div
                        role="listbox"
                        aria-label="API 密钥列表"
                        className="max-h-[240px] space-y-0.5 overflow-y-auto p-1.5"
                      >
                        {usableKeys.map((item) => {
                          const isApplied =
                            isJimuActive && jimuStatus?.appliedKeyId === item.id;
                          return (
                            <button
                              key={item.id}
                              type="button"
                              role="option"
                              aria-selected={isApplied}
                              onClick={() => void handlePickKey(item.id)}
                              className={cn(
                                "flex w-full items-center gap-2 rounded-[9px] px-2.5 py-2 text-left transition-colors",
                                isApplied
                                  ? "bg-subtle text-fg-1"
                                  : "text-fg-2 hover:bg-subtle hover:text-fg-1",
                              )}
                            >
                              <div className="min-w-0 flex-1">
                                <div className="flex items-center gap-1.5">
                                  <span className="truncate text-[13px] font-semibold text-fg-1">
                                    {item.name}
                                  </span>
                                  {item.rateMultiplier != null && (
                                    <span className="shrink-0 rounded bg-selected px-1.5 py-[1px] text-[11px] text-fg-2">
                                      {item.rateMultiplier}×
                                    </span>
                                  )}
                                  {item.groupName && (
                                    <span className="truncate rounded bg-selected px-1.5 py-[1px] text-[11px] text-fg-3">
                                      {item.groupName}
                                    </span>
                                  )}
                                </div>
                                <div className="mt-0.5 font-mono text-[11.5px] text-fg-3">
                                  {item.keyMasked}
                                </div>
                              </div>
                              {isApplied && (
                                <Check className="h-4 w-4 shrink-0 text-[#10B981]" />
                              )}
                            </button>
                          );
                        })}
                      </div>
                    ) : (
                      <div className="space-y-2.5 px-3.5 py-4 text-center">
                        <p className="m-0 text-[12.5px] text-fg-2">
                          当前账号下暂无可用密钥
                        </p>
                        <Button
                          type="button"
                          size="sm"
                          onClick={() => {
                            setKeyPopoverOpen(false);
                            openCreateKeyDialog();
                          }}
                          className="h-8 rounded-[8px] bg-inverse px-3 text-[12.5px] font-semibold text-inverse-fg hover:bg-inverse-hover"
                        >
                          <Plus className="mr-1 h-3.5 w-3.5" />
                          新建密钥并应用
                        </Button>
                      </div>
                    )}
                  </PopoverContent>
                </Popover>

                {/* 右侧：模型选择器 */}
                <Popover
                  open={modelPopoverOpen}
                  onOpenChange={setModelPopoverOpen}
                >
                  <PopoverTrigger asChild>
                    <button
                      type="button"
                      aria-haspopup="listbox"
                      aria-label="选择模型"
                      disabled={isUpdatingModel}
                      className="flex h-[46px] min-w-0 items-center gap-2.5 rounded-[11px] border border-border bg-surface px-3 text-left text-fg-1 transition-colors hover:bg-subtle disabled:opacity-60"
                    >
                      <span
                        aria-hidden="true"
                        className="flex h-7 w-7 shrink-0 items-center justify-center rounded-[8px] bg-[#EDE9FE] text-[#6D28D9] dark:bg-violet-950/70 dark:text-violet-300"
                      >
                        <Cpu className="h-[15px] w-[15px]" strokeWidth={2} />
                      </span>
                      <span className="min-w-0 flex-1 leading-[1.25]">
                        <span className="block truncate text-[11.5px] text-fg-3">
                          {!jimuProvider
                            ? "模型 · 未初始化"
                            : selectableModels.length > 0
                              ? `模型 · ${selectableModels.length} 个可选`
                              : "模型 · 未配置"}
                        </span>
                        <span className="block truncate text-[13.5px] font-semibold text-fg-1">
                          {activeModelDisplay || "点击获取或添加模型"}
                        </span>
                      </span>
                      {isUpdatingModel ? (
                        <Loader2 className="h-[15px] w-[15px] shrink-0 animate-spin text-fg-3" />
                      ) : (
                        <ChevronDown
                          aria-hidden="true"
                          className="h-[15px] w-[15px] shrink-0 text-fg-3"
                        />
                      )}
                    </button>
                  </PopoverTrigger>
                  <PopoverContent
                    align="end"
                    className="w-[330px] overflow-hidden rounded-[14px] border-border bg-popover p-0 shadow-v7-md"
                  >
                    <div className="flex items-center justify-between border-b border-border/70 px-3.5 py-2.5">
                      <span className="text-[12.5px] font-semibold text-fg-1">
                        模型列表
                      </span>
                      <button
                        type="button"
                        onClick={() => {
                          setModelPopoverOpen(false);
                          setModelsDialogOpen(true);
                        }}
                        className="inline-flex items-center gap-1 rounded-[7px] px-2 py-1 text-[12px] font-medium text-fg-2 transition-colors hover:bg-subtle hover:text-fg-1"
                      >
                        <SlidersHorizontal className="h-3.5 w-3.5" />
                        获取 / 编辑
                      </button>
                    </div>
                    {selectableModels.length > 0 ? (
                      <div
                        role="listbox"
                        aria-label="模型选项"
                        className="max-h-[240px] space-y-0.5 overflow-y-auto p-1.5"
                      >
                        {selectableModels.map((item) => {
                          const selected = item.model === activeModelId;
                          const isRecommended = item.model === recommendedModelId;
                          const title = item.displayName?.trim() || item.model;
                          const contextLabel = formatContextCompact(
                            item.contextWindow,
                          );
                          const reasoningLabel = getCompactReasoningSummary(
                            item.reasoningLevels,
                          );
                          return (
                            <button
                              key={item.model}
                              type="button"
                              role="option"
                              aria-selected={selected}
                              onClick={() => void handleSelectModel(item.model)}
                              className={cn(
                                "flex w-full items-center gap-2 rounded-[9px] px-2.5 py-2 text-left transition-colors",
                                selected
                                  ? "bg-subtle text-fg-1"
                                  : "text-fg-2 hover:bg-subtle hover:text-fg-1",
                              )}
                            >
                              <div className="min-w-0 flex-1">
                                <div className="flex flex-wrap items-center gap-1.5">
                                  <span className="truncate text-[13px] font-semibold text-fg-1">
                                    {title}
                                  </span>
                                  {isRecommended && (
                                    <span className="rounded bg-[#ECFDF5] px-1.5 py-[1px] text-[11px] font-medium text-[#059669] dark:bg-emerald-950/70 dark:text-emerald-300">
                                      推荐
                                    </span>
                                  )}
                                  {contextLabel !== "—" && (
                                    <span className="rounded bg-selected px-1.5 py-[1px] font-mono text-[11px] tabular-nums text-fg-2">
                                      {contextLabel} 上下文
                                    </span>
                                  )}
                                  {reasoningLabel && (
                                    <span className="rounded bg-selected px-1.5 py-[1px] text-[11px] text-fg-2">
                                      深度思考
                                    </span>
                                  )}
                                </div>
                                {title !== item.model && (
                                  <div className="mt-0.5 truncate font-mono text-[11.5px] text-fg-3">
                                    {item.model}
                                  </div>
                                )}
                              </div>
                              {selected && (
                                <Check className="h-4 w-4 shrink-0 text-[#10B981]" />
                              )}
                            </button>
                          );
                        })}
                      </div>
                    ) : (
                      <div className="px-3.5 py-4 text-center text-[12.5px] text-fg-3">
                        暂未配置可选模型
                      </div>
                    )}
                    <div className="border-t border-border/70 p-1.5">
                      <button
                        type="button"
                        onClick={() => {
                          setModelPopoverOpen(false);
                          setModelsDialogOpen(true);
                        }}
                        className="flex w-full items-center justify-center gap-1.5 rounded-[8px] py-1.5 text-[12.5px] font-medium text-fg-2 transition-colors hover:bg-subtle hover:text-fg-1"
                      >
                        <SlidersHorizontal className="h-3.5 w-3.5" />
                        获取或编辑模型列表…
                      </button>
                    </div>
                  </PopoverContent>
                </Popover>
              </div>

              {!isSelectedKeyCurrentlyApplied && (
                <div className="flex flex-wrap items-center justify-between gap-2 rounded-[11px] border border-border/80 bg-muted/45 px-3.5 py-2.5 text-[12.5px]">
                  <span className="text-fg-2">
                    {usableKeys.length === 0
                      ? "当前账号暂无可用密钥，可直接新建专属 Codex 密钥。"
                      : isJimuActive
                        ? "已选新密钥，点击右侧按钮立即应用。"
                        : "当前使用其他线路，点击右侧按钮应用 JiMu 密钥。"}
                  </span>
                  {usableKeys.length > 0 ? (
                    <Button
                      type="button"
                      size="sm"
                      disabled={isApplying || effectiveKeyId == null}
                      onClick={() => void handleOneClickApply()}
                      className="h-7 gap-1 rounded-[8px] bg-inverse px-3 text-[12px] font-semibold text-inverse-fg hover:bg-inverse-hover"
                    >
                      {isApplying && (
                        <Loader2 className="h-3 w-3 animate-spin" />
                      )}
                      一键应用
                    </Button>
                  ) : (
                    <Button
                      type="button"
                      size="sm"
                      disabled={isCreatingKey || isApplying}
                      onClick={openCreateKeyDialog}
                      className="h-7 gap-1 rounded-[8px] bg-inverse px-3 text-[12px] font-semibold text-inverse-fg hover:bg-inverse-hover"
                    >
                      新建并应用
                    </Button>
                  )}
                </div>
              )}
            </>
          ) : (
            <div className="-mx-[18px] -mb-4 overflow-hidden rounded-b-[16px]">
              <JimuAuthPanel
                embedded
                isJimuLoading={isJimuLoading}
                jimuStatusError={jimuStatusError}
                jimuProvider={jimuProvider}
                isJimuActive={isJimuActive}
                onSwitch={onSwitch}
                onOpenWebsite={onOpenWebsite}
                onOpenModelsDialog={() => setModelsDialogOpen(true)}
                onAuthSuccess={handleAuthSuccess}
              />
            </div>
          )
        ) : (
          <div className="space-y-3">
            <div className="flex min-h-[46px] flex-wrap items-center gap-3 rounded-[11px] border border-border py-1.5 pe-2 ps-3.5">
              <div className="min-w-0 flex-1">
                <span className="text-[13.5px] font-semibold text-fg-1">
                  {defaultOauthAccount
                    ? defaultOauthAccount.login
                    : "使用 ChatGPT 账号"}
                </span>
                <span className="ms-2 text-[12.5px] text-fg-3">
                  {oauthAccounts.length > 0
                    ? `已接入 ${oauthAccounts.length} 个托管 ChatGPT 账号`
                    : "Plus / Pro 官方直连，不需要密钥"}
                </span>
              </div>
              <div className="flex shrink-0 items-center gap-1.5">
                {officialProvider && !isOfficialActive && (
                  <Button
                    type="button"
                    size="sm"
                    onClick={() => void onSwitch(officialProvider)}
                    className="h-8 rounded-[8px] bg-inverse px-3 text-[12.5px] font-semibold text-inverse-fg hover:bg-inverse-hover"
                  >
                    启用官方线路
                  </Button>
                )}
                <button
                  type="button"
                  disabled={isOauthAdding}
                  onClick={() => addOauthAccount()}
                  className="flex h-8 items-center gap-1.5 rounded-[8px] bg-subtle px-3 text-[13px] font-semibold text-fg-1 transition-colors hover:bg-selected disabled:opacity-50"
                >
                  {isOauthAdding && (
                    <Loader2 className="h-3.5 w-3.5 animate-spin" />
                  )}
                  {oauthAccounts.length > 0 ? "添加账号" : "登录账号"}
                </button>
              </div>
            </div>

            {oauthAccounts.length > 1 && (
              <div className="space-y-1.5">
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
              <div className="flex items-center justify-between gap-2 rounded-[10px] border border-border bg-muted/45 px-3 py-2 text-[13px] text-fg-2">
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
              <div className="flex items-center justify-between gap-2 rounded-[10px] bg-danger-soft px-3 py-2 text-[13px] text-danger-text">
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
        )}
      </section>

      {/* 常用功能：中文界面 & AI 生图 */}
      <CodexEnhancementsSection />

      <CodexModelsDialog
        open={modelsDialogOpen}
        onOpenChange={setModelsDialogOpen}
        provider={jimuProvider}
        appId={appId}
        providerLabel="JiMu-API"
        fetchedModels={fetchedModels}
        isFetchingModels={isFetchingModels}
        onFetchModels={fetchModels}
        onSaved={() => {
          if (running) {
            setEnhancementsDirty(true);
          }
        }}
      />

      <JimuRechargeDialog
        open={rechargeDialogOpen}
        onOpenChange={setRechargeDialogOpen}
        currentBalanceText={formatUsdBalance(jimuStatus?.user?.balance)}
        onPaid={() => refetchJimuStatus()}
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
