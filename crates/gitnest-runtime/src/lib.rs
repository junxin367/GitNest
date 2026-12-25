pub mod external;
pub mod preflight;
pub mod scanner;
pub mod service;
pub mod watcher;

pub use external::{AiCommitService, DiscoveredExternalTool, ExternalToolLauncher};
pub use preflight::PreflightEngine;
pub use scanner::WorkspaceScanner;
pub use service::{RuntimeSnapshot, WorkspaceRuntime};
pub use watcher::WorkspaceWatcherManager;
