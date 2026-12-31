// No terminal beside the window in Windows release builds
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app_icon;
mod browse;
mod catalog;
mod challenge;
mod cache_db;
mod chapter_num;
mod covers;
mod design;
mod diag;
mod dial;
mod discord;
mod downloads;
mod ext_settings;
mod extensions;
mod feed;
mod filters;
mod fonts;
mod fs_util;
mod gdrive;
mod glide;
mod global;
mod history;
mod host;
mod images;
mod input;
mod library;
mod local;
mod manga;
mod menu;
mod migrate;
mod net;
mod ocr;
mod page_cache;
mod palette;
mod portable;
mod qr;
mod reader;
mod recs;
mod registry;
mod rich;
mod saved;
mod scrollbar;
mod text_norm;
mod security;
mod segmented;
mod selfhosted;
mod settings;
mod sidebar;
mod solver;
mod sources;
mod stats;
mod store;
mod sync;
mod theme;
mod time;
mod titlebar;
mod track;
mod tracking;
mod ui;
mod webdav;
mod update;
mod webviews;

mod app;

pub use app::{
    PANEL_SLIDE, RATE_LIMITED, SLIDE, Source, ZoomIn, ZoomOut, ZoomReset, call, check, content_width, content_width_target, panel_is_animating,
    demo, demo_mode, drop_images, fnv, pill, queue_drop_images, scale_factor,
    search_icon, set_custom_user_agent, u, zoom,
};
pub(crate) use app::{
    Root, ShowBrowse, ShowExtensions, ShowSettings, Tab, Tip, history_undo_banner, note_activity, open_folder,
    remove_history_button, set_sidebar_width,
};
pub(crate) use scrollbar::scrollbar;

/// mimalloc hands freed decode buffers back to macOS. The system allocator sat on 341 MB.
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

fn main() {
    app::startup::run();
}
