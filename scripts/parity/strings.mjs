import { readdir, readFile, mkdir, writeFile } from "node:fs/promises";
import { join, relative, resolve, dirname } from "node:path";
import { fileURLToPath } from "node:url";

const scriptDir = dirname(fileURLToPath(import.meta.url));
const projectRoot = resolve(scriptDir, "..", "..");

const CJK_RE = /[\u4e00-\u9fff]/;

async function collectFiles(dir, matcher, out = []) {
  let entries = [];
  try {
    entries = await readdir(dir, { withFileTypes: true });
  } catch {
    return out;
  }
  for (const entry of entries) {
    if (entry.name === "node_modules" || entry.name === "out" || entry.name === "dist" || entry.name === "target") {
      continue;
    }
    const full = join(dir, entry.name);
    if (entry.isDirectory()) {
      await collectFiles(full, matcher, out);
    } else if (entry.isFile() && matcher(entry.name, full)) {
      out.push(full);
    }
  }
  return out;
}

function normalizeText(raw) {
  return raw
    .replace(/\$\{[^}]*\}/g, "{}")
    .replace(/\{[a-zA-Z0-9_.:?]+\}/g, "{}")
    .replace(/\s+/g, " ")
    .trim();
}

function extractTsStrings(source) {
  const results = new Set();
  // Strip line & block comments conservatively outside strings, and collect string literals & JSX text
  let i = 0;
  const n = source.length;
  while (i < n) {
    const ch = source[i];
    const next = source[i + 1];
    if (ch === "/" && next === "/") {
      i += 2;
      while (i < n && source[i] !== "\n") i++;
      continue;
    }
    if (ch === "/" && next === "*") {
      i += 2;
      while (i < n && !(source[i] === "*" && source[i + 1] === "/")) i++;
      i += 2;
      continue;
    }
    if (ch === '"' || ch === "'" || ch === "`") {
      const quote = ch;
      i++;
      let buf = "";
      while (i < n && source[i] !== quote) {
        if (source[i] === "\\") {
          const esc = source[i + 1];
          if (esc === "n" || esc === "r" || esc === "t") buf += " ";
          else if (esc !== undefined) buf += esc;
          i += 2;
          continue;
        }
        if (quote === "`" && source[i] === "$" && source[i + 1] === "{") {
          let depth = 1;
          i += 2;
          buf += "{}";
          while (i < n && depth > 0) {
            if (source[i] === "{") depth++;
            else if (source[i] === "}") depth--;
            i++;
          }
          continue;
        }
        buf += source[i];
        i++;
      }
      i++;
      const norm = normalizeText(buf);
      if (CJK_RE.test(norm)) results.add(norm);
      continue;
    }
    if (ch === ">") {
      let j = i + 1;
      let buf = "";
      while (j < n && source[j] !== "<" && source[j] !== "{" && source[j] !== "}") {
        buf += source[j];
        j++;
      }
      if (j > i + 1 && (source[j] === "<" || source[j] === "{")) {
        const norm = normalizeText(buf);
        if (CJK_RE.test(norm) && !norm.includes("=>") && !norm.startsWith("//")) {
          results.add(norm);
        }
      }
    }
    i++;
  }
  return [...results];
}

function stripRustCfgTest(source) {
  const marker = "#[cfg(test)]";
  const idx = source.indexOf(marker);
  if (idx === -1) return source;
  return source.slice(0, idx);
}

function extractRustStrings(rawSource) {
  const source = stripRustCfgTest(rawSource);
  const results = new Set();
  let i = 0;
  const n = source.length;
  while (i < n) {
    const ch = source[i];
    const next = source[i + 1];
    if (ch === "/" && next === "/") {
      i += 2;
      while (i < n && source[i] !== "\n") i++;
      continue;
    }
    if (ch === "/" && next === "*") {
      let depth = 1;
      i += 2;
      while (i < n && depth > 0) {
        if (source[i] === "/" && source[i + 1] === "*") {
          depth++;
          i += 2;
        } else if (source[i] === "*" && source[i + 1] === "/") {
          depth--;
          i += 2;
        } else {
          i++;
        }
      }
      continue;
    }
    if (ch === "r" && (next === '"' || next === "#")) {
      let hashes = 0;
      let k = i + 1;
      while (k < n && source[k] === "#") {
        hashes++;
        k++;
      }
      if (source[k] === '"') {
        k++;
        let buf = "";
        const closer = '"' + "#".repeat(hashes);
        while (k < n && !source.startsWith(closer, k)) {
          buf += source[k];
          k++;
        }
        i = k + closer.length;
        const norm = normalizeText(buf);
        if (CJK_RE.test(norm)) results.add(norm);
        continue;
      }
    }
    if (ch === '"') {
      i++;
      let buf = "";
      while (i < n && source[i] !== '"') {
        if (source[i] === "\\") {
          const esc = source[i + 1];
          if (esc === "n" || esc === "r" || esc === "t") buf += " ";
          else if (esc !== undefined) buf += esc;
          i += 2;
          continue;
        }
        buf += source[i];
        i++;
      }
      i++;
      const norm = normalizeText(buf);
      if (CJK_RE.test(norm)) results.add(norm);
      continue;
    }
    i++;
  }
  return [...results];
}

