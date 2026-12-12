//! Writing Matroska files: JPEG pictures as they come, each with its own
//! time, and sound. A file that is cut off still plays up to the last second.

use std::fs::File;
use std::io::{self, Seek, SeekFrom, Write};

pub const RATE: u32 = 48000;

fn element(id: u32, body: &[u8]) -> Vec<u8> {
    let mut v: Vec<u8> = id.to_be_bytes().into_iter().skip_while(|b| *b == 0).collect();
    v.extend((1 << 56 | body.len() as u64).to_be_bytes());
    v.extend(body);
    v
}
fn number(id: u32, n: u64) -> Vec<u8> {
    element(id, &n.to_be_bytes())
}
fn float(id: u32, n: f64) -> Vec<u8> {
    element(id, &n.to_be_bytes())
}

pub struct Writer {
    file: File,
    /// where the contents of the segment start
    start: u64,
    index: u64,
    duration: u64,
    at: u64,
    cluster: Vec<u8>,
    cluster_time: u64,
    cues: Vec<u8>,
    last: u64,
}

impl Writer {
    pub fn create(mut file: File, width: u32, height: u32, sound: bool) -> io::Result<Writer> {
        let head = element(0x1a45dfa3, &[number(0x4286, 1), number(0x42f7, 1), number(0x42f2, 4), number(0x42f3, 8), element(0x4282, b"matroska"), number(0x4287, 4), number(0x4285, 2)].concat());
        // unknown length, until it is known
        let segment = [0x18, 0x53, 0x80, 0x67, 1, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff];
        let start = (head.len() + segment.len()) as u64;
        let index = start;
        let void = element(0xec, &vec![0; seek_head(0).len() - 9]);
        let app = element(0x4d80, b"splash-camera");
        let mut info = [number(0x2ad7b1, 1_000_000), app, element(0x5741, b"splash-camera")].concat();
        // the last eight bytes of it
        info.extend(float(0x4489, 0.0));
        let info = element(0x1549a966, &info);
        let duration = index + (void.len() + info.len()) as u64 - 8;
        let video = element(0xe0, &[number(0xb0, width as u64), number(0xba, height as u64)].concat());
        let mut tracks = element(0xae, &[number(0xd7, 1), number(0x73c5, 1), number(0x83, 1), number(0x9c, 0), element(0x86, b"V_MJPEG"), video].concat());
        if sound {
            let audio = element(0xe1, &[float(0xb5, RATE as f64), number(0x9f, 1), number(0x6264, 16)].concat());
            tracks.extend(element(0xae, &[number(0xd7, 2), number(0x73c5, 2), number(0x83, 2), number(0x9c, 0), element(0x86, b"A_PCM/INT/LIT"), audio].concat()));
        }
        let all = [head, segment.to_vec(), void, info, element(0x1654ae6b, &tracks)].concat();
        file.write_all(&all)?;
        Ok(Writer { file, start, index, duration, at: all.len() as u64, cluster: Vec::new(), cluster_time: 0, cues: Vec::new(), last: 0 })
    }

    pub fn picture(&mut self, ms: u64, jpeg: &[u8]) -> io::Result<()> {
        // a cluster a second, starting with a picture
        if self.cluster.is_empty() || ms >= self.cluster_time + 1000 {
            self.flush()?;
            self.cluster_time = ms;
            self.cluster = number(0xe7, ms);
            let position = element(0xb7, &[number(0xf7, 1), number(0xf1, self.at - self.start)].concat());
            self.cues.extend(element(0xbb, &[number(0xb3, ms), position].concat()));
        }
        self.block(1, ms, jpeg);
        Ok(())
    }

    /// Samples of 16 bits, one channel. Before the first picture there is
    /// nothing to put them with.
    pub fn sound(&mut self, ms: u64, samples: &[u8]) {
        if !self.cluster.is_empty() {
            self.block(2, ms, samples);
        }
    }

