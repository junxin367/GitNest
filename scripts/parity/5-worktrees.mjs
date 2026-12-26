import { rmSync } from "node:fs";
import { writeFile } from "node:fs/promises";
import { join } from "node:path";
import {
  assert,
  delay,
  pollUntil,
  runGit,
  withParitySession
} from "../dual-parity-harness.mjs";

process.env.GITNEST_SUPPRESS_EXPLORER_SPAWN = "1";

function parseArgs(argv) {
  const opts = {
    moduleId: 5,
    slug: "5-worktrees",
    size: "1440x900",
    theme: "dark"
  };
  for (const arg of argv) {
    if (arg.startsWith("--module=")) opts.moduleId = arg.slice("--module=".length);
    else if (arg.startsWith("--exe=")) opts.exePath = arg.slice("--exe=".length);
    else if (arg.startsWith("--out=")) opts.outDir = arg.slice("--out=".length);
  }
  return opts;
}

/**
 * Safely clicks an element in oldApp even on 150% DPI Windows hosts where physical
 * BrowserWindow bounds clamp at 1280x672 DIPs while Emulation overrides viewport.
 */
async function safeOldClick(oldApp, selector, textFilter = null, restoreSize = [1440, 900]) {
  await oldApp.cdp.send("Page.bringToFront").catch(() => {});
  const findExpr = `(() => {
    const nodes = [...document.querySelectorAll(${JSON.stringify(selector)})];
    const target = ${
      textFilter === null
        ? "nodes[0]"
        : `nodes.find((n) => ((n.textContent || "") + " " + (n.getAttribute("aria-label") || "") + " " + (n.getAttribute("title") || "")).includes(${JSON.stringify(textFilter)}))`
    };
    if (!target) return null;
    target.scrollIntoView({ block: "nearest", inline: "nearest" });
    const r = target.getBoundingClientRect();
    return { x: r.left + r.width / 2, y: r.top + r.height / 2 };
  })()`;

  let pt = await oldApp.cdp.evaluate(findExpr);
  assert(pt, `Legacy selector not found: ${selector} (${textFilter ?? "*"})`);
  if (pt.x > 1240 || pt.y > 640) {
    await oldApp.setViewportSize(1200, 640);
    await delay(100);
    pt = await oldApp.cdp.evaluate(findExpr);
    assert(pt, `Legacy selector lost at 1200x640: ${selector} (${textFilter ?? "*"})`);
    await oldApp.clickXY(pt.x, pt.y, "left");
    await delay(100);
    await oldApp.setViewportSize(restoreSize[0], restoreSize[1]);
    await delay(120);
  } else {
    await oldApp.clickXY(pt.x, pt.y, "left");
    await delay(120);
  }
}

async function setOldReactInput(oldApp, selector, value, restoreSize = [1440, 900]) {
  await safeOldClick(oldApp, selector, null, restoreSize);
  await oldApp.cdp.evaluate(`(() => {
    const el = document.querySelector(${JSON.stringify(selector)});
    if (el) { el.focus(); el.select && el.select(); }
  })()`);
  if (value === "") {
    await oldApp.pressKey("Backspace", 0, "Backspace", 8);
  } else {
    await oldApp.insertText(value);
  }
  await delay(120);
}

async function clickNewTabOrId(newApp, id, fallbackTabIx) {
  const found = await newApp.find(`id:${JSON.stringify(id)}`, { allowError: true });
  if (found?.ok && found.elements?.length >= 1) {
    await newApp.clickId(id);
  } else {
    const rootBtn = await newApp.find('id:"sidebar-ws-root-collapse"');
    const rb = rootBtn.elements[0].bounds;
    const inspBtn = await newApp.find('id:"ctx-toggle-inspector"');
    const ib = inspBtn.elements[0].bounds;
    const mainLeft = rb.x + rb.width + 16;
    const ty = ib.y + ib.height + 24;
    const tx = mainLeft + 38 + fallbackTabIx * 74;
    await newApp.clickXY(tx, ty);
  }
  await delay(180);
  await newApp.frame(2);
}

