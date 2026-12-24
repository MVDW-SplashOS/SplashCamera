//! The window: what the camera sees, and a button.

use crate::preview::Preview;
use crate::stream::{Event, Stream};
use crate::picture::{self, Rgb};
use crate::translate::Live;
use crate::v4l::{self, Camera};
use crate::{ui, APP_ID};
use adw::prelude::*;
use gtk::{gio, glib};
use splash_translate_ui::translate::Found;
use splash_translate_ui::{label, manage, STYLE};
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

pub fn startup(app: &adw::Application) {
    ui::style(&[STYLE, include_str!("style.css")].concat());
    ui::about!(app, APP_ID, "Camera");
    // pictures look better on dark
    app.style_manager().set_color_scheme(adw::ColorScheme::ForceDark);
    let a = app.clone();
    ui::action(app, app, "app", "quit", &["<Control>q"], move || a.windows().iter().for_each(|w| w.close()));
    app.set_accels_for_action("window.close", &["<Control>w"]);
}

thread_local! {
    static WINDOW: RefCell<std::rc::Weak<Window>> = const { RefCell::new(std::rc::Weak::new()) };
}

pub fn activate(app: &adw::Application, translate: bool) {
    // one: a camera gives its pictures to one
    let w = WINDOW.with_borrow(|w| w.upgrade()).filter(|w| app.windows().contains(w.window.upcast_ref())).unwrap_or_else(|| {
        let w = Window::new(app);
        WINDOW.set(Rc::downgrade(&w));
        w
    });
    if translate {
        w.translate_button.set_active(true);
    }
    w.window.present();
}

pub struct Window {
    pub window: adw::ApplicationWindow,
    pub shutter: gtk::Button,
    pub pages: gtk::Stack,
    pub preview: Preview,
    pub last: RefCell<Option<PathBuf>>,
    pub translate_button: gtk::ToggleButton,
    pub live: Rc<Live>,
    /// the translations that are shown
    pub found: RefCell<Vec<Found>>,
    /// the picture that is held still
    held: Cell<bool>,
    /// the newest picture, while translating
    newest: RefCell<Option<Rgb>>,
    /// what went wrong with it, said once
    wrong: RefCell<String>,
    copy: gtk::Button,
    app: adw::Application,
    empty: adw::StatusPage,
    film_button: gtk::ToggleButton,
    last_button: gtk::Button,
    switch: gtk::Button,
    count: gtk::Label,
    time: gtk::Label,
    flash: gtk::Box,
    toasts: adw::ToastOverlay,
    camera_menu: gio::Menu,
    settings: RefCell<ui::Settings>,
    cameras: RefCell<Vec<Camera>>,
    camera: RefCell<Option<Camera>>,
    stream: RefCell<Option<Stream>>,
    /// raised to make older things stop
    turn: Cell<u32>,
    counting: RefCell<Option<glib::SourceId>>,
    filming: RefCell<Option<Filming>>,
    watch: RefCell<Option<gio::FileMonitor>>,
}

struct Filming {
    path: PathBuf,
    began: Instant,
    timer: glib::SourceId,
    /// no sleeping meanwhile
    inhibit: u32,
}

