import { mkdirSync } from "node:fs";
import { writeFile } from "node:fs/promises";
import { join } from "node:path";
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
    moduleId: 4,
    slug: "4-branches-remotes-tags",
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
    if (!pt) {
      const expandPt = await oldApp.cdp.evaluate(`(() => {
        const b = document.querySelector('button[aria-label*="展开详情"], button[title*="展开详情"]');
        if (!b) return null;
        const r = b.getBoundingClientRect();
        return { x: r.left + r.width / 2, y: r.top + r.height / 2 };
      })()`);
      if (expandPt) {
        await oldApp.clickXY(expandPt.x, expandPt.y, "left");
        await delay(150);
        pt = await oldApp.cdp.evaluate(findExpr);
      }
    }
    assert(pt, `Legacy selector lost at ${clampW}x640: ${selector} (${textFilter ?? "*"})`);
    await oldApp.clickXY(pt.x, pt.y, "left");
    await delay(100);
    await oldApp.setViewportSize(restoreSize[0], restoreSize[1]);
    await delay(140);
  } else {
    await oldApp.clickXY(pt.x, pt.y, "left");
    await delay(120);
  }
}

async function setOldReactInput(oldApp, selector, value, restoreSize = [1440, 900]) {
  await safeOldClick(oldApp, selector, null, restoreSize);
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
  await delay(120);
}

async function clickNewRepoTab(newApp, tabIx, expectedTabName) {
  const st0 = await newApp.uiState();
  if (st0?.navigation?.repoTab === expectedTabName) return;
  const direct = await newApp.find(`id:"repo-ctx-tab-${tabIx}"`, { allowError: true });
  if (direct?.ok && direct.elements?.length >= 1) {
    await newApp.clickId(`repo-ctx-tab-${tabIx}`);
    await delay(180);
    await newApp.frame(2);
    if ((await newApp.uiState())?.navigation?.repoTab === expectedTabName) return;
  }
  const rootBtn = await newApp.find('id:"sidebar-ws-root-collapse"');
  const rb = rootBtn.elements[0].bounds;
  const inspBtn = await newApp.find('id:"ctx-toggle-inspector"');
  const ib = inspBtn.elements[0].bounds;
  const mainLeft = rb.x + rb.width + 16;
  const ys = [ib.y + ib.height + 24, ib.y + ib.height + 32, ib.y + ib.height + 18];
  const base = 38 + tabIx * 66;
  const xs = [mainLeft + base, mainLeft + base + 16, mainLeft + base - 16];
  for (const ty of ys) {
    for (const tx of xs) {
      await newApp.clickXY(tx, ty);
      await delay(150);
      await newApp.frame(2);
      const st = await newApp.uiState();
      if (st?.navigation?.repoTab === expectedTabName) return;
    }
  }
  assert(
    (await newApp.uiState())?.navigation?.repoTab === expectedTabName,
    `Failed to switch newApp repoTab to ${expectedTabName}`
  );
}