const legacyFiles = [
  ...(await collectFiles(join(projectRoot, "apps", "desktop", "src"), (name) =>
    (name.endsWith(".ts") || name.endsWith(".tsx")) && !name.includes(".test.") && !name.endsWith(".d.ts")
  )),
  ...(await collectFiles(join(projectRoot, "packages"), (name) =>
    (name.endsWith(".ts") || name.endsWith(".tsx")) && !name.includes(".test.") && !name.endsWith(".d.ts")
  ))
].sort();

const rustFiles = (
  await collectFiles(join(projectRoot, "crates"), (name, full) =>
    name.endsWith(".rs") && !full.includes("\\tests\\") && !full.includes("/tests/") && name !== "debug_bridge.rs"
  )
).sort();

const legacyByFile = new Map();
const legacyAll = new Set();
for (const file of legacyFiles) {
  const rel = relative(projectRoot, file).replace(/\\/g, "/");
  const strs = extractTsStrings(await readFile(file, "utf8"));
  if (strs.length > 0) {
    legacyByFile.set(rel, strs);
    for (const s of strs) legacyAll.add(s);
  }
}

const rustByFile = new Map();
const rustAll = new Set();
for (const file of rustFiles) {
  const rel = relative(projectRoot, file).replace(/\\/g, "/");
  const strs = extractRustStrings(await readFile(file, "utf8"));
  if (strs.length > 0) {
    rustByFile.set(rel, strs);
    for (const s of strs) rustAll.add(s);
  }
}

// Substring-aware OR exact match? Notice prompt says:
// "旧版有、新版没有的中文文案（2026-12-24 为 984 条）；新版有、旧版没有的中文文案（同日为 448 条）。提取规则不同，数值会有出入，以脚本首次运行的结果为准。"
// Let's compare exact normalized string membership across unique strings, organized by file!
const missingInNewByFile = {};
const missingInNewUnique = new Set();
for (const [rel, strs] of legacyByFile.entries()) {
  const missing = strs.filter((s) => !rustAll.has(s));
  if (missing.length > 0) {
    missingInNewByFile[rel] = missing;
    for (const s of missing) missingInNewUnique.add(s);
  }
}

const extraInNewByFile = {};
const extraInNewUnique = new Set();
for (const [rel, strs] of rustByFile.entries()) {
  const extra = strs.filter((s) => !legacyAll.has(s));
  if (extra.length > 0) {
    extraInNewByFile[rel] = extra;
    for (const s of extra) extraInNewUnique.add(s);
  }
}

const outDir = join(projectRoot, "temp", "parity", "strings");
await mkdir(outDir, { recursive: true });

const report = {
  generatedAt: new Date().toISOString(),
  summary: {
    legacyTotalUnique: legacyAll.size,
    newTotalUnique: rustAll.size,
    legacyOnlyUniqueCount: missingInNewUnique.size,
    newOnlyUniqueCount: extraInNewUnique.size
  },
  legacyOnlyByFile: missingInNewByFile,
  newOnlyByFile: extraInNewByFile
};

await writeFile(join(outDir, "strings-report.json"), JSON.stringify(report, null, 2), "utf8");

let legacyOnlyMd = `# 旧版有、新版没有的中文文案（共 ${missingInNewUnique.size} 条唯一文案）\n\n`;
for (const [rel, list] of Object.entries(missingInNewByFile)) {
  legacyOnlyMd += `## ${rel} (${list.length})\n`;
  for (const item of list) {
    legacyOnlyMd += `- ${JSON.stringify(item)}\n`;
  }
  legacyOnlyMd += "\n";
}
await writeFile(join(outDir, "legacy-only.md"), legacyOnlyMd, "utf8");

let newOnlyMd = `# 新版有、旧版没有的中文文案（共 ${extraInNewUnique.size} 条唯一文案）\n\n`;
for (const [rel, list] of Object.entries(extraInNewByFile)) {
  newOnlyMd += `## ${rel} (${list.length})\n`;
  for (const item of list) {
    newOnlyMd += `- ${JSON.stringify(item)}\n`;
  }
  newOnlyMd += "\n";
}
await writeFile(join(outDir, "new-only.md"), newOnlyMd, "utf8");

const mode = process.argv[2] || "summary";
const filter = process.argv[3] || "";

if (mode === "legacy-only") {
  for (const [rel, list] of Object.entries(missingInNewByFile)) {
    if (filter && !rel.includes(filter)) continue;
    console.log(`## ${rel} (${list.length})`);
    for (const item of list) console.log(`  - ${JSON.stringify(item)}`);
  }
} else if (mode === "new-only") {
  for (const [rel, list] of Object.entries(extraInNewByFile)) {
    if (filter && !rel.includes(filter)) continue;
    console.log(`## ${rel} (${list.length})`);
    for (const item of list) console.log(`  - ${JSON.stringify(item)}`);
  }
} else {
  console.log(JSON.stringify({
    ...report.summary,
    reportJson: "temp/parity/strings/strings-report.json",
    legacyOnlyMd: "temp/parity/strings/legacy-only.md",
    newOnlyMd: "temp/parity/strings/new-only.md"
  }, null, 2));
}
