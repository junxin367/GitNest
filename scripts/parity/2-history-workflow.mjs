import { writeFileSync } from "node:fs";
import { writeFile } from "node:fs/promises";
import { join } from "node:path";
import { execFileSync } from "node:child_process";
import {
  assert,
  delay,
  pollUntil,
  runGit,
  withParitySession
} from "../dual-parity-harness.mjs";

function parseArgs(argv) {
  const opts = {
    moduleId: 2,
    slug: "2-history-workflow",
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

async function clickNewRepoTab(newApp, tabIx, expectedTabName) {
  const st0 = await newApp.uiState();
  if (st0?.navigation?.repoTab === expectedTabName) return;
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
      await delay(140);
      await newApp.frame(2);
      const st = await newApp.uiState();
      if (st?.navigation?.repoTab === expectedTabName) return;
    }
  }
  const finalSt = await newApp.uiState();
  assert(
    finalSt?.navigation?.repoTab === expectedTabName,
    `Failed to switch new app repoTab to ${expectedTabName}, got ${finalSt?.navigation?.repoTab}`
  );
}

async function openRepoHistoryTab(oldApp, newApp, repoName = "alpha-core") {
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
      if (repoName === "alpha-core" && st?.currentRepo?.branch === "main") {
        selectedOk = true;
        break;
      }
      if (repoName !== "alpha-core" && curTargetJson !== prevTargetJson) {
        selectedOk = true;
        break;
      }
    }
  }
  assert(selectedOk, `New app failed to select sidebar repository row for ${repoName}`);

  await newApp.clickLabel("筛选仓库...");
  await newApp.key("ctrl-a");
  await newApp.key("backspace");
  await newApp.key("escape");
  await delay(220);
  await oldApp.waitUntilIdle();
  await newApp.waitIdle();

  await oldApp.clickSelector("[role='tab']", "历史");
  await pollUntil(
    "Legacy .history-layout mounted",
    async () =>
      oldApp.cdp.evaluate(
        `Boolean(document.querySelector(".history-layout:not(.repository-history-skeleton) .commit-row"))`
      ),
    { timeoutMs: 15_000, intervalMs: 120 }
  );

  await clickNewRepoTab(newApp, 2, "History");
  await pollUntil(
    "New app history rows loaded",
    async () => {
      const st = await newApp.uiState();
      return (st?.workbench?.historyCount || 0) >= 4;
    },
    { timeoutMs: 15_000, intervalMs: 150 }
  );
  await delay(260);
  await oldApp.waitUntilIdle();
  await newApp.waitIdle();
  await newApp.frame(3);
}

function triggerCherryPickConflict(repoDir) {
  runGit(repoDir, ["stash", "push", "-u", "-m", "temp-before-conflict"]);
  const baseHash = runGit(repoDir, ["rev-parse", "HEAD~2"]);
  runGit(repoDir, ["checkout", "-b", "conflict-source", baseHash]);
  writeFileSync(join(repoDir, "README.md"), "# Alpha Core\nCONFLICTING BRANCH LINE\n", "utf8");
  runGit(repoDir, ["add", "README.md"]);
  runGit(repoDir, ["commit", "-m", "feat: conflicting readme change"]);
  const conflictCommit = runGit(repoDir, ["rev-parse", "HEAD"]);
  runGit(repoDir, ["checkout", "main"]);
  try {
    execFileSync("git", ["cherry-pick", conflictCommit], {
      cwd: repoDir,
      stdio: "pipe",
      windowsHide: true
    });
  } catch {
    // Expected non-zero exit due to merge conflict leaving CHERRY_PICK_HEAD
  }
}

