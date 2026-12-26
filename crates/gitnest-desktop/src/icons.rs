#![allow(dead_code)]

use gpui_kit::component::Icon;

// 严格 1:1 对齐旧版 `apps/desktop/src/renderer/src/shared/ui/Icon.tsx` 全部 SVG 路径
// (.icon { stroke: currentColor; stroke-width: 1.8; stroke-linecap: round; stroke-linejoin: round; })

const SVG_ACTIVITY: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M4 19V9"/><path d="M10 19V5"/><path d="M16 19v-7"/><path d="M22 19V3"/></svg>"#;

const SVG_BRANCH: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><circle cx="6" cy="5" r="2"/><circle cx="18" cy="6" r="2"/><circle cx="6" cy="19" r="2"/><path d="M6 7v10"/><path d="M8 7c6 0 4 5 8 5h2"/></svg>"#;

const SVG_COMMIT: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="4"/><path d="M2 12h6"/><path d="M16 12h6"/></svg>"#;

const SVG_CHECK: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="m5 12 4 4L19 6"/></svg>"#;

const SVG_CHEVRON: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="m8 10 4 4 4-4"/></svg>"#;

const SVG_CLOSE: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="m6 6 12 12"/><path d="M18 6 6 18"/></svg>"#;

const SVG_COLLAPSE: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="m9 18 6-6-6-6"/></svg>"#;

const SVG_COPY: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect height="13" rx="2" width="11" x="8" y="8"/><path d="M16 8V6a2 2 0 0 0-2-2H6a2 2 0 0 0-2 2v8a2 2 0 0 0 2 2h2"/></svg>"#;

const SVG_DIFF: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M6 3v12"/><circle cx="6" cy="18" r="3"/><path d="M18 21V9"/><circle cx="18" cy="6" r="3"/><path d="M6 8h7a5 5 0 0 1 5 5"/></svg>"#;

const SVG_ARROW_DOWN: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M12 4v16"/><path d="m6 14 6 6 6-6"/></svg>"#;

const SVG_ARROW_UP: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M12 20V4"/><path d="m6 10 6-6 6 6"/></svg>"#;

const SVG_DOWNLOAD: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M12 3v12"/><path d="m7 10 5 5 5-5"/><path d="M5 21h14"/></svg>"#;

const SVG_EYE: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M2 12s3.5-6 10-6 10 6 10 6-3.5 6-10 6S2 12 2 12z"/><circle cx="12" cy="12" r="2.5"/></svg>"#;

const SVG_EXTERNAL: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M14 5h5v5"/><path d="m19 5-8 8"/><path d="M19 14v4a1 1 0 0 1-1 1H6a1 1 0 0 1-1-1V6a1 1 0 0 1 1-1h4"/></svg>"#;

const SVG_FILES: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M6 3h8l4 4v14H6z"/><path d="M14 3v5h5"/><path d="M9 13h6"/><path d="M9 17h4"/></svg>"#;

const SVG_FILE_CODE: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M6 2h8l4 4v16H6z"/><path d="M14 2v5h5"/><path d="m10 11-2 2 2 2"/><path d="m14 11 2 2-2 2"/></svg>"#;

const SVG_FILTER: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M4 5h16l-6 7v6l-4 2v-8z"/></svg>"#;

const SVG_FOLDER: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M3 6.5A2.5 2.5 0 0 1 5.5 4H9l2 2h7.5A2.5 2.5 0 0 1 21 8.5v8A2.5 2.5 0 0 1 18.5 19h-13A2.5 2.5 0 0 1 3 16.5z"/></svg>"#;

const SVG_GRID: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect height="7" rx="1.5" width="7" x="3" y="3"/><rect height="7" rx="1.5" width="7" x="14" y="3"/><rect height="7" rx="1.5" width="7" x="3" y="14"/><rect height="7" rx="1.5" width="7" x="14" y="14"/></svg>"#;

const SVG_GRAPH: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><circle cx="5" cy="6" r="2"/><circle cx="19" cy="5" r="2"/><circle cx="8" cy="19" r="2"/><circle cx="19" cy="18" r="2"/><path d="m7 6 10-1M6 8l2 9M10 18l7-1M18 7v9M7 7l10 9"/></svg>"#;

const SVG_HISTORY: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M3 12a9 9 0 1 0 3-6.7L3 8"/><path d="M3 3v5h5"/><path d="M12 7v5l4 2"/></svg>"#;

