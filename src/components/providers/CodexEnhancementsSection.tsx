import { useState, type ReactNode } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { toast } from "@/lib/toast";
import {
  codexDesktopApi,
  type CodexDesktopStatus,
  type CodexImageMcpConfigView,
} from "@/lib/api";
import { extractErrorMessage } from "@/utils/errorUtils";
import { cn } from "@/lib/utils";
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
  descriptionTitle?: string;
  enabled: boolean;
  pending: boolean;
  titleExtra?: ReactNode;
  onToggle: () => void;
}

function formatImageSourceSummary(cfg?: CodexImageMcpConfigView): string {
  if (!cfg) return "模型 chatgpt-image · 请选择 JiMu 生图分组密钥";
  const modelText = `模型 ${cfg.model}`;
  if (cfg.hasApiKey || cfg.jimuKeyId != null) {
    const keyLabel = cfg.jimuGroupName
      ? `${cfg.jimuGroupName}${cfg.jimuKeyName ? ` / ${cfg.jimuKeyName}` : ""}`
      : cfg.jimuKeyName || "已选密钥";
    return `${modelText} · JiMu ${keyLabel}`;
  }
  return `${modelText} · 请选择 JiMu 生图分组密钥`;
}

function EnhancementCard({
  title,
  description,
  descriptionTitle,
  enabled,
  pending,
  titleExtra,
  onToggle,
}: EnhancementCardProps) {
  return (
    <div className="flex items-center gap-3 rounded-[16px] border border-border bg-surface py-[13px] pe-3.5 ps-[18px]">
      <div className="min-w-0 flex-1">
        <div className="flex items-baseline gap-1 text-[13.5px] font-semibold text-fg-1">
          <span>{title}</span>
          {titleExtra}
        </div>
        <div
          title={descriptionTitle ?? description}
          className="truncate text-[12.5px] text-fg-3"
        >
          {description}
        </div>
      </div>

      <button
        type="button"
        role="switch"
        aria-checked={enabled}
        aria-label={title}
        disabled={pending}
        onClick={onToggle}
        className={cn(
          "flex h-6 w-[42px] shrink-0 cursor-pointer items-center rounded-full p-[3px] transition-colors duration-150 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 disabled:cursor-not-allowed disabled:opacity-45",
          enabled
            ? "bg-[#10B981]"
            : "bg-[#D4D4D8] dark:bg-zinc-600",
        )}
      >
        <span
          aria-hidden="true"
          className={cn(
            "h-[18px] w-[18px] rounded-full bg-white shadow-[0_1px_2px_rgba(0,0,0,0.2)] transition-transform duration-150",
            enabled ? "translate-x-[18px]" : "translate-x-0",
          )}
        />
      </button>
    </div>
  );
}

/** 作用于本机 Codex 客户端的常用功能开关区（中文界面 + AI 生图）。 */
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
      aria-label="常用功能"
      className="grid grid-cols-1 gap-3 sm:grid-cols-2"
    >
      <EnhancementCard
        title="中文界面"
        description="Codex 菜单显示中文"
        enabled={chineseEnabled}
        pending={isTogglingChinese}
        onToggle={() => void handleToggleChinese()}
      />
      <EnhancementCard
        title="AI 生图"
        description={
          imageEnabled &&
          imageConfig &&
          !imageConfig.hasApiKey &&
          imageConfig.jimuKeyId == null
            ? "请先点「设置」选择生图分组密钥"
            : "在对话里直接画图"
        }
        descriptionTitle={formatImageSourceSummary(imageConfig)}
        enabled={imageEnabled}
        pending={isTogglingImage}
        titleExtra={
          <button
            type="button"
            onClick={() => setConfigDialogOpen(true)}
            className="ms-1 text-[12px] font-normal text-fg-2 underline-offset-2 transition-colors hover:text-fg-1 hover:underline"
          >
            设置
          </button>
        }
        onToggle={() => void handleToggleImage()}
      />

      <CodexImageMcpConfigDialog
        open={configDialogOpen}
        onOpenChange={setConfigDialogOpen}
        initialConfig={imageConfig}
      />
    </section>
  );
}
