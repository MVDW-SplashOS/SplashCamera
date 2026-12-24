//! The picture of the camera, as a mirror if wanted.

use crate::picture::Rgb;
use splash_translate_ui::{paint, Label};
use gtk::{gdk, glib, graphene, gsk, prelude::*, subclass::prelude::*};
use std::cell::{Cell, RefCell};

#[derive(Default)]
pub struct Imp {
    texture: RefCell<Option<gdk::Texture>>,
    mirror: Cell<bool>,
    /// translations, over the text they are of
    labels: RefCell<Vec<Label>>,
}

#[glib::object_subclass]
impl ObjectSubclass for Imp {
    const NAME: &'static str = "SplashCameraPreview";
    type Type = Preview;
    type ParentType = gtk::Widget;
}
impl ObjectImpl for Imp {}
impl WidgetImpl for Imp {
    fn measure(&self, _: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
        (0, 0, -1, -1)
    }

    fn snapshot(&self, s: &gtk::Snapshot) {
        let w = self.obj();
        let (Some(t), width, height) = (self.texture.borrow().clone(), w.width() as f32, w.height() as f32) else { return };
        let (r, k) = placed(&t, width, height);
        if self.mirror.get() {
            s.translate(&graphene::Point::new(width, 0.0));
            s.scale(-1.0, 1.0);
        }
        s.push_rounded_clip(&gsk::RoundedRect::from_rect(r, 12.0));
        s.append_texture(&t, &r);
        paint(s, &self.labels.borrow(), r.x(), r.y(), k);
        s.pop();
    }
}

/// Where the picture is, and how large a point of it.
fn placed(t: &gdk::Texture, width: f32, height: f32) -> (graphene::Rect, f32) {
    let k = (width / t.width() as f32).min(height / t.height() as f32);
    let (tw, th) = (t.width() as f32 * k, t.height() as f32 * k);
    (graphene::Rect::new((width - tw) / 2.0, (height - th) / 2.0, tw, th), k)
}

glib::wrapper! {
    pub struct Preview(ObjectSubclass<Imp>) @extends gtk::Widget, @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for Preview {
    fn default() -> Self {
        glib::Object::builder().property("hexpand", true).property("vexpand", true).build()
    }
}

impl Preview {
    pub fn show(&self, p: Option<Rgb>) {
        let t = p.map(|p| gdk::MemoryTexture::new(p.width as i32, p.height as i32, gdk::MemoryFormat::R8g8b8, &glib::Bytes::from_owned(p.data), p.stride).upcast());
        self.imp().texture.replace(t);
        self.queue_draw();
    }

    pub fn set_mirror(&self, on: bool) {
        self.imp().mirror.set(on);
        self.queue_draw();
    }

    /// For a picture that is no mirror: nobody could read them.
    pub fn set_labels(&self, l: Vec<Label>) {
        self.imp().labels.replace(l);
        self.queue_draw();
    }

    /// The point of the picture that is here in the widget.
    pub fn point(&self, x: f64, y: f64) -> Option<(f32, f32)> {
        let t = self.imp().texture.borrow().clone()?;
        let (r, k) = placed(&t, self.width() as f32, self.height() as f32);
        Some(((x as f32 - r.x()) / k, (y as f32 - r.y()) / k))
    }

    pub fn has_picture(&self) -> bool {
        self.imp().texture.borrow().is_some()
    }
}
