// TAG: surface=simulation owner=research-team rule=SIM-001
//! Heterogeneity estimators and model fit for meta-analysis

use super::dist::chi_square_cdf;
use super::types::*;

/// Relative variance floor applied after median-variance equilibration to eliminate division-by-zero singularities.
pub const RELATIVE_VARIANCE_FLOOR: f64 = 1e-12;

fn median_positive_scale(values: impl Iterator<Item = f64>) -> f64 {
    let mut pos: Vec<f64> = values.filter(|v| v.is_finite() && *v > 0.0).collect();
    if pos.is_empty() {
        return 1.0;
    }
    pos.sort_by(f64::total_cmp);
    pos[pos.len() / 2]
}

fn equilibrate_variances(studies: &[Study], variances: &[f64]) -> (f64, Vec<f64>, Vec<f64>) {
    let count = studies.len().min(variances.len());
    let var_scale = median_positive_scale(variances.iter().take(count).copied());
    let se_scale = var_scale.sqrt();
    let norm_effects: Vec<f64> = studies
        .iter()
        .take(count)
        .map(|s| s.effect_size / se_scale)
        .collect();
    let norm_vars: Vec<f64> = variances
        .iter()
        .take(count)
        .map(|&v| (v / var_scale).max(RELATIVE_VARIANCE_FLOOR))
        .collect();
    (var_scale, norm_effects, norm_vars)
}

/// Estimate between-study variance (tau²)
#[must_use]
pub fn estimate_tau_squared(
    config: &MetaAnalysisConfig,
    studies: &[Study],
    variances: &[f64],
) -> f64 {
    match config.heterogeneity_method {
        HeterogeneityMethod::DerSimonianLaird => der_simonian_laird(studies, variances),
        HeterogeneityMethod::Hedges => hedges_estimator(studies, variances),
        HeterogeneityMethod::HunterSchmidt => hunter_schmidt(studies, variances),
        HeterogeneityMethod::MaximumLikelihood => maximum_likelihood_estimator(studies, variances),
        HeterogeneityMethod::REML => reml_estimator(studies, variances),
    }
}

#[inline]
fn eval_norm_ml_ll_and_step(
    norm_effects: &[f64],
    norm_vars: &[f64],
    tau_sq: f64,
) -> Option<(f64, f64)> {
    let count = norm_effects.len();
    if count == 0 {
        return None;
    }
    let weights: Vec<f64> = norm_vars
        .iter()
        .map(|&v| 1.0 / (v + tau_sq).max(RELATIVE_VARIANCE_FLOOR))
        .collect();
    let sum_w: f64 = weights.iter().sum();
    if !sum_w.is_finite() || sum_w <= 0.0 {
        return None;
    }
    let mu_hat = norm_effects
        .iter()
        .zip(weights.iter())
        .map(|(&y, &w)| y * w)
        .sum::<f64>()
        / sum_w;

    let (mut score, mut info, mut sum_log_v, mut rss) = (0.0, 0.0, 0.0, 0.0);
    for (&y, (&w, &v)) in norm_effects
        .iter()
        .zip(weights.iter().zip(norm_vars.iter()))
    {
        let diff = y - mu_hat;
        let w_sq = w * w;
        let total_v = (v + tau_sq).max(RELATIVE_VARIANCE_FLOOR);
        sum_log_v += total_v.ln();
        rss += diff * diff * w;
        score += -0.5 * w + 0.5 * w_sq * diff * diff;
        info += 0.5 * w_sq;
    }
    let ll =
        -0.5 * (count as f64) * (2.0 * std::f64::consts::PI).ln() - 0.5 * sum_log_v - 0.5 * rss;
    let step = if info.is_finite() && info > f64::MIN_POSITIVE {
        score / info
    } else {
        0.0
    };
    Some((ll, step))
}