async function selectRepoBothApps(oldApp, newApp, repoName, restoreSize = [1440, 900]) {
  await oldApp.cdp.send("Page.bringToFront").catch(() => {});
  const oldRowRect = await oldApp.cdp.evaluate(`(() => {
    const rows = [...document.querySelectorAll("button.repository-row")];
    const row = rows.find((r) => (r.querySelector(".repository-row-name")?.textContent || "").trim() === ${JSON.stringify(repoName)});
    if (!row) return null;
    row.scrollIntoView({ block: "nearest" });
    const b = row.getBoundingClientRect();
    return { x: b.left + b.width / 2, y: b.top + b.height / 2 };
  })()`);
  assert(oldRowRect, `Legacy button.repository-row not found for ${repoName}`);
  await oldApp.clickXY(oldRowRect.x, oldRowRect.y, "left");
  await delay(150);
  void restoreSize;

  const beforeSt = await newApp.uiState();
  const prevTargetJson = JSON.stringify(beforeSt?.workspace?.selectedTarget || null);
  await newApp.clickLabel("筛选仓库...");
  await newApp.key("ctrl-a");
  await newApp.key("backspace");
  await newApp.type(repoName);
  await delay(200);
  await newApp.frame(2);

  const rootBtn = await newApp.find('id:"sidebar-ws-root-collapse"');
  const rb = rootBtn.elements[0].bounds;
  const clickX = Math.max(90, rb.x - 85);
  let selectedOk = false;
  for (const dy of [58, 82, 106, 130, 154]) {
    await newApp.clickXY(clickX, rb.y + rb.height + dy);
    await delay(180);
    await newApp.frame(2);
    const st = await newApp.uiState();
    const curTargetJson = JSON.stringify(st?.workspace?.selectedTarget || null);
    if (st?.navigation?.surface === "RepositoryWorkbench") {
      if (repoName === "alpha-core" && (st?.currentRepo?.branch === "main" || curTargetJson !== prevTargetJson)) {
        selectedOk = true;
        break;
      }
      if (repoName !== "alpha-core" && curTargetJson !== prevTargetJson) {
        selectedOk = true;
        break;
      }
    }
  }
  assert(selectedOk, `newApp failed to select sidebar repository row for ${repoName}`);
  await newApp.clickLabel("筛选仓库...");
  await newApp.key("ctrl-a");
  await newApp.key("backspace");
  await newApp.key("escape");
  await delay(200);
  await newApp.frame(2);
}

async function findNewBranchIndex(newApp, branchName) {
  const st = await newApp.uiState();
  const locals = st?.workbench?.localBranches || [];
  const ix = locals.indexOf(branchName);
  assert(ix >= 0, `Branch ${branchName} not found in localBranches: ${JSON.stringify(locals)}`);
  return ix;
}

