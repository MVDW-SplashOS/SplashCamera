//! The window under Xvfb. With a virtual camera (`modprobe vivid n_devs=2`)
//! it takes pictures too.

use adw::prelude::*;
use gtk::{gio, glib};
use splash_camera::{gui, ui, v4l};

fn settle(ms: u64) {
    let ctx = glib::MainContext::default();
    let end = std::time::Instant::now() + std::time::Duration::from_millis(ms);
    while std::time::Instant::now() < end {
        while ctx.iteration(false) {}
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// `SPLASH_SHOTS=<dir>`: keep pictures of the windows.
fn shot(w: &impl IsA<gtk::Widget>, name: &str) {
    if let Some(dir) = std::env::var_os("SPLASH_SHOTS") {
        let path = std::path::Path::new(&dir).join(format!("{name}.png"));
        w.queue_draw();
        assert!((0..40).any(|_| {
            settle(50);
            ui::screenshot(w, &path)
        }));
    }
}

/// Warnings and criticals from GTK fail the test.
fn strict() {
    glib::log_set_writer_func(|level, fields| {
        if matches!(level, glib::LogLevel::Critical | glib::LogLevel::Warning) {
            let msg = fields.iter().find(|f| f.key() == "MESSAGE").and_then(|f| f.value_str()).unwrap_or("").to_string();
            // the test display has no portals and no notification daemon
            if !["portal", "Vulkan", "EGL", "a11y", "accessib", "dconf", "org.freedesktop.Notifications"].iter().any(|s| msg.contains(s)) {
                eprintln!("GTK complained: {msg}");
                std::process::abort();
            }
        }
        glib::LogWriterOutput::Handled
    });
}

/// Run a window action: `win.name`.
fn act(w: &adw::ApplicationWindow, name: &str, arg: Option<&str>) {
    gtk::prelude::WidgetExt::activate_action(w, name, arg.map(|a| a.to_variant()).as_ref()).unwrap_or_else(|_| panic!("no action {name}"));
}

fn main() {
    strict();
    let home = std::env::temp_dir().join(format!("splash-camera-home-{}", std::process::id()));
    std::fs::create_dir_all(home.join(".config")).unwrap();
    std::env::set_var("HOME", &home);
    std::env::set_var("XDG_CONFIG_HOME", home.join(".config"));
    // no microphone in tests
    std::env::set_var("PIPEWIRE_REMOTE", "none");
    adw::init().expect("a display");
    let app = adw::Application::builder().application_id("com.splashos.Camera.Test").flags(gio::ApplicationFlags::NON_UNIQUE).build();
    app.connect_startup(gui::startup);
    app.register(gio::Cancellable::NONE).unwrap();
    let w = gui::Window::new(&app);
    w.window.present();
    settle(1500);
    let cameras = v4l::cameras().unwrap_or_default();
    if cameras.is_empty() {
        shot(&w.window, "none");
        assert_eq!(w.pages.visible_child_name().unwrap(), "empty");
        assert!(!w.shutter.is_sensitive());
        w.window.destroy();
        settle(300);
        let _ = std::fs::remove_dir_all(home);
        return println!("gui: passed, without a camera");
    }
    assert_eq!(w.pages.visible_child_name().unwrap(), "camera");
    shot(&w.window, "photo");
    act(&w.window, "win.shutter", None);
    settle(1000);
    let photo = w.last.borrow().clone().expect("a photo");
    assert!(photo.starts_with(home.join("Pictures/Camera")), "{photo:?}");
    let p = gtk::gdk_pixbuf::Pixbuf::from_file(&photo).unwrap();
    assert!(p.width() >= 640, "{}", p.width());

    // counting down, and changing one's mind
    act(&w.window, "win.countdown", Some("3"));
    act(&w.window, "win.shutter", None);
    settle(1300);
    shot(&w.window, "countdown");
    act(&w.window, "win.shutter", None);
    settle(2500);
    assert_eq!(w.last.borrow().as_ref(), Some(&photo));
    act(&w.window, "win.countdown", Some("0"));

    // another camera, then a film
    if cameras.len() > 1 {
        act(&w.window, "win.next", None);
        settle(1500);
        assert_eq!(w.pages.visible_child_name().unwrap(), "camera");
    }
    let film = find_toggle(w.window.upcast_ref(), "camera-video-symbolic").unwrap();
    film.set_active(true);
    act(&w.window, "win.shutter", None);
    settle(2600);
    shot(&w.window, "film");
    act(&w.window, "win.shutter", None);
    settle(700);
    let film = w.last.borrow().clone().unwrap();
    assert!(film.starts_with(home.join("Videos/Camera")), "{film:?}");
    assert!(film.metadata().unwrap().len() > 100_000);
    if let Some(d) = std::env::var_os("SPLASH_SHOTS") {
        std::fs::copy(&film, std::path::Path::new(&d).join("film.mkv")).unwrap();
        std::fs::copy(&photo, std::path::Path::new(&d).join("photo.jpg")).unwrap();
    }
    // closing in the middle of one keeps it
    act(&w.window, "win.shutter", None);
    settle(1200);
    w.window.set_default_size(380, 560);
    settle(400);
    shot(&w.window, "narrow");
    w.window.destroy();
    settle(800);
    assert_eq!(std::fs::read_dir(home.join("Videos/Camera")).unwrap().count(), 2);
    assert!(app.windows().is_empty());
    let _ = std::fs::remove_dir_all(home);
    println!("gui: all passed");
}

fn find_toggle(w: &gtk::Widget, icon: &str) -> Option<gtk::ToggleButton> {
    if let Some(b) = w.downcast_ref::<gtk::ToggleButton>().filter(|b| b.icon_name().as_deref() == Some(icon)) {
        return Some(b.clone());
    }
    let mut c = w.first_child();
    while let Some(x) = c {
        if let Some(b) = find_toggle(&x, icon) {
            return Some(b);
        }
        c = x.next_sibling();
    }
    None
}