#[inline]
fn norm_der_simonian_laird(norm_effects: &[f64], norm_vars: &[f64]) -> f64 {
    let count = norm_effects.len().min(norm_vars.len());
    if count < 2 {
        return 0.0;
    }
    let k = count as f64;
    let fixed_weights: Vec<f64> = norm_vars.iter().take(count).map(|&v| 1.0 / v).collect();
    let sum_w: f64 = fixed_weights.iter().sum();
    if !sum_w.is_finite() || sum_w <= 0.0 {
        return 0.0;
    }
    let mean_fe = norm_effects
        .iter()
        .zip(fixed_weights.iter())
        .map(|(&y, &w)| y * w)
        .sum::<f64>()
        / sum_w;
    let q: f64 = norm_effects
        .iter()
        .zip(fixed_weights.iter())
        .map(|(&y, &w)| w * (y - mean_fe).powi(2))
        .sum();
    let sum_w2: f64 = fixed_weights.iter().map(|&w| w * w).sum();
    let c = sum_w - sum_w2 / sum_w;
    let num = q - (k - 1.0);
    if num > 0.0 && c > 0.0 {
        num / c
    } else {
        0.0
    }
}

/// Maximum Likelihood estimator for tau² (Viechtbauer 2005), median-variance equilibrated with step-halving Fisher scoring.
#[must_use]
pub fn maximum_likelihood_estimator(studies: &[Study], variances: &[f64]) -> f64 {
    let count = studies.len().min(variances.len());
    if count < 2 {
        return 0.0;
    }
    let (var_scale, norm_effects, norm_vars) = equilibrate_variances(studies, variances);
    let mut tau_sq = norm_der_simonian_laird(&norm_effects, &norm_vars);

    for _ in 0..100 {
        let Some((cur_ll, mut step)) = eval_norm_ml_ll_and_step(&norm_effects, &norm_vars, tau_sq)
        else {
            break;
        };
        if step.abs() <= 1e-10 * tau_sq.max(1.0) {
            break;
        }
        let mut accepted = (tau_sq + step).max(0.0);
        for _ in 0..8 {
            let candidate = (tau_sq + step).max(0.0);
            if let Some((cand_ll, _)) =
                eval_norm_ml_ll_and_step(&norm_effects, &norm_vars, candidate)
            {
                if cand_ll >= cur_ll - 1e-12 || step.abs() <= 1e-10 * tau_sq.max(1.0) {
                    accepted = candidate;
                    break;
                }
            }
            step *= 0.5;
        }
        let delta = (accepted - tau_sq).abs();
        tau_sq = accepted;
        if delta <= 1e-10 * tau_sq.max(1.0) {
            break;
        }
    }

    tau_sq * var_scale
}

#[inline]
fn eval_norm_reml_ll_and_step(
    norm_effects: &[f64],
    norm_vars: &[f64],
    tau_sq: f64,
) -> Option<(f64, f64)> {
    let count = norm_effects.len();
    if count < 2 {
        return None;
    }
    let weights: Vec<f64> = norm_vars
        .iter()
        .map(|&v| 1.0 / (v + tau_sq).max(RELATIVE_VARIANCE_FLOOR))
        .collect();
    let sum_w: f64 = weights.iter().sum();
    if !sum_w.is_finite() || sum_w <= 0.0 {
        return None;
    }
    let mu_hat = norm_effects
        .iter()
        .zip(weights.iter())
        .map(|(&y, &w)| y * w)
        .sum::<f64>()
        / sum_w;

    let sum_w2: f64 = weights.iter().map(|&w| w * w).sum();
    let sum_w3: f64 = weights.iter().map(|&w| w * w * w).sum();

    let (mut weighted_ss_sq, mut sum_log_v, mut rss) = (0.0, 0.0, 0.0);
    for (&y, (&w, &v)) in norm_effects
        .iter()
        .zip(weights.iter().zip(norm_vars.iter()))
    {
        let diff = y - mu_hat;
        let total_v = (v + tau_sq).max(RELATIVE_VARIANCE_FLOOR);
        sum_log_v += total_v.ln();
        rss += diff * diff * w;
        weighted_ss_sq += w * w * diff * diff;
    }

    let k = count as f64;
    let ll = -0.5 * (k - 1.0) * (2.0 * std::f64::consts::PI).ln() + 0.5 * k.ln()
        - 0.5 * sum_log_v
        - 0.5 * sum_w.ln()
        - 0.5 * rss;
    let score = -0.5 * (sum_w - sum_w2 / sum_w) + 0.5 * weighted_ss_sq;
    let info = 0.5 * (sum_w2 - 2.0 * sum_w3 / sum_w + (sum_w2 * sum_w2) / (sum_w * sum_w));
    let step = if info.is_finite() && info > f64::MIN_POSITIVE {
        score / info
    } else {
        0.0
    };
    Some((ll, step))
}

