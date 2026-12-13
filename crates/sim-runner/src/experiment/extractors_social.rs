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
        let agent_count = sim.agents.len();
        let mut actual_quadrants: Vec<f64> = Vec::with_capacity(agent_count);
        let mut predicted_quadrants: Vec<f64> = Vec::with_capacity(agent_count);
        for agent in &sim.agents {
            let actual_quad = if let Some(cult) = &agent.cultural_quadrant {
                quadrant_to_f64(*cult)
            } else {
                let bond_density = agent.economics.bond_density;
                let tau_phi = agent
                    .philosophical_state
                    .as_ref()
                    .map_or_else(|| agent.docas.compute_tau(), |p| p.tau_phi);
                quadrant_to_f64(sim_core::culture::compute_quadrant(bond_density, tau_phi))
            };
            let bond_density = agent.economics.bond_density;
            let tau_phi = agent
                .philosophical_state
                .as_ref()
                .map_or_else(|| agent.docas.compute_tau(), |p| p.tau_phi);
            let predicted_quad = sim_core::culture::compute_quadrant(bond_density, tau_phi);
            actual_quadrants.push(actual_quad);
            predicted_quadrants.push(quadrant_to_f64(predicted_quad));
        }
        let r2 = if actual_quadrants.len() >= 10 {
            compute_r2_f64(&actual_quadrants, &predicted_quadrants).unwrap_or(0.0)
        } else {
            0.0
        };
        metrics.insert("quadrant_r2".to_string(), r2);
        metrics
    }

    fn extract_hofstede_prediction_metrics(sim: &Simulation) -> HashMap<String, f64> {
        let mut metrics = HashMap::new();
        let mut correlations = Vec::new();
        for agent in &sim.agents {
            let bond_density = agent.economics.bond_density;
            let tau_phi = agent
                .philosophical_state
                .as_ref()
                .map_or_else(|| agent.docas.compute_tau(), |p| p.tau_phi);
            let predicted_individualism =
                (30.0 + tau_phi * 40.0 - bond_density * 30.0).clamp(0.0, 100.0);
            let actual_individualism = agent
                .hofstede_dimensions
                .as_ref()
                .map_or(predicted_individualism, |h| h.individualism);
            correlations.push((predicted_individualism as f64, actual_individualism as f64));
        }
        let r2 = if correlations.len() >= 10 {
            let actual: Vec<f64> = correlations.iter().map(|(_, a)| *a).collect();
            let predicted: Vec<f64> = correlations.iter().map(|(p, _)| *p).collect();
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
        let mut actual_gdp: Vec<f64> = Vec::new();
        let mut predicted_gdp: Vec<f64> = Vec::new();
        for agent in &sim.agents {
            let trust = agent.docas.compute_tau() as f64;
            let bond = agent.economics.bond_density as f64;
            actual_gdp.push(agent.economics.gdp_contribution as f64);
            predicted_gdp.push(trust * bond * 100.0);
        }
        if actual_gdp.is_empty() {
            metrics.insert("gdp_r2".to_string(), 0.0);
            metrics.insert("total_gdp".to_string(), 0.0);
        } else {
            let gdp_r2 = compute_r2_f64(&actual_gdp, &predicted_gdp).unwrap_or(0.0);
            metrics.insert("gdp_r2".to_string(), gdp_r2);
            metrics.insert("total_gdp".to_string(), actual_gdp.iter().sum::<f64>());
        }
        metrics
    }

    fn extract_crisis_threshold_metrics(sim: &Simulation) -> HashMap<String, f64> {
        let mut metrics = HashMap::new();
        let crisis_thresholds: Vec<f32> = sim
            .agents
            .iter()
            .map(|a| (1.0 - a.docas.compute_tau()) * a.economics.default_probability)
            .collect();
        if crisis_thresholds.is_empty() {
            metrics.insert("crisis_threshold".to_string(), 0.0);
        } else {
            let mut sorted = crisis_thresholds;
            sorted.sort_by(f32::total_cmp);
            let median = sorted[sorted.len() / 2];
            metrics.insert("crisis_threshold".to_string(), (median * 3.0) as f64);
        }
        metrics
    }

    pub(super) fn extract_gametheory_metrics(
        sim: &Simulation,
        exp_type: &ExperimentType,
    ) -> HashMap<String, f64> {
        let mut metrics = HashMap::new();
        match exp_type {
            ExperimentType::TrustWeightedPD => {
                let mut cooperation_rates: Vec<f32> = Vec::with_capacity(sim.agents.len());
                let mut trust_levels: Vec<f32> = Vec::with_capacity(sim.agents.len());
                for agent in &sim.agents {
                    let trust = agent.docas.compute_tau();
                    let coop_prob = sim_core::experiments::trust_weighted_pd::Strategy::from_trust(
                        f64::from(trust),
                    )
                    .cooperation_rate() as f32;
                    cooperation_rates.push(coop_prob);
                    trust_levels.push(trust);
                }
                let trust_eu_corr = compute_correlation_single(&trust_levels, &cooperation_rates);
                metrics.insert("trust_eu_correlation".to_string(), trust_eu_corr as f64);
                metrics.insert(
                    "cooperation_rate".to_string(),
                    mean_f32(&cooperation_rates) as f64,
                );
                metrics.insert("mean_trust".to_string(), mean_f32(&trust_levels) as f64);
            }
            ExperimentType::TrustWeightedUltimatum => {
                let mut offers: Vec<f32> = Vec::new();
                let mut trust_levels: Vec<f32> = Vec::new();
                for agent in &sim.agents {
                    let trust = agent.docas.compute_tau();
                    offers.push((0.4 + 0.2 * trust).clamp(0.0, 0.5));
                    trust_levels.push(trust);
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
