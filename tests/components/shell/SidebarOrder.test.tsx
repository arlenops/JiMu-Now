import { QueryClientProvider } from "@tanstack/react-query";
import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { Sidebar } from "@/components/shell/Sidebar";
import { DEFAULT_VISIBLE_APPS } from "@/config/appConfig";
import type { View } from "@/lib/navigation";
import type { Settings } from "@/types";
import { createTestQueryClient } from "../../utils/testQueryClient";

vi.mock("@/lib/platform", () => ({
  isMac: () => false,
  DRAG_REGION_ATTR: {},
  DRAG_REGION_STYLE: {},
}));

vi.mock("react-i18next", () => ({
  useTranslation: () => ({
    t: (key: string) => key,
    i18n: { resolvedLanguage: "en", language: "en" },
  }),
}));

vi.mock("@/contexts/UpdateContext", () => ({
  useUpdate: () => ({ hasUpdate: false, updateInfo: null }),
}));

vi.mock("@/hooks/useSidebarStatus", () => ({
  useSidebarStatus: () => ({
    appStatus: () => ({ mode: "direct", alert: false }),
    todayCost: 0,
    todayTokens: 0,
    todayRequests: 0,
    todayHitRate: 0,
    authNeedsAttention: false,
  }),
}));

const renderSidebar = (options?: {
  view?: View;
  isRoutingMode?: boolean;
  onSelectHome?: () => void;
  onSelectRouting?: () => void;
  onSelectPage?: (page: string) => void;
  settings?: Partial<Settings>;
}) => {
  const client = createTestQueryClient();
  client.setQueryDefaults(["settings"], { staleTime: Infinity });
  client.setQueryData(["settings"], options?.settings ?? {});
  return render(
    <QueryClientProvider client={client}>
      <Sidebar
        activeApp="codex"
        view={options?.view ?? "providers"}
        visibleApps={DEFAULT_VISIBLE_APPS}
        settingsSection="general"
        onSelectApp={vi.fn()}
        onSelectPage={options?.onSelectPage ?? vi.fn()}
        onSelectSettingsSection={vi.fn()}
        onExitSettings={vi.fn()}
        isRoutingMode={options?.isRoutingMode}
        onSelectHome={options?.onSelectHome}
        onSelectRouting={options?.onSelectRouting}
      />
    </QueryClientProvider>,
  );
};

describe("Sidebar minimalist navigation", () => {
  beforeEach(() => {
    localStorage.setItem("cc-switch-sidebar-collapsed", "false");
  });

  afterEach(() => {
    localStorage.removeItem("cc-switch-sidebar-collapsed");
  });

  it("renders 3 primary nav items, collapsed 更多功能 drawer, and bottom settings button", async () => {
    const user = userEvent.setup();
    const onSelectHome = vi.fn();
    const onSelectRouting = vi.fn();
    const onSelectPage = vi.fn();

    renderSidebar({
      onSelectHome,
      onSelectRouting,
      onSelectPage,
    });

    const mainGroup = screen.getByRole("group", { name: "nav.mainLabel" });
    const primaryLabels = within(mainGroup)
      .getAllByRole("button")
      .map((btn) => btn.textContent?.trim());
    expect(primaryLabels).toEqual([
      "nav.home",
      "nav.usage",
      "nav.sessionsRecord",
    ]);
    expect(
      within(mainGroup).getByRole("button", { name: "nav.home" }),
    ).toHaveAttribute("aria-current", "page");

    const moreToggle = screen.getByRole("button", { name: "nav.moreFeatures" });
    expect(moreToggle).toHaveAttribute("aria-expanded", "false");
    expect(screen.queryByRole("button", { name: "MCP" })).not.toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "nav.routingMode" }),
    ).not.toBeInTheDocument();

    expect(
      screen.getByRole("button", { name: "nav.settings" }),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "nav.apps" }),
    ).not.toBeInTheDocument();

    await user.click(moreToggle);
    expect(moreToggle).toHaveAttribute("aria-expanded", "true");

    const moreGroup = screen.getByRole("group", { name: "nav.moreFeatures" });
    const moreLabels = within(moreGroup)
      .getAllByRole("button")
      .map((btn) => btn.textContent?.trim());
    expect(moreLabels).toEqual([
      "MCP",
      "nav.skills",
      "nav.plugins",
      "nav.prompts",
      "nav.auth",
      "nav.routingMode",
    ]);

    await user.click(
      within(moreGroup).getByRole("button", { name: "nav.routingMode" }),
    );
    expect(onSelectRouting).toHaveBeenCalledTimes(1);

    await user.click(
      within(mainGroup).getByRole("button", { name: "nav.home" }),
    );
    expect(onSelectHome).toHaveBeenCalledTimes(1);

    await user.click(screen.getByRole("button", { name: "nav.settings" }));
    expect(onSelectPage).toHaveBeenCalledWith("settings");
  });

  it("auto-expands 更多功能 when active view is inside the drawer or routing mode", () => {
    const view1 = renderSidebar({ view: "mcp" });
    expect(
      screen.getByRole("button", { name: "nav.moreFeatures" }),
    ).toHaveAttribute("aria-expanded", "true");
    expect(screen.getByRole("button", { name: "MCP" })).toHaveAttribute(
      "aria-current",
      "page",
    );
    view1.unmount();

    renderSidebar({ view: "providers", isRoutingMode: true });
    expect(
      screen.getByRole("button", { name: "nav.moreFeatures" }),
    ).toHaveAttribute("aria-expanded", "true");
    expect(
      screen.getByRole("button", { name: "nav.routingMode" }),
    ).toHaveAttribute("aria-current", "page");
    expect(
      screen.getByRole("button", { name: "nav.home" }),
    ).not.toHaveAttribute("aria-current");
  });
});
