use std::{
    fs::File,
    io::{self, BufWriter, Seek, SeekFrom, Write},
    path::Path,
};

use ferrum_asset::sound::RATE;

/// Writes what both ears hear into a file that every program can play.
pub struct WavFile {
    file: BufWriter<File>,
    bytes: u32,
}

const HEADER: u32 = 44;

impl WavFile {
    pub fn create(path: &Path) -> io::Result<Self> {
        let mut wav = Self { file: BufWriter::new(File::create(path)?), bytes: 0 };
        wav.header()?;
        Ok(wav)
    }

    fn header(&mut self) -> io::Result<()> {
        let mut header = b"RIFF".to_vec();
        header.extend((HEADER - 8 + self.bytes).to_le_bytes());
        header.extend(b"WAVEfmt ");
        header.extend(16_u32.to_le_bytes());
        header.extend([1_u16, 2].map(u16::to_le_bytes).as_flattened());
        header.extend([RATE, RATE * 4].map(u32::to_le_bytes).as_flattened());
        header.extend([4_u16, 16].map(u16::to_le_bytes).as_flattened());
        header.extend(b"data");
        header.extend(self.bytes.to_le_bytes());
        self.file.write_all(&header)
    }

    pub fn write(&mut self, moments: &[[f32; 2]]) -> io::Result<()> {
        for x in moments.as_flattened() {
            self.file.write_all(&((x.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes())?;
        }
        self.bytes += moments.len() as u32 * 4;
        Ok(())
    }

    /// Only now it is known how long it is.
    pub fn finish(mut self) -> io::Result<()> {
        self.file.seek(SeekFrom::Start(0))?;
        self.header()?;
        self.file.flush()
    }
}