/// Restricted Maximum Likelihood (REML) estimator for tau² (Viechtbauer 2005), median-variance equilibrated with step-halving Fisher scoring.
#[must_use]
pub fn reml_estimator(studies: &[Study], variances: &[f64]) -> f64 {
    let count = studies.len().min(variances.len());
    if count < 2 {
        return 0.0;
    }
    let (var_scale, norm_effects, norm_vars) = equilibrate_variances(studies, variances);
    let mut tau_sq = norm_der_simonian_laird(&norm_effects, &norm_vars);

    for _ in 0..100 {
        let Some((cur_ll, mut step)) =
            eval_norm_reml_ll_and_step(&norm_effects, &norm_vars, tau_sq)
        else {
            break;
        };
        if step.abs() <= 1e-10 * tau_sq.max(1.0) {
            break;
        }
        let mut accepted = (tau_sq + step).max(0.0);
        for _ in 0..8 {
            let candidate = (tau_sq + step).max(0.0);
            if let Some((cand_ll, _)) =
                eval_norm_reml_ll_and_step(&norm_effects, &norm_vars, candidate)
            {
                if cand_ll >= cur_ll - 1e-12 || step.abs() <= 1e-10 * tau_sq.max(1.0) {
                    accepted = candidate;
                    break;
                }
            }
            step *= 0.5;
        }
        let delta = (accepted - tau_sq).abs();
        tau_sq = accepted;
        if delta <= 1e-10 * tau_sq.max(1.0) {
            break;
        }
    }

    tau_sq * var_scale
}

/// DerSimonian-Laird estimator
#[must_use]
pub fn der_simonian_laird(studies: &[Study], variances: &[f64]) -> f64 {
    let count = studies.len().min(variances.len());
    if count < 2 {
        return 0.0;
    }
    let (var_scale, norm_effects, norm_vars) = equilibrate_variances(studies, variances);
    norm_der_simonian_laird(&norm_effects, &norm_vars) * var_scale
}

fn l_inf_joint_scale(studies: &[Study], variances: &[f64]) -> f64 {
    let count = studies.len().min(variances.len());
    let mut scale = 0.0_f64;
    for (s, &v) in studies.iter().zip(variances.iter()).take(count) {
        if s.effect_size.is_finite() {
            scale = scale.max(s.effect_size.abs());
        }
        if v.is_finite() && v > 0.0 {
            scale = scale.max(v.sqrt());
        }
    }
    if scale.is_finite() && scale > f64::MIN_POSITIVE {
        scale
    } else {
        1.0
    }
}

/// Hedges estimator (L_inf joint-equilibrated without floor bias)
#[must_use]
pub fn hedges_estimator(studies: &[Study], variances: &[f64]) -> f64 {
    let count = studies.len().min(variances.len());
    if count < 2 {
        return 0.0;
    }
    let scale = l_inf_joint_scale(studies, variances);
    let k = count as f64;

    let norm_effects: Vec<f64> = studies
        .iter()
        .take(count)
        .map(|s| s.effect_size / scale)
        .collect();
    let norm_vars: Vec<f64> = variances
        .iter()
        .take(count)
        .map(|&v| {
            if v.is_finite() && v > 0.0 {
                (v / scale) / scale
            } else {
                0.0
            }
        })
        .collect();

    let mean_unweighted: f64 = norm_effects.iter().sum::<f64>() / k;
    let ssq: f64 = norm_effects
        .iter()
        .map(|&y| (y - mean_unweighted).powi(2))
        .sum();
    let expected_var: f64 = norm_vars.iter().sum::<f64>() / k;

    let denom = (k - 1.0).max(1.0);
    let numerator = ssq - denom * expected_var;
    if numerator > 0.0 {
        (numerator / denom) * scale * scale
    } else {
        0.0
    }
}