impl Window {
    pub fn new(app: &adw::Application) -> Rc<Window> {
        let settings = ui::Settings::open("splash-camera");
        let preview = Preview::default();
        preview.set_mirror(settings.bool("mirror", true));
        let count = gtk::Label::builder().css_classes(["countdown"]).visible(false).can_target(false).build();
        let time = gtk::Label::builder().css_classes(["time", "numeric"]).halign(gtk::Align::Center).valign(gtk::Align::Start).visible(false).build();
        let flash = gtk::Box::builder().css_classes(["flash"]).opacity(0.0).can_target(false).build();
        let overlay = gtk::Overlay::builder().child(&preview).build();
        overlay.add_overlay(&count);
        overlay.add_overlay(&time);
        overlay.add_overlay(&flash);
        let empty = adw::StatusPage::new();
        let pages = gtk::Stack::builder().transition_type(gtk::StackTransitionType::Crossfade).build();
        pages.add_named(&empty, Some("empty"));
        pages.add_named(&gtk::Spinner::builder().spinning(true).width_request(32).height_request(32).halign(gtk::Align::Center).build(), Some("starting"));
        pages.add_named(&overlay, Some("camera"));
        let toasts = adw::ToastOverlay::new();
        toasts.set_child(Some(&pages));
        toasts.set_margin_start(12);
        toasts.set_margin_end(12);

        let camera_menu = gio::Menu::new();
        let menu = gio::Menu::new();
        menu.append_section(Some("Camera"), &camera_menu);
        let wait = gio::Menu::new();
        for (l, v) in [("Off", "0"), ("3 Seconds", "3"), ("10 Seconds", "10")] {
            wait.append(Some(l), Some(&format!("win.countdown::{v}")));
        }
        menu.append_section(Some("Countdown"), &wait);
        let other = gio::Menu::new();
        other.append(Some("_Mirror the Preview"), Some("win.mirror"));
        other.append(Some("Record _Sound"), Some("win.sound"));
        other.append(Some("Open the _Folder"), Some("win.folder"));
        other.append(Some("_Languages to Translate"), Some("win.languages"));
        menu.append_section(None, &other);
        let about = gio::Menu::new();
        about.append(Some("_About Camera"), Some("app.about"));
        menu.append_section(None, &about);
        let header = adw::HeaderBar::builder().title_widget(&adw::WindowTitle::new("Camera", "")).build();
        header.pack_end(&gtk::MenuButton::builder().icon_name("open-menu-symbolic").menu_model(&menu).tooltip_text("Main Menu").primary(true).build());

        let photo = gtk::ToggleButton::builder().icon_name("camera-photo-symbolic").tooltip_text("Photo").active(true).build();
        let film_button = gtk::ToggleButton::builder().icon_name("camera-video-symbolic").tooltip_text("Video").group(&photo).build();
        let kinds = gtk::Box::builder().css_classes(["linked"]).valign(gtk::Align::Center).build();
        kinds.append(&photo);
        kinds.append(&film_button);
        let translate_button = gtk::ToggleButton::builder().icon_name("splash-translate-symbolic").tooltip_text("Translate").group(&photo).build();
        kinds.append(&translate_button);
        let live = Live::new();
        live.bar.widget.set_margin_start(12);
        live.bar.widget.set_margin_end(12);
        live.bar.widget.set_margin_bottom(6);
        live.bar.widget.set_visible(false);
        let copy = gtk::Button::builder().icon_name("edit-copy-symbolic").tooltip_text("Copy the Translation").action_name("win.copy").css_classes(["flat", "circular"]).valign(gtk::Align::Center).visible(false).build();
        let shutter = gtk::Button::builder().css_classes(["shutter"]).tooltip_text("Take a Photo").action_name("win.shutter").valign(gtk::Align::Center).build();
        let switch = ui::icon_button("view-refresh-symbolic", "Next Camera");
        switch.set_action_name(Some("win.next"));
        switch.add_css_class("circular");
        switch.set_valign(gtk::Align::Center);
        let last_button = gtk::Button::builder().css_classes(["last", "flat"]).tooltip_text("Open the Last One").action_name("win.open-last").visible(false).valign(gtk::Align::Center).build();
        let left = gtk::Box::builder().spacing(12).build();
        left.append(&last_button);
        left.append(&copy);
        let right = gtk::Box::builder().spacing(12).build();
        right.append(&kinds);
        right.append(&switch);
        let bar = gtk::CenterBox::builder().start_widget(&left).center_widget(&shutter).end_widget(&right).margin_start(18).margin_end(18).margin_top(6).margin_bottom(12).build();

        let view = adw::ToolbarView::new();
        view.add_top_bar(&header);
        view.add_top_bar(&live.bar.widget);
        view.set_content(Some(&toasts));
        view.add_bottom_bar(&bar);
        let window = adw::ApplicationWindow::builder().application(app).title("Camera").default_width(860).default_height(640).width_request(360).height_request(360).content(&view).build();
        // not in the builder: that takes GTK's own classes away
        window.add_css_class("camera");

        let w = Rc::new(Window {
            window, shutter, pages, preview, translate_button, live, copy, app: app.clone(),
            found: RefCell::default(), held: Cell::new(false), newest: RefCell::default(), wrong: RefCell::default(), empty, film_button, last_button, switch, count, time, flash, toasts, camera_menu,
            last: RefCell::default(), settings: RefCell::new(settings), cameras: RefCell::default(), camera: RefCell::default(), stream: RefCell::default(), turn: Cell::new(0), counting: RefCell::default(), filming: RefCell::default(), watch: RefCell::default(),
        });
        w.actions();
        let weak = Rc::downgrade(&w);
        w.film_button.connect_toggled(move |b| {
            if let Some(w) = weak.upgrade() {
                w.cancel_countdown();
                if b.is_active() {
                    w.shutter.add_css_class("film");
                } else {
                    w.shutter.remove_css_class("film");
                }
                w.shutter.set_tooltip_text(Some(if b.is_active() { "Record a Video" } else { "Take a Photo" }));
            }
        });
        let weak = Rc::downgrade(&w);
        w.translate_button.connect_toggled(move |b| {
            if let Some(w) = weak.upgrade() {
                w.set_translate(b.is_active());
            }
        });
        let weak = Rc::downgrade(&w);
        w.live.bar.connect_changed(move || {
            if let Some(w) = weak.upgrade().filter(|w| w.translate_button.is_active()) {
                w.live.clear();
                w.set_found(Vec::new());
                if w.held.get() {
                    w.read();
                }
            }
        });
        // a click on a translation copies it
        let click = gtk::GestureClick::new();
        let weak = Rc::downgrade(&w);
        click.connect_released(move |_, _, x, y| {
            let Some(w) = weak.upgrade() else { return };
            let Some(p) = w.preview.point(x, y) else { return };
            let text = w.found.borrow().iter().find(|f| f.block.place.has(p)).map(|f| f.text.clone());
            if let Some(t) = text {
                w.window.clipboard().set_text(&t);
                w.say("Copied");
            }
        });
        w.preview.add_controller(click);
        let keep = RefCell::new(Some(w.clone()));
        // not `destroy`: that waits for us to let go
        app.connect_window_removed(move |_, gone| {
            let ours = keep.borrow().as_ref().is_some_and(|w| w.window.upcast_ref::<gtk::Window>() == gone);
            if let Some(w) = ours.then(|| keep.take()).flatten() {
                w.cancel_countdown();
                w.live.clear();
                w.stop_film();
                w.turn.set(w.turn.get() + 1);
                w.stream.take();
                if let Some(m) = w.watch.take() {
                    m.cancel();
                }
            }
        });
        // cameras come and go
        if let Ok(m) = gio::File::for_path("/dev").monitor_directory(gio::FileMonitorFlags::NONE, gio::Cancellable::NONE) {
            let weak = Rc::downgrade(&w);
            m.connect_changed(move |_, f, _, e| {
                let video = f.basename().is_some_and(|n| n.to_string_lossy().starts_with("video"));
                let what = [gio::FileMonitorEvent::Created, gio::FileMonitorEvent::Deleted, gio::FileMonitorEvent::AttributeChanged];
                if video && what.contains(&e) {
                    let weak = weak.clone();
                    // udev sets who may use it just after
                    glib::timeout_add_local_once(Duration::from_millis(500), move || {
                        if let Some(w) = weak.upgrade() {
                            w.look();
                        }
                    });
                }
            });
            w.watch.replace(Some(m));
        }
        w.find_last();
        w.look();
        w
    }

