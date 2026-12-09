import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

import { describe, expect, it } from "vitest";

function readCssBundle(
  sourceUrl: URL,
  visited = new Set<string>()
): string {
  const sourcePath = fileURLToPath(sourceUrl);
  if (visited.has(sourcePath)) {
    return "";
  }
  visited.add(sourcePath);

  const source = readFileSync(sourcePath, "utf8");
  return source.replace(
    /@import\s+["']([^"']+)["'];/g,
    (_, importPath: string) =>
      readCssBundle(new URL(importPath, sourceUrl), visited)
  );
}

function readCssRule(source: string, selector: string): string {
  const escapedSelector = selector.replace(
    /[.*+?^${}()|[\]\\]/g,
    "\\$&"
  );
  return (
    source.match(
      new RegExp(`${escapedSelector}\\s*\\{([^}]*)\\}`)
    )?.[1] ?? ""
  );
}

const css = readCssBundle(
  new URL(
    "../renderer/src/app/styles/global.css",
    import.meta.url
  )
);
const sharedButtonCss = readFileSync(
  fileURLToPath(
    new URL(
      "../renderer/src/shared/ui/primitives.css",
      import.meta.url
    )
  ),
  "utf8"
);
const sharedSelectSource = readFileSync(
  fileURLToPath(
    new URL(
      "../renderer/src/shared/ui/Select.tsx",
      import.meta.url
    )
  ),
  "utf8"
);
const sharedDialogSource = readFileSync(
  fileURLToPath(
    new URL(
      "../renderer/src/shared/ui/Dialog.tsx",
      import.meta.url
    )
  ),
  "utf8"
);
const globalSearchDialogSource = readFileSync(
  fileURLToPath(
    new URL(
      "../renderer/src/features/global-search/GlobalSearchDialog.tsx",
      import.meta.url
    )
  ),
  "utf8"
);
const standardDialogSources = [
  "../renderer/src/widgets/workspace-sidebar/WorkspaceDialogs.tsx",
  "../renderer/src/widgets/repository-header/BranchSwitchDialog.tsx",
  "../renderer/src/widgets/diff-workspace/DiffDiscardConfirmationDialog.tsx",
  "../renderer/src/features/application-update/VersionDialog.tsx",
  "../renderer/src/features/repository-command/RepositoryCommandDialog.tsx",
  "../renderer/src/features/worktree-command/WorktreeCommandDialog.tsx",
  "../renderer/src/pages/repository/RepositoryStashActions.tsx"
].map((path) =>
  readFileSync(
    fileURLToPath(new URL(path, import.meta.url)),
    "utf8"
  )
);
const designTokensCss = readFileSync(
  fileURLToPath(
    new URL(
      "../../../../packages/design-system/src/tokens/tokens.css",
      import.meta.url
    )
  ),
  "utf8"
);
const prototypeButtonCss = readFileSync(
  fileURLToPath(
    new URL(
      "../../../../prototypes/workspace-shell/button.css",
      import.meta.url
    )
  ),
  "utf8"
);
const prototypeInputCss = readFileSync(
  fileURLToPath(
    new URL(
      "../../../../prototypes/workspace-shell/input.css",
      import.meta.url
    )
  ),
  "utf8"
);
const diffWorkspaceCss = readFileSync(
  fileURLToPath(
    new URL(
      "../renderer/src/widgets/diff-workspace/diff-workspace.css",
      import.meta.url
    )
  ),
  "utf8"
);
const applicationSettingsPageSource = readFileSync(
  fileURLToPath(
    new URL(
      "../renderer/src/pages/settings/ApplicationSettingsPage.tsx",
      import.meta.url
    )
  ),
  "utf8"
);
const accountSettingsPageSource = readFileSync(
  fileURLToPath(
    new URL(
      "../renderer/src/pages/settings/SettingsPage.tsx",
      import.meta.url
    )
  ),
  "utf8"
);
const registerServicesSource = readFileSync(
  fileURLToPath(
    new URL("./bootstrap/register-services.ts", import.meta.url)
  ),
  "utf8"
);
const repositoryHistorySource = readFileSync(
  fileURLToPath(
    new URL(
      "../renderer/src/pages/repository/RepositoryHistory.tsx",
      import.meta.url
    )
  ),
  "utf8"
);
const repositoryCommitDetailSource = readFileSync(
  fileURLToPath(
    new URL(
      "../renderer/src/pages/repository/RepositoryCommitDetail.tsx",
      import.meta.url
    )
  ),
  "utf8"
);
const prototypeShellHtml = readFileSync(
  fileURLToPath(
    new URL(
      "../../../../prototypes/workspace-shell/index.html",
      import.meta.url
    )
  ),
  "utf8"
);
const prototypeMenuGalleryHtml = readFileSync(
  fileURLToPath(
    new URL(
      "../../../../prototypes/workspace-shell/menu-gallery.html",
      import.meta.url
    )
  ),
  "utf8"
);
const prototypeDiffViewerHtml = readFileSync(
  fileURLToPath(
    new URL(
      "../../../../prototypes/workspace-shell/diff-viewer.html",
      import.meta.url
    )
  ),
  "utf8"
);
const prototypeDiffWorkspaceCss = readFileSync(
  fileURLToPath(
    new URL(
      "../../../../prototypes/workspace-shell/diff-workspace.css",
      import.meta.url
    )
  ),
  "utf8"
);
const prototypeDiffPanelSource = readFileSync(
  fileURLToPath(
    new URL(
      "../../../../prototypes/workspace-shell/diff-panel.js",
      import.meta.url
    )
  ),
  "utf8"
);
const loadingUiSources = [
  "../renderer/src/pages/diff-viewer/DiffViewerApp.tsx",
  "../renderer/src/pages/operations/OperationCenterPage.tsx",
  "../renderer/src/pages/repository/RepositoryBranches.tsx",
  "../renderer/src/pages/repository/RepositoryChanges.tsx",
  "../renderer/src/pages/repository/RepositoryCommitDetail.tsx",
  "../renderer/src/pages/repository/RepositoryHistory.tsx",
  "../renderer/src/pages/repository/RepositoryOverview.tsx",
  "../renderer/src/pages/repository/RepositoryPage.tsx",
  "../renderer/src/pages/repository/RepositoryWorktrees.tsx",
  "../renderer/src/pages/settings/ApplicationSettingsPage.tsx",
  "../renderer/src/pages/settings/SettingsPage.tsx",
  "../renderer/src/pages/workspace-overview/WorkspaceCollectionPage.tsx",
  "../renderer/src/pages/workspace-overview/WorkspaceOverviewPage.tsx",
  "../renderer/src/widgets/diff-workspace/DiffPanel.tsx",
  "../renderer/src/widgets/diff-workspace/DiffPanelContent.tsx",
  "../renderer/src/widgets/diff-workspace/DiffWorkspace.tsx",
  "../renderer/src/widgets/repository-header/BranchSwitchDialog.tsx",
  "../renderer/src/widgets/workspace-sidebar/WorkspaceSidebar.tsx"
]
  .map((path) =>
    readFileSync(
      fileURLToPath(new URL(path, import.meta.url)),
      "utf8"
    )
  )
  .join("\n");

