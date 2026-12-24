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
    /// how the picture looked that was read, and when that was
    seen: RefCell<Option<(Vec<u8>, Instant)>>,
}

/// The brightness of the parts of a picture: enough to see that something
/// moved, too coarse for the noise of a camera.
fn glance(p: &Rgb) -> Vec<u8> {
    const ACROSS: usize = 48;
    const DOWN: usize = 27;
    let mut all = Vec::with_capacity(ACROSS * DOWN);
    for j in 0..DOWN {
        for i in 0..ACROSS {
            let (x0, x1) = (i * p.width / ACROSS, (i + 1) * p.width / ACROSS);
            let (mut sum, mut n) = (0u32, 0u32);
            for y in (j * p.height / DOWN..(j + 1) * p.height / DOWN).step_by(3) {
                for x in (x0..x1).step_by(3) {
                    // green is most of it
                    sum += p.data[y * p.stride + x * 3 + 1] as u32;
                    n += 1;
                }
            }
            all.push((sum / n.max(1)) as u8);
        }
    }
    all
}

/// Whether these are of the same thing.
fn alike(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.abs_diff(*b) <= 6)
}

impl Live {
    pub fn new() -> Rc<Live> {
        let bar = Bar::new(Arc::new(Translator::default()), true);
        Rc::new(Live { bar, steady: RefCell::default(), busy: Cell::new(false), turn: Cell::new(0), last: Cell::new(None), rest: Cell::new(None), seen: RefCell::default() })
    }

    /// Begin again: another language, another camera, or not at all.
    pub fn clear(&self) {
        self.turn.set(self.turn.get() + 1);
        self.steady.borrow_mut().clear();
        self.last.set(None);
        self.rest.set(None);
        self.seen.take();
    }

    /// Whether it can take a picture now.
    pub fn free(&self) -> bool {
        !self.busy.get() && self.rest.get().is_none_or(|t| Instant::now() >= t) && self.bar.ready()
    }

    /// Whether reading this one tells something new. A still picture is read
    /// now and then all the same: it may have become sharp.
    pub fn new_to(&self, p: &Rgb) -> bool {
        self.seen.borrow().as_ref().is_none_or(|(g, at)| at.elapsed() > Duration::from_secs(3) || !alike(g, &glance(p)))
    }

    /// Reads it. None when it was cleared meanwhile.
    pub async fn read(&self, p: Rgb, held: bool) -> Option<Result<Vec<Found>, String>> {
        let (turn, last, (from, to), t) = (self.turn.get(), self.last.get(), self.bar.languages(), self.bar.translator.clone());
        self.busy.set(true);
        let began = Instant::now();
        self.seen.replace(Some((glance(&p), began)));
        let r = gtk::gio::spawn_blocking(move || {
            let p = ocr::Picture { width: p.width, height: p.height, stride: p.stride, data: &p.data };
            let most = if held { HELD } else { LIVE };
            if from == AUTO { t.see_any(last, &to, &p, most) } else { t.see(&from, &to, &p, most).map(|r| (None, r)) }
        })
        .await
        .unwrap_or_else(|_| Err("Translating did not work".into()));
        self.busy.set(false);
        self.rest.set(Some(Instant::now() + (began.elapsed()).max(Duration::from_millis(60))));
        if self.turn.get() != turn {
            return None;
        }
        Some(r.map(|(language, found)| {
            self.last.set(language.or(last));
            if held { found } else { self.steady.borrow_mut().next(found) }
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sees_what_moved() {
        let p = |noise: u8, sign: usize| Rgb { width: 640, height: 360, stride: 1924, data: (0..360 * 1924).map(|i| if (sign..sign + 40).contains(&(i % 1924 / 3)) && i / 1924 < 40 { 20 } else { 200 + (i * 7 % 5) as u8 * noise }).collect() };
        let g = glance(&p(1, 100));
        assert_eq!(g.len(), 48 * 27);
        // noise is nothing, a small thing somewhere else is
        assert!(alike(&g, &glance(&p(2, 100))));
        assert!(!alike(&g, &glance(&p(1, 130))));
        assert!(!alike(&g, &[]));
        // smaller than the grid
        glance(&Rgb { width: 8, height: 8, stride: 24, data: vec![9; 192] });
    }
}
