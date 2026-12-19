//! Helpers shared by unit tests (compiled only for `cargo test`).

use std::path::Path;

/// Write a mono 16-bit PCM WAV containing a quiet sine wave.
pub fn write_wav(path: &Path, secs: f32, rate: u32) {
    let samples = (secs * rate as f32) as u32;
    let data_len = samples * 2;
    let mut b: Vec<u8> = Vec::with_capacity(44 + data_len as usize);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data_len).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes()); // fmt chunk size
    b.extend_from_slice(&1u16.to_le_bytes()); // PCM
    b.extend_from_slice(&1u16.to_le_bytes()); // mono
    b.extend_from_slice(&rate.to_le_bytes());
    b.extend_from_slice(&(rate * 2).to_le_bytes()); // byte rate
    b.extend_from_slice(&2u16.to_le_bytes()); // block align
    b.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data_len.to_le_bytes());
    for i in 0..samples {
        let t = i as f32 / rate as f32;
        let v = (t * 440.0 * std::f32::consts::TAU).sin() * 0.2;
        b.extend_from_slice(&((v * i16::MAX as f32) as i16).to_le_bytes());
    }
    std::fs::write(path, b).unwrap();
}
