//! The audio backend: decodes a file and plays it through the default output
//! device with `rodio`. `Player` (queue, shuffle, repeat) decides *what* plays;
//! this decides *how*. One track at a time: loading a new one replaces the old.

use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rodio::mixer::Mixer;
use rodio::decoder::DecoderBuilder;
use rodio::cpal::traits::HostTrait;
use rodio::{DeviceSinkBuilder, MixerDeviceSink, Player, Source};

/// Names of the sound outputs on this computer.
pub fn output_devices() -> Vec<String> {
    let host = rodio::cpal::default_host();
    let mut names: Vec<String> =
        host.output_devices().map(|it| it.map(|d| d.to_string()).collect()).unwrap_or_default();
    names.dedup();
    names
}

/// Name of the system's default sound output.
pub fn default_device_name() -> Option<String> {
    rodio::cpal::default_host().default_output_device().map(|d| d.to_string())
}

pub struct Audio {
    /// Keeps the output stream open. Playback stops when this is dropped.
    _device: Option<MixerDeviceSink>,
    mixer: Option<Mixer>,
    player: Option<Player>,
    path: Option<PathBuf>,
    /// Extra seconds added to the player's clock (used by the seek fallback).
    offset: f32,
    volume: f32,
    init_error: Option<String>,
    /// Name of the device in use.
    device: Option<String>,
}

impl Audio {
    /// Open the default output device. If there isn't one (or it can't be
    /// opened) the app still runs; loading a track then reports the reason.
    /// Open the output called `name`, or the system default when `name` is
    /// `None` or that device isn't there any more.
    pub fn open(name: Option<&str>) -> Self {
        let chosen = name.and_then(|n| {
            let host = rodio::cpal::default_host();
            host.output_devices().ok()?.find(|d| d.to_string() == n)
        });
        let (result, device_name) = match chosen {
            Some(d) => {
                let n = d.to_string();
                (DeviceSinkBuilder::from_device(d).and_then(|b| b.open_sink_or_fallback()), Some(n))
            }
            None => (DeviceSinkBuilder::open_default_sink(), default_device_name()),
        };
        match result {
            Ok(mut device) => {
                device.log_on_drop(false);
                let mixer = device.mixer().clone();
                Self { _device: Some(device), device: device_name, ..Self::with_mixer(mixer) }
            }
            Err(e) => Self {
                _device: None,
                mixer: None,
                player: None,
                path: None,
                offset: 0.0,
                volume: 1.0,
                init_error: Some(format!("No audio output device available ({e})")),
                device: None,
            },
        }
    }

    /// Name of the device sound goes to.
    pub fn device_name(&self) -> Option<&str> {
        self.device.as_deref()
    }

    /// Play into an existing mixer instead of a sound card (used by tests).
    pub fn with_mixer(mixer: Mixer) -> Self {
        Self {
            _device: None,
            mixer: Some(mixer),
            player: None,
            path: None,
            offset: 0.0,
            volume: 1.0,
            init_error: None,
            device: None,
        }
    }

    pub fn init_error(&self) -> Option<&str> {
        self.init_error.as_deref()
    }

    /// True once a track has been loaded and not stopped.
    #[cfg(test)]
    pub fn has_track(&self) -> bool {
        self.player.is_some()
    }

