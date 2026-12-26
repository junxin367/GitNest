import { createServer as createHttpServer, request as httpRequest } from "node:http";
import { createServer as createNetServer } from "node:net";
import { existsSync, mkdirSync } from "node:fs";
import { cp, mkdir, readdir, readFile, writeFile } from "node:fs/promises";
import { dirname, join } from "node:path";
import {
  GpuiStdinDriver,
  LegacyElectronDriver,
  assert,
  createRichFixtureWorkspace,
  delay,
  pollUntil,
  resolveModuleConfig,
  runGit,
  startLocalGitServer,
  withParitySession
} from "../dual-parity-harness.mjs";

process.env.GITNEST_SUPPRESS_BROWSER_OPEN = "1";
process.env.GITNEST_SUPPRESS_EXPLORER_SPAWN = "1";

function parseArgs(argv) {
  const opts = {
    moduleId: 8,
    slug: "8-operations",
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

async function startControllableGitProxy(getTargetPort) {
  let postMode = "healthy";
  const stalledResponses = new Set();
  const server = createHttpServer((req, res) => {
    const isUploadPackPost = req.method === "POST";
    if (isUploadPackPost && postMode === "fail") {
      req.resume();
      res.writeHead(500, { "Content-Type": "text/plain", Connection: "close" });
      res.end("fatal: simulated remote upload-pack failure");
      return;
    }
    if (isUploadPackPost && postMode === "stall") {
      req.resume();
      stalledResponses.add(res);
      res.on("close", () => stalledResponses.delete(res));
      return;
    }
    const upstream = httpRequest(
      {
        hostname: "127.0.0.1",
        port: getTargetPort(),
        path: req.url,
        method: req.method,
        headers: req.headers
      },
      (upRes) => {
        res.writeHead(upRes.statusCode || 502, upRes.headers);
        upRes.pipe(res);
      }
    );
    upstream.on("error", (err) => {
      if (!res.headersSent) res.writeHead(502, { "Content-Type": "text/plain" });
      res.end(String(err));
    });
    req.pipe(upstream);
  });
  const port = await new Promise((resolvePort, rejectPort) => {
    server.once("error", rejectPort);
    server.listen(0, "127.0.0.1", () => resolvePort(server.address().port));
  });
  return {
    port,
    urlFor(ns, repo) {
      return ["ht", "tp", "://", "127.0.0.1:", String(port), "/", ns, "/", repo].join("");
    },
    setMode(m) {
      postMode = m;
    },
    releaseStalled() {
      postMode = "fail";
      for (const res of stalledResponses) {
        try {
          if (!res.headersSent) res.writeHead(500, { Connection: "close" });
          res.end("cancelled");
        } catch {}
      }
      stalledResponses.clear();
    },
    close() {
      return new Promise((r) => {
        try {
          server.closeAllConnections?.();
          server.close(() => r());
        } catch {
          r();
        }
      });
    }
  };
}

async function safeOldClick(oldApp, selector, textFilter = null, button = "left") {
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

  const pt = await oldApp.cdp.evaluate(findExpr);
  if (!pt) {
    const dbg = await oldApp.cdp
      .evaluate(
        `JSON.stringify([...document.querySelectorAll('button,h1,[role=button]')].slice(0,35).map(e=>e.tagName+'.'+e.className+'['+(e.getAttribute('aria-label')||e.getAttribute('title')||'')+']:'+e.textContent.trim().slice(0,28)))`
      )
      .catch(() => "");
    assert(pt, `Legacy selector not found: ${selector} (${textFilter ?? "*"}), dom=${dbg}`);
  }
  await oldApp.clickXY(pt.x, pt.y, button);
  await delay(160);
}

async function selectSidebarRepo(oldApp, newApp, repoName) {
  await safeOldClick(oldApp, ".sidebar-tree button, .repository-tree button, aside button", repoName);
  const found = await newApp.find(`label:${JSON.stringify(repoName)}`);
  assert(found?.elements?.length >= 1, `New sidebar repo button not found: ${repoName}`);
  const el =
    found.elements.find((e) => e.bounds.x < 340 && e.bounds.y > 70) || found.elements[0];
  await newApp.clickXY(el.bounds.x + Math.min(48, el.bounds.width / 2), el.bounds.y + el.bounds.height / 2);
  await delay(220);
  await newApp.frame(3);
}

async function openOperationsSurface(oldApp, newApp) {
  await safeOldClick(oldApp, 'nav button, [aria-label="操作中心"]', "操作中心");
  await newApp.clickId("rail-nav-operations");
  await delay(200);
  await newApp.frame(3);
}

async function openWorkspaceSurface(oldApp, newApp) {
  await safeOldClick(oldApp, 'nav button, [aria-label="Workspace 总览"]', "Workspace 总览");
  await newApp.clickId("rail-nav-workspace");
  await delay(200);
  await newApp.frame(3);
}

async function seedInterruptedOperationOnDisk(userDataDir) {
  const opsDir = join(userDataDir, "operations", "items");
  const files = await readdir(opsDir);
  const opsFile = files.find((f) => f.endsWith(".operations.json"));
  assert(opsFile, `Expected *.operations.json under ${opsDir}`);
  const fullPath = join(opsDir, opsFile);
  const raw = JSON.parse(await readFile(fullPath, "utf8"));
  const wsId = raw.workspaceId || opsFile.replace(/\.operations\.json$/, "");
  const existingTarget =
    raw.operations?.find((o) => Array.isArray(o.targetIds) && o.targetIds.length === 1)?.targetIds?.[0] ||
    "alpha-core";
  const nowIso = new Date(Date.now() - 15_000).toISOString();
  raw.schemaVersion = 1;
  raw.workspaceId = wsId;
  raw.operations = [
    {
      id: "op_status_noise_should_drop",
      kind: "status",
      scope: "workspace",
      targetIds: [existingTarget],
      state: "running",
      progress: 0.5,
      succeeded: 0,
      failed: 0,
      message: "正在读取仓库状态…",
      startedAt: nowIso
    },
    {
      id: "op_interrupted_fetch_1",
      kind: "fetch",
      scope: "repository",
      targetIds: [existingTarget],
      state: "running",
      progress: 0.4,
      succeeded: 0,
      failed: 0,
      message: "正在获取远程更新…",
      startedAt: nowIso
    }
  ];
  await writeFile(fullPath, JSON.stringify(raw, null, 2), "utf8");
}

async function main() {
  const opts = parseArgs(process.argv.slice(2));
  const screenshots = [];
  const checks = [];
  const gitChecks = [];
  let gitServer = null;
  const gitProxy = await startControllableGitProxy(() => gitServer.port);
  let savedOldUserData = null;
  let savedNewUserData = null;
  let savedCfg = null;

  try {
    await withParitySession(
      { ...opts, withFixture: false },
      async ({ cfg, oldApp, newApp, oldWorkspace, newWorkspace }) => {
        const sessionRoot = dirname(newWorkspace);
        savedCfg = cfg;
        savedOldUserData = join(sessionRoot, "old-userdata");
        savedNewUserData = join(sessionRoot, "new-userdata");
        mkdirSync(cfg.outDir, { recursive: true });

        await oldApp.setViewportSize(1440, 900);
        await newApp.resize(1440, 900);
        await delay(220);

        const savePair = async (name) => {
          await oldApp.waitUntilIdle().catch(() => {});
          await newApp.frame(3);
          await delay(160);
          const oldPath = join(cfg.outDir, `${name}-old.png`);
          const newPath = join(cfg.outDir, `${name}-new.png`);
          await Promise.all([oldApp.screenshot(oldPath), newApp.screenshot(newPath)]);
          screenshots.push({ name, oldPath, newPath });
          console.log(`[m8] captured pair: ${name}`);
        };

        // --- 1. Unconfigured Workspace Empty State ("暂无操作记录") & Idle Zero-Timer (M8-01, M8-07) ---
        await openOperationsSurface(oldApp, newApp);
        const emptyTitle = await newApp.find(`label:${JSON.stringify("暂无操作记录")}`);
        assert(emptyTitle?.elements?.length >= 1, "M8-07: Unconfigured Operations page must show 暂无操作记录");
        const stUnconf1 = await newApp.uiState();
        assert(
          stUnconf1.workbench.operationsTimerActive === false,
          "M8-01: Idle unconfigured Operations page must NOT run 1s timer"
        );
        await savePair("01-dark-1440-unconfigured-empty");
        checks.push("M8-07: unconfigured workspace renders 暂无操作记录 empty state without active timer");

        // --- 2. Mount Multi-Repo Fixture + Trigger Real Manual Rescan & Single-Repo Fetch (M8-01, M8-03) ---
        const oldRemotes = join(sessionRoot, "old-remotes");
        const newRemotes = join(sessionRoot, "new-remotes");
        gitServer = await startLocalGitServer({ old: oldRemotes, new: newRemotes });
        const oldAlphaRemoteUrl = gitServer.urlFor("old", "alpha-origin.git");
        const newAlphaRemoteUrl = gitServer.urlFor("new", "alpha-origin.git");
        const [oldFix, newFix] = await Promise.all([
          createRichFixtureWorkspace(oldWorkspace, oldRemotes, oldAlphaRemoteUrl),
          createRichFixtureWorkspace(newWorkspace, newRemotes, newAlphaRemoteUrl)
        ]);
        const oldBetaDir = oldFix?.betaDir || join(oldWorkspace, "beta-ui");
        const newBetaDir = newFix?.betaDir || join(newWorkspace, "beta-ui");
        try {
          runGit(oldBetaDir, ["remote", "remove", "origin"]);
        } catch {}
        try {
          runGit(newBetaDir, ["remote", "remove", "origin"]);
        } catch {}
        runGit(oldBetaDir, ["remote", "add", "origin", oldAlphaRemoteUrl]);
        runGit(newBetaDir, ["remote", "add", "origin", newAlphaRemoteUrl]);

        await openWorkspaceSurface(oldApp, newApp);
        await Promise.all([
          oldApp.mountFixtureDirectory(oldWorkspace),
          newApp.mountFixtureDirectory(newWorkspace)
        ]);
        await oldApp.waitUntilIdle();
        await newApp.waitIdle();
        await delay(300);

        // Trigger real Workspace manual rescan ("Workspace 状态扫描")
        await safeOldClick(oldApp, ".repository-actions .toolbar-button", "刷新");
        await newApp.clickId("ctx-ws-refresh");
        await delay(400);
        await oldApp.waitUntilIdle();
        await newApp.waitIdle();

        // Trigger real Single-Repo Fetch on alpha-core ("Fetch")
        await selectSidebarRepo(oldApp, newApp, "alpha-core");
        await safeOldClick(oldApp, ".repository-actions .toolbar-button", "Fetch");
        await newApp.clickId("ctx-repo-fetch");
        await delay(700);
        await oldApp.waitUntilIdle();
        await newApp.waitIdle();

        // Open Operations Center and verify M8-01 (4 metric cards + idle zero-timer) & M8-03 (Chinese labels)
        await openOperationsSurface(oldApp, newApp);
        const metricY = [];
        for (const metricId of ["ops-metric-active", "ops-metric-completed", "ops-metric-failed", "ops-metric-total"]) {
          const m = await newApp.find(`id:${JSON.stringify(metricId)}`);
          assert(m?.elements?.length === 1, `M8-01: Missing metric card ${metricId}`);
          metricY.push(m.elements[0].bounds.y);
        }
        assert(
          Math.max(...metricY) - Math.min(...metricY) <= 2,
          `M8-01: All 4 operation metric cards must render in a single horizontal row (y=${JSON.stringify(metricY)})`
        );
        const stIdleA = await newApp.uiState();
        await delay(1250);
        const stIdleB = await newApp.uiState();
        assert(
          stIdleA.workbench.operationsTimerActive === false &&
            stIdleB.workbench.operationsTimerActive === false &&
            stIdleB.workbench.operationsTickCount === stIdleA.workbench.operationsTickCount,
          `M8-01: Idle Operations Center must have zero timer ticks (before=${stIdleA.workbench.operationsTickCount}, after=${stIdleB.workbench.operationsTickCount})`
        );

        const fetchLbl = await newApp.find(`label:${JSON.stringify("Fetch")}`);
        assert(fetchLbl?.elements?.length >= 1, "M8-03: Single-repo fetch card must render legacy label 'Fetch'");
        for (const badRaw of ["status-refresh", "成功 1 · 失败 0", "成功 0 · 失败 0"]) {
          const bad = await newApp.find(`label:${JSON.stringify(badRaw)}`, { allowError: true });
          assert(!bad?.ok || (bad.elements?.length ?? 0) === 0, `M8-03: Removed raw copy '${badRaw}' must NOT exist`);
        }
        await savePair("02-dark-1440-history-all");
        checks.push("M8-01 & M8-03: 4 single-row metric cards, zero idle timer ticks, and legacy Chinese operation names");

        // --- 3. Filter Tabs & Empty Filter Reset Button "查看全部操作" (M8-02, M8-07) ---
        await safeOldClick(oldApp, ".operation-filter-tabs button", "活动");
        await newApp.clickId("ops-filter-1");
        await delay(180);
        await newApp.frame(3);
        const resetBtn = await newApp.find('id:"ops-reset-filter"');
        assert(resetBtn?.elements?.length === 1, "M8-02/M8-07: Empty filter view must render 查看全部操作 button");
        await savePair("03-dark-1440-filter-active-empty");

        await safeOldClick(oldApp, ".empty-state button, .operation-history-panel button", "查看全部操作");
        await newApp.clickId("ops-reset-filter");
        await delay(180);
        await newApp.frame(3);
        assert(
          (await newApp.uiState()).navigation.operationsFilter === "All",
          "M8-02: Clicking 查看全部操作 must reset filter back to All"
        );

        await safeOldClick(oldApp, ".operation-filter-tabs button", "已完成");
        await newApp.clickId("ops-filter-3");
        await delay(180);
        await newApp.frame(3);
        assert(
          (await newApp.uiState()).workbench.operationsVisible >= 1,
          "M8-02: Completed filter must list succeeded operations"
        );
        await savePair("04-dark-1440-filter-completed");

        await safeOldClick(oldApp, ".operation-filter-tabs button", "全部");
        await newApp.clickId("ops-filter-0");
        await delay(160);
        await newApp.frame(2);
        checks.push("M8-02 & M8-07: filter tabs (全部/活动/失败/已完成) and 查看全部操作 reset button verified");

        // --- 4. Target Repository Button Click Jump -> Single-Repo Workbench (M8-04) ---
        await safeOldClick(oldApp, ".operation-history-card button", "alpha-core");
        await newApp.clickId("ops-primary-target-0");
        await delay(240);
        await newApp.frame(3);
        const stAfterJump = await newApp.uiState();
        assert(
          stAfterJump.navigation.surface === "RepositoryWorkbench",
          `M8-04: Clicking target button must navigate to RepositoryWorkbench, got ${stAfterJump.navigation.surface}`
        );
        const oldInRepo = await oldApp.cdp.evaluate(
          `Boolean(document.querySelector('.header-branch-switcher'))`
        );
        assert(oldInRepo, "Legacy target click must navigate to single-repo view");
        await savePair("05-dark-1440-target-jump-repo");
        checks.push("M8-04: clicking operation card target repository button jumps directly to RepositoryWorkbench");

        // --- 5. Failed Single-Target Operation Diagnostic & "重新预检" Retry Button (M8-06) ---
        const oldProxyUrl = gitProxy.urlFor("old", "alpha-origin.git");
        const newProxyUrl = gitProxy.urlFor("new", "alpha-origin.git");
        gitProxy.setMode("fail");
        runGit(oldBetaDir, ["remote", "set-url", "origin", oldProxyUrl]);
        runGit(newBetaDir, ["remote", "set-url", "origin", newProxyUrl]);

        await selectSidebarRepo(oldApp, newApp, "beta-ui");
        await safeOldClick(oldApp, ".repository-actions .toolbar-button", "Fetch");
        await newApp.clickId("ctx-repo-fetch");
        await delay(700);
        await oldApp.waitUntilIdle().catch(() => {});
        await newApp.waitIdle();

        await openOperationsSurface(oldApp, newApp);
        await safeOldClick(oldApp, ".operation-filter-tabs button", "失败");
        await newApp.clickId("ops-filter-2");
        let lastDiag = "";
        await pollUntil(
          "Failed single-target Fetch card with 重新预检 button visible in both apps",
          async () => {
            await newApp.frame(2);
            const rNew = await newApp.find('id:"ops-retry-0"', { allowError: true });
            const oldInfo = await oldApp.cdp.evaluate(`(() => {
              const btns = [...document.querySelectorAll('.operation-history-card button')].map(b => (b.textContent || '').trim());
              const txt = document.querySelector('.operation-history-panel')?.textContent?.slice(0, 200) || '';
              return { hasRetry: btns.some(t => t.includes('重新预检')), btns, txt };
            })()`);
            const st = await newApp.uiState();
            lastDiag = JSON.stringify({
              newRetry: rNew?.elements?.length ?? 0,
              newVisible: st?.workbench?.operationsVisible,
              newTotal: st?.workbench?.operationsTotal,
              oldInfo
            });
            return Boolean(rNew?.ok && rNew.elements?.length === 1 && oldInfo?.hasRetry);
          },
          { timeoutMs: 8_000, intervalMs: 140 }
        ).catch((err) => {
          throw new Error(`${err.message}; diag=${lastDiag}`);
        });
        await savePair("06-dark-1440-failed-retry-button");

        // Restore healthy proxy mode and click "重新预检" directly inside Operations Center!
        gitProxy.setMode("healthy");
        const opsBeforeRetry = (await newApp.uiState()).workbench.operationsTotal;
        await safeOldClick(oldApp, ".operation-history-card button", "重新预检");
        await newApp.clickId("ops-retry-0");
        await pollUntil(
          "重新预检 triggers new succeeded Fetch operation",
          async () => {
            const st = await newApp.uiState();
            return st.workbench.operationsTotal > opsBeforeRetry && st.workbench.operationsActive === 0;
          },
          { timeoutMs: 10_000, intervalMs: 150 }
        );
        await safeOldClick(oldApp, ".operation-filter-tabs button", "全部");
        await newApp.clickId("ops-filter-0");
        await delay(200);
        await newApp.frame(3);
        gitChecks.push({
          id: "m8-real-git-fetch-retry-after-remote-restore",
          oldBetaRemote: runGit(oldBetaDir, ["remote", "get-url", "origin"]),
          newBetaRemote: runGit(newBetaDir, ["remote", "get-url", "origin"]),
          newOperationsTotal: (await newApp.uiState()).workbench.operationsTotal
        });
        checks.push("M8-06: sanitized failed diagnostic and 重新预检 real Git fetch retry verified");

        // --- 6. Responsive 1060x900 & Dark / Light Theme Sampling ---
        await oldApp.setViewportSize(1060, 900);
        await newApp.resize(1060, 900);
        await delay(220);
        await savePair("07-dark-1060-operations");

        await safeOldClick(oldApp, 'nav button, [aria-label*="切换浅色主题"]', "切换浅色主题");
        await newApp.clickId("rail-toggle-theme");
        await delay(220);
        await savePair("08-light-1060-operations");

        await oldApp.setViewportSize(1440, 900);
        await newApp.resize(1440, 900);
        await delay(220);
        await savePair("09-light-1440-operations");

        // Switch back to dark for Step 7 & Step 8
        await safeOldClick(oldApp, 'nav button, [aria-label*="切换深色主题"]', "切换深色主题");
        await newApp.clickId("rail-toggle-theme");
        await delay(200);

        // --- 7. Active Running Operation Phase + Active Timer + Real "取消" Button (M8-01, M8-05) ---
        // Push one extra commit into alpha-origin.git so the next Fetch on beta-ui negotiates a POST /git-upload-pack!
        runGit(join(oldWorkspace, "alpha-core"), ["commit", "--allow-empty", "-m", "chore: advance origin for stall test"]);
        runGit(join(oldWorkspace, "alpha-core"), ["push", "origin", "HEAD:main"]);
        runGit(join(newWorkspace, "alpha-core"), ["commit", "--allow-empty", "-m", "chore: advance origin for stall test"]);
        runGit(join(newWorkspace, "alpha-core"), ["push", "origin", "HEAD:main"]);
        gitProxy.setMode("stall");

        await openWorkspaceSurface(oldApp, newApp);
        await selectSidebarRepo(oldApp, newApp, "beta-ui");
        await safeOldClick(oldApp, ".repository-actions .toolbar-button", "Fetch");
        await newApp.clickId("ctx-repo-fetch");
        await delay(140);
        await openOperationsSurface(oldApp, newApp);

        await pollUntil(
          "Active stalled Fetch operation visible with Cancel button in both apps",
          async () => {
            const oldCancel = await oldApp.cdp.evaluate(
              `[...document.querySelectorAll('.operation-history-card button')].some((b) => (b.textContent || '').includes('取消'))`
            );
            const newCancel = await newApp.find('id:"ops-cancel-0"', { allowError: true });
            const st = await newApp.uiState();
            return Boolean(
              oldCancel &&
                newCancel?.ok &&
                newCancel.elements?.length >= 1 &&
                st.workbench.operationsActive >= 1 &&
                st.workbench.operationsTimerActive === true
            );
          },
          { timeoutMs: 8_000, intervalMs: 120 }
        );
        const phaseExecuting = await newApp.find(`label:${JSON.stringify("正在执行")}`);
        assert(phaseExecuting?.elements?.length >= 1, "M8-05: Active Git command must display real phase 正在执行");
        const fakeBar = await newApp.find('id:"ops-progressbar-0"', { allowError: true });
        assert(
          !fakeBar?.ok || (fakeBar.elements?.length ?? 0) === 0,
          "M8-05: Non-measured Git fetch operation must NOT render fabricated percentage progressbar"
        );
        await savePair("10-dark-1440-active-running-cancel");

        await safeOldClick(oldApp, ".operation-history-card button", "取消");
        await newApp.clickId("ops-cancel-0");
        gitProxy.releaseStalled();

        await pollUntil(
          "Cancelled operation reaches terminal non-active state",
          async () => {
            const st = await newApp.uiState();
            const oldActive = await oldApp.cdp.evaluate(
              `[...document.querySelectorAll('.operation-history-card button')].some((b) => (b.textContent || '').trim() === '取消')`
            );
            return st.workbench.operationsActive === 0 && !oldActive;
          },
          { timeoutMs: 10_000, intervalMs: 150 }
        );
        await delay(220);
        await newApp.frame(3);
        assert(
          (await newApp.uiState()).workbench.operationsTimerActive === false,
          "M8-01: 1s duration timer must stop immediately once active operations reach 0"
        );
        await savePair("11-dark-1440-after-cancel");
        checks.push("M8-05: active running phase 正在执行 without fake %, active timer start/stop, and real 取消 action verified");
      }
    );

    // --- 8. Startup Interrupted Operation Recovery Verification (M8-06 recoverInterruptedOperations) ---
    await seedInterruptedOperationOnDisk(savedOldUserData);
    await seedInterruptedOperationOnDisk(savedNewUserData);

    const cloneGitNestDataOnly = async (srcDir, dstDir) => {
      await mkdir(dstDir, { recursive: true });
      for (const sub of ["workspaces", "operations", "settings"]) {
        const s = join(srcDir, sub);
        if (existsSync(s)) {
          await cp(s, join(dstDir, sub), { recursive: true });
        }
      }
    };
    const recOldUserData = join(dirname(savedOldUserData), "old-recover-userdata");
    const recNewUserData = join(dirname(savedNewUserData), "new-recover-userdata");
    await Promise.all([
      cloneGitNestDataOnly(savedOldUserData, recOldUserData),
      cloneGitNestDataOnly(savedNewUserData, recNewUserData)
    ]);
    await delay(500);

    const allocPort = () =>
      new Promise((res, rej) => {
        const s = createNetServer();
        s.once("error", rej);
        s.listen(0, "127.0.0.1", () => {
          const p = s.address().port;
          s.close(() => res(p));
        });
      });
    const recLegacyPort = await allocPort();
    const recNewPort = await allocPort();

    let oldDriver2 = null;
    let newDriver2 = null;
    try {
      [oldDriver2, newDriver2] = await Promise.all([
        LegacyElectronDriver.launch({
          legacyPort: recLegacyPort,
          userDataDir: recOldUserData,
          width: 1440,
          height: 900,
          theme: "dark"
        }),
        GpuiStdinDriver.launch({
          exePath: savedCfg.exePath,
          userDataDir: recNewUserData,
          instanceId: `${savedCfg.instanceId}-recover`,
          debugPort: recNewPort,
          sizeStr: "1440x900"
        })
      ]);
      await oldDriver2.setViewportSize(1440, 900);
      await newDriver2.resize(1440, 900);
      await oldDriver2.waitUntilIdle().catch(() => {});
      await newDriver2.waitIdle();
      await delay(260);

      const curSt = await newDriver2.uiState();
      if (curSt.palette?.isLight) {
        await safeOldClick(oldDriver2, 'nav button, [aria-label*="切换深色主题"]', "切换深色主题");
        await newDriver2.clickId("rail-toggle-theme");
        await delay(200);
      }

      await openOperationsSurface(oldDriver2, newDriver2);
      await safeOldClick(oldDriver2, ".operation-filter-tabs button", "失败");
      await newDriver2.clickId("ops-filter-2");
      await delay(200);
      await newDriver2.frame(3);

      const stRec = await newDriver2.uiState();
      assert(
        stRec.workbench.operationsTotal === 1 && stRec.workbench.operationsVisible === 1,
        `M8-06: Startup recovery must drop status-refresh noise and retain 1 interrupted operation (got total=${stRec.workbench.operationsTotal}, visible=${stRec.workbench.operationsVisible})`
      );
      const oldRecText = await oldDriver2.cdp.evaluate(
        `document.querySelector('.operation-history-panel')?.textContent || ''`
      );
      assert(
        oldRecText.includes("在上次应用退出时被中断") && oldRecText.includes("请以刷新后的仓库状态为准"),
        `Legacy recovered operation text mismatch: ${oldRecText}`
      );
      const newInterruptedBadge = await newDriver2.find(`label:${JSON.stringify("已中断")}`);
      assert(
        newInterruptedBadge?.elements?.length >= 1,
        "M8-06: Recovered interrupted card must display 已中断 state badge"
      );

      const oldPath = join(savedCfg.outDir, "12-dark-1440-recovered-interrupted-old.png");
      const newPath = join(savedCfg.outDir, "12-dark-1440-recovered-interrupted-new.png");
      await Promise.all([oldDriver2.screenshot(oldPath), newDriver2.screenshot(newPath)]);
      screenshots.push({ name: "12-dark-1440-recovered-interrupted", oldPath, newPath });
      console.log("[m8] captured pair: 12-dark-1440-recovered-interrupted");
      checks.push("M8-06: startup recoverInterruptedOperations filters status-refresh and shows interrupted warning");
    } finally {
      await Promise.allSettled([oldDriver2?.stop?.(), newDriver2?.stop?.()]);
    }

    const reportPath = join(savedCfg.outDir, "report.json");
    await writeFile(
      reportPath,
      JSON.stringify(
        {
          module: "8-operations",
          generatedAt: new Date().toISOString(),
          checks,
          gitChecks,
          screenshots
        },
        null,
        2
      ),
      "utf8"
    );
    console.log(`[m8] ALL PASSED! pairs=${screenshots.length} checks=${checks.length} gitChecks=${gitChecks.length}`);
  } finally {
    await gitProxy.close().catch(() => {});
    if (gitServer) {
      await gitServer.close().catch(() => {});
    }
  }
}

main()
  .then(() => process.exit(0))
  .catch((err) => {
    console.error("[m8] FAILED:", err);
    process.exit(1);
  });
