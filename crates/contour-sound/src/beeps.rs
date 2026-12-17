//! The beeps: SIAC punch, countdown, start and finish. They are plain tones,
//! so they are made here as samples instead of recorded.
//!
//! The SIAC rhythm was written down by the owner from a real card.

use std::f32::consts::TAU;

/// Samples per second of everything made here. One channel.
pub const SAMPLE_RATE: u32 = 44_100;

/// Pitch of the SIAC beep. SPORTident don't publish it (their datasheet and
/// user guide only say the card gives an acoustic signal), so this is a
/// guess from how small piezo beepers are built: they ring at 2 to 4 kHz,
/// and 2.6 kHz is clear without being shrill. Change it here if a real card
/// sounds different.
pub const SIAC_HZ: f32 = 2600.0;
/// How long each of the SIAC's nine beeps lasts, in seconds.
pub const SIAC_BEEP_S: f32 = 0.05;
/// The silences between the SIAC's nine beeps, in seconds: two quick, one,
/// two quick, two quick, one, one.
pub const SIAC_GAPS_S: [f32; 8] = [0.07, 0.20, 0.20, 0.07, 0.20, 0.07, 0.11, 0.11];

/// The short beep for each of the last five countdown numbers.
pub const COUNTDOWN_HZ: f32 = 1000.0;
pub const COUNTDOWN_S: f32 = 0.14;
/// The long beep at zero.
pub const START_HZ: f32 = 1500.0;
pub const START_S: f32 = 0.9;
/// The finish beep.
pub const FINISH_HZ: f32 = 2600.0;
pub const FINISH_S: f32 = 0.55;

/// Loudness of the tones before the game's volume, 0 to 1.
const AMPLITUDE: f32 = 0.5;
/// How long a beep takes to fade in and out, so it doesn't click.
const RAMP_S: f32 = 0.003;

fn samples_for(seconds: f32) -> usize {
    (seconds * SAMPLE_RATE as f32).round() as usize
}

/// Appends one beep of `seconds` at `hz`. A piezo is not a pure sine: a
/// little third harmonic gives it the hard, clean edge, but only a little,
/// because the upper partials are what makes a beeper shrill.
pub fn push_tone(out: &mut Vec<f32>, hz: f32, seconds: f32) {
    let n = samples_for(seconds);
    let ramp = samples_for(RAMP_S).max(1);
    for i in 0..n {
        let t = i as f32 / SAMPLE_RATE as f32;
        let phase = TAU * hz * t;
        let wave = phase.sin() + 0.12 * (3.0 * phase).sin();
        let edge = i.min(n - 1 - i);
        let envelope = if edge < ramp {
            0.5 - 0.5 * (std::f32::consts::PI * edge as f32 / ramp as f32).cos()
        } else {
            1.0
        };
        out.push(wave / 1.12 * envelope * AMPLITUDE);
    }
}

/// Appends `seconds` of silence.
pub fn push_silence(out: &mut Vec<f32>, seconds: f32) {
    out.resize(out.len() + samples_for(seconds), 0.0);
}

/// A single tone.
pub fn tone(hz: f32, seconds: f32) -> Vec<f32> {
    let mut out = Vec::new();
    push_tone(&mut out, hz, seconds);
    out
}

/// The SIAC punch: nine short beeps in the rhythm above.
pub fn siac() -> Vec<f32> {
    let mut out = Vec::new();
    push_tone(&mut out, SIAC_HZ, SIAC_BEEP_S);
    for gap in SIAC_GAPS_S {
        push_silence(&mut out, gap);
        push_tone(&mut out, SIAC_HZ, SIAC_BEEP_S);
    }
    out
}

/// The short beep for one of the last five countdown numbers.
pub fn countdown() -> Vec<f32> {
    tone(COUNTDOWN_HZ, COUNTDOWN_S)
}

/// The long beep at zero.
pub fn start() -> Vec<f32> {
    tone(START_HZ, START_S)
}

/// The finish beep.
pub fn finish() -> Vec<f32> {
    tone(FINISH_HZ, FINISH_S)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The (start, end) of each stretch of sound, in seconds. A stretch
    /// ends after 2 ms below the threshold, which is shorter than any gap.
    fn bursts(samples: &[f32]) -> Vec<(f32, f32)> {
        let rate = SAMPLE_RATE as f32;
        let quiet_run = (0.002 * rate) as usize;
        let mut out = Vec::new();
        let mut start = None;
        let mut last_loud = 0;
        for (i, s) in samples.iter().enumerate() {
            if s.abs() > 0.02 {
                if start.is_none() {
                    start = Some(i);
                }
                last_loud = i;
            } else if let Some(s0) = start
                && i - last_loud > quiet_run
            {
                out.push((s0 as f32 / rate, last_loud as f32 / rate));
                start = None;
            }
        }
        if let Some(s0) = start {
            out.push((s0 as f32 / rate, last_loud as f32 / rate));
        }
        out
    }

    #[test]
    fn siac_is_nine_beeps_in_the_owners_rhythm() {
        let found = bursts(&siac());
        assert_eq!(found.len(), 9);
        for (s, e) in &found {
            // The ramps eat a little off each end of the 50 ms.
            assert!((e - s - SIAC_BEEP_S).abs() < 0.004, "beep {s}..{e}");
        }
        for (i, want) in SIAC_GAPS_S.iter().enumerate() {
            let gap = found[i + 1].0 - found[i].1;
            assert!((gap - want).abs() < 0.004, "gap {i} was {gap}, want {want}");
        }
    }

    #[test]
    fn siac_groups_read_two_one_two_two_one_one() {
        // The pairs are joined by the shortest gaps, 0.07 s. The 0.11 s gaps
        // at the end sit between single beeps.
        let quick: Vec<usize> = SIAC_GAPS_S
            .iter()
            .enumerate()
            .filter(|(_, g)| **g < 0.08)
            .map(|(i, _)| i)
            .collect();
        // Beeps 1+2, 4+5 and 6+7 are the pairs.
        assert_eq!(quick, vec![0, 3, 5]);
    }

    #[test]
    fn siac_is_about_one_and_a_half_seconds() {
        let total = siac().len() as f32 / SAMPLE_RATE as f32;
        let want = 9.0 * SIAC_BEEP_S + SIAC_GAPS_S.iter().sum::<f32>();
        assert!((total - want).abs() < 0.001);
    }

    #[test]
    fn tones_have_the_right_lengths_and_never_clip() {
        for (samples, seconds) in [
            (countdown(), COUNTDOWN_S),
            (start(), START_S),
            (finish(), FINISH_S),
            (siac(), 1.48),
        ] {
            let len = samples.len() as f32 / SAMPLE_RATE as f32;
            assert!((len - seconds).abs() < 0.001, "{len} vs {seconds}");
            assert!(samples.iter().all(|s| s.abs() <= 0.5));
        }
        assert_eq!(bursts(&start()).len(), 1);
    }

    #[test]
    fn pitch_is_what_was_asked() {
        // Count rising zero crossings over the steady middle of a tone.
        let s = tone(SIAC_HZ, 0.2);
        let rate = SAMPLE_RATE as f32;
        let mid = &s[(0.05 * rate) as usize..(0.15 * rate) as usize];
        let rising = mid.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
        let hz = rising as f32 / 0.1;
        assert!((hz - SIAC_HZ).abs() < 60.0, "{hz}");
    }
}
