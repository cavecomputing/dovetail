//! Plain-editor logic. Nothing in here imports iced, so all of it can be tested without a window.

pub mod config;
pub mod counts;
pub mod find;
pub mod folder;
pub mod json;
pub mod lock;
pub mod markdown;
pub mod markup;
pub mod opened;
pub mod paths;
pub mod recent;
pub mod recovery;
pub mod remote;
pub mod remote_file;
pub mod review;
pub mod rewrite;
pub mod save;
pub mod scratch;
pub mod settings;
pub mod shell;
pub mod shutdown;
pub mod ssh;
pub mod syntax;
pub mod text_file;
pub mod text_model;
pub mod typing;
pub mod untitled;
pub mod update;
// Only Wayland hands dropped files over as a URI list; macOS and Windows get paths from winit.
#[cfg(all(unix, not(target_os = "macos")))]
pub mod uri_list;
