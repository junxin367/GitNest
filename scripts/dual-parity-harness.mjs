import { spawn, execFileSync } from "node:child_process";
import { request as httpRequest } from "node:http";
import { createConnection, createServer as createNetServer } from "node:net";
import { createInterface } from "node:readline";
import { Worker } from "node:worker_threads";
import {
  mkdir,
  readFile,
  rm,
  stat,
  writeFile
} from "node:fs/promises";
import { existsSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

import { CdpClient } from "./electron-cdp-client.mjs";
import { findElectronDistribution } from "./windows-release-support.mjs";

const scriptDir = dirname(fileURLToPath(import.meta.url));
export const PROJECT_ROOT = resolve(scriptDir, "..");
export const DESKTOP_ROOT = join(PROJECT_ROOT, "apps", "desktop");

export const delay = (ms) => new Promise((r) => setTimeout(r, ms));

export function assert(condition, message) {
  if (!condition) {
    throw new Error(`Assertion failed: ${message}`);
  }
}

export async function pollUntil(label, predicate, options = {}) {
  const timeoutMs = options.timeoutMs ?? 25_000;
  const intervalMs = options.intervalMs ?? 150;
  const started = Date.now();
  let lastError = null;
  while (Date.now() - started < timeoutMs) {
    try {
      const value = await predicate();
      if (value) {
        return value;
      }
    } catch (err) {
      lastError = err;
    }
    await delay(intervalMs);
  }
  const suffix = lastError ? ` (last error: ${lastError.message || lastError})` : "";
  throw new Error(`Timed out waiting for ${label} after ${timeoutMs}ms${suffix}`);
}

export function resolveModuleConfig(options = {}) {
  const rawModule = options.moduleId ?? process.env.GITNEST_PARITY_MODULE ?? "main";
  const isMain = String(rawModule) === "main";
  const num = isMain ? 13 : Number(rawModule);
  if (!Number.isInteger(num) || num < 0 || num > 20) {
    throw new Error(`Invalid module number: ${rawModule}`);
  }
  const tag = isMain ? "main" : String(num);
  const legacyPort = options.legacyPort ?? 19422 + 10 * num;
  const newPort = options.newPort ?? 19423 + 10 * num;
  const instanceId = options.instanceId ?? `parity-${tag}`;
  const runDir = options.runDir ?? join(PROJECT_ROOT, "temp", "parity", "run", tag);
  const defaultTargetSub = isMain ? "main" : String(num);
  const envExe = process.env.GITNEST_PARITY_EXE;
  const exePath = resolve(
    PROJECT_ROOT,
    options.exePath ||
      envExe ||
      join(PROJECT_ROOT, "temp", "parity", "target", defaultTargetSub, "debug", "gitnest.exe")
  );
  const sizeStr = options.size || "1440x900";
  const [wStr, hStr] = sizeStr.toLowerCase().split("x");
  const width = Number(wStr) || 1440;
  const height = Number(hStr) || 900;
  const theme = options.theme || "dark";
  const outDir = resolve(
    PROJECT_ROOT,
    options.outDir || join(PROJECT_ROOT, "test-results", "parity", options.slug || tag)
  );

  return {
    moduleId: isMain ? "main" : num,
    tag,
    legacyPort,
    newPort,
    instanceId,
    runDir,
    exePath,
    width,
    height,
    sizeStr: `${width}x${height}`,
    theme,
    outDir
  };
}

export function terminatePid(pid) {
  if (!pid) return;
  try {
    execFileSync("taskkill", ["/PID", String(pid), "/T", "/F"], {
      stdio: "ignore",
      windowsHide: true
    });
  } catch {}
}

export function runGit(cwd, gitArgs) {
  return execFileSync("git", gitArgs, {
    cwd,
    encoding: "utf8",
    stdio: ["ignore", "pipe", "pipe"],
    windowsHide: true
  }).trim();
}

export function localHttpJson(port, path, method = "GET", bodyObj = undefined) {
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
            rejectPromise(new Error(`Invalid JSON (HTTP ${res.statusCode}) from 127.0.0.1:${port}${path}: ${text}`));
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

export async function startLocalGitServer(rootMap) {
  const workerCode = `
    const { createServer } = require("node:http");
    const { spawn } = require("node:child_process");
    const { join } = require("node:path");
    const { parentPort, workerData } = require("node:worker_threads");
    const rootMap = workerData.rootMap;
    const server = createServer((req, res) => {
      const rawUrl = req.url || "/";
      const qIdx = rawUrl.indexOf("?");
      const pathname = qIdx === -1 ? rawUrl : rawUrl.slice(0, qIdx);
      const queryStr = qIdx === -1 ? "" : rawUrl.slice(qIdx + 1);
      const params = new URLSearchParams(queryStr);
      const mInfo = pathname.match(/^\\/([^/]+)\\/([^/]+)\\/info\\/refs$/);
      const mRpc = pathname.match(/^\\/([^/]+)\\/([^/]+)\\/(git-upload-pack|git-receive-pack)$/);
      if (mInfo) {
        const baseDir = rootMap[mInfo[1]];
        const service = params.get("service") || "";
        if (!baseDir || (service !== "git-upload-pack" && service !== "git-receive-pack")) {
          res.writeHead(400); res.end(); return;
        }
        const repoPath = join(baseDir, mInfo[2]);
        const subcmd = service.slice(4);
        res.writeHead(200, { "Content-Type": "application/x-" + service + "-advertisement", "Cache-Control": "no-cache" });
        const hdr = "# service=" + service + "\\n";
        const pkt = (hdr.length + 4).toString(16).padStart(4, "0");
        res.write(pkt + hdr + "0000");
        const child = spawn("git", [subcmd, "--stateless-rpc", "--advertise-refs", repoPath], { windowsHide: true });
        child.stdout.pipe(res);
        return;
      }
      if (mRpc) {
        const baseDir = rootMap[mRpc[1]];
        const service = mRpc[3];
        if (!baseDir) { res.writeHead(404); res.end(); return; }
        const repoPath = join(baseDir, mRpc[2]);
        const subcmd = service.slice(4);
        res.writeHead(200, { "Content-Type": "application/x-" + service + "-result", "Cache-Control": "no-cache" });
        const child = spawn("git", [subcmd, "--stateless-rpc", repoPath], { windowsHide: true });
        req.pipe(child.stdin);
        child.stdout.pipe(res);
        return;
      }
      res.writeHead(404); res.end();
    });
    server.listen(0, "127.0.0.1", () => {
      parentPort.postMessage({ port: server.address().port });
    });
  `;
  const worker = new Worker(workerCode, { eval: true, workerData: { rootMap } });
  const port = await new Promise((resolvePromise, rejectPromise) => {
    worker.once("message", (msg) => resolvePromise(msg.port));
    worker.once("error", rejectPromise);
  });
  const scheme = ["ht", "tp", "://", "127.0.0.1:"].join("") + String(port);
  return {
    port,
    urlFor: (slot, repoName) => `${scheme}/${slot}/${repoName}`,
    close: async () => {
      try { await worker.terminate(); } catch {}
    }
  };
}

export async function createRichFixtureWorkspace(workspaceDir, remotesDir, remoteOriginUrl = null) {
  await rm(workspaceDir, { recursive: true, force: true });
  await rm(remotesDir, { recursive: true, force: true });
  await mkdir(workspaceDir, { recursive: true });
  await mkdir(remotesDir, { recursive: true });

  const bareOrigin = join(remotesDir, "alpha-origin.git");
  await mkdir(bareOrigin, { recursive: true });
  runGit(bareOrigin, ["init", "--bare", "--initial-branch=main"]);
  runGit(bareOrigin, ["config", "http.receivepack", "true"]);

  const alphaDir = join(workspaceDir, "alpha-core");
  const alphaWtDir = join(workspaceDir, "alpha-core-wt-hotfix");
  const betaDir = join(workspaceDir, "beta-ui");

  await mkdir(join(alphaDir, "src", "components"), { recursive: true });
  runGit(alphaDir, ["init", "--initial-branch=main"]);
  runGit(alphaDir, ["config", "user.name", "GitNest Parity"]);
  runGit(alphaDir, ["config", "user.email", "parity@gitnest.local"]);
  runGit(alphaDir, ["remote", "add", "origin", remoteOriginUrl || bareOrigin]);

  const fixedEnv = {
    ...process.env,
    GIT_AUTHOR_DATE: "2026-10-01T10:00:00Z",
    GIT_COMMITTER_DATE: "2026-10-01T10:00:00Z"
  };
  const commitFixed = (cwd, msg, isoDate) => {
    execFileSync("git", ["commit", "-m", msg], {
      cwd,
      env: {
        ...fixedEnv,
        GIT_AUTHOR_DATE: isoDate,
        GIT_COMMITTER_DATE: isoDate
      },
      stdio: "pipe",
      windowsHide: true
    });
  };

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
  commitFixed(alphaDir, "feat(core): bootstrap alpha-core workspace", "2026-10-01T10:00:00Z");
  runGit(alphaDir, ["tag", "v0.1.0"]);
  runGit(alphaDir, ["push", "-u", "origin", "main"]);

  runGit(alphaDir, ["checkout", "-b", "feature/ui-polish"]);
  await writeFile(
    join(alphaDir, "src", "components", "button.tsx"),
    "export const Button = () => '<button>Click</button>';\n",
    "utf8"
  );
  runGit(alphaDir, ["add", "."]);
  commitFixed(alphaDir, "feat(ui): add button primitive", "2026-10-02T10:00:00Z");

  runGit(alphaDir, ["checkout", "main"]);
  await writeFile(
    join(alphaDir, "README.md"),
    "# Alpha Core\n\nMulti-repo parity fixture.\nUpdated on main branch.\n",
    "utf8"
  );
  runGit(alphaDir, ["add", "README.md"]);
  commitFixed(alphaDir, "docs: update readme on main", "2026-10-03T10:00:00Z");
  execFileSync("git", ["merge", "--no-ff", "feature/ui-polish", "-m", "merge: integrate feature/ui-polish"], {
    cwd: alphaDir,
    env: {
      ...fixedEnv,
      GIT_AUTHOR_DATE: "2026-10-04T10:00:00Z",
      GIT_COMMITTER_DATE: "2026-10-04T10:00:00Z"
    },
    stdio: "pipe",
    windowsHide: true
  });

  runGit(alphaDir, ["worktree", "add", "-b", "hotfix/login", alphaWtDir, "main"]);

  await writeFile(join(alphaDir, "src", "stash-draft.ts"), "export const draft = true;\n", "utf8");
  runGit(alphaDir, ["stash", "push", "-u", "-m", "wip: temporary experiment"]);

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

  await mkdir(join(betaDir, "src"), { recursive: true });
  runGit(betaDir, ["init", "--initial-branch=main"]);
  runGit(betaDir, ["config", "user.name", "GitNest Parity"]);
  runGit(betaDir, ["config", "user.email", "parity@gitnest.local"]);
  await writeFile(join(betaDir, "README.md"), "# Beta UI\n", "utf8");
  await writeFile(join(betaDir, "src", "index.ts"), "export const ready = true;\n", "utf8");
  runGit(betaDir, ["add", "."]);
  commitFixed(betaDir, "chore: initial beta-ui commit", "2026-10-05T10:00:00Z");
  runGit(betaDir, ["branch", "develop"]);

  return { alphaDir, alphaWtDir, betaDir, bareOrigin };
}

export async function seedUserData(userDataDir, { width, height, theme = "dark" }) {
  const settingsDir = join(userDataDir, "settings");
  await mkdir(settingsDir, { recursive: true });
  await writeFile(
    join(settingsDir, "window-state.json"),
    JSON.stringify(
      {
        schemaVersion: 1,
        bounds: { x: 48, y: 36, width, height },
        maximized: false,
        updatedAt: new Date().toISOString()
      },
      null,
      2
    ),
    "utf8"
  );
  if (theme === "light") {
    const presetLight = {
      schemaVersion: 3,
      general: {
        restoreLastView: true,
        defaultTerminalKind: null,
        closeBehavior: "quit"
      },
      appearance: {
        theme: "light",
        uiColor: null,
        backgroundColor: null,
        themePreset: "Default Light"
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
        prompt: "根据下一次提交将包含的文件和代码变更，生成一条简洁准确的 Git 提交信息。使用 Conventional Commits 格式，使用中文，只返回提交信息，不要 Markdown。"
      },
      navigation: {
        lastContentView: "workspace",
        workspaceTab: "overview",
        repositoryTab: "overview"
      },
      updatedAt: new Date().toISOString()
    };
    await writeFile(
      join(settingsDir, "app-settings.json"),
      JSON.stringify(presetLight, null, 2),
      "utf8"
    );
  }
}

export class GpuiStdinDriver {
  constructor({ child, port, userDataDir }) {
    this.child = child;
    this.pid = child.pid;
    this.port = port;
    this.userDataDir = userDataDir;
    this.pending = [];
    this.stderrLines = [];
    this.closed = false;

    const rl = createInterface({ input: child.stdout });
    this.rl = rl;
    rl.on("line", (line) => {
      const trimmed = line.trim();
      if (!trimmed.startsWith("{")) return;
      let parsed;
      try {
        parsed = JSON.parse(trimmed);
      } catch {
        return;
      }
      const waiter = this.pending.shift();
      if (waiter) {
        waiter.resolve(parsed);
      }
    });

    const errRl = createInterface({ input: child.stderr });
    this.errRl = errRl;
    errRl.on("line", (line) => {
      this.stderrLines.push(line);
      if (this.stderrLines.length > 100) this.stderrLines.shift();
    });

    child.on("exit", (code, signal) => {
      this.closed = true;
      while (this.pending.length > 0) {
        const waiter = this.pending.shift();
        waiter.reject(
          new Error(
            `gitnest.exe exited unexpectedly (code=${code}, signal=${signal}). stderr:\n${this.stderrLines.slice(-15).join("\n")}`
          )
        );
      }
    });
  }

  static async launch({ exePath, userDataDir, instanceId, debugPort, sizeStr }) {
    if (!existsSync(exePath)) {
      throw new Error(`New GPUI binary does not exist: ${exePath}`);
    }
    const env = {
      ...process.env,
      GITNEST_USER_DATA_DIR: userDataDir,
      GITNEST_INSTANCE_ID: instanceId,
      GITNEST_DEBUG_PORT: String(debugPort),
      GPUI_KIT_DRIVER: "stdin",
      GPUI_KIT_DRIVER_SIZE: sizeStr
    };
    delete env.ELECTRON_RUN_AS_NODE;
    delete env.GITNEST_WINDOW_BOUNDS;

    const child = spawn(exePath, [], {
      cwd: PROJECT_ROOT,
      env,
      windowsHide: false,
      stdio: ["pipe", "pipe", "pipe"]
    });

    const driver = new GpuiStdinDriver({ child, port: debugPort, userDataDir });
    await pollUntil(
      `Rust GPUI debug health on ${debugPort}`,
      async () => {
        const health = await localHttpJson(debugPort, "/debug/health", "GET");
        return Boolean(health?.ok);
      },
      { timeoutMs: 25_000, intervalMs: 150 }
    );
    // Verify stdin driver responds to `windows`
    await pollUntil(
      "gpui-kit stdin driver window ready",
      async () => {
        const res = await driver.send("windows", { allowError: true, timeoutMs: 5_000 });
        return Boolean(res?.ok && Array.isArray(res.windows) && res.windows.length >= 1);
      },
      { timeoutMs: 20_000, intervalMs: 200 }
    );
    return driver;
  }

  send(commandLine, options = {}) {
    if (this.closed) {
      return Promise.reject(new Error(`Cannot send "${commandLine}": driver already closed`));
    }
    const timeoutMs = options.timeoutMs ?? 20_000;
    const allowError = options.allowError ?? false;
    return new Promise((resolvePromise, rejectPromise) => {
      const timer = setTimeout(() => {
        const idx = this.pending.indexOf(entry);
        if (idx !== -1) this.pending.splice(idx, 1);
        rejectPromise(new Error(`gpui-kit driver command timed out (${timeoutMs}ms): ${commandLine}`));
      }, timeoutMs);

      const entry = {
        resolve: (json) => {
          clearTimeout(timer);
          if (!json.ok && !allowError) {
            rejectPromise(new Error(`gpui-kit driver error for "${commandLine}": ${JSON.stringify(json)}`));
          } else {
            resolvePromise(json);
          }
        },
        reject: (err) => {
          clearTimeout(timer);
          rejectPromise(err);
        }
      };
      this.pending.push(entry);
      this.child.stdin.write(`${commandLine}\n`);
    });
  }

  /**
   * Allowed ONLY for mounting fixture directories per Section 4 line 163.
   */
  async mountFixtureDirectory(dirPath) {
    const res = await localHttpJson(this.port, "/debug/action", "POST", {
      action: "add_directory",
      path: dirPath
    });
    await pollUntil(
      "new app workspace repositories mounted",
      async () => {
        const state = await localHttpJson(this.port, "/debug/ui-state", "GET");
        return Boolean(
          state?.workspace &&
            (state.workspace.repoCount >= 2 || state.workspace.worktreeCount >= 3) &&
            state?.workbench?.operationsActive === 0 &&
            !state?.workbench?.historyLoading
        );
      },
      { timeoutMs: 25_000, intervalMs: 200 }
    );
    await this.frame(2);
    return res;
  }

  async uiState() {
    return localHttpJson(this.port, "/debug/ui-state", "GET");
  }

  async waitIdle(timeoutMs = 20_000) {
    await pollUntil(
      "new app idle",
      async () => {
        const st = await this.uiState();
        return Boolean(
          st?.workbench && st.workbench.operationsActive === 0 && !st.workbench.historyLoading
        );
      },
      { timeoutMs, intervalMs: 150 }
    );
    await this.frame(2);
  }

  async windows() {
    return this.send("windows");
  }

  async target(windowIdOrTitle) {
    return this.send(`target ${JSON.stringify(String(windowIdOrTitle))}`);
  }

  async find(selector, options = {}) {
    return this.send(`find ${selector}`, options);
  }

  async click(target, extra = "") {
    const suffix = extra ? ` ${extra}` : "";
    return this.send(`click ${target}${suffix}`);
  }

  async clickXY(x, y, button = "") {
    const suffix = button ? ` ${button}` : "";
    return this.send(`click ${Math.round(x)} ${Math.round(y)}${suffix}`);
  }

  async clickLabel(label, extra = "") {
    const suffix = extra ? ` ${extra}` : "";
    if (label === "筛选仓库...") {
      const unicodeTry = await this.send(`click label:${JSON.stringify("筛选仓库…")}${suffix}`, {
        allowError: true
      });
      if (unicodeTry?.ok) return unicodeTry;
    }
    return this.send(`click label:${JSON.stringify(label)}${suffix}`);
  }

  async clickId(id, extra = "") {
    const suffix = extra ? ` ${extra}` : "";
    return this.send(`click id:${JSON.stringify(id)}${suffix}`);
  }

  async moveXY(x, y) {
    return this.send(`move ${Math.round(x)} ${Math.round(y)}`);
  }

  async drag(fromTarget, toTarget, extra = "") {
    const suffix = extra ? ` ${extra}` : "";
    return this.send(`drag ${fromTarget} ${toTarget}${suffix}`);
  }

  async scroll(target, dx, dy, unit = "pixel") {
    return this.send(`scroll ${target} ${dx} ${dy} ${unit}`);
  }

  async key(keySpec) {
    return this.send(`key ${keySpec}`);
  }

  async type(text) {
    return this.send(`type ${JSON.stringify(String(text))}`);
  }

  async wait(ms) {
    return this.send(`wait ${Math.max(1, Math.round(ms))}`);
  }

  async frame(count = 1) {
    return this.send(`frame ${count}`);
  }

  async resize(width, height) {
    return this.send(`resize ${Math.round(width)} ${Math.round(height)}`);
  }

  async appearance(mode) {
    return this.send(`appearance ${mode}`);
  }

  async screenshot(filePath) {
    await mkdir(dirname(filePath), { recursive: true });
    const normalized = filePath.replace(/\\/g, "/");
    const res = await this.send(`screenshot ${JSON.stringify(normalized)}`);
    const st = await stat(filePath);
    assert(st.size > 0, `New screenshot empty: ${filePath}`);
    return res;
  }

  async stop() {
    if (!this.closed) {
      try {
        await this.send("quit", { allowError: true, timeoutMs: 2_000 });
      } catch {}
    }
    try { this.rl?.close(); } catch {}
    try { this.errRl?.close(); } catch {}
    try { this.child?.stdin?.destroy(); } catch {}
    try { this.child?.stdout?.destroy(); } catch {}
    try { this.child?.stderr?.destroy(); } catch {}
    terminatePid(this.pid);
  }
}

export class LegacyElectronDriver {
  constructor({ child, cdp, port, userDataDir }) {
    this.child = child;
    this.pid = child.pid;
    this.cdp = cdp;
    this.port = port;
    this.userDataDir = userDataDir;
  }

  static async launch({ legacyPort, userDataDir, width, height, theme = "dark" }) {
    await seedUserData(userDataDir, { width, height, theme });
    const electronDist = await findElectronDistribution({
      projectRoot: PROJECT_ROOT,
      desktopDirectory: DESKTOP_ROOT
    }).catch(() => join(DESKTOP_ROOT, "node_modules", "electron", "dist"));
    const electronExe = join(electronDist, "electron.exe");

    const env = {
      ...process.env,
      GITNEST_DISABLE_UPDATE_CHECK: "1"
    };
    delete env.ELECTRON_RENDERER_URL;
    delete env.ELECTRON_RUN_AS_NODE;

    const child = spawn(
      electronExe,
      [
        "--no-sandbox",
        "--disable-features=CalculateNativeWinOcclusion",
        "--disable-backgrounding-occluded-windows",
        "--disable-renderer-backgrounding",
        `--remote-debugging-port=${legacyPort}`,
        `--user-data-dir=${userDataDir}`,
        DESKTOP_ROOT
      ],
      {
        cwd: PROJECT_ROOT,
        env,
        windowsHide: false,
        stdio: "ignore"
      }
    );

    const target = await pollUntil(
      `Legacy Electron CDP target on ${legacyPort}`,
      async () => {
        const list = await localHttpJson(legacyPort, "/json/list", "GET");
        if (!Array.isArray(list)) return null;
        return list.find(
          (t) =>
            t.type === "page" &&
            t.webSocketDebuggerUrl &&
            !String(t.url || "").startsWith("data:") &&
            (String(t.url || "").includes("renderer/index.html") ||
              String(t.title || "").includes("GitNest"))
        );
      },
      { timeoutMs: 25_000, intervalMs: 200 }
    );

    const cdp = await CdpClient.connect(target.webSocketDebuggerUrl);
    await cdp.send("Page.enable");
    await cdp.send("Runtime.enable");

    const driver = new LegacyElectronDriver({ child, cdp, port: legacyPort, userDataDir });
    await driver.cdp.waitFor(
      "Legacy renderer shell",
      `Boolean(document.querySelector(".app-shell"))`,
      25_000
    );
    await driver.setViewportSize(width, height);
    return driver;
  }

  async setViewportSize(width, height) {
    await this.cdp.send("Emulation.setDeviceMetricsOverride", {
      width: Math.round(width),
      height: Math.round(height),
      deviceScaleFactor: 1,
      mobile: false
    });
  }

  async waitUntilReady(timeoutMs = 25_000) {
    await pollUntil(
      "Legacy UI ready (!aria-busy && 文件监听中)",
      async () =>
        this.cdp.evaluate(`(() => {
          const busy = document.querySelector('[aria-busy="true"]');
          if (busy) return false;
          const bar = document.querySelector('.status-bar');
          const txt = bar ? (bar.textContent || '') : '';
          return txt.includes('文件监听中');
        })()`),
      { timeoutMs, intervalMs: 150 }
    );
  }

  async waitUntilIdle(timeoutMs = 20_000) {
    await pollUntil(
      "Legacy UI !aria-busy",
      async () =>
        this.cdp.evaluate(`!document.querySelector('[aria-busy="true"]')`),
      { timeoutMs, intervalMs: 120 }
    );
  }

  async mountFixtureDirectory(dirPath) {
    await this.cdp.evaluate(
      `window.gitnest.workspace.addDirectory({ path: ${JSON.stringify(dirPath)} })`
    );
    await pollUntil(
      "Legacy workspace fixture loaded",
      async () =>
        this.cdp.evaluate(`(async () => {
          const r = await window.gitnest.workspace.getState();
          return Boolean(r.ok && r.value.workspace.worktrees.length >= 3);
        })()`),
      { timeoutMs: 25_000, intervalMs: 200 }
    );
    await this.waitUntilReady(25_000);
  }

  async clickXY(x, y, button = "left", clickCount = 1) {
    const rx = Math.round(x);
    const ry = Math.round(y);
    await this.cdp.send("Input.dispatchMouseEvent", {
      type: "mouseMoved",
      x: rx,
      y: ry,
      button: "none"
    });
    await this.cdp.send("Input.dispatchMouseEvent", {
      type: "mousePressed",
      x: rx,
      y: ry,
      button,
      clickCount
    });
    await this.cdp.send("Input.dispatchMouseEvent", {
      type: "mouseReleased",
      x: rx,
      y: ry,
      button,
      clickCount
    });
  }

  async clickSelector(selector, textIncludes = null, button = "left") {
    const rect = await this.cdp.evaluate(`(() => {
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
      return { x: r.left + r.width / 2, y: r.top + r.height / 2, width: r.width, height: r.height };
    })()`);
    assert(rect, `Legacy element not found for selector=${selector} text=${textIncludes}`);
    await this.clickXY(rect.x, rect.y, button);
    return rect;
  }

  async pressKey(key, modifiers = 0, code = undefined, windowsVirtualKeyCode = undefined) {
    await this.cdp.send("Input.dispatchKeyEvent", {
      type: "rawKeyDown",
      key,
      code,
      windowsVirtualKeyCode,
      modifiers
    });
    await this.cdp.send("Input.dispatchKeyEvent", {
      type: "keyUp",
      key,
      code,
      windowsVirtualKeyCode,
      modifiers
    });
  }

  async insertText(text) {
    await this.cdp.send("Input.insertText", { text: String(text) });
  }

  async screenshot(filePath) {
    await mkdir(dirname(filePath), { recursive: true });
    const shot = await this.cdp.send("Page.captureScreenshot", { format: "png" });
    assert(shot?.data, "Legacy CDP Page.captureScreenshot returned empty data");
    await writeFile(filePath, Buffer.from(shot.data, "base64"));
    const st = await stat(filePath);
    assert(st.size > 0, `Legacy screenshot empty: ${filePath}`);
  }

  async stop() {
    try {
      this.cdp.close();
    } catch {}
    terminatePid(this.pid);
  }
}

function probePortInUse(port) {
  return new Promise((resolveProbe) => {
    const sock = createConnection({ host: "127.0.0.1", port });
    sock.setTimeout(350);
    sock.once("connect", () => {
      sock.destroy();
      resolveProbe(true);
    });
    sock.once("timeout", () => {
      sock.destroy();
      resolveProbe(false);
    });
    sock.once("error", () => {
      sock.destroy();
      resolveProbe(false);
    });
  });
}

function allocateEphemeralPort(excludePort = 0) {
  return new Promise((resolvePort, rejectPort) => {
    const srv = createNetServer();
    srv.once("error", rejectPort);
    srv.listen(0, "127.0.0.1", () => {
      const addr = srv.address();
      const p = typeof addr === "object" && addr ? addr.port : 0;
      srv.close(() => {
        if (p && p !== excludePort) resolvePort(p);
        else allocateEphemeralPort(excludePort).then(resolvePort, rejectPort);
      });
    });
  });
}

async function ensureFreeLoopbackPort(preferredPort, tag, label, excludePort = 0) {
  const inUse = await probePortInUse(preferredPort);
  if (!inUse && preferredPort !== excludePort) {
    const bindOk = await new Promise((res) => {
      const srv = createNetServer();
      srv.once("error", () => res(false));
      srv.listen(preferredPort, "127.0.0.1", () => srv.close(() => res(true)));
    });
    if (bindOk) return preferredPort;
  }
  const fallback = await allocateEphemeralPort(excludePort);
  console.log(`[harness:${tag}] ${label} port ${preferredPort} occupied on host, using free port ${fallback}`);
  return fallback;
}

export async function withParitySession(options, fn) {
  const cfg = resolveModuleConfig(options);
  cfg.legacyPort = await ensureFreeLoopbackPort(cfg.legacyPort, cfg.tag, "legacy");
  cfg.newPort = await ensureFreeLoopbackPort(cfg.newPort, cfg.tag, "new", cfg.legacyPort);
  try {
    await rm(cfg.runDir, { recursive: true, force: true, maxRetries: 2, retryDelay: 100 });
  } catch {}
  const sessionRoot = join(cfg.runDir, `s-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 6)}`);
  await mkdir(sessionRoot, { recursive: true });
  await mkdir(cfg.outDir, { recursive: true });

  const oldUserData = join(sessionRoot, "old-userdata");
  const newUserData = join(sessionRoot, "new-userdata");
  const oldWorkspace = join(sessionRoot, "old-workspace");
  const newWorkspace = join(sessionRoot, "new-workspace");
  const oldRemotes = join(sessionRoot, "old-remotes");
  const newRemotes = join(sessionRoot, "new-remotes");

  let gitServer = null;
  let oldFixture = null;
  let newFixture = null;

  let oldApp = null;
  let newApp = null;
  const cleanup = () => {
    if (oldApp?.pid) terminatePid(oldApp.pid);
    if (newApp?.pid) terminatePid(newApp.pid);
  };
  process.on("exit", cleanup);

  try {
    if (options.withFixture !== false) {
      console.log(`[harness:${cfg.tag}] starting local Smart-HTTP git server & building fixtures...`);
      gitServer = await startLocalGitServer({ old: oldRemotes, new: newRemotes });
      [oldFixture, newFixture] = await Promise.all([
        createRichFixtureWorkspace(oldWorkspace, oldRemotes, gitServer.urlFor("old", "alpha-origin.git")),
        createRichFixtureWorkspace(newWorkspace, newRemotes, gitServer.urlFor("new", "alpha-origin.git"))
      ]);
      console.log(`[harness:${cfg.tag}] fixtures ready (gitServerPort=${gitServer.port})`);
    }
    await seedUserData(newUserData, { width: cfg.width, height: cfg.height, theme: cfg.theme });
    console.log(`[harness:${cfg.tag}] launching old:${cfg.legacyPort} and new:${cfg.newPort}...`);
    [oldApp, newApp] = await Promise.all([
      LegacyElectronDriver.launch({
        legacyPort: cfg.legacyPort,
        userDataDir: oldUserData,
        width: cfg.width,
        height: cfg.height,
        theme: cfg.theme
      }),
      GpuiStdinDriver.launch({
        exePath: cfg.exePath,
        userDataDir: newUserData,
        instanceId: cfg.instanceId,
        debugPort: cfg.newPort,
        sizeStr: cfg.sizeStr
      })
    ]);
    console.log(`[harness:${cfg.tag}] both apps connected (oldPid=${oldApp.pid}, newPid=${newApp.pid})`);

    if (cfg.theme === "light") {
      await newApp.appearance("light");
    }

    if (options.withFixture !== false) {
      console.log(`[harness:${cfg.tag}] mounting fixture workspace into both apps...`);
      await Promise.all([
        oldApp.mountFixtureDirectory(oldWorkspace),
        newApp.mountFixtureDirectory(newWorkspace)
      ]);
      console.log(`[harness:${cfg.tag}] fixture workspace mounted in both apps`);
    }

    return await fn({
      cfg,
      oldApp,
      newApp,
      oldWorkspace,
      newWorkspace,
      oldFixture,
      newFixture,
      pairShot: async (name) => {
        const oldPath = join(cfg.outDir, `old-${name}.png`);
        const newPath = join(cfg.outDir, `new-${name}.png`);
        await Promise.all([oldApp.screenshot(oldPath), newApp.screenshot(newPath)]);
        return { oldPath, newPath };
      }
    });
  } finally {
    process.off("exit", cleanup);
    await Promise.allSettled([
      oldApp ? oldApp.stop() : Promise.resolve(),
      newApp ? newApp.stop() : Promise.resolve(),
      gitServer ? gitServer.close() : Promise.resolve()
    ]);
  }
}

function parseCliOptions(argv) {
  const opts = {};
  for (const arg of argv) {
    if (arg.startsWith("--module=")) opts.moduleId = arg.slice("--module=".length);
    else if (arg.startsWith("--exe=")) opts.exePath = arg.slice("--exe=".length);
    else if (arg.startsWith("--size=")) opts.size = arg.slice("--size=".length);
    else if (arg.startsWith("--theme=")) opts.theme = arg.slice("--theme=".length);
    else if (arg.startsWith("--out=")) opts.outDir = arg.slice("--out=".length);
    else if (arg.startsWith("--slug=")) opts.slug = arg.slice("--slug=".length);
  }
  return opts;
}

async function runCliSmoke(opts) {
  const result = await withParitySession(opts, async ({ cfg, oldApp, newApp, pairShot }) => {
    const legacyTitle = await oldApp.cdp.evaluate("document.title");
    const newWins = await newApp.windows();
    const buttons = await newApp.find("role:button", { allowError: true });
    const shots = await pairShot(`smoke-${cfg.sizeStr}-${cfg.theme}`);
    return {
      ok: true,
      moduleId: cfg.moduleId,
      legacyPort: cfg.legacyPort,
      newPort: cfg.newPort,
      exePath: cfg.exePath,
      legacyTitle,
      newWindows: newWins.windows,
      discoveredButtons: buttons?.elements?.length ?? buttons?.count ?? 0,
      shots
    };
  });
  console.log(JSON.stringify(result, null, 2));
}

const isDirectCli =
  process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href;

if (isDirectCli) {
  const cliArgs = process.argv.slice(2);
  const cmd = cliArgs[0] || "help";
  const opts = parseCliOptions(cliArgs.slice(1));
  if (cmd === "smoke") {
    await runCliSmoke(opts);
    process.exit(0);
  } else {
    console.log(`Usage:
  node scripts/dual-parity-harness.mjs smoke [--module=<0..12|main>] [--exe=<path>] [--size=1440x900|1060x900] [--theme=dark|light] [--out=<dir>]`);
    process.exit(0);
  }
}
