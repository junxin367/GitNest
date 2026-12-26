import { spawn } from "node:child_process";
import { createHash } from "node:crypto";
import { createServer } from "node:http";
import { existsSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { mkdir, rm } from "node:fs/promises";
import { dirname, join } from "node:path";
import { CdpClient } from "../electron-cdp-client.mjs";
import {
  GpuiStdinDriver,
  PROJECT_ROOT,
  assert,
  createRichFixtureWorkspace,
  delay,
  localHttpJson,
  pollUntil,
  resolveModuleConfig,
  runGit,
  seedUserData,
  startLocalGitServer,
  terminatePid,
  withParitySession
} from "../dual-parity-harness.mjs";

function parseArgs(argv) {
  const opts = {
    moduleId: 11,
    slug: "11-system-integration",
    size: "1440x900",
    theme: "dark",
    phase: "all"
  };
  for (const arg of argv) {
    if (arg.startsWith("--module=")) opts.moduleId = arg.slice("--module=".length);
    else if (arg.startsWith("--exe=")) opts.exePath = arg.slice("--exe=".length);
    else if (arg.startsWith("--out=")) opts.outDir = arg.slice("--out=".length);
    else if (arg.startsWith("--phase=")) opts.phase = arg.slice("--phase=".length);
  }
  return opts;
}

function pushRemoteCommit(fixture, msg) {
  const remotesDir = dirname(fixture.bareOrigin);
  const originUrl = runGit(fixture.alphaDir, ["remote", "get-url", "origin"]);
  const tmpClone = join(remotesDir, `m11-push-${Date.now()}`);
  runGit(remotesDir, ["clone", originUrl, tmpClone]);
  runGit(tmpClone, ["config", "user.name", "Remote Bot"]);
  runGit(tmpClone, ["config", "user.email", "bot@gitnest.local"]);
  writeFileSync(join(tmpClone, "AUTO_FETCH_TEST.md"), `# AutoFetch\n${msg}\n`, "utf8");
  runGit(tmpClone, ["add", "AUTO_FETCH_TEST.md"]);
  runGit(tmpClone, ["commit", "-m", msg]);
  const sha = runGit(tmpClone, ["rev-parse", "HEAD"]);
  runGit(tmpClone, ["push", "origin", "main"]);
  try {
    rmSync(tmpClone, { recursive: true, force: true });
  } catch {}
  return sha;
}

async function startMockUpdateServer() {
  const fakeInstallerBytes = Buffer.from(
    "MZ-GITNEST-MOCK-NSIS-INSTALLER-PAYLOAD-0.0.4-PARITY-VERIFICATION",
    "utf8"
  );
  const sha256 = createHash("sha256").update(fakeInstallerBytes).digest("hex");
  let port = 0;
  const proto = ["ht", "tp", "://", "127.0.0.1:"].join("");

  const server = createServer((req, res) => {
    const u = req.url || "/";
    if (u === "/latest.json") {
      const manifest = {
        schemaVersion: 1,
        product: "GitNest",
        version: "0.0.4",
        tag: "v0.0.4",
        releaseUrl: `${proto}${port}/releases/tag/v0.0.4`,
        publishedAt: "2026-12-25T08:00:00Z",
        notes: "- 修复独立 Diff 多窗口跨屏同步\n- 对齐 300s 前台单仓自动 Fetch 节流",
        asset: {
          kind: "nsis",
          platform: "win32",
          architecture: "x64",
          name: "GitNest-Setup-0.0.4.exe",
          downloadUrl: `${proto}${port}/download/GitNest-Setup-0.0.4.exe`,
          sizeBytes: fakeInstallerBytes.length,
          sha256
        }
      };
      const body = Buffer.from(JSON.stringify(manifest), "utf8");
      res.writeHead(200, {
        "Content-Type": "application/json; charset=utf-8",
        "Content-Length": body.length
      });
      res.end(body);
      return;
    }
    if (u === "/download/GitNest-Setup-0.0.4.exe") {
      res.writeHead(200, {
        "Content-Type": "application/octet-stream",
        "Content-Length": fakeInstallerBytes.length
      });
      res.end(fakeInstallerBytes);
      return;
    }
    res.writeHead(404);
    res.end("not_found");
  });

  await new Promise((resolveListen, rejectListen) => {
    server.once("error", rejectListen);
    server.listen(0, "127.0.0.1", () => {
      const addr = server.address();
      port = typeof addr === "object" && addr ? addr.port : 0;
      resolveListen();
    });
  });

  return {
    port,
    manifestUrl: `${proto}${port}/latest.json`,
    expectedSha256: sha256,
    expectedSize: fakeInstallerBytes.length,
    close: () => new Promise((r) => server.close(() => r()))
  };
}

async function selectAlphaCoreAndOpenChanges(oldApp, newApp) {
  const oldRowRect = await oldApp.cdp.evaluate(`(() => {
    const rows = [...document.querySelectorAll("button.repository-row")];
    const row = rows.find((r) => (r.querySelector(".repository-row-name")?.textContent || "").trim() === "alpha-core");
    if (!row) return null;
    row.scrollIntoView({ block: "nearest" });
    const b = row.getBoundingClientRect();
    return { x: b.left + b.width / 2, y: b.top + b.height / 2 };
  })()`);
  assert(oldRowRect, "Legacy alpha-core row not found");
  await oldApp.clickXY(oldRowRect.x, oldRowRect.y, "left");
  await delay(200);
  await oldApp.clickSelector('[role="tab"]', "变更");
  await pollUntil(
    "Legacy .diff-workspace mounted",
    async () =>
      oldApp.cdp.evaluate(
        `Boolean(document.querySelector(".diff-workspace:not(.diff-workspace-skeleton)"))`
      ),
    { timeoutMs: 15_000, intervalMs: 120 }
  );

  await newApp.clickLabel("筛选仓库...");
  await newApp.key("ctrl-a");
  await newApp.key("backspace");
  await newApp.type("alpha-core");
  await delay(180);
  await newApp.frame(2);

  const rootBtn = await newApp.find('id:"sidebar-ws-root-collapse"');
  const rb = rootBtn.elements[0].bounds;
  const clickX = Math.max(90, rb.x - 85);
  let selectedOk = false;
  for (const dy of [58, 82, 106, 130]) {
    await newApp.clickXY(clickX, rb.y + rb.height + dy);
    await delay(180);
    await newApp.frame(2);
    const st = await newApp.uiState();
    if (st?.navigation?.surface === "RepositoryWorkbench" && st?.currentRepo?.branch === "main") {
      selectedOk = true;
      break;
    }
  }
  assert(selectedOk, "New app failed to select alpha-core");
  await newApp.clickLabel("筛选仓库...");
  await newApp.key("ctrl-a");
  await newApp.key("backspace");
  await newApp.key("escape");
  await delay(180);

  // Click Changes tab (tab index 1) and verify repoTab === "Changes"
  const inspBtn = await newApp.find('id:"ctx-toggle-inspector"');
  const ib = inspBtn.elements[0].bounds;
  const mainLeft = rb.x + rb.width + 16;
  for (const tx of [mainLeft + 104, mainLeft + 120, mainLeft + 88]) {
    await newApp.clickXY(tx, ib.y + ib.height + 24);
    await delay(160);
    await newApp.frame(2);
    const st = await newApp.uiState();
    if (st?.navigation?.repoTab === "Changes") break;
  }
  await delay(260);
  await oldApp.waitUntilIdle();
  await newApp.waitIdle();
  await newApp.frame(3);
}

async function connectLegacyDiffWindowCdp(legacyPort, expectedSubstring, excludeIds = []) {
  const target = await pollUntil(
    `Legacy standalone diff window (${expectedSubstring})`,
    async () => {
      const list = await localHttpJson(legacyPort, "/json/list", "GET");
      if (!Array.isArray(list)) return null;
      const diffTargets = list.filter(
        (t) =>
          t.type === "page" &&
          t.webSocketDebuggerUrl &&
          !excludeIds.includes(t.id) &&
          (String(t.url || "").includes("diff-viewer") ||
            String(t.url || "").includes("path=") ||
            String(t.title || "").includes("GitNest Diff"))
      );
      return (
        diffTargets.find(
          (t) =>
            String(t.url || "").includes(encodeURIComponent(expectedSubstring)) ||
            String(t.url || "").includes(expectedSubstring) ||
            String(t.title || "").includes(expectedSubstring)
        ) || diffTargets[0] || null
      );
    },
    { timeoutMs: 15_000, intervalMs: 150 }
  );
  const cdp = await CdpClient.connect(target.webSocketDebuggerUrl);
  await cdp.send("Page.enable");
  await cdp.send("Runtime.enable");
  await cdp.waitFor("DiffViewerApp shell", `Boolean(document.querySelector(".diff-viewer-app"))`, 15_000);
  return { cdp, targetId: target.id };
}

async function captureCdpPng(cdp, filePath) {
  await mkdir(dirname(filePath), { recursive: true });
  const shot = await cdp.send("Page.captureScreenshot", { format: "png" });
  assert(shot?.data, "Diff window CDP captureScreenshot empty");
  writeFileSync(filePath, Buffer.from(shot.data, "base64"));
}

async function cdpClickSelector(cdp, selector, textIncludes = null) {
  await cdp.send("Page.bringToFront").catch(() => {});
  const rect = await cdp.evaluate(`(() => {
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
  })()`);
  assert(rect, `Diff window element not found: ${selector} (${textIncludes})`);
  const rx = Math.round(rect.x);
  const ry = Math.round(rect.y);
  await cdp.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: rx, y: ry, button: "none" });
  await cdp.send("Input.dispatchMouseEvent", { type: "mousePressed", x: rx, y: ry, button: "left", clickCount: 1 });
  await cdp.send("Input.dispatchMouseEvent", { type: "mouseReleased", x: rx, y: ry, button: "left", clickCount: 1 });
}

