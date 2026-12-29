//! One side of a meeting as a sound file that grows on disk, so a crash
//! loses nothing said before it.

use crate::voice::audio::RATE;
use std::{
    fs::File,
    io::{self, BufWriter, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    time::Instant,
};

/// Bytes in one second of 16-bit mono sound.
const SECOND: u64 = RATE as u64 * 2;
/// The bytes a WAV file starts with, before its sound.
const HEADER: u64 = 44;
/// How far a track may fall behind the clock before silence fills it: the
/// two tracks are read together, and each stops at times, as when a headset
/// comes or goes.
const BEHIND: u64 = SECOND / 4;

pub struct Track {
    path: PathBuf,
    file: BufWriter<File>,
    began: Instant,
    /// Bytes of sound written.
    written: u64,
}

impl Track {
    /// A track at `path` whose sound starts at `began`.
    pub fn create(path: PathBuf, began: Instant) -> io::Result<Self> {
        let mut file = BufWriter::new(File::create(&path)?);
        file.write_all(&header(0))?;
        Ok(Self {
            path,
            file,
            began,
            written: 0,
        })
    }

    /// Adds `pcm`, heard just now.
    pub fn push(&mut self, pcm: &[u8]) -> io::Result<()> {
        let length = u64::try_from(pcm.len()).unwrap_or(u64::MAX);
        let due = self.clock().saturating_sub(length);

        if due > self.written + BEHIND {
            self.silence(due - self.written)?;
        }

        self.file.write_all(pcm)?;
        self.written += length;
        Ok(())
    }

    /// Ends the track and says where it is.
    pub fn finish(mut self) -> io::Result<PathBuf> {
        self.file.flush()?;
        drop(self.file);
        mend(&self.path)?;
        Ok(self.path)
    }

    /// The bytes of sound there would be with none missing.
    fn clock(&self) -> u64 {
        let millis = u64::try_from(self.began.elapsed().as_millis()).unwrap_or(u64::MAX);
        millis.saturating_mul(SECOND) / 1000 / 2 * 2
    }

    fn silence(&mut self, bytes: u64) -> io::Result<()> {
        io::copy(&mut io::Read::take(io::repeat(0), bytes), &mut self.file)?;
        self.written += bytes;
        Ok(())
    }
}

/// Writes the sound's length into the file's header, which a track that was
/// cut off does not have.
pub fn mend(path: &Path) -> io::Result<()> {
    let mut file = File::options().write(true).open(path)?;
    let sound = file.metadata()?.len().saturating_sub(HEADER);
    file.seek(SeekFrom::Start(0))?;
    file.write_all(&header(sound))?;
    file.sync_all()
}

fn header(sound: u64) -> Vec<u8> {
    let sound = u32::try_from(sound).unwrap_or(u32::MAX - 36);
    let mut bytes = Vec::with_capacity(44);
    bytes.extend(b"RIFF");
    bytes.extend((36 + sound).to_le_bytes());
    bytes.extend(b"WAVEfmt ");
    bytes.extend(16u32.to_le_bytes());
    // Plain samples, one channel.
    bytes.extend(1u16.to_le_bytes());
    bytes.extend(1u16.to_le_bytes());
    bytes.extend(RATE.to_le_bytes());
    bytes.extend((RATE * 2).to_le_bytes());
    bytes.extend(2u16.to_le_bytes());
    bytes.extend(16u16.to_le_bytes());
    bytes.extend(b"data");
    bytes.extend(sound.to_le_bytes());
    bytes
}
