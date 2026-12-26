import { mkdirSync } from "node:fs";
import { mkdir, readFile, rm, writeFile } from "node:fs/promises";
import { dirname, join } from "node:path";
import {
  GpuiStdinDriver,
  assert,
  createRichFixtureWorkspace,
  delay,
  resolveModuleConfig,
  seedUserData,
  startLocalGitServer,
  withParitySession
} from "../dual-parity-harness.mjs";

process.env.GITNEST_SUPPRESS_BROWSER_OPEN = "1";
process.env.GITNEST_SUPPRESS_EXPLORER_SPAWN = "1";

function parseArgs(argv) {
  const opts = {
    moduleId: 7,
    slug: "7-workspace-overview-repos-activity",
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

async function safeOldClick(oldApp, selector, textFilter = null, button = "left", restoreSize = [1440, 900]) {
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
    if (r.width <= 0 || r.height <= 0) return null;
    return { x: r.left + r.width / 2, y: r.top + r.height / 2 };
  })()`;

  let pt = await oldApp.cdp.evaluate(findExpr);
  if (!pt) {
    const dbg = await oldApp.cdp.evaluate(`JSON.stringify([...document.querySelectorAll('button,h1,[role=tab]')].slice(0,30).map(e=>e.tagName+'.'+e.className+'['+(e.getAttribute('aria-label')||e.getAttribute('title')||'')+']:'+e.textContent.trim().slice(0,25)))`).catch(()=>'');
    assert(pt, `Legacy selector not found: ${selector} (${textFilter ?? "*"}), dom=${dbg}`);
  }
  if (pt.x > 1270 || pt.y > 640) {
    const clampW = Math.min(restoreSize[0], 1280);
    await oldApp.setViewportSize(clampW, 640);
    await delay(120);
    pt = await oldApp.cdp.evaluate(findExpr);
    assert(pt, `Legacy selector lost at ${clampW}x640: ${selector} (${textFilter ?? "*"})`);
    await oldApp.clickXY(pt.x, pt.y, button);
    await delay(100);
    await oldApp.setViewportSize(restoreSize[0], restoreSize[1]);
    await delay(140);
  } else {
    await oldApp.clickXY(pt.x, pt.y, button);
    await delay(140);
  }
}

async function setOldReactInput(oldApp, selector, value, restoreSize = [1440, 900]) {
  await safeOldClick(oldApp, selector, null, "left", restoreSize);
  await oldApp.cdp.evaluate(`(() => {
    const el = document.querySelector(${JSON.stringify(selector)});
    if (el) {
      el.focus();
      const setter = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, "value")?.set;
      if (setter) setter.call(el, "");
      else el.value = "";
      el.dispatchEvent(new Event("input", { bubbles: true }));
    }
  })()`);
  if (value !== "") {
    await oldApp.insertText(value);
  }
  await delay(140);
}

async function clickNewWorkspaceTab(newApp, tabIx, expectedSubstr) {
  const direct = await newApp.find(`id:"ws-ctx-tab-${tabIx}"`, { allowError: true });
  if (direct?.ok && direct.elements?.length >= 1) {
    await newApp.clickId(`ws-ctx-tab-${tabIx}`);
    await delay(180);
    await newApp.frame(2);
    const st = await newApp.uiState();
    if (String(st?.navigation?.workspaceTab || "").toLowerCase().includes(expectedSubstr)) return;
  }
  const inspBtn = await newApp.find('id:"ctx-toggle-inspector"');
  const ib = inspBtn.elements[0].bounds;
  const swBtn = await newApp.find('id:"sidebar-ws-switcher"');
  const sb = swBtn.elements[0].bounds;
  const mainLeft = sb.x + sb.width + 12;
  const ty = ib.y + ib.height + 24;
  for (const dx of [38 + tabIx * 68, 52 + tabIx * 68, 24 + tabIx * 68]) {
    await newApp.clickXY(mainLeft + dx, ty);
    await delay(160);
    await newApp.frame(2);
    const st = await newApp.uiState();
    if (String(st?.navigation?.workspaceTab || "").toLowerCase().includes(expectedSubstr)) return;
  }
  const finalSt = await newApp.uiState();
  assert(
    String(finalSt?.navigation?.workspaceTab || "").toLowerCase().includes(expectedSubstr),
    `Failed to switch newApp workspaceTab to ${expectedSubstr}, got ${finalSt?.navigation?.workspaceTab}`
  );
}

async function main() {
  const opts = parseArgs(process.argv.slice(2));
  const screenshots = [];
  const checks = [];

  await withParitySession(
    { ...opts, withFixture: false },
    async ({ cfg, oldApp, newApp, oldWorkspace, newWorkspace }) => {
      mkdirSync(cfg.outDir, { recursive: true });
      const sessionRoot = dirname(newWorkspace);
      const savePair = async (name) => {
        await oldApp.waitUntilIdle().catch(() => {});
        await newApp.frame(3);
        await delay(160);
        const oldPath = join(cfg.outDir, `${name}-old.png`);
        const newPath = join(cfg.outDir, `${name}-new.png`);
        await Promise.all([oldApp.screenshot(oldPath), newApp.screenshot(newPath)]);
        screenshots.push({ name, oldPath, newPath });
        console.log(`[m7] captured pair: ${name}`);
      };

      // --- 1. Unconfigured Workspace state across Overview & Repositories tabs (M7-06) ---
      const unconfiguredCopy = await newApp.find(`label:${JSON.stringify("尚未创建 Workspace")}`);
      assert(
        unconfiguredCopy?.elements?.length >= 1,
        "Unconfigured workspace must render 尚未创建 Workspace"
      );
      const createWsBtn = await newApp.find(`id:${JSON.stringify("ws-create-primary-btn")}`);
      assert(
        createWsBtn?.elements?.length >= 1,
        "Unconfigured workspace must render primary button 创建 Workspace"
      );
      for (const removedCopy of ["欢迎使用 GitNest 原生多仓库工作台", "添加项目或聚合目录"]) {
        const bad = await newApp.find(`label:${JSON.stringify(removedCopy)}`, { allowError: true });
        assert(
          !bad?.ok || (bad.elements?.length ?? 0) === 0,
          `Removed non-legacy unconfigured guide copy ${removedCopy} must NOT exist`
        );
      }
      await savePair("01-dark-1440-unconfigured-overview");

      await safeOldClick(oldApp, '[role="tab"]', "仓库");
      await clickNewWorkspaceTab(newApp, 1, "repositor");
      const unconfRepo = await newApp.find(`label:${JSON.stringify("尚未创建 Workspace")}`);
      assert(unconfRepo?.elements?.length >= 1, "Unconfigured Repositories tab must show 尚未创建 Workspace");
      await savePair("02-dark-1440-unconfigured-repositories");
      checks.push("M7-06: unconfigured workspace renders 尚未创建 Workspace + 创建 Workspace button across tabs");

      // Switch back to Overview and mount multi-repo / multi-worktree fixture into the same running session!
      await safeOldClick(oldApp, '[role="tab"]', "概览");
      await clickNewWorkspaceTab(newApp, 0, "overview");
      const oldRemotes = join(sessionRoot, "old-remotes");
      const newRemotes = join(sessionRoot, "new-remotes");
      const gitServer = await startLocalGitServer({ old: oldRemotes, new: newRemotes });
      try {
        await Promise.all([
          createRichFixtureWorkspace(oldWorkspace, oldRemotes, gitServer.urlFor("old", "alpha-origin.git")),
          createRichFixtureWorkspace(newWorkspace, newRemotes, gitServer.urlFor("new", "alpha-origin.git"))
        ]);
      } finally {
        await gitServer.close();
      }
      await Promise.all([
        oldApp.mountFixtureDirectory(oldWorkspace),
        newApp.mountFixtureDirectory(newWorkspace)
      ]);
      await delay(260);
      await newApp.frame(3);

      // --- 2. M7-01: Overview dynamic metric cards + refresh ---
      const oldMetricText = await oldApp.cdp.evaluate(
        `document.querySelector(".metric-grid")?.textContent || ""`
      );
      assert(
        oldMetricText.includes("3/3 个状态已刷新"),
        `Legacy overview expected 3/3 个状态已刷新, got ${oldMetricText}`
      );
      const newRefreshBtn = await newApp.find('id:"ctx-ws-refresh"', { allowError: true });
      if (newRefreshBtn?.ok && newRefreshBtn.elements?.length >= 1) {
        await safeOldClick(oldApp, 'button.toolbar-button[title="重扫 Workspace 并刷新仓库状态"]');
        await newApp.clickId("ctx-ws-refresh");
        await delay(250);
        await oldApp.waitUntilIdle();
        await newApp.waitIdle();
      }
      await savePair("03-dark-1440-overview-default");

      // --- 3. M7-02 & M7-03: Per-Worktree recent commits (3 worktrees listed) + collapsible panels + row click ---
      const commitRow2 = await newApp.find('id:"ws-ov-commit-2"');
      assert(
        commitRow2?.elements?.length >= 1,
        "Overview 各仓库最近提交 must list all 3 Worktrees (index 0, 1, 2), not merge by repository"
      );

      await safeOldClick(oldApp, "button.panel-header-toggle", "仓库状态");
      await newApp.clickId("ws-ov-status-toggle");
      await delay(160);
      await safeOldClick(oldApp, "button.panel-header-toggle", "各仓库最近提交");
      await newApp.clickId("ws-ov-commits-toggle");
      await delay(160);
      await newApp.frame(2);

      const stCollapsed = await newApp.uiState();
      assert(
        stCollapsed?.workbench?.overviewStatusCollapsed === true &&
          stCollapsed?.workbench?.overviewCommitsCollapsed === true,
        "Both overview panels must collapse cleanly"
      );
      await savePair("04-dark-1440-overview-panels-collapsed");

      await safeOldClick(oldApp, "button.panel-header-toggle", "仓库状态");
      await newApp.clickId("ws-ov-status-toggle");
      await safeOldClick(oldApp, "button.panel-header-toggle", "各仓库最近提交");
      await newApp.clickId("ws-ov-commits-toggle");
      await delay(160);
      await newApp.frame(2);

      await safeOldClick(oldApp, "button.repository-status-row", "alpha-core");
      await newApp.clickId("ws-ov-row-0");
      await delay(220);
      await newApp.frame(2);
      assert(
        (await newApp.uiState())?.navigation?.surface === "RepositoryWorkbench",
        "Clicking row in 仓库状态 must navigate to RepositoryWorkbench"
      );
      await safeOldClick(oldApp, 'button.rail-button[aria-label="Workspace 总览"]');
      await newApp.clickId("sidebar-ws-root-open");
      await delay(200);
      await newApp.frame(2);
      checks.push("M7-01/M7-02/M7-03: Overview dynamic metrics, collapsible panels, per-Worktree HEAD commits, and row navigation verified");

      // --- 4. M7-04: Repositories tab rewrite (4 summary cards + 全部仓库 table, NO batch matrix UI!) ---
      await safeOldClick(oldApp, '[role="tab"]', "仓库");
      await clickNewWorkspaceTab(newApp, 1, "repositor");
      await delay(180);
      await newApp.frame(2);

      for (const removedMatrixLabel of ["批量 Fetch", "批量快进 Pull", "全选当前", "勾选待同步项", "全部工作目录"]) {
        const bad = await newApp.find(`label:${JSON.stringify(removedMatrixLabel)}`, { allowError: true });
        assert(
          !bad?.ok || (bad.elements?.length ?? 0) === 0,
          `Removed non-legacy batch matrix item ${removedMatrixLabel} must NOT exist on 仓库 tab`
        );
      }
      const repoRow0 = await newApp.find('id:"ws-repo-row-0"');
      assert(repoRow0?.elements?.length >= 1, "仓库 tab must render 全部仓库 status table rows");
      await savePair("05-dark-1440-repositories-tab");
      checks.push("M7-04: 仓库 tab rewritten to match WorkspaceCollectionPage and batch matrix removed");

      // --- 5. M7-05: Activity tab + count "{cur}/{total} 条" + expandable cleanable filter + "没有匹配的 HEAD 快照" + Esc collapse & focus restore ---
      await safeOldClick(oldApp, '[role="tab"]', "活动");
      await clickNewWorkspaceTab(newApp, 2, "activit");
      await delay(180);
      await newApp.frame(2);
      await savePair("06-dark-1440-activity-tab");

      await safeOldClick(oldApp, ".panel-action", "筛选");
      await newApp.clickId("ws-activity-filter-btn");
      await delay(180);
      await newApp.frame(2);

      const filterInput = await newApp.find(`label:${JSON.stringify("筛选仓库、分支或 Hash")}`);
      assert(
        filterInput?.elements?.length >= 1 && (await newApp.uiState())?.workbench?.activityFilterOpen === true,
        "Clicking 筛选 on Activity tab must expand input with placeholder 筛选仓库、分支或 Hash"
      );

      await setOldReactInput(oldApp, "input.workspace-activity-filter-input", "alpha");
      await newApp.type("alpha");
      await delay(180);
      await newApp.frame(2);
      const filteredCaption = await newApp.find('id:"ws-activity-count-caption"');
      assert(
        String(filteredCaption?.elements?.[0]?.label || "").startsWith("1/2 条"),
        `Expected filtered count 1/2 条, got ${JSON.stringify(filteredCaption?.elements?.[0])}`
      );
      await savePair("07-dark-1440-activity-filtered");

      await setOldReactInput(oldApp, "input.workspace-activity-filter-input", "zzz-no-head-match");
      await newApp.key("ctrl-a");
      await newApp.key("backspace");
      await newApp.type("zzz-no-head-match");
      await delay(180);
      await newApp.frame(2);
      const noMatchSnap = await newApp.find(`label:${JSON.stringify("没有匹配的 HEAD 快照")}`);
      assert(noMatchSnap?.elements?.length >= 1, "Empty activity filter must render 没有匹配的 HEAD 快照");
      await savePair("08-dark-1440-activity-filter-empty");

      await newApp.key("escape");
      await delay(180);
      await newApp.frame(2);
      const stAfterEsc = await newApp.uiState();
      assert(
        stAfterEsc?.workbench?.activityFilterOpen === false &&
          stAfterEsc?.workbench?.activityFilterQuery === "" &&
          stAfterEsc?.workbench?.activityFilterBtnFocused === true,
        `Esc in Activity filter must close filter and restore focus to 筛选 button, got ${JSON.stringify(stAfterEsc?.workbench)}`
      );
      await safeOldClick(oldApp, ".panel-action", "筛选");
      checks.push("M7-05: Activity tab count, filter input 筛选仓库、分支或 Hash, 没有匹配的 HEAD 快照, and Esc focus restore verified");

      // --- 6. Responsive 1060x900 & Light theme pairs + M7-07 Empty scan result ("当前 Workspace 暂无扫描结果") ---
      await safeOldClick(oldApp, '[role="tab"]', "概览");
      await clickNewWorkspaceTab(newApp, 0, "overview");
      await oldApp.setViewportSize(1060, 900);
      await newApp.resize(1060, 900);
      await delay(220);
      await newApp.frame(3);
      await savePair("09-dark-1060-overview-stacked");

      await safeOldClick(oldApp, 'button[aria-label="切换浅色主题"]', null, "left", [1060, 900]);
      await newApp.clickId("rail-toggle-theme");
      await delay(220);
      await newApp.frame(3);
      await savePair("10-light-1060-overview");

      await oldApp.setViewportSize(1440, 900);
      await newApp.resize(1440, 900);
      await delay(220);
      const oldRootCollapsed = await oldApp.cdp.evaluate(
        `Boolean(document.querySelector("#workspace-root-body[hidden]"))`
      );
      if (oldRootCollapsed) {
        await safeOldClick(oldApp, "button.workspace-root-heading");
      }
      await safeOldClick(oldApp, '[role="tab"]', "仓库");
      await clickNewWorkspaceTab(newApp, 1, "repositor");
      await delay(220);
      await newApp.frame(3);
      await savePair("11-light-1440-repositories");

      for (const rName of ["alpha-core", "beta-ui"]) {
        const oldRootLoop = await oldApp.cdp.evaluate(
          `Boolean(document.querySelector("#workspace-root-body[hidden]"))`
        );
        if (oldRootLoop) {
          await safeOldClick(oldApp, "button.workspace-root-heading");
        }
        const oldGrpCollapsedLoop = await oldApp.cdp.evaluate(
          `Boolean(document.querySelector('button.group-header[aria-expanded="false"]'))`
        );
        if (oldGrpCollapsedLoop) {
          await safeOldClick(oldApp, 'button.group-header[aria-expanded="false"]');
        }
        await safeOldClick(oldApp, "button.repository-row", rName, "right");

        const newMatches = await newApp.find(`label:${JSON.stringify(rName)}`);
        const sbElem = (newMatches?.elements || []).find((el) => el.bounds && el.bounds.x < 310) || newMatches?.elements?.[0];
        assert(sbElem?.bounds, `Sidebar row not found in newApp for ${rName}`);
        await newApp.clickXY(sbElem.bounds.x + sbElem.bounds.width / 2, sbElem.bounds.y + sbElem.bounds.height / 2, "right");
        await delay(180);
        await newApp.frame(2);

        await safeOldClick(oldApp, ".workspace-context-menu .menu-item", "移出 Workspace");
        await newApp.clickLabel("移出 Workspace");
        await delay(200);
        await newApp.frame(2);

        await safeOldClick(oldApp, '[role="dialog"] button, [role="alertdialog"] button', "确认移出");
        await newApp.clickId("rm-repo-confirm");
        await delay(260);
        await oldApp.waitUntilIdle();
        await newApp.waitIdle();
      }
      const emptyScanCopy = await newApp.find(`label:${JSON.stringify("当前 Workspace 暂无扫描结果")}`);
      assert(emptyScanCopy?.elements?.length >= 1, "Configured empty workspace must render 当前 Workspace 暂无扫描结果");
      await savePair("12-light-1440-empty-scan-result");
    }
  );

  // --- 7. Corrupted workspaces.json blocking error state (M7-07) ---
  const cfg = resolveModuleConfig(opts);
  const corruptDir = join(cfg.runDir, `corrupt-${Date.now().toString(36)}`);
  await seedUserData(corruptDir, { width: 1440, height: 900, theme: "dark" });
  const wsDir = join(corruptDir, "workspaces");
  await mkdir(wsDir, { recursive: true });
  const catalogPath = join(wsDir, "catalog.json");
  await writeFile(catalogPath, "{ broken_workspace_catalog_json", "utf8");

  await delay(300);
  const corruptPort = cfg.newPort + 4;
  const corruptApp = await GpuiStdinDriver.launch({
    exePath: cfg.exePath,
    userDataDir: corruptDir,
    instanceId: `${cfg.instanceId}-corrupt-${Date.now().toString(36)}`,
    debugPort: corruptPort,
    sizeStr: "1440x900"
  });
  try {
    await corruptApp.frame(3);
    const stCorrupt = await corruptApp.uiState();
    assert(
      Boolean(stCorrupt?.workspace?.workspaceDataBlocked),
      `Expected workspaceDataBlocked populated on corrupted workspaces.json, got ${JSON.stringify(stCorrupt?.workspace)}`
    );
    const blockedTitle = await corruptApp.find(`label:${JSON.stringify("Workspace 数据无法恢复")}`);
    assert(
      blockedTitle?.elements?.length >= 1,
      "Corrupted workspaces.json must render blocking error Workspace 数据无法恢复"
    );
    const mustNotLookEmpty = await corruptApp.find(`label:${JSON.stringify("尚未创建 Workspace")}`, {
      allowError: true
    });
    assert(
      !mustNotLookEmpty?.ok || (mustNotLookEmpty.elements?.length ?? 0) === 0,
      "Corrupted workspace data must NEVER be misrendered as empty Workspace"
    );
    const diskRaw = await readFile(catalogPath, "utf8");
    assert(
      diskRaw === "{ broken_workspace_catalog_json",
      "Corrupted workspaces.json on disk must NOT be overwritten"
    );
    checks.push("M7-07: empty scan result 当前 Workspace 暂无扫描结果 and corrupted config blocking Workspace 数据无法恢复 verified");
  } finally {
    await corruptApp.stop();
    await rm(corruptDir, { recursive: true, force: true, maxRetries: 10, retryDelay: 100 }).catch(() => {});
  }

  const report = {
    module: "7-workspace-overview-repos-activity",
    timestamp: new Date().toISOString(),
    screenshots,
    checks,
    gitChecks: ["per-worktree HEAD commit history read & corrupted workspaces.json preserved untouched"]
  };
  await writeFile(join(cfg.outDir, "parity-report.json"), JSON.stringify(report, null, 2), "utf8");
  console.log(`[m7] ALL PASSED: screenshots=${screenshots.length}, checks=${checks.length}`);
}

main()
  .then(() => process.exit(0))
  .catch((err) => {
    console.error("[m7] FAILED:", err);
    process.exit(1);
  });