    fn actions(self: &Rc<Self>) {
        let on = |name: &str, keys: &[&str], f: fn(&Rc<Window>)| {
            let weak = Rc::downgrade(self);
            ui::action(&self.app, &self.window, "win", name, keys, move || {
                if let Some(w) = weak.upgrade() {
                    f(&w);
                }
            });
        };
        on("shutter", &["space", "Return", "KP_Enter"], |w| w.press());
        on("next", &["<Control>Tab"], |w| {
            let all = w.cameras.borrow().clone();
            let at = all.iter().position(|c| Some(c) == w.camera.borrow().as_ref()).map_or(0, |i| i + 1);
            if let Some(c) = all.get(at % all.len().max(1)) {
                w.use_camera(c.clone());
            }
        });
        on("translate", &["<Control>t"], |w| w.translate_button.set_active(true));
        on("languages", &[], |w| {
            manage(&w.live.bar, &w.window);
        });
        on("copy", &["<Control>c"], |w| {
            let all = w.found.borrow().iter().map(|f| f.text.clone()).collect::<Vec<_>>().join("\n");
            if !all.is_empty() {
                w.window.clipboard().set_text(&all);
                w.say("Copied");
            }
        });
        on("open-last", &[], |w| {
            if let Some(p) = w.last.borrow().clone() {
                w.open(&p);
            }
        });
        on("folder", &["<Control>o"], |w| {
            let d = w.folder();
            if let Err(e) = std::fs::create_dir_all(&d) {
                return w.say(&e.to_string());
            }
            w.open(&d);
        });

        let toggle = |name: &'static str, key: Option<&str>, now: bool, f: fn(&Window, bool)| {
            let a = gio::SimpleAction::new_stateful(name, None, &now.to_variant());
            let weak = Rc::downgrade(self);
            a.connect_activate(move |a, _| {
                if let Some(w) = weak.upgrade() {
                    let on = a.state().and_then(|s| s.get::<bool>()) != Some(true);
                    a.set_state(&on.to_variant());
                    w.settings.borrow_mut().set_bool(name, on);
                    f(&w, on);
                }
            });
            self.window.add_action(&a);
            if let Some(k) = key {
                self.app.set_accels_for_action(&format!("win.{name}"), &[k]);
            }
        };
        let s = |k| self.settings.borrow().bool(k, true);
        let (mirror, sound) = (s("mirror"), s("sound"));
        toggle("mirror", Some("<Control>m"), mirror, |w, on| w.preview.set_mirror(on && !w.translate_button.is_active()));
        toggle("sound", None, sound, |_, _| {});