const SVG_LAYERS: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="m12 2 9 5-9 5-9-5z"/><path d="m3 12 9 5 9-5"/><path d="m3 17 9 5 9-5"/></svg>"#;

const SVG_MAXIMIZE: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect height="12" rx="1" width="12" x="6" y="6"/></svg>"#;

const SVG_RESTORE: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect height="10" rx="1" width="10" x="5" y="9"/><path d="M9 9V6a1 1 0 0 1 1-1h8a1 1 0 0 1 1 1v8a1 1 0 0 1-1 1h-3"/></svg>"#;

const SVG_MINIMIZE: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M6 12h12"/></svg>"#;

const SVG_MORE_HORIZONTAL: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><circle cx="5" cy="12" r="1"/><circle cx="12" cy="12" r="1"/><circle cx="19" cy="12" r="1"/></svg>"#;

const SVG_MOON: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M20 15.5A8 8 0 0 1 8.5 4 8 8 0 1 0 20 15.5Z"/></svg>"#;

const SVG_OPERATIONS: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M4 7h10"/><path d="M4 12h16"/><path d="M4 17h8"/><circle cx="18" cy="7" r="2"/><circle cx="14" cy="17" r="2"/></svg>"#;

const SVG_PANEL_RIGHT: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect height="16" rx="2" width="18" x="3" y="4"/><path d="M15 4v16"/></svg>"#;

const SVG_PLUS: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M12 5v14"/><path d="M5 12h14"/></svg>"#;

const SVG_REFRESH: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M20 7v5h-5"/><path d="M4 17v-5h5"/><path d="M6.1 8a7 7 0 0 1 11.6-1L20 12"/><path d="M17.9 16a7 7 0 0 1-11.6 1L4 12"/></svg>"#;

const SVG_REPOSITORY: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M6 3.5h10a2 2 0 0 1 2 2v15H8a2 2 0 0 1-2-2z"/><path d="M6 17.5h12"/><path d="M9 3.5v14"/></svg>"#;

const SVG_SEARCH: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><circle cx="11" cy="11" r="7"/><path d="m16 16 5 5"/></svg>"#;

const SVG_SETTINGS: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="3"/><path d="M19.4 15a1.7 1.7 0 0 0 .3 1.9l.1.1-2.8 2.8-.1-.1a1.7 1.7 0 0 0-1.9-.3 1.7 1.7 0 0 0-1 1.6v.2h-4V21a1.7 1.7 0 0 0-1-1.6 1.7 1.7 0 0 0-1.9.3l-.1.1L4.2 17l.1-.1a1.7 1.7 0 0 0 .3-1.9A1.7 1.7 0 0 0 3 14H2.8v-4H3a1.7 1.7 0 0 0 1.6-1 1.7 1.7 0 0 0-.3-1.9L4.2 7 7 4.2l.1.1A1.7 1.7 0 0 0 9 4.6a1.7 1.7 0 0 0 1-1.6v-.2h4V3a1.7 1.7 0 0 0 1 1.6 1.7 1.7 0 0 0 1.9-.3l.1-.1L19.8 7l-.1.1a1.7 1.7 0 0 0-.3 1.9 1.7 1.7 0 0 0 1.6 1h.2v4H21a1.7 1.7 0 0 0-1.6 1Z"/></svg>"#;

const SVG_SPARKLES: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="m12 2 1.5 4.5L18 8l-4.5 1.5L12 14l-1.5-4.5L6 8l4.5-1.5z"/><path d="m18 14 .8 2.2L21 17l-2.2.8L18 20l-.8-2.2L15 17l2.2-.8z"/><path d="m5 13 .7 2.3L8 16l-2.3.7L5 19l-.7-2.3L2 16l2.3-.7z"/></svg>"#;

const SVG_SIDEBAR_COLLAPSE: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect height="16" rx="2" width="18" x="3" y="4"/><path d="M9 4v16"/><path d="m15 9-3 3 3 3"/></svg>"#;

const SVG_SIDEBAR_EXPAND: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect height="16" rx="2" width="18" x="3" y="4"/><path d="M15 4v16"/><path d="m9 9 3 3-3 3"/></svg>"#;

