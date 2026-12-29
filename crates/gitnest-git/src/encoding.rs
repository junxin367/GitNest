/// 无损多编码文本解码层（零额外 Crate 依赖，严格兼容 `--locked`）：
/// 1. 纯 UTF-8 走 `String::from_utf8` 零拷贝快路径；
/// 2. 识别 UTF-16LE (`FF FE`) / UTF-16BE (`FE FF`) BOM，避免含 `0x00` 字节的 Windows 宽字符源码被误判为二进制；
/// 3. 针对混有 UTF-8 Git 头部（`-c core.quotepath=false`）与 GBK/GB18030 存量源码或提交说明的字节流，按行执行 UTF-8 优先、Windows 原生 `CP_GB18030 (54936)` 无损回退解码。

#[cfg(windows)]
const CP_ACP: u32 = 0;
#[cfg(windows)]
const CP_GB18030: u32 = 54936;
#[cfg(windows)]
const MB_ERR_INVALID_CHARS: u32 = 0x0000_0008;

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn MultiByteToWideChar(
        code_page: u32,
        dw_flags: u32,
        lp_multi_byte_str: *const u8,
        cb_multi_byte: i32,
        lp_wide_char_str: *mut u16,
        cch_wide_char: i32,
    ) -> i32;
}

/// 判断原始文件字节是否为二进制文件（UTF-16LE/BE 带 BOM 文本文件不视为二进制）
pub fn is_probably_binary_bytes(bytes: &[u8]) -> bool {
    if has_utf16_bom(bytes) {
        return false;
    }
    bytes.iter().take(8192).any(|&b| b == 0)
}

pub fn has_utf16_bom(bytes: &[u8]) -> bool {
    matches!(bytes, [0xFF, 0xFE, ..] | [0xFE, 0xFF, ..])
        && !matches!(bytes, [0xFF, 0xFE, 0x00, 0x00, ..])
}

/// 解码工作区原始文件字节（支持 UTF-8 / UTF-8 BOM / UTF-16LE BOM / UTF-16BE BOM / GBK / GB18030）
pub fn decode_raw_file_bytes_lossless(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        return String::new();
    }
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF])
        && let Ok(s) = std::str::from_utf8(rest)
    {
        return s.to_string();
    }
    if let Ok(s) = std::str::from_utf8(bytes) {
        return s.to_string();
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE])
        && !rest.starts_with(&[0x00, 0x00])
    {
        return decode_utf16_pairs(rest, true);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        return decode_utf16_pairs(rest, false);
    }
    decode_mixed_lines_fallback(bytes)
}

/// 解码 Git 子进程 `stdout` / `stderr` 字节流（纯 UTF-8 零拷贝移动；混合编码按行无损回退）
pub fn decode_git_stream_lossless(bytes: Vec<u8>) -> String {
    match String::from_utf8(bytes) {
        Ok(s) => s,
        Err(err) => {
            let raw = err.into_bytes();
            decode_raw_file_bytes_lossless(&raw)
        }
    }
}

/// 解码借用的 Git 字节切片（用于 `-z` 分段字段、提交记录与 stderr）
pub fn decode_git_slice_lossless(bytes: &[u8]) -> String {
    if let Ok(s) = std::str::from_utf8(bytes) {
        return s.to_string();
    }
    decode_raw_file_bytes_lossless(bytes)
}

fn decode_utf16_pairs(bytes: &[u8], little_endian: bool) -> String {
    let mut units = Vec::with_capacity((bytes.len() + 1) / 2);
    let mut chunks = bytes.chunks_exact(2);
    for pair in &mut chunks {
        let code = if little_endian {
            u16::from_le_bytes([pair[0], pair[1]])
        } else {
            u16::from_be_bytes([pair[0], pair[1]])
        };
        units.push(code);
    }
    if !chunks.remainder().is_empty() {
        units.push(std::char::REPLACEMENT_CHARACTER as u16);
    }
    String::from_utf16_lossy(&units)
}