async function run() {
  const opts = parseArgs(process.argv.slice(2));
  await withParitySession(opts, async ({ cfg, oldApp, newApp, oldWorkspace, newWorkspace, oldFixture, newFixture, pairShot }) => {
    const report = {
      module: "5-worktrees",
      generatedAt: new Date().toISOString(),
      gitChecks: [],
      checks: [],
      screenshots: []
    };
    const recordShot = async (name) => {
      await delay(200);
      await newApp.frame(3);
      const res = await pairShot(name);
      report.screenshots.push({ name, ...res });
      console.log(`[M5] captured pair: ${name}`);
    };

    // --- 1. Cross-repo Worktrees Tab, Repo Filter Popover & Card Jump (M5-09, M5-10, M5-11) ---
    await safeOldClick(oldApp, '[role="tab"]', "Worktrees");
    await clickNewTabOrId(newApp, "ws-ctx-tab-3", 3);
    await pollUntil(
      "Cross-repo Worktrees view mounted in both apps",
      async () => {
        const oldOk = await oldApp.cdp.evaluate(`Boolean(document.querySelector(".worktree-toolbar"))`);
        const newSt = await newApp.uiState();
        return Boolean(oldOk && String(newSt?.navigation?.workspaceTab || "").includes("Worktrees"));
      },
      { timeoutMs: 12_000, intervalMs: 150 }
    );
    await recordShot("01-ws-worktrees-overview-dark-1440");

    // Resize to 1060x900 before opening right-edge Repository Filter popover so oldApp never triggers window.resize while menu is open
    await oldApp.setViewportSize(1060, 900);
    await newApp.resize(1060, 900);
    await delay(220);
    await newApp.frame(3);

    // Open cross-repo Repository Filter dropdown in both apps (newApp first, then oldApp bringToFront)
    await newApp.clickId("ws-wt-repo-filter-trigger");
    await delay(180);
    await newApp.frame(2);
    const newRepoMenu = await newApp.find("role:menuitem");
    assert(newRepoMenu.ok && newRepoMenu.elements.length >= 3, "Cross-repo Worktree repo filter menu must list All + repositories");

    await safeOldClick(oldApp, ".worktree-repo-menu-trigger", null, [1060, 900]);
    await delay(180);
    await recordShot("02-ws-worktrees-repo-menu-dark-1060");

    // Select alpha-core in both repo filter menus
    await safeOldClick(oldApp, '[role="menuitemradio"]', "alpha-core", [1060, 900]);
    await newApp.clickId("ws-wt-repo-opt-0");
    await delay(200);
    await newApp.frame(2);
    assert((await newApp.uiState()).workbench.worktreeRepoFilter !== "", "Cross-repo repo filter must update repositoryId");

    // Clear all filters via "清除筛选（1）"
    await safeOldClick(oldApp, ".worktree-filter-clear", null, [1060, 900]);
    await newApp.clickId("wt-clear-all-filters-btn");
    await delay(180);
    await newApp.frame(2);
    assert((await newApp.uiState()).workbench.worktreeRepoFilter === "", "Clear filters must reset repositoryId");

    await oldApp.setViewportSize(1440, 900);
    await newApp.resize(1440, 900);
    await delay(220);
    await newApp.frame(3);
    report.checks.push({ id: "M5-09-cross-repo-worktrees-and-repo-dropdown", passed: true });

    // Click first interactive alpha-core Worktree card to jump to RepositoryWorkbench (M5-10)
    await safeOldClick(oldApp, ".worktree-summary-card", "alpha-core");
    await newApp.clickId("ws-wt-card-0");
    await pollUntil(
      "Cross-repo Worktree card click activated target repository",
      async () => {
        const oldInRepo = await oldApp.cdp.evaluate(`Boolean(document.querySelector(".ctx-branch-switcher, [aria-label*='切换分支'], .repository-header, [role='tablist']"))`);
        const newSt = await newApp.uiState();
        return Boolean(oldInRepo && newSt?.navigation?.surface === "RepositoryWorkbench");
      },
      { timeoutMs: 10_000, intervalMs: 150 }
    );
    report.checks.push({ id: "M5-10-cross-repo-card-jump-to-target", passed: true });

    // --- 2. Single-Repo Worktrees Tab, 4 Metric Cards & Collapsible Create Form (M5-01, M5-02, M5-08) ---
    await safeOldClick(oldApp, '[role="tab"]', "Worktrees");
    await clickNewTabOrId(newApp, "repo-ctx-tab-4", 4);
    await pollUntil(
      "Single-repo Worktrees tab mounted",
      async () => {
        const oldBtn = await oldApp.cdp.evaluate(`[...document.querySelectorAll("button")].some((b) => (b.textContent || "").includes("新建 Worktree"))`);
        const newSt = await newApp.uiState();
        return Boolean(oldBtn && newSt?.navigation?.repoTab === "Worktrees");
      },
      { timeoutMs: 10_000, intervalMs: 150 }
    );
    await recordShot("03-repo-worktrees-default-dark-1440");

    // Expand collapsible create form
    await safeOldClick(oldApp, "button", "新建 Worktree");
    await newApp.clickId("wt-toggle-create-btn");
    await delay(200);
    await newApp.frame(2);
    assert((await newApp.uiState()).workbench.worktreeCreateOpen === true, "Create Worktree panel must expand");
    await recordShot("04-repo-worktrees-create-open-dark-1440");
    report.checks.push({ id: "M5-01-M5-02-heading-metrics-and-collapsible-create-panel", passed: true });

    // Create linked worktree with new branch feat/m5-parity
    const oldLinkedPath = join(oldWorkspace, "alpha-wt-feat");
    const newLinkedPath = join(newWorkspace, "alpha-wt-feat");
    await setOldReactInput(oldApp, '#worktree-create-panel input[placeholder*="feature-name"]', oldLinkedPath);
    await setOldReactInput(oldApp, '#worktree-create-panel input[placeholder="feature/worktree"]', "feat/m5-parity");

    await newApp.clickId("wt-create-path-box");
    await newApp.type(newLinkedPath);
    await newApp.clickId("wt-create-branch-box");
    await newApp.type("feat/m5-parity");
    await delay(160);
    await newApp.frame(2);

    await safeOldClick(oldApp, "#worktree-create-panel button", "预检并创建");
    await newApp.clickId("wt-submit-create-btn");
    await pollUntil(
      "Create linked Worktree preflight dialog opened",
      async () => {
        const oldDlg = await oldApp.cdp.evaluate(`Boolean(document.querySelector('[role="dialog"]'))`);
        const newSt = await newApp.uiState();
        return Boolean(oldDlg && newSt?.window?.hasActiveDialog);
      },
      { timeoutMs: 12_000, intervalMs: 150 }
    );
    await recordShot("05-create-linked-preflight-dialog-dark-1440");

    await safeOldClick(oldApp, '[role="dialog"] button', "确认并执行");
    await newApp.clickId("wt-cmd-dialog-confirm");
    await pollUntil(
      "Linked Worktree created on disk in both fixtures",
      async () => {
        const oldList = runGit(oldFixture.alphaDir, ["worktree", "list"]);
        const newList = runGit(newFixture.alphaDir, ["worktree", "list"]);
        const newSt = await newApp.uiState();
        return (
          oldList.includes("feat/m5-parity") &&
          newList.includes("feat/m5-parity") &&
          !newSt?.window?.hasActiveDialog &&
          newSt?.workbench?.operationsActive === 0
        );
      },
      { timeoutMs: 15_000, intervalMs: 180 }
    );
    assert((await newApp.uiState()).workbench.worktreeCreateOpen === false, "Create form must auto-collapse after preflight acceptance");
    report.gitChecks.push({ id: "git-1-create-linked-worktree", branch: "feat/m5-parity" });

    // Create detached HEAD worktree (clear preserved branch draft -> leave branch empty -> DETACHED_HEAD warning)
    const oldDetPath = join(oldWorkspace, "alpha-wt-detached");
    const newDetPath = join(newWorkspace, "alpha-wt-detached");
    await safeOldClick(oldApp, "button", "新建 Worktree");
    await newApp.clickId("wt-toggle-create-btn");
    await delay(160);
    await newApp.frame(2);

    await setOldReactInput(oldApp, '#worktree-create-panel input[placeholder*="feature-name"]', oldDetPath);
    await setOldReactInput(oldApp, '#worktree-create-panel input[placeholder="feature/worktree"]', "");

    await newApp.clickId("wt-create-path-box");
    await newApp.key("ctrl-a");
    await newApp.key("backspace");
    await newApp.type(newDetPath);
    await newApp.clickId("wt-create-branch-box");
    await newApp.key("ctrl-a");
    await newApp.key("backspace");
    await delay(160);
    await newApp.frame(2);

    await safeOldClick(oldApp, "#worktree-create-panel button", "预检并创建");
    await newApp.clickId("wt-submit-create-btn");
    await pollUntil(
      "Detached Worktree preflight dialog opened",
      async () => {
        const oldDlg = await oldApp.cdp.evaluate(`Boolean(document.querySelector('[role="dialog"]'))`);
        const newSt = await newApp.uiState();
        return Boolean(oldDlg && newSt?.window?.hasActiveDialog);
      },
      { timeoutMs: 12_000, intervalMs: 150 }
    );
    await safeOldClick(oldApp, '[role="dialog"] button', "确认并执行");
    await newApp.clickId("wt-cmd-dialog-confirm");
    await pollUntil(
      "Detached Worktree created on disk in both fixtures",
      async () => {
        const oldPorc = runGit(oldFixture.alphaDir, ["worktree", "list", "--porcelain"]);
        const newPorc = runGit(newFixture.alphaDir, ["worktree", "list", "--porcelain"]);
        const newSt = await newApp.uiState();
        return oldPorc.includes("detached") && newPorc.includes("detached") && !newSt?.window?.hasActiveDialog;
      },
      { timeoutMs: 15_000, intervalMs: 180 }
    );
    await oldApp.waitUntilIdle();
    await newApp.waitIdle();
    report.gitChecks.push({ id: "git-2-create-detached-worktree", detached: true });

    // --- 3. Search Box, Clear Focus, No-Match Empty State & Esc Focus Return (M5-03, M5-04, M5-05, M5-11) ---
    await safeOldClick(oldApp, ".worktree-toolbar .panel-header-action");
    await newApp.clickId("wt-filter-toggle-btn");
    await delay(160);
    await newApp.frame(2);

    await setOldReactInput(oldApp, '.worktree-toolbar input[placeholder="筛选分支、路径或状态"]', "m5-parity");
    await newApp.type("m5-parity");
    await delay(180);
    await newApp.frame(2);
    assert((await newApp.uiState()).workbench.worktreeQuery === "m5-parity", "Worktree search query must update live");
    await recordShot("06-repo-worktrees-search-filter-dark-1440");

    // Click clear query button & type unmatched keyword -> empty filter state (M5-05)
    await safeOldClick(oldApp, '.worktree-toolbar button[aria-label*="清除"]');
    await newApp.clickId("wt-search-clear-btn");
    await delay(140);
    await newApp.frame(2);
    assert((await newApp.uiState()).workbench.worktreeQuery === "", "Clear search button must reset worktreeQuery");
    await setOldReactInput(oldApp, '.worktree-toolbar input[placeholder="筛选分支、路径或状态"]', "__no_match_worktree_zzz__");
    await newApp.type("__no_match_worktree_zzz__");
    await delay(180);
    await newApp.frame(2);
    const emptyEl = await newApp.find('id:"wt-filter-empty-state"');
    assert(emptyEl.ok && emptyEl.elements.length === 1, "Unmatched filter must render '没有匹配的 Worktree' empty state");
    await recordShot("07-repo-worktrees-filter-empty-dark-1440");

    // Press Escape inside search input -> closes search box, clears query & returns focus to "筛选" button!
    await oldApp.pressKey("Escape", 0, "Escape", 27);
    await newApp.key("escape");
    await delay(180);
    await newApp.frame(2);
    const stAfterEsc = await newApp.uiState();
    assert(
      stAfterEsc.workbench.worktreeFilterOpen === false &&
        stAfterEsc.workbench.worktreeQuery === "" &&
        stAfterEsc.workbench.worktreeFilterBtnFocused === true,
      `Escape must close search, clear query, and focus '筛选' button: ${JSON.stringify(stAfterEsc.workbench)}`
    );
    report.checks.push({ id: "M5-03-M5-05-search-clear-empty-and-esc-focus-return", passed: true });

    // Single-repo card click records directory open (M5-11)
    await newApp.clickId("repo-wt-card-0");
    await delay(150);
    await newApp.frame(2);
    assert(Boolean((await newApp.uiState()).workbench.worktreeLastOpenedDir), "Single-repo interactive card click must trigger Explorer directory open");
    report.checks.push({ id: "M5-11-worktree-card-explorer-open", passed: true });

    // --- 4. Facet Chips, Dirty Toggle & Batch Remove Clean Linked Worktree (M5-04, M5-06, M5-08) ---
    await safeOldClick(oldApp, ".worktree-filter-chip", "主工作目录");
    await newApp.clickId("wt-facet-chip-0");
    await delay(150);
    await newApp.frame(2);
    assert((await newApp.uiState()).workbench.worktreeFacet === "primary", "Primary facet chip must select");

    // Switch to "已登记" facet -> enables "删除 (N)" for clean linked worktrees
    await safeOldClick(oldApp, ".worktree-filter-chip", "已登记");
    await newApp.clickId("wt-facet-chip-1");
    await delay(200);
    await newApp.frame(2);
    // Filter specifically to m5-parity so we deterministically remove 1 clean linked worktree
    await safeOldClick(oldApp, ".worktree-toolbar .panel-header-action");
    await newApp.clickId("wt-filter-toggle-btn");
    await delay(140);
    await setOldReactInput(oldApp, '.worktree-toolbar input[placeholder="筛选分支、路径或状态"]', "m5-parity");
    await newApp.type("m5-parity");
    await delay(180);
    await newApp.frame(2);

    await safeOldClick(oldApp, ".worktree-delete-action");
    await newApp.clickId("wt-batch-delete-btn");
    await pollUntil(
      "Remove Worktree danger confirmation dialog opened",
      async () => {
        const oldDlg = await oldApp.cdp.evaluate(`Boolean(document.querySelector('[role="dialog"]'))`);
        const newSt = await newApp.uiState();
        return Boolean(oldDlg && newSt?.window?.hasActiveDialog);
      },
      { timeoutMs: 12_000, intervalMs: 150 }
    );
    await recordShot("08-remove-worktree-dialog-dark-1440");

    await safeOldClick(oldApp, '[role="dialog"] button', "确认删除");
    await newApp.clickId("wt-cmd-dialog-confirm");
    await pollUntil(
      "Clean linked Worktree removed from git worktree list",
      async () => {
        const oldList = runGit(oldFixture.alphaDir, ["worktree", "list"]);
        const newList = runGit(newFixture.alphaDir, ["worktree", "list"]);
        const newSt = await newApp.uiState();
        return !oldList.includes("feat/m5-parity") && !newList.includes("feat/m5-parity") && !newSt?.window?.hasActiveDialog;
      },
      { timeoutMs: 15_000, intervalMs: 180 }
    );
    await safeOldClick(oldApp, ".worktree-filter-clear");
    await newApp.clickId("wt-clear-all-filters-btn");
    await delay(180);
    report.checks.push({ id: "M5-04-M5-06-M5-08-facet-chips-and-safe-remove", passed: true });
    report.gitChecks.push({ id: "git-3-remove-clean-linked-worktree-without-force", removedBranch: "feat/m5-parity" });

    // --- 5. Stale Worktree Registration & Prune Flow (M5-07, M5-08) ---
    rmSync(oldDetPath, { recursive: true, force: true });
    rmSync(newDetPath, { recursive: true, force: true });
    await safeOldClick(oldApp, 'button[aria-label="重新扫描 Workspace"]');
    await newApp.clickId("sidebar-footer-rescan");
    await pollUntil(
      "Rescan detected prunable stale Worktree registration in both apps",
      async () => {
        const oldChipOk = await oldApp.cdp.evaluate(`
          [...document.querySelectorAll(".worktree-filter-chip")].some(
            (el) => (el.textContent || "").includes("可清理登记") && !el.hasAttribute("disabled")
          )
        `);
        const newSt = await newApp.uiState();
        return Boolean(oldChipOk && newSt?.workbench?.operationsActive === 0);
      },
      { timeoutMs: 12_000, intervalMs: 180 }
    );
    await delay(200);
    await newApp.frame(3);

    await safeOldClick(oldApp, ".worktree-filter-chip", "可清理登记");
    await newApp.clickId("wt-facet-chip-4");
    await delay(200);
    await newApp.frame(2);
    assert((await newApp.uiState()).workbench.worktreeFacet === "prunable", "Prunable facet chip must activate");

    await safeOldClick(oldApp, ".worktree-delete-action");
    await newApp.clickId("wt-batch-delete-btn");
    await pollUntil(
      "Prune stale Worktree registration preflight dialog opened",
      async () => {
        const oldDlg = await oldApp.cdp.evaluate(`Boolean(document.querySelector('[role="dialog"]'))`);
        const newSt = await newApp.uiState();
        return Boolean(oldDlg && newSt?.window?.hasActiveDialog);
      },
      { timeoutMs: 12_000, intervalMs: 150 }
    );
    await recordShot("09-prune-worktree-dialog-dark-1440");

    await safeOldClick(oldApp, '[role="dialog"] button', "确认并执行");
    await newApp.clickId("wt-cmd-dialog-confirm");
    await pollUntil(
      "Stale Worktree registration pruned in git worktree list",
      async () => {
        const oldList = runGit(oldFixture.alphaDir, ["worktree", "list"]);
        const newList = runGit(newFixture.alphaDir, ["worktree", "list"]);
        const newSt = await newApp.uiState();
        return !oldList.includes("alpha-wt-detached") && !newList.includes("alpha-wt-detached") && !newSt?.window?.hasActiveDialog;
      },
      { timeoutMs: 15_000, intervalMs: 180 }
    );
    report.checks.push({ id: "M5-07-prune-stale-worktree-registrations", passed: true });
    report.gitChecks.push({ id: "git-4-prune-stale-worktree-registration", prunedDir: "alpha-wt-detached" });

    // --- 6. 1060x900 & Light Theme Visual Matrix Sampling ---
    await oldApp.setViewportSize(1060, 900);
    await newApp.resize(1060, 900);
    await delay(240);
    await newApp.frame(3);
    await recordShot("10-repo-worktrees-narrow-dark-1060");

    await safeOldClick(oldApp, ".activity-rail button", "切换浅色主题", [1060, 900]);
    await newApp.clickId("rail-toggle-theme");
    await delay(240);
    await newApp.frame(3);
    assert((await newApp.uiState()).palette.isDark === false, "Theme must switch to Light");
    await recordShot("11-repo-worktrees-narrow-light-1060");

    await oldApp.setViewportSize(1440, 900);
    await newApp.resize(1440, 900);
    await delay(240);
    await newApp.frame(3);
    await recordShot("12-repo-worktrees-light-1440");

    await safeOldClick(oldApp, ".activity-rail button", "Workspace 总览");
    await newApp.clickId("rail-nav-workspace");
    await delay(200);
    await safeOldClick(oldApp, '[role="tab"]', "Worktrees");
    await clickNewTabOrId(newApp, "ws-ctx-tab-3", 3);
    await delay(240);
    await newApp.frame(3);
    await recordShot("13-ws-worktrees-light-1440");

    await writeFile(join(cfg.outDir, "parity-report.json"), JSON.stringify(report, null, 2), "utf8");
    console.log(
      `[M5] ALL CHECKS PASSED (${report.checks.length} UI checks, ${report.gitChecks.length} Git CLI checks, ${report.screenshots.length} screenshot pairs)`
    );
  });
}

run()
  .then(() => process.exit(0))
  .catch((err) => {
    console.error("[M5] E2E FAILED:", err);
    process.exit(1);
  });
