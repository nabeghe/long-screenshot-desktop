use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Sender};
use std::thread::{self, JoinHandle};

use crate::stitcher::{RgbFrame, StitchEvent, StreamingStitcher};

pub const MANIFEST: &str = "frames.txt";

pub fn save_png(path: &Path, frame: &RgbFrame) -> Result<(), String> {
    let file = File::create(path).map_err(|e| format!("Failed to create {}: {e}", path.display()))?;
    let writer = BufWriter::new(file);
    let mut encoder = png::Encoder::new(writer, frame.width as u32, frame.height as u32);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let mut png_writer = encoder
        .write_header()
        .map_err(|e| format!("PNG header error: {e}"))?;
    png_writer
        .write_image_data(&frame.data)
        .map_err(|e| format!("PNG write error: {e}"))
}

pub fn load_png(path: &Path) -> Result<RgbFrame, String> {
    let file = File::open(path).map_err(|e| format!("Failed to open {}: {e}", path.display()))?;
    let decoder = png::Decoder::new(file);
    let mut reader = decoder
        .read_info()
        .map_err(|e| format!("PNG decode error: {e}"))?;
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let info = reader
        .next_frame(&mut buf)
        .map_err(|e| format!("PNG frame error: {e}"))?;
    let raw = &buf[..info.buffer_size()];
    let w = info.width as usize;
    let h = info.height as usize;

    let rgb = match info.color_type {
        png::ColorType::Rgb => raw.to_vec(),
        png::ColorType::Rgba => {
            let mut out = Vec::with_capacity(w * h * 3);
            for px in raw.as_chunks::<4>().0 {
                out.extend_from_slice(&px[..3]);
            }
            out
        }
        png::ColorType::Grayscale => {
            let mut out = Vec::with_capacity(w * h * 3);
            for &g in raw {
                out.extend_from_slice(&[g, g, g]);
            }
            out
        }
        other => return Err(format!("Unsupported PNG color type: {other:?}")),
    };
    Ok(RgbFrame::new(w, h, rgb))
}

/// Writes every frame fed to the stitcher into a new directory as deduplicated PNGs plus `frames.txt`.
pub struct FrameRecorder {
    directory: PathBuf,
    manifest: Vec<String>,
    last_frame: Option<RgbFrame>,
    last_name: Option<String>,
    next_index: usize,
    tx: Option<Sender<(PathBuf, RgbFrame)>>,
    writer_handle: Option<JoinHandle<()>>,
}

impl FrameRecorder {
    pub fn new(directory: impl AsRef<Path>) -> Result<Self, String> {
        let dir = directory.as_ref().to_path_buf();
        if dir.exists() {
            return Err(format!("Recording directory already exists: {}", dir.display()));
        }
        fs::create_dir_all(&dir)
            .map_err(|e| format!("Failed to create {}: {e}", dir.display()))?;

        let (tx, rx) = mpsc::channel::<(PathBuf, RgbFrame)>();
        let writer_handle = thread::spawn(move || {
            while let Ok((path, frame)) = rx.recv() {
                let _ = save_png(&path, &frame);
            }
        });

        Ok(Self {
            directory: dir,
            manifest: Vec::new(),
            last_frame: None,
            last_name: None,
            next_index: 0,
            tx: Some(tx),
            writer_handle: Some(writer_handle),
        })
    }

    pub fn add(&mut self, frame: &RgbFrame) {
        if let (Some(prev), Some(name)) = (&self.last_frame, &self.last_name) {
            if prev == frame {
                self.manifest.push(name.clone());
                return;
            }
        }
        let name = format!("frame_{:04}.png", self.next_index);
        self.next_index += 1;
        let path = self.directory.join(&name);
        if let Some(tx) = &self.tx {
            let _ = tx.send((path, frame.clone()));
        }
        self.manifest.push(name.clone());
        self.last_name = Some(name);
        self.last_frame = Some(frame.clone());
    }

    pub fn close(mut self) -> Result<(), String> {
        drop(self.tx.take());
        if let Some(handle) = self.writer_handle.take() {
            let _ = handle.join();
        }
        let manifest_path = self.directory.join(MANIFEST);
        let mut f = File::create(&manifest_path)
            .map_err(|e| format!("Failed to write {}: {e}", manifest_path.display()))?;
        for name in &self.manifest {
            writeln!(f, "{name}").map_err(|e| format!("Manifest write error: {e}"))?;
        }
        Ok(())
    }
}

/// Feed a recorded session to a fresh stitcher. Returns the stitcher and the event of every frame after the first.
pub fn replay(
    directory: impl AsRef<Path>,
    tolerance: f64,
) -> Result<(StreamingStitcher, Vec<StitchEvent>), String> {
    let dir = directory.as_ref();
    let manifest_path = dir.join(MANIFEST);
    let content = fs::read_to_string(&manifest_path)
        .map_err(|e| format!("Failed to read {}: {e}", manifest_path.display()))?;
    let names: Vec<&str> = content.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    if names.is_empty() {
        return Err("Recorded session manifest is empty".to_string());
    }

    let mut cache: HashMap<String, RgbFrame> = HashMap::new();
    let mut load_cached = |name: &str| -> Result<RgbFrame, String> {
        if let Some(f) = cache.get(name) {
            return Ok(f.clone());
        }
        let f = load_png(&dir.join(name))?;
        cache.insert(name.to_string(), f.clone());
        Ok(f)
    };

    let first = load_cached(names[0])?;
    let mut stitcher = StreamingStitcher::new(first);
    let mut events = Vec::with_capacity(names.len().saturating_sub(1));

    for &name in &names[1..] {
        let frame = load_cached(name)?;
        events.push(stitcher.process_frame_with(frame, tolerance, 2).event);
    }
    stitcher.flush_pending();
    Ok((stitcher, events))
}
