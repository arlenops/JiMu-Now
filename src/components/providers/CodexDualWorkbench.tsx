import { useEffect, useMemo, useState, type ReactNode } from "react";
import {
  Check,
  Eye,
  EyeOff,
  KeyRound,
  Loader2,
  LogOut,
  Pencil,
  Plus,
  RefreshCw,
  Terminal,
  UserCheck,
  Wallet,
} from "lucide-react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { toast } from "@/lib/toast";
import { cn } from "@/lib/utils";
import type { Provider } from "@/types";
import type { AppMode } from "@/types/proxy";
import {
  jimuAccountApi,
  providersApi,
  type AppId,
  type JimuAccountStatus,
  type JimuApiKeySummary,
  type JimuGroup,
} from "@/lib/api";
import { extractErrorMessage } from "@/utils/errorUtils";
import { extractProviderBaseUrl } from "@/utils/codexConfigUtils";
import { CODEX_OFFICIAL_PROVIDER_ID } from "@/utils/providerCapabilities";
import { ProviderIconBox } from "@/components/ProviderIconBox";
import { Button } from "@/components/ui/button";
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
import {
  ProviderList,
  type SwitchModeProps,
} from "@/components/providers/ProviderList";

const JIMU_SITE_URL = "https://api.jimu88.com";
const OPENAI_OFFICIAL_URL = "https://chatgpt.com/codex";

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