/// Hunter-Schmidt estimator (L_inf joint-equilibrated & probability-normalized sample weights)
#[must_use]
pub fn hunter_schmidt(studies: &[Study], variances: &[f64]) -> f64 {
    let count = studies.len().min(variances.len());
    if count == 0 {
        return 0.0;
    }
    let total_n: f64 = studies
        .iter()
        .take(count)
        .map(|s| s.sample_size.max(1) as f64)
        .sum();
    if total_n <= 0.0 || !total_n.is_finite() {
        return 0.0;
    }

    let scale = l_inf_joint_scale(studies, variances);
    let probs: Vec<f64> = studies
        .iter()
        .take(count)
        .map(|s| (s.sample_size.max(1) as f64) / total_n)
        .collect();
    let norm_effects: Vec<f64> = studies
        .iter()
        .take(count)
        .map(|s| s.effect_size / scale)
        .collect();
    let norm_vars: Vec<f64> = variances
        .iter()
        .take(count)
        .map(|&v| {
            if v.is_finite() && v > 0.0 {
                (v / scale) / scale
            } else {
                0.0
            }
        })
        .collect();

    let mean_es: f64 = norm_effects
        .iter()
        .zip(probs.iter())
        .map(|(&y, &p)| y * p)
        .sum();
    let var_observed: f64 = norm_effects
        .iter()
        .zip(probs.iter())
        .map(|(&y, &p)| p * (y - mean_es).powi(2))
        .sum();
    let avg_var: f64 = norm_vars
        .iter()
        .zip(probs.iter())
        .map(|(&v, &p)| p * v)
        .sum();

    if var_observed > avg_var {
        (var_observed - avg_var) * scale * scale
    } else {
        0.0
    }
}

/// Calculate heterogeneity statistics
#[must_use]
pub fn calculate_heterogeneity(
    studies: &[Study],
    _weights: &[f64],
    variances: &[f64],
    tau_squared: f64,
) -> HeterogeneityStats {
    let k = studies.len().min(variances.len());
    let df = k.saturating_sub(1);
    let (_var_scale, norm_effects, norm_vars) = equilibrate_variances(studies, variances);

    let fixed_weights: Vec<f64> = norm_vars.iter().map(|&v| 1.0 / v).collect();
    let sum_w: f64 = fixed_weights.iter().sum();
    let weighted_sum: f64 = norm_effects
        .iter()
        .zip(fixed_weights.iter())
        .map(|(&y, &w)| y * w)
        .sum();
    let mean_fe = if sum_w.is_finite() && sum_w > 0.0 {
        weighted_sum / sum_w
    } else {
        0.0
    };

    let q: f64 = norm_effects
        .iter()
        .zip(fixed_weights.iter())
        .map(|(&y, &w)| w * (y - mean_fe).powi(2))
        .sum();

    let q_pvalue = if df > 0 && q.is_finite() && q > 0.0 {
        let p = 1.0 - chi_square_cdf(q, df as f64);
        if p.is_finite() {
            p.clamp(0.0, 1.0)
        } else {
            1.0
        }
    } else {
        1.0
    };

    let i_squared = if q.is_finite() && q > 0.0 && k > 1 {
        ((q - df as f64) / q * 100.0).clamp(0.0, 100.0)
    } else {
        0.0
    };

    let h_squared = if df > 0 && q.is_finite() {
        (q / df as f64).max(1.0)
    } else {
        1.0
    };
    let tau = tau_squared.max(0.0).sqrt();

    HeterogeneityStats {
        q,
        df,
        q_pvalue,
        i_squared,
        h_squared,
        tau_squared,
        tau,
    }
}

