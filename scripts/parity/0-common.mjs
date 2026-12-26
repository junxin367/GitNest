import { writeFile } from "node:fs/promises";
import { join } from "node:path";
import {
  assert,
  delay,
  withParitySession
} from "../dual-parity-harness.mjs";

function parseArgs(argv) {
  const opts = {
    moduleId: 0,
    slug: "0-common",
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

async function queryLegacyShellMetrics(oldApp) {
  return oldApp.cdp.evaluate(`(() => {
    const rectOf = (sel) => {
      const el = document.querySelector(sel);
      if (!el) return null;
      const cs = getComputedStyle(el);
      if (cs.display === "none" || cs.visibility === "hidden") return null;
      const r = el.getBoundingClientRect();
      if (r.width <= 0 || r.height <= 0) return null;
      return {
        x: Math.round(r.left),
        y: Math.round(r.top),
        width: Math.round(r.width),
        height: Math.round(r.height),
        bg: cs.backgroundColor,
        color: cs.color
      };
    };
    const railButtons = [...document.querySelectorAll(".activity-rail button")].map((b) => ({
      label: b.getAttribute("aria-label") || b.getAttribute("title") || (b.textContent || "").trim(),
      title: b.getAttribute("title"),
      disabled: b.disabled,
      active: b.classList.contains("active") || b.getAttribute("aria-current") === "page",
      width: Math.round(b.getBoundingClientRect().width),
      height: Math.round(b.getBoundingClientRect().height),
      y: Math.round(b.getBoundingClientRect().top)
    }));
    const statusItems = [...document.querySelectorAll(".status-bar > *")]
      .filter((el) => getComputedStyle(el).display !== "none" && el.getBoundingClientRect().width > 0)
      .map((el) => (el.textContent || "").trim())
      .filter(Boolean);
    const frame = document.querySelector(".workspace-frame");
    const sidebarHidden = frame
      ? frame.classList.contains("sidebar-collapsed") || frame.classList.contains("full-page-view")
      : false;
    return {
      themeAttr: document.documentElement.dataset.theme || "dark",
      titlebar: rectOf(".titlebar"),
      buildPill: rectOf(".build-pill"),
      searchTrigger: rectOf(".titlebar-search"),
      rail: rectOf(".activity-rail"),
      sidebar: sidebarHidden ? null : rectOf(".workspace-sidebar"),
      statusBar: rectOf(".status-bar"),
      railButtons,
      statusItems,
      modalOpen: Boolean(document.querySelector('[role="dialog"]'))
    };
  })()`);
}

async function run() {
  const opts = parseArgs(process.argv.slice(2));
  const report = {
    module: "0-common",
    exePath: null,
    checks: [],
    screenshots: []
  };

  await withParitySession(opts, async ({ cfg, oldApp, newApp, pairShot }) => {
    report.exePath = cfg.exePath;

    const recordShot = async (name) => {
      await oldApp.waitUntilIdle();
      await newApp.waitIdle();
      await delay(180);
      await newApp.frame(3);
      const pair = await pairShot(name);
      report.screenshots.push({ name, ...pair });
      console.log(`[0-common] captured pair: old-${name}.png & new-${name}.png`);
    };

    // --- 1. 1440x900 Dark 初始主壳层核对 (M0-01, M0-09..M0-15, M0-18..M0-22, M0-26, M0-27) ---
    await oldApp.clickSelector(".activity-rail button", "Workspace 总览");
    await newApp.clickId("rail-nav-workspace");
    await delay(200);
    await newApp.frame(2);

    const oldM1440 = await queryLegacyShellMetrics(oldApp);
    const newUi1440 = await newApp.uiState();
    const newTitlebar = await newApp.find('id:"app-titlebar"');
    const newPill = await newApp.find('id:"titlebar-build-pill"', { allowError: true });
    const newSearch = await newApp.find('id:"titlebar-global-search"');
    const newRail = await newApp.find('id:"activity-rail"');
    const newStatus = await newApp.find('id:"app-status-bar"');
    const newRailWs = await newApp.find('id:"rail-nav-workspace"');
    const newRailOps = await newApp.find('id:"rail-nav-operations"');
    const newCodeAnalysis = await newApp.find('label:"代码分析"', { allowError: true });

    assert(oldM1440.titlebar && oldM1440.titlebar.height === 35, `Old titlebar height expected 35, got ${oldM1440.titlebar?.height}`);
    const newTitlebarOuterH = Math.round(newRail.elements[0].bounds.y);
    assert(
      newTitlebarOuterH === 35 && Math.round(newTitlebar.elements[0].bounds.height) === 34,
      `New titlebar outer/inner height expected 35/34 (1px border), got ${newTitlebarOuterH}/${newTitlebar.elements[0].bounds.height}`
    );
    assert(Boolean(oldM1440.buildPill) && newPill.ok && newPill.elements.length === 1, "Both apps must show build version pill at 1440px");
    assert(oldM1440.rail.width === 52 && Math.round(newRail.elements[0].bounds.width) === 52, `Both rails must be 52px at 1440px (old=${oldM1440.rail.width}, new=${newRail.elements[0].bounds.width})`);
    assert(Math.round(newRailWs.elements[0].bounds.width) === 35 && Math.round(newRailWs.elements[0].bounds.height) === 35, "New rail icon buttons must be 35x35");
    assert(newRailWs.elements[0].bounds.y < newRailOps.elements[0].bounds.y, "Workspace 总览 must sit above 操作中心");
    assert(!newCodeAnalysis.ok || newCodeAnalysis.elements.length === 0, "代码分析 button must not exist");
    assert(oldM1440.statusBar.height === 24 && Math.round(newStatus.elements[0].bounds.height) === 24, "Status bar height must be 24px");
    assert(Math.round(newSearch.elements[0].bounds.width) === oldM1440.searchTrigger.width, `Search trigger width mismatch at 1440: old=${oldM1440.searchTrigger.width}, new=${newSearch.elements[0].bounds.width}`);
    assert(newUi1440.palette.isDark === true, "New app must start in dark theme");

    report.checks.push({
      id: "shell-geometry-dark-1440",
      oldTitlebarH: oldM1440.titlebar.height,
      newTitlebarH: Math.round(newTitlebar.elements[0].bounds.height),
      oldRailW: oldM1440.rail.width,
      newRailW: Math.round(newRail.elements[0].bounds.width),
      oldSearchW: oldM1440.searchTrigger.width,
      newSearchW: Math.round(newSearch.elements[0].bounds.width),
      statusBarH: Math.round(newStatus.elements[0].bounds.height)
    });
    await recordShot("01-shell-dark-1440");

    // --- 2. 标题栏“文件”菜单真实点击对比 (M0-03, M0-04 + 已移除多余 3 项验证) ---
    await oldApp.clickSelector(".titlebar-menu button", "文件");
    await newApp.clickId("titlebar-menu-file");
    await delay(160);
    await newApp.frame(2);

    const oldFileItems = await oldApp.cdp.evaluate(`
      [...document.querySelectorAll('[role="menu"] [role="menuitem"]')].map((n) => (n.textContent || "").trim())
    `);
    const newCreateWsItem = await newApp.find('label:"新建 Workspace"');
    const newExtraAddDir = await newApp.find('label:"添加目录到当前 Workspace"', { allowError: true });
    const newExtraClone = await newApp.find('label:"克隆 / 初始化新仓库..."', { allowError: true });
    assert(
      oldFileItems.length === 1 && oldFileItems[0].includes("新建 Workspace"),
      `Expected single legacy 文件 item 新建 Workspace, got ${JSON.stringify(oldFileItems)}`
    );
    assert(newCreateWsItem.ok && newCreateWsItem.elements.length >= 1, "New 文件 menu must show 新建 Workspace");
    assert((newExtraAddDir.elements || []).length === 0 && (newExtraClone.elements || []).length === 0, "Removed new-only 文件 menu items must be absent");

    await recordShot("02-file-menu-dark-1440");
    await oldApp.pressKey("Escape", 0, "Escape", 27);
    await newApp.key("escape");
    await delay(140);
    await newApp.frame(2);

    // --- 3. 标题栏“帮助”菜单真实点击对比 (M0-05..M0-08) ---
    await oldApp.clickSelector(".titlebar-menu button", "帮助");
    await newApp.clickId("titlebar-menu-help");
    await delay(160);
    await newApp.frame(2);

    const oldHelpItems = await oldApp.cdp.evaluate(`
      [...document.querySelectorAll('[role="menu"] [role="menuitem"]')].map((n) => (n.textContent || "").trim())
    `);
    const newHelpPalette = await newApp.find('label:"快捷键与命令面板"');
    const newHelpFeedback = await newApp.find('label:"反馈问题"');
    const newHelpVersion = await newApp.find('label:"版本 v0.0.3"');
    assert(oldHelpItems.length === 3, `Expected 3 legacy 帮助 items, got ${JSON.stringify(oldHelpItems)}`);
    assert(
      newHelpPalette.ok && newHelpFeedback.ok && newHelpVersion.ok,
      "New 帮助 menu must expose 快捷键与命令面板, 反馈问题, 版本 v0.0.3"
    );

    await recordShot("03-help-menu-dark-1440");
    await oldApp.pressKey("Escape", 0, "Escape", 27);
    await newApp.key("escape");
    await delay(140);
    await newApp.frame(2);

    // --- 4. 无输入框聚焦时 Ctrl+K 打开全局搜索、已移除快捷键 Ctrl+B 验证、遮罩点击关闭弹窗 (M0-09, M0-17, M0-23, M0-24, M0-32) ---
    await oldApp.cdp.evaluate(`if (document.activeElement && document.activeElement.blur) document.activeElement.blur(); true;`);
    await newApp.key("ctrl-b");
    await newApp.frame(2);
    const afterCtrlB = await newApp.uiState();
    assert(afterCtrlB.zones.showSidebar === true, "Removed shortcut Ctrl+B must NOT collapse sidebar");

    await oldApp.pressKey("k", 2, "KeyK", 75);
    await newApp.key("ctrl-k");
    await delay(180);
    await newApp.frame(3);

    const oldAfterCtrlK = await queryLegacyShellMetrics(oldApp);
    const newAfterCtrlK = await newApp.uiState();
    assert(oldAfterCtrlK.modalOpen === true, "Legacy Ctrl+K without input focus must open Global Search");
    assert(newAfterCtrlK.window.hasActiveDialog === true, "New Ctrl+K without input focus must open Global Search");

    await recordShot("04-global-search-ctrlk-dark-1440");

    // 点击遮罩空白区域 (x=24, y=240) 验证通用模态框遮罩点击关闭 (overlay_closable(true), M0-32)
    await oldApp.clickXY(24, 240);
    await newApp.clickXY(24, 240);
    await delay(180);
    await newApp.frame(3);

    const oldAfterBackdrop = await queryLegacyShellMetrics(oldApp);
    const newAfterBackdrop = await newApp.uiState();
    assert(oldAfterBackdrop.modalOpen === false, "Legacy backdrop click must close dialog");
    assert(newAfterBackdrop.window.hasActiveDialog === false, "New backdrop click must close dialog");
    report.checks.push({ id: "ctrl-k-and-backdrop-dismiss", passed: true });

    // --- 5. 侧栏折叠/展开与全页视图（操作中心、设置）自动隐藏侧栏并禁用开关 (M0-14..M0-16, M0-20) ---
    await oldApp.clickSelector(".activity-rail button", "折叠仓库目录");
    await newApp.clickId("rail-toggle-sidebar");
    await delay(160);
    await newApp.frame(2);
    assert((await queryLegacyShellMetrics(oldApp)).sidebar === null, "Legacy sidebar must hide after collapse");
    assert((await newApp.uiState()).zones.showSidebar === false, "New sidebar must hide after collapse");

    await oldApp.clickSelector(".activity-rail button", "展开仓库目录");
    await newApp.clickId("rail-toggle-sidebar");
    await delay(160);
    await newApp.frame(2);
    assert((await queryLegacyShellMetrics(oldApp)).sidebar !== null, "Legacy sidebar must show after expand");
    assert((await newApp.uiState()).zones.showSidebar === true, "New sidebar must show after expand");

    await oldApp.clickSelector(".activity-rail button", "操作中心");
    await newApp.clickId("rail-nav-operations");
    await delay(180);
    await newApp.frame(2);

    const oldOpsM = await queryLegacyShellMetrics(oldApp);
    const newOpsToggle = await newApp.find('id:"rail-toggle-sidebar"');
    assert(oldOpsM.sidebar === null && oldOpsM.railButtons[0].disabled === true, "Legacy Operations full-page disables sidebar toggle");
    assert(newOpsToggle.elements[0].disabled === true, "New Operations full-page must disable rail-toggle-sidebar");

    await recordShot("05-operations-fullpage-dark-1440");

    await oldApp.clickSelector(".activity-rail button", "设置");
    await newApp.clickId("rail-nav-settings");
    await delay(180);
    await newApp.frame(2);
    const newSettingsToggle = await newApp.find('id:"rail-toggle-sidebar"');
    assert(newSettingsToggle.elements[0].disabled === true, "New Settings full-page must disable rail-toggle-sidebar");

    await oldApp.clickSelector(".activity-rail button", "Workspace 总览");
    await newApp.clickId("rail-nav-workspace");
    await delay(180);
    await newApp.frame(2);

    // --- 6. 跨仓库切换保留当前单仓页签 (M0-25)：通过真实交互进入 alpha-core 变更页签，再切换到 beta-ui ---
    await oldApp.clickSelector(".workspace-sidebar button", "alpha-core");
    await delay(180);
    await oldApp.clickSelector('[role="tab"]', "变更");
    await delay(180);
    await oldApp.clickSelector(".workspace-sidebar button", "beta-ui");

    // 新版通过真实 Ctrl+K -> 输入过滤 -> 真实鼠标点击首条匹配结果进入 alpha-core 变更页签，再切换到 beta-ui
    const clickFirstGlobalSearchResult = async (queryText) => {
      await newApp.key("ctrl-k");
      for (let i = 0; i < 50; i += 1) {
        const st = await newApp.uiState();
        if (st?.workbench?.globalSearchOpen && st?.workbench?.globalSearchLoaded) break;
        await delay(100);
      }
      await newApp.type(queryText);
      await delay(160);
      await newApp.frame(3);
      await newApp.clickId("global-search-result-0");
      await delay(220);
      await newApp.frame(3);
    };
    await clickFirstGlobalSearchResult("untracked-note");
    await clickFirstGlobalSearchResult("beta-ui");

    const oldActiveRepoTab = await oldApp.cdp.evaluate(`
      (document.querySelector('[role="tab"][aria-selected="true"]')?.textContent || "").trim()
    `);
    const newAfterSwitch = await newApp.uiState();
    assert(oldActiveRepoTab.includes("变更"), `Legacy expected 变更 tab preserved, got ${oldActiveRepoTab}`);
    assert(
      String(newAfterSwitch.navigation.repoTab).toLowerCase().includes("changes"),
      `New expected Changes tab preserved across target switch, got ${newAfterSwitch.navigation.repoTab}`
    );
    report.checks.push({ id: "repo-tab-preserved-across-target-switch", passed: true });

    // 返回 Workspace 总览以进行 4 组合 (1440/1060 × dark/light) 对照采样
    await oldApp.clickSelector(".activity-rail button", "Workspace 总览");
    await newApp.clickId("rail-nav-workspace");
    await delay(180);
    await newApp.frame(2);

    // --- 7. 1060x900 Dark 响应式断点对比 (M0-01, M0-09, M0-13, M0-21, M0-22) ---
    await oldApp.setViewportSize(1060, 900);
    await newApp.resize(1060, 900);
    await delay(220);
    await newApp.frame(3);

    const oldM1060 = await queryLegacyShellMetrics(oldApp);
    const newRail1060 = await newApp.find('id:"activity-rail"');
    const newPill1060 = await newApp.find('id:"titlebar-build-pill"', { allowError: true });
    const newSearch1060 = await newApp.find('id:"titlebar-global-search"');
    const newStatusReady1060 = await newApp.find('id:"status-bar-ready"', { allowError: true });
    const newStatusVer1060 = await newApp.find('id:"status-bar-version"', { allowError: true });

    assert(oldM1060.rail.width === 48 && Math.round(newRail1060.elements[0].bounds.width) === 48, `Rail width at 1060px must be 48px (old=${oldM1060.rail.width}, new=${newRail1060.elements[0].bounds.width})`);
    assert(oldM1060.buildPill === null && (newPill1060.elements || []).length === 0, "Build pill must hide at 1060px (<=1140px)");
    assert(Math.round(newSearch1060.elements[0].bounds.width) === oldM1060.searchTrigger.width, `Search trigger width mismatch at 1060px (old=${oldM1060.searchTrigger.width}, new=${newSearch1060.elements[0].bounds.width})`);
    assert((newStatusReady1060.elements || []).length === 0 && (newStatusVer1060.elements || []).length === 0, "Status bar first & last items must hide at 1060px (<=1240px)");

    report.checks.push({
      id: "responsive-shell-dark-1060",
      railW: Math.round(newRail1060.elements[0].bounds.width),
      searchW: Math.round(newSearch1060.elements[0].bounds.width),
      oldStatusItems: oldM1060.statusItems
    });
    await recordShot("06-shell-dark-1060");

    // --- 8. 1060x900 Light 主题真实点击切换对比 (M0-19, M0-26, M0-27) ---
    await oldApp.clickSelector(".activity-rail button", "切换浅色主题");
    await newApp.clickId("rail-toggle-theme");
    await delay(220);
    await newApp.frame(3);

    const oldLight1060 = await queryLegacyShellMetrics(oldApp);
    const newLight1060 = await newApp.uiState();
    assert(oldLight1060.themeAttr === "light", `Legacy theme expected light, got ${oldLight1060.themeAttr}`);
    assert(newLight1060.palette.isDark === false, "New palette must switch to light");
    await recordShot("07-shell-light-1060");

    // --- 9. 1440x900 Light 主壳层对比 ---
    await oldApp.setViewportSize(1440, 900);
    await newApp.resize(1440, 900);
    await delay(220);
    await newApp.frame(3);
    await recordShot("08-shell-light-1440");

    // --- 10. 窗口关闭按钮悬停 #c42b1c 红色高亮采样 (M0-12) ---
    await oldApp.cdp.send("Input.dispatchMouseEvent", {
      type: "mouseMoved",
      x: 1422,
      y: 17,
      button: "none"
    });
    await newApp.moveXY(1422, 17);
    await delay(140);
    await newApp.frame(3);
    await recordShot("09-close-hover-light-1440");
    await newApp.moveXY(720, 450);

    const summaryPath = join(cfg.outDir, "0-common-report.json");
    await writeFile(summaryPath, JSON.stringify(report, null, 2), "utf8");
    console.log(`[0-common] ALL LIVE DUAL-APP CHECKS PASSED! Report saved to ${summaryPath}`);
  });
}

run()
  .then(() => process.exit(0))
  .catch((err) => {
    console.error("[0-common] FAILED:", err);
    process.exit(1);
  });
