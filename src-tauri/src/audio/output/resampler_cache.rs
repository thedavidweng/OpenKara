use rubato::{Async, FixedAsync, Resampler, SincInterpolationParameters, SincInterpolationType};
use std::collections::HashMap;

/// Every resampler emits this many device frames per call, whatever the
/// callback length. Callbacks of any length then share one filter state per
/// channel; frames a short callback cannot take wait in the carry.
pub(super) const RESAMPLER_CHUNK_FRAMES: usize = 512;

#[derive(Default)]
pub struct ResamplerCache {
    pub(super) cache: HashMap<(u32, u32, usize), ResamplerEntry>,
    pub(super) pitch_tempo: super::pitch_tempo::PitchTempo,
    pub(super) dsp_revision: u64,
    carry: Carry,
    pub(super) source_scratch: Vec<f32>,
}

/// Resampled device frames produced but not presented yet. Every channel
/// holds the same frame range, so one record covers them all. `src_frames`
/// is the source-frame count the unpresented frames stand for; the transport
/// clock receives it in proportion as the frames reach the device.
#[derive(Default, Clone, Copy)]
struct Carry {
    start: usize,
    end: usize,
    src_frames: u64,
}

fn resample_ratio(src_rate: u32, dst_rate: u32) -> f64 {
    dst_rate as f64 / src_rate as f64
}

pub(super) struct ResamplerEntry {
    pub(super) resampler: Async<f32>,
    pub(super) input: Vec<Vec<f32>>,
    pub(super) output: Vec<Vec<f32>>,
}

impl ResamplerCache {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn clear(&mut self) {
        self.cache.clear();
        self.carry = Carry::default();
    }

    pub(super) fn reset_dsp_state(&mut self) {
        self.pitch_tempo.reset();
        self.carry = Carry::default();
        for entry in self.cache.values_mut() {
            entry.resampler.reset();
        }
    }

    pub fn swap(&mut self, other: &mut ResamplerCache) {
        std::mem::swap(&mut self.cache, &mut other.cache);
        std::mem::swap(&mut self.carry, &mut other.carry);
    }

    /// True while resampled device frames wait to be presented.
    pub(super) fn has_carry(&self) -> bool {
        self.carry.end > self.carry.start
    }

    pub(super) fn carry_range(&self) -> (usize, usize) {
        (self.carry.start, self.carry.end)
    }

    /// Advances past `frames` presented carry frames and returns the source
    /// frames they stand for.
    pub(super) fn take_carry(&mut self, frames: usize) -> u64 {
        let remaining = self.carry.end - self.carry.start;
        if frames == 0 || remaining == 0 {
            return 0;
        }
        let src = if frames >= remaining {
            self.carry.src_frames
        } else {
            (self.carry.src_frames * frames as u64).div_ceil(remaining as u64)
        };
        self.carry.start += frames.min(remaining);
        self.carry.src_frames -= src;
        if self.carry.start >= self.carry.end {
            self.carry = Carry::default();
        }
        src
    }

    pub(super) fn store_carry(&mut self, frames: usize, src_frames: u64) {
        self.carry = Carry {
            start: 0,
            end: frames,
            src_frames,
        };
    }

    pub(super) fn carry_source_frames(&self) -> u64 {
        self.carry.src_frames
    }

    /// Builds resamplers and their scratch space at a track or revision
    /// boundary, before a DSP-to-unity handoff can need them.
    pub(super) fn prewarm(&mut self, src_rate: u32, dst_rate: u32, channels: usize) -> usize {
        if src_rate == dst_rate {
            return 0;
        }
        let mut input_capacity = 0;
        for channel in 0..channels {
            if let Some(entry) = self.get_or_create_mut(src_rate, dst_rate, channel) {
                input_capacity = input_capacity.max(entry.resampler.input_frames_max());
            }
        }
        self.source_scratch.resize(input_capacity * channels, 0.0);
        input_capacity
    }

