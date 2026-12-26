import { mkdir, readFile, rm, writeFile } from "node:fs/promises";
import { existsSync } from "node:fs";
import { join } from "node:path";
import {
  assert,
  delay,
  pollUntil,
  runGit,
  withParitySession
} from "../dual-parity-harness.mjs";

function parseArgs(argv) {
  const opts = {
    moduleId: 1,
    slug: "1-changes-commit-stash",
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

// 1x1 valid transparent PNG buffer
const TINY_PNG_B64 =
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

async function clickNewRepoTabByIndex(newApp, tabIx, expectedTabName) {
  const st0 = await newApp.uiState();
  if (st0?.navigation?.repoTab === expectedTabName) return;
  const rootBtn = await newApp.find('id:"sidebar-ws-root-collapse"');
  const rb = rootBtn.elements[0].bounds;
  const inspBtn = await newApp.find('id:"ctx-toggle-inspector"');
  const ib = inspBtn.elements[0].bounds;
  const mainLeft = rb.x + rb.width + 16;
  const ys = [ib.y + ib.height + 24, ib.y + ib.height + 32, ib.y + ib.height + 18];
  const xs = tabIx === 0 ? [mainLeft + 38] : [mainLeft + 104, mainLeft + 120, mainLeft + 88];
  for (const ty of ys) {
    for (const tx of xs) {
      await newApp.clickXY(tx, ty);
      await delay(140);
      await newApp.frame(2);
      const st = await newApp.uiState();
      if (st?.navigation?.repoTab === expectedTabName) return;
    }
  }
}

async function openRepoChangesTab(oldApp, newApp, repoName = "alpha-core") {
  // Match exact .repository-row-name === repoName in Legacy so alpha-core never hits alpha-core-wt-hotfix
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

  await oldApp.clickSelector("[role='tab']", "变更");
  await pollUntil(
    "Legacy .diff-workspace mounted",
    async () => oldApp.cdp.evaluate(`Boolean(document.querySelector(".diff-workspace:not(.diff-workspace-skeleton)"))`),
    { timeoutMs: 15_000, intervalMs: 120 }
  );
  await clickNewRepoTabByIndex(newApp, 1, "Changes");
  await delay(300);
  await oldApp.waitUntilIdle();
  await newApp.waitIdle();
  await newApp.frame(3);
}

async function queryLegacyChangesState(oldApp) {
  return oldApp.cdp.evaluate(`(() => {
    const sections = [...document.querySelectorAll(".diff-workspace-file-section")].map((s) => ({
      title: (s.querySelector(".diff-workspace-file-section-label")?.textContent || "").trim(),
      count: (s.querySelector(".diff-workspace-file-section-count")?.textContent || "").trim(),
      stats: (s.querySelector(".diff-workspace-file-section-stats")?.textContent || "").trim()
    }));
    const files = [...document.querySelectorAll(".diff-workspace-file")].map((f) => ({
      key: f.getAttribute("data-diff-file-key") || "",
      label: (f.querySelector("strong")?.textContent || "").trim(),
      status: (f.querySelector(".diff-workspace-file-status")?.textContent || "").trim(),
      match: (f.querySelector(".diff-workspace-file-content-match")?.textContent || "").trim(),
      selected: f.classList.contains("selected")
    }));
    const submitBtn = document.querySelector(".diff-workspace-commit-submit");
    const aiBtn = document.querySelector(".diff-workspace-commit-ai");
    const auxBtn = document.querySelector(".diff-workspace-auxiliary-toggle");
    const textarea = document.querySelector("textarea.diff-workspace-commit-message, .diff-workspace-commit textarea");
    const textareasCount = document.querySelectorAll(".diff-workspace-commit textarea, .diff-workspace-commit input[type='text']").length;
    const dialog = document.querySelector("[role='dialog']");
    return {
      sections,
      files,
      submitText: submitBtn ? (submitBtn.textContent || "").trim() : "",
      submitDisabled: submitBtn ? submitBtn.disabled : true,
      aiPresent: Boolean(aiBtn),
      aiDisabled: aiBtn ? aiBtn.disabled : true,
      aiTitle: aiBtn ? (aiBtn.getAttribute("title") || "") : "",
      auxText: auxBtn ? (auxBtn.textContent || "").trim() : "",
      auxActive: auxBtn ? auxBtn.getAttribute("aria-pressed") === "true" : false,
      commitValue: textarea ? textarea.value : "",
      commitPlaceholder: textarea ? (textarea.getAttribute("placeholder") || "") : "",
      commitInputsCount: textareasCount,
      dialogTitle: dialog ? (dialog.querySelector("h1, h2, h3, [class*='title']")?.textContent || "").trim() : null
    };
  })()`);
}

async function run() {
  const opts = parseArgs(process.argv.slice(2));
  const report = {
    module: "1-changes-commit-stash",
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
      console.log(`[1-changes-commit-stash] captured pair: old-${name}.png & new-${name}.png`);
    };

    // --- 1. 打开 alpha-core -> 变更页，验证分组、单输入框、按钮与已移除新版多余项 (M1-01, M1-02, M1-04, M1-19, M1-20, M1-22, M1-23) ---
    await openRepoChangesTab(oldApp, newApp, "alpha-core");

    const oldInit = await queryLegacyChangesState(oldApp);
    const newStagedHdr = await newApp.find('id:"sec-hdr-Staged"');
    const newUnstagedHdr = await newApp.find('id:"sec-hdr-Unstaged"');
    const newUntrackedHdr = await newApp.find('id:"sec-hdr-Untracked"');
    const newStashToggle = await newApp.find('id:"btn-toggle-stash-browser"');
    const newSubmitBtn = await newApp.find('id:"btn-submit-commit"');
    const newAiBtn = await newApp.find('id:"btn-ai-commit-msg"');
    const newRemovedAmend = await newApp.find('label:"Amend"', { allowError: true });
    const newRemovedExpandHdr = await newApp.find('id:"diff-ctx-toggle"', { allowError: true });
    const newRemovedSearchHdr = await newApp.find('id:"diff-search-toggle"', { allowError: true });

    assert(oldInit.commitInputsCount === 1, `Legacy commit composer must have single textarea, got ${oldInit.commitInputsCount}`);
    assert(oldInit.submitText.includes("提交已暂存变更"), `Legacy submit text expected 提交已暂存变更, got ${oldInit.submitText}`);
    assert(newStagedHdr.ok && newStagedHdr.elements.length >= 1, "New app must show 已暂存 section");
    assert(newUnstagedHdr.ok && newUnstagedHdr.elements.length >= 1, "New app must show 未暂存 section");
    assert(newUntrackedHdr.ok && newUntrackedHdr.elements.length >= 1, "New app must show 未跟踪 section");
    assert(newStashToggle.ok && newStashToggle.elements.length === 1, "New app must show 储藏的变更 toggle bar");
    assert(newSubmitBtn.ok && newSubmitBtn.elements.length === 1, "New app must show submit button");
    assert(newAiBtn.ok && newAiBtn.elements.length === 1, "New app must show AI commit button");
    assert((newRemovedAmend.elements || []).length === 0, "Removed Amend button must not exist");
    assert((newRemovedExpandHdr.elements || []).length === 0, "Removed embedded header 展开全部 button must not exist");
    assert((newRemovedSearchHdr.elements || []).length === 0, "Removed embedded header 搜索 button must not exist");

    report.checks.push({
      id: "01-initial-changes-layout",
      oldSections: oldInit.sections,
      oldSubmitText: oldInit.submitText,
      oldAiTitle: oldInit.aiTitle
    });
    await recordShot("01-changes-overview-dark-1440");

    // --- 2. 变更文件视图菜单（列表 / 树形切换与禁用收起目录 + 已移除多余 3 项验证，M1-03） ---
    await oldApp.clickSelector("button[aria-label='打开变更文件视图菜单']");
    await newApp.clickId("btn-changes-file-view-menu");
    await delay(180);
    await newApp.frame(2);

    const oldViewMenuItems = await oldApp.cdp.evaluate(`
      [...document.querySelectorAll('[role="menu"] [role="menuitem"]')].map((n) => ({
        text: (n.textContent || "").trim(),
        disabled: n.disabled
      }))
    `);
    const newTreeItem = await newApp.find('id:"menu-changes-toggle-tree"');
    const newFoldItem = await newApp.find('id:"menu-changes-toggle-dirs"');
    const newRemovedStageAllMenu = await newApp.find('label:"全部暂存"', { allowError: true });
    assert(oldViewMenuItems.length === 2, `Legacy view menu must have 2 items, got ${JSON.stringify(oldViewMenuItems)}`);
    assert(newTreeItem.ok && newFoldItem.ok, "New view menu must show tree toggle and fold dirs items");
    assert((newRemovedStageAllMenu.elements || []).length === 0, "Removed 全部暂存 item must not appear in view menu");

    await recordShot("02-view-menu-dark-1440");
    await oldApp.clickSelector('[role="menu"] [role="menuitem"]', "以树形式查看");
    await newApp.clickId("menu-changes-toggle-tree");
    await delay(220);
    await newApp.frame(2);
    await recordShot("03-tree-view-dark-1440");

    // 切回列表视图
    await oldApp.clickSelector("button[aria-label='打开变更文件视图菜单']");
    await newApp.clickId("btn-changes-file-view-menu");
    await delay(160);
    await oldApp.clickSelector('[role="menu"] [role="menuitem"]', "以列表形式查看");
    await newApp.clickId("menu-changes-toggle-tree");
    await delay(200);
    await newApp.frame(2);

    // --- 3. 文件/Diff 筛选空结果态（无多余“清除筛选”按钮，M1-05） ---
    await oldApp.clickSelector("input[aria-label='筛选变更文件']");
    await oldApp.insertText("nonexistent-xyz-999");
    const newFilterBox = await newApp.find('placeholder:"筛选文件或 Diff…"', { allowError: true });
    if (newFilterBox.ok && newFilterBox.elements?.length) {
      const b = newFilterBox.elements[0].bounds;
      await newApp.clickXY(b.x + b.width / 2, b.y + b.height / 2);
    } else {
      const sideHdr = await newApp.find('id:"changes-file-navigator-sidebar"');
      const sb = sideHdr.elements[0].bounds;
      await newApp.clickXY(sb.x + 90, sb.y + 46);
    }
    await newApp.type("nonexistent-xyz-999");
    await delay(260);
    await newApp.frame(3);

    const newFilteredSections = await newApp.find('id:"sec-hdr-Staged"', { allowError: true });
    const newFilterState = await newApp.uiState();
    const newExtraClear = await newApp.find('label:"清除筛选"', { allowError: true });
    assert((newFilteredSections.elements || []).length === 0 && newFilterState.workbench.changesFileFilter === "nonexistent-xyz-999", "New app must filter out all section headers on nonexistent query");
    assert((newExtraClear.elements || []).length === 0, "New app must NOT show unrequested 清除筛选 button");
    await recordShot("04-filter-empty-dark-1440");

    // 清除筛选词
    await oldApp.cdp.evaluate(`(() => {
      const btn = document.querySelector(".diff-workspace-file-filter button");
      if (btn) btn.click();
    })()`);
    await newApp.key("ctrl-a");
    await newApp.key("backspace");
    await delay(240);
    await newApp.frame(3);

    // --- 4. Diff 内 Ctrl+F 搜索浮层与复制文件路径 (M1-23, M1-26) ---
    await oldApp.clickSelector(".diff-workspace-file-select", "src/lib.ts");
    await newApp.clickId("chg-row-Staged-src/lib.ts");
    await delay(220);
    await newApp.frame(3);

    await oldApp.pressKey("f", 2, "KeyF", 70);
    await newApp.key("ctrl-f");
    await delay(180);
    await oldApp.insertText("greet");
    await newApp.type("greet");
    await delay(240);
    await newApp.frame(3);

    const newSearchPop = await newApp.find('id:"diff-search-close"');
    const newSearchUi = await newApp.uiState();
    assert(newSearchPop.ok && newSearchPop.elements.length === 1 && newSearchUi.workbench.changesDiffFilter === "greet", "Ctrl+F must open floating diff search popover");
    await recordShot("05-diff-search-dark-1440");

    await oldApp.pressKey("Escape", 0, "Escape", 27);
    await newApp.key("escape");
    await delay(180);
    await newApp.frame(2);

    // --- 5. 已跟踪文件右键菜单 -> 文件历史弹窗 (M1-11, M1-17, M1-18) ---
    await oldApp.clickSelector(".diff-workspace-file", "src/lib.ts", "right");
    await newApp.clickId("chg-row-Staged-src/lib.ts", "right");
    await delay(220);
    await newApp.frame(3);

    const newHistMenu = await newApp.find('label:"文件历史"');
    const newRemovedIgnoreMenu = await newApp.find('label:"添加到忽略列表..."', { allowError: true });
    assert(newHistMenu.ok && newHistMenu.elements.length >= 1, "Tracked file context menu must show 文件历史");
    assert((newRemovedIgnoreMenu.elements || []).length === 0, "Removed 添加到忽略列表... item must not exist");

    await oldApp.clickSelector('[role="menuitem"]', "文件历史");
    await newApp.clickLabel("文件历史");
    await delay(450);
    await oldApp.waitUntilIdle();
    await newApp.waitIdle();
    await newApp.frame(4);

    const newFileHistDlg = await newApp.find('id:"file-history-dialog-body"');
    assert(newFileHistDlg.ok && newFileHistDlg.elements?.length === 1, "File History dialog must open");
    await recordShot("06-file-history-dialog-dark-1440");

    await oldApp.pressKey("Escape", 0, "Escape", 27);
    await newApp.key("escape");
    await delay(220);
    await newApp.frame(3);

    // --- 6. 未跟踪文件右键菜单 -> 预览忽略规则并写入 .gitignore (M1-12..M1-16) ---
    await oldApp.cdp.send("Page.bringToFront");
    await delay(80);
    await oldApp.clickSelector(".diff-workspace-file", "src/untracked-note.md", "right");
    await delay(180);
    await oldApp.clickSelector('[role="menuitem"]', "忽略此文件");
    await delay(180);

    await newApp.clickId("chg-row-Untracked-src/untracked-note.md", "right");
    await delay(220);
    await newApp.frame(3);

    const newIgnFileItem = await newApp.find('label:"忽略此文件"');
    const newIgnDirItem = await newApp.find('label:"忽略所在目录"');
    const newIgnExtItem = await newApp.find('label:"忽略同扩展名文件"');
    assert(newIgnFileItem.ok && newIgnDirItem.ok && newIgnExtItem.ok, "Untracked context menu must show all 3 ignore items");

    await newApp.clickLabel("忽略此文件");
    await delay(350);
    await oldApp.waitUntilIdle();
    await newApp.waitIdle();
    await newApp.frame(3);
    await recordShot("07-ignore-preview-dialog-dark-1440");

    await oldApp.clickSelector('[role="dialog"] button', "写入 .gitignore");
    await newApp.clickId("ign-confirm");
    await delay(450);
    await oldApp.waitUntilIdle();
    await newApp.waitIdle();
    await newApp.frame(3);

    const oldGitignore = await readFile(join(oldFixture.alphaDir, ".gitignore"), "utf8");
    const newGitignore = await readFile(join(newFixture.alphaDir, ".gitignore"), "utf8");
    assert(oldGitignore.includes("/src/untracked-note.md"), `Old .gitignore missing rule: ${oldGitignore}`);
    assert(newGitignore.includes("/src/untracked-note.md"), `New .gitignore missing rule: ${newGitignore}`);
    report.checks.push({ id: "06-ignore-rule-written", rule: "/src/untracked-note.md" });

    // --- 7. 图片媒体预览 (M1-27) 与未跟踪文件永久删除确认弹窗 (M1-08, M1-09) ---
    await mkdir(join(oldFixture.alphaDir, "assets"), { recursive: true });
    await mkdir(join(newFixture.alphaDir, "assets"), { recursive: true });
    const pngBytes = Buffer.from(TINY_PNG_B64, "base64");
    const oldPngPath = join(oldFixture.alphaDir, "assets", "logo.png");
    const newPngPath = join(newFixture.alphaDir, "assets", "logo.png");
    await writeFile(oldPngPath, pngBytes);
    await writeFile(newPngPath, pngBytes);

    // 点击侧栏扫描/刷新并等待文件系统监听同步双端新未跟踪图片
    await oldApp.clickSelector("button[title*='刷新'], button[aria-label*='刷新']").catch(() => {});
    await newApp.clickId("sidebar-footer-rescan");
    await delay(600);
    await oldApp.waitUntilIdle();
    await newApp.waitIdle();
    await newApp.frame(3);

    await pollUntil("new app detects assets/logo.png", async () => {
      const r = await newApp.find('id:"chg-row-Untracked-assets/logo.png"', { allowError: true });
      return Boolean(r.ok && r.elements?.length);
    }, { timeoutMs: 12_000, intervalMs: 250 });

    await oldApp.clickSelector(".diff-workspace-file-select", "assets/logo.png");
    await newApp.clickId("chg-row-Untracked-assets/logo.png");
    await delay(300);
    await oldApp.waitUntilIdle();
    await newApp.waitIdle();
    await newApp.frame(3);

    const newMediaCard = await newApp.find('id:"diff-media-image-preview"');
    assert(newMediaCard.ok && newMediaCard.elements.length === 1, "Image change must render media preview card");
    await recordShot("08-media-preview-dark-1440");

    // 点击未跟踪文件“放弃更改”触发永久删除警告弹窗并确认删除
    await oldApp.clickSelector("button[aria-label='放弃更改 assets/logo.png']");
    await newApp.clickId("chg-discard-Untracked-assets/logo.png");
    await delay(250);
    await newApp.frame(3);
    await recordShot("09-discard-untracked-dialog-dark-1440");

    await oldApp.clickSelector('[role="dialog"] button, [role="alertdialog"] button', "永久删除并放弃");
    await newApp.clickId("discard-confirm");
    await delay(450);
    await oldApp.waitUntilIdle();
    await newApp.waitIdle();
    assert(!existsSync(oldPngPath) && !existsSync(newPngPath), "Discarded untracked PNG must be permanently deleted in both repos");
    report.checks.push({ id: "07-untracked-discard-deleted", deleted: true });

    // --- 8. 整组取消暂存 -> “提交全部变更”自动暂存提交 + 按仓草稿隔离 (M1-06, M1-07, M1-19, M1-20, M1-21, M1-31) ---
    await oldApp.clickSelector("button[aria-label*='取消暂存已暂存']");
    await newApp.clickId("sec-stage-toggle-Staged");
    await delay(400);
    await oldApp.waitUntilIdle();
    await newApp.waitIdle();
    await newApp.frame(3);

    const oldUnstagedState = await queryLegacyChangesState(oldApp);
    const newCommitAllLabel = await newApp.find('label:"提交全部变更"');
    assert(oldUnstagedState.submitText.includes("提交全部变更"), `Legacy submit expected 提交全部变更, got ${oldUnstagedState.submitText}`);
    assert(newCommitAllLabel.ok && newCommitAllLabel.elements.length >= 1, "New submit button must read 提交全部变更 when staged == 0");

    // 在单多行输入框输入提交说明
    await oldApp.clickSelector("textarea.diff-workspace-commit-message, .diff-workspace-commit textarea");
    await oldApp.insertText("feat: auto stage all changes from composer");
    const newComposer = await newApp.find('id:"changes-commit-composer"');
    const cb = newComposer.elements[0].bounds;
    await newApp.clickXY(cb.x + cb.width / 2, cb.y + Math.round(cb.height * 0.48));
    await newApp.type("feat: auto stage all changes from composer");
    await delay(220);
    await newApp.frame(2);

    // 切换到 beta-ui 验证草稿隔离与干净空态，再切回 alpha-core 恢复草稿
    await openRepoChangesTab(oldApp, newApp, "beta-ui");
    const newBetaUiState = await newApp.uiState();
    assert(newBetaUiState.workbench.commitSubject === "", `beta-ui commit draft must be empty, got ${newBetaUiState.workbench.commitSubject}`);
    const newBetaStagedHdr = await newApp.find('id:"sec-hdr-Staged"', { allowError: true });
    assert(newBetaUiState.currentRepo?.totalChanges === 0 && (newBetaStagedHdr.elements || []).length === 0, "Clean repo beta-ui must have 0 changes and render 工作区干净 empty state");

    await openRepoChangesTab(oldApp, newApp, "alpha-core");
    const newAlphaDraft = await newApp.uiState();
    assert(
      newAlphaDraft.workbench.commitSubject === "feat: auto stage all changes from composer",
      `alpha-core commit draft must restore after repo switch, got "${newAlphaDraft.workbench.commitSubject}"`
    );

    // 点击“提交全部变更”并核对 git 仓库真实提交历史与干净工作树
    await oldApp.clickSelector("button.diff-workspace-commit-submit");
    await newApp.clickId("btn-submit-commit");
    await delay(600);
    await oldApp.waitUntilIdle();
    await newApp.waitIdle();
    await newApp.frame(3);

    const oldHeadMsg = runGit(oldFixture.alphaDir, ["log", "-1", "--pretty=%s"]);
    const newHeadMsg = runGit(newFixture.alphaDir, ["log", "-1", "--pretty=%s"]);
    const oldPorcelain = runGit(oldFixture.alphaDir, ["status", "--porcelain"]);
    const newPorcelain = runGit(newFixture.alphaDir, ["status", "--porcelain"]);
    assert(oldHeadMsg === "feat: auto stage all changes from composer", `Old HEAD commit mismatch: ${oldHeadMsg}`);
    assert(newHeadMsg === "feat: auto stage all changes from composer", `New HEAD commit mismatch: ${newHeadMsg}`);
    assert(oldPorcelain === "" && newPorcelain === "", `Working trees must be clean after 提交全部变更 (old="${oldPorcelain}", new="${newPorcelain}")`);
    report.checks.push({ id: "08-commit-all-auto-stage", headSubject: newHeadMsg, clean: true });
    await recordShot("10-clean-after-commit-dark-1440");

    // --- 9. 储藏双栏浏览器 + 右键恢复储藏 + 深浅色 × 1440/1060 采样 (M1-28..M1-30) ---
    await oldApp.clickSelector("button.diff-workspace-auxiliary-toggle");
    await newApp.clickId("btn-toggle-stash-browser");
    await delay(400);
    await oldApp.waitUntilIdle();
    await newApp.waitIdle();
    await newApp.frame(3);

    const newStashBrowser = await newApp.find('id:"repository-stash-browser"');
    const newStashRow = await newApp.find('id:"stash-row-stash@{0}"');
    assert(newStashBrowser.ok && newStashRow.ok, "Dual-pane Stash Browser must render stash@{0}");
    await recordShot("11-stash-browser-dark-1440");

    await oldApp.cdp.send("Page.bringToFront");
    await delay(80);
    await oldApp.clickSelector(".repository-stash-item", "stash@{0}", "right");
    await delay(180);
    await oldApp.clickSelector('[role="menuitem"]', "恢复");
    await delay(180);

    await newApp.clickId("stash-row-stash@{0}", "right");
    await delay(200);
    await newApp.frame(2);
    await newApp.clickLabel("恢复");
    await delay(240);
    await newApp.frame(2);
    await recordShot("12-stash-apply-dialog-dark-1440");

    await oldApp.clickSelector('[role="dialog"] button, [role="alertdialog"] button', "确认恢复");
    await newApp.clickId("stash-act-confirm");
    await delay(500);
    await oldApp.waitUntilIdle();
    await newApp.waitIdle();

    const oldAfterApply = runGit(oldFixture.alphaDir, ["status", "--porcelain"]);
    const newAfterApply = runGit(newFixture.alphaDir, ["status", "--porcelain"]);
    assert(oldAfterApply.includes("stash-draft.ts") && newAfterApply.includes("stash-draft.ts"), `stash@{0} apply must restore stash-draft.ts (old=${oldAfterApply}, new=${newAfterApply})`);
    report.checks.push({ id: "09-stash-apply-verified", restoredFile: "src/stash-draft.ts" });

    // 关闭储藏辅助面板切回变更文件视图，并在浅色主题 + 1060x900 窄窗口下采样
    await oldApp.clickSelector("button.diff-workspace-auxiliary-toggle");
    await newApp.clickId("btn-toggle-stash-browser");
    await delay(300);
    await oldApp.waitUntilIdle();
    await newApp.waitIdle();
    await newApp.frame(3);
    await oldApp.clickSelector(".diff-workspace-file-select", "stash-draft.ts");
    await newApp.clickId("chg-row-Untracked-src/stash-draft.ts");
    await delay(250);
    await newApp.frame(3);

    await oldApp.clickSelector(".activity-rail button[aria-label*='主题'], .activity-rail button[title*='主题'], .activity-rail button[aria-label*='浅色']").catch(async () => {
      await oldApp.clickSelector(".titlebar-menu button", "视图");
      await delay(140);
      await oldApp.clickSelector('[role="menuitem"]', "浅色");
    });
    await newApp.clickId("rail-toggle-theme");
    await delay(260);
    await newApp.frame(3);
    await recordShot("13-changes-light-1440");

    await oldApp.setViewportSize(1060, 900);
    await newApp.resize(1060, 900);
    await delay(260);
    await newApp.frame(3);
    await recordShot("14-changes-light-1060");

    await oldApp.clickSelector(".activity-rail button[aria-label*='主题'], .activity-rail button[title*='主题'], .activity-rail button[aria-label*='深色']").catch(async () => {
      await oldApp.clickSelector(".titlebar-menu button", "视图");
      await delay(140);
      await oldApp.clickSelector('[role="menuitem"]', "深色");
    });
    await newApp.clickId("rail-toggle-theme");
    await delay(260);
    await newApp.frame(3);
    await recordShot("15-changes-dark-1060");

    await writeFile(
      join(cfg.outDir, "1-changes-commit-stash-report.json"),
      JSON.stringify(report, null, 2),
      "utf8"
    );
    console.log(`[1-changes-commit-stash] ALL CHECKS PASSED (${report.checks.length} checks, ${report.screenshots.length} screenshot pairs)`);
  });
}

run()
  .then(() => process.exit(0))
  .catch((err) => {
    console.error("[1-changes-commit-stash] FAILED:", err);
    process.exit(1);
  });
