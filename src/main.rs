use gtk::prelude::*;
use splash_camera::{gui, ui, APP_ID};

fn main() -> gtk::glib::ExitCode {
    // a second one hands what it was asked to the first
    let app = ui::application(APP_ID, gtk::gio::ApplicationFlags::HANDLES_COMMAND_LINE);
    app.connect_startup(gui::startup);
    app.connect_command_line(|app, line| {
        gui::activate(app, line.arguments().iter().any(|a| a == "--translate"));
        0
    });
    app.run()
}
