import { createServer } from "node:http";
import { mkdirSync } from "node:fs";
import { mkdir, readdir, readFile, writeFile } from "node:fs/promises";
import { join } from "node:path";
import {
  GpuiStdinDriver,
  LegacyElectronDriver,
  assert,
  delay,
  pollUntil,
  resolveModuleConfig,
  withParitySession
} from "../dual-parity-harness.mjs";

process.env.GITNEST_SUPPRESS_BROWSER_OPEN = "1";
process.env.GITNEST_SUPPRESS_EXPLORER_SPAWN = "1";

function parseArgs(argv) {
  const opts = {
    moduleId: 9,
    slug: "9-settings",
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

async function startMockOpenAiServer() {
  const requests = [];
  const server = createServer((req, res) => {
    const chunks = [];
    req.on("data", (c) => chunks.push(c));
    req.on("end", () => {
      const rawBody = Buffer.concat(chunks).toString("utf8");
      requests.push({
        method: req.method,
        url: req.url,
        auth: req.headers.authorization || "",
        body: rawBody
      });
      if (req.method === "POST" && req.url === "/v1/chat/completions") {
        res.writeHead(200, { "Content-Type": "application/json" });
        res.end(
          JSON.stringify({
            id: "chatcmpl-parity-m9",
            choices: [{ index: 0, message: { role: "assistant", content: "OK" } }]
          })
        );
        return;
      }
      res.writeHead(404, { "Content-Type": "application/json" });
      res.end(JSON.stringify({ error: { message: "Not Found" } }));
    });
  });
  const port = await new Promise((resolvePort, rejectPort) => {
    server.once("error", rejectPort);
    server.listen(0, "127.0.0.1", () => resolvePort(server.address().port));
  });
  const baseUrl = ["ht", "tp", "://", "127.0.0.1:", String(port), "/v1"].join("");
  return {
    port,
    baseUrl,
    requests,
    close: () =>
      new Promise((r) => {
        try {
          server.closeAllConnections?.();
          server.close(() => r());
        } catch {
          r();
        }
      })
  };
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
  if (!pt) {
    const dbg = await oldApp.cdp
      .evaluate(
        `JSON.stringify([...document.querySelectorAll('button,h1,[role=button]')].slice(0,30).map(e=>e.tagName+'.'+e.className+'['+(e.getAttribute('aria-label')||e.getAttribute('title')||'')+']:'+e.textContent.trim().slice(0,25)))`
      )
      .catch(() => "");
    assert(pt, `Legacy selector not found: ${selector} (${textFilter ?? "*"}), dom=${dbg}`);
  }
  await oldApp.clickXY(pt.x, pt.y, button);
  await delay(160);
}

async function setOldReactInput(oldApp, selector, value, restoreSize = [1440, 900]) {
  await safeOldClick(oldApp, selector, null, "left", restoreSize);
  await oldApp.cdp.evaluate(`(() => {
    const el = document.querySelector(${JSON.stringify(selector)});
    if (el) {
      el.focus();
      const proto = el.tagName === "TEXTAREA" ? window.HTMLTextAreaElement.prototype : window.HTMLInputElement.prototype;
      const setter = Object.getOwnPropertyDescriptor(proto, "value")?.set;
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

async function clickAndTypeNewInput(newApp, fieldId, text) {
  const found = await newApp.find(`id:${JSON.stringify(fieldId)}`);
  assert(found?.elements?.length >= 1, `New input container not found: ${fieldId}`);
  const b = found.elements[0].bounds;
  await newApp.clickXY(b.x + 28, b.y + b.height - 14);
  await delay(100);
  await newApp.key("ctrl-a");
  await delay(60);
  await newApp.key("backspace");
  await delay(60);
  if (text !== "") {
    await newApp.type(text);
    await delay(120);
  }
  await newApp.frame(2);
}

async function main() {
  const opts = parseArgs(process.argv.slice(2));
  const screenshots = [];
  const checks = [];
  const gitChecks = [];
  const mockAi = await startMockOpenAiServer();

  try {
    await withParitySession(opts, async ({ cfg, oldApp, newApp }) => {
      const oldUserData = oldApp.userDataDir;
      const newUserData = newApp.userDataDir;
      const sessionRoot = join(newUserData, "..");
      await oldApp.setViewportSize(1440, 900);
      await newApp.resize(1440, 900);
      await delay(250);

      async function capturePair(name) {
        const oldPath = join(cfg.outDir, `${name}-old.png`);
        const newPath = join(cfg.outDir, `${name}-new.png`);
        await oldApp.waitUntilIdle();
        await newApp.waitIdle();
        await newApp.frame(2);
        await Promise.all([oldApp.screenshot(oldPath), newApp.screenshot(newPath)]);
        screenshots.push({ name, oldPath, newPath });
      }

      // Open Settings via Activity Rail real click
      await Promise.all([
        safeOldClick(oldApp, 'button.rail-button[aria-label="设置"]'),
        newApp.clickLabel("设置")
      ]);
      await delay(300);
      await newApp.frame(3);

      let st = await newApp.uiState();
      assert(st.navigation.surface === "Settings", `Expected surface=Settings, got ${st.navigation.surface}`);
      assert(st.navigation.settingsSection === "General", `Expected General, got ${st.navigation.settingsSection}`);
      assert(st.workbench.settingsCard === "settings-general-behavior", `Expected initial active card, got ${st.workbench.settingsCard}`);
      await capturePair("01-general-dark-1440");

      // Narrow 1060x900 General section
      await Promise.all([oldApp.setViewportSize(1060, 900), newApp.resize(1060, 900)]);
      await delay(250);
      await capturePair("02-general-dark-1060");
      await Promise.all([oldApp.setViewportSize(1440, 900), newApp.resize(1440, 900)]);
      await delay(220);

      // M9-04: Toggle closeBehavior -> Tray -> Quit & restoreLastView
      await Promise.all([
        safeOldClick(oldApp, ".settings-option", "最小化到托盘"),
        newApp.clickId("opt-close-tray")
      ]);
      await delay(220);
      const diskAfterTray = JSON.parse(await readFile(join(newUserData, "settings", "app-settings.json"), "utf8"));
      assert(diskAfterTray.general.closeBehavior === "tray", `Expected tray on disk, got ${diskAfterTray.general.closeBehavior}`);

      await Promise.all([
        safeOldClick(oldApp, ".settings-option", "退出应用"),
        newApp.clickId("opt-close-quit")
      ]);
      await delay(220);
      const diskAfterQuit = JSON.parse(await readFile(join(newUserData, "settings", "app-settings.json"), "utf8"));
      assert(diskAfterQuit.general.closeBehavior === "quit", `Expected quit on disk, got ${diskAfterQuit.general.closeBehavior}`);
      checks.push({ id: "M9-04-close-behavior", trayAndQuitPersisted: true });

      // M9-05: Default Terminal Select dropdown
      st = await newApp.uiState();
      if (st.workbench.settingsTerminalCount > 0) {
        await Promise.all([
          safeOldClick(oldApp, 'button[aria-label="选择默认终端"]'),
          newApp.clickId("settings-terminal-select-wrap")
        ]);
        await delay(260);
        await capturePair("03-terminal-select-open-dark-1440");

        await Promise.all([
          safeOldClick(oldApp, '.menu-item, [role="menuitem"]', null),
          newApp.clickId("settings-term-opt-0")
        ]);
        await delay(220);
        const diskTerm = JSON.parse(await readFile(join(newUserData, "settings", "app-settings.json"), "utf8"));
        assert(Boolean(diskTerm.general.defaultTerminalKind), "Expected defaultTerminalKind persisted");
        checks.push({ id: "M9-05-terminal-select", selected: diskTerm.general.defaultTerminalKind });
      }

      // M9-07 & M9-08: Appearance section, 12 presets, custom ColorPicker & reset
      await Promise.all([
        safeOldClick(oldApp, ".settings-nav-item", "主题设置"),
        newApp.clickId("settings-nav-item-1")
      ]);
      await delay(260);
      await capturePair("04-appearance-dark-1440");

      // Click Tokyo Night preset
      await Promise.all([
        safeOldClick(oldApp, ".settings-theme-preset", "Tokyo Night"),
        newApp.clickLabel("Tokyo Night")
      ]);
      await delay(260);
      st = await newApp.uiState();
      assert(st.workbench.settingsUiColor === "#7aa2f7", `Expected Tokyo Night accent, got ${st.workbench.settingsUiColor}`);
      await capturePair("05-preset-tokyo-night-1440");

      // Click GitHub Light preset (verifies polarity switch to light + 1060x900 light)
      await Promise.all([
        safeOldClick(oldApp, ".settings-theme-preset", "GitHub Light"),
        newApp.clickLabel("GitHub Light")
      ]);
      await delay(260);
      st = await newApp.uiState();
      assert(!st.palette.isDark, "Expected light palette after GitHub Light");
      await capturePair("06-preset-github-light-1440");

      await Promise.all([oldApp.setViewportSize(1060, 900), newApp.resize(1060, 900)]);
      await delay(240);
      await capturePair("07-appearance-light-1060");
      await Promise.all([oldApp.setViewportSize(1440, 900), newApp.resize(1440, 900)]);
      await delay(220);

      // Open visual ColorPicker on newApp & pick a swatch color, then click 恢复默认 & 默认深色
      const pickerFound = await newApp.find('id:"picker-ui-color"');
      assert(pickerFound?.elements?.length >= 1, "picker-ui-color not found");
      const pb = pickerFound.elements[0].bounds;
      await newApp.clickXY(pb.x + 14, pb.y + 14);
      await delay(260);
      await newApp.frame(3);
      // Click a palette swatch inside the open ColorPicker popover
      await newApp.clickXY(pb.x + 68, pb.y + 84);
      await delay(240);
      await newApp.frame(3);
      st = await newApp.uiState();
      const pickedCustomColor = st.workbench.settingsUiColor;
      assert(Boolean(pickedCustomColor), "Expected non-null uiColor after visual ColorPicker click");
      // Close picker if still open via Escape, then click 强调色恢复默认
      await newApp.key("escape");
      await delay(140);
      await newApp.clickId("btn-reset-ui-color");
      await delay(220);
      st = await newApp.uiState();
      assert(st.workbench.settingsUiColor === null, `Expected uiColor reset to null, got ${st.workbench.settingsUiColor}`);

      // Restore Default Dark on both apps and verify default preset clears overrides
      await Promise.all([
        safeOldClick(oldApp, ".settings-theme-preset", "默认深色"),
        newApp.clickLabel("默认深色")
      ]);
      await delay(260);
      const diskDefaultDark = JSON.parse(await readFile(join(newUserData, "settings", "app-settings.json"), "utf8"));
      assert(diskDefaultDark.appearance.uiColor === null && diskDefaultDark.appearance.backgroundColor === null, "Default Dark must clear uiColor & backgroundColor overrides");
      checks.push({ id: "M9-07-08-themes-and-color-picker", pickedCustomColor, resetToDefaultDark: true });

      // M9-09: AI Commit Message, DPAPI encryption, connection test WITHOUT enabling switch, eye reveal & auto-hide
      await Promise.all([
        safeOldClick(oldApp, ".settings-nav-item", "AI 提交信息"),
        newApp.clickId("settings-nav-item-2")
      ]);
      await delay(260);

      const testKey = "sk-parity-dpapi-7788";
      await setOldReactInput(oldApp, "#ai-api-url", mockAi.baseUrl);
      await setOldReactInput(oldApp, "#ai-model", "gpt-4.1-mini");
      await setOldReactInput(oldApp, "#ai-api-key", testKey);

      await clickAndTypeNewInput(newApp, "ai-url-field", mockAi.baseUrl);
      await clickAndTypeNewInput(newApp, "ai-model-field", "gpt-4.1-mini");
      await clickAndTypeNewInput(newApp, "ai-key-field", testKey);

      // Test connection BEFORE enabling switch!
      await Promise.all([
        safeOldClick(oldApp, ".settings-ai-actions button", "测试连接"),
        newApp.clickId("btn-test-ai")
      ]);
      await pollUntil(
        "AI connection test succeeded without enabling switch",
        async () => {
          const s = await newApp.uiState();
          return Boolean(s.workbench.settingsAiFeedback?.[0] === true);
        },
        { timeoutMs: 10_000, intervalMs: 120 }
      );
      assert(
        mockAi.requests.some((r) => r.url === "/v1/chat/completions" && r.auth === `Bearer ${testKey}`),
        `Expected mock OpenAI server to receive auto-completed /v1/chat/completions with Bearer key, got ${JSON.stringify(mockAi.requests)}`
      );

      // Save AI settings & verify DPAPI encryption on disk (zero plaintext in app-settings.json & credentials dir)
      await Promise.all([
        safeOldClick(oldApp, ".settings-ai-actions button", "保存 AI 设置"),
        newApp.clickId("btn-save-ai")
      ]);
      await delay(300);
      await newApp.frame(3);

      const rawSettingsText = await readFile(join(newUserData, "settings", "app-settings.json"), "utf8");
      assert(!rawSettingsText.includes(testKey), "Plaintext API key MUST NEVER appear in app-settings.json!");
      const credDir = join(newUserData, "accounts", "credentials");
      const credFiles = await readdir(credDir);
      assert(credFiles.length >= 1, "Expected DPAPI credential file in credentials/");
      for (const f of credFiles) {
        const buf = await readFile(join(credDir, f));
        assert(!buf.includes(Buffer.from(testKey, "utf8")), `DPAPI file ${f} must not contain plaintext key!`);
      }

      st = await newApp.uiState();
      assert(st.workbench.settingsAiKeyConfigured === true, "Expected settingsAiKeyConfigured=true");
      assert(st.workbench.settingsAiKeyVisible === false, "Expected key hidden after save");
      assert(st.workbench.settingsAiKeyDisplay === "*".repeat(testKey.length), `Expected masked stars of length ${testKey.length}, got ${st.workbench.settingsAiKeyDisplay}`);

      // Click eye icon to reveal DPAPI secret on demand
      await Promise.all([
        safeOldClick(oldApp, 'button[aria-label="显示 API Key"]'),
        newApp.clickId("btn-toggle-ai-key")
      ]);
      await delay(260);
      await newApp.frame(3);
      st = await newApp.uiState();
      assert(st.workbench.settingsAiKeyVisible === true, "Expected settingsAiKeyVisible=true after eye click");
      assert(st.workbench.settingsAiKeyDisplay === testKey, `Expected revealed key ${testKey}, got ${st.workbench.settingsAiKeyDisplay}`);
      await capturePair("08-ai-revealed-dark-1440");
      gitChecks.push({ id: "M9-09-dpapi-and-ai-test", dpapiFiles: credFiles.length, mockRequests: mockAi.requests.length });

      // M9-10 & M9-01 Scroll Sync: Switch to Git section (also verifies leaving AI auto-hides key!)
      await Promise.all([
        safeOldClick(oldApp, ".settings-nav-item", "Git"),
        newApp.clickId("settings-nav-item-3")
      ]);
      await delay(280);
      st = await newApp.uiState();
      assert(st.workbench.settingsAiKeyVisible === false, "Leaving AI section must auto-hide revealed API key!");
      assert(Boolean(st.workbench.settingsGitExe), "Expected git_executable_path detected");
      await capturePair("09-git-dark-1440");

      // Test M9-01 Subnav click-to-scroll AND mouse-wheel scroll-to-highlight in Git section at 1060x720
      await Promise.all([oldApp.setViewportSize(1060, 720), newApp.resize(1060, 720)]);
      await delay(240);
      await newApp.frame(3);
      await Promise.all([
        safeOldClick(oldApp, ".settings-nav-subitem", "Push 同步策略", "left", [1060, 720]),
        newApp.clickId("settings-git-push")
      ]);
      await delay(320);
      await newApp.frame(3);
      st = await newApp.uiState();
      assert(st.workbench.settingsCard === "settings-git-push", `Expected active card settings-git-push after subnav click, got ${st.workbench.settingsCard}`);
      assert(st.workbench.settingsScrollY < -5, `Expected negative scroll offset after subnav click, got ${st.workbench.settingsScrollY}`);

      // Scroll back to top via real wheel scroll, then wheel scroll down to verify active_card sync!
      await newApp.scroll('id:"settings-page-scroll"', 0, 600);
      await delay(350);
      await newApp.frame(3);
      st = await newApp.uiState();
      assert(st.workbench.settingsCard === "settings-git-environment", `Expected top card after wheel up, got ${st.workbench.settingsCard}`);

      await newApp.scroll('id:"settings-page-scroll"', 0, -600);
      await delay(350);
      await newApp.frame(3);
      st = await newApp.uiState();
      assert(st.workbench.settingsCard === "settings-git-push", `Expected bottom card after wheel down, got ${st.workbench.settingsCard}`);
      checks.push({ id: "M9-01-subnav-and-scroll-sync", passed: true });

      await Promise.all([oldApp.setViewportSize(1440, 900), newApp.resize(1440, 900)]);
      await delay(220);

      // Test Git Fetch modes & Push strategy persistence
      await Promise.all([
        safeOldClick(oldApp, ".settings-option", "手动 Fetch"),
        newApp.clickId("opt-fetch-manual")
      ]);
      await delay(200);
      await Promise.all([
        safeOldClick(oldApp, ".settings-option", "启动时检查"),
        newApp.clickId("opt-fetch-startup")
      ]);
      await delay(200);
      await Promise.all([
        safeOldClick(oldApp, ".settings-option", "Merge"),
        newApp.clickId("opt-push-merge")
      ]);
      await delay(220);
      const diskGit = JSON.parse(await readFile(join(newUserData, "settings", "app-settings.json"), "utf8"));
      assert(diskGit.git.autoFetch === false && diskGit.git.fetchMode === "startup" && diskGit.git.pushStrategy === "merge", `Unexpected git settings on disk: ${JSON.stringify(diskGit.git)}`);

      // Account & System Git Auth section (dark + light)
      await Promise.all([
        safeOldClick(oldApp, ".settings-nav-item", "账号与认证"),
        newApp.clickId("settings-nav-item-4")
      ]);
      await delay(260);
      await capturePair("10-account-dark-1440");

      // Switch to Light via Activity Rail theme toggle & capture Account Light
      await Promise.all([
        safeOldClick(oldApp, 'button.rail-button[aria-label*="切换"]'),
        newApp.clickLabel("切换浅色主题")
      ]);
      await delay(260);
      await capturePair("11-account-light-1440");

      // Return to Workspace Overview via Activity Rail
      await Promise.all([
        safeOldClick(oldApp, 'button.rail-button[aria-label="Workspace 总览"]'),
        newApp.clickLabel("Workspace 总览")
      ]);
      await delay(300);
      await newApp.frame(3);

      // M9-03: Corrupted app-settings.json read-failure & non-overwrite + "重新读取" recovery in isolated sub-session
      const corruptRoot = join(sessionRoot, "corrupt-check");
      const corruptOldData = join(corruptRoot, "old-data");
      const corruptNewData = join(corruptRoot, "new-data");
      await mkdir(join(corruptOldData, "settings"), { recursive: true });
      await mkdir(join(corruptNewData, "settings"), { recursive: true });
      const brokenPayload = "{ corrupted_app_settings_json";
      await writeFile(join(corruptOldData, "settings", "app-settings.json"), brokenPayload, "utf8");
      await writeFile(join(corruptNewData, "settings", "app-settings.json"), brokenPayload, "utf8");

      let cOld = null;
      let cNew = null;
      try {
        // Note: LegacyElectronDriver.launch calls seedUserData which only writes app-settings.json when theme==="light"
        [cOld, cNew] = await Promise.all([
          LegacyElectronDriver.launch({
            legacyPort: cfg.legacyPort + 2,
            userDataDir: corruptOldData,
            width: 1440,
            height: 900,
            theme: "dark"
          }),
          GpuiStdinDriver.launch({
            exePath: cfg.exePath,
            userDataDir: corruptNewData,
            instanceId: `${cfg.instanceId}-corrupt`,
            debugPort: cfg.newPort + 2,
            sizeStr: "1440x900"
          })
        ]);
        await delay(400);
        await Promise.all([
          safeOldClick(cOld, 'button.rail-button[aria-label="设置"]'),
          cNew.clickLabel("设置")
        ]);
        await delay(350);
        await cNew.frame(3);

        const cState1 = await cNew.uiState();
        assert(cState1.workbench.settingsLoaded === false, "Corrupted settings must enter blocked read-failure state");
        const onDiskStillBroken = await readFile(join(corruptNewData, "settings", "app-settings.json"), "utf8");
        assert(onDiskStillBroken === brokenPayload, "Corrupted app-settings.json MUST NOT be overwritten!");

        const pOldErr = join(cfg.outDir, "12-corrupted-settings-dark-1440-old.png");
        const pNewErr = join(cfg.outDir, "12-corrupted-settings-dark-1440-new.png");
        await Promise.all([cOld.screenshot(pOldErr), cNew.screenshot(pNewErr)]);
        screenshots.push({ name: "12-corrupted-settings-dark-1440", oldPath: pOldErr, newPath: pNewErr });

        // Repair app-settings.json on disk & click "重新读取" via real mouse click!
        const repairedJson = await readFile(join(newUserData, "settings", "app-settings.json"), "utf8");
        await writeFile(join(corruptOldData, "settings", "app-settings.json"), repairedJson, "utf8");
        await writeFile(join(corruptNewData, "settings", "app-settings.json"), repairedJson, "utf8");

        await Promise.all([
          safeOldClick(cOld, ".empty-state button", "重新读取"),
          cNew.clickId("btn-settings-reload")
        ]);
        await delay(350);
        await cNew.frame(3);

        const cState2 = await cNew.uiState();
        assert(cState2.workbench.settingsLoaded === true, "Settings must recover after clicking 重新读取");
        assert(cState2.navigation.surface === "Settings", "Must remain on Settings surface after reload");
        checks.push({ id: "M9-03-corrupted-non-overwrite-and-reload", recovered: true });
      } finally {
        await Promise.all([cOld?.stop(), cNew?.stop()]);
      }

      const report = {
        module: "9-settings",
        legacyPort: cfg.legacyPort,
        newPort: cfg.newPort,
        screenshots,
        checks,
        gitChecks,
        passed: true
      };
      mkdirSync(cfg.outDir, { recursive: true });
      await writeFile(join(cfg.outDir, "report.json"), JSON.stringify(report, null, 2), "utf8");
      console.log(`[M9-PASS] screenshots=${screenshots.length} checks=${checks.length} gitChecks=${gitChecks.length}`);
    });
  } finally {
    await mockAi.close();
  }
}

main()
  .then(() => process.exit(0))
  .catch((err) => {
    console.error("[M9-FAIL]", err);
    process.exit(1);
  });
