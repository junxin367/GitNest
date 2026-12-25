import { spawn, execFileSync } from "node:child_process";
import { request as httpRequest } from "node:http";
import {
  cp,
  mkdir,
  readFile,
  rm,
  writeFile
} from "node:fs/promises";
import { existsSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

import { CdpClient } from "./electron-cdp-client.mjs";
import { findElectronDistribution } from "./windows-release-support.mjs";

const scriptDir = dirname(fileURLToPath(import.meta.url));
const projectRoot = resolve(scriptDir, "..");
const desktopRoot = join(projectRoot, "apps", "desktop");
const resultsDir = join(projectRoot, "test-results", "dual-parity");
const sessionFile = join(resultsDir, "dual-session.json");
const liveRoot = join(projectRoot, "temp", "dual-parity-live");

const DEFAULT_CDP_PORT = Number(process.env.GITNEST_LEGACY_CDP_PORT || 19222);
const DEFAULT_RUST_PORT = Number(process.env.GITNEST_RUST_DEBUG_PORT || 19223);

const args = process.argv.slice(2);
const command = args[0] || "help";

function hasFlag(flag) {
  return args.includes(flag);
}

function getOption(prefix, fallback) {
  const hit = args.find((a) => a.startsWith(`${prefix}=`));
  return hit ? hit.slice(prefix.length + 1) : fallback;
}

const delay = (ms) => new Promise((r) => setTimeout(r, ms));

function localHttpJson(port, path, method = "GET", bodyObj = undefined) {
  return new Promise((resolvePromise, rejectPromise) => {
    const payload = bodyObj !== undefined ? Buffer.from(JSON.stringify(bodyObj), "utf8") : null;
    const req = httpRequest(
      {
        hostname: "127.0.0.1",
        port,
        path,
        method,
        headers: payload
          ? {
              "Content-Type": "application/json",
              "Content-Length": payload.length
            }
          : undefined
      },
      (res) => {
        const chunks = [];
        res.on("data", (chunk) => chunks.push(chunk));
        res.on("end", () => {
          const text = Buffer.concat(chunks).toString("utf8");
          try {
            resolvePromise(JSON.parse(text));
          } catch {
            rejectPromise(new Error(`Invalid JSON from 127.0.0.1:${port}${path}: ${text}`));
          }
        });
      }
    );
    req.on("error", rejectPromise);
    if (payload) {
      req.write(payload);
    }
    req.end();
  });
}

async function rustAction(port, payload) {
  return localHttpJson(port, "/debug/action", "POST", payload);
}

async function rustUiState(port) {
  return localHttpJson(port, "/debug/ui-state", "GET");
}

async function waitForRustBridge(port, timeoutMs = 25_000) {
  const started = Date.now();
  while (Date.now() - started < timeoutMs) {
    try {
      const health = await localHttpJson(port, "/debug/health", "GET");
      if (health?.ok) {
        return health;
      }
    } catch {}
    await delay(200);
  }
  throw new Error(`Rust GPUI DebugBridge did not become ready on 127.0.0.1:${port}`);
}

async function waitForElectronCdpTarget(port, timeoutMs = 25_000) {
  const started = Date.now();
  while (Date.now() - started < timeoutMs) {
    try {
      const list = await localHttpJson(port, "/json/list", "GET");
      const page = Array.isArray(list)
        ? list.find(
            (t) =>
              t.type === "page" &&
              t.webSocketDebuggerUrl &&
              !String(t.url || "").startsWith("data:") &&
              (String(t.url || "").includes("renderer/index.html") ||
                String(t.title || "").includes("GitNest"))
          )
        : undefined;
      if (page) {
        return page;
      }
    } catch {}
    await delay(200);
  }
  throw new Error(`Legacy Electron CDP target not ready on 127.0.0.1:${port}`);
}

async function connectLegacyCdp(port) {
  const target = await waitForElectronCdpTarget(port);
  const cdp = await CdpClient.connect(target.webSocketDebuggerUrl);
  await cdp.send("Page.enable");
  await cdp.send("Runtime.enable");
  return cdp;
}

function runGit(cwd, gitArgs) {
  execFileSync("git", gitArgs, {
    cwd,
    stdio: "pipe",
    windowsHide: true
  });
}

async function createRichFixtureWorkspace(workspaceDir, remotesDir) {
  await rm(workspaceDir, { recursive: true, force: true });
  await rm(remotesDir, { recursive: true, force: true });
  await mkdir(workspaceDir, { recursive: true });
  await mkdir(remotesDir, { recursive: true });

  const bareOrigin = join(remotesDir, "alpha-origin.git");
  await mkdir(bareOrigin, { recursive: true });
  runGit(bareOrigin, ["init", "--bare", "--initial-branch=main"]);

  const alphaDir = join(workspaceDir, "alpha-core");
  const alphaWtDir = join(workspaceDir, "alpha-core-wt-hotfix");
  const betaDir = join(workspaceDir, "beta-ui");

  await mkdir(join(alphaDir, "src", "components"), { recursive: true });
  runGit(alphaDir, ["init", "--initial-branch=main"]);
  runGit(alphaDir, ["config", "user.name", "GitNest Parity"]);
  runGit(alphaDir, ["config", "user.email", "parity@gitnest.local"]);
  runGit(alphaDir, ["remote", "add", "origin", bareOrigin]);

  await writeFile(join(alphaDir, "README.md"), "# Alpha Core\n\nMulti-repo parity fixture.\n", "utf8");
  await writeFile(
    join(alphaDir, "src", "lib.ts"),
    "export const version = '0.1.0';\nexport function greet(name: string) {\n  return `Hello ${name}`;\n}\n",
    "utf8"
  );
  await writeFile(
    join(alphaDir, "src", "components", "header.tsx"),
    "export const Header = () => '<header>Alpha</header>';\n",
    "utf8"
  );
  runGit(alphaDir, ["add", "."]);
  runGit(alphaDir, ["commit", "-m", "feat(core): bootstrap alpha-core workspace"]);
  runGit(alphaDir, ["tag", "v0.1.0"]);
  runGit(alphaDir, ["push", "-u", "origin", "main"]);

  runGit(alphaDir, ["checkout", "-b", "feature/ui-polish"]);
  await writeFile(
    join(alphaDir, "src", "components", "button.tsx"),
    "export const Button = () => '<button>Click</button>';\n",
    "utf8"
  );
  runGit(alphaDir, ["add", "."]);
  runGit(alphaDir, ["commit", "-m", "feat(ui): add button primitive"]);

  runGit(alphaDir, ["checkout", "main"]);
  await writeFile(
    join(alphaDir, "README.md"),
    "# Alpha Core\n\nMulti-repo parity fixture.\nUpdated on main branch.\n",
    "utf8"
  );
  runGit(alphaDir, ["add", "README.md"]);
  runGit(alphaDir, ["commit", "-m", "docs: update readme on main"]);
  runGit(alphaDir, ["merge", "--no-ff", "feature/ui-polish", "-m", "merge: integrate feature/ui-polish"]);

  // Add linked worktree on hotfix/login (ahead of origin, occupied branch)
  runGit(alphaDir, ["worktree", "add", "-b", "hotfix/login", alphaWtDir, "main"]);

  // Create stash entry on alpha-core
  await writeFile(join(alphaDir, "src", "stash-draft.ts"), "export const draft = true;\n", "utf8");
  runGit(alphaDir, ["stash", "push", "-u", "-m", "wip: temporary experiment"]);

  // Create staged + unstaged + untracked changes in alpha-core
  await writeFile(
    join(alphaDir, "src", "lib.ts"),
    "export const version = '0.2.0';\nexport function greet(name: string) {\n  return `Hi, ${name}!`;\n}\n",
    "utf8"
  );
  runGit(alphaDir, ["add", "src/lib.ts"]);
  await writeFile(
    join(alphaDir, "src", "components", "header.tsx"),
    "export const Header = () => '<header class=\"top\">Alpha v2</header>';\n",
    "utf8"
  );
  await writeFile(join(alphaDir, "src", "untracked-note.md"), "Pending parity notes\n", "utf8");

  // Second clean repo beta-ui
  await mkdir(join(betaDir, "src"), { recursive: true });
  runGit(betaDir, ["init", "--initial-branch=main"]);
  runGit(betaDir, ["config", "user.name", "GitNest Parity"]);
  runGit(betaDir, ["config", "user.email", "parity@gitnest.local"]);
  await writeFile(join(betaDir, "README.md"), "# Beta UI\n", "utf8");
  await writeFile(join(betaDir, "src", "index.ts"), "export const ready = true;\n", "utf8");
  runGit(betaDir, ["add", "."]);
  runGit(betaDir, ["commit", "-m", "chore: initial beta-ui commit"]);
  runGit(betaDir, ["branch", "develop"]);
}

async function seedWindowState(userDataDir, bounds) {
  const settingsDir = join(userDataDir, "settings");
  await mkdir(settingsDir, { recursive: true });
  await writeFile(
    join(settingsDir, "window-state.json"),
    JSON.stringify(
      {
        schemaVersion: 1,
        bounds,
        maximized: false,
        updatedAt: new Date().toISOString()
      },
      null,
      2
    ),
    "utf8"
  );
}

async function maybeCloneRealUserData(legacyUserData, rustUserData) {
  const appData = process.env.APPDATA;
  if (!appData) return false;
  const candidates = [
    join(appData, "@gitnest", "desktop"),
    join(appData, "GitNest")
  ];
  const donor = candidates.find(
    (p) =>
      existsSync(join(p, "workspaces", "catalog.json")) ||
      existsSync(join(p, "workspaces", "default.workspace.json"))
  );
  if (!donor) return false;

  for (const sub of ["workspaces", "cache", "operations", "settings"]) {
    const src = join(donor, sub);
    if (existsSync(src)) {
      await cp(src, join(legacyUserData, sub), { recursive: true });
      await cp(src, join(rustUserData, sub), { recursive: true });
    }
  }
  return true;
}

function ensureBuildsIfNeeded(forceRebuild) {
  const legacyMain = join(desktopRoot, "out", "main", "index.js");
  if (forceRebuild || !existsSync(legacyMain)) {
    console.log("[dual-parity] Building Legacy Electron bundle (pnpm build)...");
    execFileSync("pnpm", ["build"], {
      cwd: projectRoot,
      stdio: "inherit",
      shell: true
    });
  }
  const rustExe = join(projectRoot, "target", "debug", "gitnest.exe");
  if (forceRebuild || !existsSync(rustExe)) {
    console.log("[dual-parity] Building Refactored Rust GPUI binary (cargo build -p gitnest-desktop)...");
    execFileSync("cargo", ["build", "-p", "gitnest-desktop"], {
      cwd: projectRoot,
      stdio: "inherit",
      shell: true
    });
  }
  return rustExe;
}

async function inspectLegacyDom(cdp) {
  return cdp.evaluate(`(async () => {
    const wsRes = await window.gitnest.workspace.getState();
    const setRes = await window.gitnest.settings.get();
    const rootStyle = getComputedStyle(document.documentElement);
    const rectOf = (sel) => {
      const el = document.querySelector(sel);
      if (!el) return null;
      const r = el.getBoundingClientRect();
      const cs = getComputedStyle(el);
      return {
        width: Math.round(r.width),
        height: Math.round(r.height),
        x: Math.round(r.x),
        y: Math.round(r.y),
        bg: cs.backgroundColor,
        color: cs.color,
        borderColor: cs.borderColor
      };
    };
    const textsOf = (sel) =>
      [...document.querySelectorAll(sel)]
        .map((n) => (n.textContent || "").trim().replace(/\\s+/g, " "))
        .filter(Boolean);

    return {
      title: document.title,
      viewport: { width: window.innerWidth, height: window.innerHeight },
      tokens: {
        bgCanvas: rootStyle.getPropertyValue("--bg-canvas").trim(),
        bgSurface: rootStyle.getPropertyValue("--bg-surface").trim(),
        bgSidebar: rootStyle.getPropertyValue("--bg-sidebar").trim(),
        accent: rootStyle.getPropertyValue("--accent").trim(),
        textPrimary: rootStyle.getPropertyValue("--text-primary").trim(),
        borderSubtle: rootStyle.getPropertyValue("--border-subtle").trim()
      },
      zones: {
        titlebar: rectOf(".app-titlebar"),
        activityRail: rectOf(".activity-rail"),
        sidebar: rectOf(".workspace-sidebar"),
        contextHeader: rectOf(".repository-header"),
        contextTabs: rectOf(".context-tabs"),
        detailInspector: rectOf(".detail-inspector"),
        statusBar: rectOf(".status-bar"),
        activeDialog: rectOf("[role='dialog'], .modal-dialog, .global-search-dialog")
      },
      visibleTabs: textsOf(".context-tabs button, .context-tab"),
      railButtons: [...document.querySelectorAll(".activity-rail button")].map((b) => ({
        ariaLabel: b.getAttribute("aria-label") || b.getAttribute("title") || "",
        disabled: b.disabled,
        active: b.className.includes("active") || b.getAttribute("aria-pressed") === "true"
      })),
      headerButtons: textsOf(".repository-header button"),
      dialogTitle: textsOf("[role='dialog'] h2, [role='dialog'] h3, .modal-header h2, .modal-header h3")[0] || null,
      workspaceSummary: wsRes?.ok ? {
        id: wsRes.value.workspace.id,
        name: wsRes.value.workspace.name,
        repoCount: wsRes.value.workspace.repositories.length,
        worktreeCount: wsRes.value.workspace.worktrees.length,
        groupCount: wsRes.value.workspace.groups.length,
        selectedTarget: wsRes.value.workspace.selectedTarget
      } : null,
      appearance: setRes?.ok ? setRes.value.settings.appearance : null
    };
  })()`);
}

async function captureLegacyScreenshot(cdp, filePath) {
  const shot = await cdp.send("Page.captureScreenshot", { format: "png" });
  if (shot?.data) {
    await writeFile(filePath, Buffer.from(shot.data, "base64"));
  }
}

async function terminatePid(pid) {
  if (!pid) return;
  try {
    execFileSync("taskkill", ["/PID", String(pid), "/T", "/F"], {
      stdio: "ignore",
      windowsHide: true
    });
  } catch {}
}

async function stopExistingSession() {
  if (!existsSync(sessionFile)) return;
  try {
    const prev = JSON.parse(await readFile(sessionFile, "utf8"));
    await terminatePid(prev.legacy?.pid);
    await terminatePid(prev.rust?.pid);
  } catch {}
  await delay(400);
}

async function cmdStart() {
  await mkdir(resultsDir, { recursive: true });
  await stopExistingSession();

  const layout = getOption("--layout", "split");
  const cloneReal = hasFlag("--clone-userdata");
  const forceRebuild = hasFlag("--rebuild");

  const rustExe = ensureBuildsIfNeeded(forceRebuild);
  const electronDist = await findElectronDistribution({
    projectRoot,
    desktopDirectory: desktopRoot
  });
  const electronExe = join(electronDist, "electron.exe");

  await rm(liveRoot, { recursive: true, force: true });
  const legacyUserData = join(liveRoot, "userdata-legacy");
  const rustUserData = join(liveRoot, "userdata-rust");
  const fixtureWorkspace = join(liveRoot, "workspace-fixture");
  const remotesDir = join(liveRoot, "remotes-bare");
  await mkdir(legacyUserData, { recursive: true });
  await mkdir(rustUserData, { recursive: true });

  let usedRealClone = false;
  if (cloneReal) {
    usedRealClone = await maybeCloneRealUserData(legacyUserData, rustUserData);
  }
  if (!usedRealClone) {
    await createRichFixtureWorkspace(fixtureWorkspace, remotesDir);
  }

  const legacyBounds =
    layout === "overlap-1440"
      ? { x: 40, y: 36, width: 1440, height: 900 }
      : { x: 10, y: 24, width: 945, height: 970 };
  const rustBounds =
    layout === "overlap-1440"
      ? { x: 64, y: 56, width: 1440, height: 900 }
      : { x: 965, y: 24, width: 945, height: 970 };

  await seedWindowState(legacyUserData, legacyBounds);
  await seedWindowState(rustUserData, rustBounds);

  const legacyChild = spawn(
    electronExe,
    [
      `--remote-debugging-port=${DEFAULT_CDP_PORT}`,
      `--user-data-dir=${legacyUserData}`,
      desktopRoot
    ],
    {
      cwd: desktopRoot,
      env: {
        ...process.env,
        ELECTRON_RENDERER_URL: "",
        GITNEST_DISABLE_UPDATE_CHECK: "1"
      },
      detached: true,
      windowsHide: false,
      stdio: "ignore"
    }
  );
  legacyChild.unref();

  const rustChild = spawn(rustExe, [], {
    cwd: projectRoot,
    env: {
      ...process.env,
      GITNEST_USER_DATA_DIR: rustUserData,
      GITNEST_INSTANCE_ID: "dual-parity-rust",
      GITNEST_WINDOW_TITLE: "[Rust-GPUI] GitNest",
      GITNEST_DEBUG_PORT: String(DEFAULT_RUST_PORT),
      GITNEST_WINDOW_BOUNDS: `${rustBounds.x},${rustBounds.y},${rustBounds.width},${rustBounds.height}`
    },
    detached: true,
    windowsHide: false,
    stdio: "ignore"
  });
  rustChild.unref();

  const cdp = await connectLegacyCdp(DEFAULT_CDP_PORT);
  await cdp.waitFor("GitNest renderer shell", `Boolean(document.querySelector(".app-shell"))`, 25_000);
  await cdp.evaluate(`(() => {
    document.title = "[Legacy-TS] GitNest";
    const brand = document.querySelector(".app-titlebar strong, .titlebar-brand strong, .app-titlebar span");
    if (brand && brand.textContent.includes("GitNest")) {
      brand.textContent = "[Legacy-TS] GitNest";
    }
    return true;
  })()`);

  const rustHealth = await waitForRustBridge(DEFAULT_RUST_PORT, 25_000);

  if (!usedRealClone) {
    await cdp.evaluate(`window.gitnest.workspace.addDirectory({ path: ${JSON.stringify(fixtureWorkspace)} })`);
    await cdp.waitFor(
      "legacy fixture loaded",
      `(async () => {
        const r = await window.gitnest.workspace.getState();
        return Boolean(r.ok && r.value.workspace.worktrees.length >= 3);
      })()`,
      25_000
    );
    await rustAction(DEFAULT_RUST_PORT, {
      action: "add_directory",
      path: fixtureWorkspace
    });
  }

  const legacySnap = await inspectLegacyDom(cdp);
  const rustSnap = await rustUiState(DEFAULT_RUST_PORT);
  await captureLegacyScreenshot(cdp, join(resultsDir, "legacy-initial.png"));
  cdp.close();

  const sessionMeta = {
    startedAt: new Date().toISOString(),
    layout,
    usedRealClone,
    fixtureWorkspace: usedRealClone ? null : fixtureWorkspace,
    legacy: {
      pid: legacyChild.pid,
      windowTitle: "[Legacy-TS] GitNest",
      cdpPort: DEFAULT_CDP_PORT,
      userDataDir: legacyUserData,
      bounds: legacyBounds
    },
    rust: {
      pid: rustChild.pid,
      windowTitle: "[Rust-GPUI] GitNest",
      debugPort: DEFAULT_RUST_PORT,
      userDataDir: rustUserData,
      bounds: rustBounds,
      health: rustHealth
    }
  };
  await writeFile(sessionFile, JSON.stringify(sessionMeta, null, 2), "utf8");
  await writeFile(
    join(resultsDir, "initial-comparison.json"),
    JSON.stringify({ session: sessionMeta, legacy: legacySnap, rust: rustSnap }, null, 2),
    "utf8"
  );

  console.log(JSON.stringify({ ok: true, sessionFile, session: sessionMeta }, null, 2));
}

async function driveLegacyScene(cdp, scene) {
  const clickByText = async (selector, text) =>
    cdp.evaluate(`(() => {
      const nodes = [...document.querySelectorAll(${JSON.stringify(selector)})];
      const hit = nodes.find((n) => (n.textContent || "").trim().includes(${JSON.stringify(text)}));
      if (!hit) return false;
      hit.click();
      return true;
    })()`);

  const clickRail = async (labelFrag) =>
    cdp.evaluate(`(() => {
      const buttons = [...document.querySelectorAll(".activity-rail button")];
      const hit = buttons.find((b) =>
        ((b.getAttribute("aria-label") || "") + " " + (b.getAttribute("title") || "")).includes(${JSON.stringify(labelFrag)})
      );
      if (!hit) return false;
      hit.click();
      return true;
    })()`);

  const closeLegacyDialogs = async () =>
    cdp.evaluate(`(() => {
      const target = document.activeElement || document.body;
      target.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", code: "Escape", keyCode: 27, which: 27, bubbles: true, cancelable: true }));
      window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", code: "Escape", keyCode: 27, which: 27, bubbles: true, cancelable: true }));
      const closeBtn = document.querySelector("[role='dialog'] button[aria-label*='关闭'], .modal-close, #global-search-dialog button");
      if (closeBtn && (closeBtn.textContent || "").trim() === "Esc") closeBtn.click();
      return true;
    })()`);

  await closeLegacyDialogs();
  await delay(80);

  switch (scene) {
    case "workspace-overview":
      await clickRail("Workspace");
      await delay(80);
      await clickByText(".context-tabs button, .context-tab", "概览");
      break;
    case "workspace-repos":
      await clickRail("Workspace");
      await delay(80);
      await clickByText(".context-tabs button, .context-tab", "仓库");
      break;
    case "workspace-activity":
      await clickRail("Workspace");
      await delay(80);
      await clickByText(".context-tabs button, .context-tab", "活动");
      break;
    case "workspace-worktrees":
      await clickRail("Workspace");
      await delay(80);
      await clickByText(".context-tabs button, .context-tab", "Worktree");
      break;
    case "repo-overview":
    case "repo-changes-list":
    case "repo-changes-tree":
    case "repo-changes-stash":
    case "repo-history":
    case "repo-branches":
    case "repo-worktrees": {
      await clickRail("Workspace");
      await delay(80);
      await cdp.evaluate(`(() => {
        const row = document.querySelector(".workspace-sidebar [data-worktree-id], .sidebar-repository-row, .workspace-sidebar button.repository-row, .repository-status-row");
        if (row) row.click();
      })()`);
      await delay(120);
      const tabMap = {
        "repo-overview": "概览",
        "repo-changes-list": "变更",
        "repo-changes-tree": "变更",
        "repo-changes-stash": "变更",
        "repo-history": "历史",
        "repo-branches": "分支",
        "repo-worktrees": "Worktree"
      };
      await clickByText(".context-tabs button, .context-tab", tabMap[scene]);
      await delay(120);
      if (scene === "repo-changes-stash") {
        await clickByText("button", "储藏的变更");
      }
      break;
    }
    case "operations":
      await clickRail("操作");
      break;
    case "settings-general":
    case "settings-appearance":
    case "settings-ai":
    case "settings-git":
    case "settings-account": {
      await clickRail("设置");
      await delay(100);
      const secMap = {
        "settings-general": "通用",
        "settings-appearance": "主题设置",
        "settings-ai": "AI 提交信息",
        "settings-git": "运行环境与同步策略",
        "settings-account": "账号与认证"
      };
      await clickByText(".settings-nav button, nav button, aside button, button", secMap[scene]);
      break;
    }
    case "dialog-search":
      await clickRail("全局搜索");
      break;
    case "dialog-branch-switch":
      await driveLegacyScene(cdp, "repo-overview");
      await clickByText(".repository-header button", "main");
      break;
    case "close-dialogs":
      await closeLegacyDialogs();
      break;
    default:
      break;
  }
}

async function driveRustScene(port, scene) {
  await rustAction(port, { action: "close_dialog" });
  switch (scene) {
    case "workspace-overview":
      await rustAction(port, { action: "set_workspace_tab", tab: "overview" });
      break;
    case "workspace-repos":
      await rustAction(port, { action: "set_workspace_tab", tab: "repositories" });
      break;
    case "workspace-activity":
      await rustAction(port, { action: "set_workspace_tab", tab: "activity" });
      break;
    case "workspace-worktrees":
      await rustAction(port, { action: "set_workspace_tab", tab: "worktrees" });
      break;
    case "repo-overview":
      await rustAction(port, { action: "select_target", index: 0 });
      await rustAction(port, { action: "set_repo_tab", tab: "overview" });
      break;
    case "repo-changes-list":
      await rustAction(port, { action: "select_target", index: 0 });
      await rustAction(port, { action: "set_changes_stash_mode", enabled: false });
      await rustAction(port, { action: "set_repo_tab", tab: "changes" });
      break;
    case "repo-changes-tree":
      await rustAction(port, { action: "select_target", index: 0 });
      await rustAction(port, { action: "set_changes_stash_mode", enabled: false });
      await rustAction(port, { action: "set_repo_tab", tab: "changes" });
      await rustAction(port, { action: "toggle_file_view" });
      break;
    case "repo-changes-stash":
      await rustAction(port, { action: "select_target", index: 0 });
      await rustAction(port, { action: "set_repo_tab", tab: "changes" });
      await rustAction(port, { action: "set_changes_stash_mode", enabled: true });
      break;
    case "repo-history":
      await rustAction(port, { action: "select_target", index: 0 });
      await rustAction(port, { action: "set_repo_tab", tab: "history" });
      break;
    case "repo-branches":
      await rustAction(port, { action: "select_target", index: 0 });
      await rustAction(port, { action: "set_repo_tab", tab: "branches" });
      break;
    case "repo-worktrees":
      await rustAction(port, { action: "select_target", index: 0 });
      await rustAction(port, { action: "set_repo_tab", tab: "worktrees" });
      break;
    case "operations":
      await rustAction(port, { action: "set_surface", surface: "operations" });
      break;
    case "settings-general":
      await rustAction(port, { action: "set_settings_section", section: "general" });
      break;
    case "settings-appearance":
      await rustAction(port, { action: "set_settings_section", section: "appearance" });
      break;
    case "settings-ai":
      await rustAction(port, { action: "set_settings_section", section: "ai" });
      break;
    case "settings-git":
      await rustAction(port, { action: "set_settings_section", section: "git" });
      break;
    case "settings-account":
      await rustAction(port, { action: "set_settings_section", section: "account" });
      break;
    case "dialog-search":
      await rustAction(port, { action: "open_dialog", kind: "global_search" });
      break;
    case "dialog-branch-switch":
      await rustAction(port, { action: "select_target", index: 0 });
      await rustAction(port, { action: "open_dialog", kind: "branch_switch" });
      break;
    case "dialog-repo-mgmt":
      await rustAction(port, { action: "select_target", index: 0 });
      await rustAction(port, { action: "open_dialog", kind: "repo_management" });
      break;
    case "dialog-create-stash":
      await rustAction(port, { action: "select_target", index: 0 });
      await rustAction(port, { action: "open_dialog", kind: "create_stash" });
      break;
    case "dialog-ignore":
      await rustAction(port, { action: "select_target", index: 0 });
      await rustAction(port, { action: "open_dialog", kind: "ignore" });
      break;
    case "dialog-about":
      await rustAction(port, { action: "open_dialog", kind: "version_about" });
      break;
    case "close-dialogs":
      await rustAction(port, { action: "close_dialog" });
      break;
    default:
      if (scene.startsWith("theme-")) {
        await rustAction(port, {
          action: "apply_theme_preset",
          id: scene.slice("theme-".length)
        });
      }
      break;
  }
}

async function cmdSync(scene) {
  if (!scene) {
    throw new Error("Usage: node scripts/dual-parity-harness.mjs sync <scene>");
  }
  await mkdir(resultsDir, { recursive: true });
  const cdp = await connectLegacyCdp(DEFAULT_CDP_PORT);
  await Promise.all([
    driveLegacyScene(cdp, scene),
    driveRustScene(DEFAULT_RUST_PORT, scene)
  ]);
  await delay(260);
  const [legacy, rust] = await Promise.all([
    inspectLegacyDom(cdp),
    rustUiState(DEFAULT_RUST_PORT)
  ]);
  await captureLegacyScreenshot(cdp, join(resultsDir, `legacy-${scene}.png`));
  cdp.close();

  const payload = { scene, capturedAt: new Date().toISOString(), legacy, rust };
  const outPath = join(resultsDir, `scene-${scene}.json`);
  await writeFile(outPath, JSON.stringify(payload, null, 2), "utf8");
  console.log(JSON.stringify({ ok: true, scene, outPath, legacy, rust }, null, 2));
}

async function cmdAuditAll() {
  const scenes = [
    "workspace-overview",
    "workspace-repos",
    "workspace-activity",
    "workspace-worktrees",
    "repo-overview",
    "repo-changes-list",
    "repo-changes-tree",
    "repo-changes-stash",
    "repo-history",
    "repo-branches",
    "repo-worktrees",
    "operations",
    "settings-general",
    "settings-appearance",
    "settings-ai",
    "settings-git",
    "settings-account",
    "dialog-search"
  ];
  await mkdir(resultsDir, { recursive: true });
  const cdp = await connectLegacyCdp(DEFAULT_CDP_PORT);
  const snapshots = [];

  for (const scene of scenes) {
    await Promise.all([
      driveLegacyScene(cdp, scene),
      driveRustScene(DEFAULT_RUST_PORT, scene)
    ]);
    await delay(280);
    const [legacy, rust] = await Promise.all([
      inspectLegacyDom(cdp),
      rustUiState(DEFAULT_RUST_PORT)
    ]);
    await captureLegacyScreenshot(cdp, join(resultsDir, `legacy-${scene}.png`));
    snapshots.push({ scene, legacy, rust });
  }
  await driveLegacyScene(cdp, "close-dialogs");
  await driveRustScene(DEFAULT_RUST_PORT, "close-dialogs");
  cdp.close();

  const reportPath = join(resultsDir, "dual-audit-report.json");
  await writeFile(
    reportPath,
    JSON.stringify({ generatedAt: new Date().toISOString(), count: snapshots.length, snapshots }, null, 2),
    "utf8"
  );
  console.log(JSON.stringify({ ok: true, reportPath, scenesAudited: snapshots.length }, null, 2));
}

async function cmdStatus() {
  const cdp = await connectLegacyCdp(DEFAULT_CDP_PORT);
  const [legacy, rust] = await Promise.all([
    inspectLegacyDom(cdp),
    rustUiState(DEFAULT_RUST_PORT)
  ]);
  cdp.close();
  console.log(JSON.stringify({ ok: true, legacy, rust }, null, 2));
}

async function cmdStop() {
  try {
    await rustAction(DEFAULT_RUST_PORT, { action: "quit" });
  } catch {}
  await stopExistingSession();
  console.log(JSON.stringify({ ok: true, stopped: true }, null, 2));
}

switch (command) {
  case "start":
    await cmdStart();
    break;
  case "sync":
    await cmdSync(args[1]);
    break;
  case "audit-all":
    await cmdAuditAll();
    break;
  case "status":
    await cmdStatus();
    break;
  case "stop":
    await cmdStop();
    break;
  default:
    console.log(`Usage:
  node scripts/dual-parity-harness.mjs start [--layout=split|overlap-1440] [--clone-userdata] [--rebuild]
  node scripts/dual-parity-harness.mjs sync <scene>
  node scripts/dual-parity-harness.mjs audit-all
  node scripts/dual-parity-harness.mjs status
  node scripts/dual-parity-harness.mjs stop`);
    break;
}
