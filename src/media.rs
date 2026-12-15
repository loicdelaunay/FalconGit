//! Visual comparison of images and video frames: decoding, pixel difference, changed
//! regions, and video access through the system's ffmpeg / ffprobe.

use anyhow::{anyhow, bail, Context, Result};
use std::path::{Path, PathBuf};

/// A decoded picture (straight, not premultiplied, RGBA).
#[derive(Clone)]
pub struct Picture {
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
    /// "PNG", "JPEG"... (empty for video frames)
    pub format: String,
}

impl Picture {
    pub fn pixel(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        if x >= self.w || y >= self.h {
            return None;
        }
        let i = ((y * self.w + x) * 4) as usize;
        Some([self.rgba[i], self.rgba[i + 1], self.rgba[i + 2], self.rgba[i + 3]])
    }
}

/// Decodes an image file (first frame of an animation).
pub fn decode_image(bytes: &[u8]) -> Result<Picture> {
    let format = image::guess_format(bytes).ok();
    let img = image::load_from_memory(bytes).context("cannot decode the image")?;
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    Ok(Picture { w, h, rgba: rgba.into_raw(), format: format.map(|f| format!("{f:?}").to_uppercase()).unwrap_or_default() })
}

/// Result of comparing two pictures aligned on their top-left corner.
pub struct PixelDiff {
    /// size of the compared area (the larger of both)
    pub w: u32,
    pub h: u32,
    /// visualization: changed pixels in color over a dimmed copy of the picture
    pub mask: Vec<u8>,
    pub changed: u64,
    pub total: u64,
    /// x, y, w, h of the smallest rectangle holding every change
    pub bbox: Option<[u32; 4]>,
    /// changed areas as rectangles (x, y, w, h), for highlighting
    pub regions: Vec<[u32; 4]>,
    /// largest channel difference found (0-255)
    pub max_delta: u8,
}

impl PixelDiff {
    pub fn ratio(&self) -> f64 {
        if self.total == 0 {
            0.0
        } else {
            self.changed as f64 / self.total as f64
        }
    }
}

/// Color of changed pixels in the difference view.
pub const CHANGED: [u8; 3] = [255, 40, 170];

/// Compares two pictures pixel by pixel. A pixel differs when a channel differs by more
/// than `tolerance`; fully transparent pixels are equal whatever their color.
pub fn pixel_diff(old: Option<&Picture>, new: Option<&Picture>, tolerance: u8) -> PixelDiff {
    let w = old.map_or(0, |p| p.w).max(new.map_or(0, |p| p.w));
    let h = old.map_or(0, |p| p.h).max(new.map_or(0, |p| p.h));
    let mut mask = vec![0u8; (w as usize) * (h as usize) * 4];
    // changed cells, merged into regions afterwards
    let cell = (w.max(h) / 80).max(4);
    let (cw, ch) = (w.div_ceil(cell).max(1), h.div_ceil(cell).max(1));
    let mut cells = vec![false; (cw * ch) as usize];
    let mut changed = 0u64;
    let mut max_delta = 0u8;
    let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0u32, 0u32);
    for y in 0..h {
        for x in 0..w {
            let a = old.and_then(|p| p.pixel(x, y));
            let b = new.and_then(|p| p.pixel(x, y));
            let (diff, delta) = match (a, b) {
                (Some(a), Some(b)) => {
                    if a[3] == 0 && b[3] == 0 {
                        (false, 0)
                    } else {
                        let d = (0..4).map(|i| a[i].abs_diff(b[i])).max().unwrap_or(0);
                        (d > tolerance, d)
                    }
                }
                (Some(p), None) | (None, Some(p)) => (p[3] > 0, 255),
                (None, None) => (false, 0),
            };
            let i = ((y * w + x) * 4) as usize;
            if diff {
                changed += 1;
                max_delta = max_delta.max(delta);
                mask[i..i + 4].copy_from_slice(&[CHANGED[0], CHANGED[1], CHANGED[2], 255]);
                cells[((y / cell) * cw + x / cell) as usize] = true;
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x);
                y1 = y1.max(y);
            } else {
                let p = b.or(a).unwrap_or([0, 0, 0, 0]);
                // dimmed grey copy, so the changes stand out where they are
                let lum = (p[0] as u32 * 299 + p[1] as u32 * 587 + p[2] as u32 * 114) / 1000;
                let g = (24 + lum * p[3] as u32 / 255 * 40 / 100) as u8;
                mask[i..i + 4].copy_from_slice(&[g, g, g, 255]);
            }
        }
    }
    let bbox = (changed > 0).then(|| [x0, y0, x1 - x0 + 1, y1 - y0 + 1]);
    let regions = merge_cells(&cells, cw, ch).into_iter().map(|[x, y, rw, rh]| {
        let (px, py) = (x * cell, y * cell);
        [px, py, (rw * cell).min(w - px), (rh * cell).min(h - py)]
    });
    PixelDiff { w, h, mask, changed, total: w as u64 * h as u64, bbox, regions: regions.collect(), max_delta }
}

