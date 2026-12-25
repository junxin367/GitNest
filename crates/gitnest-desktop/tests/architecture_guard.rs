use std::fs;
use std::path::{Path, PathBuf};

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates dir")
        .parent()
        .expect("repo root")
        .to_path_buf()
}

fn collect_rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_rs_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

fn dependency_section(cargo_toml: &str) -> String {
    let mut in_deps = false;
    let mut out = String::new();
    for line in cargo_toml.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_deps = trimmed == "[dependencies]"
                || trimmed.ends_with(".dependencies]")
                || trimmed.contains("dependencies");
            continue;
        }
        if in_deps && !trimmed.starts_with('#') {
            out.push_str(trimmed);
            out.push('\n');
        }
    }
    out
}

/// 词法级扫描 Rust 函数体行数（跳过字符串、字符字面量、行注释与块注释）
fn find_oversized_functions(source: &str, max_lines: usize) -> Vec<(String, usize, usize)> {
    let bytes = source.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;

    // 先生成一份等长掩码版本：注释与字符串内部替换为空格（保留换行）
    let mut scrubbed = vec![b' '; len];
    let mut in_line_comment = false;
    let mut block_comment_depth = 0usize;
    let mut in_string = false;
    let mut raw_string_hashes: Option<usize> = None;
    let mut in_char = false;

    while i < len {
        let b = bytes[i];
        if b == b'\n' {
            scrubbed[i] = b'\n';
            in_line_comment = false;
            i += 1;
            continue;
        }
        if in_line_comment {
            i += 1;
            continue;
        }
        if block_comment_depth > 0 {
            if b == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
                block_comment_depth += 1;
                i += 2;
            } else if b == b'*' && i + 1 < len && bytes[i + 1] == b'/' {
                block_comment_depth -= 1;
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }
        if let Some(hashes) = raw_string_hashes {
            if b == b'"' {
                let mut matched = 0usize;
                while matched < hashes
                    && i + 1 + matched < len
                    && bytes[i + 1 + matched] == b'#'
                {
                    matched += 1;
                }
                if matched == hashes {
                    raw_string_hashes = None;
                    i += 1 + hashes;
                    continue;
                }
            }
            i += 1;
            continue;
        }
        if in_string {
            if b == b'\\' && i + 1 < len {
                if bytes[i + 1] == b'\n' {
                    scrubbed[i + 1] = b'\n';
                }
                i += 2;
            } else if b == b'"' {
                in_string = false;
                i += 1;
            } else {
                i += 1;
            }
            continue;
        }
        if in_char {
            if b == b'\\' && i + 1 < len {
                i += 2;
            } else if b == b'\'' {
                in_char = false;
                i += 1;
            } else {
                i += 1;
            }
            continue;
        }

        if b == b'/' && i + 1 < len && bytes[i + 1] == b'/' {
            in_line_comment = true;
            i += 2;
            continue;
        }
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            block_comment_depth = 1;
            i += 2;
            continue;
        }
        if b == b'r' || (b == b'b' && i + 1 < len && bytes[i + 1] == b'r') {
            let start = if b == b'b' { i + 2 } else { i + 1 };
            let mut hashes = 0usize;
            while start + hashes < len && bytes[start + hashes] == b'#' {
                hashes += 1;
            }
            if start + hashes < len && bytes[start + hashes] == b'"' {
                raw_string_hashes = Some(hashes);
                i = start + hashes + 1;
                continue;
            }
        }
        if b == b'"' {
            in_string = true;
            i += 1;
            continue;
        }
        if b == b'\'' && i + 2 < len && (bytes[i + 1] == b'\\' || bytes[i + 2] == b'\'') {
            in_char = true;
            i += 1;
            continue;
        }
        scrubbed[i] = b;
        i += 1;
    }

    let clean = String::from_utf8_lossy(&scrubbed);
    let clean_lines: Vec<&str> = clean.lines().collect();
    let mut violations = Vec::new();

    for (idx, text) in clean_lines.iter().enumerate() {
        let trimmed = text.trim_start();
        let Some(name) = extract_fn_name(trimmed) else {
            continue;
        };
        let mut depth = 0isize;
        let mut started = false;
        let mut end = idx;
        for (j, scan_line) in clean_lines.iter().enumerate().skip(idx) {
            for ch in scan_line.chars() {
                if ch == '{' {
                    depth += 1;
                    started = true;
                } else if ch == '}' {
                    depth -= 1;
                }
            }
            if started && depth == 0 {
                end = j;
                break;
            }
            if !started && scan_line.contains(';') && !scan_line.contains('{') {
                end = j;
                break;
            }
        }
        let fn_lines = end - idx + 1;
        if fn_lines >= max_lines {
            violations.push((name, idx + 1, fn_lines));
        }
    }
    violations
}