fn compute_model_ll_and_keff_with_tau_norm(
    config: &MetaAnalysisConfig,
    valid_studies: &[&Study],
    pooled_effect: f64,
    tau_norm: f64,
    se_scale: f64,
) -> (f64, f64) {
    let k = valid_studies.len() as f64;
    let mu_norm = pooled_effect / se_scale;
    let (mut sum_log_v, mut rss, mut sum_w) = (0.0, 0.0, 0.0);
    for s in valid_studies {
        let se_norm = s.standard_error / se_scale;
        let total_var = (se_norm * se_norm + tau_norm).max(RELATIVE_VARIANCE_FLOOR);
        let diff = (s.effect_size / se_scale) - mu_norm;
        sum_log_v += total_var.ln();
        rss += diff * diff / total_var;
        sum_w += 1.0 / total_var;
    }
    let is_reml = matches!(config.heterogeneity_method, HeterogeneityMethod::REML)
        && !matches!(config.model, MetaAnalysisModel::FixedEffect);
    if is_reml && sum_w.is_finite() && sum_w > 0.0 {
        let ll_reml_norm = -0.5 * (k - 1.0) * (2.0 * std::f64::consts::PI).ln() + 0.5 * k.ln()
            - 0.5 * sum_log_v
            - 0.5 * sum_w.ln()
            - 0.5 * rss;
        (ll_reml_norm - (k - 1.0) * se_scale.ln(), (k - 1.0).max(1.0))
    } else {
        let ll_ml_norm = -0.5 * k * (2.0 * std::f64::consts::PI).ln() - 0.5 * sum_log_v - 0.5 * rss;
        (ll_ml_norm - k * se_scale.ln(), k)
    }
}

/// Calculate model fit statistics using pre-equilibrated dimensionless `tau_norm` (immune to `se_scale^2` overflow/underflow).
#[must_use]
pub(crate) fn calculate_model_fit_from_norm(
    config: &MetaAnalysisConfig,
    studies: &[Study],
    pooled_effect: f64,
    tau_norm: f64,
    se_scale: f64,
) -> ModelFitStats {
    let valid_studies: Vec<&Study> = studies
        .iter()
        .filter(|s| {
            s.effect_size.is_finite() && s.standard_error.is_finite() && s.standard_error > 0.0
        })
        .collect();
    if valid_studies.len() < 2 {
        return ModelFitStats {
            log_likelihood: None,
            aic: None,
            bic: None,
            r_squared: None,
        };
    }

    let tau_n = if tau_norm.is_finite() && tau_norm > 0.0 {
        tau_norm
    } else {
        0.0
    };
    let mu = if pooled_effect.is_finite() {
        pooled_effect
    } else {
        0.0
    };
    let safe_se_scale = if se_scale.is_finite() && se_scale > 0.0 {
        se_scale
    } else {
        1.0
    };
    let (log_lik, k_eff) =
        compute_model_ll_and_keff_with_tau_norm(config, &valid_studies, mu, tau_n, safe_se_scale);
    let parms = if matches!(config.model, MetaAnalysisModel::FixedEffect) {
        1.0
    } else {
        2.0
    };
    let aic = -2.0 * log_lik + 2.0 * parms;
    let bic = -2.0 * log_lik + parms * k_eff.ln();

    ModelFitStats {
        log_likelihood: Some(log_lik),
        aic: Some(aic),
        bic: Some(bic),
        r_squared: None,
    }
}

