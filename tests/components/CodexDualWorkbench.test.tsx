import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { QueryClientProvider } from "@tanstack/react-query";
import { http, HttpResponse } from "msw";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { toast } from "sonner";
import { CodexDualWorkbench } from "@/components/providers/CodexDualWorkbench";
import { isEmailAllowedByWhitelist } from "@/components/providers/JimuAuthPanel";
import { calculateRechargePreview } from "@/components/providers/JimuRechargeDialog";
import {
  CHATGPT_DOWNLOAD_URL_FALLBACK,
  CHATGPT_DOWNLOAD_URL_MACOS,
  CHATGPT_DOWNLOAD_URL_WINDOWS,
  getChatGptDownloadUrl,
} from "@/components/providers/CodexDesktopControls";
import { CODEX_OFFICIAL_PROVIDER_ID } from "@/utils/providerCapabilities";
import type { Provider } from "@/types";
import { server } from "../msw/server";
import { createTestQueryClient } from "../utils/testQueryClient";

const TAURI_ENDPOINT = "http://tauri.local";

vi.mock("sonner", () => ({
  toast: {
    success: vi.fn(),
    info: vi.fn(),
    warning: vi.fn(),
    error: vi.fn(),
  },
}));

function makeJimuProvider(): Provider {
  return {
    id: "jimu-api",
    name: "JiMu-API",
    websiteUrl: "https://api.jimu88.com",
    category: "third_party",
    icon: "jimu",
    settingsConfig: {
      auth: { OPENAI_API_KEY: "sk-jimu-secret" },
      config: [
        'model_provider = "custom"',
        'model = "gpt-5.4"',
        "",
        "[model_providers.custom]",
        'name = "JiMu-API"',
        'base_url = "https://api.jimu88.com/v1"',
        'wire_api = "responses"',
        "requires_openai_auth = true",
      ].join("\n"),
      modelCatalog: {
        models: [
          {
            model: "gpt-5.4",
            displayName: "gpt-5.4",
            contextWindow: 272000,
            reasoningLevels: ["none", "low", "medium", "high", "xhigh"],
          },
        ],
      },
    },
  };
}

function makeOfficialProvider(): Provider {
  return {
    id: CODEX_OFFICIAL_PROVIDER_ID,
    name: "OpenAI Official",
    websiteUrl: "https://chatgpt.com/codex",
    category: "official",
    icon: "openai",
    settingsConfig: {
      auth: {},
      config: "",
    },
  };
}

function renderWorkbench(
  providers?: Record<string, Provider>,
  options?: { onSwitch?: ReturnType<typeof vi.fn> },
) {
  const client = createTestQueryClient();
  const initialProviders = providers ?? {
    "jimu-api": makeJimuProvider(),
    [CODEX_OFFICIAL_PROVIDER_ID]: makeOfficialProvider(),
  };

  return render(
    <QueryClientProvider client={client}>
      <CodexDualWorkbench
        providers={initialProviders}
        currentProviderId="jimu-api"
        directId="jimu-api"
        activeMode="direct"
        appId="codex"
        onSwitch={options?.onSwitch ?? vi.fn()}
        onEdit={vi.fn()}
        onDelete={vi.fn()}
        onDuplicate={vi.fn()}
        onOpenWebsite={vi.fn()}
        onOpenTerminal={vi.fn()}
        onCreate={vi.fn()}
      />
    </QueryClientProvider>,
  );
}

