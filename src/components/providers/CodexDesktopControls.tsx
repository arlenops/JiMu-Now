import { useCallback, useEffect, useRef } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import {
  CircleAlert,
  Download,
  Loader2,
  Monitor,
  Play,
  RotateCw,
  Square,
} from "lucide-react";
import { toast } from "@/lib/toast";
import {
  codexDesktopApi,
  settingsApi,
  type CodexDesktopStatus,
} from "@/lib/api";
import { isMac, isWindows } from "@/lib/platform";
import { extractErrorMessage } from "@/utils/errorUtils";
import { cn } from "@/lib/utils";
import { Button } from "@/components/ui/button";
import { HoverTip } from "@/components/ui/hover-tip";

export const CODEX_DESKTOP_STATUS_QUERY_KEY = ["codex-desktop-status"] as const;
export const CODEX_IMAGE_ENHANCEMENT_STATUS_QUERY_KEY = [
  "codex-image-enhancement-status",
] as const;
export const CODEX_IMAGE_MCP_CONFIG_QUERY_KEY = [
  "codex-image-mcp-config",
] as const;

const CODEX_ENHANCEMENTS_DIRTY_QUERY_KEY = [
  "codex-enhancements-dirty",
] as const;
const CODEX_DESKTOP_BUSY_QUERY_KEY = ["codex-desktop-busy"] as const;

export const CHATGPT_DOWNLOAD_URL_MACOS =
  "https://persistent.oaistatic.com/codex-app-prod/ChatGPT.dmg";
export const CHATGPT_DOWNLOAD_URL_WINDOWS =
  "https://apps.microsoft.com/detail/9PLM9XGG6VKS";
export const CHATGPT_DOWNLOAD_URL_FALLBACK = "https://chatgpt.com/download";

/** 按当前运行平台返回官方 ChatGPT / Codex 桌面客户端下载页或安装包地址。 */
export function getChatGptDownloadUrl(
  platform: { mac: boolean; windows: boolean } = {
    mac: isMac(),
    windows: isWindows(),
  },
): string {
  if (platform.windows) {
    return CHATGPT_DOWNLOAD_URL_WINDOWS;
  }
  if (platform.mac) {
    return CHATGPT_DOWNLOAD_URL_MACOS;
  }
  return CHATGPT_DOWNLOAD_URL_FALLBACK;
}

/** 按当前运行平台打开官方 ChatGPT / Codex 桌面客户端下载页或安装包。 */
export async function openChatGptDownloadPage(): Promise<void> {
  try {
    await settingsApi.openExternal(getChatGptDownloadUrl());
  } catch (error) {
    toast.error(extractErrorMessage(error) || "打开下载链接失败", {
      closeButton: true,
    });
  }
}

type CodexDesktopAction = "launch" | "restart" | "stop";

const ACTION_ERROR_FALLBACK: Record<CodexDesktopAction, string> = {
  launch: "启动 Codex 失败",
  restart: "重启 Codex 失败",
  stop: "停止 Codex 失败",
};

/** 订阅本机 Codex 桌面端运行状态（每 4 秒轮询一次）。 */
export function useCodexDesktopStatus(enabled = true) {
  return useQuery({
    queryKey: CODEX_DESKTOP_STATUS_QUERY_KEY,
    queryFn: () => codexDesktopApi.getStatus(),
    refetchInterval: 4000,
    retry: false,
    enabled,
  });
}

/** 共享“客户端增强配置在 Codex 运行期间已变更、需要重启生效”的脏状态。 */
export function useCodexEnhancementsDirty() {
  const queryClient = useQueryClient();
  const { data: dirty = false } = useQuery<boolean>({
    queryKey: CODEX_ENHANCEMENTS_DIRTY_QUERY_KEY,
    queryFn: () =>
      queryClient.getQueryData<boolean>(CODEX_ENHANCEMENTS_DIRTY_QUERY_KEY) ??
      false,
    initialData: false,
    staleTime: Infinity,
    gcTime: Infinity,
  });

  const setDirty = useCallback(
    (next: boolean) => {
      queryClient.setQueryData(CODEX_ENHANCEMENTS_DIRTY_QUERY_KEY, next);
    },
    [queryClient],
  );

  return [dirty, setDirty] as const;
}

