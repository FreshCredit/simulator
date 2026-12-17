//! Experiment metric extraction implementations

use super::stats::*;
use super::types::*;
use super::ExperimentRunner;
use sim_core::Simulation;
use std::collections::HashMap;

impl ExperimentRunner {
    pub(crate) fn extract_metrics(
        sim: &Simulation,
        exp_type: &ExperimentType,
    ) -> HashMap<String, f64> {
        match exp_type.paper() {
            "GTT" => Self::extract_gtt_metrics(sim, exp_type),
            "DOCAS" => Self::extract_docas_metrics(sim, exp_type),
            "PDE4B" => Self::extract_pde4b_metrics(sim, exp_type),
            "Emotion" => Self::extract_emotion_metrics(sim, exp_type),
            "Linguistics" => Self::extract_linguistics_metrics(sim, exp_type),
            "Philosophy" => Self::extract_philosophy_metrics(sim, exp_type),
            "Culture" => Self::extract_culture_metrics(sim, exp_type),
            "Economics" => Self::extract_economics_metrics(sim, exp_type),
            "GameTheory" => Self::extract_gametheory_metrics(sim, exp_type),
            "TFP" => Self::extract_tfp_metrics(sim, exp_type),
            "Meaning" => Self::extract_meaning_metrics(sim, exp_type),
            "Music" => Self::extract_music_metrics(sim, exp_type),
            _ => HashMap::new(),
        }
    }

    fn extract_gtt_metrics(sim: &Simulation, exp_type: &ExperimentType) -> HashMap<String, f64> {
        match exp_type {
            ExperimentType::LambdaUniversality => Self::extract_lambda_universality_metrics(sim),
            ExperimentType::StabilityLaw => Self::extract_stability_law_metrics(sim),
            ExperimentType::CrossDomainCorrelation => {
                Self::extract_cross_domain_correlation_metrics(sim)
            }
            _ => HashMap::new(),
        }
    }

    fn extract_lambda_universality_metrics(sim: &Simulation) -> HashMap<String, f64> {
        let mut metrics = HashMap::new();
        let mut lambdas: Vec<f64> = sim
            .agents
            .iter()
            .filter(|a| a.alive)
            .map(|a| f64::from(a.genome.compute_lambda()))
            .filter(|v| v.is_finite())
            .collect();
        if lambdas.is_empty() {
            metrics.insert("lambda".to_string(), 0.0);
            metrics.insert("lambda_gls".to_string(), 0.0);
            metrics.insert("lambda_bayesian".to_string(), 0.0);
            return metrics;
        }
        lambdas.sort_by(f64::total_cmp);
        let n = lambdas.len() as f64;
        let lambda_direct = lambdas.iter().sum::<f64>() / n;
        let mid = lambdas.len() / 2;
        let lambda_median = if lambdas.len() % 2 == 0 {
            (lambdas[mid - 1] + lambdas[mid]) / 2.0
        } else {
            lambdas[mid]
        };
        let lambda_bayesian = (n * lambda_direct + lambda_median) / (n + 1.0);
        metrics.insert("lambda".to_string(), lambda_direct);
        metrics.insert("lambda_gls".to_string(), lambda_median);
        metrics.insert("lambda_bayesian".to_string(), lambda_bayesian);
        metrics
    }

    fn log_log_power_law_r2(series: &[f64]) -> f64 {
        if series.len() < 4 {
            return 0.0;
        }
        let log_pairs: Vec<(f64, f64)> = series
            .iter()
            .enumerate()
            .skip(1)
            .filter(|(_, &s)| s.is_finite() && s > 1e-6)
            .map(|(t, &s)| ((t as f64).ln(), s.ln()))
            .collect();
        if log_pairs.len() < 3 {
            return 0.0;
        }
        let n = log_pairs.len() as f64;
        let mean_x = log_pairs.iter().map(|(x, _)| x).sum::<f64>() / n;
        let mean_y = log_pairs.iter().map(|(_, y)| y).sum::<f64>() / n;
        let x_scale = log_pairs
            .iter()
            .map(|(x, _)| (x - mean_x).abs())
            .fold(0.0_f64, f64::max);
        let x_abs = log_pairs
            .iter()
            .map(|(x, _)| x.abs())
            .fold(0.0_f64, f64::max);
        if !x_scale.is_finite() || x_scale <= x_abs * f64::EPSILON * 16.0 {
            return 0.0;
        }
        let inv_x = 1.0 / x_scale;
        let sxx_norm: f64 = log_pairs
            .iter()
            .map(|(x, _)| ((x - mean_x) * inv_x).powi(2))
            .sum();
        if sxx_norm <= 0.0 || !sxx_norm.is_finite() {
            return 0.0;
        }
        let sxy_norm: f64 = log_pairs
            .iter()
            .map(|(x, y)| ((x - mean_x) * inv_x) * (y - mean_y))
            .sum();
        let slope = (sxy_norm * inv_x) / sxx_norm;
        let intercept = mean_y - slope * mean_x;
        let actual: Vec<f64> = log_pairs.iter().map(|(_, y)| *y).collect();
        let pred: Vec<f64> = log_pairs
            .iter()
            .map(|(x, _)| intercept + slope * x)
            .collect();
        compute_r2_f64(&actual, &pred)
            .unwrap_or(0.0)
            .clamp(0.0, 1.0)
    }