    fn build_decoder(path: &Path) -> Result<rodio::Decoder<BufReader<File>>, String> {
        let file = File::open(path).map_err(|e| format!("can't open the file ({e})"))?;
        let len = file.metadata().map(|m| m.len()).ok();
        let mut builder = DecoderBuilder::new().with_data(BufReader::new(file));
        if let Some(len) = len {
            // Also marks the stream as seekable.
            builder = builder.with_byte_len(len);
        }
        if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            builder = builder.with_hint(ext);
        }
        builder.build().map_err(|e| format!("unsupported or damaged audio file ({e})"))
    }

    /// Load `path` and start at `start` seconds. Starts paused unless `play`.
    /// Returns the track length when the decoder knows it.
    pub fn load(&mut self, path: &Path, start: f32, play: bool) -> Result<Option<f32>, String> {
        self.stop();
        let mixer = match &self.mixer {
            Some(m) => m.clone(),
            None => {
                return Err(self
                    .init_error
                    .clone()
                    .unwrap_or_else(|| "No audio output device available".to_owned()));
            }
        };
        let decoder = Self::build_decoder(path)?;
        let duration = decoder.total_duration().map(|d| d.as_secs_f32());

        let player = Player::connect_new(&mixer);
        player.set_volume(self.volume);
        if !play {
            player.pause();
        }
        player.append(decoder);
        if start > 0.05 {
            // If the format can't seek, fall back to decoding up to `start`.
            if player.try_seek(Duration::from_secs_f32(start)).is_err() {
                player.stop();
                return self.load_skipping(&mixer, path, start, play, duration);
            }
        }
        self.player = Some(player);
        self.path = Some(path.to_owned());
        self.offset = 0.0;
        Ok(duration)
    }

    /// Slow seek path: decode and discard everything before `start`.
    fn load_skipping(
        &mut self,
        mixer: &Mixer,
        path: &Path,
        start: f32,
        play: bool,
        duration: Option<f32>,
    ) -> Result<Option<f32>, String> {
        let decoder = Self::build_decoder(path)?;
        let player = Player::connect_new(mixer);
        player.set_volume(self.volume);
        if !play {
            player.pause();
        }
        player.append(decoder.skip_duration(Duration::from_secs_f32(start)));
        self.player = Some(player);
        self.path = Some(path.to_owned());
        self.offset = start;
        Ok(duration)
    }

    pub fn play(&self) {
        if let Some(p) = &self.player {
            p.play();
        }
    }

    pub fn pause(&self) {
        if let Some(p) = &self.player {
            p.pause();
        }
    }

    pub fn is_paused(&self) -> bool {
        self.player.as_ref().is_none_or(|p| p.is_paused())
    }

    /// Jump to `secs` in the loaded track.
    pub fn seek(&mut self, secs: f32) -> Result<(), String> {
        let (Some(player), Some(path)) = (&self.player, self.path.clone()) else {
            return Ok(());
        };
        let paused = player.is_paused();
        if player.try_seek(Duration::from_secs_f32(secs.max(0.0))).is_ok() {
            self.offset = 0.0;
            return Ok(());
        }
        // Some formats can't seek; reload and skip ahead instead.
        let mixer = self.mixer.clone().ok_or("No audio output device available")?;
        if let Some(p) = self.player.take() {
            p.stop();
        }
        self.load_skipping(&mixer, &path, secs.max(0.0), !paused, None).map(|_| ())
    }

    /// Seconds played so far in the current track.
    pub fn position(&self) -> f32 {
        self.player.as_ref().map_or(0.0, |p| self.offset + p.get_pos().as_secs_f32())
    }

    /// True when the loaded track has played to its end.
    pub fn finished(&self) -> bool {
        self.player.as_ref().is_some_and(|p| p.empty())
    }

    /// `volume` is 0..1 as shown on the slider; a squared curve makes the
    /// slider feel even to the ear.
    pub fn set_volume(&mut self, volume: f32) {
        let v = volume.clamp(0.0, 1.0);
        self.volume = v * v;
        if let Some(p) = &self.player {
            p.set_volume(self.volume);
        }
    }

    pub fn stop(&mut self) {
        if let Some(p) = self.player.take() {
            p.stop();
        }
        self.path = None;
        self.offset = 0.0;
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZero;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Instant;

    use super::*;
    use crate::testutil::write_wav;

    /// An `Audio` wired to a fake "sound card": a thread that pulls samples
    /// from the mixer at ~5x real time, like a device callback would.
    struct Rig {
        audio: Audio,
        stop: Arc<AtomicBool>,
        pump: Option<std::thread::JoinHandle<()>>,
    }

    impl Rig {
        fn new() -> Self {
            let ch = NonZero::new(2).unwrap();
            let rate = NonZero::new(44_100).unwrap();
            let (mixer, mut out) = rodio::mixer::mixer(ch, rate);
            // Keeps the mixer output alive while no track is loaded.
            mixer.add(rodio::source::Zero::new(ch, rate));
            let stop = Arc::new(AtomicBool::new(false));
            let flag = stop.clone();
            let pump = std::thread::spawn(move || {
                while !flag.load(Ordering::Relaxed) {
                    for _ in 0..882 {
                        let _ = out.next();
                    }
                    std::thread::sleep(Duration::from_millis(2));
                }
            });
            Rig { audio: Audio::with_mixer(mixer), stop, pump: Some(pump) }
        }
    }

    impl Drop for Rig {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
            if let Some(h) = self.pump.take() {
                let _ = h.join();
            }
        }
    }

    fn wait_for(what: &str, mut cond: impl FnMut() -> bool) {
        let start = Instant::now();
        while !cond() {
            assert!(start.elapsed() < Duration::from_secs(10), "timed out waiting for: {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn temp_wav(name: &str, secs: f32) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("finale-audio-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join(name);
        write_wav(&p, secs, 22_050);
        p
    }

    #[test]
    fn plays_a_real_file_to_the_end() {
        let wav = temp_wav("short.wav", 1.0);
        let mut rig = Rig::new();
        let dur = rig.audio.load(&wav, 0.0, true).unwrap();
        assert!((dur.unwrap() - 1.0).abs() < 0.05, "decoder duration was {dur:?}");
        assert!(!rig.audio.finished());
        wait_for("playback to advance", || rig.audio.position() > 0.2);
        wait_for("track to finish", || rig.audio.finished());
    }

    #[test]
    fn paused_load_does_not_advance_until_played() {
        let wav = temp_wav("paused.wav", 4.0);
        let mut rig = Rig::new();
        rig.audio.load(&wav, 0.0, false).unwrap();
        assert!(rig.audio.is_paused());
        std::thread::sleep(Duration::from_millis(300));
        assert!(rig.audio.position() < 0.1, "moved while paused: {}", rig.audio.position());
        rig.audio.play();
        wait_for("playback to advance after play()", || rig.audio.position() > 0.3);
    }

    #[test]
    fn pause_freezes_the_clock() {
        let wav = temp_wav("pause.wav", 8.0);
        let mut rig = Rig::new();
        rig.audio.load(&wav, 0.0, true).unwrap();
        wait_for("playback to advance", || rig.audio.position() > 0.2);
        rig.audio.pause();
        std::thread::sleep(Duration::from_millis(100));
        let frozen = rig.audio.position();
        std::thread::sleep(Duration::from_millis(300));
        assert!((rig.audio.position() - frozen).abs() < 0.05);
    }

    #[test]
    fn seek_jumps_forward_and_backward() {
        let wav = temp_wav("seek.wav", 20.0);
        let mut rig = Rig::new();
        rig.audio.load(&wav, 0.0, true).unwrap();
        rig.audio.pause();
        rig.audio.seek(12.0).unwrap();
        wait_for("position to reach the seek target", || rig.audio.position() >= 11.9);
        rig.audio.seek(2.0).unwrap();
        wait_for("position to go back", || rig.audio.position() < 3.0);
        rig.audio.play();
        wait_for("playback after seeking", || rig.audio.position() > 2.5);
    }

    #[test]
    fn loading_can_start_part_way_in() {
        let wav = temp_wav("start.wav", 20.0);
        let mut rig = Rig::new();
        rig.audio.load(&wav, 15.0, false).unwrap();
        wait_for("start position", || rig.audio.position() >= 14.9);
    }

    #[test]
    fn missing_and_garbage_files_report_errors() {
        let mut rig = Rig::new();
        let missing = std::env::temp_dir().join("finale-definitely-missing.mp3");
        assert!(rig.audio.load(&missing, 0.0, true).unwrap_err().contains("can't open"));

        let junk = std::env::temp_dir().join(format!("finale-junk-{}.mp3", std::process::id()));
        std::fs::write(&junk, vec![7u8; 4096]).unwrap();
        assert!(rig.audio.load(&junk, 0.0, true).unwrap_err().contains("unsupported"));
        assert!(!rig.audio.has_track());
    }

    #[test]
    fn without_an_output_device_loading_reports_why() {
        let mut audio = Audio {
            _device: None,
            mixer: None,
            player: None,
            path: None,
            offset: 0.0,
            volume: 1.0,
            init_error: Some("No audio output device available (test)".to_owned()),
            device: None,
        };
        let wav = temp_wav("nodevice.wav", 0.5);
        assert!(audio.load(&wav, 0.0, true).unwrap_err().contains("No audio output device"));
    }

    #[test]
    fn volume_is_clamped_and_curved() {
        let mut rig = Rig::new();
        rig.audio.set_volume(0.5);
        assert!((rig.audio.volume - 0.25).abs() < 1e-6);
        rig.audio.set_volume(7.0);
        assert!((rig.audio.volume - 1.0).abs() < 1e-6);
    }
}
