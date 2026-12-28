//! Audio file processing utilities.
//!
//! This module provides functions to convert audio files to MP3 format using ffmpeg.

use crate::{config::Config, AppError, Result};
use std::path::{Path, PathBuf};
use tokio::process::Command;

/// Supported audio file extensions that can be converted to MP3.
pub const SUPPORTED_AUDIO_EXTENSIONS: &[&str] = &[
    "mp3", "wav", "aiff", "aif", "ogg", "flac", "m4a", "aac", "opus", "wma", "webm",
];

/// Check if a file extension is a supported audio format.
pub fn is_supported_audio_format(filename: &str) -> bool {
    let ext = Path::new(filename)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    SUPPORTED_AUDIO_EXTENSIONS.contains(&ext.as_str())
}

/// Check if a file is already in MP3 format.
pub fn is_mp3(filename: &str) -> bool {
    let ext = Path::new(filename)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    ext == "mp3"
}

/// Convert audio data to MP3 format using ffmpeg.
///
/// Returns the converted MP3 data. If the input is already MP3, it's returned as-is
/// (though it may still be re-encoded for consistency).
///
/// # Arguments
/// * `data` - The raw audio file bytes
/// * `original_filename` - The original filename (used to determine input format)
/// * `config` - Application config with ffmpeg settings
///
/// # Returns
/// * `Ok(Vec<u8>)` - The MP3 encoded audio data
/// * `Err(AppError)` - If conversion fails
pub async fn convert_to_mp3(
    data: &[u8],
    original_filename: &str,
    config: &Config,
) -> Result<Vec<u8>> {
    // Create temporary files for input and output
    let temp_dir = std::env::temp_dir();
    let unique_id = uuid::Uuid::new_v4().to_string();

    let input_ext = Path::new(original_filename)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("bin");

    let input_path = temp_dir.join(format!("audio_input_{}.{}", unique_id, input_ext));
    let output_path = temp_dir.join(format!("audio_output_{}.mp3", unique_id));

    // Write input data to temp file
    tokio::fs::write(&input_path, data)
        .await
        .map_err(|e| AppError::Internal(format!("Failed to write temp input file: {}", e)))?;

    // Run ffmpeg to convert to MP3
    // -i: input file
    // -vn: no video
    // -acodec libmp3lame: use LAME MP3 encoder
    // -ab: bitrate (from config, e.g., "192k", "256k", "320k")
    // -ar: sample rate (from config, e.g., 44100, 48000)
    // -y: overwrite output file
    let sample_rate_str = config.ffmpeg_mp3_sample_rate.to_string();
    let output = Command::new("ffmpeg")
        .args([
            "-i",
            input_path.to_str().unwrap(),
            "-vn",
            "-acodec",
            "libmp3lame",
            "-ab",
            &config.ffmpeg_mp3_bitrate,
            "-ar",
            &sample_rate_str,
            "-y",
            output_path.to_str().unwrap(),
        ])
        .output()
        .await
        .map_err(|e| {
            AppError::Internal(format!("Failed to run ffmpeg (is it installed?): {}", e))
        })?;

    // Clean up input file
    let _ = tokio::fs::remove_file(&input_path).await;

    if !output.status.success() {
        // Clean up output file if it exists
        let _ = tokio::fs::remove_file(&output_path).await;

        let stderr = String::from_utf8_lossy(&output.stderr);
        tracing::error!("ffmpeg conversion failed: {}", stderr);
        return Err(AppError::Internal(format!(
            "Audio conversion failed: {}",
            stderr.lines().last().unwrap_or("Unknown error")
        )));
    }

    // Read the converted MP3 data
    let mp3_data = tokio::fs::read(&output_path)
        .await
        .map_err(|e| AppError::Internal(format!("Failed to read converted audio: {}", e)))?;

    // Clean up output file
    let _ = tokio::fs::remove_file(&output_path).await;

    tracing::debug!(
        "Converted {} ({} bytes) to MP3 ({} bytes)",
        original_filename,
        data.len(),
        mp3_data.len()
    );

    Ok(mp3_data)
}

