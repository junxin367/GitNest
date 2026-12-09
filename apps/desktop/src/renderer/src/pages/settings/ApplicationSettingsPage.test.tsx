/** @vitest-environment jsdom */

import React, { act } from "react";
import { createRoot } from "react-dom/client";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";

import {
  createDefaultAppSettings,
  type ExternalTerminalProfileDto,
  type GitEnvironmentDto
} from "@gitnest/contracts";

import type { AppSettingsController } from "../../features/settings/useAppSettings";
import { ApplicationSettingsPage } from "./ApplicationSettingsPage";

(globalThis as typeof globalThis & {
  IS_REACT_ACT_ENVIRONMENT: boolean;
}).IS_REACT_ACT_ENVIRONMENT = true;

describe("ApplicationSettingsPage", () => {
  it("defaults to automatic Fetch and can explicitly persist startup-only or manual fetching", async () => {
    vi.stubGlobal("React", React);
    const container = document.createElement("div");
    document.body.append(container);
    const root = createRoot(container);
    const controller = settingsController();
    try {
      await act(async () => root.render(
        <ApplicationSettingsPage appSettings={controller} initialSection="git"
          gitEnvironment={null} terminalProfiles={[]} />
      ));
      const options = () => Array.from(
        container.querySelectorAll<HTMLButtonElement>("#settings-git-fetch button")
      );
      const automatic = options().find(button => button.textContent?.includes("自动 Fetch（推荐）"));
      expect(automatic?.classList.contains("active")).toBe(true);
      await act(async () => options().find(button => button.textContent?.includes("手动 Fetch"))?.click());
      expect(controller.update).toHaveBeenLastCalledWith({
        git: { autoFetch: false, fetchMode: "manual" }
      });
      await act(async () => options().find(button => button.textContent?.includes("启动时检查"))?.click());
      expect(controller.update).toHaveBeenLastCalledWith({
        git: { autoFetch: false, fetchMode: "startup" }
      });
      await act(async () => automatic?.click());
      expect(controller.update).toHaveBeenLastCalledWith({
        git: { autoFetch: true, fetchMode: "manual" }
      });
    } finally {
      act(() => root.unmount());
      container.remove();
      vi.unstubAllGlobals();
    }
  });

  it("shows the application setting sections and no removable dangerous-operation switch", () => {
    vi.stubGlobal("React", React);
    try {
      const html = renderToStaticMarkup(
        <ApplicationSettingsPage
          appSettings={settingsController()}
          gitEnvironment={null}
          terminalProfiles={[]}
        />
      );
      const document = new DOMParser().parseFromString(
        html,
        "text/html"
      );
      expect(document.querySelector(".settings-sidebar h1")?.textContent).toBe("设置");
      expect(document.querySelector(".settings-sidebar nav")).not.toBeNull();
      const navigationLabels = Array.from(
        document.querySelectorAll(
          'nav[aria-label="设置分组"] .settings-nav-item'
        )
      ).map((button) =>
        button
          .querySelector(".settings-nav-item-title")
          ?.textContent?.trim()
      );

      expect(navigationLabels).toEqual([
        "通用",
        "主题设置",
        "AI 提交信息",
        "Git",
        "账号与认证"
      ]);
      expect(
        Array.from(
          document.querySelectorAll(
            'nav[aria-label="设置分组"] .settings-nav-subitem'
          )
        ).map((button) => button.textContent?.trim())
      ).toEqual(["应用行为", "默认终端", "当前偏好"]);
      expect(
        document.querySelector(
          'nav[aria-label="设置分组"] .settings-nav-subitem[aria-current="location"]'
        )?.textContent
      ).toBe("应用行为");
      expect(html).not.toContain("快捷键");
      expect(html).not.toContain("危险操作前确认");
      expect(html).not.toContain("危险操作始终确认");
      expect(html).not.toContain("无法在设置中关闭");
      expect(html).not.toContain("重新读取");
    } finally {
      vi.unstubAllGlobals();
    }
  });

  it("expands card navigation, scrolls to anchors, and tracks the visible card", async () => {
    vi.stubGlobal("React", React);
    const container = document.createElement("div");
    document.body.append(container);
    const root = createRoot(container);
    const scrollIntoView = vi.fn();
    const originalScrollIntoView =
      Object.getOwnPropertyDescriptor(
        HTMLElement.prototype,
        "scrollIntoView"
      );
    Object.defineProperty(
      HTMLElement.prototype,
      "scrollIntoView",
      {
        configurable: true,
        value: scrollIntoView
      }
    );

    try {
      await act(async () => {
        root.render(
          <ApplicationSettingsPage
            appSettings={settingsController()}
            gitEnvironment={null}
            terminalProfiles={[]}
          />
        );
      });
      const gitNavigationItem = Array.from(
        container.querySelectorAll<HTMLButtonElement>(
          ".settings-nav-item"
        )
      ).find(
        (button) =>
          button.querySelector(".settings-nav-item-title")
            ?.textContent === "Git"
      );
      await act(async () => {
        gitNavigationItem?.click();
      });

      expect(
        Array.from(
          container.querySelectorAll(".settings-nav-subitem")
        ).map((button) => button.textContent?.trim())
      ).toEqual([
        "Git 运行环境",
        "远程检查策略",
        "Push 同步策略"
      ]);
      expect(
        container.querySelector(
          '.settings-nav-subitem[aria-current="location"]'
        )?.textContent
      ).toBe("Git 运行环境");

      scrollIntoView.mockClear();
      const pushNavigationItem = Array.from(
        container.querySelectorAll<HTMLButtonElement>(
          ".settings-nav-subitem"
        )
      ).find(
        (button) => button.textContent === "Push 同步策略"
      );
      await act(async () => {
        pushNavigationItem?.click();
      });
      expect(scrollIntoView).toHaveBeenCalledWith({
        behavior: "smooth",
        block: "start"
      });
      expect(
        container.querySelector(
          '.settings-nav-subitem[aria-current="location"]'
        )?.textContent
      ).toBe("Push 同步策略");

      const scrollHost = container.querySelector<HTMLElement>(
        ".settings-page-scroll"
      );
      const environmentCard =
        container.querySelector<HTMLElement>(
          "#settings-git-environment"
        );
      const fetchCard = container.querySelector<HTMLElement>(
        "#settings-git-fetch"
      );
      const pushCard = container.querySelector<HTMLElement>(
        "#settings-git-push"
      );
      scrollHost?.dispatchEvent(new Event("scrollend"));
      Object.defineProperties(scrollHost, {
        clientHeight: {
          configurable: true,
          value: 800
        },
        scrollHeight: {
          configurable: true,
          value: 2000
        },
        scrollTop: {
          configurable: true,
          value: 600
        }
      });
      vi.spyOn(
        scrollHost as HTMLElement,
        "getBoundingClientRect"
      ).mockReturnValue(rectAt(0, 800));
      vi.spyOn(
        environmentCard as HTMLElement,
        "getBoundingClientRect"
      ).mockReturnValue(rectAt(-400));
      vi.spyOn(
        fetchCard as HTMLElement,
        "getBoundingClientRect"
      ).mockReturnValue(rectAt(40));
      vi.spyOn(
        pushCard as HTMLElement,
        "getBoundingClientRect"
      ).mockReturnValue(rectAt(500));

      await act(async () => {
        scrollHost?.dispatchEvent(
          new Event("scroll", { bubbles: true })
        );
      });
      expect(
        container.querySelector(
          '.settings-nav-subitem[aria-current="location"]'
        )?.textContent
      ).toBe("远程检查策略");
    } finally {
      act(() => root.unmount());
      container.remove();
      if (originalScrollIntoView) {
        Object.defineProperty(
          HTMLElement.prototype,
          "scrollIntoView",
          originalScrollIntoView
        );
      } else {
        Reflect.deleteProperty(
          HTMLElement.prototype,
          "scrollIntoView"
        );
      }
      vi.unstubAllGlobals();
    }
  });

  it("updates the main-window close behavior", () => {
    vi.stubGlobal("React", React);
    const container = document.createElement("div");
    document.body.append(container);
    const root = createRoot(container);
    const appSettings = settingsController();

    try {
      act(() => {
        root.render(
          <ApplicationSettingsPage
            appSettings={appSettings}
            gitEnvironment={null}
            terminalProfiles={[]}
          />
        );
      });

      const trayOption = Array.from(
        container.querySelectorAll<HTMLButtonElement>(
          ".settings-option"
        )
      ).find((button) =>
        button.textContent?.includes("最小化到托盘")
      );
      const quitOption = Array.from(
        container.querySelectorAll<HTMLButtonElement>(
          ".settings-option"
        )
      ).find((button) =>
        button.textContent?.includes("退出应用")
      );

      expect(trayOption?.getAttribute("aria-pressed")).toBe(
        "false"
      );
      expect(quitOption?.getAttribute("aria-pressed")).toBe(
        "true"
      );
      act(() => trayOption?.click());
      expect(appSettings.update).toHaveBeenCalledWith({
        general: { closeBehavior: "tray" }
      });
    } finally {
      act(() => root.unmount());
      container.remove();
      vi.unstubAllGlobals();
    }
  });

  it("derives the first-load skeleton from the inert real settings layout", () => {
    vi.stubGlobal("React", React);
    try {
      const html = renderToStaticMarkup(
        <ApplicationSettingsPage
          appSettings={settingsController({
            loaded: false,
            loading: true
          })}
          gitEnvironment={null}
          terminalProfiles={[]}
        />
      );

      expect(html).toContain("gn-skeleton-surface");
      expect(html).toContain("application-settings-page");
      expect(html).toContain('aria-label="正在读取应用设置"');
      expect(html).toContain("settings-nav-item-title");
      expect(html).toContain('class="gn-auto-skeleton-content" inert="" aria-hidden="true"');
      expect(html).not.toContain("应用设置读取失败");
    } finally {
      vi.unstubAllGlobals();
    }
  });

  it("shows a retryable first-read failure instead of editable default settings", () => {
    vi.stubGlobal("React", React);
    const container = document.createElement("div");
    document.body.append(container);
    const root = createRoot(container);
    const appSettings = settingsController({
      loaded: false,
      loading: false,
      error: {
        code: "COMMAND_FAILED",
        message: "settings unavailable",
        details: {}
      }
    });
    try {
      act(() => {
        root.render(
          <ApplicationSettingsPage
            appSettings={appSettings}
            gitEnvironment={null}
            terminalProfiles={[]}
          />
        );
      });
      expect(container.textContent).toContain("settings unavailable");
      expect(container.querySelector(".settings-layout")).toBeNull();
      expect(container.querySelector(".gn-skeleton-surface")).toBeNull();
      const retry = Array.from(
        container.querySelectorAll<HTMLButtonElement>("button")
      ).find((button) => button.textContent?.includes("重新读取"));
      expect(retry).toBeDefined();
      act(() => retry?.click());
      expect(appSettings.reload).toHaveBeenCalledOnce();
    } finally {
      act(() => root.unmount());
      container.remove();
      vi.unstubAllGlobals();
    }
  });

  it("only shows the saved-terminal warning when an available fallback is selected", () => {
    vi.stubGlobal("React", React);
    const container = document.createElement("div");
    document.body.append(container);
    const root = createRoot(container);
    const settings = createDefaultAppSettings();
    settings.general.defaultTerminalKind = "git-bash";
    const terminalLabel = "PowerShell 团队专用终端".repeat(8);
    try {
      act(() => root.render(
        <ApplicationSettingsPage
          appSettings={settingsController({ loaded: false, loading: true })}
          gitEnvironment={null}
          terminalProfiles={[]}
        />
      ));
      expect(container.querySelector(".settings-inline-warning")).toBeNull();
      expect(container.querySelector(".settings-terminal-note")).toBeNull();
      act(() => root.render(
        <ApplicationSettingsPage
          appSettings={settingsController({ settings })}
          gitEnvironment={null}
          terminalProfiles={[{
            kind: "powershell",
            label: terminalLabel
          }]}
        />
      ));
      const warning = container.querySelector(".settings-inline-warning");
      expect(warning?.textContent).toContain("已保存的终端当前不可用，暂时回退到");
      expect(warning?.textContent).toContain(terminalLabel);
      expect(warning?.textContent).toContain("原选择会被保留");
      act(() => root.render(
        <ApplicationSettingsPage
          appSettings={settingsController({ settings })}
          gitEnvironment={null}
          terminalProfiles={[{ kind: "git-bash", label: "Git Bash" }]}
        />
      ));
      expect(container.querySelector(".settings-inline-warning")).toBeNull();
      act(() => root.render(
        <ApplicationSettingsPage
          appSettings={settingsController({ settings })}
          gitEnvironment={null}
          terminalProfiles={[]}
        />
      ));
      expect(container.querySelector(".settings-inline-warning")).toBeNull();
      act(() => root.render(
        <ApplicationSettingsPage
          appSettings={settingsController()}
          gitEnvironment={null}
          terminalProfiles={[{ kind: "powershell", label: terminalLabel }]}
        />
      ));
      expect(container.querySelector(".settings-inline-warning")).toBeNull();
    } finally {
      act(() => root.unmount());
      container.remove();
      vi.unstubAllGlobals();
    }
  });

  it("defers portal feedback and keeps layout inert until settings are loaded", async () => {
    vi.stubGlobal("React", React);
    const container = document.createElement("div");
    document.body.append(container);
    const root = createRoot(container);
    const render = (loaded: boolean) => root.render(
      <ApplicationSettingsPage
        appSettings={settingsController({
          loaded,
          loading: !loaded,
          notice: "loaded feedback"
        })}
        gitEnvironment={null}
        initialSection="general"
        terminalProfiles={[]}
      />
    );
    try {
      await act(async () => render(false));
      expect(container.querySelector("#settings-general-behavior")).not.toBeNull();
      expect(document.body.textContent).not.toContain("loaded feedback");
      expect(container.querySelector(".gn-auto-skeleton-content")?.hasAttribute("inert")).toBe(true);
      await act(async () => render(true));
      expect(document.body.textContent).toContain("loaded feedback");
      expect(container.querySelector(".gn-auto-skeleton-content")?.hasAttribute("inert")).toBe(false);
    } finally {
      act(() => root.unmount());
      container.remove();
      vi.unstubAllGlobals();
    }
  });

  it("keeps loaded settings visible during a background reload", () => {
    vi.stubGlobal("React", React);
    try {
      const html = renderToStaticMarkup(
        <ApplicationSettingsPage
          appSettings={settingsController({ loading: true })}
          gitEnvironment={null}
          terminalProfiles={[]}
        />
      );
      expect(html).toContain("settings-nav-item-title");
      expect(html).not.toContain("gn-skeleton-surface");
    } finally {
      vi.unstubAllGlobals();
    }
  });

  it("shows only system Git authentication in the account section", () => {
    vi.stubGlobal("React", React);
    try {
      const html = renderToStaticMarkup(
        <ApplicationSettingsPage
          appSettings={settingsController()}
          gitEnvironment={null}
          initialSection="account"
          terminalProfiles={[]}
        />
      );
      const document = new DOMParser().parseFromString(
        html,
        "text/html"
      );
      const titles = Array.from(
        document.querySelectorAll(".settings-card-title")
      ).map((item) => item.textContent?.trim());
      const activeNavigationItem = document.querySelector(
        'nav[aria-label="设置分组"] button[aria-current="page"]'
      );

      expect(titles).toEqual(["系统 Git 认证"]);
      expect(activeNavigationItem?.textContent).toContain(
        "系统 Git 凭据"
      );
      expect(html).toContain(
        "所有远程 Git 操作均使用系统认证"
      );
      expect(html).not.toContain("添加 GitNest 账号");
      expect(html).not.toContain("GitNest 账号中心");
      expect(html).not.toContain("HTTPS Token");
      expect(html).not.toContain("仓库绑定");
    } finally {
      vi.unstubAllGlobals();
    }
  });

  it("groups the current preferences by their purpose", () => {
    vi.stubGlobal("React", React);
    try {
      const html = renderToStaticMarkup(
        <ApplicationSettingsPage
          appSettings={settingsController()}
          gitEnvironment={null}
          terminalProfiles={[]}
        />
      );
      const document = new DOMParser().parseFromString(
        html,
        "text/html"
      );
      const groups = Array.from(
        document.querySelectorAll(".settings-preference-group")
      );
      const preferenceLabelsByGroup = Object.fromEntries(
        groups.map((group) => [
          group
            .querySelector(".settings-preference-group-title")
            ?.textContent?.trim(),
          Array.from(group.querySelectorAll("dt")).map((item) =>
            item.textContent?.trim()
          )
        ])
      );

      expect(preferenceLabelsByGroup).toEqual({
        差异查看: ["Diff 布局", "自动换行"],
        提交体验: ["提交区域高度"]
      });
      expect(html).not.toContain("界面主题");
      expect(html).not.toContain("文件浏览");
      expect(html).not.toContain("变更文件视图");
      expect(html).not.toContain("树形目录");
      expect(
        groups.every(
          (group) =>
            group.getAttribute("aria-labelledby") ===
            group.querySelector("h3")?.id
        )
      ).toBe(true);
    } finally {
      vi.unstubAllGlobals();
    }
  });

  it("uses the shared dropdown menu for the default terminal", () => {
    vi.stubGlobal("React", React);
    const container = document.createElement("div");
    document.body.append(container);
    const root = createRoot(container);
    const appSettings = settingsController();
    const terminalProfiles: ExternalTerminalProfileDto[] = [
      {
        kind: "windows-terminal",
        label: "Windows Terminal"
      },
      {
        kind: "powershell",
        label: "PowerShell"
      }
    ];

    try {
      act(() => {
        root.render(
          <ApplicationSettingsPage
            appSettings={appSettings}
            gitEnvironment={null}
            terminalProfiles={terminalProfiles}
          />
        );
      });

      const trigger = container.querySelector<HTMLButtonElement>(
        '[aria-label="选择默认终端"]'
      );
      expect(trigger).not.toBeNull();
      expect(trigger?.classList).toContain("gn-button");
      expect(trigger?.classList).toContain(
        "gn-select__trigger"
      );
      expect(trigger?.dataset.size).toBe("medium");
      expect(trigger?.textContent).toContain("Windows Terminal");
      expect(container.querySelector("select")).toBeNull();

      act(() => trigger?.click());

      const menu = document.body.querySelector(
        '[aria-label="默认终端选项"]'
      );
      expect(menu?.getAttribute("role")).toBe("menu");
      const powerShell = Array.from(
        menu?.querySelectorAll<HTMLButtonElement>(
          '[role="menuitemradio"]'
        ) ?? []
      ).find((item) => item.textContent?.includes("PowerShell"));

      act(() => powerShell?.click());

      expect(appSettings.update).toHaveBeenCalledWith({
        general: {
          defaultTerminalKind: "powershell"
        }
      });
      expect(document.activeElement).toBe(trigger);
    } finally {
      act(() => root.unmount());
      container.remove();
      vi.unstubAllGlobals();
    }
  });

  it("matches the prototype Git environment information card", () => {
    vi.stubGlobal("React", React);
    const gitEnvironment: GitEnvironmentDto = {
      executablePath: "C:\\Program Files\\Git\\cmd\\git.exe",
      version: "2.53.0.windows.3",
      lfs: {
        available: true,
        version: "3.7.1"
      },
      identity: {
        name: "GitNest User",
        email: "gitnest@example.com"
      },
      credentialHelpers: ["manager"],
      ssh: {
        command: "ssh",
        authSockConfigured: true,
        configPath: "C:\\Users\\test\\.ssh\\config",
        configExists: true
      },
      detectedAt: "2026-09-24T00:00:00.000Z"
    };

    try {
      const html = renderToStaticMarkup(
        <ApplicationSettingsPage
          appSettings={settingsController()}
          gitEnvironment={gitEnvironment}
          initialSection="git"
          terminalProfiles={[]}
        />
      );
      const document = new DOMParser().parseFromString(
        html,
        "text/html"
      );
      const card = Array.from(
        document.querySelectorAll(".settings-card")
      ).find(
        (item) =>
          item.querySelector(".settings-card-title")?.textContent ===
          "Git 运行环境"
      );
      const badge = card?.querySelector(
        ".settings-card-header > .status-pill"
      );
      const items = card?.querySelectorAll(".settings-info-item");

      expect(badge?.textContent).toContain("可用");
      expect(badge?.classList.contains("green")).toBe(true);
      expect(badge?.querySelector(".icon")).not.toBeNull();
      expect(items).toHaveLength(2);
      expect(card?.textContent).toContain("Git 版本");
      expect(card?.textContent).toContain(gitEnvironment.version);
      expect(card?.textContent).toContain("执行文件");
      expect(card?.textContent).toContain(
        gitEnvironment.executablePath
      );
      expect(card?.querySelector(".detail-list")).toBeNull();
    } finally {
      vi.unstubAllGlobals();
    }
  });

  it("reveals a stored AI API Key on demand without rewriting it", async () => {
    vi.stubGlobal("React", React);
    const readAiApiKey = vi.fn(
      async ({ reveal }: { reveal: boolean }) => ({
        ok: true as const,
        value: {
          apiKey: reveal ? "sk-stored-secret" : null,
          length: 16
        }
      })
    );
    vi.stubGlobal("gitnest", {
      settings: { readAiApiKey }
    });
    const container = document.createElement("div");
    document.body.append(container);
    const root = createRoot(container);
    const settings = createDefaultAppSettings();
    settings.ai.apiKeyConfigured = true;
    const appSettings = settingsController({ settings });

    try {
      await act(async () => {
        root.render(
          <ApplicationSettingsPage
            appSettings={appSettings}
            gitEnvironment={null}
            initialSection="ai"
            terminalProfiles={[]}
          />
        );
        await Promise.resolve();
      });

      const getKeyInput = () =>
        container.querySelector<HTMLInputElement>("#ai-api-key");
      const keyInput = getKeyInput();
      expect(keyInput?.type).toBe("password");
      expect(keyInput?.value).toBe("*".repeat(16));
      expect(keyInput?.readOnly).toBe(true);
      expect(container.textContent).not.toContain("清空 Key");
      expect(readAiApiKey).toHaveBeenCalledWith({
        reveal: false
      });

      await act(async () => {
        container
          .querySelector<HTMLButtonElement>(
            '[aria-label="显示 API Key"]'
          )
          ?.click();
        await Promise.resolve();
      });

      expect(readAiApiKey).toHaveBeenCalledTimes(2);
      expect(readAiApiKey).toHaveBeenLastCalledWith({
        reveal: true
      });
      expect(getKeyInput()?.type).toBe("text");
      expect(getKeyInput()?.value).toBe("sk-stored-secret");
      expect(getKeyInput()?.readOnly).toBe(false);

      act(() => {
        container
          .querySelector<HTMLButtonElement>(
            '[aria-label="隐藏 API Key"]'
          )
          ?.click();
      });
      expect(getKeyInput()?.type).toBe("password");
      expect(getKeyInput()?.value).toBe("*".repeat(16));
      expect(getKeyInput()?.readOnly).toBe(true);

      const save = Array.from(
        container.querySelectorAll<HTMLButtonElement>("button")
      ).find((button) =>
        button.textContent?.includes("保存 AI 设置")
      );
      await act(async () => {
        save?.click();
        await Promise.resolve();
      });

      const savedAiPatch = vi.mocked(appSettings.update).mock
        .calls.at(-1)?.[0].ai;
      expect(savedAiPatch).not.toHaveProperty("apiKey");
    } finally {
      act(() => root.unmount());
      container.remove();
      vi.unstubAllGlobals();
    }
  });

  it("ignores a late key reveal after leaving AI settings and allows a fresh reveal", async () => {
    vi.stubGlobal("React", React);
    const firstReveal = deferred<{
      ok: true;
      value: { apiKey: string; length: number };
    }>();
    const secondReveal = deferred<{
      ok: true;
      value: { apiKey: string; length: number };
    }>();
    const reveal = vi.fn()
      .mockReturnValueOnce(firstReveal.promise)
      .mockReturnValueOnce(secondReveal.promise);
    vi.stubGlobal("gitnest", {
      settings: {
        readAiApiKey: vi.fn(({ reveal: requested }: { reveal: boolean }) =>
          requested
            ? reveal()
            : Promise.resolve({
                ok: true,
                value: { apiKey: null, length: 15 }
              })
        )
      }
    });
    const container = document.createElement("div");
    document.body.append(container);
    const root = createRoot(container);
    const settings = createDefaultAppSettings();
    settings.ai.apiKeyConfigured = true;
    const appSettings = settingsController({ settings });
    const render = (section: "ai" | "general") =>
      root.render(
        <ApplicationSettingsPage
          appSettings={appSettings}
          gitEnvironment={null}
          initialSection={section}
          terminalProfiles={[]}
        />
      );
    const revealButton = () =>
      container.querySelector<HTMLButtonElement>(
        '[aria-label="显示 API Key"]'
      )!;

    try {
      await act(async () => render("ai"));
      act(() => revealButton().click());
      await act(async () => render("general"));
      await act(async () => render("ai"));
      expect(revealButton().disabled).toBe(false);
      act(() => revealButton().click());

      await act(async () =>
        firstReveal.resolve({
          ok: true,
          value: { apiKey: "fake-old-secret", length: 15 }
        })
      );
      expect(
        container.querySelector<HTMLInputElement>("#ai-api-key")?.type
      ).toBe("password");
      expect(revealButton().disabled).toBe(true);

      await act(async () =>
        secondReveal.resolve({
          ok: true,
          value: { apiKey: "fake-new-secret", length: 15 }
        })
      );
      expect(
        container.querySelector<HTMLInputElement>("#ai-api-key")?.value
      ).toBe("fake-new-secret");
      expect(
        container.querySelector<HTMLInputElement>("#ai-api-key")?.type
      ).toBe("text");
    } finally {
      act(() => root.unmount());
      container.remove();
      vi.unstubAllGlobals();
    }
  });

  it("saves a newly entered AI API Key while hiding it by default", async () => {
    vi.stubGlobal("React", React);
    const container = document.createElement("div");
    document.body.append(container);
    const root = createRoot(container);
    const appSettings = settingsController();

    try {
      act(() => {
        root.render(
          <ApplicationSettingsPage
            appSettings={appSettings}
            gitEnvironment={null}
            initialSection="ai"
            terminalProfiles={[]}
          />
        );
      });

      const getKeyInput = () =>
        container.querySelector<HTMLInputElement>("#ai-api-key");
      const keyInput = getKeyInput();
      expect(keyInput?.type).toBe("password");
      expect(keyInput?.readOnly).toBe(false);

      act(() => {
        setNativeInputValue(keyInput, "sk-current-draft");
        keyInput?.dispatchEvent(
          new Event("input", { bubbles: true })
        );
        container
          .querySelector<HTMLButtonElement>(
            '[aria-label="显示 API Key"]'
          )
          ?.click();
      });
      expect(getKeyInput()?.type).toBe("text");
      expect(getKeyInput()?.value).toBe("sk-current-draft");

      await act(async () => {
        Array.from(
          container.querySelectorAll<HTMLButtonElement>("button")
        )
          .find((button) =>
            button.textContent?.includes("保存 AI 设置")
          )
          ?.click();
        await Promise.resolve();
      });

      expect(appSettings.update).toHaveBeenCalledWith(
        {
          ai: expect.objectContaining({
            apiKey: "sk-current-draft"
          })
        },
        {
          notice: "AI 提交信息设置已保存。"
        }
      );
    } finally {
      act(() => root.unmount());
      container.remove();
      vi.unstubAllGlobals();
    }
  });

  it.each(["success", "failure", "rejection"] as const)(
    "ignores an outdated AI connection %s after editing and lets the user test again",
    async (outcome) => {
      vi.stubGlobal("React", React);
      const firstTest = deferred<unknown>();
      const testConnection = vi.fn()
        .mockReturnValueOnce(firstTest.promise)
        .mockResolvedValue({
          ok: true,
          value: { model: "new-model", endpoint: "https://new.example/v1" }
        });
      vi.stubGlobal("gitnest", { ai: { testConnection } });
      const container = document.createElement("div");
      document.body.append(container);
      const root = createRoot(container);
      const settings = createDefaultAppSettings();
      settings.ai.apiUrl = "https://old.example/v1";
      settings.ai.model = "old-model";
      const testButton = () => Array.from(
        container.querySelectorAll<HTMLButtonElement>("button")
      ).find((button) => /测试连接|测试中/.test(button.textContent ?? ""))!;
      const edit = (id: string, value: string) => {
        const input = container.querySelector<HTMLInputElement>(id);
        setNativeInputValue(input, value);
        input?.dispatchEvent(new Event("input", { bubbles: true }));
      };

      try {
        act(() => root.render(
          <ApplicationSettingsPage
            appSettings={settingsController({ settings })}
            gitEnvironment={null}
            initialSection="ai"
            terminalProfiles={[]}
          />
        ));
        act(() => edit("#ai-api-key", "fake-test-key"));
        act(() => testButton().click());
        expect(testButton().disabled).toBe(true);
        expect(testConnection).toHaveBeenCalledTimes(1);
        act(() => {
          edit("#ai-api-url", "https://new.example/v1");
          edit("#ai-model", "new-model");
        });

        await act(async () => firstTest.resolve(
          outcome === "success"
            ? {
                ok: true,
                value: { model: "old-model", endpoint: "https://old.example/v1" }
              }
            : outcome === "failure"
              ? {
                  ok: false,
                  error: { code: "COMMAND_FAILED", message: "old connection failed" }
                }
              : Promise.reject(new Error("old transport failed"))
        ));

        expect(document.body.textContent).not.toContain("AI 连接测试成功");
        expect(document.body.textContent).not.toContain("AI 连接测试失败");
        expect(testButton().disabled).toBe(false);
        await act(async () => testButton().click());
        expect(testConnection).toHaveBeenLastCalledWith({
          apiUrl: "https://new.example/v1",
          model: "new-model",
          apiKey: "fake-test-key"
        });
        expect(document.body.textContent).toContain("AI 连接测试成功");
        expect(document.body.textContent).toContain("new-model");
        act(() => edit("#ai-model", "third-model"));
        expect(document.body.textContent).not.toContain("AI 连接测试成功");
      } finally {
        act(() => root.unmount());
        container.remove();
        vi.unstubAllGlobals();
      }
    }
  );

  it("preserves unsaved AI fields across unrelated settings updates", () => {
    vi.stubGlobal("React", React);
    const container = document.createElement("div");
    document.body.append(container);
    const root = createRoot(container);
    const appSettings = settingsController();
    const render = (controller: AppSettingsController) => {
      root.render(
        <ApplicationSettingsPage
          appSettings={controller}
          gitEnvironment={null}
          initialSection="ai"
          terminalProfiles={[]}
        />
      );
    };

    try {
      act(() => render(appSettings));
      const input =
        container.querySelector<HTMLInputElement>("#ai-api-url");
      act(() => {
        setNativeInputValue(input, "https://draft.example/v1");
        input?.dispatchEvent(new Event("input", { bubbles: true }));
      });

      act(() =>
        render({
          ...appSettings,
          settings: {
            ...appSettings.settings,
            appearance: { theme: "light" },
            ai: {
              ...appSettings.settings.ai,
              apiUrl: "https://persisted.example/v1"
            }
          }
        })
      );

      expect(
        container.querySelector<HTMLInputElement>("#ai-api-url")
          ?.value
      ).toBe("https://draft.example/v1");
    } finally {
      act(() => root.unmount());
      container.remove();
      vi.unstubAllGlobals();
    }
  });

  it("does not replace a newer AI draft when an earlier save finishes", async () => {
    vi.stubGlobal("React", React);
    const container = document.createElement("div");
    document.body.append(container);
    const root = createRoot(container);
    const pendingSave = deferred<boolean>();
    const appSettings = settingsController({
      update: vi.fn(() => pendingSave.promise)
    });

    try {
      act(() => {
        root.render(
          <ApplicationSettingsPage
            appSettings={appSettings}
            gitEnvironment={null}
            initialSection="ai"
            terminalProfiles={[]}
          />
        );
      });
      const input =
        container.querySelector<HTMLInputElement>("#ai-api-url");
      act(() => {
        setNativeInputValue(
          input,
          "https://submitted.example/v1"
        );
        input?.dispatchEvent(
          new Event("input", { bubbles: true })
        );
      });
      const save = Array.from(
        container.querySelectorAll<HTMLButtonElement>("button")
      ).find((button) =>
        button.textContent?.includes("保存 AI 设置")
      );
      act(() => save?.click());
      act(() => {
        setNativeInputValue(input, "https://newer.example/v1");
        input?.dispatchEvent(
          new Event("input", { bubbles: true })
        );
      });

      await act(async () => {
        pendingSave.resolve(true);
        await pendingSave.promise;
      });

      expect(
        container.querySelector<HTMLInputElement>("#ai-api-url")
          ?.value
      ).toBe("https://newer.example/v1");
    } finally {
      act(() => root.unmount());
      container.remove();
      vi.unstubAllGlobals();
    }
  });

  it("syncs theme polarity for light/dark presets and clears overrides for default presets", async () => {
    vi.stubGlobal("React", React);
    const container = document.createElement("div");
    document.body.append(container);
    const root = createRoot(container);
    const controller = settingsController();

    try {
      await act(async () => {
        root.render(
          <ApplicationSettingsPage
            appSettings={controller}
            gitEnvironment={null}
            initialSection="appearance"
            terminalProfiles={[]}
          />
        );
      });

      const presetButtons = () =>
        Array.from(
          container.querySelectorAll<HTMLButtonElement>(
            ".settings-theme-preset"
          )
        );
      const findPreset = (name: string) =>
        presetButtons().find((button) =>
          button.textContent?.includes(name)
        );

      expect(findPreset("默认深色")?.classList.contains("active")).toBe(
        true
      );
      expect(findPreset("默认浅色")?.classList.contains("active")).toBe(
        false
      );

      await act(async () => {
        findPreset("Solarized Light")?.click();
      });
      expect(controller.update).toHaveBeenLastCalledWith({
        appearance: {
          theme: "light",
          uiColor: "#268bd2",
          backgroundColor: "#fdf6e3"
        }
      });

      await act(async () => {
        findPreset("默认浅色")?.click();
      });
      expect(controller.update).toHaveBeenLastCalledWith({
        appearance: {
          theme: "light",
          uiColor: null,
          backgroundColor: null
        }
      });

      await act(async () => {
        findPreset("默认深色")?.click();
      });
      expect(controller.update).toHaveBeenLastCalledWith({
        appearance: {
          theme: "dark",
          uiColor: null,
          backgroundColor: null
        }
      });

      const bgInput =
        container.querySelector<HTMLInputElement>("#settings-bg-color");
      await act(async () => {
        setNativeInputValue(bgInput, "#ffffff");
        bgInput?.dispatchEvent(new Event("input", { bubbles: true }));
        bgInput?.dispatchEvent(new Event("change", { bubbles: true }));
      });
      expect(controller.update).toHaveBeenLastCalledWith({
        appearance: {
          theme: "light",
          backgroundColor: "#ffffff"
        }
      });
    } finally {
      act(() => root.unmount());
      container.remove();
      vi.unstubAllGlobals();
    }
  });
});

function setNativeInputValue(
  input: HTMLInputElement | null,
  value: string
): void {
  const setter = Object.getOwnPropertyDescriptor(
    HTMLInputElement.prototype,
    "value"
  )?.set;
  setter?.call(input, value);
}

function rectAt(top: number, height = 100): DOMRect {
  return {
    bottom: top + height,
    height,
    left: 0,
    right: 100,
    top,
    width: 100,
    x: 0,
    y: top,
    toJSON: () => ({})
  };
}

function settingsController(
  overrides: Partial<AppSettingsController> = {}
): AppSettingsController {
  return {
    settings: createDefaultAppSettings(),
    loaded: true,
    loading: false,
    saving: false,
    clearingKey: false,
    error: null,
    notice: null,
    reload: vi.fn(async () => undefined),
    update: vi.fn(async () => true),
    clearAiApiKey: vi.fn(async () => true),
    clearFeedback: vi.fn(),
    ...overrides
  };
}

function deferred<Value>() {
  let resolve!: (value: Value) => void;
  const promise = new Promise<Value>((resolvePromise) => {
    resolve = resolvePromise;
  });
  return { promise, resolve };
}