fn extract_fn_name(trimmed: &str) -> Option<String> {
    let mut rest = trimmed;
    if let Some(after_pub) = rest.strip_prefix("pub ") {
        rest = after_pub.trim_start();
    } else if let Some(after_pub) = rest.strip_prefix("pub(") {
        let close = after_pub.find(')')?;
        rest = after_pub[close + 1..].trim_start();
    }
    for kw in ["default ", "const ", "async ", "unsafe "] {
        if let Some(after) = rest.strip_prefix(kw) {
            rest = after.trim_start();
        }
    }
    let after_fn = rest.strip_prefix("fn ")?;
    let name: String = after_fn
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect();
    (!name.is_empty()).then_some(name)
}

#[test]
fn enforces_hexagonal_crate_dependency_boundaries() {
    let root = repo_root();
    let rules: [(&str, &[&str]); 5] = [
        (
            "gitnest-core",
            &[
                "gitnest-git",
                "gitnest-storage",
                "gitnest-runtime",
                "gitnest-desktop",
                "gpui-kit",
                "gpui-fast",
                "tokio",
                "reqwest",
                "notify",
                "windows-sys",
            ],
        ),
        (
            "gitnest-git",
            &[
                "gitnest-storage",
                "gitnest-runtime",
                "gitnest-desktop",
                "gpui-kit",
                "gpui-fast",
            ],
        ),
        (
            "gitnest-storage",
            &[
                "gitnest-git",
                "gitnest-runtime",
                "gitnest-desktop",
                "gpui-kit",
                "gpui-fast",
            ],
        ),
        ("gitnest-runtime", &["gitnest-desktop", "gpui-kit", "gpui-fast"]),
        ("gitnest-desktop", &["gpui-fast"]),
    ];

    for (crate_name, forbidden) in rules {
        let manifest_path = root.join("crates").join(crate_name).join("Cargo.toml");
        let content = fs::read_to_string(&manifest_path).expect("read crate manifest");
        let deps = dependency_section(&content);
        for bad in forbidden {
            assert!(
                !deps.contains(bad),
                "{crate_name} 违反六边形边界，禁止依赖 {bad}"
            );
        }
    }
}

#[test]
fn forbids_gpui_fast_feature_and_preserves_ts_baseline() {
    let root = repo_root();
    let mut manifests = vec![root.join("Cargo.toml")];
    for name in [
        "gitnest-core",
        "gitnest-git",
        "gitnest-storage",
        "gitnest-runtime",
        "gitnest-desktop",
    ] {
        manifests.push(root.join("crates").join(name).join("Cargo.toml"));
    }
    for manifest in manifests {
        let text = fs::read_to_string(&manifest).expect("read manifest");
        assert!(
            !text.contains("gpui-fast"),
            "禁止在 Windows 构建中启用 gpui-fast: {}",
            manifest.display()
        );
    }

    for baseline in ["package.json", "packages", "apps/desktop", "DESIGN.md"] {
        assert!(
            root.join(baseline).exists(),
            "原 TS 工程基线缺失: {baseline}"
        );
    }

    let mut rs_files = Vec::new();
    collect_rs_files(&root.join("crates"), &mut rs_files);
    for file in rs_files {
        if file
            .file_name()
            .is_some_and(|n| n == "architecture_guard.rs")
        {
            continue;
        }
        let text = fs::read_to_string(&file).expect("read rs");
        assert!(
            !text.contains("mcp-server") && !text.contains("code_analysis"),
            "严禁重新引入已移除的 mcp-server 或 code_analysis: {}",
            file.display()
        );
    }
}

#[test]
fn enforces_all_rust_functions_under_300_lines() {
    let root = repo_root();
    let mut files = Vec::new();
    collect_rs_files(&root.join("crates"), &mut files);
    assert!(!files.is_empty(), "未找到 Rust 源文件");

    let mut failures = Vec::new();
    for file in files {
        let src = fs::read_to_string(&file).expect("read rs file");
        for (fn_name, start_line, line_count) in find_oversized_functions(&src, 300) {
            failures.push(format!(
                "{}:{} `{fn_name}` ({line_count} lines >= 300)",
                file.display(),
                start_line
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "发现超过 300 行上限的函数:\n{}",
        failures.join("\n")
    );
}

#[test]
fn forbids_reentrant_entity_read_in_desktop_ui() {
    let root = repo_root();
    let mut files = Vec::new();
    collect_rs_files(&root.join("crates/gitnest-desktop/src"), &mut files);
    assert!(!files.is_empty(), "未找到 gitnest-desktop 源文件");

    let mut violations = Vec::new();
    for file in files {
        let src = fs::read_to_string(&file).expect("read rs file");
        for (idx, line) in src.lines().enumerate() {
            if line.contains("cx.entity().read(cx)") {
                violations.push(format!("{}:{} {}", file.display(), idx + 1, line.trim()));
            }
        }
    }
    assert!(
        violations.is_empty(),
        "发现会导致 GPUI 运行时 panic 的重入读取 `cx.entity().read(cx)`:\n{}",
        violations.join("\n")
    );
}
