//! Variable-ratio cubic (Catmull-Rom) resampler for stereo frames. Allocation-free,
//! so it can run inside the render loop.
// ponytail: cubic interpolation, swap for `rubato` sinc if high-frequency quality falls short.

pub type Frame = [f32; 2];

#[derive(Default)]
pub struct Resampler {
    hist: [Frame; 4],
    frac: f64,
}

fn catmull(p0: f32, p1: f32, p2: f32, p3: f32, t: f32) -> f32 {
    0.5 * (2.0 * p1
        + (p2 - p0) * t
        + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t * t
        + (3.0 * p1 - p0 - 3.0 * p2 + p3) * t * t * t)
}

impl Resampler {
    /// How many input frames the next output frame lies behind the last frame pulled + 1:
    /// next output position = frames_pulled − lag().
    pub fn lag(&self) -> f64 {
        3.0 - self.frac
    }

    /// Produces one output frame, then advances `step` input frames
    /// (input_rate / output_rate × drift ratio), calling `pull` for each new input frame.
    /// Uses at most `step.ceil()` pulls per call.
    pub fn next(&mut self, step: f64, mut pull: impl FnMut() -> Frame) -> Frame {
        let [p0, p1, p2, p3] = self.hist;
        let t = self.frac as f32;
        let out = [0, 1].map(|c| catmull(p0[c], p1[c], p2[c], p3[c], t));
        self.frac += step;
        while self.frac >= 1.0 {
            self.frac -= 1.0;
            self.hist.rotate_left(1);
            self.hist[3] = pull();
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Feeds a ramp 0,1,2…; cubic interpolation reproduces straight lines exactly,
    /// so output must step by exactly `step` once the history is full.
    fn ramp_steps(step: f64) -> (Vec<f32>, usize) {
        let mut r = Resampler::default();
        let mut n = 0.0f32;
        let mut pulls = 0;
        let out = (0..200)
            .map(|_| {
                r.next(step, || {
                    pulls += 1;
                    n += 1.0;
                    [n, -n]
                })[0]
            })
            .collect();
        (out, pulls)
    }

    #[test]
    fn follows_ramp_at_any_ratio() {
        for step in [0.5, 0.918_75, 1.0, 1.001, 1.088_4] {
            let (out, pulls) = ramp_steps(step);
            for w in out[10..].windows(2) {
                assert!(
                    (w[1] - w[0] - step as f32).abs() < 1e-3,
                    "step {step}: {w:?}"
                );
            }
            // consumes input at `step` frames per output frame
            assert!(
                (pulls as f64 - 200.0 * step).abs() <= 1.0,
                "step {step}: {pulls}"
            );
        }
    }
}
