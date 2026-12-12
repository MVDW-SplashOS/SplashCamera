use gtk::prelude::*;
use splash_camera::{gui, ui, APP_ID};

fn main() -> gtk::glib::ExitCode {
    let app = ui::application(APP_ID, gtk::gio::ApplicationFlags::empty());
    app.connect_startup(gui::startup);
    app.connect_activate(|app| gui::activate(app));
    app.run()
}