/** 共享触发本机 Codex 启动 / 重启 / 停止操作的状态与动作封装。 */
export function useCodexDesktopAction() {
  const queryClient = useQueryClient();
  const [, setEnhancementsDirty] = useCodexEnhancementsDirty();

  const { data: busyAction = null } = useQuery<CodexDesktopAction | null>({
    queryKey: CODEX_DESKTOP_BUSY_QUERY_KEY,
    queryFn: () =>
      queryClient.getQueryData<CodexDesktopAction | null>(
        CODEX_DESKTOP_BUSY_QUERY_KEY,
      ) ?? null,
    initialData: null,
    staleTime: Infinity,
    gcTime: Infinity,
  });

  const runAction = useCallback(
    async (action: CodexDesktopAction) => {
      const currentBusy = queryClient.getQueryData<CodexDesktopAction | null>(
        CODEX_DESKTOP_BUSY_QUERY_KEY,
      );
      if (currentBusy) return;

      queryClient.setQueryData(CODEX_DESKTOP_BUSY_QUERY_KEY, action);
      try {
        let nextStatus: CodexDesktopStatus;
        if (action === "launch") {
          nextStatus = await codexDesktopApi.launch();
        } else if (action === "restart") {
          nextStatus = await codexDesktopApi.restart();
        } else {
          nextStatus = await codexDesktopApi.stop();
        }

        queryClient.setQueryData(CODEX_DESKTOP_STATUS_QUERY_KEY, nextStatus);

        if (!nextStatus.installed) {
          toast.error(
            nextStatus.lastError ||
              "未检测到本机 Codex 客户端，请先安装官方客户端后再试",
            { closeButton: true },
          );
          return;
        }

        if (nextStatus.lastError) {
          toast.error(nextStatus.lastError, { closeButton: true });
          return;
        }

        setEnhancementsDirty(false);
      } catch (error) {
        const detail = extractErrorMessage(error);
        toast.error(detail || ACTION_ERROR_FALLBACK[action], {
          closeButton: true,
        });
      } finally {
        queryClient.setQueryData(CODEX_DESKTOP_BUSY_QUERY_KEY, null);
      }
    },
    [queryClient, setEnhancementsDirty],
  );

  return {
    busyAction,
    isBusy: busyAction !== null,
    runAction,
  };
}

/** Codex 页头标题旁的运行状态徽标。 */
export function CodexDesktopStatusPill() {
  const { data: status } = useCodexDesktopStatus();
  const notInstalled = status !== undefined && !status.installed;
  const running = Boolean(status?.installed && status?.running);

  return (
    <span
      className={cn(
        "ms-2 inline-flex items-center gap-1.5 whitespace-nowrap rounded-full border px-2.5 py-[3px] text-[12px] font-medium",
        notInstalled
          ? "border-orange-200 bg-orange-50 text-orange-800 dark:border-orange-800 dark:bg-orange-950 dark:text-orange-200"
          : running
            ? "border-emerald-200 bg-success-soft text-success-text dark:border-emerald-800"
            : "border-border bg-surface text-fg-2",
      )}
    >
      <span
        aria-hidden="true"
        className={cn(
          "h-1.5 w-1.5 shrink-0 rounded-full",
          notInstalled
            ? "bg-amber-500"
            : running
              ? "bg-success"
              : "bg-zinc-400 dark:bg-zinc-500",
        )}
      />
      {notInstalled
        ? "未安装 ChatGPT"
        : running
          ? "Codex 运行中"
          : "Codex 未运行"}
    </span>
  );
}

/** Codex 页头右侧的下载 / 一键启动 / 重启 / 停止操作区。 */
export function CodexDesktopHeaderActions() {
  const { data: status } = useCodexDesktopStatus();
  const { busyAction, isBusy, runAction } = useCodexDesktopAction();
  const notInstalled = status !== undefined && !status.installed;
  const running = Boolean(status?.installed && status?.running);

  if (notInstalled) {
    return (
      <Button
        type="button"
        size="regular"
        onClick={() => void openChatGptDownloadPage()}
        className="gap-1.5 rounded-[10px] bg-inverse px-3.5 text-[13px] font-semibold text-inverse-fg hover:bg-inverse-hover"
      >
        <Download className="h-3.5 w-3.5" strokeWidth={2.3} />
        下载 ChatGPT
      </Button>
    );
  }

  if (!running) {
    return (
      <Button
        type="button"
        size="regular"
        disabled={isBusy}
        onClick={() => void runAction("launch")}
        className="gap-1.5 rounded-[10px] bg-inverse px-3.5 text-[13px] font-semibold text-inverse-fg hover:bg-inverse-hover"
      >
        {busyAction === "launch" ? (
          <Loader2 className="h-3.5 w-3.5 animate-spin" />
        ) : (
          <Play className="h-3.5 w-3.5 fill-current" />
        )}
        一键启动 Codex
      </Button>
    );
  }

  return (
    <div className="flex items-center gap-1.5">
      <Button
        type="button"
        variant="outline"
        size="regular"
        disabled={isBusy}
        onClick={() => void runAction("restart")}
        className="gap-1.5 rounded-[10px] border border-border bg-surface px-3 text-[13px] font-medium text-fg-1 hover:bg-subtle"
      >
        {busyAction === "restart" ? (
          <Loader2 className="h-3.5 w-3.5 animate-spin" />
        ) : (
          <RotateCw className="h-3.5 w-3.5" />
        )}
        一键重启 Codex
      </Button>
      <HoverTip content="停止 Codex">
        <Button
          type="button"
          variant="outline"
          size="icon"
          aria-label="停止 Codex"
          disabled={isBusy}
          onClick={() => void runAction("stop")}
          className="rounded-[10px] border border-border bg-surface text-fg-2 hover:bg-subtle hover:text-fg-1"
        >
          {busyAction === "stop" ? (
            <Loader2 className="h-3.5 w-3.5 animate-spin" />
          ) : (
            <Square className="h-3 w-3 fill-current" />
          )}
        </Button>
      </HoverTip>
    </div>
  );
}

