import { useMemo } from "react";
import type { AppId } from "@/lib/api/types";
import { CODEX_ONLY_VISIBLE_APPS } from "@/config/appConfig";

/**
 * MCP / Skills 矩阵只列可见应用（JiMu_Now 仅保留 Codex）。
 */
export function useVisibleAppIds<T extends AppId>(appIds: readonly T[]): T[] {
  return useMemo(
    () => appIds.filter((app) => CODEX_ONLY_VISIBLE_APPS[app]),
    [appIds],
  );
}
