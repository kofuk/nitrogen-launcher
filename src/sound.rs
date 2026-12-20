use crate::{Cue, Launcher};
use sdl3::audio::{AudioFormat, AudioSpec};
use std::f32::consts::TAU;

const RATE: i32 = 48_000;

fn tone(hz: f32, ms: i32) -> Vec<f32> {
    let count = RATE * ms / 1000;
    (0..count)
        .map(|i| {
            let time = i as f32 / RATE as f32;
            let phase = TAU * hz * time;
            let envelope = (time * 500.0).min(1.0) * (1.0 - i as f32 / (count - 1) as f32).powi(3);
            envelope * (0.28 * phase.sin() + 0.05 * (phase * 2.0).sin())
        })
        .collect()
}

pub fn attach(sdl: &sdl3::Sdl, ui: &Launcher) -> Result<(), sdl3::Error> {
    let drivers = sdl3::audio::drivers().collect::<Vec<_>>();
    eprintln!("SDL audio drivers: {}", drivers.join(", "));
    if drivers.iter().all(|name| matches!(*name, "disk" | "dummy")) {
        eprintln!(
            "No hardware audio support. Install audio development packages and rebuild sdl3-sys."
        );
    }
    let audio = sdl.audio()?;
    eprintln!(
        "SDL audio driver selected: {}",
        audio.current_audio_driver()
    );
    let spec = AudioSpec {
        freq: Some(RATE),
        channels: Some(1),
        format: Some(AudioFormat::f32_sys()),
    };
    let stream = audio
        .default_playback_device()
        .open_device_stream(Some(&spec))?;
    stream.resume()?;
    let tick = tone(720.0, 38);
    let accept = [tone(660.0, 50), tone(990.0, 95)].concat();
    let back = [tone(660.0, 50), tone(440.0, 90)].concat();
    ui.on_play_sound(move |cue, volume| {
        let samples = match cue {
            Cue::Navigate => &tick,
            Cue::Confirm => &accept,
            Cue::Cancel => &back,
        };
        // Replace stale feedback rather than building up latency on repeated input.
        let result = stream
            .clear()
            .and_then(|_| stream.set_gain(volume as f32 / 100.0))
            .and_then(|_| stream.put_data_f32(samples))
            .and_then(|_| stream.flush());
        if let Err(error) = result {
            eprintln!("Cannot play sound effect: {error}");
        }
    });
    Ok(())
}

#[test]
fn tones_have_silent_edges_and_headroom() {
    let samples = tone(720.0, 38);
    assert_eq!(samples.len(), 1824);
    assert_eq!(samples[0], 0.0);
    assert_eq!(samples.last(), Some(&0.0));
    assert!(samples.iter().all(|s| s.abs() <= 0.34));
    assert!(samples.iter().any(|s| s.abs() > 0.1));
}
