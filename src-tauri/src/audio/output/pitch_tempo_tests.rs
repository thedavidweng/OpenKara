use super::pitch_tempo::{Input, PitchTempo};
use realfft::RealFftPlanner;

fn render(semitones: i8, tempo: f32, seconds: usize) -> Vec<[f32; 2]> {
    let mut dsp = PitchTempo::new();
    let mut frame = 0;
    let total = 44_100 * seconds;
    let mut output = Vec::new();
    loop {
        let sample = dsp.next(semitones, tempo, 1.0, &mut || {
            if frame == total {
                return Input::End;
            }
            let t = frame as f32 / 44_100.0;
            frame += 1;
            Input::Frame([
                (t * 440.0 * std::f32::consts::TAU).sin() * 0.4,
                (t * 733.0 * std::f32::consts::TAU).sin() * 0.3,
            ])
        });
        match sample {
            Some(sample) => output.push(sample),
            None if dsp.finished() => break,
            None => panic!("finite source must not starve"),
        }
    }
    assert_eq!(dsp.consumed(), total as u64);
    output
}

fn dominant(samples: &[[f32; 2]], channel: usize) -> f32 {
    let n = 65_536;
    let mut input: Vec<f32> = samples[4096..4096 + n]
        .iter()
        .enumerate()
        .map(|(i, s)| {
            s[channel] * (0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / n as f32).cos())
        })
        .collect();
    let fft = RealFftPlanner::new().plan_fft_forward(n);
    let mut spectrum = fft.make_output_vec();
    fft.process(&mut input, &mut spectrum).unwrap();
    let bin = spectrum
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.norm_sqr().total_cmp(&b.1.norm_sqr()))
        .unwrap()
        .0;
    bin as f32 * 44_100.0 / n as f32
}

#[test]
fn pitch_tempo_frequency_duration_and_stereo_matrix() {
    for semitones in -6..=6 {
        for tempo in [0.5, 1.0, 1.25, 1.5] {
            let samples = render(semitones, tempo, 4);
            let expected = 4.0 * 44_100.0 / tempo;
            assert!(
                (samples.len() as f32 / expected - 1.0).abs() < 0.03,
                "{semitones} / {tempo}: {}",
                samples.len()
            );
            assert!(samples
                .iter()
                .flatten()
                .all(|s| s.is_finite() && s.abs() <= 1.0));
            for (ch, hz) in [440.0, 733.0].into_iter().enumerate() {
                let expected = hz * 2_f32.powf(semitones as f32 / 12.0);
                let actual = dominant(&samples, ch);
                assert!(
                    (actual / expected - 1.0).abs() <= 0.02,
                    "{semitones} / {tempo}, ch {ch}: {actual} != {expected}"
                );
            }
        }
    }
}

#[test]
fn pitch_tempo_bypass_is_bit_exact_and_has_no_lookahead() {
    let mut dsp = PitchTempo::new();
    for bits in [0, 0x80000000, 0x3eaaaaab, 0xbf012345] {
        let frame = [f32::from_bits(bits), -f32::from_bits(bits)];
        let before = dsp.consumed();
        assert_eq!(
            dsp.next(0, 1.0, 1.0, &mut || Input::Frame(frame))
                .unwrap()
                .map(f32::to_bits),
            frame.map(f32::to_bits)
        );
        assert_eq!(dsp.consumed(), before + 1);
    }
}

#[test]
fn pitch_tempo_reset_discards_history_and_starvation_does_not_end() {
    let mut dsp = PitchTempo::new();
    assert!(dsp.next(6, 0.5, 1.0, &mut || Input::Starved).is_none());
    assert!(!dsp.finished());
    for _ in 0..1200 {
        dsp.next(6, 0.5, 1.0, &mut || Input::Frame([0.4, -0.4]));
    }
    dsp.reset();
    assert_eq!(dsp.consumed(), 0);
    assert_eq!(
        dsp.next(0, 1.0, 1.0, &mut || Input::Frame([0.0; 2])),
        Some([0.0; 2])
    );
}

#[test]
fn pitch_tempo_can_start_after_a_long_bypass() {
    let mut dsp = PitchTempo::new();
    for _ in 0..44_100 {
        assert!(dsp
            .next(0, 1.0, 1.0, &mut || Input::Frame([0.25, -0.25]))
            .is_some());
    }
    let mut supplied = 0;
    let sample = dsp
        .next(6, 0.5, 1.0, &mut || {
            supplied += 1;
            Input::Frame([0.25, -0.25])
        })
        .unwrap();
    assert!(
        supplied > 0,
        "the first active grain must read the current source, not bypass history"
    );
    assert_eq!(sample, [0.25, -0.25]);
}
