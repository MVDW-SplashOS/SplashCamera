//! The text the camera sees, in another language: read and translated by a
//! thread of its own, on this computer.

use crate::picture::Rgb;
use splash_translate_ui::translate::live::Steady;
use splash_translate_ui::translate::{ocr, Found, Translator};
use splash_translate_ui::{Bar, AUTO};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How large the longest side is that is read: live, and when the picture
/// is held and there is time.
const LIVE: usize = 960;
const HELD: usize = 1600;

pub struct Live {
    pub bar: Rc<Bar>,
    steady: RefCell<Steady>,
    busy: Cell<bool>,
    /// raised when what is being read is not wanted any more
    turn: Cell<u32>,
    /// what it was written in, when that is to be found out
    last: Cell<Option<&'static str>>,
    /// not before this: the computer has other things to do as well
    rest: Cell<Option<Instant>>,
}

impl Live {
    pub fn new() -> Rc<Live> {
        let bar = Bar::new(Arc::new(Translator::default()), true);
        Rc::new(Live { bar, steady: RefCell::default(), busy: Cell::new(false), turn: Cell::new(0), last: Cell::new(None), rest: Cell::new(None) })
    }

    /// Begin again: another language, another camera, or not at all.
    pub fn clear(&self) {
        self.turn.set(self.turn.get() + 1);
        self.steady.borrow_mut().clear();
        self.last.set(None);
        self.rest.set(None);
    }

    /// Whether it can take a picture now.
    pub fn free(&self) -> bool {
        !self.busy.get() && self.rest.get().is_none_or(|t| Instant::now() >= t) && self.bar.ready()
    }

    /// Reads it. None when it was cleared meanwhile.
    pub async fn read(&self, p: Rgb, held: bool) -> Option<Result<Vec<Found>, String>> {
        let (turn, last, (from, to), t) = (self.turn.get(), self.last.get(), self.bar.languages(), self.bar.translator.clone());
        self.busy.set(true);
        let began = Instant::now();
        let r = gtk::gio::spawn_blocking(move || {
            let p = ocr::Picture { width: p.width, height: p.height, stride: p.stride, data: &p.data };
            let most = if held { HELD } else { LIVE };
            if from == AUTO { t.see_any(last, &to, &p, most) } else { t.see(&from, &to, &p, most).map(|r| (None, r)) }
        })
        .await
        .unwrap_or_else(|_| Err("Translating did not work".into()));
        self.busy.set(false);
        self.rest.set(Some(Instant::now() + (began.elapsed() / 2).max(Duration::from_millis(60))));
        if self.turn.get() != turn {
            return None;
        }
        Some(r.map(|(language, found)| {
            self.last.set(language.or(last));
            if held { found } else { self.steady.borrow_mut().next(found) }
        }))
    }
}