    /// One rubato resampler per (rate pair, channel); shared filter state
    /// across channels phase-blurs.
    ///
    /// Returns `None` for configurations no resampler can serve (zero rate:
    /// rubato accepts an infinite ratio and would consume zero input forever)
    /// and when rubato rejects construction. This runs on the realtime audio
    /// callback, so an invalid track must degrade to silence rather than
    /// unwind the stream; the decode/install boundaries reject such tracks
    /// before playback.
    pub(super) fn get_or_create_mut(
        &mut self,
        src_rate: u32,
        dst_rate: u32,
        channel: usize,
    ) -> Option<&mut ResamplerEntry> {
        if src_rate == 0 || dst_rate == 0 {
            return None;
        }
        match self.cache.entry((src_rate, dst_rate, channel)) {
            std::collections::hash_map::Entry::Occupied(entry) => Some(entry.into_mut()),
            std::collections::hash_map::Entry::Vacant(vacant) => {
                let params = SincInterpolationParameters {
                    sinc_len: 128,
                    f_cutoff: Some(rubato::calculate_cutoff(
                        128,
                        rubato::WindowFunction::Blackman2,
                    )),
                    interpolation: SincInterpolationType::Quadratic,
                    oversampling_factor: 256,
                    window: rubato::WindowFunction::Blackman2,
                };
                // FixedAsync::Output: feed input_frames_next() real frames per
                // call. FixedAsync::Input zero-padded every callback and corrupted
                // the sinc delay line at chunk boundaries.
                let resampler = Async::<f32>::new_sinc(
                    resample_ratio(src_rate, dst_rate),
                    1.1, // max relative ratio
                    &params,
                    RESAMPLER_CHUNK_FRAMES,
                    1, // channels (mono; we de-interleave per channel)
                    FixedAsync::Output,
                )
                .ok()?;
                let input = vec![vec![0.0; resampler.input_frames_max()]];
                let output = vec![vec![0.0; resampler.output_frames_max()]];
                Some(vacant.insert(ResamplerEntry {
                    resampler,
                    input,
                    output,
                }))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{resample_ratio, ResamplerCache};

    #[test]
    fn resample_ratio_is_output_rate_over_input_rate() {
        let upsample = resample_ratio(44_100, 48_000);
        let downsample = resample_ratio(48_000, 44_100);
        assert!((upsample - 48_000.0 / 44_100.0).abs() < f64::EPSILON);
        assert!((downsample - 44_100.0 / 48_000.0).abs() < f64::EPSILON);
        assert!(upsample > 1.0);
        assert!(downsample < 1.0);
    }

    #[test]
    fn valid_rates_create_a_cached_entry() {
        let mut cache = ResamplerCache::new();
        assert!(cache.get_or_create_mut(44_100, 48_000, 0).is_some());
        assert_eq!(cache.cache.len(), 1);
    }

    #[test]
    fn zero_source_rate_returns_none_instead_of_panicking() {
        let mut cache = ResamplerCache::new();
        assert!(cache.get_or_create_mut(0, 48_000, 0).is_none());
        assert!(
            cache.cache.is_empty(),
            "a failed construction must not leave a broken entry behind"
        );
    }

    #[test]
    fn zero_device_rate_returns_none_instead_of_panicking() {
        let mut cache = ResamplerCache::new();
        assert!(cache.get_or_create_mut(44_100, 0, 0).is_none());
        assert!(cache.cache.is_empty());
    }

    #[test]
    fn prewarm_builds_one_resampler_per_channel_only_for_rate_changes() {
        let mut cache = ResamplerCache::new();
        assert_eq!(cache.prewarm(48_000, 48_000, 2), 0);
        assert!(cache.cache.is_empty());
        assert!(cache.prewarm(44_100, 48_000, 2) > 0);
        assert_eq!(cache.cache.len(), 2);
    }

    #[test]
    fn carry_hands_back_every_source_frame_it_was_given() {
        let mut cache = ResamplerCache::new();
        cache.store_carry(512, 470);
        let first = cache.take_carry(100);
        let second = cache.take_carry(300);
        assert!(cache.has_carry());
        let rest = cache.take_carry(112);
        assert!(!cache.has_carry());
        assert_eq!(first + second + rest, 470);
        assert_eq!(cache.take_carry(64), 0);
    }
}