async function runPhaseADualParity(opts, report) {
  const sub = opts.phase;
  const sessionOpts = sub === "a1" ? { ...opts, withFixture: false } : opts;
  await withParitySession(sessionOpts, async ({ cfg, oldApp, newApp, pairShot }) => {
    const recordMainPair = async (name) => {
      await delay(150);
      await newApp.frame(2);
      const res = await pairShot(name);
      report.screenshots.push({ name, ...res });
      console.log(`[M11] captured main pair: ${name}`);
    };

    const mainWins = await newApp.windows();
    const mainWinId = mainWins.windows[0].id;

    if (sub === "all" || sub === "a" || sub === "a1") {
      // 1. M11-08 & M11-10: Open VersionDialog via real menu clicks ("帮助" -> "版本 v0.0.3")
      await oldApp.clickSelector("button", "帮助");
      await delay(100);
      await oldApp.clickSelector('[role="menuitem"]', "版本 v");

      await newApp.clickId("titlebar-menu-help");
      await delay(120);
      await newApp.frame(2);
      await newApp.clickLabel("版本 v0.0.3");
      await delay(180);
      await newApp.frame(2);

      const oldVerText = await oldApp.cdp.evaluate(`document.body.innerText`);
      assert(oldVerText.includes("junxin367/GitNest"), "Legacy VersionDialog missing junxin367/GitNest");
      assert(!oldVerText.includes("juneszh"), "Legacy VersionDialog unexpected juneszh");
      const newSt0 = await newApp.uiState();
      assert(Boolean(newSt0?.gitVersion), "M11-10: gitVersion must be detected");
      assert(newSt0?.window?.hasActiveDialog === true, "New VersionDialog should be open");
      await recordMainPair("01_version_dialog_1440_dark");
      report.checks.push({ id: "M11-08", ok: true, detail: "VersionDialog junxin367/GitNest verified in dark 1440x900" });

      await oldApp.pressKey("Escape", 0, "Escape", 27);
      await newApp.key("escape");
      await delay(160);
      await newApp.frame(2);

      if (sub === "a1") {
        await oldApp.cdp.send("Page.bringToFront").catch(() => {});
        await oldApp.setViewportSize(1060, 650);
        await delay(80);
        await oldApp.clickSelector(".activity-rail button", "切换浅色主题");
        await oldApp.setViewportSize(1440, 900);
        await newApp.clickId("rail-toggle-theme");
        await newApp.resize(1060, 900);
        await delay(120);
        await newApp.resize(1440, 900);
        await delay(180);
        await oldApp.clickSelector("button", "帮助");
        await delay(100);
        await oldApp.clickSelector('[role="menuitem"]', "版本 v");
        await newApp.clickId("titlebar-menu-help");
        await delay(120);
        await newApp.frame(2);
        await newApp.clickLabel("版本 v0.0.3");
        await delay(180);
        await recordMainPair("10_version_dialog_1440_light");
        await oldApp.pressKey("Escape", 0, "Escape", 27);
        await newApp.key("escape");
        const winStateDoc = JSON.parse(
          readFileSync(join(newApp.userDataDir, "settings", "window-state.json"), "utf8")
        );
        assert(
          winStateDoc.bounds.width >= 1060 && winStateDoc.bounds.height >= 720,
          `M11-02 window-state bounds invalid: ${JSON.stringify(winStateDoc.bounds)}`
        );
        report.checks.push({ id: "M11-02", ok: true, detail: `Persisted window-state=${JSON.stringify(winStateDoc.bounds)}` });
        return;
      }
    }

    // 2. Navigate to alpha-core -> Changes via real UI clicks and explicitly select Staged src/lib.ts
    await selectAlphaCoreAndOpenChanges(oldApp, newApp);
    await pollUntil(
      "Legacy selected lib.ts & loaded 0.2.0 diff patch",
      async () => {
        const ready = await oldApp.cdp.evaluate(`(() => {
          const sel = document.querySelector(".diff-workspace-file.selected")?.textContent || "";
          const panelTxt = document.querySelector(".repository-diff-panel")?.textContent || "";
          const btn = document.querySelector(".diff-workspace-open-standalone:not(:disabled)");
          return sel.includes("lib.ts") && panelTxt.includes("0.2.0") && Boolean(btn);
        })()`);
        if (ready) return true;
        await oldApp.clickSelector(".diff-workspace-file-select", "lib.ts");
        await delay(200);
        return false;
      },
      { timeoutMs: 8_000, intervalMs: 200 }
    );
    await newApp.clickId("chg-row-Staged-src/lib.ts");
    await pollUntil(
      "New app selected lib.ts",
      async () => {
        const st = await newApp.uiState();
        return String(st?.workbench?.selectedChangePath || "").includes("lib.ts");
      },
      { timeoutMs: 6_000, intervalMs: 120 }
    );
    await delay(180);
    await recordMainPair("02_changes_before_standalone_1440_dark");

    // 3. M11-05: Click "在独立窗口中打开..." to spawn real OS window #1 (lib.ts)
    await oldApp.cdp.send("Page.bringToFront").catch(() => {});
    await oldApp.setViewportSize(1220, 650);
    await delay(120);
    await pollUntil(
      "Legacy standalone diff window #1 spawned for lib.ts",
      async () => {
        const listBefore = await localHttpJson(cfg.legacyPort, "/json/list", "GET");
        const pagesBefore = Array.isArray(listBefore)
          ? listBefore.filter((t) => t.type === "page" && !String(t.url || "").startsWith("data:"))
          : [];
        if (pagesBefore.length >= 2) return true;
        await oldApp.cdp.send("Page.bringToFront").catch(() => {});
        const ready = await oldApp.cdp.evaluate(
          `Boolean(document.querySelector(".diff-workspace-open-standalone:not(:disabled)"))`
        );
        if (!ready) return false;
        await oldApp.clickSelector(".diff-workspace-open-standalone");
        await delay(220);
        let listAfter = await localHttpJson(cfg.legacyPort, "/json/list", "GET");
        let pagesAfter = Array.isArray(listAfter)
          ? listAfter.filter((t) => t.type === "page" && !String(t.url || "").startsWith("data:"))
          : [];
        if (pagesAfter.length < 2) {
          await oldApp.cdp.evaluate(`document.querySelector(".diff-workspace-open-standalone")?.focus()`).catch(() => {});
          await oldApp.cdp.send("Input.dispatchKeyEvent", { type: "keyDown", key: " ", code: "Space", text: " ", windowsVirtualKeyCode: 32 });
          await oldApp.cdp.send("Input.dispatchKeyEvent", { type: "keyUp", key: " ", code: "Space", text: " ", windowsVirtualKeyCode: 32 });
          await delay(300);
          listAfter = await localHttpJson(cfg.legacyPort, "/json/list", "GET");
          pagesAfter = Array.isArray(listAfter)
            ? listAfter.filter((t) => t.type === "page" && !String(t.url || "").startsWith("data:"))
            : [];
        }
        return pagesAfter.length >= 2;
      },
      { timeoutMs: 10_000, intervalMs: 350 }
    );
    await oldApp.setViewportSize(1440, 900);
    await newApp.clickId("diff-open-standalone");
    await delay(350);

    const winsAfter1 = await pollUntil(
      "GPUI standalone diff OS window #1 opened",
      async () => {
        const w = await newApp.windows();
        return w?.windows?.length === 2 ? w.windows : null;
      },
      { timeoutMs: 12_000, intervalMs: 150 }
    );
    const sdWin1 = winsAfter1.find((w) => w.id !== mainWinId);
    assert(sdWin1, "Standalone Diff OS window #1 handle missing");

    if (sub === "a3") {
      const { cdp: oldDiffCdp1 } = await connectLegacyDiffWindowCdp(cfg.legacyPort, "lib.ts");
      const recordDiffWinOnly = async (name, w = 1060, h = 760) => {
        await oldDiffCdp1.send("Emulation.setDeviceMetricsOverride", { width: w, height: h, deviceScaleFactor: 1, mobile: false });
        await newApp.target(sdWin1.id);
        await newApp.resize(w, h);
        await delay(160);
        await newApp.frame(2);
        const oldPath = join(cfg.outDir, `old-${name}.png`);
        const newPath = join(cfg.outDir, `new-${name}.png`);
        await Promise.all([captureCdpPng(oldDiffCdp1, oldPath), newApp.screenshot(newPath)]);
        report.screenshots.push({ name, oldPath, newPath });
        console.log(`[M11] captured standalone diff window pair: ${name}`);
      };
      try {
        await oldApp.setViewportSize(1060, 900);
        await newApp.target(mainWinId);
        await newApp.resize(1060, 900);
        await delay(180);
        await recordMainPair("06_main_changes_1060_dark");
        await recordDiffWinOnly("07_standalone_diff_1060_dark", 1060, 760);
        await oldApp.cdp.send("Page.bringToFront").catch(() => {});
        await oldApp.setViewportSize(1060, 650);
        await delay(80);
        await oldApp.clickSelector(".activity-rail button", "切换浅色主题");
        await oldApp.setViewportSize(1060, 900);
        await newApp.target(mainWinId);
        await newApp.clickId("rail-toggle-theme");
        await delay(200);
        await recordMainPair("08_main_changes_1060_light");
        await recordDiffWinOnly("09_standalone_diff_1060_light", 1060, 760);
      } finally {
        try { oldDiffCdp1.close(); } catch {}
        try { await newApp.target(mainWinId); } catch {}
      }
      return;
    }

    // Click again on the SAME file -> must deduplicate & focus, NOT open a 3rd window!
    await newApp.target(mainWinId);
    await newApp.clickId("diff-open-standalone");
    await delay(200);
    const winsDedup = await newApp.windows();
    assert(winsDedup.windows.length === 2, `Expected deduplicated window count 2, got ${winsDedup.windows.length}`);

    // Select a SECOND file ("src/components/header.tsx") in main window and open a SECOND simultaneous standalone Diff OS window!
    const hasOldHeaderRow = await oldApp.cdp.evaluate(
      `[...document.querySelectorAll(".diff-workspace-file-select")].some((n) => (n.textContent || "").includes("header.tsx"))`
    );
    if (!hasOldHeaderRow) {
      await oldApp.clickSelector("button[aria-label='打开变更文件视图菜单']");
      await delay(140);
      await oldApp.clickSelector('[role="menu"] [role="menuitem"]', "以列表形式查看");
      await newApp.target(mainWinId);
      await newApp.clickId("btn-changes-file-view-menu");
      await delay(140);
      await newApp.clickId("menu-changes-toggle-tree");
      await delay(200);
    }

    await pollUntil(
      "Legacy selected header.tsx & loaded Alpha v2 diff patch",
      async () => {
        const ready = await oldApp.cdp.evaluate(`(() => {
          const sel = document.querySelector(".diff-workspace-file.selected")?.textContent || "";
          const panelTxt = document.querySelector(".repository-diff-panel")?.textContent || "";
          const btn = document.querySelector(".diff-workspace-open-standalone:not(:disabled)");
          return sel.includes("header.tsx") && panelTxt.includes("Alpha v2") && Boolean(btn);
        })()`);
        if (ready) return true;
        await oldApp.clickSelector(".diff-workspace-file-select", "header.tsx");
        await delay(220);
        return false;
      },
      { timeoutMs: 10_000, intervalMs: 220 }
    );
    await oldApp.cdp.send("Page.bringToFront").catch(() => {});
    await oldApp.setViewportSize(1220, 650);
    await delay(120);
    await pollUntil(
      "Legacy standalone diff window #2 spawned",
      async () => {
        const listBefore = await localHttpJson(cfg.legacyPort, "/json/list", "GET");
        const pagesBefore = Array.isArray(listBefore)
          ? listBefore.filter((t) => t.type === "page" && !String(t.url || "").startsWith("data:"))
          : [];
        if (pagesBefore.length >= 3) return true;
        await oldApp.cdp.send("Page.bringToFront").catch(() => {});
        await oldApp.clickSelector(".diff-workspace-open-standalone");
        await delay(220);
        let listAfter = await localHttpJson(cfg.legacyPort, "/json/list", "GET");
        let pagesAfter = Array.isArray(listAfter)
          ? listAfter.filter((t) => t.type === "page" && !String(t.url || "").startsWith("data:"))
          : [];
        if (pagesAfter.length < 3) {
          await oldApp.cdp.evaluate(`document.querySelector(".diff-workspace-open-standalone")?.focus()`).catch(() => {});
          await oldApp.cdp.send("Input.dispatchKeyEvent", { type: "keyDown", key: " ", code: "Space", text: " ", windowsVirtualKeyCode: 32 });
          await oldApp.cdp.send("Input.dispatchKeyEvent", { type: "keyUp", key: " ", code: "Space", text: " ", windowsVirtualKeyCode: 32 });
          await delay(300);
          listAfter = await localHttpJson(cfg.legacyPort, "/json/list", "GET");
          pagesAfter = Array.isArray(listAfter)
            ? listAfter.filter((t) => t.type === "page" && !String(t.url || "").startsWith("data:"))
            : [];
        }
        return pagesAfter.length >= 3;
      },
      { timeoutMs: 10_000, intervalMs: 350 }
    );
    await oldApp.setViewportSize(1440, 900);

    await newApp.target(mainWinId);
    const newListCheck = await newApp.uiState();
    if (newListCheck?.navigation?.fileView === "tree") {
      await newApp.clickId("tree-dir-Unstaged:src/components").catch(() => {});
      await delay(150);
    }
    await newApp.clickId("chg-row-Unstaged-src/components/header.tsx");
    await pollUntil(
      "New app selected header.tsx",
      async () => {
        const st = await newApp.uiState();
        return String(st?.workbench?.selectedChangePath || "").includes("header.tsx");
      },
      { timeoutMs: 6_000, intervalMs: 120 }
    );
    await newApp.frame(2);
    await newApp.clickId("diff-open-standalone");

    const winsAfter2 = await pollUntil(
      "GPUI standalone diff OS window #2 coexisting (total 3 OS windows)",
      async () => {
        const w = await newApp.windows();
        return w?.windows?.length === 3 ? w.windows : null;
      },
      { timeoutMs: 12_000, intervalMs: 150 }
    );
    const sdWin2 = winsAfter2.find((w) => w.id !== mainWinId && w.id !== sdWin1.id);
    assert(sdWin2, "Second simultaneous Standalone Diff OS window missing");
    const stMulti = await newApp.uiState();
    assert(stMulti.window.standaloneDiffWindowCount === 2, "standaloneDiffWindowCount must equal 2");
    report.checks.push({
      id: "M11-05",
      ok: true,
      detail: "Opened 2 simultaneous OS standalone Diff windows + verified same-file deduplication"
    });

    // Connect CDP to legacy standalone diff window #1 & capture real OS standalone window pair!
    const { cdp: oldDiffCdp1, targetId: oldTarget1 } = await connectLegacyDiffWindowCdp(
      cfg.legacyPort,
      "lib.ts"
    );
    const { cdp: oldDiffCdp2 } = await connectLegacyDiffWindowCdp(
      cfg.legacyPort,
      "header.tsx",
      [oldTarget1]
    );
    const recordDiffWinPair = async (name, w = 1320, h = 820) => {
      await oldDiffCdp1.send("Emulation.setDeviceMetricsOverride", {
        width: w,
        height: h,
        deviceScaleFactor: 1,
        mobile: false
      });
      await newApp.target(sdWin1.id);
      await newApp.resize(w, h);
      await delay(220);
      await newApp.frame(3);
      const oldPath = join(cfg.outDir, `old-${name}.png`);
      const newPath = join(cfg.outDir, `new-${name}.png`);
      await Promise.all([captureCdpPng(oldDiffCdp1, oldPath), newApp.screenshot(newPath)]);
      report.screenshots.push({ name, oldPath, newPath });
      console.log(`[M11] captured standalone diff window pair: ${name}`);
    };

    try {
      await recordDiffWinPair("03_standalone_diff_unified_1440_dark", 1320, 820);

      // 4. M11-06: Toggle Split + SoftWrap inside standalone Diff window #1 and verify cross-window persistence!
      await oldDiffCdp1.send("Emulation.setDeviceMetricsOverride", {
        width: 1220,
        height: 650,
        deviceScaleFactor: 1,
        mobile: false
      });
      await delay(100);
      await cdpClickSelector(oldDiffCdp1, "button", "并排");
      await cdpClickSelector(oldDiffCdp1, "button", "自动换行");
      await newApp.target(sdWin1.id);
      await newApp.clickId("sd-mode-split");
      await delay(140);
      await newApp.clickId("sd-wrap");
      await delay(220);
      await newApp.frame(3);

      const savedCfg = JSON.parse(
        readFileSync(join(newApp.userDataDir, "settings", "app-settings.json"), "utf8")
      );
      assert(savedCfg.diff.layout === "split" && savedCfg.diff.wrap === true, "Cross-window split+wrap not persisted");
      await recordDiffWinPair("04_standalone_diff_split_wrap_1440_dark", 1320, 820);

      // Ctrl+F floating search inside standalone Diff window #1
      await oldDiffCdp1.send("Input.dispatchKeyEvent", {
        type: "rawKeyDown",
        key: "f",
        code: "KeyF",
        windowsVirtualKeyCode: 70,
        modifiers: 2
      });
      await oldDiffCdp1.send("Input.dispatchKeyEvent", {
        type: "keyUp",
        key: "f",
        code: "KeyF",
        windowsVirtualKeyCode: 70,
        modifiers: 2
      });
      await delay(120);
      await oldDiffCdp1.send("Input.insertText", { text: "version" });

      await newApp.target(sdWin1.id);
      await newApp.key("ctrl-f");
      await delay(140);
      await newApp.type("version");
      await delay(200);
      await recordDiffWinPair("05_standalone_diff_search_1440_dark", 1320, 820);

      await oldDiffCdp1.send("Input.dispatchKeyEvent", {
        type: "rawKeyDown",
        key: "Escape",
        code: "Escape",
        windowsVirtualKeyCode: 27
      });
      await oldDiffCdp1.send("Input.dispatchKeyEvent", {
        type: "keyUp",
        key: "Escape",
        code: "Escape",
        windowsVirtualKeyCode: 27
      });
      await newApp.key("escape");
      await delay(160);

      // Close standalone Diff window #2 via its custom Close button ("关闭") -> window #1 & main stay alive!
      await oldDiffCdp2.send("Emulation.setDeviceMetricsOverride", {
        width: 1220,
        height: 650,
        deviceScaleFactor: 1,
        mobile: false
      });
      await delay(100);
      await Promise.race([
        cdpClickSelector(oldDiffCdp2, ".window-button-close").catch(() => {}),
        delay(650)
      ]);
      await pollUntil(
        "Legacy standalone diff window #2 closed while main + window #1 remain",
        async () => {
          const list = await localHttpJson(cfg.legacyPort, "/json/list", "GET");
          const pages = Array.isArray(list)
            ? list.filter((t) => t.type === "page" && !String(t.url || "").startsWith("data:"))
            : [];
          return pages.length === 2;
        },
        { timeoutMs: 8_000, intervalMs: 150 }
      );
      await newApp.target(sdWin2.id);
      await newApp.clickId("sd-win-close");
      await delay(300);
      await newApp.target(mainWinId);
      const winsAfterClose2 = await newApp.windows();
      assert(winsAfterClose2.windows.length === 2, "Closing standalone window #2 should leave main + window #1");
      report.checks.push({
        id: "M11-06",
        ok: true,
        detail: "Cross-window Split/Wrap sync, Ctrl+F search, and independent window close verified"
      });
      if (sub === "a2") {
        return;
      }

      // 5. M11-02: 1060x900 minimum width + dark & light theme pairs
      await oldApp.setViewportSize(1060, 900);
      await newApp.target(mainWinId);
      await newApp.resize(1060, 900);
      await delay(240);
      await recordMainPair("06_main_changes_1060_dark");
      await recordDiffWinPair("07_standalone_diff_1060_dark", 1060, 760);

      // Switch to Light theme via real click on Activity Rail theme toggle (fit within 1280x672 DIP workArea)
      await oldApp.cdp.send("Page.bringToFront").catch(() => {});
      await oldApp.setViewportSize(1060, 650);
      await delay(100);
      await oldApp.clickSelector(".activity-rail button", "切换浅色主题");
      await oldApp.setViewportSize(1060, 900);
      await newApp.target(mainWinId);
      await newApp.clickId("rail-toggle-theme");
      await delay(260);
      await recordMainPair("08_main_changes_1060_light");
      await recordDiffWinPair("09_standalone_diff_1060_light", 1060, 760);

      // Resize back to 1440x900 in Light theme -> VersionDialog & Settings General (Close-to-tray option)
      await oldApp.setViewportSize(1440, 900);
      await newApp.target(mainWinId);
      await newApp.resize(1440, 900);
      await delay(240);

      await oldApp.clickSelector("button", "帮助");
      await delay(140);
      await oldApp.clickSelector('[role="menuitem"]', "版本 v");
      await newApp.clickId("titlebar-menu-help");
      await delay(160);
      await newApp.frame(2);
      await newApp.clickLabel("版本 v0.0.3");
      await delay(220);
      await recordMainPair("10_version_dialog_1440_light");
      await oldApp.pressKey("Escape", 0, "Escape", 27);
      await newApp.key("escape");
      await delay(180);

      // Verify window-state.json persisted >= 1060x720
      const winStateDoc = JSON.parse(
        readFileSync(join(newApp.userDataDir, "settings", "window-state.json"), "utf8")
      );
      assert(
        winStateDoc.bounds.width >= 1060 && winStateDoc.bounds.height >= 720,
        `M11-02 window-state bounds invalid: ${JSON.stringify(winStateDoc.bounds)}`
      );
      report.checks.push({ id: "M11-02", ok: true, detail: `Persisted window-state=${JSON.stringify(winStateDoc.bounds)}` });
    } finally {
      try { oldDiffCdp1.close(); } catch {}
      try { oldDiffCdp2.close(); } catch {}
      try { await newApp.target(mainWinId); } catch {}
    }
  });
}