/// Transcode an on-disk audio file to a temporary MP3 file and return its path.
///
/// Unlike [`convert_to_mp3`] (which works on in-memory bytes), this streams
/// file→file through ffmpeg, so a multi-hour show never doubles in RAM. Uses the
/// same LAME settings (`ffmpeg_mp3_bitrate`/`ffmpeg_mp3_sample_rate`). The caller
/// owns the returned temp file and must delete it after use.
pub async fn convert_file_to_mp3(input_path: &Path, config: &Config) -> Result<PathBuf> {
    let input_str = input_path
        .to_str()
        .ok_or_else(|| AppError::Internal("Invalid input path encoding".to_string()))?;
    let output_path =
        std::env::temp_dir().join(format!("shows_archive_{}.mp3", uuid::Uuid::new_v4()));
    let sample_rate_str = config.ffmpeg_mp3_sample_rate.to_string();

    let output = Command::new("ffmpeg")
        .args([
            "-i",
            input_str,
            "-vn",
            "-acodec",
            "libmp3lame",
            "-ab",
            &config.ffmpeg_mp3_bitrate,
            "-ar",
            &sample_rate_str,
            "-y",
            output_path.to_str().unwrap(),
        ])
        .output()
        .await
        .map_err(|e| {
            AppError::Internal(format!("Failed to run ffmpeg (is it installed?): {}", e))
        })?;

    if !output.status.success() {
        let _ = tokio::fs::remove_file(&output_path).await;
        let stderr = String::from_utf8_lossy(&output.stderr);
        tracing::error!("ffmpeg file conversion failed: {}", stderr);
        return Err(AppError::Internal(format!(
            "Audio conversion failed: {}",
            stderr.lines().last().unwrap_or("Unknown error")
        )));
    }

    Ok(output_path)
}

/// Get the duration of an audio file in milliseconds using ffprobe.
///
/// Uses ffprobe to extract the duration from the audio file's metadata or by
/// decoding if necessary.
///
/// # Arguments
/// * `path` - Path to the audio file
///
/// # Returns
/// * `Ok(u64)` - Duration in milliseconds
/// * `Err(AppError)` - If ffprobe fails or duration cannot be parsed
pub async fn get_duration<P: AsRef<Path>>(path: P) -> Result<u64> {
    let path = path.as_ref();
    let path_str = path
        .to_str()
        .ok_or_else(|| AppError::Internal("Invalid path encoding".to_string()))?;

    // First try: Get duration from format header (fast, works for most files)
    let output = Command::new("ffprobe")
        .args([
            "-v",
            "quiet",
            "-show_entries",
            "format=duration",
            "-of",
            "csv=p=0",
            path_str,
        ])
        .output()
        .await
        .map_err(|e| {
            AppError::Internal(format!("Failed to run ffprobe (is it installed?): {}", e))
        })?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        tracing::error!("ffprobe failed for {}: {}", path.display(), stderr);
        return Err(AppError::Internal(format!(
            "Failed to get audio duration: {}",
            stderr.lines().last().unwrap_or("Unknown error")
        )));
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let duration_str = stdout.trim();

    // If format duration is available, use it
    if !duration_str.is_empty() && duration_str != "N/A" {
        if let Ok(duration_secs) = duration_str.parse::<f64>() {
            let duration_ms = (duration_secs * 1000.0).round() as u64;
            tracing::debug!(
                "Audio duration for {} (from format): {} ms ({:.2} s)",
                path.display(),
                duration_ms,
                duration_secs
            );
            return Ok(duration_ms);
        }
    }

    // Fallback: For streaming WebM files without duration header,
    // get the last packet timestamp (slower but works for all valid files)
    tracing::debug!(
        "Duration not in format header for {}, scanning packets...",
        path.display()
    );

    let output = Command::new("ffprobe")
        .args([
            "-v",
            "quiet",
            "-select_streams",
            "a:0",
            "-show_entries",
            "packet=pts_time",
            "-of",
            "csv=p=0",
            path_str,
        ])
        .output()
        .await
        .map_err(|e| AppError::Internal(format!("Failed to run ffprobe packet scan: {}", e)))?;

    if !output.status.success() {
        return Err(AppError::Internal(format!(
            "Failed to scan packets for duration: {}",
            String::from_utf8_lossy(&output.stderr)
        )));
    }

    let stdout = String::from_utf8_lossy(&output.stdout);

    // Get the last valid timestamp from packet scan
    let last_pts = stdout
        .lines()
        .filter_map(|line| line.trim().parse::<f64>().ok())
        .next_back();

    match last_pts {
        Some(duration_secs) => {
            // Add a small buffer for the last packet's duration (~20ms for Opus)
            let duration_ms = ((duration_secs + 0.02) * 1000.0).round() as u64;
            tracing::debug!(
                "Audio duration for {} (from packets): {} ms ({:.2} s)",
                path.display(),
                duration_ms,
                duration_secs
            );
            Ok(duration_ms)
        }
        None => Err(AppError::Internal(format!(
            "Could not determine duration - file may be empty or corrupted ({})",
            path.display()
        ))),
    }
}