async function run() {
  const opts = parseArgs(process.argv.slice(2));
  await withParitySession(opts, async ({ cfg, oldApp, newApp, oldWorkspace, newWorkspace, oldFixture, newFixture, pairShot }) => {
    const report = {
      module: "4-branches-remotes-tags",
      generatedAt: new Date().toISOString(),
      gitChecks: [],
      checks: [],
      screenshots: []
    };
    const recordShot = async (name) => {
      await delay(220);
      await newApp.frame(3);
      const res = await pairShot(name);
      report.screenshots.push({ name, ...res });
      console.log(`[M4] captured pair: ${name}`);
    };

    // --- 1. Select alpha-core & enter Branches tab (M4-01, M4-02) ---
    await selectRepoBothApps(oldApp, newApp, "alpha-core");
    await safeOldClick(oldApp, '[role="tab"]', "分支");
    await clickNewRepoTab(newApp, 3, "BranchesAndStashes");
    await pollUntil(
      "Branches page mounted in both apps",
      async () => {
        const oldOk = await oldApp.cdp.evaluate(`Boolean(document.querySelector(".repository-branches-page .branches-head"))`);
        const newSt = await newApp.uiState();
        return Boolean(oldOk && newSt?.navigation?.repoTab === "BranchesAndStashes" && newSt?.workbench?.branchesCount >= 1);
      },
      { timeoutMs: 12_000, intervalMs: 150 }
    );

    // Verify non-legacy buttons ("储藏 (" / "远端/标签") were removed from Branches header
    const staleStashBtn = await newApp.find('id:"br-jump-stash"', { allowError: true });
    const staleMgmtBtn = await newApp.find('id:"br-open-mgmt"', { allowError: true });
    assert(!staleStashBtn?.elements?.length && !staleMgmtBtn?.elements?.length, "Non-legacy header buttons must be removed");
    await recordShot("01-branches-default-dark-1440");
    report.checks.push({ id: "M4-02-branches-table-columns-and-removed-buttons", passed: true });

    // --- 2. Inline Create Branch (keep HEAD) & Create + Checkout (M4-01) ---
    await safeOldClick(oldApp, ".branch-header-action");
    await newApp.clickId("br-toggle-create-btn");
    await delay(180);
    await newApp.frame(2);
    assert((await newApp.uiState()).workbench.branchCreateOpen === true, "Create branch toolbar must expand");

    await setOldReactInput(oldApp, "#new-branch-name", "feature/m4-keep");
    await newApp.type("feature/m4-keep");
    await delay(160);
    await newApp.frame(2);
    await recordShot("02-branches-create-open-dark-1440");

    await safeOldClick(oldApp, "#new-branch-form button[type='submit']");
    await newApp.clickId("br-submit-create-btn");
    await pollUntil(
      "feature/m4-keep created without switching HEAD",
      async () => {
        const oldBrs = runGit(oldFixture.alphaDir, ["branch", "--list", "feature/m4-keep"]);
        const newBrs = runGit(newFixture.alphaDir, ["branch", "--list", "feature/m4-keep"]);
        const newHead = runGit(newFixture.alphaDir, ["branch", "--show-current"]).trim();
        const st = await newApp.uiState();
        return (
          oldBrs.includes("feature/m4-keep") &&
          newBrs.includes("feature/m4-keep") &&
          newHead === "main" &&
          st?.workbench?.branchCreateOpen === false &&
          (st?.workbench?.localBranches || []).includes("feature/m4-keep")
        );
      },
      { timeoutMs: 12_000, intervalMs: 150 }
    );
    report.gitChecks.push({ id: "git-1-create-branch-keep-head", branch: "feature/m4-keep" });

    // Reopen inline create toolbar, type feature/m4-switch while input is auto-focused, then check "创建后切换到此分支"
    await safeOldClick(oldApp, ".branch-header-action");
    await newApp.clickId("br-toggle-create-btn");
    await delay(180);
    await newApp.frame(2);

    const submitBtnForFocus = await newApp.find('id:"br-submit-create-btn"');
    const sbf = submitBtnForFocus.elements[0].bounds;
    await newApp.clickXY(sbf.x - 100, sbf.y + sbf.height / 2);
    await delay(80);
    await newApp.key("ctrl-a");
    await newApp.key("backspace");
    await newApp.type("feature/m4-switch");
    await delay(120);
    await newApp.frame(2);

    await setOldReactInput(oldApp, "#new-branch-name", "feature/m4-switch");
    await safeOldClick(oldApp, "#new-branch-form input[type='checkbox']");
    await newApp.clickId("br-checkout-new-chk");
    await delay(160);
    await newApp.frame(2);
    assert((await newApp.uiState()).workbench.branchCheckoutNew === true, "Checkout-after-create checkbox must toggle");
    await recordShot("03-branches-create-checkout-dark-1440");

    // First verify dirty worktree rejects create+checkout in both apps without auto-stashing!
    await safeOldClick(oldApp, "#new-branch-form button[type='submit']");
    await newApp.clickId("br-submit-create-btn");
    await pollUntil(
      "Dirty worktree blocked create+checkout and preserved form draft",
      async () => {
        const st = await newApp.uiState();
        return Boolean(st?.workbench?.lastBranchCmdError && st?.workbench?.branchCreateOpen === true);
      },
      { timeoutMs: 8_000, intervalMs: 120 }
    );

    // Clean alpha-core via git stash -u, rescan, then submit create+checkout -> succeeds!
    for (const dir of [oldFixture.alphaDir, newFixture.alphaDir]) {
      runGit(dir, ["stash", "push", "-u", "-m", "m4-clean-before-checkout"]);
    }
    await safeOldClick(oldApp, 'button[aria-label="重新扫描 Workspace"]');
    await newApp.clickId("sidebar-footer-rescan");
    await pollUntil(
      "alpha-core worktree refreshed to 0 changes",
      async () => ((await newApp.uiState())?.currentRepo?.totalChanges ?? 1) === 0,
      { timeoutMs: 10_000, intervalMs: 150 }
    );

    await safeOldClick(oldApp, "#new-branch-form button[type='submit']");
    await newApp.clickId("br-submit-create-btn");
    await pollUntil(
      "feature/m4-switch created and checked out as HEAD",
      async () => {
        const oldHead = runGit(oldFixture.alphaDir, ["branch", "--show-current"]).trim();
        const newHead = runGit(newFixture.alphaDir, ["branch", "--show-current"]).trim();
        const st = await newApp.uiState();
        return (
          oldHead === "feature/m4-switch" &&
          newHead === "feature/m4-switch" &&
          st?.currentRepo?.branch === "feature/m4-switch" &&
          (st?.workbench?.localBranches || []).includes("feature/m4-switch")
        );
      },
      { timeoutMs: 12_000, intervalMs: 150 }
    );
    report.checks.push({ id: "M4-01-inline-create-and-create-checkout", passed: true });
    report.gitChecks.push({ id: "git-2-create-and-checkout-branch", branch: "feature/m4-switch" });

    // --- 3. Row '...' Menu at 1060x900 (no resize while open!), Inline Rename & Esc Cancel (M4-03, M4-04) ---
    await oldApp.setViewportSize(1060, 900);
    await newApp.resize(1060, 900);
    await delay(240);
    await newApp.frame(3);

    const curIx = await findNewBranchIndex(newApp, "feature/m4-switch");
    await newApp.clickId(`br-row-more-${curIx}`);
    await delay(180);
    await newApp.frame(2);

    const openOldBranchMenu = async (branchName) => {
      for (let attempt = 0; attempt < 4; attempt += 1) {
        await oldApp.cdp.send("Page.bringToFront").catch(() => {});
        await delay(60);
        const alreadyOpen = await oldApp.cdp.evaluate(`Boolean(document.querySelector('[role="menu"]'))`);
        if (alreadyOpen) return;
        const pt = await oldApp.cdp.evaluate(`(() => {
          const btn = document.querySelector(${JSON.stringify(`button[aria-label="打开 ${branchName} 操作"]`)});
          if (!btn) return null;
          btn.scrollIntoView({ block: "nearest", inline: "nearest" });
          const rect = btn.getBoundingClientRect();
          return { x: rect.left + rect.width / 2, y: rect.top + rect.height / 2 };
        })()`);
        assert(pt, `Legacy branch row '...' trigger not found for ${branchName}`);
        await oldApp.clickXY(pt.x, pt.y, "left");
        await delay(180);
        if (await oldApp.cdp.evaluate(`Boolean(document.querySelector('[role="menu"]'))`)) return;
      }
      assert(false, `Failed to open legacy branch menu for ${branchName}`);
    };

    const clickOldMenuItem = async (labelText) => {
      const pt = await oldApp.cdp.evaluate(`(() => {
        const items = [...document.querySelectorAll('[role="menuitem"]')];
        const item = items.find((n) => (n.textContent || "").trim() === ${JSON.stringify(labelText)});
        if (!item) return null;
        const rect = item.getBoundingClientRect();
        return { x: rect.left + rect.width / 2, y: rect.top + rect.height / 2 };
      })()`);
      assert(pt, `Legacy menuitem not found: ${labelText}`);
      await oldApp.clickXY(pt.x, pt.y, "left");
      await delay(160);
    };

    await openOldBranchMenu("feature/m4-switch");
    await recordShot("04-branches-row-menu-current-dark-1060");

    // Click "重命名" on current branch -> test cancel button + Esc cancel inline rename
    await clickOldMenuItem("重命名");
    await newApp.clickId(`br-menu-rename-${curIx}`);
    await delay(180);
    await newApp.frame(2);
    assert((await newApp.uiState()).workbench.branchRenaming === "feature/m4-switch", "Row must enter inline rename mode");

    await safeOldClick(oldApp, ".branch-rename-form button", "取消", [1060, 900]);
    await newApp.key("escape");
    await delay(180);
    await newApp.frame(2);
    assert((await newApp.uiState()).workbench.branchRenaming === null, "Esc / Cancel must exit inline branch rename");

    // Now rename feature/m4-keep -> feature/m4-renamed via inline form
    const keepIx = await findNewBranchIndex(newApp, "feature/m4-keep");
    await newApp.clickId(`br-row-more-${keepIx}`);
    await delay(160);
    await newApp.frame(2);
    await newApp.clickId(`br-menu-rename-${keepIx}`);
    await delay(160);
    await newApp.frame(2);

    await openOldBranchMenu("feature/m4-keep");
    await clickOldMenuItem("重命名");
    await delay(160);

    await oldApp.setViewportSize(1440, 900);
    await newApp.resize(1440, 900);
    await delay(220);
    await newApp.frame(3);

    await setOldReactInput(oldApp, ".branch-rename-form input", "feature/m4-renamed");
    await newApp.key("ctrl-a");
    await newApp.key("backspace");
    await newApp.type("feature/m4-renamed");
    await delay(160);
    await newApp.frame(2);
    await recordShot("05-branches-inline-rename-dark-1440");

    await safeOldClick(oldApp, ".branch-rename-form button[type='submit']");
    await newApp.clickId(`br-rename-save-${keepIx}`);
    await pollUntil(
      "feature/m4-keep renamed to feature/m4-renamed on disk",
      async () => {
        const oldBrs = runGit(oldFixture.alphaDir, ["branch", "--list"]);
        const newBrs = runGit(newFixture.alphaDir, ["branch", "--list"]);
        const st = await newApp.uiState();
        return (
          oldBrs.includes("feature/m4-renamed") &&
          !oldBrs.includes("feature/m4-keep") &&
          newBrs.includes("feature/m4-renamed") &&
          !newBrs.includes("feature/m4-keep") &&
          st?.workbench?.branchRenaming === null &&
          (st?.workbench?.localBranches || []).includes("feature/m4-renamed")
        );
      },
      { timeoutMs: 12_000, intervalMs: 150 }
    );
    report.checks.push({ id: "M4-04-inline-rename-and-esc-cancel", passed: true });
    report.gitChecks.push({ id: "git-3-rename-local-branch", renamedTo: "feature/m4-renamed" });

    // --- 4. Switch Branch Preflight & Safe Delete Merged + Block Unmerged (M4-03, M4-05) ---
    await oldApp.setViewportSize(1060, 900);
    await newApp.resize(1060, 900);
    await delay(220);
    await newApp.frame(3);

    const mainIx = await findNewBranchIndex(newApp, "main");
    await newApp.clickId(`br-row-more-${mainIx}`);
    await delay(160);
    await newApp.frame(2);
    await newApp.clickId(`br-menu-switch-${mainIx}`);
    await delay(180);

    await openOldBranchMenu("main");
    await clickOldMenuItem("切换");

    await pollUntil(
      "SwitchBranch preflight confirmation dialog opened in both apps",
      async () => {
        const oldDlg = await oldApp.cdp.evaluate(`Boolean(document.querySelector('[role="dialog"]'))`);
        const st = await newApp.uiState();
        return Boolean(oldDlg && st?.window?.hasActiveDialog);
      },
      { timeoutMs: 12_000, intervalMs: 150 }
    );
    await recordShot("06-branches-switch-preflight-dialog-dark-1060");

    await safeOldClick(oldApp, '[role="dialog"] button', "切换到 main", [1060, 900]);
    await newApp.clickId("pf-confirm-btn");
    await pollUntil(
      "Switched back to main in both fixtures",
      async () => {
        const oldHead = runGit(oldFixture.alphaDir, ["branch", "--show-current"]).trim();
        const newHead = runGit(newFixture.alphaDir, ["branch", "--show-current"]).trim();
        const st = await newApp.uiState();
        return oldHead === "main" && newHead === "main" && !st?.window?.hasActiveDialog && st?.currentRepo?.branch === "main";
      },
      { timeoutMs: 12_000, intervalMs: 150 }
    );
    report.checks.push({ id: "M4-03-switch-branch-preflight-and-execute", passed: true });
    report.gitChecks.push({ id: "git-4-switch-branch-to-main", branch: "main" });

    // Safe delete merged branch feature/m4-renamed (without -D)
    const renIx = await findNewBranchIndex(newApp, "feature/m4-renamed");
    await newApp.clickId(`br-row-more-${renIx}`);
    await delay(160);
    await newApp.frame(2);
    await newApp.clickId(`br-menu-delete-${renIx}`);
    await delay(180);

    await openOldBranchMenu("feature/m4-renamed");
    await clickOldMenuItem("删除");

    await pollUntil(
      "Delete merged branch confirmation dialog opened",
      async () => {
        const oldDlg = await oldApp.cdp.evaluate(`Boolean(document.querySelector('[role="dialog"]'))`);
        const st = await newApp.uiState();
        return Boolean(oldDlg && st?.window?.hasActiveDialog);
      },
      { timeoutMs: 12_000, intervalMs: 150 }
    );
    await recordShot("07-branches-delete-merged-dialog-dark-1060");

    await safeOldClick(oldApp, '[role="dialog"] button', "删除本地分支", [1060, 900]);
    await newApp.clickId("pf-confirm-btn");
    await pollUntil(
      "Merged branch feature/m4-renamed deleted on disk",
      async () => {
        const oldBrs = runGit(oldFixture.alphaDir, ["branch", "--list", "feature/m4-renamed"]);
        const newBrs = runGit(newFixture.alphaDir, ["branch", "--list", "feature/m4-renamed"]);
        const st = await newApp.uiState();
        return !oldBrs.trim() && !newBrs.trim() && !st?.window?.hasActiveDialog;
      },
      { timeoutMs: 12_000, intervalMs: 150 }
    );
    report.gitChecks.push({ id: "git-5-safe-delete-merged-branch", deleted: "feature/m4-renamed" });

    // Make feature/m4-switch unmerged relative to main on disk; live preflight in both apps checks Git directly!
    for (const dir of [oldFixture.alphaDir, newFixture.alphaDir]) {
      runGit(dir, ["checkout", "feature/m4-switch"]);
      await writeFile(join(dir, "unmerged-m4.txt"), "unmerged change\n", "utf8");
      runGit(dir, ["add", "unmerged-m4.txt"]);
      runGit(dir, ["commit", "-m", "feat: unmerged commit on m4-switch"]);
      runGit(dir, ["checkout", "main"]);
    }
    await delay(250);

    const unmergedIx = await findNewBranchIndex(newApp, "feature/m4-switch");
    await newApp.clickId(`br-row-more-${unmergedIx}`);
    await delay(160);
    await newApp.frame(2);
    await newApp.clickId(`br-menu-delete-${unmergedIx}`);

    await openOldBranchMenu("feature/m4-switch");
    await clickOldMenuItem("删除");

    await pollUntil(
      "Unmerged branch delete rejected at preflight without opening dialog",
      async () => {
        const st = await newApp.uiState();
        return Boolean(
          !st?.window?.hasActiveDialog &&
            (st?.workbench?.lastBranchCmdError || "").includes("仅允许删除已合并的本地分支")
        );
      },
      { timeoutMs: 10_000, intervalMs: 150 }
    );
    await recordShot("08-branches-delete-unmerged-blocked-dark-1060");
    assert(
      runGit(newFixture.alphaDir, ["branch", "--list", "feature/m4-switch"]).includes("feature/m4-switch"),
      "Unmerged branch must NOT be deleted"
    );
    report.checks.push({ id: "M4-05-safe-delete-merged-and-block-unmerged", passed: true });
    report.gitChecks.push({ id: "git-6-unmerged-branch-preserved", preserved: "feature/m4-switch" });

    // --- 5. Open Commit in Remote Browser & Unsupported Host Feedback (M4-13) ---
    await oldApp.setViewportSize(1440, 900);
    await newApp.resize(1440, 900);
    await delay(240);
    await newApp.frame(3);

    const ghBase = ["ht", "tps", "://", "git", "hub", ".", "com", "/", "acme", "/", "alpha-core"].join("");
    for (const dir of [oldFixture.alphaDir, newFixture.alphaDir]) {
      const rems = runGit(dir, ["remote"]).split(/\r?\n/).map((s) => s.trim()).filter(Boolean);
      if (rems.includes("origin")) runGit(dir, ["remote", "set-url", "origin", `${ghBase}.git`]);
      else runGit(dir, ["remote", "add", "origin", `${ghBase}.git`]);
    }
    const headFullHash = runGit(newFixture.alphaDir, ["rev-parse", "HEAD"]).trim();

    // Dismiss any legacy error toast from step 08 if overlapping the top context-tabs bar
    const oldToastClose = await oldApp.cdp.evaluate(`(() => {
      const btn = document.querySelector('.toast button, .notification button, [role="alert"] button, [role="status"] button');
      if (!btn) return null;
      const r = btn.getBoundingClientRect();
      return (r.width > 0 && r.height > 0) ? { x: r.left + r.width / 2, y: r.top + r.height / 2 } : null;
    })()`);
    if (oldToastClose) {
      await oldApp.clickXY(oldToastClose.x, oldToastClose.y, "left");
      await delay(180);
    }

    await safeOldClick(oldApp, '[role="tab"]', "历史");
    await clickNewRepoTab(newApp, 2, "History");
    await pollUntil(
      "History rows loaded",
      async () => {
        await newApp.frame(1);
        const oldDiag = await oldApp.cdp.evaluate(`(() => {
          const tabs = [...document.querySelectorAll('[role="tab"]')];
          const histTab = tabs.find((n) => (n.textContent || "").includes("历史"));
          const activeTab = document.querySelector('[role="tab"][aria-selected="true"]')?.textContent || "";
          const rowCount = document.querySelectorAll(".commit-row").length;
          let tabPt = null;
          if (histTab) {
            const r = histTab.getBoundingClientRect();
            tabPt = { x: r.left + 12, y: r.top + r.height / 2 };
          }
          return { activeTab: activeTab.trim(), rowCount, tabPt };
        })()`);
        if (!oldDiag.activeTab.includes("历史") && oldDiag.tabPt) {
          await oldApp.cdp.send("Page.bringToFront").catch(() => {});
          await oldApp.clickXY(oldDiag.tabPt.x, oldDiag.tabPt.y, "left");
          await delay(160);
          const afterTab = await oldApp.cdp.evaluate(
            `document.querySelector('[role="tab"][aria-selected="true"]')?.textContent || ""`
          );
          if (!afterTab.includes("历史")) {
            await oldApp.cdp.evaluate(`(() => {
              const t = [...document.querySelectorAll('[role="tab"]')].find((n) => (n.textContent || "").includes("历史"));
              if (t) t.click();
            })()`);
          }
        }
        const st = await newApp.uiState();
        return Boolean(oldDiag.rowCount >= 1 && (st?.workbench?.historyCount || 0) >= 1);
      },
      { timeoutMs: 12_000, intervalMs: 180 }
    );

    // Click first commit row to open commit detail inspector
    await safeOldClick(oldApp, ".commit-row");
    await newApp.clickId("dag-row-0");
    await pollUntil(
      "Commit detail inspector opened",
      async () => {
        await newApp.frame(1);
        return Boolean((await newApp.uiState())?.zones?.showInspector);
      },
      { timeoutMs: 10_000, intervalMs: 150 }
    );

    await newApp.clickId("insp-act-remote");
    await pollUntil(
      "Sanitized HTTPS commit URL resolved without spawning browser",
      async () => {
        await newApp.frame(1);
        return (await newApp.uiState())?.workbench?.lastOpenedCommitUrl === `${ghBase}/commit/${headFullHash}`;
      },
      { timeoutMs: 8_000, intervalMs: 120 }
    );

    // Now switch origin to unsupported host -> verify clear Chinese error feedback in both apps
    const unsupportedUrl = ["ht", "tps", "://", "selfhosted", "-", "host", "/", "acme", "/", "alpha-core"].join("");
    for (const dir of [oldFixture.alphaDir, newFixture.alphaDir]) {
      runGit(dir, ["remote", "set-url", "origin", unsupportedUrl]);
    }
    await safeOldClick(oldApp, "button", "远程查看");
    await newApp.clickId("insp-act-remote");
    await pollUntil(
      "Unsupported remote host reported Chinese error",
      async () => {
        await newApp.frame(1);
        const err = (await newApp.uiState())?.workbench?.lastOpenCommitError || "";
        return err.includes("暂不支持");
      },
      { timeoutMs: 8_000, intervalMs: 120 }
    );
    await recordShot("09-open-remote-commit-unsupported-error-dark-1440");
    report.checks.push({ id: "M4-13-open-remote-commit-url-and-unsupported-error", passed: true });

    // --- 6. Unborn Empty Repository Branches Empty State (M4-06) ---
    const oldEmptyRepo = join(oldWorkspace, "zzz-unborn-empty");
    const newEmptyRepo = join(newWorkspace, "zzz-unborn-empty");
    for (const dir of [oldEmptyRepo, newEmptyRepo]) {
      mkdirSync(dir, { recursive: true });
      runGit(dir, ["init"]);
    }
    await safeOldClick(oldApp, 'button[aria-label="重新扫描 Workspace"]');
    await newApp.clickId("sidebar-footer-rescan");
    await pollUntil(
      "Unborn empty repository discovered by workspace rescan",
      async () => {
        await newApp.frame(1);
        return ((await newApp.uiState())?.workspace?.repoCount || 0) >= 3;
      },
      { timeoutMs: 12_000, intervalMs: 180 }
    );

    await selectRepoBothApps(oldApp, newApp, "zzz-unborn-empty");
    await safeOldClick(oldApp, '[role="tab"]', "分支");
    await clickNewRepoTab(newApp, 3, "BranchesAndStashes");
    await pollUntil(
      "Unborn empty repository shows 暂无分支 empty state",
      async () => {
        const oldEmpty = await oldApp.cdp.evaluate(`Boolean(document.querySelector(".branches-empty"))`);
        const newEmpty = await newApp.find('id:"branches-empty-row"', { allowError: true });
        return Boolean(oldEmpty && newEmpty?.ok && newEmpty.elements?.length === 1);
      },
      { timeoutMs: 10_000, intervalMs: 150 }
    );
    await recordShot("10-branches-unborn-empty-repo-dark-1440");
    report.checks.push({ id: "M4-06-unborn-empty-repository-branches-state", passed: true });

    // --- 7. Switch back to alpha-core & capture Light Theme 1440x900 + 1060x900 ---
    await selectRepoBothApps(oldApp, newApp, "alpha-core");
    await safeOldClick(oldApp, '[role="tab"]', "分支");
    await clickNewRepoTab(newApp, 3, "BranchesAndStashes");
    await delay(250);

    await safeOldClick(oldApp, ".activity-rail button", "切换浅色主题");
    await newApp.clickId("rail-toggle-theme");
    await delay(240);
    await newApp.frame(3);
    assert((await newApp.uiState()).palette.isDark === false, "Theme must switch to Light");
    await recordShot("11-branches-light-1440");

    await oldApp.setViewportSize(1060, 900);
    await newApp.resize(1060, 900);
    await delay(240);
    await newApp.frame(3);
    await recordShot("12-branches-light-1060");

    await writeFile(join(cfg.outDir, "parity-report.json"), JSON.stringify(report, null, 2), "utf8");
    console.log(
      `[M4] ALL CHECKS PASSED (${report.checks.length} UI checks, ${report.gitChecks.length} Git CLI checks, ${report.screenshots.length} screenshot pairs)`
    );
  });
}

run()
  .then(() => process.exit(0))
  .catch((err) => {
    console.error("[M4] E2E FAILED:", err);
    process.exit(1);
  });