/// Calculate model fit statistics honoring model dimensionality (`p = 1` for FixedEffect,
/// `p = 2` for RandomEffects/Mixed even when `tau_squared == 0`) and exact `metafor` REML
/// restricted log-likelihood when `HeterogeneityMethod::REML` is configured.
#[must_use]
pub fn calculate_model_fit_with_config(
    config: &MetaAnalysisConfig,
    studies: &[Study],
    _study_results: &[StudyResult],
    pooled_effect: f64,
    tau_squared: f64,
) -> ModelFitStats {
    let valid_studies: Vec<&Study> = studies
        .iter()
        .filter(|s| {
            s.effect_size.is_finite() && s.standard_error.is_finite() && s.standard_error > 0.0
        })
        .collect();
    if valid_studies.len() < 2 {
        return ModelFitStats {
            log_likelihood: None,
            aic: None,
            bic: None,
            r_squared: None,
        };
    }

    let se_scale = median_positive_scale(valid_studies.iter().map(|s| s.standard_error));
    let tau_norm = if tau_squared.is_finite() && tau_squared > 0.0 {
        let ratio = tau_squared.sqrt() / se_scale;
        ratio * ratio
    } else {
        0.0
    };
    calculate_model_fit_from_norm(config, studies, pooled_effect, tau_norm, se_scale)
}

