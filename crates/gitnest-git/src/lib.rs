pub mod blame;
pub mod client;
mod client_branches;
mod client_changes;
mod client_history;
mod client_sync;
mod client_worktrees;
pub mod dag;
pub mod encoding;
pub mod parsers;
pub mod process;

pub use client::{DiscoveredWorktreeSet, GitCliAdapter};
pub use client_branches::{
    InspectedManagementState, InspectedRemote, parse_legacy_branch_records,
    resolve_remote_commit_url, resolve_remote_commit_url_checked, validate_remote_name,
    validate_remote_url, validate_text_field,
};
pub use client_changes::{
    ConflictWholeFileSide, IgnorePreflightPreview, MAX_MEDIA_PREVIEW_BYTES,
    build_escaped_gitignore_rule, classify_media_extension,
};
pub use client_history::WorkflowInspectContext;
pub use dag::{STASH_COLOR_INDEX, layout_commit_dag};
pub use encoding::{
    decode_git_slice_lossless, decode_git_stream_lossless, decode_raw_file_bytes_lossless,
    is_probably_binary_bytes,
};
pub use parsers::{detect_workflow_progress, parse_status_porcelain_v2_z, resolve_git_dir};
pub use process::{CancelReceiver, GitEnvironmentInfo, GitProcessRunner};