/** 未检测到 ChatGPT 桌面端时显示的引导检测横幅。 */
export function CodexDesktopNotInstalledBanner() {
  const { data: status, isFetching, refetch } = useCodexDesktopStatus();

  if (status === undefined || status.installed) {
    return null;
  }

  const handleRedetect = async () => {
    const res = await refetch();
    if (!res.data?.installed) {
      toast.info("暂未检测到 ChatGPT 客户端，请先完成安装", {
        closeButton: true,
      });
    }
  };

  return (
    <div className="shrink-0 px-6 pt-3">
      <div
        role="status"
        className="flex flex-wrap items-center gap-3.5 rounded-[14px] border border-border bg-surface px-4 py-3.5"
      >
        <div className="flex h-9 w-9 shrink-0 items-center justify-center rounded-[10px] bg-orange-50 text-orange-700 dark:bg-orange-950 dark:text-orange-300">
          <Monitor aria-hidden="true" className="h-[18px] w-[18px]" />
        </div>
        <div className="min-w-0 flex-1 basis-[260px]">
          <div className="text-[14px] font-semibold text-fg-1">
            这台电脑还没有安装 ChatGPT
          </div>
          <div className="text-[13px] text-fg-3">
            Codex 运行在 ChatGPT 桌面版里。下载安装后回到这里，就能一键启动。
          </div>
        </div>
        <Button
          type="button"
          variant="outline"
          size="regular"
          disabled={isFetching}
          onClick={() => void handleRedetect()}
          className="h-9 gap-1.5 rounded-[9px] border border-border bg-surface px-3 text-[13px] font-medium text-fg-1 hover:bg-subtle"
        >
          {isFetching && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
          已安装，重新检测
        </Button>
      </div>
    </div>
  );
}

/** Codex 运行期间修改客户端增强设置后显示的重启提示横幅。 */
export function CodexDesktopRestartBanner() {
  const { data: status } = useCodexDesktopStatus();
  const [enhancementsDirty, setEnhancementsDirty] = useCodexEnhancementsDirty();
  const { busyAction, isBusy, runAction } = useCodexDesktopAction();
  const prevRunningRef = useRef<boolean | undefined>(undefined);

  useEffect(() => {
    const running = status?.running;
    if (prevRunningRef.current === true && running === false) {
      setEnhancementsDirty(false);
    }
    prevRunningRef.current = running;
  }, [status?.running, setEnhancementsDirty]);

  if (!status?.running || !enhancementsDirty) {
    return null;
  }

  return (
    <div className="shrink-0 px-6 pt-3">
      <div
        role="status"
        className="flex flex-wrap items-center gap-3 rounded-[12px] border border-amber-200 bg-amber-50 px-4 py-2.5 dark:border-amber-800 dark:bg-amber-950"
      >
        <CircleAlert
          aria-hidden="true"
          className="h-4 w-4 shrink-0 text-amber-700 dark:text-amber-300"
        />
        <span className="min-w-0 flex-1 text-[13px] font-medium text-amber-900 dark:text-amber-100">
          客户端设置已更改，重启 Codex 后生效
        </span>
        <Button
          type="button"
          size="sm"
          disabled={isBusy}
          onClick={() => void runAction("restart")}
          className="h-8 gap-1.5 rounded-[8px] bg-inverse px-3 text-[13px] font-semibold text-inverse-fg hover:bg-inverse-hover"
        >
          {busyAction === "restart" && (
            <Loader2 className="h-3.5 w-3.5 animate-spin" />
          )}
          立即重启
        </Button>
      </div>
    </div>
  );
}