/// Calculate model fit statistics (default random-effects configuration).
#[must_use]
pub fn calculate_model_fit(
    studies: &[Study],
    study_results: &[StudyResult],
    pooled_effect: f64,
    tau_squared: f64,
) -> ModelFitStats {
    calculate_model_fit_with_config(
        &MetaAnalysisConfig::default(),
        studies,
        study_results,
        pooled_effect,
        tau_squared,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_heterogeneity_empty_studies() {
        let empty_studies: Vec<Study> = Vec::new();
        let variances: Vec<f64> = Vec::new();
        let config = MetaAnalysisConfig::default();
        let tau_sq = estimate_tau_squared(&config, &empty_studies, &variances);
        assert_eq!(tau_sq, 0.0);
    }

    #[test]
    fn test_h_squared_homogeneous_lower_bound_is_one() {
        let studies = vec![
            Study {
                id: "1".to_string(),
                name: "Study 1".to_string(),
                effect_size: 0.5,
                standard_error: 0.1,
                sample_size: 100,
                confidence_interval: None,
                year: None,
                source: StudySource::Empirical,
                metadata: std::collections::HashMap::new(),
            },
            Study {
                id: "2".to_string(),
                name: "Study 2".to_string(),
                effect_size: 0.5, // Identical effect => Q = 0
                standard_error: 0.1,
                sample_size: 100,
                confidence_interval: None,
                year: None,
                source: StudySource::Empirical,
                metadata: std::collections::HashMap::new(),
            },
        ];
        let variances = vec![0.01, 0.01];
        let weights = vec![100.0, 100.0];
        let stats = calculate_heterogeneity(&studies, &weights, &variances, 0.0);
        assert_eq!(stats.q, 0.0);
        assert_eq!(stats.i_squared, 0.0);
        assert_eq!(stats.h_squared, 1.0); // Must be clamped at 1.0, never 0.0
    }

    #[test]
    fn test_zero_variance_and_mismatched_slices_do_not_produce_nan() {
        let studies = vec![
            Study {
                id: "1".to_string(),
                name: "Study 1".to_string(),
                effect_size: 0.4,
                standard_error: 0.0,
                sample_size: 50,
                confidence_interval: None,
                year: None,
                source: StudySource::Empirical,
                metadata: std::collections::HashMap::new(),
            },
            Study {
                id: "2".to_string(),
                name: "Study 2".to_string(),
                effect_size: 0.6,
                standard_error: 0.1,
                sample_size: 60,
                confidence_interval: None,
                year: None,
                source: StudySource::Empirical,
                metadata: std::collections::HashMap::new(),
            },
        ];
        // One variance is 0.0, second is 0.02, extra variance element to test mismatch
        let variances = vec![0.0, 0.02, 0.05];
        let weights = vec![1.0, 1.0];

        let tau_dl = der_simonian_laird(&studies, &variances);
        assert!(tau_dl.is_finite());
        assert!(!tau_dl.is_nan());

        let tau_ml = maximum_likelihood_estimator(&studies, &variances);
        assert!(tau_ml.is_finite());
        assert!(!tau_ml.is_nan());

        let tau_reml = reml_estimator(&studies, &variances);
        assert!(tau_reml.is_finite());
        assert!(!tau_reml.is_nan());

        let stats = calculate_heterogeneity(&studies, &weights, &variances, tau_dl);
        assert!(stats.q.is_finite());
        assert!(!stats.q.is_nan());
        assert!(stats.h_squared >= 1.0);
    }

    #[test]
    fn test_i_squared_clamped_to_unit_percent_interval() {
        let studies = vec![
            Study {
                id: "1".to_string(),
                name: "Study 1".to_string(),
                effect_size: -10.0,
                standard_error: 0.01,
                sample_size: 100,
                confidence_interval: None,
                year: None,
                source: StudySource::Empirical,
                metadata: std::collections::HashMap::new(),
            },
            Study {
                id: "2".to_string(),
                name: "Study 2".to_string(),
                effect_size: 10.0,
                standard_error: 0.01,
                sample_size: 100,
                confidence_interval: None,
                year: None,
                source: StudySource::Empirical,
                metadata: std::collections::HashMap::new(),
            },
        ];
        let variances = vec![0.0001, 0.0001];
        let weights = vec![10000.0, 10000.0];
        let stats = calculate_heterogeneity(&studies, &weights, &variances, 5.0);
        assert!(stats.i_squared >= 0.0 && stats.i_squared <= 100.0);
        assert!(stats.tau >= 0.0 && stats.tau.is_finite());

        let fit = calculate_model_fit(&studies, &[], 0.0, 0.0);
        assert!(
            fit.r_squared.is_none(),
            "Intercept-only meta-analysis must report r_squared = None rather than spurious 1.0"
        );

        // Continuity across tau^2 = 0 vs tau^2 = 1e-14 (no discontinuous AIC jump)
        let fit_eps = calculate_model_fit(&studies, &[], 0.0, 1e-14);
        assert!((fit.aic.unwrap() - fit_eps.aic.unwrap()).abs() < 1e-3);

        // REML fit uses restricted log-likelihood (distinct from ML log-likelihood)
        let reml_cfg = MetaAnalysisConfig {
            heterogeneity_method: HeterogeneityMethod::REML,
            ..Default::default()
        };
        let fit_reml = calculate_model_fit_with_config(&reml_cfg, &studies, &[], 0.0, 0.0);
        assert!(
            (fit_reml.log_likelihood.unwrap() - fit.log_likelihood.unwrap()).abs() > 0.1,
            "REML log-likelihood must include restricted contrast determinant"
        );
    }

    #[test]
    fn test_hedges_and_hunter_schmidt_l_inf_equilibration_zero_variance_no_overflow() {
        let big_studies = vec![
            Study {
                id: "1".to_string(),
                name: "Big 1".to_string(),
                effect_size: -1.0e150,
                standard_error: 0.0,
                sample_size: 10_000_000_000,
                confidence_interval: None,
                year: None,
                source: StudySource::Empirical,
                metadata: std::collections::HashMap::new(),
            },
            Study {
                id: "2".to_string(),
                name: "Big 2".to_string(),
                effect_size: 1.0e150,
                standard_error: 0.0,
                sample_size: 10_000_000_000,
                confidence_interval: None,
                year: None,
                source: StudySource::Empirical,
                metadata: std::collections::HashMap::new(),
            },
        ];
        let zero_vars = vec![0.0, 0.0];
        let tau_h = hedges_estimator(&big_studies, &zero_vars);
        let tau_hs = hunter_schmidt(&big_studies, &zero_vars);
        assert!(tau_h.is_finite() && tau_h > 0.0);
        assert!(tau_hs.is_finite() && tau_hs > 0.0);
    }
}