/// Groups marked grid cells into rectangles (x, y, w, h in cells): cells closer than
/// `gap` empty cells belong to the same area, whose bounding box is returned.
fn merge_cells(cells: &[bool], cw: u32, ch: u32) -> Vec<[u32; 4]> {
    const GAP: i64 = 2;
    let mut seen = vec![false; cells.len()];
    let mut out = Vec::new();
    for start in 0..cells.len() {
        if !cells[start] || seen[start] {
            continue;
        }
        seen[start] = true;
        let mut stack = vec![start];
        let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
        while let Some(i) = stack.pop() {
            let (x, y) = ((i as u32 % cw) as i64, (i as u32 / cw) as i64);
            x0 = x0.min(x as u32);
            y0 = y0.min(y as u32);
            x1 = x1.max(x as u32);
            y1 = y1.max(y as u32);
            for dy in -GAP..=GAP {
                for dx in -GAP..=GAP {
                    let (nx, ny) = (x + dx, y + dy);
                    if nx < 0 || ny < 0 || nx >= cw as i64 || ny >= ch as i64 {
                        continue;
                    }
                    let j = (ny as u32 * cw + nx as u32) as usize;
                    if cells[j] && !seen[j] {
                        seen[j] = true;
                        stack.push(j);
                    }
                }
            }
        }
        out.push([x0, y0, x1 - x0 + 1, y1 - y0 + 1]);
    }
    out
}

// ------------------------------------------------------------------ video (ffmpeg)

/// ffmpeg: the configured path, else the one on the PATH.
pub fn find_ffmpeg(custom: &str) -> Option<PathBuf> {
    let custom = custom.trim();
    if !custom.is_empty() {
        let p = PathBuf::from(custom);
        return p.is_file().then_some(p);
    }
    find_on_path("ffmpeg")
}

/// ffprobe next to ffmpeg, else on the PATH.
pub fn find_ffprobe(ffmpeg: &Path) -> Option<PathBuf> {
    let name = if cfg!(windows) { "ffprobe.exe" } else { "ffprobe" };
    let sibling = ffmpeg.parent().map(|d| d.join(name));
    sibling.filter(|p| p.is_file()).or_else(|| find_on_path("ffprobe"))
}

fn find_on_path(program: &str) -> Option<PathBuf> {
    let exe = if cfg!(windows) { format!("{program}.exe") } else { program.to_string() };
    std::env::split_paths(&std::env::var_os("PATH")?).map(|d| d.join(&exe)).find(|p| p.is_file())
}

#[derive(Clone, Debug, Default)]
pub struct VideoInfo {
    pub duration: f64,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub codec: String,
    pub pix_fmt: String,
    pub bitrate: u64,
    pub frames: u64,
    pub audio: String,
    pub container: String,
}

fn ratio(s: &str) -> f64 {
    match s.split_once('/') {
        Some((a, b)) => {
            let (a, b) = (a.parse::<f64>().unwrap_or(0.0), b.parse::<f64>().unwrap_or(0.0));
            if b > 0.0 {
                a / b
            } else {
                0.0
            }
        }
        None => s.parse().unwrap_or(0.0),
    }
}

