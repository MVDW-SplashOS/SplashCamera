//! The thread that keeps the camera going: pictures to the window, to files
//! and into films.

use crate::mkv::{Writer, RATE};
use crate::picture::{self, Rgb};
use crate::sound::Microphone;
use crate::v4l::{Capture, Mode, Pixels};
use async_channel::{Receiver, Sender};
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub enum Event {
    Picture(Rgb),
    /// a photo was saved, or not
    Photo(io::Result<PathBuf>),
    /// the film stopped by itself: a full disk
    FilmFailed(io::Error),
    /// the camera is gone, or never started
    Lost(io::Error),
}

struct Film {
    writer: Writer,
    began: Instant,
    /// when the first sample was made, and how many came since
    heard: Option<(u64, u64)>,
}

#[derive(Default)]
struct Shared {
    stop: AtomicBool,
    photo: Mutex<Option<PathBuf>>,
    start: Mutex<Option<(File, bool)>>,
    film: Arc<Mutex<Option<Film>>>,
}

pub struct Stream {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl Stream {
    pub fn start(camera: &Path) -> (Stream, Receiver<Event>) {
        // two: when the window is busy, pictures are left out
        let (tx, rx) = async_channel::bounded(2);
        let shared = Arc::new(Shared::default());
        let (s, p) = (shared.clone(), camera.to_path_buf());
        let thread = std::thread::spawn(move || {
            if let Err(e) = run(&p, &s, &tx) {
                let _ = tx.send_blocking(Event::Lost(e));
            }
        });
        (Stream { shared, thread: Some(thread) }, rx)
    }

    /// The next picture goes into this folder.
    pub fn photo(&self, dir: PathBuf) {
        *self.shared.photo.lock().unwrap() = Some(dir);
    }

    /// The file is there at once, so a problem shows at once.
    pub fn film(&self, dir: &Path, sound: bool) -> io::Result<PathBuf> {
        let (f, p) = create(dir, "mkv")?;
        *self.shared.start.lock().unwrap() = Some((f, sound));
        Ok(p)
    }

    /// The film ends here; what is returned writes the rest of the file, which
    /// can take a moment.
    pub fn stop_film(&self) -> impl FnOnce() -> io::Result<()> + Send + 'static {
        self.shared.start.lock().unwrap().take();
        let film = self.shared.film.lock().unwrap().take();
        move || film.map_or(Ok(()), |f| f.writer.finish())
    }
}

impl Drop for Stream {
    /// Waits for the camera to be off: the next one may be the same.
    fn drop(&mut self) {
        self.shared.stop.store(true, Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        let _ = self.stop_film()();
    }
}

/// Where the pictures come from.
enum Source {
    Camera(Capture),
    /// not a camera: a file, read again for every picture
    File(PathBuf),
}

impl Source {
    fn open(path: &Path) -> io::Result<(Source, Mode, usize)> {
        if path.is_file() {
            // the size is in the file
            return Ok((Source::File(path.into()), Mode { pixels: Pixels::Mjpeg, width: 0, height: 0, fps: 20.0 }, 0));
        }
        let c = Capture::start(path)?;
        let (mode, stride) = (c.mode, c.stride);
        Ok((Source::Camera(c), mode, stride))
    }