    fn block(&mut self, track: u8, ms: u64, data: &[u8]) {
        let t = (ms as i64 - self.cluster_time as i64).clamp(i16::MIN as i64, i16::MAX as i64) as i16;
        let [a, b] = t.to_be_bytes();
        // 0x80: a key frame, as all are
        self.cluster.extend(element(0xa3, &[&[0x80 | track, a, b, 0x80], data].concat()));
        self.last = self.last.max(ms);
    }

    fn flush(&mut self) -> io::Result<()> {
        if !self.cluster.is_empty() {
            let c = element(0x1f43b675, &std::mem::take(&mut self.cluster));
            self.file.write_all(&c)?;
            self.at += c.len() as u64;
        }
        Ok(())
    }

    /// The index, the length, the duration.
    pub fn finish(mut self) -> io::Result<()> {
        self.flush()?;
        let cues = self.at - self.start;
        let c = element(0x1c53bb6b, &self.cues);
        self.file.write_all(&c)?;
        let length = cues + c.len() as u64;
        self.file.seek(SeekFrom::Start(self.start - 8))?;
        self.file.write_all(&(1 << 56 | length).to_be_bytes())?;
        self.file.seek(SeekFrom::Start(self.index))?;
        self.file.write_all(&seek_head(cues))?;
        self.file.seek(SeekFrom::Start(self.duration))?;
        self.file.write_all(&(self.last as f64).to_be_bytes())?;
        self.file.sync_all()
    }
}

/// Says where the index is.
fn seek_head(cues: u64) -> Vec<u8> {
    element(0x114d9b74, &element(0x4dbb, &[element(0x53ab, &0x1c53bb6bu32.to_be_bytes()), number(0x53ac, cues)].concat()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// (id, where its contents start, contents), as written here
    fn parse(b: &[u8]) -> Vec<(u32, usize, &[u8])> {
        let (mut at, mut v) = (0, Vec::new());
        while at < b.len() {
            let n = b[at].leading_zeros() as usize + 1;
            let id = b[at..at + n].iter().fold(0, |i, b| i << 8 | *b as u32);
            let len = u64::from_be_bytes(b[at + n..at + n + 8].try_into().unwrap()) & !(1 << 56);
            let from = at + n + 8;
            at = from + len as usize;
            v.push((id, from, &b[from..at]));
        }
        v
    }

    #[test]
    fn a_film() {
        let p = std::env::temp_dir().join(format!("splash-camera-{}.mkv", std::process::id()));
        let mut w = Writer::create(File::create(&p).unwrap(), 640, 480, true).unwrap();
        w.sound(0, &[0; 100]);
        for i in 0..90 {
            w.picture(i * 33, &[i as u8; 50]).unwrap();
            w.sound(i * 33 + 5, &[7; 64]);
        }
        w.finish().unwrap();
        let b = std::fs::read(&p).unwrap();
        std::fs::remove_file(&p).unwrap();
        let top = parse(&b);
        assert_eq!(top.iter().map(|t| t.0).collect::<Vec<_>>(), [0x1a45dfa3, 0x18538067]);
        let inner = parse(top[1].2);
        assert_eq!(inner.iter().map(|t| t.0).collect::<Vec<_>>(), [0x114d9b74, 0x1549a966, 0x1654ae6b, 0x1f43b675, 0x1f43b675, 0x1f43b675, 0x1c53bb6b]);
        // the index is where the head says, and points at the clusters
        let n = |b: &[u8]| u64::from_be_bytes(b.try_into().unwrap()) as usize;
        assert_eq!(n(parse(parse(inner[0].2)[0].2)[1].2), inner[6].1 - 4 - 8);
        for (cue, cluster) in parse(inner[6].2).iter().zip(&inner[3..]) {
            assert_eq!(n(parse(parse(cue.2)[1].2)[1].2), cluster.1 - 4 - 8);
        }
        let duration = parse(inner[1].2).iter().find(|e| e.0 == 0x4489).unwrap().2;
        assert_eq!(f64::from_be_bytes(duration.try_into().unwrap()), (89 * 33 + 5) as f64);
        let blocks: usize = inner[3..6].iter().map(|c| parse(c.2).len() - 1).sum();
        assert_eq!(blocks, 180);
    }
}
