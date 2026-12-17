//! Culture, Economics & Game Theory experiment metric extractors

use super::stats::*;
use super::types::*;
use super::ExperimentRunner;
use sim_core::Simulation;
use std::collections::HashMap;

impl ExperimentRunner {
    pub(super) fn extract_culture_metrics(
        sim: &Simulation,
        exp_type: &ExperimentType,
    ) -> HashMap<String, f64> {
        match exp_type {
            ExperimentType::CulturalQuadrants => Self::extract_cultural_quadrants_metrics(sim),
            ExperimentType::HofstedePrediction => Self::extract_hofstede_prediction_metrics(sim),
            _ => HashMap::new(),
        }
    }

    fn extract_cultural_quadrants_metrics(sim: &Simulation) -> HashMap<String, f64> {
        let mut metrics = HashMap::new();
        let living: Vec<&sim_core::agent::Agent> = sim.agents.iter().filter(|a| a.alive).collect();
        if living.len() < 10 {
            metrics.insert("quadrant_r2".to_string(), 0.0);
            return metrics;
        }
        let mut group_sums: HashMap<u8, (f64, usize)> = HashMap::new();
        let mut samples: Vec<(u8, f64)> = Vec::with_capacity(living.len());
        for agent in &living {
            let bond_density = agent.economics.bond_density;
            let tau_phi = agent
                .philosophical_state
                .as_ref()
                .map_or_else(|| agent.docas.compute_tau(), |p| p.tau_phi);
            let quad = agent
                .cultural_quadrant
                .unwrap_or_else(|| sim_core::culture::compute_quadrant(bond_density, tau_phi));
            let q_key = quadrant_to_f64(quad) as u8;
            let outcome = (f64::from(agent.docas.compute_tau())
                + (1.0 - f64::from(agent.economics.default_probability))
                + f64::from(agent.trust_in_meaning))
                / 3.0;
            let entry = group_sums.entry(q_key).or_insert((0.0, 0));
            entry.0 += outcome;
            entry.1 += 1;
            samples.push((q_key, outcome));
        }
        let actual: Vec<f64> = samples.iter().map(|(_, y)| *y).collect();
        let predicted: Vec<f64> = samples
            .iter()
            .map(|(q, _)| {
                let (sum, cnt) = group_sums[q];
                sum / cnt.max(1) as f64
            })
            .collect();
        let r2 = compute_r2_f64(&actual, &predicted).unwrap_or(0.0);
        metrics.insert("quadrant_r2".to_string(), r2);
        metrics
    }

    fn extract_hofstede_prediction_metrics(sim: &Simulation) -> HashMap<String, f64> {
        let mut metrics = HashMap::new();
        let mut actual: Vec<f64> = Vec::new();
        let mut predicted: Vec<f64> = Vec::new();
        for agent in &sim.agents {
            let bond_density = agent.economics.bond_density;
            let tau_phi = agent
                .philosophical_state
                .as_ref()
                .map_or_else(|| agent.docas.compute_tau(), |p| p.tau_phi);
            let pred_ind = (30.0 + tau_phi * 40.0 - bond_density * 30.0).clamp(0.0, 100.0);
            let actual_ind = if let Some(ref h) = agent.hofstede_dimensions {
                Some(f64::from(h.individualism))
            } else if let Some(ref cv) = agent.cultural_orientation {
                Some(f64::from(cv.individualism) * 100.0)
            } else {
                let total_ix = agent.positive_interactions + agent.negative_interactions;
                (total_ix > 0).then(|| {
                    100.0 * (1.0 - f64::from(agent.positive_interactions) / f64::from(total_ix))
                })
            };
            if let Some(obs) = actual_ind {
                predicted.push(f64::from(pred_ind));
                actual.push(obs);
            }
        }
        let r2 = if actual.len() >= 10 {
            compute_r2_f64(&actual, &predicted).unwrap_or(0.0)
        } else {
            0.0
        };
        metrics.insert("hofstede_r2".to_string(), r2);
        metrics
    }

