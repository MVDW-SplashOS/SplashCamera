//! The microphone, through PipeWire's `pw-record`.

use crate::mkv::RATE;
use std::io::{BufReader, Read};
use std::process::{Child, Command, Stdio};

pub struct Microphone(Child);

impl Microphone {
    /// `got` gets samples of 16 bits, little end first, about 20 times a
    /// second. None when there is no recorder: then there is no sound.
    pub fn start(mut got: impl FnMut(&[u8]) + Send + 'static) -> Option<Microphone> {
        let mut child = Command::new("pw-record")
            .args(["--rate", &RATE.to_string(), "--channels", "1", "--format", "s16", "--media-category", "Capture", "--media-role", "Camera", "-"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let mut out = BufReader::new(child.stdout.take()?);
        std::thread::spawn(move || {
            let Some(big) = header(&mut out) else { return };
            let mut b = [0; RATE as usize * 2 / 20];
            while out.read_exact(&mut b).is_ok() {
                if big {
                    b.chunks_exact_mut(2).for_each(|s| s.swap(0, 1));
                }
                got(&b);
            }
        });
        Some(Microphone(child))
    }
}

impl Drop for Microphone {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// On a pipe it writes the format of Sun or a WAV file; get past the header.
/// Is the big end first?
fn header(r: &mut impl Read) -> Option<bool> {
    let mut read = |n: usize| {
        let mut b = vec![0; n];
        r.read_exact(&mut b).ok().map(|_| b)
    };
    let magic = read(4)?;
    let n = |b: &[u8], big: bool| {
        let b: [u8; 4] = b.try_into().unwrap();
        (if big { u32::from_be_bytes(b) } else { u32::from_le_bytes(b) }) as usize
    };
    match &magic[..] {
        m @ (b".snd" | b"dns.") => {
            let big = m == b".snd";
            let size = n(&read(4)?, big);
            read(size.clamp(8, 4096) - 8)?;
            Some(big)
        }
        b"RIFF" => {
            read(8)?;
            loop {
                let c = read(8)?;
                if c.starts_with(b"data") {
                    return Some(false);
                }
                read(n(&c[4..], false).min(4096))?;
            }
        }
        // no header: two samples less
        _ => Some(false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headers() {
        let left = |b: &[u8]| {
            let mut r = b;
            (header(&mut r), r.len())
        };
        let au = [b".snd".as_slice(), &28u32.to_be_bytes(), &[0xff; 4], &3u32.to_be_bytes(), &48000u32.to_be_bytes(), &1u32.to_be_bytes(), &[0; 4], b"abcd"].concat();
        assert_eq!(left(&au), (Some(true), 4));
        let wav = [b"RIFF\0\0\0\0WAVEfmt ".as_slice(), &16u32.to_le_bytes(), &[1; 16], b"data\xff\xff\xff\xff", b"abcdef"].concat();
        assert_eq!(left(&wav), (Some(false), 6));
        assert_eq!(left(&[1, 2, 3, 4, 5, 6]), (Some(false), 2));
        assert_eq!(left(b".snd"), (None, 0));
    }
}