    fn extract_stability_law_metrics(sim: &Simulation) -> HashMap<String, f64> {
        let mut metrics = HashMap::new();
        let stability_series: Vec<f64> = if sim.metrics.trust_history.len() >= 6 {
            let w = 4usize;
            (w..=sim.metrics.trust_history.len())
                .map(|end| {
                    let slice = &sim.metrics.trust_history[end - w..end];
                    let mean = slice.iter().map(|&v| f64::from(v)).sum::<f64>() / w as f64;
                    let var = slice
                        .iter()
                        .map(|&v| (f64::from(v) - mean).powi(2))
                        .sum::<f64>()
                        / (w - 1) as f64;
                    1.0 / (1.0 + 10.0 * var)
                })
                .collect()
        } else {
            let min_hist = sim
                .agents
                .iter()
                .filter(|a| a.alive)
                .map(|a| a.tau_history.len())
                .min()
                .unwrap_or(0);
            if min_hist < 4 || sim.agents.is_empty() {
                Vec::new()
            } else {
                (0..min_hist)
                    .map(|t| {
                        let vals: Vec<f64> = sim
                            .agents
                            .iter()
                            .filter(|a| a.alive)
                            .map(|a| f64::from(a.tau_history[t]))
                            .collect();
                        let mean = vals.iter().sum::<f64>() / vals.len() as f64;
                        let var = vals.iter().map(|&v| (v - mean).powi(2)).sum::<f64>()
                            / (vals.len().saturating_sub(1).max(1)) as f64;
                        1.0 / (1.0 + 10.0 * var)
                    })
                    .collect()
            }
        };
        let r2 = Self::log_log_power_law_r2(&stability_series);
        metrics.insert("stability_r2".to_string(), r2);
        metrics
    }

    fn extract_cross_domain_correlation_metrics(sim: &Simulation) -> HashMap<String, f64> {
        let mut metrics = HashMap::new();
        let living: Vec<&sim_core::agent::Agent> = sim.agents.iter().filter(|a| a.alive).collect();
        if living.len() < 2 {
            metrics.insert("cross_domain_r".to_string(), 0.0);
            metrics.insert("r_social_economic".to_string(), 0.0);
            metrics.insert("r_social_cognitive".to_string(), 0.0);
            return metrics;
        }
        let social_trust: Vec<f32> = living.iter().map(|a| a.docas.compute_tau()).collect();
        let economic_trust: Vec<f32> = living.iter().map(|a| a.economics.bond_density).collect();
        let cognitive_trust: Vec<f32> = living.iter().map(|a| a.cognitive_bandwidth).collect();
        let r_soc_econ = compute_correlation_single(&social_trust, &economic_trust);
        let r_soc_cog = compute_correlation_single(&social_trust, &cognitive_trust);
        let r_econ_cog = compute_correlation_single(&economic_trust, &cognitive_trust);
        let mean_cross_r = (r_soc_econ + r_soc_cog + r_econ_cog) / 3.0;
        metrics.insert("cross_domain_r".to_string(), mean_cross_r as f64);
        metrics.insert("r_social_economic".to_string(), r_soc_econ as f64);
        metrics.insert("r_social_cognitive".to_string(), r_soc_cog as f64);
        metrics
    }

    /// Compute Pearson correlation for paired data
    fn _compute_correlation_paired(data: &[(f64, f64)]) -> f64 {
        if data.len() < 2 {
            return 0.0;
        }

        let n = data.len() as f64;
        let mean_x = data.iter().map(|(x, _)| x).sum::<f64>() / n;
        let mean_y = data.iter().map(|(_, y)| y).sum::<f64>() / n;

        let num: f64 = data.iter().map(|(x, y)| (x - mean_x) * (y - mean_y)).sum();
        let denom_x: f64 = data.iter().map(|(x, _)| (x - mean_x).powi(2)).sum();
        let denom_y: f64 = data.iter().map(|(_, y)| (y - mean_y).powi(2)).sum();

        if denom_x > 0.0 && denom_y > 0.0 {
            (num / (denom_x.sqrt() * denom_y.sqrt())).clamp(-1.0, 1.0)
        } else {
            0.0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_compute_correlation_paired() {
        let pairs = vec![(1.0, 1.0), (2.0, 2.0), (3.0, 3.0)];
        let r = ExperimentRunner::_compute_correlation_paired(&pairs);
        assert!((r - 1.0).abs() < 1e-5);
    }
}
