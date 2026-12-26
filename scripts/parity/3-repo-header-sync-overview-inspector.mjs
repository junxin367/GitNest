import { mkdirSync, rmSync, writeFileSync } from "node:fs";
import { writeFile } from "node:fs/promises";
import { dirname, join } from "node:path";
import {
  assert,
  delay,
  pollUntil,
  runGit,
  withParitySession
} from "../dual-parity-harness.mjs";

function parseArgs(argv) {
  const opts = {
    moduleId: 3,
    slug: "3-repo-header-sync-overview-inspector",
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

function attachRemotesForBatchSync(fixture) {
  const remotesDir = dirname(fixture.bareOrigin);
  const alphaOriginUrl = runGit(fixture.alphaDir, ["remote", "get-url", "origin"]);
  runGit(fixture.alphaWtDir, ["push", "-u", "origin", "hotfix/login"]);

  const betaBare = join(remotesDir, "beta-origin.git");
  mkdirSync(betaBare, { recursive: true });
  runGit(betaBare, ["init", "--bare", "--initial-branch=main"]);
  runGit(betaBare, ["config", "http.receivepack", "true"]);
  const betaOriginUrl = alphaOriginUrl.replace("alpha-origin.git", "beta-origin.git");
  runGit(fixture.betaDir, ["remote", "add", "origin", betaOriginUrl]);
  runGit(fixture.betaDir, ["push", "-u", "origin", "main"]);
  runGit(fixture.betaDir, ["push", "-u", "origin", "develop"]);
}

function pushRemoteFastForwardCommit(fixture, commitMsg) {
  const remotesDir = dirname(fixture.bareOrigin);
  const alphaOriginUrl = runGit(fixture.alphaDir, ["remote", "get-url", "origin"]);
  const tempClone = join(remotesDir, `remote-pusher-${Date.now()}`);
  runGit(remotesDir, ["clone", alphaOriginUrl, tempClone]);
  runGit(tempClone, ["config", "user.name", "Remote Teammate"]);
  runGit(tempClone, ["config", "user.email", "remote@gitnest.local"]);
  writeFileSync(join(tempClone, "REMOTE_SYNC.md"), `# Remote Sync\n${commitMsg}\n`, "utf8");
  runGit(tempClone, ["add", "REMOTE_SYNC.md"]);
  runGit(tempClone, ["commit", "-m", commitMsg]);
  const pushedHash = runGit(tempClone, ["rev-parse", "HEAD"]);
  runGit(tempClone, ["push", "origin", "main"]);
  try {
    rmSync(tempClone, { recursive: true, force: true });
  } catch {}
  return pushedHash;
}

async function selectSidebarRepo(oldApp, newApp, repoName) {
  const oldRowRect = await oldApp.cdp.evaluate(`(() => {
    const rows = [...document.querySelectorAll("button.repository-row")];
    const row = rows.find((r) => (r.querySelector(".repository-row-name")?.textContent || "").trim() === ${JSON.stringify(repoName)});
    if (!row) return null;
    row.scrollIntoView({ block: "nearest" });
    const b = row.getBoundingClientRect();
    return { x: b.left + b.width / 2, y: b.top + b.height / 2 };
  })()`);
  assert(oldRowRect, `Legacy sidebar row not found for ${repoName}`);
  await oldApp.clickXY(oldRowRect.x, oldRowRect.y, "left");

  const beforeSt = await newApp.uiState();
  const prevTargetJson = JSON.stringify(beforeSt?.workspace?.selectedTarget || null);

  await newApp.clickLabel("筛选仓库...");
  await newApp.key("ctrl-a");
  await newApp.key("backspace");
  await newApp.type(repoName);
  await delay(180);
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
      if (repoName === "beta-ui" && (curTargetJson !== prevTargetJson || ["main", "develop"].includes(st?.currentRepo?.branch))) {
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
  await newApp.frame(2);
}

async function clickNewContextTab(newApp, tabIx) {
  const rootBtn = await newApp.find('id:"sidebar-ws-root-collapse"');
  const rb = rootBtn.elements[0].bounds;
  const inspBtn = await newApp.find('id:"ctx-toggle-inspector"');
  const ib = inspBtn.elements[0].bounds;
  const mainLeft = rb.x + rb.width + 16;
  const ty = ib.y + ib.height + 24;
  const tx = mainLeft + 38 + tabIx * 68;
  await newApp.clickXY(tx, ty);
  await delay(160);
  await newApp.frame(2);
}

async function ensureInspectorOpen(oldApp, newApp) {
  const oldOpen = await oldApp.cdp.evaluate(`Boolean(document.querySelector('.inspector'))`);
  if (!oldOpen) {
    await oldApp.clickSelector('.repository-actions .toolbar-icon-button', '展开详情面板');
  }
  const newSt = await newApp.uiState();
  if (!newSt?.zones?.showInspector) {
    await newApp.clickId('ctx-toggle-inspector');
  }
  await delay(180);
  await newApp.frame(3);
}

async function run() {
  const opts = parseArgs(process.argv.slice(2));
  await withParitySession(opts, async ({ cfg, oldApp, newApp, oldFixture, newFixture, pairShot }) => {
    const report = {
      module: "3-repo-header-sync-overview-inspector",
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
      console.log(`[M3] captured pair: ${name}`);
    };

    attachRemotesForBatchSync(oldFixture);
    attachRemotesForBatchSync(newFixture);

    // --- 1. Workspace 顶部头部、右侧详情面板展开/折叠、7 大分组、Workspace 内联改名与“刷新”按钮 (M3-01, M3-02, M3-18) ---
    await ensureInspectorOpen(oldApp, newApp);
    await oldApp.clickSelector(".inspector button", "折叠详情面板");
    await newApp.clickId("insp-close-default");
    await delay(160);
    await newApp.frame(2);
    assert((await newApp.uiState()).zones.showInspector === false, "DetailInspector close button must collapse panel");
    await ensureInspectorOpen(oldApp, newApp);

    await oldApp.clickSelector(".repository-actions .toolbar-button", "刷新");
    await newApp.clickId("ctx-ws-refresh");
    await delay(350);
    await oldApp.waitUntilIdle();
    await newApp.waitIdle();
    await newApp.frame(3);

    const oldWsSections = await oldApp.cdp.evaluate(`
      [...document.querySelectorAll(".inspector h2, .inspector h3, .inspector .inspector-section-title")].map((n) => (n.textContent || "").trim())
    `);
    const newInspPanel = await newApp.find('id:"detail-inspector-panel"');
    assert(newInspPanel.ok && newInspPanel.elements.length >= 1, "DetailInspector panel must be mounted");
    for (const secId of ["insp-section-runtime", "insp-section-git-env", "insp-section-security"]) {
      let f = await newApp.find(`id:${JSON.stringify(secId)}`, { allowError: true });
      if (!f.ok || (f.elements || []).length === 0) {
        await newApp.scroll('id:"detail-inspector-panel"', 0, -420, "pixel");
        await delay(120);
        await newApp.frame(2);
        f = await newApp.find(`id:${JSON.stringify(secId)}`);
      }
      assert(f.ok && f.elements.length >= 1, `Missing default DetailInspector section ${secId}`);
    }
    await newApp.scroll('id:"detail-inspector-panel"', 0, 500, "pixel");
    await delay(120);
    await newApp.frame(2);
    assert(oldWsSections.some((t) => t.includes("Workspace")), "Legacy DetailInspector Workspace section missing");

    // 内联重命名 Workspace 并保存 (M3-18)
    const oldWsInputRect = await oldApp.cdp.evaluate(`(() => {
      const inp = document.querySelector(".inspector input");
      if (!inp) return null;
      inp.focus();
      inp.select();
      const r = inp.getBoundingClientRect();
      return { x: r.left + r.width / 2, y: r.top + r.height / 2 };
    })()`);
    assert(oldWsInputRect, "Legacy DetailInspector Workspace name input not found");
    await oldApp.insertText("GitNest Parity WS");
    await delay(120);
    await oldApp.clickSelector(".inspector button", "保存");

    const saveBtn = await newApp.find('id:"insp-ws-rename-save"');
    const sb = saveBtn.elements[0].bounds;
    await newApp.clickXY(sb.x - 70, sb.y + sb.height / 2);
    await newApp.key("ctrl-a");
    await newApp.key("backspace");
    await newApp.type("GitNest Parity WS");
    await delay(140);
    await newApp.frame(2);
    await newApp.clickId("insp-ws-rename-save");
    await delay(260);
    await oldApp.waitUntilIdle();
    await newApp.waitIdle();

    await recordShot("01-ws-header-overview-inspector-dark-1440");
    report.checks.push({ id: "M3-01-M3-02-M3-18-ws-header-refresh-rename", passed: true });

    // --- 2. Workspace 四个页签切换与持久化 (M3-01) ---
    await oldApp.clickSelector('[role="tab"]', "仓库");
    await clickNewContextTab(newApp, 1);
    await delay(220);
    const newWsTabSt = await newApp.uiState();
    assert(
      String(newWsTabSt?.navigation?.workspaceTab || "").toLowerCase().includes("repositor"),
      `Expected workspaceTab=Repositories, got ${newWsTabSt?.navigation?.workspaceTab}`
    );
    await recordShot("02-ws-tabs-repositories-dark-1440");

    await oldApp.clickSelector('[role="tab"]', "概览");
    await clickNewContextTab(newApp, 0);
    await delay(180);

    // --- 3. OpenInControl 下拉菜单双端同时展开对比与 Esc 关闭 (M3-09, M3-10) ---
    // 先点开 newApp，再 Page.bringToFront 点开 oldApp，避免 oldApp blur 自动收起菜单
    const newOpenIn = await newApp.find('id:"ctx-ws-open-in"');
    const ob = newOpenIn.elements[0].bounds;
    await newApp.clickXY(ob.x + ob.width - 11, ob.y + ob.height / 2);
    await delay(180);
    await newApp.frame(2);
    const newOpenInItems = await newApp.find('role:menuitem');
    assert(newOpenInItems.ok && newOpenInItems.elements.length >= 1, "New OpenInControl popover must render menuitem entries");

    await oldApp.cdp.send("Page.bringToFront");
    await oldApp.clickSelector(".open-in-control button:last-of-type, button[aria-label*='应用'], button[title*='选择另一个本地应用']");
    await delay(180);
    await recordShot("03-ws-open-in-menu-dark-1440");

    await oldApp.pressKey("Escape", 0, "Escape", 27);
    await newApp.key("escape");
    await delay(160);
    await newApp.frame(2);
    report.checks.push({ id: "M3-09-M3-10-open-in-popover-and-esc", passed: true });

    // --- 4. Workspace 批量 Push 预检确认弹窗 (M3-03, M3-12) ---
    await oldApp.clickSelector(".repository-actions .toolbar-button", "Push");
    await newApp.clickId("ctx-ws-push");
    await pollUntil(
      "Legacy & New Batch Push RepositoryCommandDialog open",
      async () => {
        const oldDlg = await oldApp.cdp.evaluate(`Boolean(document.querySelector('[role="dialog"]'))`);
        const newSt = await newApp.uiState();
        return Boolean(oldDlg && newSt?.window?.hasActiveDialog);
      },
      { timeoutMs: 12_000, intervalMs: 150 }
    );
    const newConfirmPush = await newApp.find('label:"推送提交"');
    assert(newConfirmPush.ok && newConfirmPush.elements.length >= 1, "Batch Push dialog must show legacy action verb '推送提交'");
    await recordShot("04-ws-batch-push-preflight-dark-1440");

    await oldApp.clickSelector('[role="dialog"] button', "取消");
    await newApp.clickId("pf-cancel-btn");
    await delay(200);
    await newApp.frame(2);

    // --- 5. 单仓顶部头部、5 个页签（历史固定 1 徽标，无代码分析/无远程与标签管理按钮）、概览页 4 卡与未选提交详情面板 (M3-04, M3-05, M3-14..M3-16, M3-19) ---
    await selectSidebarRepo(oldApp, newApp, "alpha-core");
    await oldApp.clickSelector('[role="tab"]', "概览");
    await clickNewContextTab(newApp, 0);
    await delay(240);
    await newApp.frame(3);

    const removedRemoteBtn = await newApp.find('label:"远程与标签管理"', { allowError: true });
    assert((removedRemoteBtn.elements || []).length === 0, "Header must NOT render non-legacy '远程与标签管理' button");
    const ovChangesBtn = await newApp.find('id:"repo-ov-open-changes"');
    const ovHistBtn = await newApp.find('id:"repo-ov-goto-history"');
    assert(ovChangesBtn.ok && ovHistBtn.ok, "RepositoryOverview quick action buttons must be present");

    await recordShot("05-repo-overview-and-inspector-dark-1440");
    report.checks.push({ id: "M3-04-M3-05-M3-14-M3-19-single-repo-header-and-overview", passed: true });

    // --- 6. BranchSwitchDialog 列表（当前 / 切换 / 被占用）与方向键导航 (M3-07, M3-08) ---
    await oldApp.clickSelector(".header-branch-switcher");
    await newApp.clickId("ctx-branch-switcher");
    await pollUntil(
      "BranchSwitchDialog branch options loaded",
      async () => {
        const oldHas = await oldApp.cdp.evaluate(`document.querySelectorAll('[role="dialog"] button').length >= 3`);
        const newOpt = await newApp.find('id:"branch-switch-opt-hotfix/login"', { allowError: true });
        return Boolean(oldHas && newOpt.ok && (newOpt.elements || []).length >= 1);
      },
      { timeoutMs: 10_000, intervalMs: 140 }
    );
    await oldApp.pressKey("ArrowDown", 0, "ArrowDown", 40);
    await newApp.key("down");
    await delay(150);
    await newApp.frame(2);
    const occupiedOpt = await newApp.find('id:"branch-switch-opt-hotfix/login"');
    assert(occupiedOpt.ok && occupiedOpt.elements.length >= 1, "BranchSwitchDialog must render occupied worktree branch option");
    await recordShot("06-branch-switch-dialog-dark-1440");

    await oldApp.pressKey("Escape", 0, "Escape", 27);
    await newApp.key("escape");
    await delay(180);
    await newApp.frame(2);

    // --- 7. 干净仓库 beta-ui 通过头部分支切换弹窗发起预检确认并真实切换 Git 分支 (M3-07, M3-12 + Git CLI Check #1) ---
    await selectSidebarRepo(oldApp, newApp, "beta-ui");
    await oldApp.clickSelector('[role="tab"]', "概览");
    await clickNewContextTab(newApp, 0);
    await delay(200);

    await oldApp.clickSelector(".header-branch-switcher");
    await newApp.clickId("ctx-branch-switcher");
    await pollUntil(
      "beta-ui BranchSwitchDialog develop option loaded",
      async () => {
        const newOpt = await newApp.find('id:"branch-switch-opt-develop"', { allowError: true });
        return Boolean(newOpt.ok && (newOpt.elements || []).length >= 1);
      },
      { timeoutMs: 10_000, intervalMs: 140 }
    );
    await oldApp.clickSelector('[role="dialog"] button', "develop");
    await newApp.clickId("branch-switch-opt-develop");

    await pollUntil(
      "SwitchBranch RepositoryCommandDialog open",
      async () => {
        const oldConfirm = await oldApp.cdp.evaluate(`
          [...document.querySelectorAll('[role="dialog"] button')].some((b) => (b.textContent || "").includes("切换到 develop"))
        `);
        const newConfirm = await newApp.find('label:"切换到 develop"', { allowError: true });
        return Boolean(oldConfirm && newConfirm.ok && (newConfirm.elements || []).length >= 1);
      },
      { timeoutMs: 10_000, intervalMs: 140 }
    );
    await recordShot("07-branch-switch-preflight-dark-1440");

    await oldApp.clickSelector('[role="dialog"] button', "切换到 develop");
    await newApp.clickId("pf-confirm-btn");
    await pollUntil(
      "beta-ui switched to develop on disk in both fixtures",
      async () =>
        runGit(oldFixture.betaDir, ["branch", "--show-current"]) === "develop" &&
        runGit(newFixture.betaDir, ["branch", "--show-current"]) === "develop",
      { timeoutMs: 12_000, intervalMs: 150 }
    );
    await oldApp.waitUntilIdle();
    await newApp.waitIdle();
    report.gitChecks.push({
      id: "git-1-branch-switch-to-develop",
      oldBranch: runGit(oldFixture.betaDir, ["branch", "--show-current"]),
      newBranch: runGit(newFixture.betaDir, ["branch", "--show-current"])
    });

    // --- 8. M3-13 出队执行前二次状态比对（弹窗打开期间磁盘 HEAD 漂移 -> 点击确认必须立即中止且不切换分支！） ---
    await oldApp.clickSelector(".header-branch-switcher");
    await newApp.clickId("ctx-branch-switcher");
    await pollUntil(
      "beta-ui BranchSwitchDialog main option loaded",
      async () => {
        const newOpt = await newApp.find('id:"branch-switch-opt-main"', { allowError: true });
        return Boolean(newOpt.ok && (newOpt.elements || []).length >= 1);
      },
      { timeoutMs: 10_000, intervalMs: 140 }
    );
    await oldApp.clickSelector('[role="dialog"] button', "main");
    await newApp.clickId("branch-switch-opt-main");
    await pollUntil(
      "SwitchBranch -> main RepositoryCommandDialog open",
      async () => {
        const newConfirm = await newApp.find('label:"切换到 main"', { allowError: true });
        return Boolean(newConfirm.ok && (newConfirm.elements || []).length >= 1);
      },
      { timeoutMs: 10_000, intervalMs: 140 }
    );

    // 在用户尚未点击“切换到 main”确认前，在磁盘制造外部空提交改变 HEAD！
    runGit(oldFixture.betaDir, ["commit", "--allow-empty", "-m", "chore: external head drift"]);
    runGit(newFixture.betaDir, ["commit", "--allow-empty", "-m", "chore: external head drift"]);

    await oldApp.clickSelector('[role="dialog"] button', "切换到 main");
    await newApp.clickId("pf-confirm-btn");
    await delay(750);
    await oldApp.waitUntilIdle();
    await newApp.waitIdle();
    await newApp.frame(3);

    const oldBranchAfterDrift = runGit(oldFixture.betaDir, ["branch", "--show-current"]);
    const newBranchAfterDrift = runGit(newFixture.betaDir, ["branch", "--show-current"]);
    assert(
      oldBranchAfterDrift === "develop" && newBranchAfterDrift === "develop",
      `M3-13 secondary preflight revalidation MUST block execution on HEAD drift (old=${oldBranchAfterDrift}, new=${newBranchAfterDrift})`
    );
    await recordShot("08-preflight-secondary-drift-blocked-dark-1440");
    report.gitChecks.push({
      id: "git-2-m3-13-secondary-drift-aborted",
      oldBranchAfterDrift,
      newBranchAfterDrift
    });

    // --- 9. 单仓 Push + 远程推进 + Fetch（免弹窗）+ Pull --ff-only 真实 Git 验证 (M3-03, M3-05, M3-12 + Git CLI Checks #3 & #4) ---
    await selectSidebarRepo(oldApp, newApp, "alpha-core");
    await oldApp.clickSelector('[role="tab"]', "概览");
    await clickNewContextTab(newApp, 0);
    await delay(220);

    // 9a. 单仓 Push (ahead=2 -> 0)
    await oldApp.clickSelector(".repository-actions .toolbar-button", "Push");
    await newApp.clickId("ctx-repo-push");
    await pollUntil(
      "Single-repo Push preflight dialog open",
      async () => {
        const newConfirm = await newApp.find('label:"推送提交"', { allowError: true });
        return Boolean(newConfirm.ok && (newConfirm.elements || []).length >= 1);
      },
      { timeoutMs: 10_000, intervalMs: 140 }
    );
    await oldApp.clickSelector('[role="dialog"] button', "推送提交");
    await newApp.clickId("pf-confirm-btn");
    const expectedOldAlphaHead = runGit(oldFixture.alphaDir, ["rev-parse", "HEAD"]);
    const expectedNewAlphaHead = runGit(newFixture.alphaDir, ["rev-parse", "HEAD"]);
    await pollUntil(
      "Single-repo Push updated bareOrigin refs/heads/main",
      async () =>
        runGit(oldFixture.bareOrigin, ["rev-parse", "refs/heads/main"]) === expectedOldAlphaHead &&
        runGit(newFixture.bareOrigin, ["rev-parse", "refs/heads/main"]) === expectedNewAlphaHead,
      { timeoutMs: 15_000, intervalMs: 180 }
    );
    await oldApp.waitUntilIdle();
    await newApp.waitIdle();
    report.gitChecks.push({
      id: "git-3-single-repo-push-to-origin",
      oldOriginHead: expectedOldAlphaHead.slice(0, 8),
      newOriginHead: expectedNewAlphaHead.slice(0, 8)
    });

    // 9b. 暂存本地脏文件以便验证干净工作区下的远程推进 -> Fetch（免弹窗） -> Pull (behind=1 -> 0)
    runGit(oldFixture.alphaDir, ["stash", "push", "-u", "-m", "temp-for-pull-ff"]);
    runGit(newFixture.alphaDir, ["stash", "push", "-u", "-m", "temp-for-pull-ff"]);
    const oldRemoteNext = pushRemoteFastForwardCommit(oldFixture, "feat(remote): incoming ff commit");
    const newRemoteNext = pushRemoteFastForwardCommit(newFixture, "feat(remote): incoming ff commit");

    await oldApp.clickSelector(".repository-actions .toolbar-button", "Fetch");
    await newApp.clickId("ctx-repo-fetch");
    await delay(900);
    await oldApp.waitUntilIdle();
    await newApp.waitIdle();
    await newApp.frame(3);
    assert((await newApp.uiState()).window.hasActiveDialog === false, "Fetch must execute immediately without confirmation dialog");

    await oldApp.clickSelector(".repository-actions .toolbar-button", "Pull");
    await newApp.clickId("ctx-repo-pull");
    await pollUntil(
      "Single-repo Pull --ff-only preflight dialog open",
      async () => {
        const newConfirm = await newApp.find('label:"拉取并更新分支"', { allowError: true });
        return Boolean(newConfirm.ok && (newConfirm.elements || []).length >= 1);
      },
      { timeoutMs: 12_000, intervalMs: 150 }
    );
    await recordShot("09-repo-pull-ff-preflight-dark-1440");

    await oldApp.clickSelector('[role="dialog"] button', "拉取并更新分支");
    await newApp.clickLabel("拉取并更新分支");
    await pollUntil(
      "Single-repo Pull fast-forwarded local HEAD to remote commit",
      async () =>
        runGit(oldFixture.alphaDir, ["rev-parse", "HEAD"]) === oldRemoteNext &&
        runGit(newFixture.alphaDir, ["rev-parse", "HEAD"]) === newRemoteNext,
      { timeoutMs: 15_000, intervalMs: 180 }
    );
    report.gitChecks.push({
      id: "git-4-single-repo-fetch-and-pull-ff",
      oldPulledHead: oldRemoteNext.slice(0, 8),
      newPulledHead: newRemoteNext.slice(0, 8)
    });

    // 恢复 alpha-core 脏工作区并刷新快照，以便后续概览卡片与提交详情继续验证 3 项变更
    runGit(oldFixture.alphaDir, ["stash", "pop"]);
    runGit(newFixture.alphaDir, ["stash", "pop"]);
    await oldApp.clickSelector(".repository-actions .toolbar-button", "刷新");
    await newApp.clickId("ctx-repo-refresh");
    await delay(500);
    await oldApp.waitUntilIdle();
    await newApp.waitIdle();

    // --- 10. 概览页“最近提交”点击跳至历史页预选提交（收起默认详情面板） -> 点击历史提交行展开右侧提交详情 + “复制 ID”内联提示 (M3-15, M3-16, M3-20) ---
    await oldApp.clickSelector(".repository-overview-commit-row");
    await newApp.clickId("repo-ov-commit-row-0");

    await pollUntil(
      "Overview commit click jumped to History tab with commit preselected",
      async () => {
        const oldHist = await oldApp.cdp.evaluate(`
          Boolean(document.querySelector(".history-layout:not(.repository-history-skeleton) .commit-row"))
        `);
        const newSt = await newApp.uiState();
        return Boolean(oldHist && newSt?.navigation?.repoTab === "History" && (newSt?.workbench?.historyCount || 0) >= 4);
      },
      { timeoutMs: 12_000, intervalMs: 150 }
    );
    assert((await newApp.uiState()).zones.showInspector === false, "Overview -> History jump must match legacy by keeping inspector collapsed until commit row click");

    await oldApp.clickSelector(".commit-row");
    await newApp.clickId("dag-row-0");

    await pollUntil(
      "Commit row click opened Commit DetailInspector in both apps",
      async () => {
        const oldCopy = await oldApp.cdp.evaluate(`
          [...document.querySelectorAll(".inspector button")].some((b) => (b.textContent || "").includes("复制 ID"))
        `);
        const newCopy = await newApp.find('id:"insp-act-copy"', { allowError: true });
        return Boolean(oldCopy && newCopy.ok && (newCopy.elements || []).length >= 1);
      },
      { timeoutMs: 12_000, intervalMs: 150 }
    );

    await oldApp.clickSelector(".inspector button", "复制 ID");
    await newApp.clickId("insp-act-copy");
    await delay(180);
    await newApp.frame(2);
    const copyNotice = await newApp.find('id:"insp-commit-action-notice"');
    assert(copyNotice.ok && copyNotice.elements.length >= 1, "Commit DetailInspector must display inline 'Commit ID 已复制。' notice");
    await recordShot("10-overview-commit-to-history-inspector-dark-1440");

    // --- 11. 提交详情面板切换“变更文件”面包屑并打开左侧可调宽提交 Diff 抽屉 (M3-20) ---
    await oldApp.clickSelector("button[data-history-commit-view='files']");
    await newApp.clickId("insp-bc-files");
    await delay(350);
    await oldApp.waitUntilIdle();
    await newApp.waitIdle();
    await newApp.frame(3);
    const newDrawer = await newApp.find('id:"commit-diff-drawer"');
    assert(newDrawer.ok && newDrawer.elements.length === 1, "Commit Diff Drawer must open from DetailInspector files breadcrumb");
    await recordShot("11-commit-inspector-files-drawer-dark-1440");
    report.checks.push({ id: "M3-16-M3-20-commit-inspector-and-diff-drawer", passed: true });

    // --- 12. 未选提交详情面板“认证设置”按钮跳转到设置页认证分组 (M3-19) ---
    await oldApp.clickSelector('[role="tab"]', "概览");
    await clickNewContextTab(newApp, 0);
    await delay(220);
    await ensureInspectorOpen(oldApp, newApp);

    await oldApp.clickSelector(".inspector button", "认证设置");
    await newApp.clickId("insp-open-auth-settings");
    await delay(240);
    await newApp.frame(3);
    const stAfterAuth = await newApp.uiState();
    assert(
      String(stAfterAuth?.navigation?.surface || "").includes("Settings"),
      `Expected jump to Settings surface from 认证设置, got ${stAfterAuth?.navigation?.surface}`
    );
    await recordShot("12-inspector-auth-settings-jump-dark-1440");

    // 返回 alpha-core 单仓概览准备 1060x900 窄窗口与 Light 主题矩阵采样
    await oldApp.clickSelector(".activity-rail button", "Workspace 总览");
    await newApp.clickId("rail-nav-workspace");
    await delay(200);
    await selectSidebarRepo(oldApp, newApp, "alpha-core");
    await oldApp.clickSelector('[role="tab"]', "概览");
    await clickNewContextTab(newApp, 0);
    await delay(220);

    // --- 13. 1060x900 Dark 单仓头部紧凑图标按钮响应式收拢 (M3-06) ---
    await oldApp.setViewportSize(1060, 900);
    await newApp.resize(1060, 900);
    await delay(250);
    await newApp.frame(3);

    const newRefresh1060 = await newApp.find('id:"ctx-repo-refresh"');
    const newFetch1060 = await newApp.find('id:"ctx-repo-fetch"');
    assert(
      Math.round(newRefresh1060.elements[0].bounds.width) === 32 &&
        Math.round(newFetch1060.elements[0].bounds.width) === 32,
      `At 1060x900 header buttons without badge must collapse to 32px icon-only (refresh=${newRefresh1060.elements[0].bounds.width}, fetch=${newFetch1060.elements[0].bounds.width})`
    );
    await recordShot("13-narrow-repo-header-dark-1060");
    report.checks.push({ id: "M3-06-narrow-1060-icon-only-header", passed: true });

    // --- 14. 1060x900 Light Workspace 头部与右侧详情面板 (M3-01, M3-06, M3-18) ---
    await oldApp.clickSelector(".activity-rail button", "切换浅色主题");
    await newApp.clickId("rail-toggle-theme");
    await delay(220);
    await oldApp.clickSelector(".activity-rail button", "Workspace 总览");
    await newApp.clickId("rail-nav-workspace");
    await delay(240);
    await ensureInspectorOpen(oldApp, newApp);
    assert((await newApp.uiState()).palette.isDark === false, "New palette must be Light");
    await recordShot("14-narrow-ws-header-light-1060");

    // --- 15. 1440x900 Light 单仓概览与右侧详情面板 (M3-14, M3-19) ---
    await oldApp.setViewportSize(1440, 900);
    await newApp.resize(1440, 900);
    await delay(240);
    await selectSidebarRepo(oldApp, newApp, "alpha-core");
    await oldApp.clickSelector('[role="tab"]', "概览");
    await clickNewContextTab(newApp, 0);
    await delay(260);
    await ensureInspectorOpen(oldApp, newApp);
    await recordShot("15-repo-overview-light-1440");

    await writeFile(join(cfg.outDir, "report.json"), JSON.stringify(report, null, 2), "utf8");
    console.log(
      `[M3] ALL CHECKS PASSED (${report.checks.length} UI checks, ${report.gitChecks.length} Git CLI checks, ${report.screenshots.length} screenshot pairs)`
    );
  });
}

run()
  .then(() => process.exit(0))
  .catch((err) => {
    console.error("[M3] E2E FAILED:", err);
    process.exit(1);
  });
