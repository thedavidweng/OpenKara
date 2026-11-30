//! Stereo WSOLA followed by a fractional-delay resampler. All storage belongs
//! to the output processor and is allocated before the device callback starts.

const HOP: usize = 512;
const SEARCH: usize = 256;
const INPUT_CAPACITY: usize = 8192;
const OUTPUT_CAPACITY: usize = 2048;

pub(crate) enum Input {
    Frame([f32; 2]),
    Starved,
    End,
}

pub(crate) fn clamp_tempo(rate: f32) -> f32 {
    if rate.is_nan() {
        1.0
    } else {
        rate.clamp(0.5, 1.5)
    }
}

pub(crate) struct PitchTempo {
    input: Box<[[f32; 2]]>,
    intermediate: Box<[[f32; 2]]>,
    tail: [[f32; 2]; HOP],
    fade: [f32; HOP],
    consumed: u64,
    origin: usize,
    ideal: f64,
    written: usize,
    read: f64,
    presented: f64,
    started: bool,
    ended: bool,
    released: bool,
}

impl std::fmt::Debug for PitchTempo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PitchTempo")
            .field("consumed", &self.consumed)
            .finish()
    }
}

impl Default for PitchTempo {
    fn default() -> Self {
        Self::new()
    }
}

impl PitchTempo {
    pub(crate) fn new() -> Self {
        Self {
            input: vec![[0.0; 2]; INPUT_CAPACITY].into_boxed_slice(),
            intermediate: vec![[0.0; 2]; OUTPUT_CAPACITY].into_boxed_slice(),
            tail: [[0.0; 2]; HOP],
            fade: std::array::from_fn(|i| {
                0.5 - 0.5 * (std::f32::consts::PI * i as f32 / HOP as f32).cos()
            }),
            consumed: 0,
            origin: 0,
            ideal: 0.0,
            written: 0,
            read: 0.0,
            presented: 0.0,
            started: false,
            ended: false,
            released: false,
        }
    }

    pub(crate) fn reset(&mut self) {
        self.consumed = 0;
        self.origin = 0;
        self.ideal = 0.0;
        self.written = 0;
        self.read = 0.0;
        self.presented = 0.0;
        self.started = false;
        self.ended = false;
        self.released = false;
        self.tail.fill([0.0; 2]);
    }

    pub(crate) fn consumed(&self) -> u64 {
        self.consumed
    }
    pub(crate) fn presented(&self) -> u64 {
        self.presented as u64
    }
    pub(crate) fn finished(&self) -> bool {
        self.ended && self.consumed as f64 - self.presented < 1e-7
    }
    pub(crate) fn active(&self) -> bool {
        self.started
    }

    pub(crate) fn release(&mut self) {
        self.released = true;
        self.ended = true;
    }

    pub(crate) fn released(&self) -> bool {
        self.released
    }

    pub(crate) fn next(
        &mut self,
        semitones: i8,
        tempo: f32,
        source_per_device_frame: f64,
        source: &mut impl FnMut() -> Input,
    ) -> Option<[f32; 2]> {
        let tempo = f64::from(clamp_tempo(tempo));
        let pitch = 2_f64.powf(f64::from(semitones.clamp(-6, 6)) / 12.0);
        if !self.started && semitones == 0 && tempo == 1.0 && source_per_device_frame == 1.0 {
            return match source() {
                Input::Frame(frame) => {
                    self.consumed += 1;
                    self.presented = self.consumed as f64;
                    self.origin = self.consumed as usize;
                    self.ideal = self.consumed as f64;
                    Some(frame)
                }
                Input::Starved => None,
                Input::End => {
                    self.ended = true;
                    None
                }
            };
        }
        let step = pitch * source_per_device_frame;
        while self.written <= self.read as usize + 2 {
            if !self.grain(tempo / pitch, source) {
                return None;
            }
        }
        if self.finished() {
            return None;
        }
        let index = self.read as usize;
        let fraction = (self.read - index as f64) as f32;
        let a = self.intermediate[index.saturating_sub(1) % OUTPUT_CAPACITY];
        let b = self.intermediate[index % OUTPUT_CAPACITY];
        let c = self.intermediate[(index + 1) % OUTPUT_CAPACITY];
        let d = self.intermediate[(index + 2) % OUTPUT_CAPACITY];
        let frame = std::array::from_fn(|ch| {
            let value = b[ch]
                + 0.5
                    * fraction
                    * (c[ch] - a[ch]
                        + fraction
                            * (2.0 * a[ch] - 5.0 * b[ch] + 4.0 * c[ch] - d[ch]
                                + fraction * (3.0 * (b[ch] - c[ch]) + d[ch] - a[ch])));
            value.clamp(-1.0, 1.0)
        });
        self.read += step;
        self.presented =
            (self.presented + tempo * source_per_device_frame).min(self.consumed as f64);
        Some(frame)
    }

    fn sample(&self, index: usize) -> [f32; 2] {
        if index as u64 >= self.consumed {
            [0.0; 2]
        } else {
            self.input[index % INPUT_CAPACITY]
        }
    }

    fn grain(&mut self, speed: f64, source: &mut impl FnMut() -> Input) -> bool {
        let nominal = self.ideal as usize;
        let low = nominal.saturating_sub(SEARCH).max(self.origin);
        let high = if self.started {
            nominal + SEARCH
        } else {
            nominal
        };
        let needed = high + 2 * HOP;
        while (self.consumed as usize) < needed && !self.ended {
            match source() {
                Input::Frame(frame) => {
                    self.input[self.consumed as usize % INPUT_CAPACITY] = frame;
                    self.consumed += 1;
                }
                Input::Starved => return false,
                Input::End => self.ended = true,
            }
        }
        if self.finished() {
            return false;
        }
        let start = if self.started {
            self.best_overlap(low, high, nominal)
        } else {
            nominal
        };
        for i in 0..HOP {
            let next = self.sample(start + i);
            let frame = if self.started {
                std::array::from_fn(|ch| {
                    self.tail[i][ch] * (1.0 - self.fade[i]) + next[ch] * self.fade[i]
                })
            } else {
                next
            };
            self.intermediate[(self.written + i) % OUTPUT_CAPACITY] = frame;
            self.tail[i] = self.sample(start + HOP + i);
        }
        self.written += HOP;
        self.ideal += HOP as f64 * speed;
        self.started = true;
        true
    }

    fn best_overlap(&self, low: usize, high: usize, nominal: usize) -> usize {
        let mut best = nominal;
        let mut best_score = f64::NEG_INFINITY;
        // Decimation bounds the search cost. Both channels choose ONE offset;
        // correlations are summed, not mono-folded (which loses anti-phase audio).
        for start in low..=high {
            let mut dot = 0.0_f64;
            let mut energy = 1e-12_f64;
            for i in (0..HOP).step_by(8) {
                let frame = self.sample(start + i);
                for (ch, sample) in frame.into_iter().enumerate() {
                    dot += f64::from(self.tail[i][ch]) * f64::from(sample);
                    energy += f64::from(sample).powi(2);
                }
            }
            let score = dot / energy.sqrt() - start.abs_diff(nominal) as f64 * 1e-9;
            if score > best_score {
                best_score = score;
                best = start;
            }
        }
        best
    }
}
