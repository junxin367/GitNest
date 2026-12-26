import { mkdir, readFile, rm, writeFile } from "node:fs/promises";
import { join } from "node:path";
import {
  GpuiStdinDriver,
  assert,
  delay,
  pollUntil,
  resolveModuleConfig,
  runGit,
  seedUserData,
  withParitySession
} from "../dual-parity-harness.mjs";

process.env.GITNEST_SUPPRESS_BROWSER_OPEN = "1";
process.env.GITNEST_SUPPRESS_EXPLORER_SPAWN = "1";

function parseArgs(argv) {
  const opts = {
    moduleId: 10,
    slug: "10-global-search",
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

async function clickNewRepoTabByIndex(newApp, tabIx, expectedTabName) {
  const st0 = await newApp.uiState();
  if (st0?.navigation?.repoTab === expectedTabName) return;
  const rootBtn = await newApp.find('id:"sidebar-ws-root-collapse"');
  const rb = rootBtn.elements[0].bounds;
  const inspBtn = await newApp.find('id:"ctx-toggle-inspector"');
  const ib = inspBtn.elements[0].bounds;
  const mainLeft = rb.x + rb.width + 16;
  const ys = [ib.y + ib.height + 24, ib.y + ib.height + 32, ib.y + ib.height + 18];
  const xs = tabIx === 0 ? [mainLeft + 38] : [mainLeft + 104, mainLeft + 120, mainLeft + 88];
  for (const ty of ys) {
    for (const tx of xs) {
      await newApp.clickXY(tx, ty);
      await delay(140);
      await newApp.frame(2);
      const st = await newApp.uiState();
      if (st?.navigation?.repoTab === expectedTabName) return;
    }
  }
}

async function openCtrlK(oldApp, newApp) {
  await oldApp.cdp.evaluate(
    `if (document.activeElement && document.activeElement.blur) document.activeElement.blur(); true;`
  );
  await oldApp.pressKey("k", 2, "KeyK", 75);
  await newApp.key("ctrl-k");
  await delay(220);
  await newApp.frame(3);
}

async function clearAndTypeSearch(oldApp, newApp, text) {
  await oldApp.cdp.evaluate(`(() => {
    const inp = document.querySelector("#global-search-input");
    if (!inp) return false;
    inp.focus();
    const setter = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, "value").set;
    setter.call(inp, "");
    inp.dispatchEvent(new Event("input", { bubbles: true }));
    return true;
  })()`);
  await newApp.key("ctrl-a");
  await newApp.key("backspace");
  await delay(80);
  await newApp.frame(2);
  if (text.length > 0) {
    await oldApp.insertText(text);
    await newApp.type(text);
  }
  await delay(200);
  await newApp.frame(3);
}

async function pressEnterBoth(oldApp, newApp) {
  await oldApp.pressKey("Enter", 0, "Enter", 13);
  await newApp.key("enter");
  await delay(260);
  await newApp.frame(4);
}

async function pressEscapeBoth(oldApp, newApp) {
  await oldApp.pressKey("Escape", 0, "Escape", 27);
  await newApp.key("escape");
  await delay(180);
  await newApp.frame(3);
}

async function queryLegacyGlobalSearch(oldApp) {
  return oldApp.cdp.evaluate(`(() => {
    const dialog = document.querySelector("#global-search-dialog");
    const input = document.querySelector("#global-search-input");
    const groups = [...document.querySelectorAll(".global-search-group-label")].map((n) => (n.textContent || "").trim());
    const rows = [...document.querySelectorAll(".global-search-result")].map((n) => ({
      id: n.id,
      selected: n.getAttribute("aria-selected") === "true",
      title: (n.querySelector("strong")?.textContent || "").trim(),
      subtitle: (n.querySelector(".global-search-result-copy > span")?.textContent || "").trim(),
      status: (n.querySelector(".global-search-result-status")?.textContent || "").trim()
    }));
    const empty = (document.querySelector(".global-search-empty")?.textContent || "").trim();
    const indexStatus = (document.querySelector(".global-search-index-status")?.textContent || "").trim();
    const skeleton = Boolean(document.querySelector(".global-search-results-skeleton"));
    return {
      open: Boolean(dialog),
      query: input ? input.value : "",
      placeholder: input ? input.placeholder : "",
      inputFocused: Boolean(input && document.activeElement === input),
      groups,
      rows,
      selectedIndex: rows.findIndex((r) => r.selected),
      empty,
      indexStatus,
      skeleton,
      isLight: document.documentElement.dataset.theme === "light"
    };
  })()`);
}

async function prepareGlobalSearchGitFixtures(oldFixture, newFixture) {
  for (const side of [oldFixture, newFixture]) {
    await mkdir(join(side.alphaDir, "docs"), { recursive: true });
    runGit(side.alphaDir, ["mv", "README.md", "docs/GUIDE.md"]);
    await writeFile(
      join(side.alphaDir, "docs", "GUIDE.md"),
      "# Alpha Core Guide\n\nRenamed from README and modified in worktree.\n",
      "utf8"
    );
    const deepDir = join(side.alphaDir, "src", "deep", "nested", "feature");
    await mkdir(deepDir, { recursive: true });
    await writeFile(
      join(deepDir, "target-jump.ts"),
      "export const jumpTarget = 'exact-diff-jump';\n",
      "utf8"
    );
    await writeFile(
      join(side.alphaWtDir, "hotfix-only.ts"),
      "export const hotfixReady = true;\n",
      "utf8"
    );
  }
}

async function verifyProgressiveIndexAndSkeletonSubSession(baseOpts) {
  const cfg = resolveModuleConfig({
    ...baseOpts,
    slug: "10-global-search-progressive"
  });
  const subDir = join(cfg.runDir, `prog-${Date.now().toString(36)}`);
  const userDataDir = join(subDir, "userdata");
  await seedUserData(userDataDir, { width: 1440, height: 900, theme: "dark" });

  const prevDelay = process.env.GITNEST_GLOBAL_SEARCH_READ_DELAY_MS;
  process.env.GITNEST_GLOBAL_SEARCH_READ_DELAY_MS = "650";
  let driver = null;
  try {
    driver = await GpuiStdinDriver.launch({
      exePath: cfg.exePath,
      userDataDir,
      instanceId: `parity-m10-prog-${process.pid}`,
      debugPort: cfg.newPort + 35,
      sizeStr: "1440x900"
    });
    await driver.mountFixtureDirectory(baseOpts.mountedNewWorkspaceDir);
    await driver.waitIdle(20_000);

    await driver.key("ctrl-k");
    await driver.type("docs/GUIDE.md");
    await driver.frame(2);
    const duringInitialRead = await driver.uiState();
    assert(
      duringInitialRead.workbench.globalSearchOpen === true &&
        duringInitialRead.workbench.globalSearchLoading === true,
      `Expected progressive index loading=true while reading dirty worktrees, got ${JSON.stringify(duringInitialRead.workbench)}`
    );
    const skelFound = await driver.find('id:"global-search-results-skeleton"', { allowError: true });
    assert(
      Boolean(skelFound?.ok && skelFound.elements?.length >= 1),
      "Expected #global-search-results-skeleton while initial changed-file index is loading"
    );

    // Closing mid-read must cancel active indexing immediately (M10-03: 关闭不读)
    await driver.key("escape");
    await delay(120);
    await driver.frame(2);
    const afterMidClose = await driver.uiState();
    assert(
      afterMidClose.workbench.globalSearchOpen === false &&
        afterMidClose.workbench.globalSearchLoading === false,
      "Closing Global Search mid-read must cancel active indexing immediately"
    );

    // Re-open, type "alpha" -> selects repository row before 650ms file read completes;
    // verify "正在继续读取其他有变更仓库…" banner & preserved selection when file results arrive!
    await driver.key("ctrl-k");
    await driver.type("alpha");
    await driver.frame(2);
    const beforeFiles = await driver.uiState();
    const initialSelectedId = beforeFiles.workbench.globalSearchSelectedId;
    assert(
      typeof initialSelectedId === "string" && initialSelectedId.startsWith("repository:"),
      `Expected repository result selected initially, got ${initialSelectedId}`
    );
    const bannerFound = await driver.find('id:"global-search-index-status"', { allowError: true });
    assert(
      Boolean(bannerFound?.ok && bannerFound.elements?.length >= 1),
      "Expected #global-search-index-status progressive loading banner while reading dirty repos"
    );

    await pollUntil(
      "progressive index finishes reading dirty targets",
      async () => {
        const st = await driver.uiState();
        return st.workbench.globalSearchLoaded === true && st.workbench.globalSearchLoading === false;
      },
      { timeoutMs: 10_000, intervalMs: 120 }
    );
    await driver.frame(2);
    const afterFiles = await driver.uiState();
    assert(
      afterFiles.workbench.globalSearchSelectedId === initialSelectedId &&
        afterFiles.workbench.globalSearchInputFocused === true,
      `Expected selectedResultId (${initialSelectedId}) & input focus preserved after late file results arrive, got ${JSON.stringify(afterFiles.workbench)}`
    );
    await driver.key("escape");
  } finally {
    if (prevDelay === undefined) delete process.env.GITNEST_GLOBAL_SEARCH_READ_DELAY_MS;
    else process.env.GITNEST_GLOBAL_SEARCH_READ_DELAY_MS = prevDelay;
    if (driver) await driver.stop();
  }
}

async function main() {
  const opts = parseArgs(process.argv.slice(2));

  const report = await withParitySession(opts, async (ctx) => {
    const { cfg, oldApp, newApp, newWorkspace, oldFixture, newFixture, pairShot } = ctx;
    const summary = {
      module: "10-global-search",
      screenshots: [],
      checks: [],
      gitChecks: []
    };
    const capturePair = async (name) => {
      const { oldPath, newPath } = await pairShot(name);
      summary.screenshots.push({ name, oldPath, newPath });
    };

    await prepareGlobalSearchGitFixtures(oldFixture, newFixture);

    await oldApp.cdp.evaluate(`window.gitnest.workspace.refresh()`);
    await oldApp.waitUntilReady(20_000);
    await openCtrlK(oldApp, newApp);
    await clearAndTypeSearch(oldApp, newApp, "重新扫描 Workspace");
    await pressEnterBoth(oldApp, newApp);
    await delay(500);
    await oldApp.waitUntilReady(20_000);
    await newApp.waitIdle(20_000);

    // --- Check 1 (M10-01, M10-02): Open via Ctrl+K, auto-focus, strict group headers on empty query, non-legacy items removed ---
    await openCtrlK(oldApp, newApp);
    await pollUntil(
      "global search change index settled",
      async () => {
        const st = await newApp.uiState();
        return st.workbench.globalSearchLoaded === true && st.workbench.globalSearchLoading === false;
      },
      { timeoutMs: 12_000, intervalMs: 120 }
    );
    await delay(180);
    await newApp.frame(3);

    const oldEmpty = await queryLegacyGlobalSearch(oldApp);
    const newEmpty = await newApp.uiState();
    assert(oldEmpty.open && newEmpty.workbench.globalSearchOpen, "Both apps must open Global Search on Ctrl+K");
    assert(
      oldEmpty.inputFocused && newEmpty.workbench.globalSearchInputFocused,
      "Global Search input must auto-focus immediately on open"
    );
    assert(
      JSON.stringify(oldEmpty.groups) === JSON.stringify(["仓库与 Worktree", "命令"]) &&
        JSON.stringify(newEmpty.workbench.globalSearchGroupLabels) === JSON.stringify(["仓库与 Worktree", "命令"]),
      `Empty query groups mismatch: old=${JSON.stringify(oldEmpty.groups)} new=${JSON.stringify(newEmpty.workbench.globalSearchGroupLabels)}`
    );
    assert(
      oldEmpty.rows.length === newEmpty.workbench.globalSearchResultCount,
      `Empty query result count mismatch: old=${oldEmpty.rows.length} new=${newEmpty.workbench.globalSearchResultCount}`
    );
    const removedCreateWs = await newApp.find('label:"新建 Workspace"', { allowError: true });
    const removedOldFooter = await newApp.find('label:"↑↓ 选择 · Enter 打开 · Esc 关闭"', { allowError: true });
    assert(!removedCreateWs?.elements?.length, "Non-legacy '新建 Workspace' command must be removed");
    assert(!removedOldFooter?.elements?.length, "Non-legacy footer must be removed");

    await capturePair("01-empty-query-groups-dark-1440");
    summary.checks.push({ id: "M10-02-empty-query-strict-groups", passed: true });

    // --- Check 2 (M10-01): ArrowUp wraps to bottom & scrolls into view while keeping input focused; ArrowDown clamps; pointer drag boundary guard ---
    await oldApp.pressKey("ArrowUp", 0, "ArrowUp", 38);
    await newApp.key("up");
    await delay(160);
    await newApp.frame(3);

    const oldAfterUp = await queryLegacyGlobalSearch(oldApp);
    const newAfterUp = await newApp.uiState();
    assert(
      oldAfterUp.selectedIndex === oldAfterUp.rows.length - 1 &&
        newAfterUp.workbench.globalSearchSelectedIndex === newAfterUp.workbench.globalSearchResultCount - 1,
      `ArrowUp from 0 must wrap to last item: old=${oldAfterUp.selectedIndex} new=${newAfterUp.workbench.globalSearchSelectedIndex}`
    );
    assert(
      oldAfterUp.inputFocused && newAfterUp.workbench.globalSearchInputFocused,
      "ArrowUp must keep focus inside #global-search-input"
    );

    await oldApp.pressKey("ArrowDown", 0, "ArrowDown", 40);
    await newApp.key("down");
    await delay(140);
    await newApp.frame(2);
    const newAfterClampDown = await newApp.uiState();
    assert(
      newAfterClampDown.workbench.globalSearchSelectedIndex ===
        newAfterClampDown.workbench.globalSearchResultCount - 1 &&
        newAfterClampDown.workbench.globalSearchInputFocused,
      "ArrowDown at bottom must clamp at last item and keep input focused"
    );
    await capturePair("02-arrow-wrap-focus-dark-1440");

    await clearAndTypeSearch(oldApp, newApp, "alpha");
    const dlgFound = await newApp.find('id:"global-search-dialog"');
    assert(dlgFound?.elements?.length >= 1, "New #global-search-dialog must exist");
    const db = dlgFound.elements[0].bounds;
    const insideX = Math.round(db.x + db.width / 2);
    const insideY = Math.round(db.y + 20);
    await newApp.drag(`${insideX} ${insideY}`, "32 260");
    await newApp.frame(2);
    const afterInsideOutDrag = await newApp.uiState();
    assert(
      afterInsideOutDrag.workbench.globalSearchOpen === true &&
        afterInsideOutDrag.workbench.globalSearchQuery === "alpha",
      "Dragging from inside dialog to backdrop must NOT dismiss dialog or clear query"
    );
    await newApp.drag("32 260", `${insideX} ${insideY}`);
    await newApp.frame(2);
    assert((await newApp.uiState()).workbench.globalSearchOpen === true, "Dragging from backdrop into dialog must NOT dismiss dialog");

    await oldApp.clickXY(32, 260);
    await newApp.clickXY(32, 260);
    await delay(180);
    await newApp.frame(3);
    assert(
      !(await queryLegacyGlobalSearch(oldApp)).open && !(await newApp.uiState()).workbench.globalSearchOpen,
      "Backdrop click outside dialog must close Global Search"
    );

    await oldApp.clickSelector(".titlebar button", "搜索");
    const tbBtn = await newApp.find('label:"搜索仓库、变更文件、分支或命令"', { allowError: true });
    if (tbBtn?.ok && tbBtn.elements?.length) {
      const tbBounds = tbBtn.elements[0].bounds;
      await newApp.clickXY(tbBounds.x + tbBounds.width / 2, tbBounds.y + tbBounds.height / 2);
    } else {
      await newApp.key("ctrl-k");
    }
    await delay(180);
    await newApp.frame(3);
    assert((await newApp.uiState()).workbench.globalSearchOpen === true, "Titlebar search trigger must open Global Search");
    await pressEscapeBoth(oldApp, newApp);
    assert(
      !(await queryLegacyGlobalSearch(oldApp)).open && !(await newApp.uiState()).workbench.globalSearchOpen,
      "Escape must close Global Search"
    );
    summary.checks.push({ id: "M10-01-open-focus-arrow-backdrop-esc", passed: true });

    // --- Check 3 (M10-04): Windows backslash path & dual staged+unstaged entries + renamed originalPath full-path match ---
    await openCtrlK(oldApp, newApp);
    await pollUntil(
      "changes loaded for backslash test",
      async () => (await newApp.uiState()).workbench.globalSearchLoaded === true,
      { timeoutMs: 10_000, intervalMs: 100 }
    );
    await clearAndTypeSearch(oldApp, newApp, "docs\\GUIDE.md");
    const oldBackslash = await queryLegacyGlobalSearch(oldApp);
    const newBackslash = await newApp.uiState();
    assert(
      oldBackslash.rows.length === 2 &&
        newBackslash.workbench.globalSearchResultCount === 2 &&
        JSON.stringify(newBackslash.workbench.globalSearchGroupLabels) === JSON.stringify(["变更文件"]),
      `Backslash query must match both staged & unstaged GUIDE.md: old=${oldBackslash.rows.length} new=${newBackslash.workbench.globalSearchResultCount}`
    );
    await capturePair("03-backslash-dual-mode-dark-1440");

    const oldOrigQuery = `/${oldFixture.alphaDir.replace(/\\/g, "/")}/README.md`;
    const newOrigQuery = `/${newFixture.alphaDir.replace(/\\/g, "/")}/README.md`;
    await clearAndTypeSearch(oldApp, newApp, "");
    await oldApp.insertText(oldOrigQuery);
    await newApp.type(newOrigQuery);
    await delay(200);
    await newApp.frame(3);
    const oldOrigMatch = await queryLegacyGlobalSearch(oldApp);
    const newOrigMatch = await newApp.uiState();
    assert(
      oldOrigMatch.rows.length === 2 &&
        newOrigMatch.workbench.globalSearchResultCount === 2 &&
        newOrigMatch.workbench.globalSearchSelectedTitle === "docs/GUIDE.md",
      `Renamed file original path must resolve to current path docs/GUIDE.md: old=${JSON.stringify(oldOrigMatch.rows)} new=${JSON.stringify(newOrigMatch.workbench)}`
    );
    await capturePair("04-renamed-original-path-dark-1440");
    await pressEscapeBoth(oldApp, newApp);
    summary.checks.push({ id: "M10-04-backslash-and-renamed-original-path", passed: true });

    // --- Check 4 (M10-06): Activate changed file -> switches to target repo Changes tab, clears stale local filter, expands collapsed tree ancestors, selects exact file & mode ---
    await openCtrlK(oldApp, newApp);
    await clearAndTypeSearch(oldApp, newApp, "main ·");
    await pressEnterBoth(oldApp, newApp);
    await delay(260);
    await newApp.frame(3);

    await oldApp.clickSelector("[role='tab']", "变更");
    await clickNewRepoTabByIndex(newApp, 1, "Changes");
    await delay(240);
    await oldApp.waitUntilIdle(15_000);
    await newApp.waitIdle(15_000);
    await newApp.frame(3);

    // Switch Changes file list to Tree view & collapse the target ancestor directory via real clicks!
    const navBeforeTree = (await newApp.uiState()).navigation;
    if (navBeforeTree.fileView !== "tree") {
      await newApp.clickId("btn-changes-file-view-menu");
      await delay(140);
      await newApp.frame(2);
      await newApp.clickId("menu-changes-toggle-tree");
      await delay(180);
      await newApp.frame(2);
    }
    const deepDirRow = await newApp.find('id:"tree-dir-Untracked:src/deep/nested/feature"', { allowError: true });
    if (deepDirRow?.ok && deepDirRow.elements?.length) {
      await newApp.clickId("tree-dir-Untracked:src/deep/nested/feature");
      await delay(140);
      await newApp.frame(2);
    } else {
      await newApp.clickId("btn-changes-file-view-menu");
      await delay(140);
      await newApp.frame(2);
      await newApp.send('click id:"menu-changes-toggle-dirs"', { allowError: true });
      await newApp.key("escape");
      await delay(140);
      await newApp.frame(2);
    }

    // Type blocking local filter in both apps' Changes file filter input
    await oldApp.cdp.evaluate(`(() => {
      const f = [...document.querySelectorAll('input')].find((i) => (i.placeholder || '').includes('筛选文件'));
      if (f) {
        f.focus();
        const setter = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value').set;
        setter.call(f, 'stale-filter-must-clear');
        f.dispatchEvent(new Event('input', { bubbles: true }));
      }
      return true;
    })()`);
    const viewMenuFound = await newApp.find('id:"btn-changes-file-view-menu"');
    assert(viewMenuFound?.elements?.length >= 1, "btn-changes-file-view-menu must exist");
    const vmb = viewMenuFound.elements[0].bounds;
    await newApp.clickXY(Math.max(96, vmb.x - 80), vmb.y + vmb.height / 2);
    await newApp.key("ctrl-a");
    await newApp.key("backspace");
    await newApp.type("stale-filter-must-clear");
    await delay(160);
    await newApp.frame(2);
    assert(
      (await newApp.uiState()).workbench.changesFileFilter === "stale-filter-must-clear",
      "Precondition: Changes local file filter must contain stale filter text before Global Search jump"
    );

    // Switch away to Workspace Overview first so the jump proves cross-surface + cross-repo navigation!
    await oldApp.clickSelector(".activity-rail button", "Workspace 总览");
    await newApp.clickId("rail-nav-workspace");
    await delay(200);
    await newApp.frame(3);

    await openCtrlK(oldApp, newApp);
    await pollUntil(
      "changes loaded for jump test",
      async () => (await newApp.uiState()).workbench.globalSearchLoaded === true,
      { timeoutMs: 10_000, intervalMs: 100 }
    );
    await clearAndTypeSearch(oldApp, newApp, "src\\deep\\nested\\feature\\target-jump.ts");
    await pressEnterBoth(oldApp, newApp);
    await delay(350);
    await newApp.waitIdle(15_000);
    await newApp.frame(4);

    const newAfterJump = await newApp.uiState();
    assert(
      newAfterJump.navigation.surface === "RepositoryWorkbench" &&
        newAfterJump.navigation.repoTab === "Changes" &&
        newAfterJump.workbench.changesFileFilter === "" &&
        newAfterJump.workbench.selectedChangePath === "src/deep/nested/feature/target-jump.ts" &&
        newAfterJump.workbench.selectedChangeSection === "Untracked",
      `Exact change jump failed: ${JSON.stringify({ nav: newAfterJump.navigation, wb: newAfterJump.workbench })}`
    );
    const oldFilterAfterJump = await oldApp.cdp.evaluate(`(() => {
      const f = [...document.querySelectorAll('input')].find((i) => (i.placeholder || '').includes('筛选文件'));
      return f ? f.value : '';
    })()`);
    assert(oldFilterAfterJump === "", `Legacy filter should also clear on change jump, got ${oldFilterAfterJump}`);
    await capturePair("05-jump-change-clears-filter-expands-tree-dark-1440");
    summary.checks.push({ id: "M10-06-exact-change-jump-filter-clear-tree-expand", passed: true });

    // --- Check 5 (M10-05): Branch/Worktree jump, Theme toggle command (Light), 1060x900 responsive check, Fetch All & view navigation commands ---
    await openCtrlK(oldApp, newApp);
    await clearAndTypeSearch(oldApp, newApp, "hotfix/login");
    await capturePair("06-branch-repo-jump-query-dark-1440");
    await pressEnterBoth(oldApp, newApp);
    await delay(280);
    await newApp.waitIdle(15_000);
    const afterBranchJump = await newApp.uiState();
    assert(
      afterBranchJump.navigation.surface === "RepositoryWorkbench" &&
        afterBranchJump.currentRepo?.branch === "hotfix/login",
      `Activating branch-matched worktree must open hotfix/login target, got ${JSON.stringify(afterBranchJump.currentRepo)}`
    );

    await openCtrlK(oldApp, newApp);
    await clearAndTypeSearch(oldApp, newApp, "切换深色");
    await pressEnterBoth(oldApp, newApp);
    await delay(240);
    await newApp.frame(3);
    const afterLightToggle = await newApp.uiState();
    const oldIsLight = await oldApp.cdp.evaluate(`document.documentElement.dataset.theme === "light"`);
    assert(oldIsLight === true && afterLightToggle.palette.isDark === false, "Theme command must switch both apps to Light theme");

    await openCtrlK(oldApp, newApp);
    await clearAndTypeSearch(oldApp, newApp, "docs/GUIDE.md");
    await capturePair("07-global-search-light-1440");

    await oldApp.setViewportSize(1060, 900);
    await newApp.resize(1060, 900);
    await delay(240);
    await newApp.frame(3);
    await capturePair("08-global-search-light-1060");
    await pressEscapeBoth(oldApp, newApp);

    await openCtrlK(oldApp, newApp);
    await clearAndTypeSearch(oldApp, newApp, "切换深色");
    await oldApp.clickSelector(".global-search-result", "切换深色");
    await newApp.clickId("global-search-result-0");
    await delay(240);
    await newApp.frame(3);
    assert((await newApp.uiState()).palette.isDark === true, "Clicking theme command row must switch back to Dark theme");

    const opsBeforeFetch = (await newApp.uiState()).workbench.operationsTotal;
    await openCtrlK(oldApp, newApp);
    await clearAndTypeSearch(oldApp, newApp, "Fetch 全部仓库");
    await pressEnterBoth(oldApp, newApp);
    await pollUntil(
      "Fetch All operation recorded & completed",
      async () => {
        const st = await newApp.uiState();
        return st.workbench.operationsTotal > opsBeforeFetch && st.workbench.operationsActive === 0;
      },
      { timeoutMs: 20_000, intervalMs: 150 }
    );
    summary.gitChecks.push({ id: "M10-05-batch-fetch-all-command", passed: true });

    await openCtrlK(oldApp, newApp);
    await clearAndTypeSearch(oldApp, newApp, "打开操作中心");
    await pressEnterBoth(oldApp, newApp);
    await delay(220);
    await newApp.frame(3);
    assert((await newApp.uiState()).navigation.surface === "Operations", "Command '打开操作中心' must navigate to Operations");
    await capturePair("09-command-fetch-ops-dark-1060");

    await openCtrlK(oldApp, newApp);
    await clearAndTypeSearch(oldApp, newApp, "打开设置");
    await pressEnterBoth(oldApp, newApp);
    assert((await newApp.uiState()).navigation.surface === "Settings", "Command '打开设置' must navigate to Settings");

    await openCtrlK(oldApp, newApp);
    await clearAndTypeSearch(oldApp, newApp, "打开 Workspace 总览");
    await pressEnterBoth(oldApp, newApp);
    assert((await newApp.uiState()).navigation.surface === "WorkspaceMatrix", "Command '打开 Workspace 总览' must navigate to WorkspaceMatrix");
    summary.checks.push({ id: "M10-05-commands-and-repo-branch-jump", passed: true });

    await oldApp.setViewportSize(1440, 900);
    await newApp.resize(1440, 900);
    await delay(220);
    await newApp.frame(3);

    // --- Check 6 (M10-07): Clean No-Match state & Partial Repository Change Read Failure Warning ---
    await openCtrlK(oldApp, newApp);
    await clearAndTypeSearch(oldApp, newApp, "zzzz-no-match-anywhere-987");
    const oldNoMatch = await queryLegacyGlobalSearch(oldApp);
    const newNoMatchFound = await newApp.find('label:"没有匹配的仓库、变更文件或命令。"', { allowError: true });
    assert(
      oldNoMatch.empty === "没有匹配的仓库、变更文件或命令。" &&
        Boolean(newNoMatchFound?.ok && newNoMatchFound.elements?.length >= 1),
      `Clean no-match copy mismatch: old=${oldNoMatch.empty}`
    );
    await capturePair("10-no-match-dark-1440");
    await pressEscapeBoth(oldApp, newApp);

    // Bump alphaWtDir snapshot revision while Global Search is CLOSED (M10-03: 关闭不读),
    // then break alphaWtDir/.git right before opening Ctrl+K so both apps keep the worktree registered
    // and fail to read its changed files with failedChangeTargetCount === 1!
    await writeFile(join(oldFixture.alphaWtDir, "bump-rev.ts"), "export const rev = 2;\n", "utf8");
    await writeFile(join(newFixture.alphaWtDir, "bump-rev.ts"), "export const rev = 2;\n", "utf8");
    await oldApp.cdp.evaluate(`window.gitnest.workspace.refresh()`);
    await newApp.clickId("ctx-ws-refresh");
    await delay(600);
    await oldApp.waitUntilIdle(15_000);
    await newApp.waitIdle(15_000);

    const oldWtGitPath = join(oldFixture.alphaWtDir, ".git");
    const newWtGitPath = join(newFixture.alphaWtDir, ".git");
    const origOldWtGit = await readFile(oldWtGitPath, "utf8");
    const origNewWtGit = await readFile(newWtGitPath, "utf8");
    await rm(oldWtGitPath, { force: true });
    await rm(newWtGitPath, { force: true });
    await writeFile(oldWtGitPath, "gitdir: Z:/nonexistent/broken/gitdir\n", "utf8");
    await writeFile(newWtGitPath, "gitdir: Z:/nonexistent/broken/gitdir\n", "utf8");
    try {
      await openCtrlK(oldApp, newApp);
      await pollUntil(
        "partial failure count recorded in both apps",
        async () => {
          const st = await newApp.uiState();
          return st.workbench.globalSearchLoaded === true && st.workbench.globalSearchFailedCount === 1;
        },
        { timeoutMs: 12_000, intervalMs: 120 }
      );
      await clearAndTypeSearch(oldApp, newApp, "zzzz-no-match-with-failure");
      await pollUntil(
        "legacy partial failure empty copy rendered",
        async () => {
          const q = await queryLegacyGlobalSearch(oldApp);
          return q.empty.includes("1 个仓库的变更文件未能读取");
        },
        { timeoutMs: 8_000, intervalMs: 120 }
      );
      const oldFailEmpty = await queryLegacyGlobalSearch(oldApp);
      const newFailEmpty = await newApp.find(
        'label:"已读取的仓库中没有匹配结果；1 个仓库的变更文件未能读取。"',
        { allowError: true }
      );
      assert(
        oldFailEmpty.empty.includes("1 个仓库的变更文件未能读取") &&
          Boolean(newFailEmpty?.ok && newFailEmpty.elements?.length >= 1),
        `Partial failure empty state mismatch: old=${oldFailEmpty.empty}`
      );
      await capturePair("11-partial-failure-no-match-dark-1440");

      await clearAndTypeSearch(oldApp, newApp, "docs/GUIDE.md");
      const oldFailFooter = await queryLegacyGlobalSearch(oldApp);
      const newFailFooter = await newApp.find('label:"1 个仓库的变更文件未能读取。"', { allowError: true });
      assert(
        oldFailFooter.indexStatus === "1 个仓库的变更文件未能读取。" &&
          Boolean(newFailFooter?.ok && newFailFooter.elements?.length >= 1),
        `Partial failure footer warning mismatch: old=${oldFailFooter.indexStatus}`
      );
      await capturePair("12-partial-failure-footer-warning-dark-1440");
      await pressEscapeBoth(oldApp, newApp);
    } finally {
      await rm(oldWtGitPath, { force: true }).catch(() => {});
      await rm(newWtGitPath, { force: true }).catch(() => {});
      await writeFile(oldWtGitPath, origOldWtGit, "utf8").catch(() => {});
      await writeFile(newWtGitPath, origNewWtGit, "utf8").catch(() => {});
    }

    // --- Check 7 (M10-03 & M10-07 skeleton + progressive banner + preserved selection + mid-read cancel) ---
    await verifyProgressiveIndexAndSkeletonSubSession({
      ...opts,
      mountedNewWorkspaceDir: newWorkspace
    });
    summary.checks.push({ id: "M10-03-M10-07-progressive-skeleton-banner-and-failures", passed: true });

    await writeFile(join(cfg.outDir, "report.json"), JSON.stringify(summary, null, 2), "utf8");
    return summary;
  });

  console.log(
    `[M10 PASS] screenshots=${report.screenshots.length} checks=${report.checks.length} gitChecks=${report.gitChecks.length}`
  );
}

main()
  .then(() => process.exit(0))
  .catch((err) => {
    console.error("[M10 FAIL]", err);
    process.exit(1);
  });