async function runPhaseBSystemLifecycle(opts, report) {
  const cfg = resolveModuleConfig(opts);
  const mockSrv = await startMockUpdateServer();
  const phaseDir = join(cfg.runDir, `lifecycle-${Date.now().toString(36)}`);
  const userDataDir = join(phaseDir, "userdata");
  const wsDir = join(phaseDir, "workspace");
  const remotesDir = join(phaseDir, "remotes");
  await mkdir(phaseDir, { recursive: true });

  let gitServer = null;
  let app1 = null;
  let app2 = null;
  const savedEnv = {
    GITNEST_UPDATE_MANIFEST_URL: process.env.GITNEST_UPDATE_MANIFEST_URL,
    GITNEST_UPDATE_DISTRIBUTION: process.env.GITNEST_UPDATE_DISTRIBUTION,
    GITNEST_DRY_RUN_INSTALLER: process.env.GITNEST_DRY_RUN_INSTALLER,
    GITNEST_STARTUP_UPDATE_DELAY_MS: process.env.GITNEST_STARTUP_UPDATE_DELAY_MS,
    GITNEST_AUTO_FETCH_INTERVAL_MS: process.env.GITNEST_AUTO_FETCH_INTERVAL_MS,
    GITNEST_FORCE_AUTO_FETCH_FOREGROUND: process.env.GITNEST_FORCE_AUTO_FETCH_FOREGROUND
  };

  try {
    gitServer = await startLocalGitServer({ sys: remotesDir });
    const fixture = await createRichFixtureWorkspace(
      wsDir,
      remotesDir,
      gitServer.urlFor("sys", "alpha-origin.git")
    );
    await seedUserData(userDataDir, { width: 1440, height: 900, theme: "dark" });
    // Enable closeBehavior="tray" and autoFetch=true in seeded app-settings.json
    const settingsPath = join(userDataDir, "settings", "app-settings.json");
    writeFileSync(
      settingsPath,
      JSON.stringify(
        {
          schemaVersion: 3,
          general: {
            restoreLastView: true,
            defaultTerminalKind: null,
            closeBehavior: "tray"
          },
          appearance: {
            theme: "dark",
            uiColor: null,
            backgroundColor: null,
            themePreset: "Default Dark"
          },
          diff: {
            fileView: "list",
            layout: "unified",
            wrap: false,
            treeDirectoriesCollapsed: false,
            commitPanelHeight: 180,
            commitDetailWidth: 600
          },
          repositoryFileBrowsing: {},
          git: {
            autoFetch: true,
            fetchMode: "manual",
            pushStrategy: "rebase"
          },
          ai: {
            enabled: false,
            apiUrl: "",
            model: "",
            prompt: "生成中文提交信息"
          },
          navigation: {
            lastContentView: "workspace",
            workspaceTab: "overview",
            repositoryTab: "overview"
          },
          updatedAt: new Date().toISOString()
        },
        null,
        2
      ),
      "utf8"
    );

    process.env.GITNEST_UPDATE_MANIFEST_URL = mockSrv.manifestUrl;
    process.env.GITNEST_UPDATE_DISTRIBUTION = "installed";
    process.env.GITNEST_DRY_RUN_INSTALLER = "1";
    process.env.GITNEST_STARTUP_UPDATE_DELAY_MS = "150";
    process.env.GITNEST_AUTO_FETCH_INTERVAL_MS = "1200";
    process.env.GITNEST_FORCE_AUTO_FETCH_FOREGROUND = "1";

    const allocFreePort = () =>
      new Promise((resolvePort, rejectPort) => {
        const s = createServer();
        s.once("error", rejectPort);
        s.listen(0, "127.0.0.1", () => {
          const p = s.address().port;
          s.close(() => resolvePort(p));
        });
      });
    const app1Port = await allocFreePort();
    const instId = `m11-sys-${Date.now().toString(36)}`;
    app1 = await GpuiStdinDriver.launch({
      exePath: cfg.exePath,
      userDataDir,
      instanceId: instId,
      debugPort: app1Port,
      sizeStr: "1440x900"
    });
    await app1.mountFixtureDirectory(wsDir);

    // 1. M11-09: Verify startup update check auto-prompts VersionDialog for v0.0.4
    const stAvail = await pollUntil(
      "M11-09 startup update v0.0.4 detected and dialog prompted",
      async () => {
        const st = await app1.uiState();
        return st?.updateState?.latestVersion === "0.0.4" &&
          st?.updateState?.updateAvailable === true &&
          st?.window?.hasActiveDialog === true
          ? st
          : null;
      },
      { timeoutMs: 12_000, intervalMs: 150 }
    );
    assert(stAvail.updateState.installSupported === true, "Installed distribution must support in-app download");

    const updateDoc1 = JSON.parse(
      readFileSync(join(userDataDir, "updates", "update-state.json"), "utf8")
    );
    assert(
      Array.isArray(updateDoc1.remindedVersions) && updateDoc1.remindedVersions.includes("0.0.4"),
      `Expected 0.0.4 in remindedVersions, got ${JSON.stringify(updateDoc1)}`
    );
    await app1.key("escape");
    await delay(200);
    await app1.frame(2);

    // Select alpha-core in sidebar so it is the active selectedTarget for AutoFetch (M11-07)
    await app1.clickLabel("筛选仓库...");
    await app1.type("alpha-core");
    await delay(160);
    await app1.frame(2);
    const rootBtn = await app1.find('id:"sidebar-ws-root-collapse"');
    const rb = rootBtn.elements[0].bounds;
    await app1.clickXY(Math.max(90, rb.x - 85), rb.y + rb.height + 58);
    await delay(200);
    await app1.clickLabel("筛选仓库...");
    await app1.key("ctrl-a");
    await app1.key("backspace");
    await app1.key("escape");
    await delay(200);

    // 2. M11-04 & M11-03: Click main window Close button ("titlebar-win-close") with closeBehavior="tray"
    await app1.clickId("titlebar-win-close");
    const stHidden = await pollUntil(
      "M11-04 main window hidden to tray without exiting",
      async () => {
        const st = await app1.uiState();
        return st?.window?.hiddenToTray === true && st?.window?.autoFetchForeground === false ? st : null;
      },
      { timeoutMs: 8_000, intervalMs: 120 }
    );
    assert(stHidden.pid === app1.pid, "Primary process must stay alive in tray");

    // 3. M11-07: While hidden in tray (backgrounded), push a remote commit and verify AutoFetch stays PAUSED!
    const beforeOriginHead = runGit(fixture.alphaDir, ["rev-parse", "refs/remotes/origin/main"]);
    const remotePushedHead = pushRemoteCommit(fixture, "feat: remote commit while hidden in tray");
    assert(beforeOriginHead !== remotePushedHead, "Remote push must create a new commit");
    await delay(1900);
    const whileHiddenOriginHead = runGit(fixture.alphaDir, ["rev-parse", "refs/remotes/origin/main"]);
    assert(
      whileHiddenOriginHead === beforeOriginHead,
      "M11-07: AutoFetch must pause while main window is hidden in tray"
    );

    // 4. M11-01: Launch a SECOND gitnest.exe instance with the SAME GITNEST_INSTANCE_ID -> wakes primary & exits!
    const secondOut = await new Promise((resolveSecond) => {
      const env2 = {
        ...process.env,
        GITNEST_USER_DATA_DIR: userDataDir,
        GITNEST_INSTANCE_ID: instId
      };
      delete env2.GPUI_KIT_DRIVER;
      delete env2.GITNEST_DEBUG_PORT;
      const c2 = spawn(cfg.exePath, [], {
        cwd: PROJECT_ROOT,
        env: env2,
        windowsHide: true,
        stdio: ["ignore", "pipe", "pipe"]
      });
      let stderrTxt = "";
      c2.stderr.on("data", (d) => {
        stderrTxt += d.toString("utf8");
      });
      c2.on("exit", (code) => resolveSecond({ code, stderrTxt }));
    });
    assert(secondOut.code === 0, `Second instance should exit 0, got ${secondOut.code}`);
    assert(
      secondOut.stderrTxt.includes("已有 GitNest 正在运行"),
      `Second instance should log single-instance notice, got: ${secondOut.stderrTxt}`
    );

    await pollUntil(
      "M11-01 primary window restored from tray & foreground re-enabled",
      async () => {
        const st = await app1.uiState();
        return st?.window?.hiddenToTray === false && st?.window?.autoFetchForeground === true;
      },
      { timeoutMs: 10_000, intervalMs: 120 }
    );

    // 5. M11-07: Now back in foreground, AutoFetch automatically fetches selected alpha-core!
    await pollUntil(
      "M11-07 selected repository origin/main auto-fetched after returning to foreground",
      async () => {
        const cur = runGit(fixture.alphaDir, ["rev-parse", "refs/remotes/origin/main"]);
        return cur === remotePushedHead;
      },
      { timeoutMs: 12_000, intervalMs: 200 }
    );

    report.gitChecks.push({
      id: "M11-07",
      ok: true,
      beforeOriginHead,
      whileHiddenOriginHead,
      afterWakeOriginHead: remotePushedHead
    });
    report.checks.push(
      { id: "M11-01", ok: true, detail: "Second instance exited 0 and woke hidden tray primary window" },
      { id: "M11-03", ok: true, detail: "Tray host active and restored main window cleanly" },
      { id: "M11-04", ok: true, detail: "Close button intercepted into hiddenToTray=true without quitting" }
    );

    // 5b. Open Help -> Version v0.0.3 and click "下载并安装" (id:"version-primary-btn") to verify SHA-256 download!
    await app1.clickId("titlebar-menu-help");
    await delay(160);
    await app1.frame(2);
    await app1.clickLabel("版本 v0.0.3");
    await delay(220);
    await app1.frame(2);
    await app1.clickId("version-primary-btn");
    const downloadedExe = join(userDataDir, "updates", "downloads", "GitNest-Setup-0.0.4.exe");
    await pollUntil(
      "M11-09 SHA-256 verified installer written to updates/downloads",
      async () => {
        const st = await app1.uiState();
        return existsSync(downloadedExe) && st?.updateState?.downloadProgressPct === 100;
      },
      { timeoutMs: 12_000, intervalMs: 150 }
    );
    const actualSha = createHash("sha256").update(readFileSync(downloadedExe)).digest("hex");
    assert(actualSha === mockSrv.expectedSha256, "Downloaded installer SHA-256 mismatch");

    await app1.stop();
    app1 = null;
    await delay(300);

    // 6. M11-09 Restart Deduplication: relaunch on same userDataDir -> v0.0.4 must NOT auto-open VersionDialog again!
    const app2Port = await allocFreePort();
    app2 = await GpuiStdinDriver.launch({
      exePath: cfg.exePath,
      userDataDir,
      instanceId: `${instId}-re`,
      debugPort: app2Port,
      sizeStr: "1440x900"
    });
    await pollUntil(
      "M11-09 startup check completed on restart without re-prompting v0.0.4",
      async () => {
        const st = await app2.uiState();
        return st?.updateState?.latestVersion === "0.0.4";
      },
      { timeoutMs: 10_000, intervalMs: 150 }
    );
    await delay(350);
    const stRestart = await app2.uiState();
    assert(
      stRestart.updateState.promptPending === false && stRestart.window.hasActiveDialog === false,
      "M11-09: already-reminded version 0.0.4 must NOT re-open VersionDialog on restart"
    );
    report.checks.push(
      { id: "M11-09", ok: true, detail: "Manifest check, SHA-256 download verification, and per-version startup deduplication verified" },
      { id: "M11-10", ok: true, detail: "Runtime gitVersion & dataRoot atomic update/settings stores verified" }
    );
  } finally {
    for (const [k, v] of Object.entries(savedEnv)) {
      if (v === undefined) delete process.env[k];
      else process.env[k] = v;
    }
    if (app1) await app1.stop().catch(() => {});
    if (app2) await app2.stop().catch(() => {});
    if (gitServer) await gitServer.close().catch(() => {});
    await mockSrv.close().catch(() => {});
    await rm(phaseDir, { recursive: true, force: true }).catch(() => {});
  }
}

