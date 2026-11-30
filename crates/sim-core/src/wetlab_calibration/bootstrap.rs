//! Stationary Block Bootstrap and 1D Kalman state-space filter.

/// Stationary Block Bootstrap (Politis & Romano 1994) for autocorrelated time-series
pub fn stationary_block_bootstrap(
    data: &[f64],
    num_resamples: usize,
    p_geom: f64,
    seed: u64,
) -> Vec<Vec<f64>> {
    use rand::rngs::StdRng;
    use rand::{Rng, SeedableRng};

    let mut segments: Vec<&[f64]> = Vec::new();
    let mut seg_start: Option<usize> = None;
    for (i, v) in data.iter().enumerate() {
        if v.is_finite() {
            if seg_start.is_none() {
                seg_start = Some(i);
            }
        } else if let Some(s) = seg_start.take() {
            segments.push(&data[s..i]);
        }
    }
    if let Some(s) = seg_start {
        segments.push(&data[s..]);
    }
    let n_finite: usize = segments.iter().map(|s| s.len()).sum();
    if n_finite == 0 {
        return Vec::new();
    }
    const MAX_BOOTSTRAP_RESAMPLES: usize = 10_000;
    let num_resamples = num_resamples.min(MAX_BOOTSTRAP_RESAMPLES);
    let p_geom = if p_geom.is_finite() {
        p_geom.clamp(1e-4, 1.0)
    } else {
        0.25
    };

    let mut flat_positions: Vec<(usize, usize)> = Vec::with_capacity(n_finite);
    for (s_idx, seg) in segments.iter().enumerate() {
        for off in 0..seg.len() {
            flat_positions.push((s_idx, off));
        }
    }

    let mut rng = StdRng::seed_from_u64(seed);
    let mut replicates = Vec::with_capacity(num_resamples);

    for _ in 0..num_resamples {
        let mut sample = Vec::with_capacity(n_finite);
        let (mut seg_i, mut off) = flat_positions[rng.gen_range(0..n_finite)];
        for _ in 0..n_finite {
            let seg = segments[seg_i];
            sample.push(seg[off]);
            if rng.gen::<f64>() < p_geom {
                (seg_i, off) = flat_positions[rng.gen_range(0..n_finite)];
            } else {
                // Circular wrap within contiguous segment preserves Politis-Romano E[L] = 1/p_geom
                off = (off + 1) % seg.len();
            }
        }
        replicates.push(sample);
    }

    replicates
}

/// Unscented/1D Kalman Filter state-space parameter recovery for latent sensitivity λ_t
#[derive(Debug, Clone)]
pub struct LatentSensitivityKalmanFilter {
    /// Latent state estimate: sensitivity λ
    pub state_lambda: f64,
    /// Estimation error variance P
    pub covariance: f64,
    /// Process noise variance Q (drift in sensitivity)
    pub q_process: f64,
    /// Measurement noise variance R
    pub r_measure: f64,
}

impl LatentSensitivityKalmanFilter {
    /// Initialize a new latent sensitivity Kalman filter with bounded noise parameters
    #[must_use]
    pub fn new(initial_lambda: f64, q: f64, r: f64) -> Self {
        let safe_lambda = if initial_lambda.is_finite() {
            initial_lambda.clamp(0.05, 1.50)
        } else {
            0.618
        };
        let safe_q = if q.is_finite() && q >= 0.0 { q } else { 0.001 };
        let safe_r = if r.is_finite() && r > 0.0 { r } else { 0.05 };
        Self {
            state_lambda: safe_lambda,
            covariance: 0.1,
            q_process: safe_q,
            r_measure: safe_r,
        }
    }

    /// Update filter with financial prediction error ε_t and observed physiological delta ΔBio_t
    pub fn step(&mut self, epsilon_t: f64, delta_bio_t: f64) -> f64 {
        if !epsilon_t.is_finite() || !delta_bio_t.is_finite() {
            return self.state_lambda;
        }

        let p_prior = self.covariance + self.q_process;
        let h = epsilon_t;
        let s = h * p_prior * h + self.r_measure;

        if s.abs() > 1e-9 {
            let k = p_prior * h / s;
            let innovation = delta_bio_t - self.state_lambda * h;
            let unconstrained = self.state_lambda + k * innovation;
            let clamped = unconstrained.clamp(0.05, 1.50);
            // Project effective gain when state hits [0.05, 1.50] bounds so Joseph-form
            // covariance does not artificially collapse under boundary saturation.
            let k_eff = if (clamped - unconstrained).abs() > 1e-12 && innovation.abs() > 1e-12 {
                ((clamped - self.state_lambda) / innovation).clamp(0.0, k.abs()) * k.signum()
            } else if (clamped - unconstrained).abs() > 1e-12 {
                0.0
            } else {
                k
            };
            self.state_lambda = clamped;

            let one_minus_kh = 1.0 - k_eff * h;
            self.covariance =
                (one_minus_kh * one_minus_kh * p_prior + k_eff * k_eff * self.r_measure).max(1e-12);
        } else {
            self.covariance = p_prior;
        }

        self.state_lambda
    }
}
