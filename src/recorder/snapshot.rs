use crate::config::{SnapshotConfig, SnapshotFormat};
use crate::recorder::filename::{FilenameContext, resolve_unique_output_path};
use crate::video::VideoFrame;
use crate::video::convert::frame_to_rgb24;
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngEncoder;
use image::{ColorType, ImageEncoder};
use std::fs::{self, File};
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum SnapshotError {
    #[error("No video frame available to capture snapshot")]
    NoFrame,
    #[error("Invalid frame dimensions {0}x{1}")]
    InvalidDimensions(u32, u32),
    #[error("I/O error writing snapshot '{path}': {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("Image encoding error: {0}")]
    Encode(#[from] image::ImageError),
}

pub fn save_snapshot_to_path(
    frame: &VideoFrame,
    path: &Path,
    format: SnapshotFormat,
    jpeg_quality: u8,
) -> Result<PathBuf, SnapshotError> {
    if frame.width == 0 || frame.height == 0 {
        return Err(SnapshotError::InvalidDimensions(frame.width, frame.height));
    }
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|source| SnapshotError::Io {
                path: parent.to_path_buf(),
                source,
            })?;
        }
    }

    let rgb = frame_to_rgb24(frame);
    let file = File::create(path).map_err(|source| SnapshotError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let writer = BufWriter::new(file);

    match format {
        SnapshotFormat::Png => {
            let encoder = PngEncoder::new(writer);
            encoder.write_image(&rgb, frame.width, frame.height, ColorType::Rgb8.into())?;
        }
        SnapshotFormat::Jpeg => {
            let mut encoder = JpegEncoder::new_with_quality(writer, jpeg_quality.clamp(1, 100));
            encoder.encode(&rgb, frame.width, frame.height, ColorType::Rgb8.into())?;
        }
    }

    Ok(path.to_path_buf())
}

pub fn save_snapshot(
    frame: &VideoFrame,
    device_name: &str,
    fps: f32,
    cfg: &SnapshotConfig,
) -> Result<PathBuf, SnapshotError> {
    let ext = match cfg.format {
        SnapshotFormat::Png => "png",
        SnapshotFormat::Jpeg => "jpg",
    };
    let ctx = FilenameContext {
        device_name,
        width: frame.width,
        height: frame.height,
        fps,
        now: None,
    };
    let path = resolve_unique_output_path(&cfg.output_dir, &cfg.filename_template, &ctx, ext);
    save_snapshot_to_path(frame, &path, cfg.format, cfg.jpeg_quality)
}