    pub(super) fn extract_economics_metrics(
        sim: &Simulation,
        exp_type: &ExperimentType,
    ) -> HashMap<String, f64> {
        match exp_type {
            ExperimentType::GdpPrediction => Self::extract_gdp_prediction_metrics(sim),
            ExperimentType::CrisisThreshold => Self::extract_crisis_threshold_metrics(sim),
            _ => HashMap::new(),
        }
    }

    fn extract_gdp_prediction_metrics(sim: &Simulation) -> HashMap<String, f64> {
        let mut metrics = HashMap::new();
        let pairs: Vec<(f64, f64)> = sim
            .agents
            .iter()
            .filter(|a| a.alive)
            .map(|a| {
                let x = f64::from(a.docas.compute_tau()) * f64::from(a.economics.bond_density);
                let y = f64::from(a.economics.gdp_contribution);
                (x, y)
            })
            .filter(|(x, y)| x.is_finite() && y.is_finite())
            .collect();
        if pairs.len() < 2 {
            metrics.insert("gdp_r2".to_string(), 0.0);
            metrics.insert(
                "total_gdp".to_string(),
                pairs.iter().map(|(_, y)| *y).sum::<f64>(),
            );
            return metrics;
        }
        let n = pairs.len() as f64;
        let mean_x = pairs.iter().map(|(x, _)| *x).sum::<f64>() / n;
        let mean_y = pairs.iter().map(|(_, y)| *y).sum::<f64>() / n;
        let x_scale = pairs
            .iter()
            .map(|(x, _)| (*x - mean_x).abs())
            .fold(0.0_f64, f64::max);
        let x_abs = pairs.iter().map(|(x, _)| x.abs()).fold(0.0_f64, f64::max);
        if !x_scale.is_finite() || x_scale <= x_abs * f64::EPSILON * 16.0 {
            metrics.insert("gdp_r2".to_string(), 0.0);
            metrics.insert("total_gdp".to_string(), pairs.iter().map(|(_, y)| *y).sum());
            return metrics;
        }
        let inv_x = 1.0 / x_scale;
        let sxx_norm: f64 = pairs
            .iter()
            .map(|(x, _)| ((*x - mean_x) * inv_x).powi(2))
            .sum();
        if sxx_norm <= 0.0 || !sxx_norm.is_finite() {
            metrics.insert("gdp_r2".to_string(), 0.0);
            metrics.insert("total_gdp".to_string(), pairs.iter().map(|(_, y)| *y).sum());
            return metrics;
        }
        let sxy_norm: f64 = pairs
            .iter()
            .map(|(x, y)| ((*x - mean_x) * inv_x) * (*y - mean_y))
            .sum();
        let slope = (sxy_norm * inv_x) / sxx_norm;
        let intercept = mean_y - slope * mean_x;
        let actual: Vec<f64> = pairs.iter().map(|(_, y)| *y).collect();
        let predicted: Vec<f64> = pairs.iter().map(|(x, _)| intercept + slope * *x).collect();
        let gdp_r2 = compute_r2_f64(&actual, &predicted).unwrap_or(0.0);
        metrics.insert("gdp_r2".to_string(), gdp_r2);
        metrics.insert("total_gdp".to_string(), actual.iter().sum::<f64>());
        metrics
    }

    fn extract_crisis_threshold_metrics(sim: &Simulation) -> HashMap<String, f64> {
        let mut metrics = HashMap::new();
        if sim.agents.is_empty() {
            metrics.insert("crisis_threshold".to_string(), 0.0);
            return metrics;
        }
        let mut distressed_taus: Vec<f64> = sim
            .agents
            .iter()
            .filter(|a| a.alive && a.economics.default_probability >= 0.30)
            .map(|a| f64::from(a.docas.compute_tau()))
            .collect();
        let threshold = if !distressed_taus.is_empty() {
            distressed_taus.sort_by(f64::total_cmp);
            let mid = distressed_taus.len() / 2;
            if distressed_taus.len() % 2 == 0 {
                (distressed_taus[mid - 1] + distressed_taus[mid]) / 2.0
            } else {
                distressed_taus[mid]
            }
        } else {
            let taus: Vec<f32> = sim
                .agents
                .iter()
                .filter(|a| a.alive)
                .map(|a| a.docas.compute_tau())
                .collect();
            if taus.len() >= 10 {
                f64::from(sim_core::meaning::compute_percolation_threshold(&taus, 100))
            } else {
                0.0
            }
        };
        metrics.insert("crisis_threshold".to_string(), threshold);
        metrics
    }