/// Reads the ffprobe JSON (`-show_format -show_streams`).
pub fn parse_probe(v: &serde_json::Value) -> VideoInfo {
    let num = |v: &serde_json::Value| v.as_str().and_then(|s| s.parse::<f64>().ok()).or_else(|| v.as_f64()).unwrap_or(0.0);
    let mut info = VideoInfo {
        duration: num(&v["format"]["duration"]),
        bitrate: num(&v["format"]["bit_rate"]) as u64,
        container: v["format"]["format_long_name"].as_str().or(v["format"]["format_name"].as_str()).unwrap_or_default().to_string(),
        ..Default::default()
    };
    for s in v["streams"].as_array().map(|a| a.as_slice()).unwrap_or_default() {
        match s["codec_type"].as_str() {
            Some("video") if info.codec.is_empty() => {
                info.codec = s["codec_name"].as_str().unwrap_or_default().to_string();
                info.width = s["width"].as_u64().unwrap_or(0) as u32;
                info.height = s["height"].as_u64().unwrap_or(0) as u32;
                info.fps = ratio(s["avg_frame_rate"].as_str().unwrap_or_default());
                if info.fps <= 0.0 {
                    info.fps = ratio(s["r_frame_rate"].as_str().unwrap_or_default());
                }
                info.pix_fmt = s["pix_fmt"].as_str().unwrap_or_default().to_string();
                info.frames = num(&s["nb_frames"]) as u64;
                if info.duration <= 0.0 {
                    info.duration = num(&s["duration"]);
                }
            }
            Some("audio") if info.audio.is_empty() => {
                let ch = s["channels"].as_u64().unwrap_or(0);
                let rate = num(&s["sample_rate"]) as u64;
                info.audio = format!("{} · {} Hz · {ch} ch", s["codec_name"].as_str().unwrap_or("?"), rate);
            }
            _ => {}
        }
    }
    info
}