async function run() {
  const opts = parseArgs(process.argv.slice(2));
  const report = {
    module: "2-history-workflow",
    exePath: null,
    checks: [],
    screenshots: []
  };

  await withParitySession(opts, async ({ cfg, oldApp, newApp, oldFixture, newFixture, pairShot }) => {
    report.exePath = cfg.exePath;

    const recordShot = async (name) => {
      await oldApp.waitUntilIdle();
      await newApp.waitIdle();
      await delay(200);
      await newApp.frame(3);
      const pair = await pairShot(name);
      report.screenshots.push({ name, ...pair });
      console.log(`[2-history-workflow] captured pair: old-${name}.png & new-${name}.png`);
    };

    // --- 1. 默认历史页（当前分支 main 范围、32px DAG、无多余“加载更多提交”按钮，M2-04..M2-07, M2-24） ---
    await openRepoHistoryTab(oldApp, newApp, "alpha-core");

    const newOpsBtn = await newApp.find('id:"hist-commit-ops"');
    const newRefBtn = await newApp.find('id:"hist-ref-dropdown"');
    const newFilterBtn = await newApp.find('id:"hist-filter-toggle"');
    const newScrollStatus = await newApp.find('id:"history-scroll-status"');
    const newRemovedLoadMore = await newApp.find('id:"hist-load-more"', { allowError: true });
    assert(newOpsBtn.ok && newRefBtn.ok && newFilterBtn.ok, "History header buttons must exist");
    assert(newScrollStatus.ok && newScrollStatus.elements.length === 1, "History scroll status footer must exist");
    assert((newRemovedLoadMore.elements || []).length === 0, "Removed 加载更多提交 button must not exist");
    report.checks.push({ id: "01-default-history-loaded", pageSize: 300 });
    await recordShot("01-history-default-dark-1440");

    // --- 2. 引用范围多选选择器 + Show All 独立 stash 轨道 (M2-01, M2-02, M2-05) ---
    await oldApp.clickSelector("button.history-ref-trigger");
    await newApp.clickId("hist-ref-dropdown");
    await delay(220);
    await newApp.frame(3);

    const newPicker = await newApp.find('id:"history-ref-picker-popover"');
    assert(newPicker.ok && newPicker.elements.length === 1, "History multi-ref picker popover must open");

    // 多选追加 feature/ui-polish -> 已选 2 个分支
    await oldApp.clickSelector(".history-ref-menu [role='menuitemcheckbox']", "feature/ui-polish");
    await newApp.clickId("hist-ref-opt-refs/heads/feature/ui-polish");
    await delay(280);
    await oldApp.waitUntilIdle();
    await newApp.waitIdle();
    await newApp.frame(3);

    const newMultiLabel = await newApp.find('label:"已选 2 个分支"');
    assert(newMultiLabel.ok && newMultiLabel.elements.length >= 1, "Multi-select must display 已选 2 个分支");
    await recordShot("02-ref-picker-multiselect-dark-1440");

    // 切换到 Show All（显示全部分支、标签与 stash@{0}）
    await oldApp.clickSelector(".history-ref-menu [role='menuitemradio']", "Show All");
    await newApp.clickId("hist-ref-opt-show-all");
    await delay(320);
    await oldApp.waitUntilIdle();
    await newApp.waitIdle();
    await newApp.frame(3);

    const newShowAllUi = await newApp.uiState();
    assert((newShowAllUi.workbench.historyCount || 0) >= 5, `Show All must include stash commit, got ${newShowAllUi.workbench.historyCount}`);
    await recordShot("03-show-all-with-stash-dark-1440");

    // --- 3. 筛选栏搜索无匹配空态（无多余“清除筛选条件”按钮）与 Esc 收起 (M2-03, M2-24) ---
    await oldApp.clickSelector(".history-filter-controls button");
    await newApp.clickId("hist-filter-toggle");
    await delay(180);
    await newApp.frame(2);

    await oldApp.clickSelector("input[aria-label='筛选提交历史']");
    await oldApp.insertText("nonexistent-commit-xyz-999");
    await oldApp.clickSelector(".history-search-actions button[type='submit']");

    await newApp.type("nonexistent-commit-xyz-999");
    await newApp.clickId("hist-filter-submit");
    await delay(350);
    await oldApp.waitUntilIdle();
    await newApp.waitIdle();
    await newApp.frame(3);

    const newEmptyNoMatch = await newApp.find('id:"history-empty-no-match"');
    const newRemovedEmptyClear = await newApp.find('id:"hist-empty-clear"', { allowError: true });
    assert(newEmptyNoMatch.ok && newEmptyNoMatch.elements.length === 1, "Filter no-match state must render");
    assert((newRemovedEmptyClear.elements || []).length === 0, "Removed 清除筛选条件 empty button must not exist");
    await recordShot("04-filter-no-match-dark-1440");

    await oldApp.clickSelector(".history-search-actions button[type='button']", "清除条件");
    await newApp.clickId("hist-filter-reset");
    await delay(320);
    await oldApp.waitUntilIdle();
    await newApp.waitIdle();
    await oldApp.pressKey("Escape", 0, "Escape", 27);
    await newApp.key("escape");
    await delay(180);
    await newApp.frame(2);

    // --- 4. 左键选中提交详情 -> 变更文件 -> 可拖拽调宽“提交文件 Diff”抽屉 (M2-07, M2-08) ---
    await oldApp.clickSelector(".commit-row", "merge: integrate feature/ui-polish");
    // 在 Show All 下第 0 行是 stash@{0}，第 1 行是 HEAD merge 提交
    await newApp.clickId("dag-row-1");
    await delay(300);
    await oldApp.waitUntilIdle();
    await newApp.waitIdle();
    await newApp.frame(3);

    await oldApp.clickSelector("button[data-history-commit-view='files']");
    const inspFilesBc = await newApp.find('id:"insp-bc-files"', { allowError: true });
    if (inspFilesBc.ok && inspFilesBc.elements?.length) {
      await newApp.clickId("insp-bc-files");
    } else {
      const closeBtn = await newApp.find('id:"insp-close-commit"');
      const cb = closeBtn.elements[0].bounds;
      await newApp.clickXY(cb.x - 165, cb.y + cb.height / 2);
    }
    await delay(350);
    await oldApp.waitUntilIdle();
    await newApp.waitIdle();
    await newApp.frame(3);

    const newDrawer = await newApp.find('id:"commit-diff-drawer"');
    const newRemovedDrawerSearch = await newApp.find('id:"drawer-search-toggle"', { allowError: true });
    const newRemovedDrawerCtx = await newApp.find('id:"drawer-ctx-toggle"', { allowError: true });
    assert(newDrawer.ok && newDrawer.elements.length === 1, "Commit Diff Drawer must open");
    assert((newRemovedDrawerSearch.elements || []).length === 0, "Removed drawer header search button must not exist");
    assert((newRemovedDrawerCtx.elements || []).length === 0, "Removed drawer header 展开全部 button must not exist");
    await recordShot("05-commit-detail-and-diff-drawer-dark-1440");

    // 按 Esc 依次收起抽屉与详情面板
    await oldApp.pressKey("Escape", 0, "Escape", 27);
    await newApp.key("escape");
    await delay(160);
    await oldApp.pressKey("Escape", 0, "Escape", 27);
    await newApp.key("escape");
    await delay(180);
    await newApp.frame(2);

    // --- 5. 右键当前 HEAD 提交行菜单 (M2-09) ---
    await oldApp.clickSelector(".commit-row", "merge: integrate feature/ui-polish", "right");
    await newApp.clickId("dag-row-1", "right");
    await delay(220);
    await newApp.frame(3);

    const newHeadAmend = await newApp.find('label:"修改最近一次提交（Amend）…"');
    const newHeadUndo = await newApp.find('label:"撤销最近提交（保留修改）…"');
    const newHeadMerge = await newApp.find('label:"合并到 main（Merge）…"');
    assert(newHeadAmend.ok && newHeadUndo.ok && newHeadMerge.ok, "HEAD row context menu must include Amend, Undo, and Merge");
    await recordShot("06-head-row-context-menu-dark-1440");

    await oldApp.pressKey("Escape", 0, "Escape", 27);
    await newApp.key("escape");
    await delay(160);
    await newApp.frame(2);

    // --- 6. 右键行内本地分支胶囊弹出分支专属菜单（而非提交菜单，M2-11） ---
    await oldApp.clickSelector(".commit-row .ref-label.current", "main", "right");
    await newApp.clickId("hist-ref-local-1-main", "right");
    await delay(220);
    await newApp.frame(3);

    const newBrRename = await newApp.find('label:"重命名分支…"');
    const newBrCopy = await newApp.find('label:"复制分支名称"');
    const newCommitCreateTag = await newApp.find('label:"创建标签…"', { allowError: true });
    assert(newBrRename.ok && newBrCopy.ok, "Inline branch pill menu must show 重命名分支… and 复制分支名称");
    assert((newCommitCreateTag.elements || []).length === 0, "Inline branch pill menu must NOT open commit row menu");
    await recordShot("07-inline-branch-context-menu-dark-1440");

    await oldApp.pressKey("Escape", 0, "Escape", 27);
    await newApp.key("escape");
    await delay(160);
    await newApp.frame(2);

    const openOldCommitOpsItem = async (itemText) => {
      await oldApp.cdp.send("Page.bringToFront");
      await delay(100);
      let diag = null;
      for (let attempt = 0; attempt < 3; attempt++) {
        if (attempt === 0) {
          await oldApp.clickSelector(".history-header-actions button.panel-header-action", "提交操作");
        } else {
          await oldApp.cdp.evaluate(`(() => {
            const b = [...document.querySelectorAll(".history-header-actions button.panel-header-action")].find(n => (n.textContent || "").includes("提交操作"));
            b?.focus();
          })()`);
          await oldApp.pressKey("ArrowDown", 0, "ArrowDown", 40);
        }
        await delay(200);
        diag = await oldApp.cdp.evaluate(`(() => {
          const b = [...document.querySelectorAll(".history-header-actions button.panel-header-action")].find(n => (n.textContent || "").includes("提交操作"));
          const items = [...document.querySelectorAll('[role^="menuitem"]')].map(n => (n.textContent || "").trim());
          return {
            hasFocus: document.hasFocus(),
            btnFound: Boolean(b),
            disabled: b ? b.disabled : null,
            expanded: b ? b.getAttribute("aria-expanded") : null,
            activeTag: document.activeElement ? document.activeElement.tagName + "." + document.activeElement.className : null,
            items
          };
        })()`);
        if (diag.items.some((t) => t.includes(itemText))) break;
      }
      console.log("[2-history-workflow] commit-ops menu diag:", JSON.stringify(diag));
      await oldApp.clickSelector('[role^="menuitem"]', itemText);
      await delay(200);
    };

    // --- 7. 头部“提交操作” -> 修改最近一次提交（Amend）弹窗并真实改写 Git HEAD (M2-04, M2-14) ---
    await openOldCommitOpsItem("修改最近一次提交（Amend）…");

    await newApp.clickId("hist-commit-ops");
    await delay(180);
    await newApp.clickLabel("修改最近一次提交（Amend）…");
    await delay(350);
    await oldApp.waitUntilIdle();
    await newApp.waitIdle();
    await newApp.frame(3);
    await recordShot("08-amend-head-dialog-dark-1440");

    await oldApp.cdp.evaluate(`(() => {
      const ta = document.querySelector("[role='dialog'] textarea, [role='alertdialog'] textarea");
      const setter = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value").set;
      setter.call(ta, "merge: integrate feature/ui-polish (amended)");
      ta.dispatchEvent(new Event("input", { bubbles: true }));
    })()`);
    const newAmendDlg = await newApp.find('id:"workflow-draft-dialog-body"');
    const ab = newAmendDlg.elements[0].bounds;
    await newApp.clickXY(ab.x + ab.width / 2, ab.y + 150);
    await newApp.key("ctrl-a");
    await newApp.key("backspace");
    await newApp.type("merge: integrate feature/ui-polish (amended)");
    await delay(200);
    await newApp.frame(2);

    await oldApp.clickSelector('[role="dialog"] button, [role="alertdialog"] button', "修改最近一次提交");
    await newApp.clickId("wfd-ok");
    await delay(500);
    await oldApp.waitUntilIdle();
    await newApp.waitIdle();
    await newApp.frame(3);

    const oldAmended = runGit(oldFixture.alphaDir, ["log", "-1", "--pretty=%s"]);
    const newAmended = runGit(newFixture.alphaDir, ["log", "-1", "--pretty=%s"]);
    assert(oldAmended === "merge: integrate feature/ui-polish (amended)", `Old HEAD expected amended subject, got ${oldAmended}`);
    assert(newAmended === "merge: integrate feature/ui-polish (amended)", `New HEAD expected amended subject, got ${newAmended}`);
    report.checks.push({ id: "07-amend-verified", subject: newAmended });

    // --- 8. 撤销最近提交弹窗（保留在暂存区 / 保留为未暂存改动双模式，M2-15） ---
    await openOldCommitOpsItem("撤销最近提交（保留修改）…");

    await newApp.clickId("hist-commit-ops");
    await delay(180);
    await newApp.clickLabel("撤销最近提交（保留修改）…");
    await delay(320);
    await oldApp.waitUntilIdle();
    await newApp.waitIdle();
    await newApp.frame(3);

    const newUndoMixed = await newApp.find('id:"undo-mode-1"');
    assert(newUndoMixed.ok && newUndoMixed.elements.length === 1, "Undo dialog must provide 保留为未暂存改动 option");
    await recordShot("09-undo-commit-dialog-dark-1440");
    await oldApp.pressKey("Escape", 0, "Escape", 27);
    await newApp.key("escape");
    await delay(200);
    await newApp.frame(2);

    // --- 9. 非 HEAD 提交右键 -> Reset 弹窗 Hard 二次确认保护 (M2-10, M2-16) ---
    await oldApp.clickSelector(".commit-row", "docs: update readme on main", "right");
    await delay(180);
    await oldApp.clickSelector('[role="menuitem"]', "重置到此提交（Reset）");
    await delay(200);

    await newApp.clickId("dag-row-2", "right");
    await delay(200);
    await newApp.frame(2);

    const nonHeadAmend = await newApp.find('label:"修改最近一次提交（Amend）…"', { allowError: true });
    assert((nonHeadAmend.elements || []).length === 0, "Non-HEAD commit menu must NOT show Amend");

    await newApp.clickLabel("将 main 重置到此提交（Reset）…");
    await delay(350);
    await oldApp.waitUntilIdle();
    await newApp.waitIdle();
    await newApp.frame(3);

    await oldApp.clickSelector("input[name='history-reset-mode'][value='hard']");
    await newApp.clickId("rst-mode-2");
    await delay(200);
    await newApp.frame(2);
    await recordShot("10-hard-reset-guard-dialog-dark-1440");

    await oldApp.pressKey("Escape", 0, "Escape", 27);
    await newApp.key("escape");
    await delay(200);
    await newApp.frame(2);

    // --- 10. 从历史提交创建分支弹窗并校验真实 Git 分支创建 (M2-13) ---
    await oldApp.clickSelector(".commit-row", "docs: update readme on main", "right");
    await delay(180);
    await oldApp.clickSelector('[role="menuitem"]', "创建分支…");
    await delay(200);

    await newApp.clickId("dag-row-2", "right");
    await delay(200);
    await newApp.clickLabel("创建分支…");
    await delay(280);
    await newApp.frame(3);

    await oldApp.clickSelector("input#commit-new-branch, [role='dialog'] input[type='text']");
    await oldApp.insertText("release/v0.1");
    const cbfcBody = await newApp.find('id:"create-branch-from-commit-dialog-body"');
    const cbb = cbfcBody.elements[0].bounds;
    await newApp.clickXY(cbb.x + cbb.width / 2, cbb.y + 94);
    await newApp.type("release/v0.1");
    await delay(180);
    await newApp.frame(2);
    await recordShot("11-create-branch-from-commit-dark-1440");

    await oldApp.clickSelector('[role="dialog"] button, [role="alertdialog"] button', "创建分支");
    await newApp.clickId("cbfc-ok");
    await delay(450);
    await oldApp.waitUntilIdle();
    await newApp.waitIdle();

    const oldBrOut = runGit(oldFixture.alphaDir, ["branch", "--list", "release/v0.1"]);
    const newBrOut = runGit(newFixture.alphaDir, ["branch", "--list", "release/v0.1"]);
    assert(oldBrOut.includes("release/v0.1") && newBrOut.includes("release/v0.1"), "Both repos must have created release/v0.1");
    report.checks.push({ id: "10-create-branch-verified", branch: "release/v0.1" });

    // --- 11. 进行中的 Git 操作工具条（冲突列表、跳过当前提交、中止 cherry-pick，M2-22, M2-23） ---
    triggerCherryPickConflict(oldFixture.alphaDir);
    triggerCherryPickConflict(newFixture.alphaDir);

    await oldApp.clickSelector("button[title*='刷新'], button[aria-label*='刷新']").catch(() => {});
    await newApp.clickId("sidebar-footer-rescan");
    await delay(650);
    await oldApp.waitUntilIdle();
    await newApp.waitIdle();
    await newApp.frame(3);

    await pollUntil(
      "New app detects active cherry-pick conflict toolbar",
      async () => {
        const r = await newApp.find('id:"repository-workflow-toolbar"', { allowError: true });
        return Boolean(r.ok && r.elements?.length);
      },
      { timeoutMs: 12_000, intervalMs: 250 }
    );
    const newSkipBtn = await newApp.find('id:"wf-skip"');
    const newAbortBtn = await newApp.find('id:"wf-abort"');
    assert(newSkipBtn.ok && newAbortBtn.ok, "Active cherry-pick workflow toolbar must render 跳过当前提交 and 中止 cherry-pick");
    await recordShot("12-active-conflict-workflow-toolbar-dark-1440");

    await oldApp.clickSelector(".repository-workflow-toolbar button", "中止 cherry-pick");
    await newApp.clickId("wf-abort");
    await delay(280);
    await oldApp.waitUntilIdle();
    await newApp.waitIdle();
    await newApp.frame(2);
    await oldApp.clickSelector('[role="dialog"] button, [role="alertdialog"] button', "中止 cherry-pick");
    await newApp.clickId("wf-confirm-ok");
    await delay(550);
    await oldApp.waitUntilIdle();
    await newApp.waitIdle();
    await newApp.frame(3);

    const oldCleanAfterAbort = runGit(oldFixture.alphaDir, ["status", "--porcelain"]);
    const newCleanAfterAbort = runGit(newFixture.alphaDir, ["status", "--porcelain"]);
    assert(oldCleanAfterAbort === "" && newCleanAfterAbort === "", `Working tree must be clean after abort (old=${oldCleanAfterAbort}, new=${newCleanAfterAbort})`);
    report.checks.push({ id: "11-workflow-abort-verified", clean: true });

    // --- 12. 浅色主题 + 1060x900 窄窗口双主题双尺寸采样 ---
    await oldApp.clickSelector(".activity-rail button[aria-label*='主题'], .activity-rail button[title*='主题'], .activity-rail button[aria-label*='浅色']").catch(async () => {
      await oldApp.clickSelector(".titlebar-menu button", "视图");
      await delay(140);
      await oldApp.clickSelector('[role="menuitem"]', "浅色");
    });
    await newApp.clickId("rail-toggle-theme");
    await delay(260);
    await newApp.frame(3);
    await recordShot("13-history-light-1440");

    await oldApp.setViewportSize(1060, 900);
    await newApp.resize(1060, 900);
    await delay(260);
    await newApp.frame(3);
    await recordShot("14-history-light-1060");

    await oldApp.clickSelector(".activity-rail button[aria-label*='主题'], .activity-rail button[title*='主题'], .activity-rail button[aria-label*='深色']").catch(async () => {
      await oldApp.clickSelector(".titlebar-menu button", "视图");
      await delay(140);
      await oldApp.clickSelector('[role="menuitem"]', "深色");
    });
    await newApp.clickId("rail-toggle-theme");
    await delay(260);
    await newApp.frame(3);
    await recordShot("15-history-dark-1060");

    await writeFile(
      join(cfg.outDir, "2-history-workflow-report.json"),
      JSON.stringify(report, null, 2),
      "utf8"
    );
    console.log(`[2-history-workflow] ALL CHECKS PASSED (${report.checks.length} checks, ${report.screenshots.length} screenshot pairs)`);
  });
}

run()
  .then(() => process.exit(0))
  .catch((err) => {
    console.error("[2-history-workflow] FAILED:", err);
    process.exit(1);
  });
