pub mod gui;
pub mod mkv;
pub mod preview;
pub mod sound;
pub mod stream;
pub mod translate;

pub use splash_ui as ui;
pub use splash_v4l::{picture, v4l};

pub const APP_ID: &str = "com.splashos.Camera";