    fn extract_trust_weighted_pd_metrics(sim: &Simulation, metrics: &mut HashMap<String, f64>) {
        let mut cooperation_rates: Vec<f32> = Vec::new();
        let mut trust_levels: Vec<f32> = Vec::new();
        for agent in sim.agents.iter().filter(|a| a.alive) {
            let total_ix = agent.positive_interactions + agent.negative_interactions;
            if total_ix == 0 {
                continue;
            }
            let realized_coop = agent.positive_interactions as f32 / total_ix as f32;
            cooperation_rates.push(realized_coop);
            trust_levels.push(agent.docas.compute_tau());
        }
        let trust_eu_corr = compute_correlation_single(&trust_levels, &cooperation_rates);
        metrics.insert("trust_eu_correlation".to_string(), trust_eu_corr as f64);
        metrics.insert(
            "cooperation_rate".to_string(),
            mean_f32(&cooperation_rates) as f64,
        );
        metrics.insert("mean_trust".to_string(), mean_f32(&trust_levels) as f64);
    }

    fn extract_trust_weighted_ultimatum_metrics(
        sim: &Simulation,
        metrics: &mut HashMap<String, f64>,
    ) {
        let living: Vec<&sim_core::agent::Agent> = sim.agents.iter().filter(|a| a.alive).collect();
        if living.len() < 2 {
            metrics.insert("trust_offer_correlation".to_string(), 0.0);
            metrics.insert("mean_offer".to_string(), 0.0);
            metrics.insert("ultimatum_trust".to_string(), 0.0);
            return;
        }
        let mut offers: Vec<f32> = Vec::with_capacity(living.len());
        let mut trust_levels: Vec<f32> = Vec::with_capacity(living.len());
        for agent in &living {
            let realized_offer = (0.35
                + 0.15 * agent.social_orientation.clamp(-1.0, 1.0)
                + 0.10 * (1.0 - agent.dominance.clamp(0.0, 1.0)))
            .clamp(0.0, 0.5);
            offers.push(realized_offer);
            trust_levels.push(agent.docas.compute_tau());
        }
        metrics.insert(
            "trust_offer_correlation".to_string(),
            compute_correlation_single(&trust_levels, &offers) as f64,
        );
        metrics.insert("mean_offer".to_string(), mean_f32(&offers) as f64);
        metrics.insert(
            "ultimatum_trust".to_string(),
            mean_f32(&trust_levels) as f64,
        );
    }

    pub(super) fn extract_gametheory_metrics(
        sim: &Simulation,
        exp_type: &ExperimentType,
    ) -> HashMap<String, f64> {
        let mut metrics = HashMap::new();
        match exp_type {
            ExperimentType::TrustWeightedPD => {
                Self::extract_trust_weighted_pd_metrics(sim, &mut metrics);
            }
            ExperimentType::TrustWeightedUltimatum => {
                Self::extract_trust_weighted_ultimatum_metrics(sim, &mut metrics);
            }
            ExperimentType::EvolutionaryDynamics => {
                let strategy_counts: Vec<u32> = sim.agents.iter().map(|a| a.strategy as u32).fold(
                    vec![0; 5],
                    |mut counts, s| {
                        if s < 5 {
                            counts[s as usize] += 1;
                        }
                        counts
                    },
                );
                let total: u32 = strategy_counts.iter().sum();
                let max_count = strategy_counts.iter().copied().max().unwrap_or(0);
                let ess_stability = if total > 0 {
                    max_count as f64 / total as f64
                } else {
                    0.0
                };
                let coop_freq =
                    strategy_counts.first().copied().unwrap_or(0) as f64 / total.max(1) as f64;
                metrics.insert("ess_stability".to_string(), ess_stability);
                metrics.insert("cooperator_freq".to_string(), coop_freq);
                metrics.insert(
                    "strategy_diversity".to_string(),
                    strategy_counts.iter().filter(|&&c| c > 0).count() as f64 / 5.0,
                );
            }
            _ => {}
        }
        metrics
    }
}