const SVG_SUN: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="4"/><path d="M12 2v2"/><path d="M12 20v2"/><path d="m4.9 4.9 1.4 1.4"/><path d="m17.7 17.7 1.4 1.4"/><path d="M2 12h2"/><path d="M20 12h2"/><path d="m4.9 19.1 1.4-1.4"/><path d="m17.7 6.3 1.4-1.4"/></svg>"#;

const SVG_TAG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M20.59 13.41 13.41 20.59a2 2 0 0 1-2.82 0L3.41 13.41a2 2 0 0 1 0-2.82L10.59 3.41A2 2 0 0 1 12 3h6a2 2 0 0 1 2 2v6a2 2 0 0 1-.59 1.41Z"/><circle cx="16" cy="7" r="1.25"/></svg>"#;

const SVG_TERMINAL: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="m5 7 4 4-4 4"/><path d="M11 17h8"/></svg>"#;

const SVG_TRASH: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M4 7h16"/><path d="M9 7V4h6v3"/><path d="m7 7 1 13h8l1-13"/><path d="M10 11v5"/><path d="M14 11v5"/></svg>"#;

const SVG_UPLOAD: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M12 21V9"/><path d="m7 14 5-5 5 5"/><path d="M5 3h14"/></svg>"#;

const SVG_UNDO: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M9 7 4 12l5 5"/><path d="M4 12h9a7 7 0 0 1 7 7"/></svg>"#;

const SVG_WARNING: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M10.3 4.2 2.8 17.5A2 2 0 0 0 4.5 20h15a2 2 0 0 0 1.7-2.5L13.7 4.2a2 2 0 0 0-3.4 0Z"/><path d="M12 9v4"/><path d="M12 17h.01"/></svg>"#;

const SVG_WRAP: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M4 6h11"/><path d="M4 10h13a3 3 0 0 1 0 6h-3"/><path d="m16 13-3 3 3 3"/><path d="M4 16h5"/></svg>"#;

const SVG_WORKTREE: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="5" r="2"/><circle cx="6" cy="19" r="2"/><circle cx="18" cy="19" r="2"/><path d="M12 7v5"/><path d="M6 17v-2.5A2.5 2.5 0 0 1 8.5 12h7A2.5 2.5 0 0 1 18 14.5V17"/></svg>"#;

const SVG_GIT_MERGE: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><circle cx="18" cy="18" r="3"/><circle cx="6" cy="6" r="3"/><path d="M6 21V9a9 9 0 0 0 9 9"/></svg>"#;

const SVG_LOCK: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect width="18" height="11" x="3" y="11" rx="2" ry="2"/><path d="M7 11V7a5 5 0 0 1 10 0v4"/></svg>"#;

