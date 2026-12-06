//! Alerte sonore douce de fin de chronomètre : un petit accord de trois notes
//! (do, mi, sol) joué deux fois, en sons purs qui s'éteignent doucement.

/// (fréquence en Hz, début en secondes) de chaque note.
const NOTES: [(f32, f32); 3] = [(523.25, 0.0), (659.25, 0.40), (783.99, 0.80)];
/// Durée d'une note (le son s'éteint progressivement).
const NOTE_LEN: f32 = 1.6;
/// Délai entre les deux passages.
const REPEAT_AFTER: f32 = 3.2;
/// Volume (0 à 1) : volontairement bas.
const VOLUME: f32 = 0.25;

pub fn chime() {
    #[cfg(windows)]
    windows::play();
    #[cfg(target_arch = "wasm32")]
    web::play();
}

#[cfg(windows)]
mod windows {
    use super::*;
    use std::sync::OnceLock;
    use windows_sys::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY};

    const RATE: u32 = 22_050;

    /// Son complet au format WAV (16 bits, mono), construit une seule fois.
    fn wav() -> &'static Vec<u8> {
        static WAV: OnceLock<Vec<u8>> = OnceLock::new();
        WAV.get_or_init(|| {
            let total = ((REPEAT_AFTER + NOTES[2].1 + NOTE_LEN) * RATE as f32) as usize;
            let mut mix = vec![0.0f32; total];
            for rep in 0..2 {
                for (freq, start) in NOTES {
                    let begin = ((rep as f32 * REPEAT_AFTER + start) * RATE as f32) as usize;
                    let len = (NOTE_LEN * RATE as f32) as usize;
                    for n in 0..len {
                        let Some(slot) = mix.get_mut(begin + n) else { break };
                        let t = n as f32 / RATE as f32;
                        let attack = (t / 0.03).min(1.0);
                        let decay = (-t * 3.2).exp();
                        let w = std::f32::consts::TAU * freq * t;
                        // son pur + une pointe d'harmonique pour un timbre de clochette douce
                        *slot += attack * decay * (w.sin() + 0.18 * (2.0 * w).sin());
                    }
                }
            }
            let data: Vec<u8> = mix
                .iter()
                .map(|s| ((s * VOLUME * 1.5).clamp(-1.0, 1.0) * i16::MAX as f32) as i16)
                .flat_map(|v| v.to_le_bytes())
                .collect();
            let mut out = Vec::with_capacity(44 + data.len());
            out.extend_from_slice(b"RIFF");
            out.extend_from_slice(&(36u32 + data.len() as u32).to_le_bytes());
            out.extend_from_slice(b"WAVEfmt ");
            out.extend_from_slice(&16u32.to_le_bytes());
            out.extend_from_slice(&1u16.to_le_bytes()); // PCM
            out.extend_from_slice(&1u16.to_le_bytes()); // mono
            out.extend_from_slice(&RATE.to_le_bytes());
            out.extend_from_slice(&(RATE * 2).to_le_bytes());
            out.extend_from_slice(&2u16.to_le_bytes());
            out.extend_from_slice(&16u16.to_le_bytes());
            out.extend_from_slice(b"data");
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(&data);
            out
        })
    }

    #[cfg(test)]
    pub fn wav_bytes() -> &'static Vec<u8> {
        wav()
    }

    #[cfg(test)]
    pub fn play_blocking() -> i32 {
        let wav = wav();
        unsafe { PlaySoundW(wav.as_ptr() as *const u16, std::ptr::null_mut(), SND_MEMORY) }
    }

    pub fn play() {
        let wav = wav();
        // SAFETY: `wav` vit pour toute la durée du programme (OnceLock statique),
        // comme l'exige SND_MEMORY avec SND_ASYNC.
        unsafe {
            PlaySoundW(wav.as_ptr() as *const u16, std::ptr::null_mut(), SND_MEMORY | SND_ASYNC);
        }
    }
}

#[cfg(target_arch = "wasm32")]
mod web {
    use super::*;
    use std::cell::RefCell;
    use wasm_bindgen::JsValue;
    use web_sys::{AudioContext, OscillatorType};

    thread_local! {
        static CTX: RefCell<Option<AudioContext>> = const { RefCell::new(None) };
    }

    pub fn play() {
        let _ = try_play();
    }

    fn try_play() -> Result<(), JsValue> {
        let ctx = CTX.with(|c| -> Result<AudioContext, JsValue> {
            let mut c = c.borrow_mut();
            if c.is_none() {
                *c = Some(AudioContext::new()?);
            }
            Ok(c.as_ref().unwrap().clone())
        })?;
        let _ = ctx.resume();
        let t0 = ctx.current_time() + 0.05;
        for rep in 0..2 {
            for (freq, start) in NOTES {
                let t = t0 + (rep as f32 * REPEAT_AFTER + start) as f64;
                let end = t + NOTE_LEN as f64;
                let osc = ctx.create_oscillator()?;
                osc.set_type(OscillatorType::Sine);
                osc.frequency().set_value(freq);
                let gain = ctx.create_gain()?;
                let g = gain.gain();
                g.set_value_at_time(0.0, t)?;
                g.linear_ramp_to_value_at_time(VOLUME, t + 0.03)?;
                g.exponential_ramp_to_value_at_time(0.0001, end)?;
                osc.connect_with_audio_node(&gain)?;
                gain.connect_with_audio_node(&ctx.destination())?;
                osc.start_with_when(t)?;
                osc.stop_with_when(end + 0.1)?;
            }
        }
        Ok(())
    }
}

#[cfg(all(test, windows))]
mod tests {
    #[test]
    #[ignore]
    fn plays() {
        let ok = super::windows::play_blocking();
        println!("PlaySoundW -> {ok}");
        assert_ne!(ok, 0);
    }

    #[test]
    fn wav_is_valid_and_soft() {
        let wav = super::windows::wav_bytes();
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..16], b"WAVEfmt ");
        let data = &wav[44..];
        let peak = data.chunks(2).map(|b| i16::from_le_bytes([b[0], b[1]]).unsigned_abs()).max().unwrap();
        assert!(peak > 2000 && peak < 20000, "volume doux : {peak}");
    }
}