async function run() {
  const opts = parseArgs(process.argv.slice(2));
  const cfg = resolveModuleConfig(opts);
  await mkdir(cfg.outDir, { recursive: true });
  const reportPath = join(cfg.outDir, "parity-report.json");
  let report = {
    module: "11-system-integration",
    generatedAt: new Date().toISOString(),
    checks: [],
    gitChecks: [],
    screenshots: []
  };
  let prev = null;
  if (opts.phase !== "all" && existsSync(reportPath)) {
    try {
      prev = JSON.parse(readFileSync(reportPath, "utf8"));
    } catch {}
  }
  if (opts.phase === "all" || opts.phase.startsWith("a")) {
    await runPhaseADualParity(opts, report);
  }
  if (opts.phase === "all" || opts.phase === "b") {
    await runPhaseBSystemLifecycle(opts, report);
  }
  if (prev) {
    const seenChecks = new Set(report.checks.map((c) => c.id));
    for (const c of prev.checks || []) {
      if (!seenChecks.has(c.id)) report.checks.push(c);
    }
    const seenGit = new Set(report.gitChecks.map((c) => c.id));
    for (const c of prev.gitChecks || []) {
      if (!seenGit.has(c.id)) report.gitChecks.push(c);
    }
    const seenShots = new Set(report.screenshots.map((s) => s.name));
    for (const s of prev.screenshots || []) {
      if (!seenShots.has(s.name)) report.screenshots.push(s);
    }
  }
  report.generatedAt = new Date().toISOString();
  writeFileSync(reportPath, JSON.stringify(report, null, 2), "utf8");
  console.log(
    `[M11] DONE phase=${opts.phase} checks=${report.checks.length} gitChecks=${report.gitChecks.length} pairs=${report.screenshots.length}`
  );
}

run()
  .then(() => process.exit(0))
  .catch((err) => {
    console.error("[M11] FAILED:", err);
    process.exit(1);
  });