/// Size of an MPEG-TS packet.
pub const TS_PACKET: usize = 188;
/// First byte of each MPEG-TS packet.
pub const TS_SYNC: u8 = 0x47;

/// Length of the AAC audio in MPEG-TS `data`, counted frame by frame.
///
/// Counted here and not by ffmpeg, because it checks what ffmpeg made of the
/// same data (see [`crate::stream_bridge::join_ts`]).
pub fn ts_audio_seconds(data: &[u8]) -> f64 {
    // Collect the audio streams (PES ids 0xC0..=0xDF) by their packet id.
    let mut streams: std::collections::BTreeMap<u16, Vec<u8>> = Default::default();
    for packet in data.as_chunks::<TS_PACKET>().0 {
        if packet[0] != TS_SYNC {
            continue;
        }
        let pid = u16::from_be_bytes([packet[1] & 0x1f, packet[2]]);
        let mut start = 4;
        if packet[3] & 0x20 != 0 {
            start += 1 + packet[4] as usize;
        }
        if packet[3] & 0x10 == 0 || start >= TS_PACKET {
            continue;
        }
        let mut payload = &packet[start..];
        if packet[1] & 0x40 != 0 {
            match payload {
                [0, 0, 1, 0xC0..=0xDF, _, _, _, _, header, ..] => {
                    payload = payload.get(9 + *header as usize..).unwrap_or_default();
                    streams.entry(pid).or_default().extend(payload);
                }
                _ => continue,
            }
        } else if let Some(stream) = streams.get_mut(&pid) {
            stream.extend(payload);
        }
    }
    streams.values().map(|stream| adts_seconds(stream)).sum()
}

/// Length of the complete ADTS frames (1024 samples each) in `data`.
fn adts_seconds(data: &[u8]) -> f64 {
    const RATES: [f64; 13] = [
        96000.0, 88200.0, 64000.0, 48000.0, 44100.0, 32000.0, 24000.0, 22050.0, 16000.0, 12000.0,
        11025.0, 8000.0, 7350.0,
    ];
    let mut seconds = 0.0;
    let mut at = 0;
    while let Some(head) = data.get(at..at + 7) {
        let length = (head[3] as usize & 3) << 11 | (head[4] as usize) << 3 | head[5] as usize >> 5;
        let rate = RATES.get((head[2] >> 2 & 0xf) as usize);
        match rate {
            Some(rate) if head[0] == 0xff && head[1] & 0xf6 == 0xf0 && length > 7 => {
                if at + length > data.len() {
                    break;
                }
                seconds += 1024.0 / rate;
                at += length;
            }
            // Not a frame start: look for the next one.
            _ => at += 1,
        }
    }
    seconds
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_is_supported_audio_format() {
        assert!(is_supported_audio_format("track.mp3"));
        assert!(is_supported_audio_format("track.MP3"));
        assert!(is_supported_audio_format("track.wav"));
        assert!(is_supported_audio_format("track.WAV"));
        assert!(is_supported_audio_format("track.ogg"));
        assert!(is_supported_audio_format("track.flac"));
        assert!(is_supported_audio_format("track.m4a"));
        assert!(is_supported_audio_format("track.aiff"));
        assert!(is_supported_audio_format("track.opus"));
        assert!(!is_supported_audio_format("track.txt"));
        assert!(!is_supported_audio_format("track.jpg"));
    }

    #[test]
    fn test_is_mp3() {
        assert!(is_mp3("track.mp3"));
        assert!(is_mp3("track.MP3"));
        assert!(!is_mp3("track.wav"));
        assert!(!is_mp3("track.flac"));
    }

    /// Needs ffmpeg. The count must match ffmpeg's own length, also for a file
    /// that was cut off, and must be 0 for data without audio.
    #[tokio::test]
    async fn ts_audio_is_counted_frame_by_frame() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tone.ts");
        let status = Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-f", "lavfi"])
            .args(["-i", "sine=frequency=440:sample_rate=48000:duration=6"])
            .args(["-c:a", "aac", "-b:a", "192k", "-ac", "2", "-f", "mpegts"])
            .arg(&path)
            .status()
            .await
            .expect("spawn ffmpeg");
        assert!(status.success());
        let data = std::fs::read(&path).unwrap();

        let whole = ts_audio_seconds(&data);
        let half = ts_audio_seconds(&data[..data.len() / 2]);

        assert!((whole - 6.0).abs() < 0.1, "{whole} s");
        assert!((half - 3.0).abs() < 0.3, "{half} s");
        assert_eq!(ts_audio_seconds(&[0x47; 940]), 0.0);
        assert_eq!(ts_audio_seconds(b"no audio at all"), 0.0);
    }
}
