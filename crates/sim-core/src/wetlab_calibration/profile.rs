//! Empirical biometric calibration observations and personal baseline recovery.

use serde::{Deserialize, Serialize};

/// Empirical biometric observations recovered from wearable/wetlab logging
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CalibrationObservations {
    /// Nocturnal resting HRV RMSSD samples in ms
    pub hrv_rmssd_samples: Vec<f64>,
    /// Frontal Alpha Asymmetry (AF8 vs AF7) samples
    pub faa_samples: Vec<f64>,
    /// Fasting blood glucose samples in mg/dL
    pub glucose_samples: Vec<f64>,
    /// Prefrontal fNIRS medial cortical Δ[HbO2] samples in μmol/L
    pub fnirs_hbo2_samples: Vec<f64>,
    /// Sleeping wrist temperature samples in °C
    pub sleeping_wrist_temp_samples: Vec<f64>,
    /// Pairs of (financial debt shock in normalized units, cognitive bandwidth depletion %)
    pub financial_depletion_pairs: Vec<(f64, f64)>,
    /// Calibrated trust sensitivity λ samples
    pub lambda_samples: Vec<f64>,
}

/// Personal empirical calibration profile recovered from 30-day wet-lab telemetry
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PersonalCalibrationProfile {
    /// Participant or user ID
    pub user_id: String,
    /// Posterior mean of trust sensitivity parameter λ
    pub lambda_mean: f64,
    /// Empirical DOCAS mean-reversion alpha baselines
    pub docas_alpha_base: [f64; 5],
    /// Fasting / resting nocturnal HRV RMSSD baseline in ms
    pub hrv_rmssd_baseline_ms: f64,
    /// Resting baseline Frontal Alpha Asymmetry (AF8 vs AF7)
    pub faa_baseline: f64,
    /// Fasting baseline interstitial glucose in mg/dL
    pub glucose_baseline_mgdl: f64,
    /// Empirical slope of cognitive bandwidth depletion per unit financial debt shock
    pub financial_depletion_slope: f64,
    /// Prefrontal fNIRS medial cortical Δ[HbO2] baseline in μmol/L (Muse Athena)
    pub fnirs_hbo2_baseline_umol: f64,
    /// Nocturnal wrist temperature baseline in °C (Apple Watch S8)
    pub sleeping_wrist_temp_baseline_c: f64,
    /// DOCAS-PILOT-1 Cohort Stage (1: 1x30d, 2: 3x10d, 3: 10x3d, 4: 30x1d)
    pub cohort_stage: u8,
    /// Whether multi-day S-channel stabilization tracking is pre-registered
    pub s_channel_eligible: bool,
}

impl Default for PersonalCalibrationProfile {
    fn default() -> Self {
        Self {
            user_id: "pilot-default".to_string(),
            lambda_mean: 0.618,
            docas_alpha_base: [0.50, 0.50, 0.50, 0.50, 0.50],
            hrv_rmssd_baseline_ms: 48.0,
            faa_baseline: 0.05,
            glucose_baseline_mgdl: 92.0,
            financial_depletion_slope: 0.42,
            fnirs_hbo2_baseline_umol: 2.50,
            sleeping_wrist_temp_baseline_c: 36.40,
            cohort_stage: 1,
            s_channel_eligible: true,
        }
    }
}

fn mean_of(samples: &[f64]) -> Option<f64> {
    let valid: Vec<f64> = samples.iter().copied().filter(|v| v.is_finite()).collect();
    (!valid.is_empty()).then(|| valid.iter().sum::<f64>() / valid.len() as f64)
}

fn median_of(samples: &[f64]) -> Option<f64> {
    let mut valid: Vec<f64> = samples.iter().copied().filter(|v| v.is_finite()).collect();
    if valid.is_empty() {
        return None;
    }
    valid.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let mid = valid.len() / 2;
    if valid.len() % 2 == 0 {
        Some((valid[mid - 1] + valid[mid]) / 2.0)
    } else {
        Some(valid[mid])
    }
}

fn estimate_depletion_slope(pairs: &[(f64, f64)]) -> Option<f64> {
    let valid_pairs: Vec<(f64, f64)> = pairs
        .iter()
        .copied()
        .filter(|(x, y)| x.is_finite() && y.is_finite())
        .collect();
    if valid_pairs.len() < 2 {
        return None;
    }
    let n = valid_pairs.len() as f64;
    let mean_x = valid_pairs.iter().map(|(x, _)| *x).sum::<f64>() / n;
    let mean_y = valid_pairs.iter().map(|(_, y)| *y).sum::<f64>() / n;
    let (mut ss_xx, mut ss_xy) = (0.0, 0.0);
    for (x, y) in valid_pairs {
        let dx = x - mean_x;
        ss_xx += dx * dx;
        ss_xy += dx * (y - mean_y);
    }
    (ss_xx > 1e-9).then(|| (ss_xy / ss_xx).clamp(0.0, 5.0))
}

impl PersonalCalibrationProfile {
    /// Construct calibration profile enforcing pre-registered DOCAS-PILOT-1 cohort rules:
    /// Cohorts 1–3 evaluate multi-day S and C channels; Cohort 4 (1-day) is barred from S-channel.
    #[must_use]
    pub fn for_cohort(user_id: &str, cohort_stage: u8) -> Self {
        let stage = cohort_stage.clamp(1, 4);
        Self {
            user_id: user_id.to_string(),
            cohort_stage: stage,
            s_channel_eligible: stage <= 3,
            ..Self::default()
        }
    }

    /// Empirically compute personal calibration baselines from observed biometric streams.
    #[must_use]
    pub fn calibrate_from_observations(
        user_id: &str,
        cohort_stage: u8,
        obs: &CalibrationObservations,
    ) -> Self {
        let mut profile = Self::for_cohort(user_id, cohort_stage);
        if let Some(m) = median_of(&obs.hrv_rmssd_samples) {
            profile.hrv_rmssd_baseline_ms = m.clamp(10.0, 200.0);
        }
        if let Some(m) = mean_of(&obs.faa_samples) {
            profile.faa_baseline = m.clamp(-2.0, 2.0);
        }
        if let Some(m) = median_of(&obs.glucose_samples) {
            profile.glucose_baseline_mgdl = m.clamp(50.0, 300.0);
        }
        if let Some(m) = mean_of(&obs.fnirs_hbo2_samples) {
            profile.fnirs_hbo2_baseline_umol = m.clamp(0.0, 20.0);
        }
        if let Some(m) = mean_of(&obs.sleeping_wrist_temp_samples) {
            profile.sleeping_wrist_temp_baseline_c = m.clamp(34.0, 39.0);
        }
        if let Some(m) = mean_of(&obs.lambda_samples) {
            profile.lambda_mean = m.clamp(0.05, 1.50);
        }
        if let Some(slope) = estimate_depletion_slope(&obs.financial_depletion_pairs) {
            profile.financial_depletion_slope = slope;
        }
        profile
    }
}
