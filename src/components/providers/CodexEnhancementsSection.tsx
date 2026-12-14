import { useState, type ReactNode } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { Image, Languages, SlidersHorizontal } from "lucide-react";
import { toast } from "@/lib/toast";
import {
  codexDesktopApi,
  type CodexDesktopStatus,
  type CodexImageMcpConfigView,
} from "@/lib/api";
import { extractErrorMessage } from "@/utils/errorUtils";
import { cn } from "@/lib/utils";
import { Button } from "@/components/ui/button";
import {
  CODEX_DESKTOP_STATUS_QUERY_KEY,
  CODEX_IMAGE_ENHANCEMENT_STATUS_QUERY_KEY,
  CODEX_IMAGE_MCP_CONFIG_QUERY_KEY,
  useCodexDesktopStatus,
  useCodexEnhancementsDirty,
} from "@/components/providers/CodexDesktopControls";
import { CodexImageMcpConfigDialog } from "@/components/providers/CodexImageMcpConfigDialog";

interface EnhancementCardProps {
  title: string;
  description: string;
  enabled: boolean;
  pending: boolean;
  icon: ReactNode;
  iconBadgeClassName: string;
  summary?: ReactNode;
  actionLabel?: string;
  onAction?: () => void;
  onToggle: () => void;
}

function formatImageSourceSummary(cfg?: CodexImageMcpConfigView): string {
  if (!cfg) return "模型 chatgpt-image · 跟随 Codex 线路";
  const modelText = `模型 ${cfg.model}`;
  if (cfg.authSource === "jimu_key") {
    const keyLabel = cfg.jimuGroupName
      ? `${cfg.jimuGroupName}${cfg.jimuKeyName ? ` / ${cfg.jimuKeyName}` : ""}`
      : cfg.jimuKeyName || "已选密钥";
    return `${modelText} · JiMu ${keyLabel}`;
  }
  if (cfg.authSource === "custom") {
    return `${modelText} · 自定义接口${cfg.baseUrl ? ` (${cfg.baseUrl})` : ""}`;
  }
  return `${modelText} · 跟随 Codex 线路`;
}

function EnhancementCard({
  title,
  description,
  enabled,
  pending,
  icon,
  iconBadgeClassName,
  summary,
  actionLabel,
  onAction,
  onToggle,
}: EnhancementCardProps) {
  return (
    <div className="flex items-start gap-3.5 rounded-[16px] border border-border bg-surface px-5 py-[18px]">
      <div
        aria-hidden="true"
        className={cn(
          "flex h-10 w-10 shrink-0 items-center justify-center rounded-[11px]",
          iconBadgeClassName,
        )}
      >
        {icon}
      </div>

      <div className="min-w-0 flex-1">
        <div className="flex flex-wrap items-center gap-2">
          <span className="text-[15px] font-semibold text-fg-1">{title}</span>
          <span
            className={cn(
              "rounded-[6px] px-[7px] py-[1px] text-[11px] font-semibold",
              enabled
                ? "bg-success-soft text-success-text"
                : "bg-subtle text-fg-2",
            )}
          >
            {enabled ? "已开启" : "未开启"}
          </span>
        </div>
        <p className="m-0 mt-1 text-[13px] leading-[1.55] text-fg-2">
          {description}
        </p>
        {summary && (
          <div className="mt-2 truncate text-[12px] font-medium text-fg-3">
            {summary}
          </div>
        )}
      </div>

      <div className="mt-[5px] flex shrink-0 items-center gap-2">
        {actionLabel && onAction && (
          <Button
            type="button"
            variant="outline"
            size="sm"
            onClick={onAction}
            className="h-7 gap-1 px-2.5 text-[12px]"
          >
            <SlidersHorizontal className="h-3 w-3" />
            <span>{actionLabel}</span>
          </Button>
        )}

        <button
          type="button"
          role="switch"
          aria-checked={enabled}
          aria-label={title}
          disabled={pending}
          onClick={onToggle}
          className={cn(
            "flex h-[26px] w-[44px] shrink-0 cursor-pointer items-center rounded-full p-[3px] transition-colors duration-150 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 disabled:cursor-not-allowed disabled:opacity-45",
            enabled ? "bg-inverse" : "bg-control-off",
          )}
        >
          <span
            aria-hidden="true"
            className={cn(
              "h-5 w-5 rounded-full shadow-sm transition-transform duration-150",
              enabled
                ? "translate-x-[18px] bg-inverse-fg"
                : "translate-x-0 bg-white",
            )}
          />
        </button>
      </div>
    </div>
  );
}

