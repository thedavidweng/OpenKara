use super::pitch_tempo::{Input, PitchTempo};
use crate::audio::{
    decode::DecodedAudio,
    playback::{LoadedStems, LoadedTrack, PlaybackController, StemVolumes},
    streaming::{AudioConsumer, StreamingTrack},
};

pub(super) fn render(
    playback: &mut PlaybackController,
    dsp: &mut PitchTempo,
    output: &mut [f32],
    device_rate: u32,
    device_channels: usize,
) -> usize {
    let (master, volumes) = playback.mix_levels();
    let semitones = playback.pitch_semitones;
    let tempo = playback.tempo_rate;
    let Some(track) = playback.current_track.as_mut() else {
        return 0;
    };
    let rate = track.transport_sample_rate_hz();
    if device_rate == 0 || rate == 0 || device_channels == 0 {
        return 0;
    }
    let origin = track.render_frame.saturating_sub(dsp.presented());
    let mut source_frame = origin + dsp.consumed();
    let mut rendered = 0;
    for frame in output.chunks_exact_mut(device_channels) {
        let Some(stereo) = dsp.next(
            semitones,
            tempo,
            rate as f64 / device_rate as f64,
            &mut || {
                let sample = next_source(track, source_frame, master, volumes);
                if matches!(sample, Input::Frame(_)) {
                    source_frame += 1;
                }
                sample
            },
        ) else {
            break;
        };
        for (ch, sample) in frame.iter_mut().enumerate() {
            *sample = stereo[ch % 2];
        }
        rendered += device_channels;
    }
    track.render_frame = origin + dsp.presented();
    playback.dsp_pending = !dsp.finished();
    playback.finalize_streaming_natural_end();
    rendered
}

fn decoded(audio: &DecodedAudio, frame: u64) -> Option<[f32; 2]> {
    if audio.channels == 0 {
        return None;
    }
    let start = frame as usize * audio.channels;
    Some([
        *audio.samples.get(start)?,
        *audio.samples.get(start + 1 % audio.channels)?,
    ])
}

fn mix_decoded(stems: &[(&DecodedAudio, f32)], frame: u64) -> Input {
    let mut mix = [0.0; 2];
    for (audio, gain) in stems {
        let Some(sample) = decoded(audio, frame) else {
            return Input::End;
        };
        for ch in 0..2 {
            mix[ch] += sample[ch] * gain;
        }
    }
    Input::Frame(mix)
}

fn mix_consumers<C: std::borrow::BorrowMut<AudioConsumer>>(
    consumers: &mut [C],
    gains: &[f32],
) -> Input {
    if consumers
        .iter()
        .any(|c| c.borrow().available_src_frames() == 0 && !c.borrow().is_eof())
    {
        return Input::Starved;
    }
    if consumers
        .iter()
        .all(|c| c.borrow().available_src_frames() == 0)
    {
        return Input::End;
    }
    let mut mix = [0.0; 2];
    for (consumer, gain) in consumers.iter_mut().zip(gains) {
        let consumer = consumer.borrow_mut();
        if consumer.available_src_frames() == 0 {
            continue;
        }
        let mut stereo = [0.0; 2];
        for ch in 0..consumer.channels {
            let mut sample = [0.0];
            consumer.pop_samples(&mut sample);
            if let Some(slot) = stereo.get_mut(ch) {
                *slot = sample[0];
            }
        }
        if consumer.channels == 1 {
            stereo[1] = stereo[0];
        }
        for ch in 0..2 {
            mix[ch] += stereo[ch] * gain;
        }
    }
    Input::Frame(mix)
}

fn next_source(track: &mut LoadedTrack, source_frame: u64, master: f32, sv: StemVolumes) -> Input {
    let accomp = sv.drums.max(sv.bass).max(sv.other);
    if let Some(streaming) = &mut track.streaming {
        return match streaming {
            StreamingTrack::DynamicStems {
                channels,
                consumers,
            } => {
                let gains = crate::audio::dynamic_stems::preview_gains(channels, master);
                mix_consumers(consumers, &gains)
            }
            StreamingTrack::Single { consumer } => mix_consumers(&mut [consumer], &[master]),
            StreamingTrack::TwoStem {
                vocals,
                accompaniment,
            } => mix_consumers(
                &mut [vocals, accompaniment],
                &[master * sv.vocals, master * accomp],
            ),
            StreamingTrack::FourStem {
                vocals,
                drums,
                bass,
                other,
            } => mix_consumers(
                &mut [&mut **vocals, &mut **drums, &mut **bass, &mut **other],
                &[
                    master * sv.vocals,
                    master * sv.drums,
                    master * sv.bass,
                    master * sv.other,
                ],
            ),
        };
    }
    match &track.stems {
        Some(LoadedStems::TwoStem {
            vocals,
            accompaniment,
        }) => mix_decoded(
            &[
                (vocals, master * sv.vocals),
                (accompaniment, master * accomp),
            ],
            source_frame,
        ),
        Some(LoadedStems::FourStem(set)) => mix_decoded(
            &[
                (&set.vocals, master * sv.vocals),
                (&set.drums, master * sv.drums),
                (&set.bass, master * sv.bass),
                (&set.other, master * sv.other),
            ],
            source_frame,
        ),
        None => mix_decoded(&[(&track.original_audio, master)], source_frame),
    }
}