pub fn icon_activity() -> Icon {
    Icon::default().data(SVG_ACTIVITY)
}
pub fn icon_branch() -> Icon {
    Icon::default().data(SVG_BRANCH)
}
pub fn icon_commit() -> Icon {
    Icon::default().data(SVG_COMMIT)
}
pub fn icon_check() -> Icon {
    Icon::default().data(SVG_CHECK)
}
pub fn icon_chevron() -> Icon {
    Icon::default().data(SVG_CHEVRON)
}
pub fn icon_close() -> Icon {
    Icon::default().data(SVG_CLOSE)
}
pub fn icon_collapse() -> Icon {
    Icon::default().data(SVG_COLLAPSE)
}
pub fn icon_copy() -> Icon {
    Icon::default().data(SVG_COPY)
}
pub fn icon_diff() -> Icon {
    Icon::default().data(SVG_DIFF)
}
pub fn icon_arrow_down() -> Icon {
    Icon::default().data(SVG_ARROW_DOWN)
}
pub fn icon_arrow_up() -> Icon {
    Icon::default().data(SVG_ARROW_UP)
}
pub fn icon_download() -> Icon {
    Icon::default().data(SVG_DOWNLOAD)
}
pub fn icon_eye() -> Icon {
    Icon::default().data(SVG_EYE)
}
pub fn icon_external() -> Icon {
    Icon::default().data(SVG_EXTERNAL)
}
pub fn icon_files() -> Icon {
    Icon::default().data(SVG_FILES)
}
pub fn icon_file_code() -> Icon {
    Icon::default().data(SVG_FILE_CODE)
}
pub fn icon_filter() -> Icon {
    Icon::default().data(SVG_FILTER)
}
pub fn icon_folder() -> Icon {
    Icon::default().data(SVG_FOLDER)
}
pub fn icon_grid() -> Icon {
    Icon::default().data(SVG_GRID)
}
pub fn icon_graph() -> Icon {
    Icon::default().data(SVG_GRAPH)
}
pub fn icon_history() -> Icon {
    Icon::default().data(SVG_HISTORY)
}
pub fn icon_layers() -> Icon {
    Icon::default().data(SVG_LAYERS)
}
pub fn icon_maximize() -> Icon {
    Icon::default().data(SVG_MAXIMIZE)
}
pub fn icon_restore() -> Icon {
    Icon::default().data(SVG_RESTORE)
}
pub fn icon_minimize() -> Icon {
    Icon::default().data(SVG_MINIMIZE)
}
pub fn icon_minus() -> Icon {
    Icon::default().data(SVG_MINIMIZE)
}
pub fn icon_more() -> Icon {
    Icon::default().data(SVG_MORE_HORIZONTAL)
}
pub fn icon_moon() -> Icon {
    Icon::default().data(SVG_MOON)
}
pub fn icon_operations() -> Icon {
    Icon::default().data(SVG_OPERATIONS)
}
pub fn icon_panel_right() -> Icon {
    Icon::default().data(SVG_PANEL_RIGHT)
}
pub fn icon_plus() -> Icon {
    Icon::default().data(SVG_PLUS)
}
pub fn icon_refresh() -> Icon {
    Icon::default().data(SVG_REFRESH)
}
pub fn icon_repository() -> Icon {
    Icon::default().data(SVG_REPOSITORY)
}
pub fn icon_search() -> Icon {
    Icon::default().data(SVG_SEARCH)
}
pub fn icon_settings() -> Icon {
    Icon::default().data(SVG_SETTINGS)
}
pub fn icon_sparkles() -> Icon {
    Icon::default().data(SVG_SPARKLES)
}
pub fn icon_sidebar_collapse() -> Icon {
    Icon::default().data(SVG_SIDEBAR_COLLAPSE)
}
pub fn icon_sidebar_expand() -> Icon {
    Icon::default().data(SVG_SIDEBAR_EXPAND)
}
pub fn icon_sun() -> Icon {
    Icon::default().data(SVG_SUN)
}
pub fn icon_tag() -> Icon {
    Icon::default().data(SVG_TAG)
}
pub fn icon_terminal() -> Icon {
    Icon::default().data(SVG_TERMINAL)
}
pub fn icon_trash() -> Icon {
    Icon::default().data(SVG_TRASH)
}
pub fn icon_upload() -> Icon {
    Icon::default().data(SVG_UPLOAD)
}
pub fn icon_undo() -> Icon {
    Icon::default().data(SVG_UNDO)
}
pub fn icon_warning() -> Icon {
    Icon::default().data(SVG_WARNING)
}
pub fn icon_wrap() -> Icon {
    Icon::default().data(SVG_WRAP)
}
pub fn icon_worktree() -> Icon {
    Icon::default().data(SVG_WORKTREE)
}
pub fn icon_merge() -> Icon {
    Icon::default().data(SVG_GIT_MERGE)
}
pub fn icon_lock() -> Icon {
    Icon::default().data(SVG_LOCK)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_icon_paths_match_icon_tsx_prototype() {
        let graph = std::str::from_utf8(SVG_GRAPH).expect("utf8");
        assert!(graph.contains(r#"cx="8" cy="19""#));
        assert!(graph.contains(r#"cx="19" cy="18""#));
        assert!(graph.contains(r#"d="m7 6 10-1M6 8l2 9M10 18l7-1M18 7v9M7 7l10 9""#));

        let ops = std::str::from_utf8(SVG_OPERATIONS).expect("utf8");
        assert!(ops.contains(r#"M4 7h10"#));
        assert!(ops.contains(r#"cx="18" cy="7" r="2""#));

        let act = std::str::from_utf8(SVG_ACTIVITY).expect("utf8");
        assert!(act.contains(r#"M4 19V9"#));
        assert!(act.contains(r#"M22 19V3"#));

        let wt = std::str::from_utf8(SVG_WORKTREE).expect("utf8");
        assert!(wt.contains(r#"cx="12" cy="5" r="2""#));
        assert!(wt.contains(r#"M12 7v5"#));
    }
}
