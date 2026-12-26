import { existsSync, mkdirSync } from "node:fs";
import { mkdir, rm, writeFile } from "node:fs/promises";
import { dirname, join } from "node:path";
import {
  assert,
  delay,
  pollUntil,
  runGit,
  withParitySession
} from "../dual-parity-harness.mjs";

process.env.GITNEST_SUPPRESS_BROWSER_OPEN = "1";
process.env.GITNEST_SUPPRESS_EXPLORER_SPAWN = "1";

function parseArgs(argv) {
  const opts = {
    moduleId: 6,
    slug: "6-sidebar-workspace",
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
  assert(pt, `Legacy selector not found: ${selector} (${textFilter ?? "*"})`);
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

async function createMiniGitRepo(repoDir, repoTitle) {
  await rm(repoDir, { recursive: true, force: true });
  await mkdir(repoDir, { recursive: true });
  runGit(repoDir, ["init", "--initial-branch=main"]);
  runGit(repoDir, ["config", "user.name", "GitNest Parity"]);
  runGit(repoDir, ["config", "user.email", "parity@gitnest.local"]);
  await writeFile(join(repoDir, "README.md"), `# ${repoTitle}\n`, "utf8");
  runGit(repoDir, ["add", "."]);
  runGit(repoDir, ["commit", "-m", `chore: init ${repoTitle}`]);
}

async function main() {
  const opts = parseArgs(process.argv.slice(2));
  await withParitySession(opts, async ({ cfg, oldApp, newApp }) => {
    const sessionRoot = dirname(newApp.userDataDir);
    mkdirSync(cfg.outDir, { recursive: true });
    const screenshots = [];
    const checks = [];
    const gitChecks = [];

    const savePair = async (name) => {
      await oldApp.waitUntilIdle().catch(() => {});
      await newApp.frame(3);
      await delay(160);
      const oldPath = join(cfg.outDir, `${name}-old.png`);
      const newPath = join(cfg.outDir, `${name}-new.png`);
      await Promise.all([oldApp.screenshot(oldPath), newApp.screenshot(newPath)]);
      screenshots.push({ name, oldPath, newPath });
      console.log(`[m6] captured pair: ${name}`);
    };

    // --- 1. M6-06 & M6-08: Default single-root group "原/根仓库" + Repo status dots & labels ---
    const stInit = await newApp.uiState();
    assert(
      Array.isArray(stInit?.workspace?.groupNames) &&
        stInit.workspace.groupNames.includes("原/根仓库"),
      `Expected default group name "原/根仓库", got ${JSON.stringify(stInit?.workspace?.groupNames)}`
    );
    const oldGroupText = await oldApp.cdp.evaluate(
      `document.querySelector("button.group-header")?.textContent || ""`
    );
    assert(oldGroupText.includes("原/根仓库"), `Legacy group header expected 原/根仓库, got ${oldGroupText}`);
    const newGroupFind = await newApp.find(`label:${JSON.stringify("原/根仓库")}`);
    assert(newGroupFind?.elements?.length >= 1, "New sidebar must display group header 原/根仓库");
    const newStatusM3 = await newApp.find(`label:${JSON.stringify("M 3")}`);
    assert(newStatusM3?.elements?.length >= 1, "New sidebar must display M 3 status for dirty alpha-core");
    checks.push("M6-06/M6-08: single-root default group fixed to 原/根仓库 and status badge M 3 matches legacy");
    await savePair("01-dark-1440-initial-sidebar");

    // --- 2. M6-01: Top WorkspaceSwitcher menu (heading Workspace, no 修改显示名称, single-ws delete disabled) ---
    await safeOldClick(oldApp, "button.workspace-switcher");
    await newApp.clickId("sidebar-ws-switcher");
    await delay(180);
    await newApp.frame(2);

    const newWsHeading = await newApp.find(`label:${JSON.stringify("Workspace")}`);
    assert(newWsHeading?.elements?.length >= 1, "Top WorkspaceSwitcher menu must show Workspace heading");
    const newWsNewBtn = await newApp.find(`id:${JSON.stringify("ws-act-new")}`);
    assert(newWsNewBtn?.elements?.length >= 1, "Top WorkspaceSwitcher menu must show 新建 Workspace");
    const newWsDelBtn = await newApp.find(`id:${JSON.stringify("ws-act-delete")}`);
    assert(newWsDelBtn?.elements?.length >= 1, "Top WorkspaceSwitcher menu must show 删除当前 Workspace");
    const nonLegacyRenameInSwitcher = await newApp.find(`label:${JSON.stringify("修改显示名称")}`, {
      allowError: true
    });
    assert(
      !nonLegacyRenameInSwitcher?.ok || (nonLegacyRenameInSwitcher.elements?.length ?? 0) === 0,
      "Removed non-legacy item 修改显示名称 must NOT appear in top WorkspaceSwitcher menu"
    );
    await savePair("02-dark-1440-workspace-switcher-menu");

    // Clicking disabled 删除当前 Workspace when only 1 workspace exists must be rejected as disabled
    const delClickRes = await newApp.send(`click id:${JSON.stringify("ws-act-delete")}`, {
      allowError: true
    });
    assert(
      delClickRes?.ok === false && String(delClickRes?.error || "").includes("disabled"),
      `Single workspace must mark ws-act-delete as disabled, got ${JSON.stringify(delClickRes)}`
    );
    await oldApp.pressKey("Escape", 0, "Escape", 27);
    await newApp.key("escape");
    await delay(150);
    checks.push("M6-01: WorkspaceSwitcher menu matches legacy and excludes non-legacy 修改显示名称");

    // --- 3. M6-03: "..." filter menu (变更仓库/全部仓库 + 收起分组/展开分组, no non-legacy items) ---
    await safeOldClick(oldApp, "button.sidebar-repository-menu-trigger");
    await newApp.clickId("sidebar-filter-more-btn");
    await delay(180);
    await newApp.frame(2);

    const nonLegacySyncFilter = await newApp.find(`label:${JSON.stringify("仅看待同步仓库 (↑↓)")}`, {
      allowError: true
    });
    const nonLegacyResetFilter = await newApp.find(`label:${JSON.stringify("重置筛选条件")}`, {
      allowError: true
    });
    assert(
      (!nonLegacySyncFilter?.ok || (nonLegacySyncFilter.elements?.length ?? 0) === 0) &&
        (!nonLegacyResetFilter?.ok || (nonLegacyResetFilter.elements?.length ?? 0) === 0),
      "Removed non-legacy filter menu items must NOT exist"
    );
    await savePair("03-dark-1440-filter-menu");

    // Toggle 变更仓库 ON
    await safeOldClick(oldApp, ".sidebar-repository-menu .menu-item", "变更仓库");
    await newApp.clickId("sb-filter-toggle-changed");
    await delay(200);
    await newApp.frame(2);
    const stChangedOn = await newApp.uiState();
    assert(stChangedOn?.workbench?.sidebarChangedOnly === true, "sidebarChangedOnly must persist true");
    const betaHidden = await newApp.find(`label:${JSON.stringify("beta-ui")}`, { allowError: true });
    assert(
      !betaHidden?.ok || (betaHidden.elements?.length ?? 0) === 0,
      "Clean repo beta-ui must be hidden when 变更仓库 is active"
    );
    await savePair("04-dark-1440-changed-only-active");

    // Collapse all groups & expand all groups, then restore 全部仓库
    await safeOldClick(oldApp, "button.sidebar-repository-menu-trigger");
    await newApp.clickId("sidebar-filter-more-btn");
    await delay(150);
    await newApp.frame(2);
    const allReposLabel = await newApp.find(`label:${JSON.stringify("全部仓库")}`);
    assert(allReposLabel?.elements?.length >= 1, "Filter menu must flip to 全部仓库");
    await safeOldClick(oldApp, ".sidebar-repository-menu .menu-item", "全部仓库");
    await newApp.clickId("sb-filter-toggle-changed");
    await delay(180);
    await newApp.frame(2);
    assert((await newApp.uiState())?.workbench?.sidebarChangedOnly === false, "sidebarChangedOnly reset to false");
    checks.push("M6-03: filter menu toggles 变更仓库/全部仓库 per-workspace and excludes non-legacy items");

    // --- 4. M6-02 & M6-13: Search "筛选仓库…" (Unicode ellipsis), filter empty state, sidebar collapse/expand preservation ---
    const unicodePlaceholder = await newApp.find(`label:${JSON.stringify("筛选仓库…")}`);
    assert(unicodePlaceholder?.elements?.length >= 1, "Search input placeholder must be 筛选仓库… (Unicode ellipsis)");
    const asciiPlaceholder = await newApp.find(`label:${JSON.stringify("筛选仓库...")}`, { allowError: true });
    assert(
      !asciiPlaceholder?.ok || (asciiPlaceholder.elements?.length ?? 0) === 0,
      "ASCII 3-dot 筛选仓库... must not be present"
    );

    await setOldReactInput(oldApp, ".sidebar-search-field input", "no-such-repo-zzz");
    await newApp.clickLabel("筛选仓库…");
    await newApp.key("ctrl-a");
    await newApp.key("backspace");
    await newApp.type("no-such-repo-zzz");
    await delay(200);
    await newApp.frame(2);

    const emptyFilterCopy = await newApp.find(`label:${JSON.stringify("当前筛选条件没有匹配的仓库。")}`);
    assert(emptyFilterCopy?.elements?.length >= 1, "Filter-empty state must render 当前筛选条件没有匹配的仓库。");
    await savePair("05-dark-1440-filter-empty-state");

    // Click 清除筛选 button
    await safeOldClick(oldApp, ".sidebar-empty button", "清除筛选");
    await newApp.clickId("sb-empty-clear-filter");
    await delay(180);
    await newApp.frame(2);
    assert((await newApp.uiState())?.workbench?.sidebarSearch === "", "清除筛选 must clear search query");

    // Verify sidebar collapse & expand preserves search query
    await setOldReactInput(oldApp, ".sidebar-search-field input", "beta");
    await newApp.clickLabel("筛选仓库…");
    await newApp.type("beta");
    await delay(150);
    await safeOldClick(oldApp, 'button[aria-label="折叠仓库目录"]');
    await newApp.clickId("rail-toggle-sidebar");
    await delay(180);
    await safeOldClick(oldApp, 'button[aria-label="展开仓库目录"]');
    await newApp.clickId("rail-toggle-sidebar");
    await delay(180);
    await newApp.frame(2);
    assert(
      (await newApp.uiState())?.workbench?.sidebarSearch === "beta",
      "Collapsing and expanding sidebar must preserve search query"
    );
    await setOldReactInput(oldApp, ".sidebar-search-field input", "");
    await newApp.clickId("sidebar-search-field");
    await newApp.key("ctrl-a");
    await newApp.key("backspace");
    await delay(150);
    checks.push("M6-02/M6-13: Unicode placeholder 筛选仓库…, filter-empty 清除筛选, and collapse/expand state preservation verified");

    // --- 5. M6-04 & M6-07: Footer "添加目录", multi-group drag reorder (no accidental collapse) & right-click "重命名分组" ---
    const oldExtraRoot = join(sessionRoot, "old-extra-services");
    const newExtraRoot = join(sessionRoot, "new-extra-services");
    await Promise.all([
      createMiniGitRepo(join(oldExtraRoot, "gamma-service"), "Gamma Service"),
      createMiniGitRepo(join(newExtraRoot, "gamma-service"), "Gamma Service")
    ]);

    await oldApp.cdp.evaluate(
      `window.gitnest.workspace.addDirectory({ path: ${JSON.stringify(oldExtraRoot)} })`
    );
    await oldApp.waitUntilIdle();

    await writeFile(join(newApp.userDataDir, "next-picked-directory.txt"), newExtraRoot, "utf8");
    await newApp.clickId("sidebar-footer-add-dir");
    await pollUntil(
      "new app added extra root group via 添加目录 button",
      async () => {
        const st = await newApp.uiState();
        return Array.isArray(st?.workspace?.groupNames) && st.workspace.groupNames.length >= 2;
      },
      { timeoutMs: 15_000, intervalMs: 150 }
    );
    await newApp.waitIdle();

    const groupsBeforeDrag = (await newApp.uiState()).workspace.groupNames;
    assert(groupsBeforeDrag.length >= 2, `Expected >=2 groups, got ${JSON.stringify(groupsBeforeDrag)}`);

    // Drag group 0 below group 1 via real mouse drag in newApp
    const grp0El = await newApp.find(`label:${JSON.stringify(groupsBeforeDrag[0])}`);
    const grp1El = await newApp.find(`label:${JSON.stringify(groupsBeforeDrag[1])}`);
    const b0 = grp0El.elements[0].bounds;
    const b1 = grp1El.elements[0].bounds;
    await newApp.drag(
      `${Math.round(b0.x + 60)} ${Math.round(b0.y + b0.height / 2)}`,
      `${Math.round(b1.x + 60)} ${Math.round(b1.y + b1.height - 3)}`
    );
    await delay(220);
    await newApp.frame(3);

    const groupsAfterDrag = (await newApp.uiState()).workspace.groupNames;
    assert(
      groupsAfterDrag[0] === groupsBeforeDrag[1] && groupsAfterDrag[1] === groupsBeforeDrag[0],
      `Expected group drag reorder from ${JSON.stringify(groupsBeforeDrag)} to swap, got ${JSON.stringify(groupsAfterDrag)}`
    );
    // Verify post-drag click suppression did NOT collapse gamma-service!
    const gammaStillVisible = await newApp.find(`label:${JSON.stringify("gamma-service")}`);
    assert(gammaStillVisible?.elements?.length >= 1, "Group drag must suppress accidental click-collapse");

    // Reorder legacy group via HTML5 drag events so visual order matches
    await oldApp.cdp.evaluate(`(() => {
      const hdrs = [...document.querySelectorAll("button.group-header")];
      if (hdrs.length >= 2) {
        const dt = new DataTransfer();
        hdrs[0].dispatchEvent(new DragEvent("dragstart", { bubbles: true, cancelable: true, dataTransfer: dt }));
        const r = hdrs[1].getBoundingClientRect();
        hdrs[1].dispatchEvent(new DragEvent("dragover", { bubbles: true, cancelable: true, clientY: r.bottom - 2, dataTransfer: dt }));
        hdrs[1].dispatchEvent(new DragEvent("drop", { bubbles: true, cancelable: true, clientY: r.bottom - 2, dataTransfer: dt }));
        hdrs[0].dispatchEvent(new DragEvent("dragend", { bubbles: true, cancelable: true, dataTransfer: dt }));
      }
    })()`);
    await delay(160);

    // Right-click first group header -> verify ONLY 重命名分组 (no 上移分组/下移分组) -> rename to 核心服务组
    await safeOldClick(oldApp, "button.group-header", null, "right");
    const topGrpEl = await newApp.find(`label:${JSON.stringify(groupsAfterDrag[0])}`);
    const tb = topGrpEl.elements[0].bounds;
    await newApp.clickXY(tb.x + 50, tb.y + tb.height / 2, "right");
    await delay(200);
    await newApp.frame(2);

    const removedMoveUp = await newApp.find(`label:${JSON.stringify("上移分组")}`, { allowError: true });
    const removedMoveDown = await newApp.find(`label:${JSON.stringify("下移分组")}`, { allowError: true });
    assert(
      (!removedMoveUp?.ok || (removedMoveUp.elements?.length ?? 0) === 0) &&
        (!removedMoveDown?.ok || (removedMoveDown.elements?.length ?? 0) === 0),
      "Removed non-legacy 上移分组/下移分组 must NOT exist in group context menu"
    );

    await safeOldClick(oldApp, ".workspace-context-menu .menu-item", "重命名分组");
    await newApp.clickLabel("重命名分组");
    await delay(180);
    await newApp.frame(2);

    await setOldReactInput(oldApp, '[role="dialog"] input', "核心服务组");
    await safeOldClick(oldApp, '[role="dialog"] button', "保存分组名称");

    await newApp.key("ctrl-a");
    await newApp.key("backspace");
    await newApp.type("核心服务组");
    await delay(120);
    await newApp.clickId("grp-ren-ok");
    await delay(200);
    await newApp.frame(2);

    const renamedGrp = await newApp.find(`label:${JSON.stringify("核心服务组")}`);
    assert(renamedGrp?.elements?.length >= 1, "Group display name must update to 核心服务组");
    await savePair("06-dark-1440-multi-group-reordered-renamed");
    checks.push("M6-04/M6-07: 添加目录, group drag-and-drop reorder without collapse, and 重命名分组 verified");

    // --- 6. M6-05, M6-10 & M6-11: Workspace root context menu, Rename Workspace dialog & TAPD keyword dialog ---
    await safeOldClick(oldApp, "button.workspace-root-heading", null, "right");
    await newApp.clickId("sidebar-ws-root-heading", "right");
    await delay(200);
    await newApp.frame(2);

    for (const itemLabel of ["修改显示名称", "设置 TAPD 关键字", "重新扫描", "打开方式", "删除 Workspace"]) {
      const found = await newApp.find(`label:${JSON.stringify(itemLabel)}`);
      assert(found?.elements?.length >= 1, `Workspace root context menu missing ${itemLabel}`);
    }
    await savePair("07-dark-1440-root-context-menu");

    // Open 修改 Workspace 名称 dialog (M6-10)
    await safeOldClick(oldApp, ".workspace-context-menu .menu-item", "修改显示名称");
    await newApp.clickLabel("修改显示名称");
    await delay(200);
    await newApp.frame(2);
    await savePair("08-dark-1440-rename-workspace-dialog");

    await setOldReactInput(oldApp, '[role="dialog"] input', "GitNest 核心工作区");
    await safeOldClick(oldApp, '[role="dialog"] button', "保存名称");

    await newApp.key("ctrl-a");
    await newApp.key("backspace");
    await newApp.type("GitNest 核心工作区");
    await delay(120);
    await newApp.clickId("ws-ren-ok");
    await delay(220);
    await newApp.frame(2);
    assert(
      (await newApp.uiState())?.workspace?.name === "GitNest 核心工作区",
      "Workspace name must update to GitNest 核心工作区"
    );

    // Open 设置 TAPD 关键字 dialog (M6-11)
    await safeOldClick(oldApp, "button.workspace-root-heading", null, "right");
    await newApp.clickId("sidebar-ws-root-heading", "right");
    await delay(180);
    await safeOldClick(oldApp, ".workspace-context-menu .menu-item", "设置 TAPD 关键字");
    await newApp.clickLabel("设置 TAPD 关键字");
    await delay(180);
    await newApp.frame(2);

    await setOldReactInput(oldApp, '[role="dialog"] input', "--story=889900");
    await safeOldClick(oldApp, '[role="dialog"] button', "保存关键字");

    await newApp.key("ctrl-a");
    await newApp.key("backspace");
    await newApp.type("--story=889900");
    await delay(120);
    await newApp.clickId("tapd-ok");
    await delay(200);
    await newApp.frame(2);
    assert(
      (await newApp.uiState())?.workbench?.tapdKeyword === "--story=889900",
      "Workspace TAPD keyword must persist --story=889900"
    );
    checks.push("M6-05/M6-10/M6-11: Workspace root context menu, 修改 Workspace 名称, and 设置 TAPD 关键字 verified");

    // --- 7. M6-09 & M6-12: Select alpha-core, right-click gamma-service WITHOUT changing selected target, and 移出 Workspace ---
    await safeOldClick(oldApp, "button.repository-row", "alpha-core");
    await newApp.clickLabel("alpha-core");
    await delay(220);
    await newApp.frame(2);
    const selectedBeforeRightClick = JSON.stringify((await newApp.uiState())?.workspace?.selectedTarget);

    await safeOldClick(oldApp, "button.repository-row", "gamma-service", "right");
    await newApp.clickLabel("gamma-service", "right");
    await delay(200);
    await newApp.frame(2);

    const selectedAfterRightClick = JSON.stringify((await newApp.uiState())?.workspace?.selectedTarget);
    assert(
      selectedAfterRightClick === selectedBeforeRightClick,
      "Right-clicking another repository row must NOT change selectedTarget"
    );
    for (const removedItem of [
      "Fetch 更新远程引用",
      "Pull 快进更新 (--ff-only)",
      "Push 推送当前分支",
      "新建关联 Worktree..."
    ]) {
      const bad = await newApp.find(`label:${JSON.stringify(removedItem)}`, { allowError: true });
      assert(
        !bad?.ok || (bad.elements?.length ?? 0) === 0,
        `Removed non-legacy repo context menu item ${removedItem} must NOT exist`
      );
    }

    await safeOldClick(oldApp, ".workspace-context-menu .menu-item", "移出 Workspace");
    await newApp.clickLabel("移出 Workspace");
    await delay(200);
    await newApp.frame(2);
    await savePair("09-dark-1440-remove-repo-dialog");

    await safeOldClick(oldApp, '[role="dialog"] button, [role="alertdialog"] button', "确认移出");
    await newApp.clickId("rm-repo-confirm");
    await delay(260);
    await newApp.waitIdle();
    await oldApp.waitUntilIdle();

    const stAfterRemove = await newApp.uiState();
    assert(
      Array.isArray(stAfterRemove?.workspace?.excludes) && stAfterRemove.workspace.excludes.length >= 1,
      `Expected excludes persisted after 移出 Workspace, got ${JSON.stringify(stAfterRemove?.workspace?.excludes)}`
    );
    // Rescan workspace and verify gamma-service stays excluded while disk repo remains intact!
    await safeOldClick(oldApp, '.sidebar-footer button[aria-label="重新扫描 Workspace"]');
    await newApp.clickId("sidebar-footer-rescan");
    await delay(300);
    await newApp.waitIdle();
    await oldApp.waitUntilIdle();

    const gammaAfterRescan = await newApp.find(`label:${JSON.stringify("gamma-service")}`, { allowError: true });
    assert(
      !gammaAfterRescan?.ok || (gammaAfterRescan.elements?.length ?? 0) === 0,
      "Excluded repository gamma-service must remain excluded after rescan"
    );
    assert(
      existsSync(join(newExtraRoot, "gamma-service", ".git")) &&
        runGit(join(newExtraRoot, "gamma-service"), ["rev-parse", "--abbrev-ref", "HEAD"]) === "main",
      "移出 Workspace must NOT delete disk repository or commits"
    );
    gitChecks.push("gamma-service git repository & HEAD intact on disk after 移出 Workspace + 重新扫描");
    checks.push("M6-09/M6-12: repo right-click preserves selectedTarget, excludes non-legacy Git actions, and persists excludes across rescan");

    // --- 8. Create 2nd Workspace -> empty after repo removed on disk + rescan (M6-13), offline root warning, 1060x900 & light theme + 删除 Workspace？ ---
    const oldEmptyWs = join(sessionRoot, "ws2-temp-old");
    const newEmptyWs = join(sessionRoot, "ws2-temp-new");
    await Promise.all([
      createMiniGitRepo(join(oldEmptyWs, "delta-repo"), "Delta Repo"),
      createMiniGitRepo(join(newEmptyWs, "delta-repo"), "Delta Repo")
    ]);

    const oldCreateRes = await oldApp.cdp.evaluate(
      `(async () => window.gitnest.workspace.create({ name: "ws2-temp", path: ${JSON.stringify(oldEmptyWs)} }))()`
    );
    assert(oldCreateRes?.ok, `Legacy workspace.create failed: ${JSON.stringify(oldCreateRes)}`);
    await oldApp.cdp.send("Page.reload");
    await oldApp.cdp.waitFor("Legacy shell after workspace create", `Boolean(document.querySelector(".app-shell"))`, 15_000);
    await oldApp.setViewportSize(1440, 900);
    await oldApp.waitUntilIdle();

    await writeFile(join(newApp.userDataDir, "next-picked-directory.txt"), newEmptyWs, "utf8");
    await newApp.clickId("sidebar-ws-switcher");
    await delay(180);
    await newApp.frame(2);
    await newApp.clickId("ws-act-new");
    await pollUntil(
      "new app created 2nd workspace",
      async () => {
        const st = await newApp.uiState();
        return st?.workspace?.workspaceCount === 2 && st?.workspace?.repoCount === 1;
      },
      { timeoutMs: 15_000, intervalMs: 150 }
    );
    await newApp.waitIdle();

    // Exclude delta-repo via real UI 移出 Workspace so watchers unbind cleanly and ws2 enters empty workspace state!
    await safeOldClick(oldApp, "button.repository-row", "delta-repo", "right");
    await newApp.clickLabel("delta-repo", "right");
    await delay(180);
    await newApp.frame(2);
    await safeOldClick(oldApp, ".workspace-context-menu .menu-item", "移出 Workspace");
    await newApp.clickLabel("移出 Workspace");
    await delay(180);
    await newApp.frame(2);
    await safeOldClick(oldApp, '[role="dialog"] button, [role="alertdialog"] button', "确认移出");
    await newApp.clickId("rm-repo-confirm");
    await delay(260);
    await newApp.waitIdle();
    await oldApp.waitUntilIdle();

    const emptyWsCopy = await newApp.find(
      `label:${JSON.stringify("Workspace 根目录中尚未发现仓库，可尝试重新扫描。")}`
    );
    assert(
      emptyWsCopy?.elements?.length >= 1,
      "Empty workspace must show Workspace 根目录中尚未发现仓库，可尝试重新扫描。"
    );
    await savePair("10-dark-1440-empty-workspace-state");

    // Delete underlying workspace root folder on disk (now zero repo watchers attached!) & click 重新扫描 Workspace
    await delay(200);
    await rm(oldEmptyWs, { recursive: true, force: true, maxRetries: 25, retryDelay: 150 });
    await rm(newEmptyWs, { recursive: true, force: true, maxRetries: 25, retryDelay: 150 });
    await safeOldClick(oldApp, '.sidebar-footer button[aria-label="重新扫描 Workspace"]');
    await newApp.clickId("sidebar-footer-rescan");
    await delay(300);
    await newApp.waitIdle();
    await oldApp.waitUntilIdle();

    const offlineWarn = await newApp.find(`label:${JSON.stringify("Workspace 根目录不可用")}`);
    assert(offlineWarn?.elements?.length >= 1, "Offline workspace root must show Workspace 根目录不可用");

    // Resize to 1060x900
    await oldApp.setViewportSize(1060, 900);
    await newApp.resize(1060, 900);
    await delay(220);
    await newApp.frame(3);
    await savePair("11-dark-1060-offline-root-warning");

    // Switch to light theme via ActivityRail button
    await safeOldClick(oldApp, 'button[aria-label="切换浅色主题"]', null, "left", [1060, 900]);
    await newApp.clickId("rail-toggle-theme");
    await delay(220);
    await newApp.frame(3);

    // Open 删除 Workspace？ dialog via WorkspaceSwitcher menu at 1060x900 Light theme
    await safeOldClick(oldApp, "button.workspace-switcher", null, "left", [1060, 900]);
    await newApp.clickId("sidebar-ws-switcher");
    await delay(180);
    await newApp.frame(2);
    await safeOldClick(oldApp, ".menu-surface .menu-item", "删除当前 Workspace", "left", [1060, 900]);
    await newApp.clickId("ws-act-delete");
    await delay(220);
    await newApp.frame(2);
    await savePair("12-light-1060-delete-workspace-dialog");

    // Confirm delete 2nd workspace -> switches back to GitNest 核心工作区
    await safeOldClick(oldApp, '[role="dialog"] button, [role="alertdialog"] button', "确认删除", "left", [1060, 900]);
    await newApp.clickId("del-ws-confirm");
    await pollUntil(
      "new app deleted 2nd workspace and restored primary workspace",
      async () => {
        const st = await newApp.uiState();
        return st?.workspace?.workspaceCount === 1 && st?.workspace?.name === "GitNest 核心工作区";
      },
      { timeoutMs: 15_000, intervalMs: 150 }
    );
    await oldApp.waitUntilIdle();
    await newApp.waitIdle();

    await oldApp.setViewportSize(1440, 900);
    await newApp.resize(1440, 900);
    await delay(220);
    await newApp.frame(3);
    await savePair("13-light-1440-restored-workspace");
    checks.push("M6-12/M6-13: empty workspace copy, offline root warning, multi-workspace create/delete, 1060x900 & light theme verified");

    const report = {
      module: "6-sidebar-workspace",
      timestamp: new Date().toISOString(),
      screenshots,
      checks,
      gitChecks
    };
    const reportPath = join(cfg.outDir, "parity-report.json");
    await writeFile(reportPath, JSON.stringify(report, null, 2), "utf8");
    console.log(
      `[m6] ALL PASSED: screenshots=${screenshots.length}, checks=${checks.length}, gitChecks=${gitChecks.length}`
    );
  });
}

main()
  .then(() => process.exit(0))
  .catch((err) => {
    console.error("[m6] FAILED:", err);
    process.exit(1);
  });
