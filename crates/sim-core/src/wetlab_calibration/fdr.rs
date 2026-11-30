//! Wing-Kristofferson timing decomposition and Benjamini-Yekutieli / Romano-Wolf multiplicity control.

use serde::{Deserialize, Serialize};

/// Result of Wing-Kristofferson (1973) motor timing decomposition
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WingKristoffersonResult {
    /// Mean inter-tap interval in ms
    pub mean_iti_ms: f64,
    /// Standard deviation of ITI in ms
    pub sd_iti_ms: f64,
    /// Coefficient of variation (CV_ITI %)
    pub cv_iti_pct: f64,
    /// Central clock variance estimate (sigma^2_clock)
    pub sigma_clock_sq: f64,
    /// Peripheral motor execution delay variance estimate (sigma^2_motor)
    pub sigma_motor_sq: f64,
    /// Empirical lag-1 autocovariance
    pub autocov_lag1: f64,
}

/// Computes Wing-Kristofferson (1973) timing decomposition on inter-tap intervals (ms)
/// with Vorberg & Wing (1996) OLS linear tempo detrending to prevent drift bias.
#[must_use]
pub fn wing_kristofferson_decomposition(itis_ms: &[f64]) -> Option<WingKristoffersonResult> {
    let n = itis_ms.len();
    if n < 4 || itis_ms.iter().any(|v| !v.is_finite()) {
        return None;
    }

    let n_f = n as f64;
    let mean_iti = itis_ms.iter().sum::<f64>() / n_f;
    if mean_iti <= 0.0 {
        return None;
    }

    let t_mean = (n_f - 1.0) / 2.0;
    let ss_tt = (n_f * (n_f * n_f - 1.0)) / 12.0;
    let ss_ty: f64 = itis_ms
        .iter()
        .enumerate()
        .map(|(t, &y)| ((t as f64) - t_mean) * (y - mean_iti))
        .sum();
    let beta_1 = if ss_tt > 1e-12 { ss_ty / ss_tt } else { 0.0 };

    let residuals: Vec<f64> = itis_ms
        .iter()
        .enumerate()
        .map(|(t, &y)| y - (mean_iti + beta_1 * ((t as f64) - t_mean)))
        .collect();

    let df = (n - 2).max(1) as f64;
    let var_total = residuals.iter().map(|&e| e * e).sum::<f64>() / df;
    let sd_iti = var_total.max(0.0).sqrt();
    let cv_iti_pct = (sd_iti / mean_iti.max(1e-4)) * 100.0;

    let lag_pairs = (n - 1).max(1) as f64;
    let cov_lag1 = (0..n - 1)
        .map(|i| residuals[i] * residuals[i + 1])
        .sum::<f64>()
        / lag_pairs;

    let sigma_motor_sq = (-cov_lag1).max(0.0);
    let sigma_clock_sq = (var_total - 2.0 * sigma_motor_sq).max(0.0);

    Some(WingKristoffersonResult {
        mean_iti_ms: mean_iti,
        sd_iti_ms: sd_iti,
        cv_iti_pct,
        sigma_clock_sq,
        sigma_motor_sq,
        autocov_lag1: cov_lag1,
    })
}

fn sorted_clamped_p_values(p_values: &[f64]) -> Vec<(usize, f64)> {
    let mut indexed: Vec<(usize, f64)> = p_values
        .iter()
        .enumerate()
        .map(|(i, &p)| {
            (
                i,
                if p.is_finite() {
                    p.clamp(0.0, 1.0)
                } else {
                    1.0
                },
            )
        })
        .collect();
    indexed.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
    indexed
}

/// Benjamini-Yekutieli (2001) False Discovery Rate (FDR) control under arbitrary joint statistical dependence.
#[must_use]
pub fn benjamini_yekutieli_fdr(p_values: &[f64], alpha: f64) -> Vec<bool> {
    let m = p_values.len();
    if m == 0 {
        return Vec::new();
    }
    let alpha = if alpha.is_finite() && alpha > 0.0 {
        alpha.min(1.0)
    } else {
        0.05
    };

    let c_m = (1..=m).map(|i| 1.0 / (i as f64)).sum::<f64>();
    let indexed = sorted_clamped_p_values(p_values);

    let mut max_k = 0;
    for (rank, (_, p)) in indexed.iter().enumerate() {
        let threshold = (((rank + 1) as f64) / ((m as f64) * c_m)) * alpha;
        if *p <= threshold {
            max_k = rank + 1;
        }
    }

    let mut rejected = vec![false; m];
    for &(orig_idx, _) in &indexed[..max_k] {
        rejected[orig_idx] = true;
    }
    rejected
}