    fn next(&mut self) -> io::Result<Option<Vec<u8>>> {
        match self {
            Source::Camera(c) => c.next(200, |b| b.to_vec()),
            Source::File(p) => {
                std::thread::sleep(Duration::from_millis(50));
                std::fs::read(p).map(Some)
            }
        }
    }
}

fn run(path: &Path, s: &Shared, tx: &Sender<Event>) -> io::Result<()> {
    let (mut c, mode, stride) = Source::open(path)?;
    let mut seen = Instant::now();
    let mut microphone = None;
    while !s.stop.load(Relaxed) {
        // out of the camera's memory first: it needs that back
        let raw = c.next()?;
        let Some(raw) = raw else {
            // some need a while to start
            if seen.elapsed() > Duration::from_secs(8) {
                return Err(io::Error::new(io::ErrorKind::TimedOut, "no pictures come from it"));
            }
            continue;
        };
        seen = Instant::now();
        let want = s.photo.lock().unwrap().take();
        let start = s.start.lock().unwrap().take();
        let filming = start.is_some() || s.film.lock().unwrap().is_some();
        // nobody is looking, nobody waits
        if tx.is_full() && want.is_none() && !filming {
            continue;
        }
        let Some(rgb) = picture::decode(&mode, stride, &raw) else {
            // the next one then
            if let Some(w) = want {
                s.photo.lock().unwrap().get_or_insert(w);
            }
            if let Some(f) = start {
                s.start.lock().unwrap().get_or_insert(f);
            }
            continue;
        };
        // a camera's own JPEG is kept as it is
        let file = |quality| match mode.pixels {
            Pixels::Mjpeg => Some(picture::whole_jpeg(&raw).into_owned()),
            _ => picture::jpeg(&rgb, quality),
        };
        if let Some(dir) = want {
            let r = save(&dir, &file(93).unwrap_or_default());
            let _ = tx.send_blocking(Event::Photo(r));
        }
        if let Some((f, sound)) = start {
            let writer = Writer::create(f, rgb.width as u32, rgb.height as u32, sound);
            match writer {
                Ok(writer) => {
                    *s.film.lock().unwrap() = Some(Film { writer, began: Instant::now(), heard: None });
                    microphone = sound.then(|| listen(&s.film)).flatten();
                }
                Err(e) => {
                    let _ = tx.send_blocking(Event::FilmFailed(e));
                }
            }
        }
        if filming {
            let jpeg = file(85).unwrap_or_default();
            let mut film = s.film.lock().unwrap();
            if let Some(f) = film.as_mut() {
                let ms = f.began.elapsed().as_millis() as u64;
                if let Err(e) = f.writer.picture(ms, &jpeg) {
                    film.take();
                    drop(film);
                    let _ = tx.send_blocking(Event::FilmFailed(e));
                }
            }
        } else {
            microphone = None;
        }
        let _ = tx.try_send(Event::Picture(rgb));
    }
    drop(microphone);
    Ok(())
}

fn listen(film: &Arc<Mutex<Option<Film>>>) -> Option<Microphone> {
    let film = film.clone();
    Microphone::start(move |b| {
        if let Some(f) = film.lock().unwrap().as_mut() {
            let n = b.len() as u64 / 2;
            let now = f.began.elapsed().as_millis() as u64;
            // counted from the first: the clock of the sound is its samples
            let (from, count) = f.heard.get_or_insert((now.saturating_sub(n * 1000 / RATE as u64), 0));
            let ms = *from + *count * 1000 / RATE as u64;
            *count += n;
            f.writer.sound(ms, b);
        }
    })
}

/// A new file, named after the time.
fn create(dir: &Path, extension: &str) -> io::Result<(File, PathBuf)> {
    std::fs::create_dir_all(dir)?;
    let now = gtk::glib::DateTime::now_local().and_then(|t| t.format("%Y-%m-%d %H.%M.%S")).map_err(|_| io::Error::other("what time is it?"))?;
    for i in 1..1000 {
        let p = dir.join(if i == 1 { format!("{now}.{extension}") } else { format!("{now} ({i}).{extension}") });
        match OpenOptions::new().write(true).create_new(true).open(&p) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            r => return r.map(|f| (f, p)),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

fn save(dir: &Path, jpeg: &[u8]) -> io::Result<PathBuf> {
    if jpeg.is_empty() {
        return Err(io::Error::other("the picture is damaged"));
    }
    let (mut f, p) = create(dir, "jpg")?;
    if let Err(e) = f.write_all(jpeg).and_then(|_| f.sync_all()) {
        let _ = std::fs::remove_file(&p);
        return Err(e);
    }
    Ok(p)
}