pub fn probe(ffprobe: &Path, file: &Path) -> Result<VideoInfo> {
    let out = crate::git::cli::command(&ffprobe.to_string_lossy())
        .args(["-v", "error", "-print_format", "json", "-show_format", "-show_streams"])
        .arg(file)
        .output()
        .context("cannot run ffprobe")?;
    if !out.status.success() {
        bail!("ffprobe: {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    let v: serde_json::Value = serde_json::from_slice(&out.stdout)?;
    Ok(parse_probe(&v))
}

/// The frame shown at `t` seconds (None past the end of the video).
pub fn frame_at(ffmpeg: &Path, file: &Path, t: f64) -> Result<Option<Picture>> {
    let out = crate::git::cli::command(&ffmpeg.to_string_lossy())
        .args(["-v", "error", "-ss", &format!("{:.3}", t.max(0.0))])
        .arg("-i")
        .arg(file)
        .args(["-frames:v", "1", "-f", "image2pipe", "-c:v", "png", "-"])
        .output()
        .context("cannot run ffmpeg")?;
    if !out.status.success() {
        bail!("ffmpeg: {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    if out.stdout.is_empty() {
        return Ok(None);
    }
    let mut p = decode_image(&out.stdout)?;
    p.format.clear();
    Ok(Some(p))
}

/// Small frames sampled every `duration / n` seconds (`w` x `h` RGBA each).
fn sample_frames(ffmpeg: &Path, file: &Path, duration: f64, n: usize, w: u32, h: u32) -> Result<Vec<Vec<u8>>> {
    let rate = if duration > 0.0 { n as f64 / duration } else { 1.0 };
    let out = crate::git::cli::command(&ffmpeg.to_string_lossy())
        .args(["-v", "error", "-i"])
        .arg(file)
        .args(["-vf", &format!("fps={rate:.6},scale={w}:{h}:flags=area,format=rgba"), "-frames:v", &n.to_string(), "-f", "rawvideo", "-"])
        .output()
        .context("cannot run ffmpeg")?;
    if !out.status.success() {
        bail!("ffmpeg: {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    let size = (w * h * 4) as usize;
    Ok(out.stdout.chunks_exact(size).map(|c| c.to_vec()).collect())
}

/// How much each part of two videos differs: `n` samples over the longest duration, each
/// the share (0-1) of pixels that differ (1 where only one video has a frame).
pub fn scan_differences(ffmpeg: &Path, old: Option<&Path>, new: Option<&Path>, duration: f64, n: usize) -> Result<Vec<f32>> {
    const W: u32 = 96;
    const H: u32 = 54;
    let sample = |f: Option<&Path>| -> Result<Vec<Vec<u8>>> { f.map(|f| sample_frames(ffmpeg, f, duration, n, W, H)).unwrap_or(Ok(Vec::new())) };
    let (a, b) = (sample(old)?, sample(new)?);
    if a.is_empty() && b.is_empty() {
        return Err(anyhow!("no frame could be read"));
    }
    Ok((0..n)
        .map(|i| match (a.get(i), b.get(i)) {
            (Some(a), Some(b)) => {
                let px = a.chunks_exact(4).zip(b.chunks_exact(4)).filter(|(p, q)| (0..3).any(|c| p[c].abs_diff(q[c]) > 24)).count();
                px as f32 / (W * H) as f32
            }
            (None, None) => 0.0,
            _ => 1.0,
        })
        .collect())
}

/// Writes content to a temporary file named after its id (reused while it exists), for
/// tools that need a file.
pub fn temp_file(id: &str, ext: &str, bytes: &[u8]) -> Result<PathBuf> {
    let dir = temp_dir();
    std::fs::create_dir_all(&dir)?;
    let safe: String = id.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').take(80).collect();
    let p = dir.join(format!("{safe}.{ext}"));
    if p.metadata().map(|m| m.len() != bytes.len() as u64).unwrap_or(true) {
        std::fs::write(&p, bytes)?;
    }
    Ok(p)
}

fn temp_dir() -> PathBuf {
    std::env::temp_dir().join("falcongit-media")
}

/// Removes the temporary video copies (at start and exit).
pub fn clean_temp() {
    let _ = std::fs::remove_dir_all(temp_dir());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pic(w: u32, h: u32, f: impl Fn(u32, u32) -> [u8; 4]) -> Picture {
        let mut rgba = Vec::new();
        for y in 0..h {
            for x in 0..w {
                rgba.extend_from_slice(&f(x, y));
            }
        }
        Picture { w, h, rgba, format: String::new() }
    }

    #[test]
    fn pixel_difference() {
        let a = pic(100, 50, |_, _| [10, 20, 30, 255]);
        // a 10x5 block changed, plus a barely different pixel under the tolerance
        let b = pic(100, 50, |x, y| {
            if (60..70).contains(&x) && (20..25).contains(&y) {
                [200, 20, 30, 255]
            } else if x == 0 && y == 0 {
                [12, 20, 30, 255]
            } else {
                [10, 20, 30, 255]
            }
        });
        let d = pixel_diff(Some(&a), Some(&b), 4);
        assert_eq!(d.changed, 50);
        assert_eq!(d.bbox, Some([60, 20, 10, 5]));
        assert_eq!(d.max_delta, 190);
        assert!(!d.regions.is_empty());
        for r in &d.regions {
            // every region overlaps the changed block
            assert!(r[0] < 70 && r[0] + r[2] > 60 && r[1] < 25 && r[1] + r[3] > 20, "{r:?}");
        }
        assert_eq!(pixel_diff(Some(&a), Some(&b), 0).changed, 51);
        // transparent pixels are equal whatever their color
        let t1 = pic(4, 4, |_, _| [255, 0, 0, 0]);
        let t2 = pic(4, 4, |_, _| [0, 255, 0, 0]);
        assert_eq!(pixel_diff(Some(&t1), Some(&t2), 0).changed, 0);
        // a larger picture: the extra area counts as changed
        let c = pic(110, 50, |_, _| [10, 20, 30, 255]);
        let d = pixel_diff(Some(&a), Some(&c), 0);
        assert_eq!((d.w, d.changed), (110, 500));
        assert_eq!(d.bbox, Some([100, 0, 10, 50]));
    }

    #[test]
    fn cells_merge_into_areas() {
        // a 2x2 block and a column 1 cell apart: one area; a far block: another one
        let (cw, ch) = (12, 4);
        let mut cells = vec![false; 48];
        for (x, y) in [(0, 0), (1, 0), (0, 1), (1, 1), (3, 0), (3, 1), (3, 2), (10, 3), (11, 3)] {
            cells[y * 12 + x] = true;
        }
        let mut r = merge_cells(&cells, cw, ch);
        r.sort();
        assert_eq!(r, vec![[0, 0, 4, 3], [10, 3, 2, 1]]);
    }

    #[test]
    fn probe_json() {
        let v = serde_json::json!({
            "format": { "duration": "12.5", "bit_rate": "800000", "format_long_name": "QuickTime / MOV" },
            "streams": [
                { "codec_type": "video", "codec_name": "h264", "width": 1920, "height": 1080, "avg_frame_rate": "30000/1001", "pix_fmt": "yuv420p", "nb_frames": "375" },
                { "codec_type": "audio", "codec_name": "aac", "sample_rate": "48000", "channels": 2 }
            ]
        });
        let i = parse_probe(&v);
        assert_eq!((i.width, i.height, i.frames), (1920, 1080, 375));
        assert!((i.fps - 29.97).abs() < 0.01);
        assert_eq!(i.duration, 12.5);
        assert_eq!(i.audio, "aac · 48000 Hz · 2 ch");
    }
}
