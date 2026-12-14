import { fireEvent, render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { TooltipProvider } from "@/components/ui/tooltip";

const mocks = vi.hoisted(() => ({
  openExternal: vi.fn(),
  updateTrayMenu: vi.fn(),
  startOnboardingTour: vi.fn(),
  checkUpdate: vi.fn(),
  resetDismiss: vi.fn(),
  refreshAutoUpdate: vi.fn(),
  startAutoDownload: vi.fn(),
  autoUpdateSupported: true,
}));

vi.mock("@tauri-apps/api/app", () => ({
  getVersion: async () => "1.0.7",
}));

vi.mock("@/lib/api", () => ({
  settingsApi: {
    openExternal: mocks.openExternal,
    openPortableUpdateDownload: vi.fn(),
    installUpdateAndRestart: vi.fn(),
    checkUpdates: vi.fn(),
  },
  providersApi: {
    updateTrayMenu: mocks.updateTrayMenu,
  },
}));

vi.mock("@/contexts/UpdateContext", () => ({
  useUpdate: () => ({
    hasUpdate: false,
    updateInfo: null,
    checkUpdate: mocks.checkUpdate,
    resetDismiss: mocks.resetDismiss,
    isChecking: false,
    autoUpdateSupported: mocks.autoUpdateSupported,
    autoUpdateDownloading: false,
    readyUpdate: null,
    refreshAutoUpdate: mocks.refreshAutoUpdate,
    startAutoDownload: mocks.startAutoDownload,
  }),
}));

vi.mock("@/lib/onboardingTour", () => ({
  startOnboardingTour: mocks.startOnboardingTour,
  tourReplacesWhatsNew: () => false,
}));

vi.mock("@/components/WhatsNewDialog", () => ({
  WhatsNewDialog: () => null,
}));

import { AboutSection } from "@/components/settings/AboutSection";

function renderAbout(
  props: Partial<React.ComponentProps<typeof AboutSection>> = {},
) {
  return render(
    <TooltipProvider>
      <AboutSection isPortable={false} onAutoSave={async () => true} {...props} />
    </TooltipProvider>,
  );
}

describe("AboutSection", () => {
  beforeEach(() => {
    localStorage.clear();
    mocks.autoUpdateSupported = true;
    mocks.openExternal.mockReset().mockResolvedValue(undefined);
    mocks.updateTrayMenu.mockReset().mockResolvedValue(undefined);
    mocks.startOnboardingTour.mockReset();
  });

  it("enables auto-update toggle by default when autoUpdateEnabled is omitted", async () => {
    renderAbout();

    const toggle = await screen.findByRole("switch", {
      name: "autoUpdate.toggle",
    });
    expect(toggle).toBeChecked();
  });

  it("hides all GitHub links and star prompts regardless of dismissed state", async () => {
    renderAbout();
    expect(await screen.findByText("common.version v1.0.7")).toBeInTheDocument();

    expect(screen.queryByText("settings.starPrompt")).not.toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "settings.starOnGithub" }),
    ).not.toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "settings.github" }),
    ).not.toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "settings.releaseNotes" }),
    ).not.toBeInTheDocument();

    localStorage.setItem("ccswitch:about:starPromptDismissed", "1");
    renderAbout();
    expect(
      screen.queryByRole("button", { name: "settings.github" }),
    ).not.toBeInTheDocument();
  });

  it("keeps official website link pointing to https://api.jimu88.com and tutorial button", async () => {
    renderAbout();

    fireEvent.click(
      await screen.findByRole("button", { name: "settings.officialWebsite" }),
    );
    expect(mocks.openExternal).toHaveBeenCalledWith("https://api.jimu88.com");

    fireEvent.click(
      screen.getByRole("button", { name: "tutorial.open" }),
    );
    expect(mocks.startOnboardingTour).toHaveBeenCalledTimes(1);
  });
});