/// Computes step-up adjusted q-values under Benjamini-Yekutieli (2001) FDR control.
// POT-005: FDR q-values helper
#[must_use]
pub fn benjamini_yekutieli_q_values(p_values: &[f64]) -> Vec<f64> {
    let m = p_values.len();
    if m == 0 {
        return Vec::new();
    }
    let c_m = (1..=m).map(|i| 1.0 / (i as f64)).sum::<f64>();
    let indexed = sorted_clamped_p_values(p_values);

    let mut raw_qs: Vec<f64> = indexed
        .iter()
        .enumerate()
        .map(|(rank, (_, p))| (*p * (m as f64) * c_m / ((rank + 1) as f64)).min(1.0))
        .collect();

    let mut running_min: f64 = 1.0;
    for q in raw_qs.iter_mut().rev() {
        running_min = running_min.min(*q);
        *q = running_min;
    }

    let mut out = vec![0.0; m];
    for (sorted_idx, &(orig_idx, _)) in indexed.iter().enumerate() {
        out[orig_idx] = raw_qs[sorted_idx];
    }
    out
}

/// Romano-Wolf (2005/2016) Stepdown procedure controlling Family-Wise Error Rate (FWER)
#[must_use]
pub fn romano_wolf_stepdown_fwer(
    test_stats: &[f64],
    bootstrap_stats: &[Vec<f64>],
    alpha: f64,
) -> Vec<bool> {
    let m = test_stats.len();
    if m == 0 || bootstrap_stats.is_empty() {
        return vec![false; m];
    }
    let b = bootstrap_stats.len();
    let alpha = if alpha.is_finite() && alpha > 0.0 {
        alpha.min(1.0)
    } else {
        0.05
    };

    let mut rejected = vec![false; m];
    let mut active_indices: Vec<usize> = (0..m).collect();

    while !active_indices.is_empty() {
        let mut max_boot_dist = Vec::with_capacity(b);
        for boot_sample in bootstrap_stats {
            let max_val = active_indices
                .iter()
                .map(|&idx| {
                    if idx < boot_sample.len() && boot_sample[idx].is_finite() {
                        boot_sample[idx].abs()
                    } else {
                        0.0
                    }
                })
                .fold(0.0f64, f64::max);
            max_boot_dist.push(max_val);
        }

        max_boot_dist.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        // Phipson & Smyth (2010) / Davison & Hinkley finite-sample (B + 1) adjustment prevents
        // anti-conservative FWER inflation for small/moderate bootstrap replicate counts B.
        let crit_idx = (((1.0 - alpha) * ((b + 1) as f64)).ceil() as usize).clamp(1, b) - 1;
        let c_crit = max_boot_dist[crit_idx];

        let newly_rejected: Vec<usize> = active_indices
            .iter()
            .copied()
            .filter(|&idx| {
                let t = test_stats[idx];
                t.is_finite() && t.abs() > c_crit
            })
            .collect();

        if newly_rejected.is_empty() {
            break;
        }
        for &idx in &newly_rejected {
            rejected[idx] = true;
        }
        active_indices.retain(|idx| !newly_rejected.contains(idx));
    }

    rejected
}

/// Null-centered Romano-Wolf (2005/2016) Stepdown FWER control for raw uncentered
/// bootstrap draws `T*_{b,j}`. Enforces Romano-Wolf Eq. (3) null centering
/// `|T*_{b,j} - T_j|` prior to stepdown max-stat thresholding so false-positive
/// rates remain controlled even under strong alternative hypotheses.
#[must_use]
pub fn romano_wolf_stepdown_centered(
    observed_stats: &[f64],
    raw_bootstrap_draws: &[Vec<f64>],
    alpha: f64,
) -> Vec<bool> {
    let m = observed_stats.len();
    if m == 0 || raw_bootstrap_draws.is_empty() {
        return vec![false; m];
    }
    let centered: Vec<Vec<f64>> = raw_bootstrap_draws
        .iter()
        .map(|draw| {
            (0..m)
                .map(|j| {
                    let obs = observed_stats[j];
                    let b = draw.get(j).copied().unwrap_or(obs);
                    if obs.is_finite() && b.is_finite() {
                        b - obs
                    } else {
                        0.0
                    }
                })
                .collect()
        })
        .collect();
    romano_wolf_stepdown_fwer(observed_stats, &centered, alpha)
}
