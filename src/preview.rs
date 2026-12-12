//! The picture of the camera, as a mirror if wanted.

use crate::picture::Rgb;
use gtk::{gdk, glib, graphene, gsk, prelude::*, subclass::prelude::*};
use std::cell::{Cell, RefCell};

#[derive(Default)]
pub struct Imp {
    texture: RefCell<Option<gdk::Texture>>,
    mirror: Cell<bool>,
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
        let k = (width / t.width() as f32).min(height / t.height() as f32);
        let (tw, th) = (t.width() as f32 * k, t.height() as f32 * k);
        let r = graphene::Rect::new((width - tw) / 2.0, (height - th) / 2.0, tw, th);
        if self.mirror.get() {
            s.translate(&graphene::Point::new(width, 0.0));
            s.scale(-1.0, 1.0);
        }
        s.push_rounded_clip(&gsk::RoundedRect::from_rect(r, 12.0));
        s.append_texture(&t, &r);
        s.pop();
    }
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

    pub fn has_picture(&self) -> bool {
        self.imp().texture.borrow().is_some()
    }
}