/** 作用于本机 Codex 客户端的全局增强开关区（汉化客户端 + 生图 MCP）。 */
export function CodexEnhancementsSection() {
  const queryClient = useQueryClient();
  const { data: desktopStatus } = useCodexDesktopStatus();
  const { data: imageStatus } = useQuery({
    queryKey: CODEX_IMAGE_ENHANCEMENT_STATUS_QUERY_KEY,
    queryFn: () => codexDesktopApi.getImageEnhancementStatus(),
    retry: false,
  });
  const { data: imageConfig } = useQuery({
    queryKey: CODEX_IMAGE_MCP_CONFIG_QUERY_KEY,
    queryFn: () => codexDesktopApi.getImageMcpConfig(),
    retry: false,
  });
  const [, setEnhancementsDirty] = useCodexEnhancementsDirty();

  const [isTogglingChinese, setIsTogglingChinese] = useState(false);
  const [isTogglingImage, setIsTogglingImage] = useState(false);
  const [configDialogOpen, setConfigDialogOpen] = useState(false);

  const chineseEnabled = Boolean(desktopStatus?.chineseUiEnabled);
  const imageEnabled = Boolean(imageStatus?.enabled);

  const isCodexRunning = () =>
    Boolean(
      desktopStatus?.running ??
        queryClient.getQueryData<CodexDesktopStatus>(
          CODEX_DESKTOP_STATUS_QUERY_KEY,
        )?.running,
    );

  const handleToggleChinese = async () => {
    if (isTogglingChinese) return;
    setIsTogglingChinese(true);
    try {
      const wasRunning = isCodexRunning();
      const nextStatus =
        await codexDesktopApi.setChineseUiEnabled(!chineseEnabled);
      queryClient.setQueryData(CODEX_DESKTOP_STATUS_QUERY_KEY, nextStatus);
      if (nextStatus.lastError) {
        toast.error(nextStatus.lastError, { closeButton: true });
      }
      if (wasRunning || nextStatus.running) {
        setEnhancementsDirty(true);
      }
    } catch (error) {
      toast.error(extractErrorMessage(error) || "更新汉化客户端设置失败", {
        closeButton: true,
      });
    } finally {
      setIsTogglingChinese(false);
    }
  };

  const handleToggleImage = async () => {
    if (isTogglingImage) return;
    setIsTogglingImage(true);
    try {
      const nextImageStatus =
        await codexDesktopApi.setImageEnhancementEnabled(!imageEnabled);
      queryClient.setQueryData(
        CODEX_IMAGE_ENHANCEMENT_STATUS_QUERY_KEY,
        nextImageStatus,
      );
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: ["mcp"] }),
        queryClient.invalidateQueries({ queryKey: ["skills"] }),
      ]);
      if (isCodexRunning()) {
        setEnhancementsDirty(true);
      }
    } catch (error) {
      toast.error(extractErrorMessage(error) || "更新生图 MCP 设置失败", {
        closeButton: true,
      });
    } finally {
      setIsTogglingImage(false);
    }
  };

  return (
    <section
      aria-labelledby="codex-enhancements-heading"
      className="flex flex-col gap-3"
    >
      <div className="flex flex-wrap items-baseline gap-2.5">
        <h2
          id="codex-enhancements-heading"
          className="m-0 text-[16px] font-semibold text-fg-1"
        >
          客户端增强
        </h2>
        <span className="text-[13px] text-fg-3">
          作用于本机 Codex，切换线路不受影响
        </span>
      </div>

      <div className="grid grid-cols-1 gap-4 md:grid-cols-2">
        <EnhancementCard
          title="汉化客户端"
          description="把 Codex 的菜单、按钮和提示换成简体中文。"
          enabled={chineseEnabled}
          pending={isTogglingChinese}
          icon={<Languages className="h-5 w-5" />}
          iconBadgeClassName="bg-indigo-50 text-indigo-700 dark:bg-indigo-950 dark:text-indigo-300"
          onToggle={() => void handleToggleChinese()}
        />
        <EnhancementCard
          title="生图 MCP"
          description="开启后 Codex 可以在对话里直接生成和修改图片。"
          enabled={imageEnabled}
          pending={isTogglingImage}
          icon={<Image className="h-5 w-5" />}
          iconBadgeClassName="bg-rose-50 text-rose-700 dark:bg-rose-950 dark:text-rose-300"
          summary={formatImageSourceSummary(imageConfig)}
          actionLabel="配置"
          onAction={() => setConfigDialogOpen(true)}
          onToggle={() => void handleToggleImage()}
        />
      </div>

      <CodexImageMcpConfigDialog
        open={configDialogOpen}
        onOpenChange={setConfigDialogOpen}
        initialConfig={imageConfig}
      />
    </section>
  );
}