        let now = self.settings.borrow().string("countdown").unwrap_or("0".into());
        let wait = gio::SimpleAction::new_stateful("countdown", Some(glib::VariantTy::STRING), &now.to_variant());
        let weak = Rc::downgrade(self);
        wait.connect_activate(move |a, v| {
            if let (Some(w), Some(v)) = (weak.upgrade(), v) {
                a.set_state(v);
                w.settings.borrow_mut().set_string("countdown", v.str().unwrap_or("0"));
            }
        });
        self.window.add_action(&wait);

        let which = gio::SimpleAction::new_stateful("camera", Some(glib::VariantTy::STRING), &"".to_variant());
        let weak = Rc::downgrade(self);
        which.connect_activate(move |_, v| {
            if let (Some(w), Some(v)) = (weak.upgrade(), v.and_then(|v| v.str())) {
                let c = w.cameras.borrow().iter().find(|c| c.path == Path::new(v)).cloned();
                if let Some(c) = c {
                    w.use_camera(c);
                }
            }
        });
        self.window.add_action(&which);
    }

    // ---- translating ----

    fn set_translate(self: &Rc<Self>, on: bool) {
        self.cancel_countdown();
        if on {
            self.stop_film();
        }
        self.live.clear();
        self.live.bar.widget.set_visible(on);
        let mirror = self.window.action_state("mirror").and_then(|v| v.get()).unwrap_or(true);
        self.preview.set_mirror(mirror && !on);
        self.hold(false);
        self.newest.take();
        self.wrong.take();
        if on {
            self.shutter.add_css_class("translate");
            // languages may have come in the Translate app
            self.live.bar.again();
        } else {
            self.shutter.remove_css_class("translate");
            self.shutter.set_tooltip_text(Some(if self.film_button.is_active() { "Record a Video" } else { "Take a Photo" }));
        }
    }

    /// Keep this picture, to read it at ease.
    fn hold(self: &Rc<Self>, on: bool) {
        self.held.set(on);
        self.set_found(Vec::new());
        self.shutter.set_tooltip_text(Some(if on { "Go On" } else { "Hold the Picture" }));
        if on {
            self.shutter.add_css_class("held");
        } else {
            self.shutter.remove_css_class("held");
        }
    }

    /// Without a camera nothing is held or shown.
    fn hold_for_nothing(self: &Rc<Self>) {
        if self.translate_button.is_active() {
            self.hold(false);
        }
    }

    fn set_found(&self, all: Vec<Found>) {
        self.copy.set_visible(!all.is_empty());
        self.preview.set_labels(all.iter().map(|f| label(f, &self.preview)).collect());
        self.found.replace(all);
    }

    /// Reads the newest picture, unless it still reads another.
    fn read(self: &Rc<Self>) {
        let held = self.held.get();
        // what is held is read however busy it was: the clearing let go of that
        if !(if held { self.live.bar.ready() } else { self.live.free() }) {
            return;
        }
        let Some(p) = self.newest.borrow().as_ref().filter(|p| held || self.live.new_to(p)).cloned() else { return };
        let weak = Rc::downgrade(self);
        let live = self.live.clone();
        glib::spawn_future_local(async move {
            let Some(r) = live.read(p, held).await else { return };
            let Some(w) = weak.upgrade() else { return };
            match r {
                Ok(all) => {
                    w.wrong.take();
                    if held && all.is_empty() {
                        w.say("There is nothing to translate in this picture");
                    }
                    w.set_found(all);
                }
                // not again for every picture
                Err(e) if *w.wrong.borrow() != e => {
                    w.say(&e);
                    w.wrong.replace(e);
                }
                Err(_) => {}
            }
        });
    }

    // ---- cameras ----

    /// See which cameras there are, and use one.
    fn look(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let found = gio::spawn_blocking(v4l::cameras).await;
            let (Some(w), Ok(found)) = (weak.upgrade(), found) else { return };
            let all = match found {
                Ok(a) => a,
                Err(e) => {
                    let text = if e.kind() == std::io::ErrorKind::PermissionDenied { "There is a camera, but you may not use it.".into() } else { e.to_string() };
                    return w.no_camera("No Access", &text);
                }
            };
            w.camera_menu.remove_all();
            for c in &all {
                let i = gio::MenuItem::new(Some(&c.name.replace('_', "__")), None);
                i.set_action_and_target_value(Some("win.camera"), Some(&c.path.to_string_lossy().to_variant()));
                w.camera_menu.append_item(&i);
            }
            w.switch.set_visible(all.len() > 1);
            w.cameras.replace(all.clone());
            let running = w.stream.borrow().is_some() && w.camera.borrow().as_ref().is_some_and(|c| all.contains(c));
            if running {
                return;
            }
            let liked = w.settings.borrow().string("camera");
            match all.iter().find(|c| Some(&c.name) == liked.as_ref()).or(all.first()) {
                Some(c) => w.start(c.clone()),
                None => w.no_camera("No Camera", "Plug one in, or switch it on if it has a switch or a cover."),
            }
        });
    }

    fn no_camera(self: &Rc<Self>, title: &str, text: &str) {
        self.cancel_countdown();
        self.stop_film();
        self.turn.set(self.turn.get() + 1);
        self.camera.replace(None);
        let old = self.stream.take();
        // waits for its thread
        gio::spawn_blocking(move || drop(old));
        self.preview.show(None);
        self.live.clear();
        self.newest.take();
        self.hold_for_nothing();
        self.empty.set_icon_name(Some("camera-disabled-symbolic"));
        self.empty.set_title(title);
        self.empty.set_description(Some(&glib::markup_escape_text(text)));
        self.pages.set_visible_child_name("empty");
        self.window.action_set_enabled("win.shutter", false);
    }

    /// Chosen: remember it.
    fn use_camera(self: &Rc<Self>, c: Camera) {
        self.settings.borrow_mut().set_string("camera", &c.name);
        if self.camera.borrow().as_ref() != Some(&c) {
            self.start(c);
        }
    }

    fn start(self: &Rc<Self>, c: Camera) {
        self.cancel_countdown();
        self.stop_film();
        let turn = self.turn.get() + 1;
        self.turn.set(turn);
        self.window.action_set_enabled("win.shutter", false);
        self.pages.set_visible_child_name("starting");
        self.live.clear();
        self.hold_for_nothing();
        if let Some(a) = self.window.lookup_action("camera").and_downcast::<gio::SimpleAction>() {
            a.set_state(&c.path.to_string_lossy().to_variant());
        }
        self.camera.replace(Some(c.clone()));
        let (old, weak) = (self.stream.take(), Rc::downgrade(self));
        glib::spawn_future_local(async move {
            // the old one is off before the new one starts
            let Ok((stream, events)) = gio::spawn_blocking(move || {
                drop(old);
                Stream::start(&c.path)
            })
            .await
            else {
                return;
            };
            match weak.upgrade() {
                Some(w) if w.turn.get() == turn => w.stream.replace(Some(stream)),
                _ => return,
            };
            while let Ok(e) = events.recv().await {
                let Some(w) = weak.upgrade().filter(|w| w.turn.get() == turn) else { return };
                w.event(e);
            }
        });
    }

    fn event(self: &Rc<Self>, e: Event) {
        match e {
            Event::Picture(p) => {
                if self.translate_button.is_active() && !self.held.get() {
                    self.newest.replace(Some(p.clone()));
                    self.read();
                }
                if !self.held.get() {
                    self.preview.show(Some(p));
                }
                if self.pages.visible_child_name().as_deref() != Some("camera") {
                    self.pages.set_visible_child_name("camera");
                    self.window.action_set_enabled("win.shutter", true);
                }
            }
            Event::Photo(Ok(p)) => self.set_last(p),
            Event::Photo(Err(e)) => self.say(&format!("The photo was not saved: {}", explain(&e))),
            Event::FilmFailed(e) => {
                self.stop_film();
                self.say(&format!("The recording stopped: {}", explain(&e)));
            }
            Event::Lost(e) => {
                let busy = e.raw_os_error() == Some(libc::EBUSY);
                let gone = [Some(libc::ENODEV), Some(libc::ENOENT)].contains(&e.raw_os_error());
                if busy {
                    self.no_camera("The Camera Is in Use", "Close the other app that uses it, then press Ctrl+Tab or choose it in the menu.");
                } else if gone {
                    self.no_camera("The Camera Is Gone", "");
                    self.look();
                } else {
                    self.no_camera("The Camera Does Not Work", &explain(&e));
                }
            }
        }
    }

    // ---- taking pictures ----

    fn folder(&self) -> PathBuf {
        let (dir, name) = if self.film_button.is_active() { (glib::UserDirectory::Videos, "Videos") } else { (glib::UserDirectory::Pictures, "Pictures") };
        glib::user_special_dir(dir).unwrap_or_else(|| glib::home_dir().join(name)).join("Camera")
    }

    fn press(self: &Rc<Self>) {
        if self.filming.borrow().is_some() {
            return self.stop_film();
        }
        if self.translate_button.is_active() {
            let on = !self.held.get() && self.newest.borrow().is_some();
            self.live.clear();
            self.hold(on);
            return if on { self.read() };
        }
        // again while counting: not after all
        if self.cancel_countdown() || self.stream.borrow().is_none() {
            return;
        }
        let mut left: u32 = self.window.action_state("countdown").and_then(|v| v.str().and_then(|s| s.parse().ok())).unwrap_or(0);
        if left == 0 {
            return self.take();
        }
        self.count.set_label(&left.to_string());
        self.count.set_visible(true);
        let weak = Rc::downgrade(self);
        let id = glib::timeout_add_seconds_local(1, move || {
            let Some(w) = weak.upgrade() else { return glib::ControlFlow::Break };
            left -= 1;
            w.count.set_label(&left.to_string());
            if left > 0 {
                return glib::ControlFlow::Continue;
            }
            w.count.set_visible(false);
            // it ends by itself
            w.counting.take();
            w.take();
            glib::ControlFlow::Break
        });
        self.counting.replace(Some(id));
    }

    fn cancel_countdown(&self) -> bool {
        self.count.set_visible(false);
        self.counting.take().map(|id| id.remove()).is_some()
    }

    fn take(self: &Rc<Self>) {
        let dir = self.folder();
        if self.film_button.is_active() {
            return self.start_film(&dir);
        }
        if let Some(s) = self.stream.borrow().as_ref() {
            s.photo(dir);
        }
        let flash = self.flash.clone();
        let target = adw::CallbackAnimationTarget::new(move |v| flash.set_opacity(v));
        adw::TimedAnimation::new(&self.flash, 0.9, 0.0, 350, target).play();
    }

    fn start_film(self: &Rc<Self>, dir: &Path) {
        let sound = self.window.action_state("sound").and_then(|v| v.get()).unwrap_or(true);
        let r = self.stream.borrow().as_ref().map(|s| s.film(dir, sound));
        let path = match r {
            Some(Ok(p)) => p,
            Some(Err(e)) => return self.say(&format!("The video was not started: {}", explain(&e))),
            None => return,
        };
        let began = Instant::now();
        self.time.set_label("0:00");
        self.time.set_visible(true);
        self.shutter.add_css_class("running");
        self.shutter.set_tooltip_text(Some("Stop"));
        let time = self.time.clone();
        let timer = glib::timeout_add_local(Duration::from_millis(250), move || {
            let s = began.elapsed().as_secs();
            time.set_label(&format!("{}:{:02}", s / 60, s % 60));
            glib::ControlFlow::Continue
        });
        let inhibit = self.app.inhibit(Some(&self.window), gtk::ApplicationInhibitFlags::IDLE | gtk::ApplicationInhibitFlags::SUSPEND, Some("Recording a video"));
        self.filming.replace(Some(Filming { path, began, timer, inhibit }));
    }

    pub fn stop_film(self: &Rc<Self>) {
        let Some(f) = self.filming.take() else { return };
        f.timer.remove();
        if f.inhibit != 0 {
            self.app.uninhibit(f.inhibit);
        }
        self.time.set_visible(false);
        self.shutter.remove_css_class("running");
        self.shutter.set_tooltip_text(Some("Record a Video"));
        let Some(end) = self.stream.borrow().as_ref().map(|s| s.stop_film()) else { return };
        let long = f.began.elapsed();
        // also when the window is closing
        let hold = self.app.hold();
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let r = gio::spawn_blocking(end).await;
            drop(hold);
            // stopped before there was a picture in it
            if long < Duration::from_secs(1) && f.path.metadata().is_ok_and(|m| m.len() == 0) {
                let _ = std::fs::remove_file(&f.path);
                return;
            }
            let Some(w) = weak.upgrade() else { return };
            match r {
                Ok(Ok(())) => w.set_last(f.path),
                Ok(Err(e)) => w.say(&format!("The video is not complete: {}", explain(&e))),
                Err(_) => {}
            }
        });
    }

    // ---- what was taken ----

    /// The newest of earlier times.
    fn find_last(self: &Rc<Self>) {
        let dir = self.folder();
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let newest = gio::spawn_blocking(move || std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "jpg")).max()).await;
            if let (Some(w), Ok(Some(p))) = (weak.upgrade(), newest) {
                if w.last.borrow().is_none() {
                    w.set_last(p);
                }
            }
        });
    }

    fn set_last(self: &Rc<Self>, p: PathBuf) {
        self.last.replace(Some(p.clone()));
        self.last_button.set_visible(true);
        self.last_button.set_tooltip_text(p.file_name().and_then(|n| n.to_str()));
        if p.extension().is_none_or(|e| e != "jpg") {
            self.last_button.set_icon_name("video-x-generic-symbolic");
            return;
        }
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let q = p.clone();
            let small = gio::spawn_blocking(move || picture::small(&q, 160)).await;
            let Some(w) = weak.upgrade().filter(|w| w.last.borrow().as_ref() == Some(&p)) else { return };
            if let Ok(Some(p)) = small {
                let t = gtk::gdk::MemoryTexture::new(p.width as i32, p.height as i32, gtk::gdk::MemoryFormat::R8g8b8, &glib::Bytes::from_owned(p.data), p.stride);
                let picture = gtk::Picture::builder().paintable(&t).content_fit(gtk::ContentFit::Cover).width_request(52).height_request(52).overflow(gtk::Overflow::Hidden).build();
                // not as large as the picture wants
                let clamp = adw::Clamp::builder().maximum_size(52).child(&picture).height_request(52).build();
                picture.set_can_shrink(true);
                w.last_button.set_child(Some(&clamp));
            } else {
                w.last_button.set_icon_name("image-x-generic-symbolic");
            }
        });
    }

    fn open(self: &Rc<Self>, p: &Path) {
        let l = gtk::FileLauncher::new(Some(&gio::File::for_path(p)));
        let weak = Rc::downgrade(self);
        l.launch(Some(&self.window), gio::Cancellable::NONE, move |r| {
            if let (Err(e), Some(w)) = (r, weak.upgrade()) {
                if !e.matches(gtk::DialogError::Dismissed) {
                    w.say("No app can open this");
                }
            }
        });
    }

    fn say(&self, text: &str) {
        self.toasts.add_toast(adw::Toast::new(&glib::markup_escape_text(text)));
    }
}

fn explain(e: &std::io::Error) -> String {
    match e.raw_os_error() {
        Some(libc::ENOSPC) | Some(libc::EDQUOT) => "the disk is full".into(),
        Some(libc::EACCES) | Some(libc::EPERM) => "no permission".into(),
        Some(libc::EROFS) => "the disk is read-only".into(),
        _ => e.to_string(),
    }
}