function selectPreferredGroups(groups: JimuGroup[]): JimuGroup[] {
  const openaiGroups = groups.filter(
    (g) => g.platform.trim().toLowerCase() === "openai",
  );
  return openaiGroups.length > 0 ? openaiGroups : groups;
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

interface WorkbenchCardFrameProps {
  icon: string;
  title: string;
  subtitle: string;
  badgeText?: string;
  isActive: boolean;
  onOpenWebsite: () => void;
  onEdit?: () => void;
  onOpenTerminal?: () => void;
  children: ReactNode;
  footer: ReactNode;
}

function WorkbenchCardFrame({
  icon,
  title,
  subtitle,
  badgeText,
  isActive,
  onOpenWebsite,
  onEdit,
  onOpenTerminal,
  children,
  footer,
}: WorkbenchCardFrameProps) {
  return (
    <section
      className={cn(
        "flex flex-col justify-between rounded-panel border p-5 transition-[border-color,box-shadow,background-color] duration-150",
        isActive
          ? "border-direct-border bg-direct-soft shadow-v7-sm"
          : "border-border bg-surface hover:border-border-strong",
      )}
    >
      <div>
        <div className="flex items-start justify-between gap-3">
          <div className="flex min-w-0 items-center gap-3">
            <ProviderIconBox
              icon={icon}
              name={title}
              className="bg-transparent text-fg-1"
              fallbackClassName="bg-transparent text-fg-2"
            />
            <div className="min-w-0">
              <div className="flex flex-wrap items-center gap-1.5">
                <h3 className="m-0 truncate text-strong text-fg-1">{title}</h3>
                {badgeText && (
                  <span className="inline-flex items-center rounded bg-subtle px-1.5 py-0.5 text-caption font-medium text-fg-2">
                    {badgeText}
                  </span>
                )}
                {isActive && (
                  <span className="inline-flex items-center gap-1 rounded bg-direct-solid/15 px-1.5 py-0.5 text-caption font-medium text-direct-text">
                    <span className="h-1.5 w-1.5 rounded-full bg-direct-solid" />
                    使用中
                  </span>
                )}
              </div>
              <button
                type="button"
                onClick={onOpenWebsite}
                className="mt-0.5 block max-w-full truncate text-left text-caption text-fg-2 decoration-border-strong underline-offset-[3px] hover:underline"
                title={subtitle}
              >
                {subtitle}
              </button>
            </div>
          </div>

          <div className="flex shrink-0 items-center gap-1">
            {isActive && onOpenTerminal && (
              <HoverTip content="打开终端启动 Codex">
                <Button
                  type="button"
                  variant="quiet"
                  size="icon-compact"
                  onClick={onOpenTerminal}
                  aria-label="打开终端"
                >
                  <Terminal className="h-4 w-4" />
                </Button>
              </HoverTip>
            )}
            {onEdit && (
              <HoverTip content="编辑配置">
                <Button
                  type="button"
                  variant="quiet"
                  size="icon-compact"
                  onClick={onEdit}
                  aria-label="编辑配置"
                >
                  <Pencil className="h-4 w-4" />
                </Button>
              </HoverTip>
            )}
          </div>
        </div>

        <div className="mt-4 space-y-3">{children}</div>
      </div>

      <div className="mt-5 border-t border-border/60 pt-4">{footer}</div>
    </section>
  );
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
  onDuplicate: (provider: Provider) => void;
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
  isLoading = false,
  onSwitch,
  onEdit,
  onDelete,
  onDuplicate,
  onConfigureUsage,
  onOpenWebsite,
  onOpenTerminal,
  onCreate,
  searchOpen,
  onSearchOpenChange,
  searchSlot,
  switchMode,
}: CodexDualWorkbenchProps) {
  const queryClient = useQueryClient();

  const { officialProvider, jimuProvider, extraProviders } = useMemo(() => {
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
    const extras: Record<string, Provider> = {};
    for (const p of entries) {
      if (p.id !== official?.id && p.id !== jimu?.id) {
        extras[p.id] = p;
      }
    }
    return {
      officialProvider: official,
      jimuProvider: jimu,
      extraProviders: extras,
    };
  }, [providers]);

  const activeDirectId =
    activeMode === "direct" ? (directId ?? currentProviderId) : null;
  const isJimuActive = Boolean(jimuProvider && activeDirectId === jimuProvider.id);
  const isOfficialActive = Boolean(
    officialProvider && activeDirectId === officialProvider.id,
  );

  // ── 左侧：JiMu-API 账号会话与密钥 ──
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

  const usableKeys = useMemo(() => {
    const all = jimuStatus?.keys ?? [];
    return all.filter((k) => k.status.trim().toLowerCase() === "active");
  }, [jimuStatus?.keys]);

  const preferredGroups = useMemo(
    () => selectPreferredGroups(jimuStatus?.groups ?? []),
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
    if (preferredGroups.length === 0) {
      setSelectedGroupId(null);
      return;
    }
    setSelectedGroupId((prev) => {
      if (prev != null && preferredGroups.some((g) => g.id === prev)) {
        return prev;
      }
      return preferredGroups[0].id;
    });
  }, [preferredGroups]);

  const effectiveKeyId = selectedKeyId ?? usableKeys[0]?.id ?? null;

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
      await queryClient.invalidateQueries({ queryKey: ["jimu-account-status"] });
      toast.success("已退出 JiMu 账号", { closeButton: true });
    } catch (err) {
      toast.error(extractErrorMessage(err) || "退出登录失败");
    } finally {
      setIsLoggingOut(false);
    }
  };

  const handleCreateKey = async (andApply: boolean) => {
    setIsCreatingKey(true);
    try {
      const created = await jimuAccountApi.createKey(
        "JiMu_Now Codex",
        selectedGroupId ?? undefined,
      );
      setSelectedKeyId(created.id);
      if (andApply) {
        await applyKeyAndActivate(created.id);
      } else {
        await queryClient.invalidateQueries({
          queryKey: ["jimu-account-status"],
        });
        toast.success(`已新建密钥：${created.name}`, { closeButton: true });
      }
    } catch (err) {
      toast.error(extractErrorMessage(err) || "创建 JiMu 密钥失败");
    } finally {
      setIsCreatingKey(false);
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

  // ── 右侧：OpenAI 官方账号与一键切换 ──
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

  const jimuBody = jimuStatus?.loggedIn && jimuStatus.user ? (
    <>
      <div className="flex flex-wrap items-center justify-between gap-2 rounded-control border border-border bg-subtle/60 px-3 py-2.5">
        <div className="min-w-0">
          <div className="flex items-center gap-1.5 text-body font-medium text-fg-1">
            <UserCheck className="h-3.5 w-3.5 shrink-0 text-direct-text" />
            <span className="truncate">
              {jimuStatus.user.username || jimuStatus.user.email}
            </span>
          </div>
          {jimuStatus.user.username && (
            <div className="mt-0.5 truncate text-caption text-fg-2">
              {jimuStatus.user.email}
            </div>
          )}
        </div>

        <div className="flex shrink-0 items-center gap-1.5">
          <span className="inline-flex items-center gap-1 rounded-full bg-surface px-2 py-0.5 text-caption font-medium text-fg-1 ring-1 ring-border">
            <Wallet className="h-3 w-3 text-fg-2" />$
            {Number(jimuStatus.user.balance ?? 0).toFixed(2)}
          </span>
          <HoverTip content="刷新账户与密钥">
            <Button
              type="button"
              variant="quiet"
              size="icon-compact"
              disabled={isJimuFetching}
              onClick={() => void refetchJimuStatus()}
              aria-label="刷新账户与密钥"
            >
              <RefreshCw
                className={cn("h-3.5 w-3.5", isJimuFetching && "animate-spin")}
              />
            </Button>
          </HoverTip>
          <HoverTip content="退出 JiMu 账号">
            <Button
              type="button"
              variant="quiet"
              size="icon-compact"
              disabled={isLoggingOut}
              onClick={() => void handleLogout()}
              aria-label="退出登录"
            >
              <LogOut className="h-3.5 w-3.5" />
            </Button>
          </HoverTip>
        </div>
      </div>

      {usableKeys.length > 0 ? (
        <div className="space-y-2">
          <div className="flex items-center justify-between">
            <Label
              htmlFor="jimu-key-select"
              className="text-caption font-medium text-fg-2"
            >
              自动拉取的可用密钥（{usableKeys.length}）
            </Label>
            <button
              type="button"
              disabled={isCreatingKey || isApplying}
              onClick={() => void handleCreateKey(false)}
              className="inline-flex items-center gap-1 text-caption font-medium text-action-text hover:underline disabled:opacity-50"
            >
              {isCreatingKey ? (
                <Loader2 className="h-3 w-3 animate-spin" />
              ) : (
                <Plus className="h-3 w-3" />
              )}
              新建密钥
            </button>
          </div>
          <Select
            value={effectiveKeyId != null ? String(effectiveKeyId) : undefined}
            onValueChange={(val) => setSelectedKeyId(Number(val))}
          >
            <SelectTrigger id="jimu-key-select">
              <SelectValue placeholder="选择一个 JiMu 密钥" />
            </SelectTrigger>
            <SelectContent>
              {usableKeys.map((item) => (
                <SelectItem key={item.id} value={String(item.id)}>
                  <div className="flex items-center gap-2">
                    <span className="font-medium">{item.name}</span>
                    <span className="font-mono text-caption text-fg-2">
                      {item.keyMasked}
                    </span>
                    {item.groupName && (
                      <span className="rounded bg-subtle px-1.5 py-0.5 text-[11px] text-fg-2">
                        {item.groupName}
                        {item.rateMultiplier ? ` · ${item.rateMultiplier}x` : ""}
                      </span>
                    )}
                  </div>
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
          {jimuStatus.appliedKeyMasked && (
            <p className="text-caption text-fg-2">
              本地已写入密钥：
              <span className="font-mono text-fg-1">
                {jimuStatus.appliedKeyMasked}
              </span>
            </p>
          )}
        </div>
      ) : (
        <div className="space-y-2.5 rounded-control border border-dashed border-border-strong bg-subtle/40 p-3">
          <div className="flex items-center gap-2 text-body font-medium text-fg-1">
            <KeyRound className="h-4 w-4 text-fg-2" />
            当前账号下暂无可用 API 密钥
          </div>
          <p className="text-caption text-fg-2">
            点击下方按钮可自动为你创建专属 Codex 密钥并立即应用生效。
          </p>
          {preferredGroups.length > 1 && (
            <div className="space-y-1">
              <Label
                htmlFor="jimu-group-select"
                className="text-caption text-fg-2"
              >
                选择分组
              </Label>
              <Select
                value={
                  selectedGroupId != null ? String(selectedGroupId) : undefined
                }
                onValueChange={(val) => setSelectedGroupId(Number(val))}
              >
                <SelectTrigger id="jimu-group-select">
                  <SelectValue placeholder="选择可用分组" />
                </SelectTrigger>
                <SelectContent>
                  {preferredGroups.map((g) => (
                    <SelectItem key={g.id} value={String(g.id)}>
                      {g.name}
                      {g.rateMultiplier ? ` (${g.rateMultiplier}x)` : ""}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </div>
          )}
        </div>
      )}
    </>
  ) : (
    <form onSubmit={(e) => void handleLoginSubmit(e)} className="space-y-3">
      {!requires2fa ? (
        <>
          <div className="space-y-1.5">
            <Label htmlFor="jimu-login-email" className="text-caption">
              JiMu 账号邮箱
            </Label>
            <Input
              id="jimu-login-email"
              type="email"
              placeholder="例如 name@qq.com"
              value={email}
              onChange={(e) => setEmail(e.target.value)}
              disabled={isLoggingIn}
              required
            />
          </div>
          <div className="space-y-1.5">
            <Label htmlFor="jimu-login-password" className="text-caption">
              登录密码
            </Label>
            <div className="relative">
              <Input
                id="jimu-login-password"
                type={showPassword ? "text" : "password"}
                placeholder="输入 JiMu-API 账号密码"
                className="pr-9"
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
        </>
      ) : (
        <div className="space-y-2">
          <p className="text-caption text-fg-2">
            账号 <span className="font-medium text-fg-1">{userEmailMasked}</span>{" "}
            开启了两步验证，请输入动态验证码：
          </p>
          <Input
            type="text"
            inputMode="numeric"
            placeholder="6 位两步验证码"
            value={totpCode}
            onChange={(e) => setTotpCode(e.target.value)}
            disabled={isLoggingIn}
            required
          />
          <button
            type="button"
            onClick={() => {
              setRequires2fa(false);
              setTotpCode("");
              setAuthError(null);
            }}
            className="text-caption text-fg-2 underline-offset-2 hover:underline"
          >
            返回重新输入账号密码
          </button>
        </div>
      )}

      {(authError || jimuStatusError) && (
        <p className="rounded-control bg-danger-soft px-2.5 py-1.5 text-caption text-danger-text">
          {authError ||
            extractErrorMessage(jimuStatusError) ||
            "读取登录状态失败"}
        </p>
      )}

      <Button
        type="submit"
        variant="solid"
        size="regular"
        className="w-full"
        disabled={isLoggingIn || isJimuLoading}
      >
        {isLoggingIn ? (
          <>
            <Loader2 className="h-4 w-4 animate-spin" />
            正在登录并拉取密钥...
          </>
        ) : requires2fa ? (
          "验证并登录"
        ) : (
          "登录 JiMu 账号并自动拉取密钥"
        )}
      </Button>
    </form>
  );

  const jimuFooter =
    jimuStatus?.loggedIn && jimuStatus.user ? (
      <div className="flex flex-wrap items-center gap-2">
        {usableKeys.length > 0 ? (
          isSelectedKeyCurrentlyApplied ? (
            <Button
              type="button"
              variant="neutral"
              size="regular"
              className="flex-1"
              disabled
            >
              <Check className="h-4 w-4 text-direct-text" />
              当前密钥已应用 · 使用中
            </Button>
          ) : (
            <Button
              type="button"
              variant="direct"
              size="regular"
              className="flex-1"
              disabled={isApplying || effectiveKeyId == null}
              onClick={() => void handleOneClickApply()}
            >
              {isApplying && <Loader2 className="h-4 w-4 animate-spin" />}
              {isJimuActive ? "切换此密钥并应用" : "一键应用到 Codex"}
            </Button>
          )
        ) : (
          <Button
            type="button"
            variant="direct"
            size="regular"
            className="flex-1"
            disabled={isCreatingKey || isApplying}
            onClick={() => void handleCreateKey(true)}
          >
            {(isCreatingKey || isApplying) && (
              <Loader2 className="h-4 w-4 animate-spin" />
            )}
            一键创建 JiMu 密钥并应用
          </Button>
        )}
      </div>
    ) : (
      <div className="flex flex-wrap items-center justify-between gap-2 text-caption text-fg-2">
        <div className="flex items-center gap-3">
          {onCreate && (
            <button
              type="button"
              onClick={onCreate}
              className="hover:text-fg-1 hover:underline"
            >
              手动填写 Key
            </button>
          )}
          <button
            type="button"
            onClick={() => onOpenWebsite(JIMU_SITE_URL)}
            className="hover:text-fg-1 hover:underline"
          >
            注册 / 充值
          </button>
        </div>
        {jimuProvider && !isJimuActive && (
          <Button
            type="button"
            variant="neutral"
            size="compact"
            onClick={() => void onSwitch(jimuProvider)}
          >
            使用本地已有配置
          </Button>
        )}
      </div>
    );

  const officialBody = (
    <>
      <div className="rounded-control border border-border bg-subtle/60 p-3">
        <div className="flex items-center justify-between gap-2">
          <div className="min-w-0">
            <div className="text-body font-medium text-fg-1">
              {defaultOauthAccount
                ? defaultOauthAccount.login
                : "本机 ChatGPT / Codex 登录"}
            </div>
            <div className="mt-0.5 text-caption text-fg-2">
              {oauthAccounts.length > 0
                ? `已接入 ${oauthAccounts.length} 个托管 ChatGPT 账号`
                : "复用本地 Codex 官方凭据，或下方登录新账号"}
            </div>
          </div>

          <Button
            type="button"
            variant="neutral"
            size="compact"
            disabled={isOauthAdding}
            onClick={() => addOauthAccount()}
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
          <div className="mt-3 space-y-1">
            <Label
              htmlFor="codex-official-account-select"
              className="text-caption text-fg-2"
            >
              默认官方账号
            </Label>
            <Select
              value={defaultOauthAccount?.id}
              onValueChange={(val) => setDefaultOauthAccount(val)}
              disabled={isSettingDefaultAccount}
            >
              <SelectTrigger id="codex-official-account-select">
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
          <div className="mt-3 flex items-center justify-between gap-2 rounded-control bg-surface px-2.5 py-2 text-caption text-fg-2 ring-1 ring-border">
            <span className="flex items-center gap-1.5">
              <Loader2 className="h-3.5 w-3.5 animate-spin text-action-text" />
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
          <div className="mt-2.5 flex items-center justify-between gap-2 rounded-control bg-danger-soft px-2.5 py-1.5 text-caption text-danger-text">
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

      <p className="text-caption leading-relaxed text-fg-2">
        使用官方 ChatGPT Plus / Pro 或 OpenAI 官方通道直连 Codex，支持随时与左侧
        JiMu-API 一键互切。
      </p>
    </>
  );

  const officialFooter = officialProvider ? (
    isOfficialActive ? (
      <div className="flex items-center gap-2">
        <Button
          type="button"
          variant="neutral"
          size="regular"
          className="flex-1"
          disabled
        >
          <Check className="h-4 w-4 text-direct-text" />
          当前正使用 OpenAI 官方
        </Button>
        {onOpenTerminal && (
          <Button
            type="button"
            variant="quiet"
            size="regular"
            onClick={() => onOpenTerminal(officialProvider)}
          >
            <Terminal className="h-4 w-4" />
            终端
          </Button>
        )}
      </div>
    ) : (
      <Button
        type="button"
        variant="direct"
        size="regular"
        className="w-full"
        onClick={() => void onSwitch(officialProvider)}
      >
        一键切换到 OpenAI 官方
      </Button>
    )
  ) : (
    <Button
      type="button"
      variant="neutral"
      size="regular"
      className="w-full"
      onClick={onCreate}
    >
      添加 OpenAI 官方预设
    </Button>
  );

  const hasExtraProviders = Object.keys(extraProviders).length > 0;

  return (
    <div className="space-y-6">
      <div className="grid grid-cols-1 gap-4 lg:grid-cols-2">
        <WorkbenchCardFrame
          icon="jimu"
          title="JiMu-API 中转站"
          subtitle={JIMU_SITE_URL}
          badgeText="中转"
          isActive={isJimuActive}
          onOpenWebsite={() => onOpenWebsite(JIMU_SITE_URL)}
          onEdit={jimuProvider ? () => onEdit(jimuProvider) : undefined}
          onOpenTerminal={
            jimuProvider && onOpenTerminal
              ? () => onOpenTerminal(jimuProvider)
              : undefined
          }
          footer={jimuFooter}
        >
          {jimuBody}
        </WorkbenchCardFrame>

        <WorkbenchCardFrame
          icon="openai"
          title="OpenAI Official"
          subtitle={OPENAI_OFFICIAL_URL}
          badgeText="官方"
          isActive={isOfficialActive}
          onOpenWebsite={() =>
            onOpenWebsite(officialProvider?.websiteUrl || OPENAI_OFFICIAL_URL)
          }
          onEdit={officialProvider ? () => onEdit(officialProvider) : undefined}
          onOpenTerminal={
            officialProvider && onOpenTerminal
              ? () => onOpenTerminal(officialProvider)
              : undefined
          }
          footer={officialFooter}
        >
          {officialBody}
        </WorkbenchCardFrame>
      </div>

      {hasExtraProviders && (
        <div className="space-y-2">
          <div className="text-caption font-medium text-fg-2">
            其他已导入或手动配置项
          </div>
          <ProviderList
            providers={extraProviders}
            currentProviderId={currentProviderId}
            appId={appId}
            isLoading={isLoading}
            onSwitch={(provider) => void onSwitch(provider)}
            onEdit={onEdit}
            onDelete={onDelete}
            onDuplicate={onDuplicate}
            onConfigureUsage={onConfigureUsage}
            onOpenWebsite={onOpenWebsite}
            onOpenTerminal={onOpenTerminal}
            onCreate={onCreate}
            searchOpen={searchOpen}
            onSearchOpenChange={onSearchOpenChange}
            searchSlot={searchSlot}
            switchMode={switchMode}
          />
        </div>
      )}
    </div>
  );
}
