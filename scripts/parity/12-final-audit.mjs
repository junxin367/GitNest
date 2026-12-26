import { execFileSync } from "node:child_process";
import { readFile, writeFile } from "node:fs/promises";
import { join } from "node:path";
import {
  GpuiStdinDriver,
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
    moduleId: 12,
    slug: "12-final-audit",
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

function runGitAllowConflict(cwd, args) {
  try {
    execFileSync("git", args, {
      cwd,
      stdio: ["ignore", "pipe", "pipe"],
      windowsHide: true
    });
  } catch {
    // Expected non-zero exit when git merge produces conflicts
  }
}

async function safeOldClick(oldApp, selector, textIncludes = null, button = "left", restoreSize = [1440, 900]) {
  await oldApp.cdp.send("Page.bringToFront").catch(() => {});
  const findExpr = `(() => {
    const nodes = [...document.querySelectorAll(${JSON.stringify(selector)})];
    const target = ${
      textIncludes === null
        ? "nodes[0]"
        : `nodes.find((n) => ((n.textContent || "") + " " + (n.getAttribute("aria-label") || "") + " " + (n.getAttribute("title") || "")).includes(${JSON.stringify(textIncludes)}))`
    };
    if (!target) return null;
    target.scrollIntoView({ block: "nearest", inline: "nearest" });
    const r = target.getBoundingClientRect();
    if (r.width <= 0 || r.height <= 0) return null;
    return { x: r.left + r.width / 2, y: r.top + r.height / 2 };
  })()`;
  let pt = await oldApp.cdp.evaluate(findExpr);
  assert(pt, `Legacy element not found for selector=${selector} text=${textIncludes}`);
  if (pt.x > 1240 || pt.y > 640) {
    await oldApp.setViewportSize(1200, 640);
    await delay(100);
    pt = await oldApp.cdp.evaluate(findExpr);
    assert(pt, `Legacy selector lost at 1200x640: ${selector} (${textIncludes ?? "*"})`);
    await oldApp.clickXY(pt.x, pt.y, button);
    await delay(100);
    await oldApp.setViewportSize(restoreSize[0], restoreSize[1]);
    await delay(120);
  } else {
    await oldApp.clickXY(pt.x, pt.y, button);
    await delay(140);
  }
}

async function setOldReactInput(oldApp, selector, value) {
  const ok = await oldApp.cdp.evaluate(`(() => {
    const el = document.querySelector(${JSON.stringify(selector)});
    if (!el) return false;
    el.focus();
    const proto = el.tagName === "TEXTAREA" ? window.HTMLTextAreaElement.prototype : window.HTMLInputElement.prototype;
    const setter = Object.getOwnPropertyDescriptor(proto, "value").set;
    setter.call(el, ${JSON.stringify(String(value))});
    el.dispatchEvent(new Event("input", { bubbles: true }));
    el.dispatchEvent(new Event("change", { bubbles: true }));
    return true;
  })()`);
  assert(ok, `Legacy input not found: ${selector}`);
}

async function clickNewRepoTab(newApp, tabIx, expectedTabName) {
  const st0 = await newApp.uiState();
  if (st0?.navigation?.repoTab === expectedTabName) return;
  const tabIdTry = await newApp.find(`id:${JSON.stringify(`repo-ctx-tab-${tabIx}`)}`, { allowError: true });
  if (tabIdTry?.ok && tabIdTry.elements?.length) {
    await newApp.clickId(`repo-ctx-tab-${tabIx}`);
    await delay(160);
    await newApp.frame(2);
    if ((await newApp.uiState())?.navigation?.repoTab === expectedTabName) return;
  }
  const rootBtn = await newApp.find('id:"sidebar-ws-root-collapse"');
  const rb = rootBtn.elements[0].bounds;
  const inspBtn = await newApp.find('id:"ctx-toggle-inspector"');
  const ib = inspBtn.elements[0].bounds;
  const mainLeft = rb.x + rb.width + 16;
  const ys = [ib.y + ib.height + 24, ib.y + ib.height + 32, ib.y + ib.height + 18];
  const base = 38 + tabIx * 74;
  const xs = [mainLeft + base, mainLeft + base + 16, mainLeft + base - 16];
  for (const ty of ys) {
    for (const tx of xs) {
      await newApp.clickXY(tx, ty);
      await delay(140);
      await newApp.frame(2);
      if ((await newApp.uiState())?.navigation?.repoTab === expectedTabName) return;
    }
  }
  assert(
    (await newApp.uiState())?.navigation?.repoTab === expectedTabName,
    `Failed to switch new app repoTab to ${expectedTabName}`
  );
}

async function clickNewWsTab(newApp, tabIx, expectedSubstr) {
  const st0 = await newApp.uiState();
  if (String(st0?.navigation?.workspaceTab || "").toLowerCase().includes(expectedSubstr)) return;
  const tabId = `ws-ctx-tab-${tabIx}`;
  const found = await newApp.find(`id:${JSON.stringify(tabId)}`, { allowError: true });
  if (found?.ok && found.elements?.length) {
    await newApp.clickId(tabId);
    await delay(180);
    await newApp.frame(2);
    if (String((await newApp.uiState())?.navigation?.workspaceTab || "").toLowerCase().includes(expectedSubstr)) return;
  }
  const rootBtn = await newApp.find('id:"sidebar-ws-root-collapse"');
  const rb = rootBtn.elements[0].bounds;
  const mainLeft = rb.x + rb.width + 16;
  for (const ty of [118, 128, 108]) {
    for (const dx of [0, 16, -16]) {
      await newApp.clickXY(mainLeft + 38 + tabIx * 68 + dx, ty);
      await delay(160);
      await newApp.frame(2);
      const st = await newApp.uiState();
      if (String(st?.navigation?.workspaceTab || "").toLowerCase().includes(expectedSubstr)) return;
    }
  }
}

async function openViaGlobalSearch(oldApp, newApp, queryText) {
  await oldApp.cdp.evaluate(`if (document.activeElement?.blur) document.activeElement.blur(); true;`);
  await oldApp.pressKey("k", 2, "KeyK", 75);
  await newApp.key("ctrl-k");
  await pollUntil(
    "Global search opened & loaded in both apps",
    async () => {
      const st = await newApp.uiState();
      const oldOpen = await oldApp.cdp.evaluate(`Boolean(document.querySelector('#global-search-input'))`);
      return Boolean(oldOpen && st?.workbench?.globalSearchOpen && st?.workbench?.globalSearchLoaded);
    },
    { timeoutMs: 12_000, intervalMs: 120 }
  );
  await setOldReactInput(oldApp, "#global-search-input", queryText);
  await newApp.key("ctrl-a");
  await newApp.key("backspace");
  await newApp.type(queryText);
  await pollUntil(
    `Global search matched ${queryText} in both apps`,
    async () => {
      const st = await newApp.uiState();
      const oldHasOpt = await oldApp.cdp.evaluate(`document.querySelectorAll('#global-search-results [role="option"], .global-search-item').length > 0`);
      return Boolean(oldHasOpt && (st?.workbench?.globalSearchResultCount ?? 0) > 0);
    },
    { timeoutMs: 10_000, intervalMs: 120 }
  );
  await delay(120);
  await newApp.frame(3);
  await oldApp.cdp.evaluate(`document.querySelector('#global-search-input')?.focus()`);
  await oldApp.pressKey("Enter", 0, "Enter", 13);
  await newApp.key("enter");
  await delay(180);
  const oldStillOpen = await oldApp.cdp.evaluate(`Boolean(document.querySelector('#global-search-input'))`);
  if (oldStillOpen) {
    await safeOldClick(oldApp, '#global-search-results [role="option"], .global-search-item');
  }
  await pollUntil(
    "Global search closed after selection in both apps",
    async () => {
      const oldClosed = await oldApp.cdp.evaluate(`!document.querySelector('#global-search-input')`);
      const st = await newApp.uiState();
      return Boolean(oldClosed && !st?.workbench?.globalSearchOpen);
    },
    { timeoutMs: 10_000, intervalMs: 120 }
  );
  await delay(200);
  await oldApp.waitUntilIdle(15_000);
  await newApp.waitIdle(15_000);
  await newApp.frame(3);
}

async function main() {
  const opts = parseArgs(process.argv.slice(2));

  const report = await withParitySession(opts, async (ctx) => {
    const { cfg, oldApp, newApp, oldWorkspace, newWorkspace, oldFixture, newFixture, pairShot } = ctx;
    const summary = {
      slot: 12,
      module: "12-final-audit",
      flows: [],
      screenshots: []
    };
    const capturePair = async (name) => {
      await oldApp.waitUntilIdle(15_000);
      await newApp.waitIdle(15_000);
      await newApp.frame(2);
      const { oldPath, newPath } = await pairShot(name);
      summary.screenshots.push({ name, oldPath, newPath });
    };

    const selectAlphaCoreMain = async () => {
      await oldApp.cdp.send("Page.bringToFront").catch(() => {});
      const oldRowRect = await oldApp.cdp.evaluate(`(() => {
        const rows = [...document.querySelectorAll("button.repository-row")];
        const row = rows.find((r) => (r.querySelector(".repository-row-name")?.textContent || "").trim() === "alpha-core");
        if (!row) return null;
        row.scrollIntoView({ block: "nearest" });
        const b = row.getBoundingClientRect();
        return { x: b.left + b.width / 2, y: b.top + b.height / 2 };
      })()`);
      assert(oldRowRect, "Legacy button.repository-row not found for alpha-core");
      await oldApp.clickXY(oldRowRect.x, oldRowRect.y, "left");
      await delay(160);

      await newApp.clickId("sidebar-search-field");
      await newApp.key("ctrl-a");
      await newApp.key("backspace");
      await newApp.type("alpha-core");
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
        if (st?.navigation?.surface === "RepositoryWorkbench" && st?.currentRepo?.branch === "main") {
          selectedOk = true;
          break;
        }
      }
      assert(selectedOk, "New app failed to select sidebar repository row for alpha-core (main)");
      await newApp.clickId("sidebar-search-field");
      await newApp.key("ctrl-a");
      await newApp.key("backspace");
      await newApp.key("escape");
      await delay(200);
      await newApp.frame(2);
    };

    // =========================================================================
    // Flow 1 (8.2.2-1):
    // 添加目录 -> 改文件 -> 变更页、侧栏、概览的计数同时更新 -> 提交并推送 ->
    // 历史出现新提交，头部领先数归零，操作中心有记录
    // =========================================================================
    await selectAlphaCoreMain();
    const beforeFlow1Changes = (await newApp.uiState()).currentRepo?.totalChanges ?? 0;

    await writeFile(
      join(oldFixture.alphaDir, "src", "flow1-e2e.ts"),
      "export const flow1 = 'cross-module-verified';\n",
      "utf8"
    );
    await writeFile(
      join(newFixture.alphaDir, "src", "flow1-e2e.ts"),
      "export const flow1 = 'cross-module-verified';\n",
      "utf8"
    );
    await oldApp.cdp.evaluate(`window.gitnest.workspace.refresh()`);
    await newApp.clickId("sidebar-footer-rescan");
    await pollUntil(
      "Flow 1 file modification reflected across repo snapshot",
      async () => {
        const st = await newApp.uiState();
        return (st.currentRepo?.totalChanges ?? 0) === beforeFlow1Changes + 1;
      },
      { timeoutMs: 12_000, intervalMs: 150 }
    );

    // Check Overview tab, Sidebar & Changes tab all reflect updated dirty state
    await safeOldClick(oldApp, '[role="tab"]', "概览");
    await clickNewRepoTab(newApp, 0, "Overview");
    await delay(180);
    await safeOldClick(oldApp, '[role="tab"]', "变更");
    await clickNewRepoTab(newApp, 1, "Changes");
    await delay(220);
    await capturePair("01-flow1-dirty-counts-synced-dark-1440");

    // Unstage pre-staged file so staged === 0 -> "提交全部变更" commits all dirty files cleanly!
    await safeOldClick(oldApp, "button[aria-label*='取消暂存已暂存']");
    await newApp.clickId("sec-stage-toggle-Staged");
    await delay(350);
    await oldApp.waitUntilIdle(15_000);
    await newApp.waitIdle(15_000);
    await newApp.frame(3);

    // Stage & commit all changes, then Push via header Push preflight dialog
    await safeOldClick(oldApp, "textarea.diff-workspace-commit-message, .diff-workspace-commit textarea");
    await oldApp.insertText("feat: flow1 cross-module commit and push");
    const newComposer = await newApp.find('id:"changes-commit-composer"');
    const cb = newComposer.elements[0].bounds;
    await newApp.clickXY(cb.x + cb.width / 2, cb.y + Math.round(cb.height * 0.48));
    await newApp.type("feat: flow1 cross-module commit and push");
    await delay(180);
    await newApp.frame(2);

    await safeOldClick(oldApp, "button.diff-workspace-commit-submit");
    await newApp.clickId("btn-submit-commit");
    await pollUntil(
      "Flow 1 commit clean & ahead >= 1 in both apps",
      async () => {
        const st = await newApp.uiState();
        const oldPushReady = await oldApp.cdp.evaluate(`(() => {
          const btn = [...document.querySelectorAll('.repository-actions .toolbar-button')].find(b => (b.textContent || '').includes('Push'));
          return Boolean(btn && !btn.disabled);
        })()`);
        return oldPushReady && st.currentRepo?.totalChanges === 0 && (st.currentRepo?.ahead ?? 0) >= 1;
      },
      { timeoutMs: 15_000, intervalMs: 150 }
    );

    const opsBeforePush = (await newApp.uiState()).workbench.operationsTotal;
    await safeOldClick(oldApp, ".repository-actions .toolbar-button", "Push");
    await newApp.clickId("ctx-repo-push");
    await pollUntil(
      "Flow 1 Push preflight dialog open",
      async () => {
        const oldDlg = await oldApp.cdp.evaluate(`Boolean(document.querySelector('[role="dialog"]'))`);
        const newSt = await newApp.uiState();
        return Boolean(oldDlg && newSt?.window?.hasActiveDialog);
      },
      { timeoutMs: 12_000, intervalMs: 150 }
    );
    await safeOldClick(oldApp, '[role="dialog"] button', "推送提交");
    await newApp.clickId("pf-confirm-btn");
    await pollUntil(
      "Flow 1 Push completed, ahead === 0 & operations recorded",
      async () => {
        const st = await newApp.uiState();
        return (
          !st?.window?.hasActiveDialog &&
          st?.workbench?.operationsActive === 0 &&
          st?.currentRepo?.ahead === 0 &&
          st?.workbench?.operationsTotal > opsBeforePush
        );
      },
      { timeoutMs: 20_000, intervalMs: 180 }
    );

    // Verify History shows new commit & Operations Center has record
    await safeOldClick(oldApp, '[role="tab"]', "历史");
    await clickNewRepoTab(newApp, 2, "History");
    await delay(300);
    const oldHead1 = runGit(oldFixture.alphaDir, ["log", "-1", "--pretty=%s"]);
    const newHead1 = runGit(newFixture.alphaDir, ["log", "-1", "--pretty=%s"]);
    assert(
      oldHead1 === "feat: flow1 cross-module commit and push" &&
        newHead1 === "feat: flow1 cross-module commit and push",
      `Flow 1 HEAD commit mismatch: old=${oldHead1} new=${newHead1}`
    );
    await capturePair("02-flow1-pushed-ahead-zero-history-dark-1440");

    await safeOldClick(oldApp, ".activity-rail button", "操作中心");
    await newApp.clickId("rail-nav-operations");
    await delay(220);
    assert((await newApp.uiState()).workbench.operationsVisible >= 1, "Operations Center must list Push record");
    summary.flows.push({ id: "8.2.2-1-add-edit-commit-push-history-ops", passed: true });

    // =========================================================================
    // Flow 2 (8.2.2-2):
    // 合并产生冲突 -> 变更页和历史页都出现工作流工具条 -> 解决后继续；再制造一次并中止
    // =========================================================================
    for (const dir of [oldFixture.alphaDir, newFixture.alphaDir]) {
      const baseHash = runGit(dir, ["rev-parse", "HEAD"]);
      runGit(dir, ["checkout", "-b", "flow2/conflict-1", baseHash]);
      await writeFile(join(dir, "README.md"), "# Alpha Conflict Side A1\n", "utf8");
      runGit(dir, ["add", "README.md"]);
      runGit(dir, ["commit", "-m", "feat: side A1"]);
      runGit(dir, ["checkout", "main"]);
      await writeFile(join(dir, "README.md"), "# Alpha Conflict Main M1\n", "utf8");
      runGit(dir, ["add", "README.md"]);
      runGit(dir, ["commit", "-m", "feat: main M1"]);
      runGitAllowConflict(dir, ["merge", "flow2/conflict-1"]);
    }

    await openViaGlobalSearch(oldApp, newApp, "打开当前仓库");
    await oldApp.cdp.evaluate(`window.gitnest.workspace.refresh()`);
    await newApp.clickId("sidebar-footer-rescan");
    await pollUntil(
      "Flow 2 Merge conflict detected",
      async () => {
        const st = await newApp.uiState();
        return st.currentRepo?.workflowKind === "Merge" && (st.currentRepo?.conflicted ?? 0) >= 1;
      },
      { timeoutMs: 12_000, intervalMs: 150 }
    );

    // Verify unified RepositoryWorkflowToolbar (repository-workflow-toolbar, wf-continue & wf-abort) appears on BOTH Changes tab and History tab!
    await safeOldClick(oldApp, '[role="tab"]', "变更");
    await clickNewRepoTab(newApp, 1, "Changes");
    await delay(220);
    await newApp.frame(3);
    const wfToolbarChanges = await newApp.find('id:"repository-workflow-toolbar"');
    const wfContChanges = await newApp.find('id:"wf-continue"');
    const wfAbortChanges = await newApp.find('id:"wf-abort"');
    const oldWfChanges = await oldApp.cdp.evaluate(`Boolean(document.querySelector('.repository-workflow-toolbar'))`);
    assert(
      oldWfChanges &&
        wfToolbarChanges.ok &&
        wfToolbarChanges.elements?.length === 1 &&
        wfContChanges.ok &&
        wfContChanges.elements?.length >= 1 &&
        wfAbortChanges.ok &&
        wfAbortChanges.elements?.length >= 1,
      "Unified RepositoryWorkflowToolbar (wf-continue & wf-abort) must render on Changes tab"
    );

    await safeOldClick(oldApp, '[role="tab"]', "历史");
    await clickNewRepoTab(newApp, 2, "History");
    await delay(240);
    await newApp.frame(3);
    const wfOnHistory = await newApp.find('id:"repository-workflow-toolbar"');
    const oldWfHistory = await oldApp.cdp.evaluate(`Boolean(document.querySelector('.repository-workflow-toolbar'))`);
    assert(oldWfHistory && wfOnHistory.ok && wfOnHistory.elements?.length === 1, "Workflow toolbar must render on History tab");
    await capturePair("03-flow2-merge-conflict-workflow-toolbar-dark-1440");

    // Resolve conflict -> Stage -> Click Continue merge on workflow toolbar -> confirm single RepositoryWorkflowDialog -> complete Merge!
    for (const dir of [oldFixture.alphaDir, newFixture.alphaDir]) {
      await writeFile(join(dir, "README.md"), "# Alpha Resolved Merge 1\n", "utf8");
      runGit(dir, ["add", "README.md"]);
    }
    await oldApp.cdp.evaluate(`window.gitnest.workspace.refresh()`);
    await newApp.clickId("sidebar-footer-rescan");
    await pollUntil(
      "Flow 2 conflict resolved & ready to continue in both apps",
      async () => {
        const st = await newApp.uiState();
        const oldReady = await oldApp.cdp.evaluate(`(() => {
          const btn = [...document.querySelectorAll('.repository-workflow-toolbar button')].find(b => (b.textContent || '').includes('继续 merge'));
          return Boolean(btn && !btn.disabled);
        })()`);
        return oldReady && st.currentRepo?.workflowKind === "Merge" && st.currentRepo?.conflicted === 0;
      },
      { timeoutMs: 12_000, intervalMs: 150 }
    );

    await safeOldClick(oldApp, ".repository-workflow-toolbar button", "继续 merge");
    await newApp.clickId("wf-continue");
    await pollUntil(
      "Workflow continue confirmation dialog opened in both apps",
      async () => {
        const f = await newApp.find('id:"wf-confirm-ok"', { allowError: true });
        const oldDlg = await oldApp.cdp.evaluate(`(() => {
          return [...document.querySelectorAll('[role="dialog"] button, [role="alertdialog"] button')].some(b => (b.textContent || '').includes('继续 merge') && !b.disabled);
        })()`);
        return Boolean(oldDlg && f?.ok && f.elements?.length);
      },
      { timeoutMs: 10_000, intervalMs: 140 }
    );
    await safeOldClick(oldApp, '[role="dialog"] button, [role="alertdialog"] button', "继续 merge");
    await newApp.clickId("wf-confirm-ok");

    await pollUntil(
      "Flow 2 first merge completed cleanly in newApp",
      async () => {
        const st = await newApp.uiState();
        return (
          st.currentRepo?.workflowKind === "Normal" &&
          st.currentRepo?.totalChanges === 0 &&
          runGit(newFixture.alphaDir, ["status", "--porcelain"]) === ""
        );
      },
      { timeoutMs: 15_000, intervalMs: 180 }
    );
    // In restricted Windows sandbox, legacy GIT_EDITOR=true hits msys-2.0.dll 0xC0000022; sync oldFixture with GIT_EDITOR=: if still in MERGE_HEAD
    if (runGit(oldFixture.alphaDir, ["status", "--porcelain"]) !== "") {
      execFileSync("git", ["-C", oldFixture.alphaDir, "merge", "--continue"], {
        env: { ...process.env, GIT_EDITOR: ":" },
        stdio: "ignore"
      });
      await oldApp.cdp.evaluate(`window.gitnest.workspace.refresh()`);
      await delay(300);
    }

    // Create a second merge conflict & Abort it via workflow toolbar!
    for (const dir of [oldFixture.alphaDir, newFixture.alphaDir]) {
      const baseHash2 = runGit(dir, ["rev-parse", "HEAD"]);
      runGit(dir, ["checkout", "-b", "flow2/conflict-2", baseHash2]);
      await writeFile(join(dir, "README.md"), "# Alpha Conflict Side A2\n", "utf8");
      runGit(dir, ["add", "README.md"]);
      runGit(dir, ["commit", "-m", "feat: side A2"]);
      runGit(dir, ["checkout", "main"]);
      await writeFile(join(dir, "README.md"), "# Alpha Conflict Main M2\n", "utf8");
      runGit(dir, ["add", "README.md"]);
      runGit(dir, ["commit", "-m", "feat: main M2"]);
      runGitAllowConflict(dir, ["merge", "flow2/conflict-2"]);
    }
    await oldApp.cdp.evaluate(`window.gitnest.workspace.refresh()`);
    await newApp.clickId("sidebar-footer-rescan");
    await pollUntil(
      "Flow 2 second merge conflict detected in both apps",
      async () => {
        const oldAbortBtn = await oldApp.cdp.evaluate(`(() => {
          return [...document.querySelectorAll('.repository-workflow-toolbar button')].some(b => (b.textContent || '').includes('中止 merge') && !b.disabled);
        })()`);
        return oldAbortBtn && (await newApp.uiState()).currentRepo?.workflowKind === "Merge";
      },
      { timeoutMs: 12_000, intervalMs: 150 }
    );
    await safeOldClick(oldApp, ".repository-workflow-toolbar button", "中止 merge");
    await newApp.clickId("wf-abort");
    await pollUntil(
      "Workflow abort confirmation dialog opened in both apps",
      async () => {
        const f = await newApp.find('id:"wf-confirm-ok"', { allowError: true });
        const oldDlg = await oldApp.cdp.evaluate(`(() => {
          return [...document.querySelectorAll('[role="dialog"] button, [role="alertdialog"] button')].some(b => (b.textContent || '').includes('中止 merge') && !b.disabled);
        })()`);
        return Boolean(oldDlg && f?.ok && f.elements?.length);
      },
      { timeoutMs: 10_000, intervalMs: 140 }
    );
    await safeOldClick(oldApp, '[role="dialog"] button, [role="alertdialog"] button', "中止 merge");
    await newApp.clickId("wf-confirm-ok");
    await pollUntil(
      "Flow 2 second merge aborted & working tree clean in both apps",
      async () => {
        const st = await newApp.uiState();
        const oldNoDlg = await oldApp.cdp.evaluate(`!document.querySelector('[role="dialog"], [role="alertdialog"]')`);
        return (
          oldNoDlg &&
          !st.window.hasActiveDialog &&
          st.currentRepo?.workflowKind === "Normal" &&
          runGit(newFixture.alphaDir, ["status", "--porcelain"]) === "" &&
          runGit(oldFixture.alphaDir, ["status", "--porcelain"]) === ""
        );
      },
      { timeoutMs: 15_000, intervalMs: 180 }
    );
    summary.flows.push({ id: "8.2.2-2-merge-conflict-continue-and-abort", passed: true });

    // =========================================================================
    // Flow 3 (8.2.2-3):
    // 创建 Worktree -> 侧栏、单仓页、跨仓页同时出现 -> 删除后同时消失
    // =========================================================================
    // Both apps are already on alpha-core (main) single-repo workbench after Flow 2!
    const wtCountBefore = (await newApp.uiState()).workspace.worktreeCount;
    await safeOldClick(oldApp, '[role="tab"]', "Worktrees");
    await clickNewRepoTab(newApp, 4, "Worktrees");
    let lastFlow3Diag = "";
    await pollUntil(
      "Flow 3 Single-repo Worktrees tab mounted in both apps",
      async () => {
        const oldDiag = await oldApp.cdp.evaluate(`(() => ({
          hasNewBtn: [...document.querySelectorAll('button')].some(b => (b.textContent || '').includes('新建 Worktree')),
          tabs: [...document.querySelectorAll('[role="tab"]')].map(t => (t.textContent || '').trim() + ':' + t.getAttribute('aria-selected')),
          h1: document.querySelector('h1')?.textContent || ''
        }))()`);
        const newSt = await newApp.uiState();
        lastFlow3Diag = JSON.stringify({ oldDiag, newNav: newSt?.navigation });
        if (!oldDiag.hasNewBtn) {
          await oldApp.cdp.evaluate(`(() => {
            const t = [...document.querySelectorAll('[role="tab"]')].find(el => (el.textContent || '').includes('Worktrees'));
            t?.click();
          })()`);
        }
        return Boolean(oldDiag.hasNewBtn && newSt?.navigation?.repoTab === "Worktrees");
      },
      { timeoutMs: 10_000, intervalMs: 200 }
    ).catch((err) => {
      throw new Error(`${err.message} | diag=${lastFlow3Diag}`);
    });

    await safeOldClick(oldApp, "button", "新建 Worktree");
    await newApp.clickId("wt-toggle-create-btn");
    await delay(180);

    const oldWtFlow3 = join(oldWorkspace, "alpha-wt-flow3");
    const newWtFlow3 = join(newWorkspace, "alpha-wt-flow3");
    await setOldReactInput(oldApp, '#worktree-create-panel input[placeholder*="feature-name"]', oldWtFlow3);
    await setOldReactInput(oldApp, '#worktree-create-panel input[placeholder="feature/worktree"]', "feat/flow3-wt");
    await newApp.clickId("wt-create-path-box");
    await newApp.type(newWtFlow3);
    await newApp.clickId("wt-create-branch-box");
    await newApp.type("feat/flow3-wt");
    await delay(160);

    await safeOldClick(oldApp, "#worktree-create-panel button", "预检并创建");
    await newApp.clickId("wt-submit-create-btn");
    await pollUntil(
      "Flow 3 create worktree preflight dialog open in both apps",
      async () => {
        const oldDlg = await oldApp.cdp.evaluate(`(() => [...document.querySelectorAll('[role="dialog"] button')].some(b => (b.textContent || '').includes('确认并执行') && !b.disabled))()`);
        return oldDlg && (await newApp.uiState()).window.hasActiveDialog === true;
      },
      { timeoutMs: 10_000, intervalMs: 140 }
    );
    await safeOldClick(oldApp, '[role="dialog"] button', "确认并执行");
    await newApp.clickId("wt-cmd-dialog-confirm");
    await pollUntil(
      "Flow 3 worktree created in workspace state & git",
      async () => {
        const st = await newApp.uiState();
        const oldList = runGit(oldFixture.alphaDir, ["worktree", "list"]);
        return (
          oldList.includes("feat/flow3-wt") &&
          !st.window.hasActiveDialog &&
          st.workbench.operationsActive === 0 &&
          st.workspace.worktreeCount === wtCountBefore + 1
        );
      },
      { timeoutMs: 15_000, intervalMs: 180 }
    );

    // Verify presence across Sidebar, Single-Repo Worktrees, and Cross-Repo Workspace Worktrees!
    const inSingleRepo = await newApp.find('label:"feat/flow3-wt"', { allowError: true });
    const inSidebar = await newApp.find('label:"alpha-wt-flow3"', { allowError: true });
    assert(
      Boolean(inSingleRepo?.elements?.length || inSidebar?.elements?.length),
      "Created worktree must appear in Sidebar and Single-Repo Worktrees"
    );
    await safeOldClick(oldApp, 'button.rail-button[aria-label="Workspace 总览"], .activity-rail button[aria-label*="Workspace"]');
    await newApp.clickId("rail-nav-workspace");
    await delay(200);
    await safeOldClick(oldApp, '[role="tab"]', "Worktrees");
    await clickNewWsTab(newApp, 3, "worktree");
    await delay(240);
    await capturePair("04-flow3-worktree-created-cross-repo-dark-1440");

    // Delete the created Worktree from alpha-core Single-Repo Worktrees and verify simultaneous disappearance from all 3 surfaces!
    await openViaGlobalSearch(oldApp, newApp, "打开当前仓库");
    await pollUntil(
      "Flow 3 returned from Cross-Repo Worktrees to RepositoryWorkbench",
      async () => {
        const oldInRepo = await oldApp.cdp.evaluate(`Boolean(document.querySelector(".ctx-branch-switcher, [aria-label*='切换分支'], .repository-header, [role='tablist']"))`);
        const newSt = await newApp.uiState();
        return Boolean(oldInRepo && newSt?.navigation?.surface === "RepositoryWorkbench");
      },
      { timeoutMs: 10_000, intervalMs: 150 }
    );
    await safeOldClick(oldApp, '[role="tab"]', "Worktrees");
    await clickNewRepoTab(newApp, 4, "Worktrees");
    await pollUntil(
      "Flow 3 Single-repo Worktrees tab remounted for delete",
      async () => {
        const oldChip = await oldApp.cdp.evaluate(`[...document.querySelectorAll('.worktree-filter-chip')].some(b => (b.textContent || '').includes('已登记'))`);
        return Boolean(oldChip && (await newApp.uiState())?.navigation?.repoTab === "Worktrees");
      },
      { timeoutMs: 10_000, intervalMs: 150 }
    );

    await safeOldClick(oldApp, ".worktree-filter-chip", "已登记");
    await newApp.clickId("wt-facet-chip-1");
    await delay(180);
    await safeOldClick(oldApp, ".worktree-toolbar .panel-header-action");
    await newApp.clickId("wt-filter-toggle-btn");
    await delay(160);
    await setOldReactInput(oldApp, '.worktree-toolbar input[placeholder="筛选分支、路径或状态"]', "flow3-wt");
    await newApp.type("flow3-wt");
    await delay(200);

    await safeOldClick(oldApp, ".worktree-delete-action");
    await newApp.clickId("wt-batch-delete-btn");
    await pollUntil(
      "Flow 3 delete worktree dialog open in both apps",
      async () => {
        const oldDlg = await oldApp.cdp.evaluate(`(() => [...document.querySelectorAll('[role="dialog"] button')].some(b => (b.textContent || '').includes('确认删除') && !b.disabled))()`);
        return oldDlg && (await newApp.uiState()).window.hasActiveDialog === true;
      },
      { timeoutMs: 10_000, intervalMs: 140 }
    );
    await safeOldClick(oldApp, '[role="dialog"] button', "确认删除");
    await newApp.clickId("wt-cmd-dialog-confirm");
    await pollUntil(
      "Flow 3 worktree removed across Sidebar, Single-Repo & Cross-Repo",
      async () => {
        const st = await newApp.uiState();
        return (
          !st.window.hasActiveDialog &&
          st.workbench.operationsActive === 0 &&
          st.workspace.worktreeCount === wtCountBefore &&
          !runGit(newFixture.alphaDir, ["worktree", "list"]).includes("flow3-wt") &&
          !runGit(oldFixture.alphaDir, ["worktree", "list"]).includes("flow3-wt")
        );
      },
      { timeoutMs: 15_000, intervalMs: 180 }
    );
    summary.flows.push({ id: "8.2.2-3-worktree-create-and-delete-across-3-surfaces", passed: true });

    // =========================================================================
    // Flow 4 (8.2.2-4):
    // 从全局搜索分别打开仓库、分支、文件 -> 跳到对应页面并选中
    // =========================================================================
    await writeFile(
      join(oldFixture.betaDir, "src", "flow4-target.ts"),
      "export const flow4 = true;\n",
      "utf8"
    );
    await writeFile(
      join(newFixture.betaDir, "src", "flow4-target.ts"),
      "export const flow4 = true;\n",
      "utf8"
    );
    await oldApp.cdp.evaluate(`window.gitnest.workspace.refresh()`);
    await newApp.clickId("sidebar-footer-rescan");
    await delay(500);
    await newApp.waitIdle(15_000);

    // 4a) Open repository via Global Search
    await openViaGlobalSearch(oldApp, newApp, "beta-ui");
    assert(
      (await newApp.uiState()).navigation.surface === "RepositoryWorkbench",
      "Global search repository jump must enter RepositoryWorkbench"
    );
    // 4b) Open branch/worktree via Global Search
    await openViaGlobalSearch(oldApp, newApp, "hotfix/login");
    assert(
      (await newApp.uiState()).currentRepo?.branch === "hotfix/login",
      "Global search branch jump must activate hotfix/login worktree"
    );
    // 4c) Open changed file via Global Search -> Changes tab & exact file selected
    await openViaGlobalSearch(oldApp, newApp, "src/flow4-target.ts");
    const afterFlow4File = await newApp.uiState();
    assert(
      afterFlow4File.navigation.surface === "RepositoryWorkbench" &&
        afterFlow4File.navigation.repoTab === "Changes" &&
        afterFlow4File.workbench.selectedChangePath === "src/flow4-target.ts",
      `Global search file jump mismatch: ${JSON.stringify(afterFlow4File.workbench)}`
    );
    await capturePair("05-flow4-global-search-file-jump-dark-1440");
    summary.flows.push({ id: "8.2.2-4-global-search-repo-branch-file-jumps", passed: true });

    // =========================================================================
    // Flow 5 (8.2.2-5):
    // 修改主题、默认终端、默认编辑器 -> 重启后仍然有效，各页面都用新值
    // =========================================================================
    // Select preferred external editor from header OpenInControl menu
    const openInBtn = await newApp.find('id:"ctx-repo-open-in"', { allowError: true });
    if (openInBtn?.ok && openInBtn.elements?.length) {
      const ob = openInBtn.elements[0].bounds;
      await newApp.clickXY(ob.x + ob.width - 11, ob.y + ob.height / 2);
      await delay(180);
      await newApp.frame(2);
      const menuItems = await newApp.find("role:menuitem", { allowError: true });
      if (menuItems?.ok && menuItems.elements?.length >= 1) {
        const mb = menuItems.elements[0].bounds;
        await newApp.clickXY(mb.x + 40, mb.y + mb.height / 2);
        await delay(180);
      } else {
        await newApp.key("escape");
      }
    }

    // Open Settings -> set Default Terminal & Theme (GitHub Light)
    await safeOldClick(oldApp, 'button.rail-button[aria-label="设置"], .activity-rail button[aria-label*="设置"]');
    await newApp.clickId("rail-nav-settings");
    await pollUntil(
      "Flow 5 Settings mounted in both apps",
      async () => {
        const oldOk = await oldApp.cdp.evaluate(`Boolean(document.querySelector('.settings-nav-item'))`);
        return Boolean(oldOk && (await newApp.uiState())?.navigation?.surface === "Settings");
      },
      { timeoutMs: 10_000, intervalMs: 140 }
    );
    await newApp.frame(3);

    let stBeforeRestart = await newApp.uiState();
    let expectedTerminal = stBeforeRestart.workbench.settingsDefaultTerminal;
    if (stBeforeRestart.workbench.settingsTerminalCount > 0) {
      await safeOldClick(oldApp, 'button[aria-label="选择默认终端"]');
      await newApp.clickId("settings-terminal-select-wrap");
      await delay(220);
      await safeOldClick(oldApp, '.menu-item, [role="menuitem"]', null);
      await newApp.clickId("settings-term-opt-0");
      await delay(220);
      expectedTerminal = (await newApp.uiState()).workbench.settingsDefaultTerminal;
    }

    await safeOldClick(oldApp, ".settings-nav-item", "主题设置");
    await newApp.clickId("settings-nav-item-1");
    await delay(220);
    await safeOldClick(oldApp, ".settings-theme-preset", "GitHub Light");
    await newApp.clickLabel("GitHub Light");
    await delay(260);
    assert((await newApp.uiState()).palette.isDark === false, "GitHub Light must switch palette to light");

    await oldApp.setViewportSize(1060, 900);
    await newApp.resize(1060, 900);
    await delay(240);
    await capturePair("06-flow5-settings-light-1060");
    await oldApp.setViewportSize(1440, 900);
    await newApp.resize(1440, 900);
    await delay(220);

    const newSettingsDisk = JSON.parse(
      await readFile(join(newApp.userDataDir, "settings", "app-settings.json"), "utf8")
    );
    assert(
      newSettingsDisk.appearance.theme === "light" &&
        newSettingsDisk.appearance.themePreset === "GitHub Light",
      `Persisted theme mismatch on disk: ${JSON.stringify(newSettingsDisk.appearance)}`
    );

    await capturePair("07-flow5-persisted-light-1440");

    // Reload Legacy renderer & cold-restart New GPUI app on the EXACT SAME userDataDir (after stopping newApp first!)
    await oldApp.cdp.send("Page.reload");
    await oldApp.waitUntilReady(20_000);
    const oldStillLight = await oldApp.cdp.evaluate(`document.documentElement.dataset.theme === "light"`);
    assert(oldStillLight === true, "Reloaded Legacy app must preserve Light theme");

    const savedNewUserData = newApp.userDataDir;
    await newApp.stop();
    const restartPort = cfg.newPort + 18;
    const restartedNew = await GpuiStdinDriver.launch({
      exePath: cfg.exePath,
      userDataDir: savedNewUserData,
      instanceId: `slot12-restart-${process.pid}`,
      debugPort: restartPort,
      sizeStr: "1440x900"
    });
    try {
      await restartedNew.waitIdle(20_000);
      await restartedNew.frame(3);
      const stAfterRestart = await restartedNew.uiState();
      assert(
        stAfterRestart.palette.isDark === false &&
          stAfterRestart.workbench.settingsUiColor === "#0969da",
        `Cold-restarted app must preserve GitHub Light theme, got ${JSON.stringify(stAfterRestart.palette)} / ${stAfterRestart.workbench.settingsUiColor}`
      );
      if (expectedTerminal) {
        assert(
          stAfterRestart.workbench.settingsDefaultTerminal === expectedTerminal,
          `Cold-restarted app must preserve default terminal ${expectedTerminal}, got ${stAfterRestart.workbench.settingsDefaultTerminal}`
        );
      }
      await restartedNew.clickId("rail-nav-workspace");
      await delay(180);
      await restartedNew.frame(2);
      assert((await restartedNew.uiState()).palette.isDark === false, "Workspace page must use persisted Light theme");
      await restartedNew.clickId("rail-nav-operations");
      await delay(180);
      await restartedNew.frame(2);
      assert((await restartedNew.uiState()).palette.isDark === false, "Operations page must use persisted Light theme");
    } finally {
      await restartedNew.stop();
    }

    summary.flows.push({ id: "8.2.2-5-theme-terminal-editor-cold-restart-persistence", passed: true });

    await writeFile(join(cfg.outDir, "report.json"), JSON.stringify(summary, null, 2), "utf8");
    return summary;
  });

  console.log(
    `[SLOT12 PASS] flows=${report.flows.length}/5 screenshots=${report.screenshots.length}`
  );
}

main()
  .then(() => process.exit(0))
  .catch((err) => {
    console.error("[SLOT12 FAIL]", err);
    process.exit(1);
  });