describe("CodexDualWorkbench", () => {
  const updatedPayloads: Array<{ provider: Provider; app: string }> = [];

  beforeEach(() => {
    updatedPayloads.length = 0;
    Element.prototype.scrollIntoView = vi.fn();

    server.use(
      http.post(`${TAURI_ENDPOINT}/get_codex_desktop_status`, () =>
        HttpResponse.json({
          installed: true,
          running: false,
          appPath: "/Applications/ChatGPT.app",
          cdpPort: null,
          chineseUiEnabled: true,
          chineseAppliedInSession: false,
          lastError: null,
        }),
      ),
      http.post(`${TAURI_ENDPOINT}/get_codex_image_enhancement_status`, () =>
        HttpResponse.json({
          enabled: false,
          mcpEnabled: false,
          mcpRegistered: false,
          skillEnabled: false,
          skillInstalled: false,
          serverId: "jimu_image",
          skillDirectory: "jimu-image-gen",
        }),
      ),
      http.post(`${TAURI_ENDPOINT}/jimu_account_status`, () =>
        HttpResponse.json({
          loggedIn: true,
          user: {
            id: 1,
            email: "arlenops@outlook.com",
            username: "arlenops",
            balance: 6682.03,
          },
          keys: [
            {
              id: 101,
              name: "codex-pro",
              keyMasked: "sk-883...71a9",
              status: "active",
              groupId: 3,
              groupName: "Codex Dedicated",
              platform: "openai",
              rateMultiplier: 0.88,
            },
          ],
          groups: [],
          selectedKeyId: 101,
          appliedKeyId: 101,
          appliedKeyMasked: "sk-883...71a9",
        }),
      ),
      http.post(`${TAURI_ENDPOINT}/get_usage_summary`, () =>
        HttpResponse.json({
          totalRequests: 12,
          totalCost: "32.81",
          totalInputTokens: 1000,
          totalOutputTokens: 500,
          totalCacheCreationTokens: 0,
          totalCacheReadTokens: 0,
          successRate: 1,
          realTotalTokens: 1500,
          cacheHitRate: 0,
        }),
      ),
      http.post(`${TAURI_ENDPOINT}/update_provider`, async ({ request }) => {
        const body = (await request.json()) as {
          provider: Provider;
          app: string;
        };
        updatedPayloads.push(body);
        return HttpResponse.json(true);
      }),
    );
  });

  it("renders simple-mode Hero card, readiness checklist, segmented line switch with balance, key & model pickers, and account menu", async () => {
    const user = userEvent.setup();
    const onSwitch = vi.fn();
    let balance = 6682.03;
    server.use(
      http.post(`${TAURI_ENDPOINT}/jimu_account_status`, () =>
        HttpResponse.json({
          loggedIn: true,
          user: {
            id: 1,
            email: "arlenops@outlook.com",
            username: "arlenops",
            balance,
          },
          keys: [
            {
              id: 101,
              name: "codex-pro",
              keyMasked: "sk-883...71a9",
              status: "active",
              groupId: 3,
              groupName: "Codex Dedicated",
              platform: "openai",
              rateMultiplier: 0.88,
            },
          ],
          groups: [],
          selectedKeyId: 101,
          appliedKeyId: 101,
          appliedKeyMasked: "sk-883...71a9",
        }),
      ),
    );

    renderWorkbench(undefined, { onSwitch });

    // Hero 状态卡与 3 步准备情况
    const heroSection = screen.getByRole("region", { name: "Codex 状态" });
    expect(
      await within(heroSection).findByText("一切就绪，可以开始了"),
    ).toBeInTheDocument();
    expect(
      within(heroSection).getByText("已连接 JiMu-API · gpt-5.4"),
    ).toBeInTheDocument();
    expect(
      within(heroSection).getByRole("button", { name: "一键启动 Codex" }),
    ).toBeInTheDocument();

    const readiness = within(heroSection).getByRole("list", {
      name: "准备情况",
    });
    expect(
      await within(readiness).findByText("账号已登录"),
    ).toBeInTheDocument();
    expect(within(readiness).getByText("客户端已安装")).toBeInTheDocument();
    expect(within(readiness).getByText("密钥已就绪")).toBeInTheDocument();

    // 使用设置区：单主路径 JiMu-API 头部、已移除顶栏 tab 与 api2 节点卡片
    const setupSection = screen.getByRole("region", { name: "使用设置" });
    expect(
      within(setupSection).queryByRole("tab", { name: "OpenAI 官方" }),
    ).not.toBeInTheDocument();
    expect(
      within(setupSection).queryByRole("radiogroup", {
        name: "JiMu 中转线路节点",
      }),
    ).not.toBeInTheDocument();
    expect(
      within(setupSection).queryByText(/api2\.jimu88\.com/),
    ).not.toBeInTheDocument();
    expect(within(setupSection).getByText("JiMu-API")).toBeInTheDocument();
    expect(
      within(setupSection).getByText("arlenops@outlook.com"),
    ).toBeInTheDocument();

    expect(
      within(setupSection).getByText("余额 · 今日 $32.81"),
    ).toBeInTheDocument();
    expect(within(setupSection).getByText("$6,682.03")).toBeInTheDocument();
    expect(
      within(setupSection).getByRole("button", { name: "充值" }),
    ).toBeInTheDocument();

    const keyBtn = within(setupSection).getByRole("button", {
      name: "选择 API 密钥",
    });
    expect(keyBtn).toHaveTextContent("密钥 · 1 个可用");
    expect(keyBtn).toHaveTextContent("codex-pro");
    expect(keyBtn).toHaveTextContent("sk-883...71a9");

    const modelBtn = within(setupSection).getByRole("button", {
      name: "选择模型",
    });
    expect(modelBtn).toHaveTextContent("模型 · 1 个可选");
    expect(modelBtn).toHaveTextContent("gpt-5.4");

    // 账号菜单：展示邮箱、退出入口与刷新余额
    await user.click(
      within(setupSection).getByRole("button", { name: "账号与更多" }),
    );
    expect(
      await screen.findByRole("menuitem", { name: "切换到 OpenAI 官方账号" }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("menuitem", { name: "退出登录" }),
    ).toBeInTheDocument();

    balance = 6699.5;
    await user.click(screen.getByRole("menuitem", { name: "刷新余额与密钥" }));
    expect(
      await within(setupSection).findByText("$6,699.50"),
    ).toBeInTheDocument();

    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();

    // 通过右上角「账号与更多」菜单切换到 OpenAI 官方账号，并验证「切回 JiMu-API」
    await new Promise((resolve) => setTimeout(resolve, 220));
    await user.click(
      within(setupSection).getByRole("button", { name: "账号与更多" }),
    );
    await user.click(
      await screen.findByRole("menuitem", { name: "切换到 OpenAI 官方账号" }),
    );
    expect(onSwitch).toHaveBeenCalledWith(
      expect.objectContaining({ id: CODEX_OFFICIAL_PROVIDER_ID }),
    );
    expect(
      within(setupSection).getByText("OpenAI 官方账号"),
    ).toBeInTheDocument();
    expect(
      within(setupSection).getByText("Plus / Pro 官方直连，无需 API 密钥"),
    ).toBeInTheDocument();
    expect(
      within(setupSection).getByText("使用 ChatGPT 账号"),
    ).toBeInTheDocument();
    expect(
      within(setupSection).getByRole("button", { name: "登录账号" }),
    ).toBeInTheDocument();

    const backToJimuBtn = within(setupSection).getByRole("button", {
      name: "切回 JiMu-API",
    });
    await user.click(backToJimuBtn);
    expect(
      await within(setupSection).findByText("JiMu-API"),
    ).toBeInTheDocument();
  });

  it("switches the active model directly from the model Popover and reorders modelCatalog", async () => {
    const user = userEvent.setup();
    const jimuWithTwoModels = makeJimuProvider();
    jimuWithTwoModels.settingsConfig.modelCatalog = {
      models: [
        {
          model: "gpt-5.4",
          displayName: "gpt-5.4",
          contextWindow: 272000,
          reasoningLevels: ["none", "low", "medium", "high", "xhigh"],
        },
        {
          model: "gpt-5.3-codex",
          displayName: "gpt-5.3-codex",
          contextWindow: 200000,
          reasoningLevels: ["low", "medium", "high"],
        },
      ],
    };

    renderWorkbench({
      "jimu-api": jimuWithTwoModels,
      [CODEX_OFFICIAL_PROVIDER_ID]: makeOfficialProvider(),
    });

    const setupSection = screen.getByRole("region", { name: "使用设置" });
    await within(setupSection).findByText("模型 · 2 个可选");

    await user.click(
      within(setupSection).getByRole("button", { name: "选择模型" }),
    );
    const recommendedOption = await screen.findByRole("option", {
      name: /gpt-5\.4/,
    });
    expect(within(recommendedOption).getByText("推荐")).toBeInTheDocument();
    expect(
      within(recommendedOption).getByText("272K 上下文"),
    ).toBeInTheDocument();
    expect(within(recommendedOption).getByText("深度思考")).toBeInTheDocument();
    await user.click(
      await screen.findByRole("option", { name: /gpt-5\.3-codex/ }),
    );

    await waitFor(() => expect(updatedPayloads).toHaveLength(1));
    expect(updatedPayloads[0].app).toBe("codex");
    expect(updatedPayloads[0].provider.settingsConfig.config).toContain(
      'model = "gpt-5.3-codex"',
    );
    expect(updatedPayloads[0].provider.settingsConfig.config).toContain(
      'wire_api = "responses"',
    );
    const savedModels = (
      updatedPayloads[0].provider.settingsConfig.modelCatalog as {
        models: Array<{ model: string }>;
      }
    ).models;
    expect(savedModels.map((item) => item.model)).toEqual([
      "gpt-5.3-codex",
      "gpt-5.4",
    ]);
  });

  it("switches active API key from the key Popover and applies immediately", async () => {
    const user = userEvent.setup();
    const upsertPayloads: Array<{ keyId: number }> = [];

    server.use(
      http.post(`${TAURI_ENDPOINT}/jimu_account_status`, () =>
        HttpResponse.json({
          loggedIn: true,
          user: {
            id: 1,
            email: "arlenops@outlook.com",
            username: "arlenops",
            balance: 6682.03,
          },
          keys: [
            {
              id: 101,
              name: "codex-pro",
              keyMasked: "sk-883...71a9",
              status: "active",
              groupId: 3,
              groupName: "Codex Dedicated",
              platform: "openai",
              rateMultiplier: 0.88,
            },
            {
              id: 102,
              name: "backup-key",
              keyMasked: "sk-999...1234",
              status: "active",
              groupId: 3,
              groupName: "Codex Dedicated",
              platform: "openai",
              rateMultiplier: 1.0,
            },
          ],
          groups: [],
          selectedKeyId: 101,
          appliedKeyId: 101,
          appliedKeyMasked: "sk-883...71a9",
        }),
      ),
      http.post(`${TAURI_ENDPOINT}/jimu_account_upsert_provider`, async ({ request }) => {
        const body = (await request.json()) as { keyId: number };
        upsertPayloads.push(body);
        return HttpResponse.json(makeJimuProvider());
      }),
    );

    renderWorkbench();

    const setupSection = screen.getByRole("region", { name: "使用设置" });
    await within(setupSection).findByText("密钥 · 2 个可用");

    await user.click(
      within(setupSection).getByRole("button", { name: "选择 API 密钥" }),
    );
    await user.click(
      await screen.findByRole("option", { name: /backup-key/ }),
    );

    await waitFor(() =>
      expect(upsertPayloads).toEqual([{ keyId: 102, model: null }]),
    );
  });

  it("opens 模型列表 dialog via 获取 / 编辑, expands a model row, edits display name & context window, and saves via update_provider", async () => {
    const user = userEvent.setup();
    renderWorkbench();

    const setupSection = screen.getByRole("region", { name: "使用设置" });
    await within(setupSection).findByText("codex-pro");
    await user.click(
      within(setupSection).getByRole("button", { name: "选择模型" }),
    );
    await user.click(
      await screen.findByRole("button", { name: "获取 / 编辑" }),
    );

    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByText("模型列表")).toBeInTheDocument();
    expect(
      within(dialog).getByText("修改后需要重启 Codex 才会生效"),
    ).toBeInTheDocument();
    expect(within(dialog).getByText("272K")).toBeInTheDocument();
    expect(within(dialog).getByText("none")).toBeInTheDocument();
    expect(within(dialog).getByText("low → xhigh")).toBeInTheDocument();
    expect(within(dialog).getByText("全部默认")).toBeInTheDocument();

    await user.click(within(dialog).getByRole("button", { name: "展开编辑" }));

    const displayNameInput = within(dialog).getByLabelText("菜单显示名");
    const contextInput = within(dialog).getByLabelText("上下文窗口");

    await user.clear(displayNameInput);
    await user.type(displayNameInput, "GPT-5.4 Pro");
    await user.clear(contextInput);
    await user.type(contextInput, "512000");

    const saveButtons = within(dialog).getAllByRole("button", {
      name: "保存修改",
    });
    expect(saveButtons).toHaveLength(2);
    await user.click(saveButtons[1]);

    await waitFor(() => expect(updatedPayloads).toHaveLength(1));
    const savedProvider = updatedPayloads[0].provider;
    expect(updatedPayloads[0].app).toBe("codex");
    expect(savedProvider.settingsConfig.config).toContain(
      'wire_api = "responses"',
    );
    expect(savedProvider.settingsConfig.modelCatalog).toEqual({
      models: [
        {
          model: "gpt-5.4",
          displayName: "GPT-5.4 Pro",
          contextWindow: 512000,
          reasoningLevels: ["none", "low", "medium", "high", "xhigh"],
        },
      ],
    });
  });

  it("supports adding a draft row, discarding blank draft without saving, and immediately persisting deletion of a saved row inside 模型列表 dialog", async () => {
    const user = userEvent.setup();
    renderWorkbench();

    const setupSection = screen.getByRole("region", { name: "使用设置" });
    await within(setupSection).findByText("codex-pro");
    await user.click(
      within(setupSection).getByRole("button", { name: "选择模型" }),
    );
    await user.click(
      await screen.findByRole("button", { name: "获取 / 编辑" }),
    );

    const dialog = await screen.findByRole("dialog");
    await user.click(within(dialog).getByRole("button", { name: /手动添加/ }));

    expect(within(dialog).getByText("待保存")).toBeInTheDocument();
    const deleteButtons = within(dialog).getAllByRole("button", {
      name: "删除模型",
    });
    expect(deleteButtons).toHaveLength(2);

    // 删除新建空白草稿：不写库
    await user.click(deleteButtons[1]);
    expect(within(dialog).queryByText("待保存")).not.toBeInTheDocument();
    expect(updatedPayloads).toHaveLength(0);

    // 删除已保存的模型行：立即持久化并移除 modelCatalog
    await user.click(within(dialog).getByRole("button", { name: "删除模型" }));

    await waitFor(() => expect(updatedPayloads).toHaveLength(1));
    expect(
      updatedPayloads[0].provider.settingsConfig.modelCatalog,
    ).toBeUndefined();
  });

  it("hides add-provider actions and ignores non-built-in providers in both logged-in and logged-out states", async () => {
    renderWorkbench({
      "jimu-api": makeJimuProvider(),
      [CODEX_OFFICIAL_PROVIDER_ID]: makeOfficialProvider(),
      "custom-extra": {
        id: "custom-extra",
        name: "Third Party Extra",
        websiteUrl: "https://example.com",
        category: "third_party",
        settingsConfig: { auth: {}, config: "" },
      },
    });

    await screen.findByText("codex-pro");
    expect(screen.queryByText("Third Party Extra")).not.toBeInTheDocument();
    expect(
      screen.queryByText("其他已导入或手动配置项"),
    ).not.toBeInTheDocument();
    expect(
      screen.queryByRole("button", {
        name: /添加供应商|手动填写 Key|添加 OpenAI 官方预设/,
      }),
    ).not.toBeInTheDocument();

    server.use(
      http.post(`${TAURI_ENDPOINT}/jimu_account_status`, () =>
        HttpResponse.json({
          loggedIn: false,
          user: null,
          keys: [],
          groups: [],
          selectedKeyId: null,
          appliedKeyId: null,
          appliedKeyMasked: null,
        }),
      ),
    );

    renderWorkbench({
      "jimu-api": makeJimuProvider(),
    });

    expect(
      await screen.findByRole("button", {
        name: "登录 JiMu 账号并自动拉取密钥",
      }),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole("button", {
        name: /添加供应商|手动填写 Key|添加 OpenAI 官方预设/,
      }),
    ).not.toBeInTheDocument();
  });

  it("renders 常用功能 toggle cards below 设置 and toggles 中文界面 and AI 生图", async () => {
    const user = userEvent.setup();
    let chineseUiEnabled = false;
    let imageEnabled = false;

    server.use(
      http.post(`${TAURI_ENDPOINT}/get_codex_desktop_status`, () =>
        HttpResponse.json({
          installed: true,
          running: false,
          appPath: "/Applications/ChatGPT.app",
          cdpPort: null,
          chineseUiEnabled,
          chineseAppliedInSession: false,
          lastError: null,
        }),
      ),
      http.post(
        `${TAURI_ENDPOINT}/set_codex_chinese_ui_enabled`,
        async ({ request }) => {
          const body = (await request.json()) as { enabled: boolean };
          chineseUiEnabled = body.enabled;
          return HttpResponse.json({
            installed: true,
            running: false,
            appPath: "/Applications/ChatGPT.app",
            cdpPort: null,
            chineseUiEnabled,
            chineseAppliedInSession: false,
            lastError: null,
          });
        },
      ),
      http.post(`${TAURI_ENDPOINT}/get_codex_image_enhancement_status`, () =>
        HttpResponse.json({
          enabled: imageEnabled,
          mcpEnabled: imageEnabled,
          mcpRegistered: imageEnabled,
          skillEnabled: imageEnabled,
          skillInstalled: imageEnabled,
          serverId: "jimu_image",
          skillDirectory: "jimu-image-gen",
        }),
      ),
      http.post(
        `${TAURI_ENDPOINT}/set_codex_image_enhancement_enabled`,
        async ({ request }) => {
          const body = (await request.json()) as { enabled: boolean };
          imageEnabled = body.enabled;
          return HttpResponse.json({
            enabled: imageEnabled,
            mcpEnabled: imageEnabled,
            mcpRegistered: imageEnabled,
            skillEnabled: imageEnabled,
            skillInstalled: imageEnabled,
            serverId: "jimu_image",
            skillDirectory: "jimu-image-gen",
          });
        },
      ),
    );

    const client = createTestQueryClient();
    const invalidateSpy = vi.spyOn(client, "invalidateQueries");

    render(
      <QueryClientProvider client={client}>
        <CodexDualWorkbench
          providers={{
            "jimu-api": makeJimuProvider(),
            [CODEX_OFFICIAL_PROVIDER_ID]: makeOfficialProvider(),
          }}
          currentProviderId="jimu-api"
          directId="jimu-api"
          activeMode="direct"
          appId="codex"
          onSwitch={vi.fn()}
          onEdit={vi.fn()}
          onDelete={vi.fn()}
          onOpenWebsite={vi.fn()}
        />
      </QueryClientProvider>,
    );

    const setupSection = screen.getByRole("region", { name: "使用设置" });
    const togglesSection = await screen.findByRole("region", {
      name: "常用功能",
    });
    expect(
      setupSection.compareDocumentPosition(togglesSection) &
        Node.DOCUMENT_POSITION_FOLLOWING,
    ).toBeTruthy();

    const zhSwitch = within(togglesSection).getByRole("switch", {
      name: "中文界面",
    });
    const imgSwitch = within(togglesSection).getByRole("switch", {
      name: "AI 生图",
    });
    expect(zhSwitch).toHaveAttribute("aria-checked", "false");
    expect(imgSwitch).toHaveAttribute("aria-checked", "false");

    await user.click(zhSwitch);
    await waitFor(() =>
      expect(zhSwitch).toHaveAttribute("aria-checked", "true"),
    );

    await user.click(imgSwitch);
    await waitFor(() =>
      expect(imgSwitch).toHaveAttribute("aria-checked", "true"),
    );
    expect(invalidateSpy).toHaveBeenCalledWith({ queryKey: ["mcp"] });
    expect(invalidateSpy).toHaveBeenCalledWith({ queryKey: ["skills"] });
  });

  it("supports 一键启动/重启/停止 Codex in Hero card and shows inline dirty restart banner when settings change while running", async () => {
    const user = userEvent.setup();
    let running = false;
    let chineseUiEnabled = false;
    let launchCalls = 0;
    let restartCalls = 0;
    let stopCalls = 0;

    server.use(
      http.post(`${TAURI_ENDPOINT}/get_codex_desktop_status`, () =>
        HttpResponse.json({
          installed: true,
          running,
          appPath: "/Applications/ChatGPT.app",
          cdpPort: running ? 9222 : null,
          chineseUiEnabled,
          chineseAppliedInSession: running && chineseUiEnabled,
          lastError: null,
        }),
      ),
      http.post(`${TAURI_ENDPOINT}/launch_codex_desktop`, () => {
        launchCalls += 1;
        running = true;
        return HttpResponse.json({
          installed: true,
          running: true,
          appPath: "/Applications/ChatGPT.app",
          cdpPort: 9222,
          chineseUiEnabled,
          chineseAppliedInSession: chineseUiEnabled,
          lastError: null,
        });
      }),
      http.post(`${TAURI_ENDPOINT}/restart_codex_desktop`, () => {
        restartCalls += 1;
        running = true;
        return HttpResponse.json({
          installed: true,
          running: true,
          appPath: "/Applications/ChatGPT.app",
          cdpPort: 9222,
          chineseUiEnabled,
          chineseAppliedInSession: chineseUiEnabled,
          lastError: null,
        });
      }),
      http.post(`${TAURI_ENDPOINT}/stop_codex_desktop`, () => {
        stopCalls += 1;
        running = false;
        return HttpResponse.json({
          installed: true,
          running: false,
          appPath: "/Applications/ChatGPT.app",
          cdpPort: null,
          chineseUiEnabled,
          chineseAppliedInSession: false,
          lastError: null,
        });
      }),
      http.post(
        `${TAURI_ENDPOINT}/set_codex_chinese_ui_enabled`,
        async ({ request }) => {
          const body = (await request.json()) as { enabled: boolean };
          chineseUiEnabled = body.enabled;
          return HttpResponse.json({
            installed: true,
            running,
            appPath: "/Applications/ChatGPT.app",
            cdpPort: running ? 9222 : null,
            chineseUiEnabled,
            chineseAppliedInSession: false,
            lastError: null,
          });
        },
      ),
    );

    renderWorkbench();

    const heroSection = screen.getByRole("region", { name: "Codex 状态" });
    expect(
      await within(heroSection).findByText("一切就绪，可以开始了"),
    ).toBeInTheDocument();

    // 未运行时修改设置不会触发重启横幅
    await user.click(screen.getByRole("switch", { name: "中文界面" }));
    await waitFor(() =>
      expect(
        screen.getByRole("switch", { name: "中文界面" }),
      ).toHaveAttribute("aria-checked", "true"),
    );
    expect(
      screen.queryByText("设置已更改，重启 Codex 后生效"),
    ).not.toBeInTheDocument();

    // 一键启动 Codex
    await user.click(
      within(heroSection).getByRole("button", { name: "一键启动 Codex" }),
    );
    await waitFor(() => expect(launchCalls).toBe(1));
    expect(
      within(heroSection).getByText("Codex 正在运行"),
    ).toBeInTheDocument();
    expect(
      within(heroSection).getByRole("button", { name: "重启" }),
    ).toBeInTheDocument();
    expect(
      within(heroSection).getByRole("button", { name: "停止" }),
    ).toBeInTheDocument();

    // 运行中切换 AI 生图触发内嵌重启横幅
    await user.click(screen.getByRole("switch", { name: "AI 生图" }));
    const banner = await screen.findByRole("status");
    expect(
      within(banner).getByText("设置已更改，重启 Codex 后生效"),
    ).toBeInTheDocument();

    // 点击横幅中的「立即重启」
    await user.click(within(banner).getByRole("button", { name: "立即重启" }));
    await waitFor(() => expect(restartCalls).toBe(1));
    await waitFor(() =>
      expect(
        screen.queryByText("设置已更改，重启 Codex 后生效"),
      ).not.toBeInTheDocument(),
    );

    // 再次修改后点击 Hero 卡中的「重启」同样清除横幅
    await user.click(screen.getByRole("switch", { name: "中文界面" }));
    await screen.findByText("设置已更改，重启 Codex 后生效");
    await user.click(
      within(heroSection).getByRole("button", { name: "重启" }),
    );
    await waitFor(() => expect(restartCalls).toBe(2));
    await waitFor(() =>
      expect(
        screen.queryByText("设置已更改，重启 Codex 后生效"),
      ).not.toBeInTheDocument(),
    );

    // 点击「停止」切回未运行
    await user.click(
      within(heroSection).getByRole("button", { name: "停止" }),
    );
    await waitFor(() => expect(stopCalls).toBe(1));
    expect(
      within(heroSection).getByText("一切就绪，可以开始了"),
    ).toBeInTheDocument();
    expect(
      within(heroSection).getByRole("button", { name: "一键启动 Codex" }),
    ).toBeInTheDocument();
  });

  it("shows not-installed Hero state, 下载客户端 action, and re-detects via 我已安装 when Codex is not installed", async () => {
    const user = userEvent.setup();
    let installed = false;

    server.use(
      http.post(`${TAURI_ENDPOINT}/get_codex_desktop_status`, () =>
        HttpResponse.json({
          installed,
          running: false,
          appPath: installed ? "/Applications/ChatGPT.app" : null,
          cdpPort: null,
          chineseUiEnabled: false,
          chineseAppliedInSession: false,
          lastError: null,
        }),
      ),
    );

    renderWorkbench();

    const heroSection = screen.getByRole("region", { name: "Codex 状态" });
    expect(
      await within(heroSection).findByText("先安装 Codex 客户端"),
    ).toBeInTheDocument();
    expect(
      within(heroSection).getByRole("button", { name: "下载客户端" }),
    ).toBeInTheDocument();
    expect(
      within(heroSection).queryByRole("button", { name: "一键启动 Codex" }),
    ).not.toBeInTheDocument();
    expect(within(heroSection).getByText("安装客户端")).toBeInTheDocument();

    const redetectBtn = within(heroSection).getByRole("button", {
      name: "我已安装",
    });

    installed = true;
    await user.click(redetectBtn);

    expect(
      await within(heroSection).findByText("一切就绪，可以开始了"),
    ).toBeInTheDocument();
    expect(within(heroSection).getByText("客户端已安装")).toBeInTheDocument();
    expect(
      within(heroSection).getByRole("button", { name: "一键启动 Codex" }),
    ).toBeInTheDocument();
  });

  it("opens platform-specific ChatGPT download URL on macOS and Windows", async () => {
    expect(getChatGptDownloadUrl({ mac: true, windows: false })).toBe(
      CHATGPT_DOWNLOAD_URL_MACOS,
    );
    expect(getChatGptDownloadUrl({ mac: false, windows: true })).toBe(
      CHATGPT_DOWNLOAD_URL_WINDOWS,
    );
    expect(getChatGptDownloadUrl({ mac: false, windows: false })).toBe(
      CHATGPT_DOWNLOAD_URL_FALLBACK,
    );

    const user = userEvent.setup();
    const openedUrls: string[] = [];

    server.use(
      http.post(`${TAURI_ENDPOINT}/get_codex_desktop_status`, () =>
        HttpResponse.json({
          installed: false,
          running: false,
          appPath: null,
          cdpPort: null,
          chineseUiEnabled: false,
          chineseAppliedInSession: false,
          lastError: null,
        }),
      ),
      http.post(`${TAURI_ENDPOINT}/open_external`, async ({ request }) => {
        const body = (await request.json()) as { url: string };
        openedUrls.push(body.url);
        return HttpResponse.json(true);
      }),
    );

    const uaSpy = vi.spyOn(window.navigator, "userAgent", "get");
    const platformSpy = vi.spyOn(window.navigator, "platform", "get");

    try {
      uaSpy.mockReturnValue(
        "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15",
      );
      platformSpy.mockReturnValue("MacIntel");

      renderWorkbench();

      const downloadBtn = await screen.findByRole("button", {
        name: "下载客户端",
      });
      await user.click(downloadBtn);

      uaSpy.mockReturnValue(
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36",
      );
      platformSpy.mockReturnValue("Win32");
      await user.click(downloadBtn);

      await waitFor(() =>
        expect(openedUrls).toEqual([
          CHATGPT_DOWNLOAD_URL_MACOS,
          CHATGPT_DOWNLOAD_URL_WINDOWS,
        ]),
      );
    } finally {
      uaSpy.mockRestore();
      platformSpy.mockRestore();
    }
  });

  it("shows toast.error when Codex launch fails", async () => {
    const user = userEvent.setup();
    vi.mocked(toast.error).mockClear();

    server.use(
      http.post(`${TAURI_ENDPOINT}/get_codex_desktop_status`, () =>
        HttpResponse.json({
          installed: true,
          running: false,
          appPath: "/Applications/ChatGPT.app",
          cdpPort: null,
          chineseUiEnabled: false,
          chineseAppliedInSession: false,
          lastError: null,
        }),
      ),
      http.post(`${TAURI_ENDPOINT}/launch_codex_desktop`, () =>
        HttpResponse.json({
          installed: true,
          running: false,
          appPath: "/Applications/ChatGPT.app",
          cdpPort: null,
          chineseUiEnabled: false,
          chineseAppliedInSession: false,
          lastError: "启动官方 Codex 客户端失败",
        }),
      ),
    );

    renderWorkbench();

    const launchBtn = await screen.findByRole("button", {
      name: "一键启动 Codex",
    });
    await user.click(launchBtn);
    await waitFor(() =>
      expect(toast.error).toHaveBeenCalledWith(
        "启动官方 Codex 客户端失败",
        expect.objectContaining({ closeButton: true }),
      ),
    );
  });

  it("configures dedicated JiMu image-group key and image model without requiring Codex restart", async () => {
    const user = userEvent.setup();
    let savedPayloads: Array<{
      authSource: string;
      model?: string | null;
      jimuKeyId?: number | null;
    }> = [];
    let fetchPayloads: Array<{
      authSource: string;
      jimuKeyId?: number | null;
    }> = [];

    server.use(
      http.post(`${TAURI_ENDPOINT}/jimu_account_status`, () =>
        HttpResponse.json({
          loggedIn: true,
          user: {
            id: 1,
            email: "arlenops@outlook.com",
            username: "arlenops",
            balance: 6682.03,
          },
          keys: [
            {
              id: 101,
              name: "codex-pro",
              keyMasked: "sk-883...71a9",
              status: "active",
              groupId: 3,
              groupName: "Codex Dedicated",
              platform: "openai",
              rateMultiplier: 0.88,
            },
            {
              id: 202,
              name: "image-dedicated",
              keyMasked: "sk-img...9999",
              status: "active",
              groupId: 8,
              groupName: "生图专线",
              platform: "gemini",
              rateMultiplier: 1.0,
            },
          ],
          groups: [
            { id: 3, name: "Codex Dedicated", platform: "openai", rateMultiplier: 0.88 },
            { id: 8, name: "生图专线", platform: "gemini", rateMultiplier: 1.0 },
          ],
          selectedKeyId: 101,
          appliedKeyId: 101,
          appliedKeyMasked: "sk-883...71a9",
        }),
      ),
      http.post(`${TAURI_ENDPOINT}/get_codex_desktop_status`, () =>
        HttpResponse.json({
          installed: true,
          running: true,
          appPath: "/Applications/ChatGPT.app",
          cdpPort: 9222,
          chineseUiEnabled: false,
          chineseAppliedInSession: false,
          lastError: null,
        }),
      ),
      http.post(`${TAURI_ENDPOINT}/fetch_codex_image_models`, async ({ request }) => {
        const { input } = (await request.json()) as {
          input: { authSource: string; jimuKeyId?: number | null };
        };
        fetchPayloads.push(input);
        return HttpResponse.json([
          { id: "gpt-4o", ownedBy: "openai" },
          { id: "flux-pro-image", ownedBy: "black-forest-labs" },
          { id: "gpt-image-1.5", ownedBy: "openai" },
        ]);
      }),
      http.post(`${TAURI_ENDPOINT}/save_codex_image_mcp_config`, async ({ request }) => {
        const { input } = (await request.json()) as {
          input: {
            authSource: string;
            model?: string | null;
            jimuKeyId?: number | null;
            returnPreview?: boolean;
          };
        };
        savedPayloads.push(input);
        return HttpResponse.json({
          authSource: "jimu_key",
          model: input.model || "chatgpt-image",
          defaultModel: "chatgpt-image",
          jimuKeyId: input.jimuKeyId ?? null,
          jimuKeyName: "image-dedicated",
          jimuGroupId: 8,
          jimuGroupName: "生图专线",
          baseUrl: "https://api.jimu88.com/v1",
          apiKeyMasked: "sk-img...9999",
          hasApiKey: true,
          returnPreview: Boolean(input.returnPreview),
          configPath: "/tmp/.jimu-now/codex-image-mcp.json",
        });
      }),
    );

    renderWorkbench();

    await screen.findByTitle("模型 chatgpt-image · 请选择 JiMu 生图分组密钥");

    await user.click(screen.getByRole("button", { name: "设置" }));
    const dialog = await screen.findByRole("dialog");
    expect(
      within(dialog).getByText("生图 MCP 模型与密钥配置"),
    ).toBeInTheDocument();
    expect(
      within(dialog).queryByRole("tab", { name: "自定义接口" }),
    ).not.toBeInTheDocument();
    expect(
      within(dialog).queryByRole("tab", { name: "跟随 Codex 线路" }),
    ).not.toBeInTheDocument();
    expect(within(dialog).queryByLabelText(/Base URL/i)).not.toBeInTheDocument();

    const keyTrigger = await within(dialog).findByRole("combobox", {
      name: "选择 JiMu 分组密钥",
    });
    await waitFor(() =>
      expect(keyTrigger).toHaveTextContent("生图专线"),
    );

    await user.click(within(dialog).getByRole("button", { name: "拉取模型" }));
    await waitFor(() => expect(fetchPayloads).toHaveLength(1));
    expect(fetchPayloads[0]).toMatchObject({
      authSource: "jimu_key",
      jimuKeyId: 202,
    });
    expect(fetchPayloads[0]).not.toHaveProperty("baseUrl");

    await user.click(
      await within(dialog).findByRole("button", { name: "flux-pro-image" }),
    );
    const previewSwitch = within(dialog).getByRole("switch", {
      name: "生图后默认附带轻量预览图",
    });
    expect(previewSwitch).not.toBeChecked();
    await user.click(previewSwitch);
    expect(previewSwitch).toBeChecked();
    await user.click(within(dialog).getByRole("button", { name: "保存配置" }));

    await waitFor(() => expect(savedPayloads).toHaveLength(1));
    expect(savedPayloads[0]).toMatchObject({
      authSource: "jimu_key",
      model: "flux-pro-image",
      jimuKeyId: 202,
      returnPreview: true,
    });
    expect(savedPayloads[0]).not.toHaveProperty("baseUrl");

    await waitFor(() =>
      expect(screen.queryByRole("dialog")).not.toBeInTheDocument(),
    );
    expect(
      await screen.findByTitle("模型 flux-pro-image · JiMu 生图专线 / image-dedicated"),
    ).toBeInTheDocument();
    expect(
      screen.queryByText("设置已更改，重启 Codex 后生效"),
    ).not.toBeInTheDocument();
  });

  it("opens 新建 API 密钥 dialog to pick any group and custom key name before creating or applying", async () => {
    const user = userEvent.setup();
    vi.mocked(toast.success).mockClear();
    const createPayloads: Array<{ name?: string | null; groupId?: number | null }> = [];
    const upsertPayloads: Array<{ keyId: number; model?: string | null }> = [];

    server.use(
      http.post(`${TAURI_ENDPOINT}/jimu_account_status`, () =>
        HttpResponse.json({
          loggedIn: true,
          user: {
            id: 1,
            email: "arlenops@outlook.com",
            username: "arlenops",
            balance: 6682.03,
          },
          keys: [
            {
              id: 101,
              name: "codex-pro",
              keyMasked: "sk-883...71a9",
              status: "active",
              groupId: 3,
              groupName: "Codex Dedicated",
              platform: "openai",
              rateMultiplier: 0.88,
            },
          ],
          groups: [
            {
              id: 8,
              name: "生图专线",
              platform: "gemini",
              rateMultiplier: 1.0,
              description: "专门用于生图模型的独立分组",
            },
            {
              id: 3,
              name: "Codex Dedicated",
              platform: "openai",
              rateMultiplier: 0.88,
            },
          ],
          selectedKeyId: 101,
          appliedKeyId: 101,
          appliedKeyMasked: "sk-883...71a9",
        }),
      ),
      http.post(`${TAURI_ENDPOINT}/jimu_account_create_key`, async ({ request }) => {
        const body = (await request.json()) as {
          name?: string | null;
          groupId?: number | null;
        };
        createPayloads.push(body);
        const createdId = createPayloads.length === 1 ? 303 : 304;
        return HttpResponse.json({
          id: createdId,
          name: body.name || "JiMu_Now Codex",
          keyMasked: `sk-new...${createdId}`,
          status: "active",
          groupId: body.groupId ?? 3,
          groupName: body.groupId === 8 ? "生图专线" : "Codex Dedicated",
          platform: body.groupId === 8 ? "gemini" : "openai",
          rateMultiplier: body.groupId === 8 ? 1.0 : 0.88,
        });
      }),
      http.post(`${TAURI_ENDPOINT}/jimu_account_upsert_provider`, async ({ request }) => {
        const body = (await request.json()) as {
          keyId: number;
          model?: string | null;
        };
        upsertPayloads.push(body);
        return HttpResponse.json(makeJimuProvider());
      }),
    );

    renderWorkbench();
    const setupSection = screen.getByRole("region", { name: "使用设置" });
    await within(setupSection).findByText("codex-pro");

    // 通过密钥 Popover 打开「新建密钥」弹窗
    await user.click(
      within(setupSection).getByRole("button", { name: "选择 API 密钥" }),
    );
    await user.click(await screen.findByRole("button", { name: "新建密钥" }));
    expect(createPayloads).toHaveLength(0);

    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByText("新建 API 密钥")).toBeInTheDocument();

    // 默认优先定位 openai 分组，同时下拉中包含非 openai 的「生图专线」
    const groupTrigger = within(dialog).getByRole("combobox", {
      name: "新密钥所属分组",
    });
    expect(groupTrigger).toHaveTextContent("Codex Dedicated");
    await user.click(groupTrigger);
    await user.click(
      await screen.findByRole("option", { name: /生图专线/ }),
    );
    expect(
      await within(dialog).findByText("专门用于生图模型的独立分组"),
    ).toBeInTheDocument();

    const nameInput = within(dialog).getByLabelText("密钥名称");
    await user.clear(nameInput);
    await user.type(nameInput, "生图专用 Key");

    await user.click(within(dialog).getByRole("button", { name: "仅创建" }));

    await waitFor(() => expect(createPayloads).toHaveLength(1));
    expect(createPayloads[0]).toEqual({ name: "生图专用 Key", groupId: 8 });
    expect(upsertPayloads).toHaveLength(0);
    await waitFor(() =>
      expect(screen.queryByRole("dialog")).not.toBeInTheDocument(),
    );
    expect(toast.success).toHaveBeenCalledWith(
      "已新建密钥：生图专用 Key（生图专线）",
      expect.objectContaining({ closeButton: true }),
    );

    // 再次打开弹窗并点击「创建并应用」（等待 Popover 200ms 防连点锁结束）
    await new Promise((resolve) => setTimeout(resolve, 220));
    await user.click(
      within(setupSection).getByRole("button", { name: "选择 API 密钥" }),
    );
    await user.click(await screen.findByRole("button", { name: "新建密钥" }));
    const secondDialog = await screen.findByRole("dialog");
    await user.click(
      within(secondDialog).getByRole("button", { name: "创建并应用" }),
    );

    await waitFor(() => expect(createPayloads).toHaveLength(2));
    expect(createPayloads[1]).toEqual({ name: "JiMu_Now Codex", groupId: 8 });
    await waitFor(() => expect(upsertPayloads).toHaveLength(1));
    expect(upsertPayloads[0].keyId).toBe(304);
    await waitFor(() =>
      expect(screen.queryByRole("dialog")).not.toBeInTheDocument(),
    );
  });

  it("supports in-app registration with email suffix whitelist, verify code countdown, and auto-login", async () => {
    expect(isEmailAllowedByWhitelist("alice@qq.com", ["@qq.com"])).toBe(true);
    expect(isEmailAllowedByWhitelist("alice@gmail.com", ["@qq.com"])).toBe(false);
    expect(isEmailAllowedByWhitelist("alice@sub.edu.cn", ["*.edu.cn"])).toBe(
      true,
    );
    expect(isEmailAllowedByWhitelist("alice@any.com", [])).toBe(true);

    const user = userEvent.setup();
    const sentCodeEmails: string[] = [];
    const registerPayloads: Array<{
      email: string;
      password: string;
      verifyCode?: string | null;
      invitationCode?: string | null;
      promoCode?: string | null;
    }> = [];

    server.use(
      http.post(`${TAURI_ENDPOINT}/jimu_account_status`, () =>
        HttpResponse.json({
          loggedIn: false,
          user: null,
          keys: [],
          groups: [],
          selectedKeyId: null,
          appliedKeyId: null,
          appliedKeyMasked: null,
        }),
      ),
      http.post(`${TAURI_ENDPOINT}/jimu_account_public_settings`, () =>
        HttpResponse.json({
          registrationEnabled: true,
          emailVerifyEnabled: true,
          registrationEmailSuffixWhitelist: ["@qq.com"],
          invitationCodeEnabled: false,
          promoCodeEnabled: false,
          requiresCaptcha: false,
        }),
      ),
      http.post(
        `${TAURI_ENDPOINT}/jimu_account_send_verify_code`,
        async ({ request }) => {
          const body = (await request.json()) as { email: string };
          sentCodeEmails.push(body.email);
          return HttpResponse.json({
            message: "验证码已发送",
            countdown: 45,
          });
        },
      ),
      http.post(
        `${TAURI_ENDPOINT}/jimu_account_register`,
        async ({ request }) => {
          const body = (await request.json()) as (typeof registerPayloads)[0];
          registerPayloads.push(body);
          return HttpResponse.json({
            loggedIn: true,
            user: {
              id: 88,
              email: body.email,
              username: "newuser",
              balance: 1.5,
            },
            keys: [],
            groups: [
              {
                id: 3,
                name: "Codex Dedicated",
                platform: "openai",
                rateMultiplier: 0.88,
              },
            ],
            selectedKeyId: null,
            appliedKeyId: null,
            appliedKeyMasked: null,
          });
        },
      ),
    );

    renderWorkbench();

    await screen.findByRole("button", {
      name: "登录 JiMu 账号并自动拉取密钥",
    });

    await user.click(screen.getByRole("tab", { name: "注册新账号" }));

    const setupSection = screen.getByRole("region", { name: "使用设置" });
    expect(
      await within(setupSection).findByText("仅支持 @qq.com"),
    ).toBeInTheDocument();

    const emailInput = within(setupSection).getByLabelText(/注册邮箱/);
    await user.type(emailInput, "user@gmail.com");
    await user.click(
      within(setupSection).getByRole("button", { name: "发送验证码" }),
    );
    expect(sentCodeEmails).toHaveLength(0);
    expect(
      within(setupSection).getByText("仅支持使用 @qq.com 邮箱注册"),
    ).toBeInTheDocument();

    await user.clear(emailInput);
    await user.type(emailInput, "123456@qq.com");
    await user.click(
      within(setupSection).getByRole("button", { name: "发送验证码" }),
    );
    await waitFor(() => expect(sentCodeEmails).toEqual(["123456@qq.com"]));
    expect(
      await within(setupSection).findByRole("button", {
        name: /45s 后重发|44s 后重发/,
      }),
    ).toBeDisabled();

    await user.type(within(setupSection).getByLabelText("邮箱验证码"), "888666");
    await user.type(
      within(setupSection).getByLabelText("设置密码"),
      "secret123",
    );
    await user.type(
      within(setupSection).getByLabelText("确认密码"),
      "mismatch1",
    );
    await user.click(
      within(setupSection).getByRole("button", { name: "注册并自动登录" }),
    );
    expect(registerPayloads).toHaveLength(0);
    expect(
      within(setupSection).getByText("两次输入的密码不一致"),
    ).toBeInTheDocument();

    const confirmInput = within(setupSection).getByLabelText("确认密码");
    await user.clear(confirmInput);
    await user.type(confirmInput, "secret123");
    await user.click(
      within(setupSection).getByRole("button", { name: "注册并自动登录" }),
    );

    await waitFor(() => expect(registerPayloads).toHaveLength(1));
    expect(registerPayloads[0]).toEqual({
      email: "123456@qq.com",
      password: "secret123",
      verifyCode: "888666",
      invitationCode: null,
      promoCode: null,
    });
    expect(
      await within(setupSection).findByText("$1.50"),
    ).toBeInTheDocument();
    expect(
      within(setupSection).getByText("密钥 · 暂无可用"),
    ).toBeInTheDocument();
    await user.click(
      within(setupSection).getByRole("button", { name: "账号与更多" }),
    );
    const accountMenu = await screen.findByRole("menu");
    expect(within(accountMenu).getByText("123456@qq.com")).toBeInTheDocument();
  });

  it("falls back to opening website register page when site enables captcha", async () => {
    const user = userEvent.setup();
    const onOpenWebsite = vi.fn();

    server.use(
      http.post(`${TAURI_ENDPOINT}/jimu_account_status`, () =>
        HttpResponse.json({
          loggedIn: false,
          user: null,
          keys: [],
          groups: [],
          selectedKeyId: null,
          appliedKeyId: null,
          appliedKeyMasked: null,
        }),
      ),
      http.post(`${TAURI_ENDPOINT}/jimu_account_public_settings`, () =>
        HttpResponse.json({
          registrationEnabled: true,
          emailVerifyEnabled: true,
          registrationEmailSuffixWhitelist: [],
          invitationCodeEnabled: false,
          promoCodeEnabled: false,
          requiresCaptcha: true,
        }),
      ),
    );

    const client = createTestQueryClient();
    render(
      <QueryClientProvider client={client}>
        <CodexDualWorkbench
          providers={{
            "jimu-api": makeJimuProvider(),
            [CODEX_OFFICIAL_PROVIDER_ID]: makeOfficialProvider(),
          }}
          currentProviderId="jimu-api"
          directId="jimu-api"
          activeMode="direct"
          appId="codex"
          onSwitch={vi.fn()}
          onEdit={vi.fn()}
          onDelete={vi.fn()}
          onDuplicate={vi.fn()}
          onOpenWebsite={onOpenWebsite}
          onOpenTerminal={vi.fn()}
          onCreate={vi.fn()}
        />
      </QueryClientProvider>,
    );

    await screen.findByRole("button", {
      name: "登录 JiMu 账号并自动拉取密钥",
    });
    await user.click(screen.getByRole("tab", { name: "注册新账号" }));

    expect(
      await screen.findByText(/当前站点已开启人机校验/),
    ).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "前往官网注册" }));
    expect(onOpenWebsite).toHaveBeenCalledWith("https://api.jimu88.com/register");
  });

  it("opens online recharge dialog, defaults to Alipay QR payment, verifies completion, and refreshes header balance", async () => {
    const previewBonus = calculateRechargePreview(
      100,
      {
        balanceDisabled: false,
        methods: [],
        globalMin: 1,
        globalMax: 5000,
        balanceRechargeMultiplier: 0.14,
        rechargeFeeRate: 0,
        rechargeBonusMode: "bonus",
        rechargeBonusNotice: "",
        rechargeBonusTiers: [{ minAmount: 100, bonusPercent: 10 }],
        alipayForceQrcode: true,
        helpText: "",
      },
      {
        type: "alipay",
        displayName: "支付宝",
        available: true,
        feeRate: 2,
        singleMin: 1,
        singleMax: 5000,
        currency: "CNY",
      },
    );
    expect(previewBonus.payBase).toBe(100);
    expect(previewBonus.feeAmount).toBe(2);
    expect(previewBonus.totalPayAmount).toBe(102);
    expect(previewBonus.bonusUsd).toBe(1.4);
    expect(previewBonus.totalCreditedUsd).toBe(15.4);

    const user = userEvent.setup();
    let currentBalance = 6682.03;
    const createOrderPayloads: Array<{ amount: number; paymentType: string }> =
      [];
    const verifyPayloads: Array<{ outTradeNo: string }> = [];

    server.use(
      http.post(`${TAURI_ENDPOINT}/jimu_account_status`, () =>
        HttpResponse.json({
          loggedIn: true,
          user: {
            id: 1,
            email: "arlenops@outlook.com",
            username: "arlenops",
            balance: currentBalance,
          },
          keys: [
            {
              id: 101,
              name: "codex-pro",
              keyMasked: "sk-883...71a9",
              status: "active",
              groupId: 3,
              groupName: "Codex Dedicated",
              platform: "openai",
              rateMultiplier: 0.88,
            },
          ],
          groups: [],
          selectedKeyId: 101,
          appliedKeyId: 101,
          appliedKeyMasked: "sk-883...71a9",
        }),
      ),
      http.post(`${TAURI_ENDPOINT}/jimu_account_payment_checkout_info`, () =>
        HttpResponse.json({
          balanceDisabled: false,
          methods: [
            {
              type: "alipay",
              displayName: "支付宝",
              available: true,
              feeRate: 0,
              singleMin: 1,
              singleMax: 5000,
              currency: "CNY",
            },
            {
              type: "wxpay",
              displayName: "微信支付",
              available: true,
              feeRate: 1,
              singleMin: 5,
              singleMax: 1000,
              currency: "CNY",
            },
          ],
          globalMin: 1,
          globalMax: 5000,
          balanceRechargeMultiplier: 0.14,
          rechargeFeeRate: 0,
          rechargeBonusMode: "bonus",
          rechargeBonusNotice: "单笔满 ¥100 额外赠送 10%",
          rechargeBonusTiers: [{ minAmount: 100, bonusPercent: 10 }],
          alipayForceQrcode: true,
          helpText: "",
        }),
      ),
      http.post(
        `${TAURI_ENDPOINT}/jimu_account_create_payment_order`,
        async ({ request }) => {
          const body = (await request.json()) as {
            amount: number;
            paymentType: string;
          };
          createOrderPayloads.push(body);
          return HttpResponse.json({
            orderId: 9001,
            outTradeNo: "JM_ORDER_9001",
            amount: body.amount,
            payAmount: body.amount,
            currency: "CNY",
            status: "PENDING",
            paymentType: body.paymentType,
            paymentMode: "qrcode",
            qrCode: "https://qr.alipay.com/bax09001",
            payUrl: null,
            expiresAt: new Date(Date.now() + 30 * 60_000).toISOString(),
            requiresHostedWeb: false,
          });
        },
      ),
      http.post(
        `${TAURI_ENDPOINT}/jimu_account_verify_payment_order`,
        async ({ request }) => {
          const body = (await request.json()) as { outTradeNo: string };
          verifyPayloads.push(body);
          currentBalance = 6689.03;
          return HttpResponse.json({
            id: 9001,
            outTradeNo: body.outTradeNo,
            status: "COMPLETED",
            amount: 50,
            payAmount: 50,
            bonusAmount: 0,
            currency: "CNY",
            expiresAt: null,
          });
        },
      ),
    );

    renderWorkbench();

    const setupSection = screen.getByRole("region", { name: "使用设置" });
    await within(setupSection).findByText("$6,682.03");

    await user.click(within(setupSection).getByRole("button", { name: "充值" }));

    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByText("JiMu-API 在线充值")).toBeInTheDocument();
    expect(
      await within(dialog).findByText("单笔满 ¥100 额外赠送 10%"),
    ).toBeInTheDocument();
    expect(
      within(dialog).getByRole("button", { name: "支付宝立即充值" }),
    ).toBeInTheDocument();

    await user.click(within(dialog).getByRole("button", { name: /^¥50$/ }));
    expect(within(dialog).getByText("¥50.00")).toBeInTheDocument();
    expect(within(dialog).getByText("$7.00")).toBeInTheDocument();

    await user.click(
      within(dialog).getByRole("button", { name: "支付宝立即充值" }),
    );
    await waitFor(() =>
      expect(createOrderPayloads).toEqual([
        { amount: 50, paymentType: "alipay" },
      ]),
    );

    expect(
      await within(dialog).findByText("请使用支付宝扫一扫支付"),
    ).toBeInTheDocument();
    expect(
      within(dialog).getByRole("img", { name: "支付二维码" }),
    ).toBeInTheDocument();

    await user.click(within(dialog).getByRole("button", { name: "我已完成支付" }));
    await waitFor(() =>
      expect(verifyPayloads).toEqual([{ outTradeNo: "JM_ORDER_9001" }]),
    );
    expect(await within(dialog).findByText("充值已到账")).toBeInTheDocument();
    expect(
      await within(setupSection).findByText("$6,689.03"),
    ).toBeInTheDocument();
  });

  it("opens external checkout URL for redirect payment mode and cancels order cleanly", async () => {
    const user = userEvent.setup();
    const openedUrls: string[] = [];
    const cancelledOrderIds: number[] = [];

    server.use(
      http.post(`${TAURI_ENDPOINT}/open_external`, async ({ request }) => {
        const body = (await request.json()) as { url: string };
        openedUrls.push(body.url);
        return HttpResponse.json(true);
      }),
      http.post(
        `${TAURI_ENDPOINT}/jimu_account_create_payment_order`,
        async () =>
          HttpResponse.json({
            orderId: 9002,
            outTradeNo: "JM_ORDER_9002",
            amount: 50,
            payAmount: 50,
            currency: "CNY",
            status: "PENDING",
            paymentType: "alipay",
            paymentMode: "redirect",
            qrCode: null,
            payUrl: "https://pay.jimu88.com/alipay/9002",
            expiresAt: new Date(Date.now() + 30 * 60_000).toISOString(),
            requiresHostedWeb: false,
          }),
      ),
      http.post(
        `${TAURI_ENDPOINT}/jimu_account_cancel_payment_order`,
        async ({ request }) => {
          const body = (await request.json()) as { orderId: number };
          cancelledOrderIds.push(body.orderId);
          return HttpResponse.json(null);
        },
      ),
    );

    renderWorkbench();

    const setupSection = screen.getByRole("region", { name: "使用设置" });
    await within(setupSection).findByText("$6,682.03");
    await user.click(within(setupSection).getByRole("button", { name: "充值" }));

    const dialog = await screen.findByRole("dialog");
    await user.click(
      await within(dialog).findByRole("button", { name: "支付宝立即充值" }),
    );

    await waitFor(() =>
      expect(openedUrls).toEqual(["https://pay.jimu88.com/alipay/9002"]),
    );
    expect(
      await within(dialog).findByText("已在浏览器打开支付宝支付页"),
    ).toBeInTheDocument();

    await user.click(within(dialog).getByRole("button", { name: "取消订单" }));
    await waitFor(() => expect(cancelledOrderIds).toEqual([9002]));
    expect(
      await within(dialog).findByRole("button", { name: "支付宝立即充值" }),
    ).toBeInTheDocument();
  });

  it("guides logged-out users to login from Hero CTA and still allows switching to OpenAI Official via menu", async () => {
    const user = userEvent.setup();
    const onSwitch = vi.fn();

    server.use(
      http.post(`${TAURI_ENDPOINT}/jimu_account_status`, () =>
        HttpResponse.json({
          loggedIn: false,
          user: null,
          keys: [],
          groups: [],
          selectedKeyId: null,
          appliedKeyId: null,
          appliedKeyMasked: null,
        }),
      ),
    );

    renderWorkbench(undefined, { onSwitch });

    const heroSection = screen.getByRole("region", { name: "Codex 状态" });
    expect(
      await within(heroSection).findByText("先登录 JiMu 账号"),
    ).toBeInTheDocument();
    await user.click(
      within(heroSection).getByRole("button", { name: "登录 / 注册账号" }),
    );
    expect(document.querySelector("#jimu-login-email")).toHaveFocus();

    const setupSection = screen.getByRole("region", { name: "使用设置" });
    await user.click(
      within(setupSection).getByRole("button", { name: "账号与更多" }),
    );
    await user.click(
      await screen.findByRole("menuitem", { name: "切换到 OpenAI 官方账号" }),
    );
    expect(onSwitch).toHaveBeenCalledWith(
      expect.objectContaining({ id: CODEX_OFFICIAL_PROVIDER_ID }),
    );
    expect(
      within(setupSection).getByText("OpenAI 官方账号"),
    ).toBeInTheDocument();

    await user.click(
      within(setupSection).getByRole("button", { name: "切回 JiMu-API" }),
    );
    expect(
      await within(setupSection).findByRole("button", {
        name: "登录 JiMu 账号并自动拉取密钥",
      }),
    ).toBeInTheDocument();
  });

  it("guides logged-in users without an applied key to pick a key manually without auto-selecting or auto-applying", async () => {
    const user = userEvent.setup();
    const upsertPayloads: Array<{ keyId: number; model?: string | null }> = [];

    server.use(
      http.post(`${TAURI_ENDPOINT}/jimu_account_status`, () =>
        HttpResponse.json({
          loggedIn: true,
          user: {
            id: 1,
            email: "arlenops@outlook.com",
            username: "arlenops",
            balance: 6682.03,
          },
          keys: [
            {
              id: 101,
              name: "codex-pro",
              keyMasked: "sk-883...71a9",
              status: "active",
              groupId: 3,
              groupName: "Codex Dedicated",
              platform: "openai",
              rateMultiplier: 0.88,
            },
            {
              id: 102,
              name: "backup-key",
              keyMasked: "sk-999...1234",
              status: "active",
              groupId: 3,
              groupName: "Codex Dedicated",
              platform: "openai",
              rateMultiplier: 1.0,
            },
          ],
          groups: [],
          selectedKeyId: null,
          appliedKeyId: null,
          appliedKeyMasked: null,
        }),
      ),
      http.post(
        `${TAURI_ENDPOINT}/jimu_account_upsert_provider`,
        async ({ request }) => {
          const body = (await request.json()) as {
            keyId: number;
            model?: string | null;
          };
          upsertPayloads.push(body);
          return HttpResponse.json(makeJimuProvider());
        },
      ),
    );

    renderWorkbench();

    const heroSection = screen.getByRole("region", { name: "Codex 状态" });
    expect(
      await within(heroSection).findByText("选择要使用的 API 密钥"),
    ).toBeInTheDocument();
    expect(upsertPayloads).toHaveLength(0);

    const setupSection = screen.getByRole("region", { name: "使用设置" });
    expect(
      within(setupSection).getByText("密钥 · 2 个可用（待应用）"),
    ).toBeInTheDocument();

    await user.click(
      within(heroSection).getByRole("button", { name: "去选择 API 密钥" }),
    );
    const firstOpt = await screen.findByRole("option", { name: /codex-pro/ });
    const secondOpt = await screen.findByRole("option", { name: /backup-key/ });
    expect(firstOpt).toHaveAttribute("aria-selected", "false");
    expect(secondOpt).toHaveAttribute("aria-selected", "false");

    await user.click(secondOpt);
    await waitFor(() =>
      expect(upsertPayloads).toEqual([{ keyId: 102, model: null }]),
    );
  });

  it("guides logged-in users with no keys to open 新建 API 密钥 dialog without auto-creating", async () => {
    const user = userEvent.setup();
    const createPayloads: unknown[] = [];

    server.use(
      http.post(`${TAURI_ENDPOINT}/jimu_account_status`, () =>
        HttpResponse.json({
          loggedIn: true,
          user: {
            id: 1,
            email: "arlenops@outlook.com",
            username: "arlenops",
            balance: 12.5,
          },
          keys: [],
          groups: [
            {
              id: 3,
              name: "Codex Dedicated",
              platform: "openai",
              rateMultiplier: 0.88,
            },
          ],
          selectedKeyId: null,
          appliedKeyId: null,
          appliedKeyMasked: null,
        }),
      ),
      http.post(
        `${TAURI_ENDPOINT}/jimu_account_create_key`,
        async ({ request }) => {
          createPayloads.push(await request.json());
          return HttpResponse.json({});
        },
      ),
    );

    renderWorkbench();

    const heroSection = screen.getByRole("region", { name: "Codex 状态" });
    expect(
      await within(heroSection).findByText("新建一个 API 密钥"),
    ).toBeInTheDocument();
    expect(createPayloads).toHaveLength(0);

    await user.click(
      within(heroSection).getByRole("button", { name: "新建 API 密钥" }),
    );
    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByText("新建 API 密钥")).toBeInTheDocument();
    expect(createPayloads).toHaveLength(0);
  });

  it("prompts user to pick an image-group key when AI 生图 is enabled without key config", async () => {
    server.use(
      http.post(`${TAURI_ENDPOINT}/get_codex_image_enhancement_status`, () =>
        HttpResponse.json({
          enabled: true,
          mcpEnabled: true,
          mcpRegistered: true,
          skillEnabled: true,
          skillInstalled: true,
          serverId: "jimu_image",
          skillDirectory: "jimu-image-gen",
        }),
      ),
    );

    renderWorkbench();

    const togglesSection = await screen.findByRole("region", {
      name: "常用功能",
    });
    expect(
      await within(togglesSection).findByText("请先点「设置」选择生图分组密钥"),
    ).toBeInTheDocument();
  });
});