describe("renderer design-system guardrails", () => {
  it("uses shared typography variables instead of page-local pixel sizes", () => {
    expect(css).not.toMatch(/font-size:\s*\d+(?:\.\d+)?px/);
  });

  it("keeps focus, reduced-motion, and semantic layer rules intact", () => {
    expect(css).toContain("summary:focus-visible");
    expect(css).not.toMatch(/outline:\s*(?:0|none)\b/);
    expect(css).not.toMatch(/z-index:\s*\d+/);
    expect(css).toContain(
      "@media (prefers-reduced-motion: reduce)"
    );
  });

  it("keeps compact interactive controls at the shared 32px target", () => {
    expect(css).toMatch(
      /\.mini-action\s*\{[\s\S]*?min-height:\s*var\(--control-compact\)/
    );
    expect(css).toMatch(
      /\.operation-filter-tabs button\s*\{[\s\S]*?height:\s*var\(--control-compact\)/
    );
    expect(css).toMatch(
      /\.diff-open-viewer-button\s*\{[\s\S]*?height:\s*var\(--control-compact\)/
    );
  });

  it("keeps popover menus scrollable inside the viewport", () => {
    expect(css).toMatch(
      /:where\(\.menu-surface\)\s*\{[\s\S]*?max-height:\s*calc\(100vh - var\(--space-4\)\);[\s\S]*?overflow-y:\s*auto;[\s\S]*?overscroll-behavior:\s*contain;/
    );
    for (const source of [
      prototypeShellHtml,
      prototypeDiffViewerHtml
    ]) {
      expect(source).toMatch(
        /\.menu-surface\s*\{[\s\S]*?max-height:\s*calc\(100vh - var\(--space-4\)\);[\s\S]*?overflow-y:\s*auto;[\s\S]*?overscroll-behavior:\s*contain;/
      );
    }
  });

  it("keeps standard page margins at 12px while edge-to-edge pages opt out", () => {
    for (const source of [
      designTokensCss,
      prototypeShellHtml
    ]) {
      expect(source).toContain("--page-safe-margin: 12px");
      expect(source).toContain(
        "--page-safe-margin-narrow: 12px"
      );
    }
    expect(css).toMatch(
      /\.page-scroll\s*\{[\s\S]*?padding:\s*var\(--page-safe-margin\);/
    );
    expect(css).toMatch(
      /\.page-scroll\.repository-page-changes\s*\{[\s\S]*?padding:\s*0;/
    );
    expect(css).toMatch(
      /\.page-scroll\.repository-page-history\s*\{[\s\S]*?padding:\s*0;/
    );
    expect(css).toMatch(
      /\.page-scroll\.repository-page-branches\s*\{[\s\S]*?padding:\s*0;/
    );
  });

  it("keeps operation metrics in one four-card row and operation records card-based", () => {
    const metricGridRules =
      css.match(/\.operation-metric-grid\s*\{[^}]*\}/g) ?? [];

    expect(metricGridRules).toHaveLength(1);
    expect(metricGridRules[0]).toMatch(
      /grid-template-columns:\s*repeat\(4,\s*minmax\(0,\s*1fr\)\)/
    );
    expect(css).toMatch(
      /\.operation-center-page \.gn-skeleton-metric-grid\s*\{[^}]*grid-template-columns:\s*repeat\(4,\s*minmax\(0,\s*1fr\)\)/
    );
    expect(css).toMatch(
      /\.operation-history-list\s*\{[^}]*gap:\s*var\(--space-2\);[^}]*padding:\s*var\(--space-4\);/
    );
    expect(css).toMatch(
      /\.operation-history-card\s*\{[^}]*background:\s*var\(--surface-2\);[^}]*border:\s*1px solid var\(--border-soft\);[^}]*border-radius:\s*var\(--radius-regular\);/
    );
    expect(css).toMatch(
      /\.operation-history-primary-target\s*\{[^}]*background:\s*transparent;[^}]*border:\s*0;[^}]*appearance:\s*none;/
    );
  });

  it("caps switches at 24px and keeps single-line menus compact", () => {
    for (const source of [css, prototypeShellHtml]) {
      expect(source).toMatch(
        /\.settings-switch\s*\{[\s\S]*?width:\s*42px;[\s\S]*?height:\s*24px;[\s\S]*?max-height:\s*24px;/
      );
      expect(source).toMatch(
        /\.settings-switch-thumb\s*\{[\s\S]*?width:\s*18px;[\s\S]*?height:\s*18px;/
      );
      expect(source).toMatch(
        /\.menu-item\s*\{[\s\S]*?min-height:\s*var\(--control-compact\);/
      );
    }
    expect(prototypeMenuGalleryHtml).toMatch(
      /\.toggle-demo\s*\{[\s\S]*?width:\s*42px;[\s\S]*?height:\s*24px;[\s\S]*?max-height:\s*24px;/
    );
    expect(prototypeMenuGalleryHtml).toContain(
      "<strong>42 × 24px</strong>"
    );
    expect(prototypeMenuGalleryHtml).not.toMatch(
      /min-height:\s*34px/
    );
    expect(prototypeDiffViewerHtml).toMatch(
      /\.menu-item\s*\{[\s\S]*?min-height:\s*var\(--control-compact\);/
    );
    expect(prototypeDiffWorkspaceCss).toMatch(
      /\.gn-diff-workspace__stash-context-menu\s*>\s*button\s*\{[\s\S]*?min-height:\s*var\(--control-compact\);/
    );
  });

  it("keeps button, input, and dropdown size tiers at 32, 35, and 40px", () => {
    for (const source of [
      designTokensCss,
      prototypeShellHtml,
      prototypeMenuGalleryHtml
    ]) {
      expect(source).toContain("--control-compact: 32px");
      expect(source).toContain("--control-default: 35px");
      expect(source).toContain("--control-large: 40px");
    }
    expect(sharedButtonCss).toMatch(
      /\.gn-button\s*\{[\s\S]*?--gn-button-height:\s*var\(--control-compact\);/
    );
    expect(sharedButtonCss).toMatch(
      /\.gn-button\[data-size="medium"\]\s*\{[\s\S]*?--gn-button-height:\s*var\(--control-default\);/
    );
    expect(sharedButtonCss).toMatch(
      /\.gn-button\[data-size="large"\]\s*\{[\s\S]*?--gn-button-height:\s*var\(--control-large\);/
    );
    expect(sharedButtonCss).toMatch(
      /\.gn-input\s*\{[\s\S]*?--gn-input-height:\s*var\(--control-default\);/
    );
    expect(sharedButtonCss).toMatch(
      /\.gn-input\[data-size="small"\]\s*\{[\s\S]*?--gn-input-height:\s*var\(--control-compact\);/
    );
    expect(sharedButtonCss).toMatch(
      /\.gn-input\[data-size="large"\]\s*\{[\s\S]*?--gn-input-height:\s*var\(--control-large\);/
    );
    expect(sharedButtonCss).toMatch(
      /\.gn-select__trigger\.gn-button\s*\{[\s\S]*?justify-content:\s*space-between;/
    );
    expect(sharedSelectSource).toContain(
      'size = "medium"'
    );
    expect(sharedSelectSource).toContain(
      "size={size}"
    );
    for (const source of [
      prototypeButtonCss,
      prototypeInputCss
    ]) {
      expect(source).toContain(
        "size-small: var(--control-compact)"
      );
      expect(source).toContain(
        "size-medium: var(--control-default)"
      );
      expect(source).toContain(
        "size-large: var(--control-large)"
      );
    }
    expect(prototypeMenuGalleryHtml).toMatch(
      /--dropdown-size-small:\s*var\(--control-compact\);[\s\S]*?--dropdown-size-medium:\s*var\(--control-default\);[\s\S]*?--dropdown-size-large:\s*var\(--control-large\);/
    );
    expect(prototypeMenuGalleryHtml).toContain(
      "默认选择器支持 32 / 35 / 40px 三档尺寸"
    );
    expect(prototypeMenuGalleryHtml).not.toContain(
      "Medium · 40px"
    );
    expect(prototypeMenuGalleryHtml).not.toContain(
      "Large · 48px"
    );
  });

  it("keeps standard dialogs on the shared component while search stays specialized", () => {
    expect(sharedButtonCss).toMatch(
      /\.gn-dialog\s*\{[\s\S]*?grid-template-rows:\s*auto minmax\(0,\s*1fr\) auto;[\s\S]*?max-height:\s*min\(680px,\s*calc\(100vh - 48px\)\);/
    );
    expect(sharedButtonCss).toMatch(
      /\.gn-dialog\[data-size="compact"\]\s*\{[^}]*width:\s*min\(520px,/
    );
    expect(sharedButtonCss).toMatch(
      /\.gn-dialog\[data-size="target"\]\s*\{[^}]*width:\s*min\(560px,/
    );
    expect(sharedButtonCss).toMatch(
      /\.gn-dialog\[data-size="information"\]\s*\{[^}]*width:\s*min\(620px,/
    );
    expect(sharedButtonCss).toMatch(
      /\.gn-dialog__header\s*\{[\s\S]*?min-height:\s*56px;[\s\S]*?padding:\s*var\(--space-3\)\s+var\(--space-5\);/
    );
    expect(sharedButtonCss).toMatch(
      /\.gn-dialog__icon\s*\{[\s\S]*?width:\s*32px;[\s\S]*?height:\s*32px;/
    );
    expect(sharedButtonCss).toMatch(
      /\.gn-dialog__footer\s*\{[\s\S]*?min-height:\s*56px;[\s\S]*?justify-content:\s*flex-end;/
    );
    expect(sharedButtonCss).toMatch(
      /\.gn-dialog__close\.gn-button:hover:not\(:disabled\),[\s\S]*?background:\s*transparent;[\s\S]*?border-color:\s*transparent;/
    );
    expect(sharedDialogSource).toContain(
      'className="gn-dialog__header"'
    );
    expect(sharedDialogSource).not.toContain(
      "headerDescription"
    );
    expect(sharedDialogSource).not.toContain("footerNote");

    for (const source of standardDialogSources) {
      expect(source).toContain('shared/ui/Dialog"');
      expect(source).not.toContain(
        'className="command-dialog-backdrop"'
      );
      expect(source).not.toContain(
        'className="command-dialog-header"'
      );
      expect(source).not.toContain(
        'className="command-dialog-footer"'
      );
    }

    expect(globalSearchDialogSource).not.toContain(
      'shared/ui/Dialog"'
    );
    expect(globalSearchDialogSource).toContain(
      'className="global-search-backdrop"'
    );
    expect(globalSearchDialogSource).toContain(
      'className="global-search-dialog"'
    );
  });

  it("lets settings pages and their skeletons fill the available content width", () => {
    const applicationSettingsRule =
      css.match(/\.application-settings-page\s*\{([^}]*)\}/)?.[1] ??
      "";
    const prototypeSettingsRule =
      prototypeShellHtml.match(/\.settings-page\s*\{([^}]*)\}/)?.[1] ??
      "";

    for (const rule of [
      applicationSettingsRule,
      prototypeSettingsRule
    ]) {
      expect(rule).toContain("width: 100%");
      expect(rule).toContain("min-width: 0");
      expect(rule).not.toContain("max-width");
      expect(rule).not.toContain("margin-left: auto");
      expect(rule).not.toContain("margin-right: auto");
    }
  });

  it("keeps system Git authentication as the only account source", () => {
    const accountSectionStart = prototypeShellHtml.indexOf(
      'if (section === "account")'
    );
    const accountSectionEnd = prototypeShellHtml.indexOf(
      'if (section === "git")',
      accountSectionStart
    );
    const accountSectionSource = prototypeShellHtml.slice(
      accountSectionStart,
      accountSectionEnd
    );
    const systemAuthIndex = accountSectionSource.indexOf(
      '<div class="settings-card-title">系统 Git 认证</div>'
    );

    expect(systemAuthIndex).toBeGreaterThan(-1);
    expect(accountSectionSource).toContain("默认用户名");
    expect(accountSectionSource).toContain("默认邮箱");
    expect(accountSectionSource).toContain(
      "所有远程 Git 操作均使用系统认证"
    );

    for (const source of [
      accountSettingsPageSource,
      prototypeShellHtml
    ]) {
      expect(source).not.toContain("添加 GitNest 账号");
      expect(source).not.toContain("GitNest 账号中心");
      expect(source).not.toContain("settings-account-add");
      expect(source).not.toContain("settings-account-center");
    }

    expect(registerServicesSource).toContain(
      "const gitClient = new GitCliClient();"
    );
    expect(registerServicesSource).not.toContain(
      "remoteEnvironmentProvider"
    );
    expect(registerServicesSource).not.toContain(
      "openAuthenticationSession"
    );

    for (const source of [css, prototypeShellHtml]) {
      expect(source).toMatch(
        /\.system-auth-info-grid\s*\{[\s\S]*?grid-template-columns:\s*repeat\(3,\s*minmax\(0,\s*1fr\)\)/
      );
      expect(source).toMatch(
        /\.settings-info-item\s*\{[\s\S]*?background:\s*var\(--surface-2\);[\s\S]*?border:\s*1px solid var\(--border-soft\);/
      );
    }
  });

  it("keeps the prototype Git remote-check strategy aligned with the application", () => {
    for (const copy of [
      "远程检查策略",
      "同步远程分支，并自动清理远程已删除的分支引用。",
      "自动 Fetch（推荐）",
      "打开或切换仓库时自动获取，随后每 5 分钟更新当前仓库的所有远程。后台失败时保留已有数据。",
      "点击 Fetch 时同步远程分支，并清理远程已删除的分支引用。",
      "每次启动且 Workspace 加载完成后，对全部仓库执行一次 Fetch，并清理失效的远程分支引用。",
      "仅更新远程跟踪引用",
      "远程检查会保留本地分支、标签和未提交改动，不会自动 Pull、Merge 或 Rebase。"
    ]) {
      expect(applicationSettingsPageSource).toContain(copy);
      expect(prototypeShellHtml).toContain(copy);
    }

    expect(prototypeShellHtml).toContain(
      '<div class="settings-safety-note">'
    );
    expect(prototypeShellHtml).toMatch(
      /<div class="settings-card-title">远程检查策略<\/div>[\s\S]*?<div class="settings-card-body">/
    );
    expect(prototypeShellHtml).not.toContain(
      '<div class="settings-card-title">默认同步策略</div>'
    );
  });

  it("keeps the Git environment card aligned with the prototype", () => {
    for (const copy of [
      "Git 运行环境",
      "查看当前 Git 版本与运行环境。",
      "Git 版本",
      "执行文件"
    ]) {
      expect(applicationSettingsPageSource).toContain(copy);
      expect(prototypeShellHtml).toContain(copy);
    }

    expect(applicationSettingsPageSource).toContain(
      'badgeTone={gitEnvironment ? "green" : "red"}'
    );
    expect(applicationSettingsPageSource).toContain(
      'className="settings-info-grid"'
    );
    expect(prototypeShellHtml).toMatch(
      /<div class="settings-card-title">Git 运行环境<\/div>[\s\S]*?<span class="status-pill green">[\s\S]*?可用<\/span>[\s\S]*?<div class="settings-info-grid">/
    );
  });

  it("aligns the settings title top spacing with the operation center", () => {
    for (const source of [css, prototypeShellHtml]) {
      const settingsScrollRule = source.match(
        /\.settings-page-scroll\s*\{([^}]*)\}/
      )?.[1];

      expect(settingsScrollRule).toBeDefined();
      expect(settingsScrollRule).toContain(
        "padding-bottom: var(--space-7)"
      );
      expect(settingsScrollRule).not.toContain("padding-top");
    }
  });

  it("aligns settings card content spacing with the application", () => {
    const unpaddedInnerLayouts = [
      ".settings-info-grid",
      ".settings-preference-groups",
      ".settings-ai-field-grid",
      ".settings-option-grid"
    ];

    for (const source of [css, prototypeShellHtml]) {
      const bodyRule = readCssRule(
        source,
        ".settings-card-body"
      );
      expect(bodyRule).toContain("display: grid");
      expect(bodyRule).toContain("gap: var(--space-3)");
      expect(bodyRule).toContain("padding: var(--space-4)");

      const settingRowRule = readCssRule(
        source,
        ".settings-setting-row"
      );
      expect(settingRowRule).toContain("min-height: 48px");
      expect(settingRowRule).not.toMatch(/\bpadding\s*:/);
      expect(settingRowRule).not.toContain("border-bottom");

      for (const selector of unpaddedInnerLayouts) {
        const rule = readCssRule(source, selector);
        expect(rule).not.toBe("");
        expect(rule).not.toMatch(
          /\bpadding(?:-(?:top|right|bottom|left))?\s*:/
        );
      }

      const actionsRule = readCssRule(
        source,
        ".settings-ai-actions"
      );
      expect(actionsRule).toContain(
        "padding-top: var(--space-1)"
      );
    }

    expect(prototypeShellHtml).not.toContain(
      "settings-card-grid-body"
    );
  });

  it("keeps settings groups, card anchors, and scroll-aware subnavigation aligned", () => {
    const settingsCardAnchors = [
      "settings-general-behavior",
      "settings-general-terminal",
      "settings-general-preferences",
      "settings-ai-commit-message",
      "settings-git-environment",
      "settings-git-fetch",
      "settings-git-push",
      "settings-account-system"
    ];

    for (const anchor of settingsCardAnchors) {
      if (anchor === "settings-account-system") {
        expect(applicationSettingsPageSource).toContain(
          `cardId="${anchor}"`
        );
        expect(accountSettingsPageSource).toContain("id={cardId}");
      } else {
        expect(applicationSettingsPageSource).toContain(
          `id="${anchor}"`
        );
      }
      expect(prototypeShellHtml).toContain(
        `id: "${anchor}"`
      );
      expect(prototypeShellHtml).toContain(
        `id="${anchor}" class="panel settings-card"`
      );
    }

    expect(prototypeShellHtml).toContain(
      'class="settings-nav-group ${active ? "is-active" : ""}"'
    );
    expect(prototypeShellHtml).toContain(
      'aria-expanded="${active}"'
    );
    expect(prototypeShellHtml).toContain(
      'onclick="scrollToSettingsCard(\'${card.id}\')"'
    );
    expect(prototypeShellHtml).toContain(
      'item.setAttribute("aria-current", "location")'
    );
    expect(applicationSettingsPageSource).toContain(
      "onScroll={syncSettingsCardFromScroll}"
    );
    expect(applicationSettingsPageSource).toContain(
      "pendingSettingsCardScrollRef"
    );
    expect(prototypeShellHtml).toContain(
      'onscroll="syncSettingsCardFromScroll()"'
    );
    expect(prototypeShellHtml).toContain(
      "function setActiveSettingsCard(cardId)"
    );
    expect(prototypeShellHtml).toContain(
      "function syncSettingsCardFromScroll()"
    );
    expect(prototypeShellHtml).toMatch(
      /state\.view === "settings"[\s\S]*?state\.settingsSection === section[\s\S]*?scrollToSettingsCard\(nextCardId\);[\s\S]*?return;/
    );

    for (const source of [css, prototypeShellHtml]) {
      const groupRule = readCssRule(
        source,
        ".settings-nav-group"
      );
      expect(groupRule).toContain("display: contents");

      const subnavRule = readCssRule(
        source,
        ".settings-nav-subnav"
      );
      expect(subnavRule).toContain("display: grid");
      expect(subnavRule).toContain(
        "border-left: 1px solid var(--border-soft)"
      );
      expect(subnavRule).toContain(
        "animation: settings-subnav-in 160ms ease-out"
      );

      const activeSubitemRule = readCssRule(
        source,
        ".settings-nav-subitem.active"
      );
      expect(activeSubitemRule).toContain("color: var(--accent)");
      expect(
        readCssRule(source, ".settings-card")
      ).toContain("scroll-margin-top: var(--space-4)");
      expect(source).toMatch(
        /@media \(max-width: 760px\)[\s\S]*?\.settings-nav\s*\{[\s\S]*?grid-template-columns:\s*repeat\(5,\s*max-content\)/
      );
      expect(source).toMatch(
        /@media \(max-width: 760px\)[\s\S]*?\.settings-nav-subnav\s*\{[\s\S]*?display:\s*flex/
      );
    }
  });

  it("auto-fits compact settings preference groups to the available width", () => {
    for (const source of [css, prototypeShellHtml]) {
      const preferenceGridRules = [
        ...source.matchAll(
          /\.settings-preference-groups\s*\{([^}]*)\}/g
        )
      ].map((match) => match[1] ?? "");

      expect(preferenceGridRules).toHaveLength(1);
      expect(preferenceGridRules[0]).toContain(
        "repeat(auto-fit, minmax(min(220px, 100%), 1fr))"
      );
    }
  });

  it("uses clearable shared inputs for Worktree text filters", () => {
    expect(loadingUiSources).toContain(
      'clearLabel="清除 Worktree 筛选"'
    );
    expect(loadingUiSources).toContain(
      'clearLabel="清除跨仓 Worktree 筛选"'
    );
    expect(prototypeShellHtml).toContain(
      'ariaLabel: "清除 Worktree 筛选"'
    );
    expect(prototypeShellHtml).toContain(
      'ariaLabel: "清除跨仓 Worktree 筛选"'
    );
  });

  it("uses shared dropdown components for the default terminal selector", () => {
    const settingsCardStart =
      applicationSettingsPageSource.indexOf(
        'title="默认终端"'
      );
    const settingsCardSource =
      applicationSettingsPageSource.slice(
        settingsCardStart,
        settingsCardStart + 1_800
      );
    const prototypeCardStart =
      prototypeShellHtml.indexOf(
        '<div class="settings-card-title">默认终端</div>'
      );
    const prototypeCardSource = prototypeShellHtml.slice(
      prototypeCardStart,
      prototypeCardStart + 2_500
    );

    expect(settingsCardStart).toBeGreaterThan(-1);
    expect(settingsCardSource).toContain(
      "<Select"
    );
    expect(applicationSettingsPageSource).toContain(
      'from "../../shared/ui/Select"'
    );
    expect(applicationSettingsPageSource).not.toContain(
      "function TerminalProfileDropdown"
    );
    expect(settingsCardSource).not.toContain("<select");

    expect(prototypeCardStart).toBeGreaterThan(-1);
    expect(prototypeCardSource).toContain(
      'id="settingsTerminalTrigger"'
    );
    expect(prototypeCardSource).toContain(
      'id="settingsTerminalMenu"'
    );
    expect(prototypeCardSource).not.toContain("<details");
    expect(prototypeCardSource).not.toContain("<select");
    expect(prototypeShellHtml).toMatch(
      /dropdownManager\.register\(\{\r?\n\s*id: "settings-terminal"/
    );
  });

  it("keeps stored AI API Keys masked until explicit reveal", () => {
    const prototypeApiKeyStart = prototypeShellHtml.indexOf(
      'id: "aiCommitApiKey"'
    );
    const prototypeApiKeySource = prototypeShellHtml.slice(
      prototypeApiKeyStart,
      prototypeApiKeyStart + 1_200
    );

    expect(applicationSettingsPageSource).toContain(
      '.readAiApiKey({ reveal: false })'
    );
    expect(applicationSettingsPageSource).toContain(
      '"*".repeat(aiKeyLength)'
    );
    expect(applicationSettingsPageSource).toContain(
      'type={aiKeyVisible ? "text" : "password"}'
    );
    expect(applicationSettingsPageSource).toMatch(
      /aria-label=\{\r?\n\s*aiKeyVisible/
    );
    expect(applicationSettingsPageSource).not.toContain(
      "清空 Key"
    );

    expect(prototypeShellHtml).toContain(
      "function toggleAiApiKeyVisibility()"
    );
    expect(prototypeShellHtml).toContain(
      'apiKey: ""'
    );
    expect(prototypeShellHtml).toContain(
      "aiKeyVisible: false"
    );
    expect(prototypeApiKeyStart).toBeGreaterThan(-1);
    expect(prototypeApiKeySource).toContain(
      'type: state.aiKeyVisible ? "text" : "password"'
    );
    expect(prototypeApiKeySource).toContain(
      'onclick="toggleAiApiKeyVisibility()"'
    );
    expect(prototypeShellHtml).not.toContain(
      "function clearAiApiKey()"
    );
    expect(prototypeShellHtml).not.toContain("清空 Key");
  });

  it("uses a collapsible inspector commit detail surface with a resizable diff drawer", () => {
    expect(css).toMatch(
      /\.history-layout\s*\{[^}]*grid-template-rows:\s*minmax\(320px,\s*1fr\);/
    );
    expect(css).toMatch(
      /\.history-commit-breadcrumb button\[aria-current="page"\]\s*\{/
    );
    expect(css).toMatch(
      /\.commit-diff-drawer\s*\{[^}]*max-width:\s*min\(800px,/
    );
    expect(css).toMatch(
      /\.commit-diff-drawer-resize-handle\s*\{[^}]*left:\s*-4px;[^}]*cursor:\s*col-resize;/
    );
    expect(css).toMatch(
      /\.content-frame\.commit-inspector-open\s*\{[^}]*grid-template-columns:\s*minmax\(0,\s*1fr\);/
    );
    expect(css).toMatch(
      /\.content-frame\.commit-inspector-open\s*>\s*\.commit-inspector\s*\{[^}]*position:\s*absolute;/
    );
    expect(repositoryHistorySource).toContain(
      'aria-label="提交详情导航"'
    );
    expect(repositoryHistorySource).toContain(
      'data-history-commit-view="details"'
    );
    expect(repositoryHistorySource).toContain(
      'data-history-commit-view="files"'
    );
    expect(repositoryHistorySource).not.toContain(
      "history-commit-detail panel"
    );
    expect(repositoryCommitDetailSource).toContain(
      'view === "details"'
    );
    expect(repositoryCommitDetailSource).toContain(
      'className="history-commit-files"'
    );
    expect(repositoryCommitDetailSource).not.toContain(
      'className="history-commit-files-header"'
    );

  });

  it("uses the shared editor palette for neutral Diff rows", () => {
    expect(designTokensCss).toContain(
      "--color-code-bg: #0e151f;"
    );
    expect(designTokensCss).toContain(
      "--color-code-keyword: #c692e0;"
    );
    expect(designTokensCss).toContain(
      "--color-code-type: #56c7b4;"
    );
    expect(designTokensCss).toContain(
      "--color-code-function: #e2cf8d;"
    );
    expect(designTokensCss).toContain(
      "--color-code-property: #8bc9f5;"
    );
    expect(designTokensCss).toContain(
      "--color-code-string: #d89a7f;"
    );
    expect(designTokensCss).toContain(
      "--color-code-comment: #6d9d6c;"
    );
    expect(prototypeDiffPanelSource).toContain(
      "function tokenizeSourceLines("
    );
    expect(prototypeDiffPanelSource).toContain(
      "row.syntaxTokens"
    );
    expect(prototypeDiffPanelSource).toMatch(
      /syntaxMarkup\(\s*text,\s*hit\.start,\s*hit\.end,\s*tokens\s*\)/
    );
  });

  it("keeps the portaled Open in menu on an opaque surface", () => {
    expect(css).toMatch(
      /\.open-in-menu\s*\{[\s\S]*?background:\s*var\(--surface\);/
    );
  });

  it("mixes shared button hover backgrounds by 12% using theme polarity without changing text or borders", () => {
    expect(designTokensCss).toContain(
      "--color-interactive-mix: #ffffff;"
    );
    expect(designTokensCss).toContain(
      "--color-interactive-mix: #0f172a;"
    );

    for (const buttonCss of [
      sharedButtonCss,
      prototypeButtonCss
    ]) {
      expect(buttonCss).toContain(
        "--gn-button-background: var(--surface-2);"
      );
      expect(buttonCss).toContain(
        "--gn-button-background: transparent;"
      );
      expect(buttonCss).toContain(
        "--gn-button-background: var(--gn-button-primary-color);"
      );
      expect(buttonCss).toContain(
        "--gn-button-background: var(--red-soft);"
      );
      expect(buttonCss).toContain(
        "--gn-button-background: var(--red);"
      );
      expect(buttonCss).toContain(
        "--gn-button-background: var(--accent-soft);"
      );

      const hoverRule =
        buttonCss.match(
          /\.gn-button:hover:not\(:disabled\)\s*\{([^}]*)\}/
        )?.[1] ?? "";
      expect(hoverRule).toContain(
        "var(--gn-button-background) 88%"
      );
      expect(hoverRule).toContain(
        buttonCss === sharedButtonCss
          ? "var(--color-interactive-mix)"
          : "white"
      );
      expect(hoverRule).not.toMatch(/(?:^|\n)\s*color:/);
      expect(hoverRule).not.toContain("border-color:");
    }
  });

  it("binds shared primary buttons to accessible theme primary fill tokens", () => {
    expect(designTokensCss).toContain(
      "--color-primary-fill: #2ec4b6;"
    );
    expect(designTokensCss).toContain(
      "--color-on-primary-fill: #061917;"
    );
    expect(designTokensCss).toContain(
      "--color-primary-fill: #06736a;"
    );
    expect(designTokensCss).toContain(
      "--color-on-primary-fill: #ffffff;"
    );
    expect(sharedButtonCss).toContain(
      "--gn-button-primary-color: var(--color-primary-fill);"
    );
    expect(sharedButtonCss).toContain(
      "--gn-button-primary-foreground: var(--color-on-primary-fill);"
    );
    expect(prototypeButtonCss).toContain(
      "--gn-button-primary-foreground: #fff;"
    );
  });

  it("keeps repository history actions on one responsive row", () => {
    expect(css).toContain("@container (max-width: 960px)");
    expect(css).toMatch(
      /\.history-list\s*>\s*\.panel-header\s*\{[^}]*flex:\s*0 0 auto;/
    );
    expect(css).toMatch(
      /\.history-header-actions\s*\{[^}]*justify-content:\s*flex-end;/
    );
    expect(css).toMatch(
      /\.repository-page-history\s+\.history-header-actions\s*\{[^}]*flex-basis:\s*100%;[^}]*flex-wrap:\s*nowrap;[^}]*width:\s*100%;[^}]*justify-content:\s*flex-start;/
    );
    expect(css).toMatch(
      /@container \(max-width: 960px\)\s*\{[\s\S]*?\.repository-page-history\s+\.history-filter-controls\s*\{[^}]*margin-left:\s*0;/
    );
    expect(css).not.toMatch(
      /\.repository-page-history\s+\.history-(?:scope|filter)-controls\s*\{[^}]*flex:\s*1 0 100%;/
    );
    expect(css).not.toContain(".history-comparison-summary");
    expect(css).toMatch(
      /\.history-ref-trigger\s+\.gn-button__label\s*>\s*span\s*\{[^}]*flex:\s*1 1 auto;[^}]*overflow:\s*hidden;[^}]*text-overflow:\s*ellipsis;/
    );
    expect(css).not.toMatch(
      /\.history-ref-trigger\s*>\s*span\s*\{/
    );
    expect(css).toMatch(
      /\.history-ref-menu\s*\{[^}]*overflow-x:\s*hidden;/
    );
    expect(css).toMatch(
      /\.menu-item\.is-selected\s*\{[^}]*background:\s*var\(--accent-soft\);/
    );
  });

  it("keeps every loading skeleton on the shared motion-reduced primitive", () => {
    expect(sharedButtonCss).toContain(
      "@keyframes gn-skeleton-shimmer"
    );
    expect(sharedButtonCss).toMatch(
      /\.gn-skeleton::after\s*\{[\s\S]*?animation:\s*gn-skeleton-shimmer 1\.35s/
    );
    expect(sharedButtonCss).toMatch(
      /@media \(prefers-reduced-motion: reduce\)\s*\{[\s\S]*?\.gn-skeleton::after\s*\{[\s\S]*?animation:\s*none;/
    );
    expect(diffWorkspaceCss).not.toContain(
      "diff-workspace-skeleton-shimmer"
    );
    expect(loadingUiSources).not.toContain("repository-loading");
    expect(loadingUiSources).not.toContain(
      "empty-state-icon spinning"
    );
  });

  it("keeps file and repository rows visually stable while pressed", () => {
    expect(diffWorkspaceCss).toMatch(
      /\.diff-workspace-file-select:not\(:disabled\):active\s*\{[^}]*opacity:\s*1;[^}]*transform:\s*none;/
    );
    expect(css).toMatch(
      /\.repository-row:not\(:disabled\):active\s*\{[^}]*opacity:\s*1;[^}]*transform:\s*none;/
    );
    expect(prototypeShellHtml).toMatch(
      /\.file-select-button:active,\s*\.repo-row:active\s*\{[^}]*opacity:\s*1;[^}]*transform:\s*none;/
    );
  });

  it("shows file and repository row hover states without animation", () => {
    expect(diffWorkspaceCss).toMatch(
      /\.diff-workspace-file-actions\s*\{[^}]*visibility:\s*hidden;[^}]*transition:\s*none;/
    );
    expect(diffWorkspaceCss).toMatch(
      /\.diff-workspace-file:hover \.diff-workspace-file-actions,\s*\.diff-workspace-file:focus-within \.diff-workspace-file-actions\s*\{[^}]*visibility:\s*visible;/
    );
    expect(diffWorkspaceCss).toMatch(
      /\.diff-workspace-file-actions \.gn-button\s*\{[^}]*transition:\s*none;/
    );
    expect(css).toMatch(
      /\.repository-row\s*\{[^}]*transition:\s*none;/
    );
    expect(css).not.toContain(
      ".repository-row:hover .repository-row-name"
    );
    expect(css).toMatch(
      /\.repository-row\.selected \.repository-row-name\s*\{[^}]*color:\s*var\(--text\);/
    );
    expect(prototypeDiffWorkspaceCss).toMatch(
      /\.gn-diff-workspace__file-actions\s*\{[^}]*visibility:\s*hidden;[^}]*transition:\s*none;/
    );
    expect(prototypeDiffWorkspaceCss).toMatch(
      /\.gn-diff-workspace__file-actions \.gn-button\s*\{[^}]*transition:\s*none;/
    );
    expect(prototypeShellHtml).toMatch(
      /\.file-actions\s*\{[^}]*visibility:\s*hidden;[^}]*transition:\s*none;/
    );
    expect(prototypeShellHtml).toMatch(
      /\.file-actions \.gn-button\s*\{[^}]*transition:\s*none;/
    );
    expect(prototypeShellHtml).not.toContain(
      ".repo-row:hover .repo-name"
    );

    const prototypeSharedTransitionSelectors =
      prototypeShellHtml.match(
        /(\.button,\s*[\s\S]*?)\{\s*transition:\s*\n\s*color var\(--motion-micro\) ease,[\s\S]*?transform var\(--motion-micro\) ease;\s*\}/
      )?.[1] ?? "";
    expect(prototypeSharedTransitionSelectors).not.toContain(
      ".repo-row"
    );
  });
});