fn decode_mixed_lines_fallback(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    for line in bytes.split_inclusive(|&b| b == b'\n') {
        if let Ok(valid_utf8) = std::str::from_utf8(line) {
            out.push_str(valid_utf8);
        } else if let Some(decoded) = try_decode_legacy_codepage(line) {
            out.push_str(&decoded);
        } else {
            out.push_str(&String::from_utf8_lossy(line));
        }
    }
    out
}

#[cfg(windows)]
fn try_decode_legacy_codepage(bytes: &[u8]) -> Option<String> {
    try_win32_mb_to_utf8(bytes, CP_GB18030, MB_ERR_INVALID_CHARS)
        .or_else(|| try_win32_mb_to_utf8(bytes, CP_ACP, MB_ERR_INVALID_CHARS))
        .or_else(|| try_win32_mb_to_utf8(bytes, CP_GB18030, 0))
}

#[cfg(not(windows))]
fn try_decode_legacy_codepage(_bytes: &[u8]) -> Option<String> {
    None
}

#[cfg(windows)]
fn try_win32_mb_to_utf8(bytes: &[u8], code_page: u32, flags: u32) -> Option<String> {
    if bytes.is_empty() {
        return Some(String::new());
    }
    let len_i32 = i32::try_from(bytes.len()).ok()?;
    // SAFETY: `bytes` 指向有效只读内存，首次调用 `cch_wide_char = 0` 仅探测所需 UTF-16 单元长度。
    let needed = unsafe {
        MultiByteToWideChar(
            code_page,
            flags,
            bytes.as_ptr(),
            len_i32,
            std::ptr::null_mut(),
            0,
        )
    };
    if needed <= 0 {
        return None;
    }
    let mut wide = vec![0u16; needed as usize];
    // SAFETY: `wide` 容量等于 `needed`，写入边界受 Win32 API 严格保护。
    let written = unsafe {
        MultiByteToWideChar(
            code_page,
            flags,
            bytes.as_ptr(),
            len_i32,
            wide.as_mut_ptr(),
            needed,
        )
    };
    if written <= 0 {
        return None;
    }
    wide.truncate(written as usize);
    String::from_utf16(&wide).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf16_bom_files_are_not_classified_as_binary_and_decode_losslessly() {
        // UTF-16LE BOM + "中文=1\n"
        let text = "中文=1\n";
        let mut le_bytes = vec![0xFF, 0xFE];
        for u in text.encode_utf16() {
            le_bytes.extend_from_slice(&u.to_le_bytes());
        }
        assert!(!is_probably_binary_bytes(&le_bytes));
        assert_eq!(decode_raw_file_bytes_lossless(&le_bytes), text);

        // UTF-16BE BOM + "配置OK"
        let be_text = "配置OK";
        let mut be_bytes = vec![0xFE, 0xFF];
        for u in be_text.encode_utf16() {
            be_bytes.extend_from_slice(&u.to_be_bytes());
        }
        assert!(!is_probably_binary_bytes(&be_bytes));
        assert_eq!(decode_raw_file_bytes_lossless(&be_bytes), be_text);

        // Real binary NUL header (e.g. PNG/ELF/object) remains binary
        assert!(is_probably_binary_bytes(&[
            0x89, b'P', b'N', b'G', 0x00, 0x0A
        ]));
    }

    #[cfg(windows)]
    #[test]
    fn mixed_utf8_git_headers_and_gbk_content_lines_decode_losslessly() {
        let mut stream = Vec::new();
        stream.extend_from_slice(
            "diff --git a/核心模块/Order.java b/核心模块/Order.java\n".as_bytes(),
        );
        stream.extend_from_slice(b"@@ -1,1 +1,2 @@\n");
        // "+// 中文注释\n" where "中文注释" is encoded in GBK: D6 D0 CE C4 D7 A2 CA CD
        stream.extend_from_slice(b"+// ");
        stream.extend_from_slice(&[0xD6, 0xD0, 0xCE, 0xC4, 0xD7, 0xA2, 0xCA, 0xCD]);
        stream.push(b'\n');

        let decoded = decode_git_stream_lossless(stream);
        assert!(decoded.contains("diff --git a/核心模块/Order.java b/核心模块/Order.java"));
        assert!(decoded.contains("+// 中文注释\n"));
    }
}
