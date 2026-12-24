//! The window under Xvfb. With a virtual camera (`modprobe vivid n_devs=2`)
//! it takes pictures too.

use adw::prelude::*;
use gtk::{gio, glib};
use splash_camera::{gui, picture, ui, v4l};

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

fn until(ms: u64, done: impl Fn() -> bool) -> bool {
    let end = std::time::Instant::now() + std::time::Duration::from_millis(ms);
    while !done() && std::time::Instant::now() < end {
        settle(20);
    }
    done()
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
    // `translate`: a picture of text is the camera, and with
    // SPLASH_TRANSLATE_DATA=<dir with splash-translate/> it is read too
    // `picture`: the other tests, with that camera
    let has = |what: &str| std::env::args().any(|a| a == what);
    let translate = has("translate");
    if translate || has("picture") {
        std::env::set_var("SPLASH_CAMERA_PICTURE", concat!(env!("CARGO_MANIFEST_DIR"), "/tests/sign.jpg"));
    }
    let models = std::env::var_os("SPLASH_TRANSLATE_DATA").filter(|_| translate);
    std::env::set_var("XDG_DATA_HOME", models.clone().unwrap_or(home.join(".local/share").into()));
    // no microphone in tests
    std::env::set_var("PIPEWIRE_REMOTE", "none");
    adw::init().expect("a display");
    let app = adw::Application::builder().application_id("com.splashos.Camera.Test").flags(gio::ApplicationFlags::NON_UNIQUE).build();
    app.connect_startup(gui::startup);
    app.register(gio::Cancellable::NONE).unwrap();
    gtk::IconTheme::for_display(&gtk::gdk::Display::default().unwrap()).add_search_path(concat!(env!("CARGO_MANIFEST_DIR"), "/data/icons"));
    let w = gui::Window::new(&app);
    w.window.present();
    settle(1500);
    if translate {
        translating(&w, &home, models.is_some());
        w.window.destroy();
        settle(300);
        let _ = std::fs::remove_dir_all(home);
        return println!("gui: translating passed{}", if models.is_some() { "" } else { ", without models" });
    }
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
    let p = picture::small(&photo, 9999).unwrap();
    assert!(p.width >= 640, "{}", p.width);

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
    let films: Vec<_> = std::fs::read_dir(home.join("Videos/Camera")).unwrap().flatten().map(|e| e.path()).collect();
    assert_eq!(films.len(), 2);
    // an index at the end: it was finished, not cut off
    for f in films {
        let b = std::fs::read(&f).unwrap();
        assert!(b.windows(4).any(|w| w == [0x1c, 0x53, 0xbb, 0x6b]), "{f:?} has no index");
    }
    assert_eq!(std::rc::Rc::strong_count(&w), 1, "the camera is let go");
    assert!(app.windows().is_empty());
    let _ = std::fs::remove_dir_all(home);
    println!("gui: all passed");
}

fn translating(w: &std::rc::Rc<gui::Window>, home: &std::path::Path, models: bool) {
    assert_eq!(w.pages.visible_child_name().unwrap(), "camera");
    // a photo of a camera that gives JPEG
    act(&w.window, "win.shutter", None);
    assert!(until(5000, || w.last.borrow().is_some()));
    let photo = w.last.borrow().clone().unwrap();
    assert!(photo.starts_with(home.join("Pictures/Camera")));
    assert_eq!(picture::small(&photo, 160).unwrap().width, 160);
    settle(300);

    assert!(!w.live.bar.widget.is_visible());
    act(&w.window, "win.translate", None);
    assert!(w.translate_button.is_active() && w.live.bar.widget.is_visible());
    w.live.bar.choose("nl", "en");
    if !models {
        assert!(!w.live.bar.ready());
        settle(500);
        assert!(w.found.borrow().is_empty());
        return shot(&w.window, "translate-missing");
    }
    let says = |what: &str| w.found.borrow().iter().any(|f| f.text.to_lowercase().contains(what));
    assert!(until(20000, || says("dog")), "{:?}", w.found.borrow());
    settle(1500);
    // it goes on, and stays the same
    assert!(says("dog"));
    shot(&w.window, "translate");
    // held
    act(&w.window, "win.shutter", None);
    assert!(w.found.borrow().is_empty());
    assert!(until(20000, || says("dog")));
    shot(&w.window, "translate-held");
    act(&w.window, "win.copy", None);
    let c = w.window.clipboard();
    let text = glib::MainContext::default().block_on(c.read_text_future()).unwrap().unwrap();
    assert!(text.to_lowercase().contains("dog"), "{text}");
    act(&w.window, "win.shutter", None);
    // found out by itself
    w.live.bar.choose("auto", "en");
    assert!(until(20000, || says("dog")), "{:?}", w.found.borrow());
    w.window.set_default_size(380, 600);
    settle(400);
    shot(&w.window, "translate-narrow");
    // what is not downloaded says so
    w.live.bar.choose("nl", "fi");
    settle(300);
    assert!(!w.live.bar.ready() && w.found.borrow().is_empty());
    // and a photo is a photo again
    find_toggle(w.window.upcast_ref(), "camera-photo-symbolic").unwrap().set_active(true);
    settle(300);
    assert!(!w.live.bar.widget.is_visible() && w.found.borrow().is_empty());
    std::fs::remove_file(&photo).unwrap();
    w.last.take();
    act(&w.window, "win.shutter", None);
    assert!(until(5000, || w.last.borrow().is_some()));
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
