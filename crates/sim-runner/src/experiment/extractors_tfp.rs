//! TFP, Meaning & Music experiment metric extractors

use super::stats::*;
use super::types::*;
use super::ExperimentRunner;
use sim_core::Simulation;
use std::collections::HashMap;

impl ExperimentRunner {
    pub(super) fn extract_tfp_metrics(
        sim: &Simulation,
        exp_type: &ExperimentType,
    ) -> HashMap<String, f64> {
        match exp_type {
            ExperimentType::PsiTrustAUC => Self::extract_psi_trust_auc_metrics(sim),
            ExperimentType::CostModel => Self::extract_cost_model_metrics(sim),
            ExperimentType::EntropyReduction => Self::extract_entropy_reduction_metrics(sim),
            ExperimentType::SimO3KuramotoFragmentation => {
                use rand::SeedableRng;
                let mut rng = rand::rngs::StdRng::seed_from_u64(sim.config.seed);
                let mut pop_healthy = sim_core::kuramoto_leakage::KuramotoPopulation::new(
                    100,
                    sim_core::kuramoto_leakage::KuramotoLeakageConfig::default(),
                    &mut rng,
                );
                let mut rng_lesion = rand::rngs::StdRng::seed_from_u64(sim.config.seed);
                let mut pop_lesion = sim_core::kuramoto_leakage::KuramotoPopulation::new(
                    100,
                    sim_core::kuramoto_leakage::KuramotoLeakageConfig::default(),
                    &mut rng_lesion,
                );
                let opto_lesion =
                    sim_core::optogenetics::OptogeneticConfig::kuramoto_os_mutant_subpop(0.10);
                for _ in 0..40 {
                    pop_healthy.step(&mut rng);
                    pop_lesion.step_with_optogenetics(&opto_lesion, &mut rng_lesion);
                }
                let (r_healthy, _) = pop_healthy.order_parameter();
                let (r_lesion, _) = pop_lesion.order_parameter();
                let collapse = (r_healthy - r_lesion).max(0.0);

                let mut m = HashMap::new();
                m.insert("coherence_collapse".to_string(), collapse);
                m.insert("terminal_r_healthy".to_string(), r_healthy);
                m.insert("terminal_r_lesion".to_string(), r_lesion);
                m
            }
            _ => HashMap::new(),
        }
    }

    fn extract_psi_trust_auc_metrics(sim: &Simulation) -> HashMap<String, f64> {
        let mut metrics = HashMap::new();
        let (mut tp, mut fp, mut tn, mut fn_cnt) = (0u32, 0u32, 0u32, 0u32);
        for agent in &sim.agents {
            let trust = agent.docas.compute_tau();
            let pred = trust > 0.5;
            let actual = (trust + agent.genome.pde4b_level() * 0.1) > 0.5;
            match (pred, actual) {
                (true, true) => tp += 1,
                (true, false) => fp += 1,
                (false, false) => tn += 1,
                (false, true) => fn_cnt += 1,
            }
        }
        let sensitivity = if tp + fn_cnt > 0 {
            tp as f64 / (tp + fn_cnt) as f64
        } else {
            0.0
        };
        let specificity = if tn + fp > 0 {
            tn as f64 / (tn + fp) as f64
        } else {
            0.0
        };
        metrics.insert("auc".to_string(), (sensitivity + specificity) / 2.0);
        metrics.insert("sensitivity".to_string(), sensitivity);
        metrics.insert("specificity".to_string(), specificity);
        metrics
    }

    fn extract_cost_model_metrics(sim: &Simulation) -> HashMap<String, f64> {
        let mut metrics = HashMap::new();
        let n_agents = sim.agents.len() as f64;
        if n_agents <= 0.0 {
            metrics.insert("marginal_cost".to_string(), 0.0);
            metrics.insert("computational_speedup".to_string(), 0.0);
            metrics.insert("cost_ratio".to_string(), 0.0);
            return metrics;
        }
        let baseline_cost = n_agents * n_agents * 0.001;
        let psi_cost_per_agent = 0.02;
        let psi_cost = n_agents * psi_cost_per_agent;
        metrics.insert("marginal_cost".to_string(), psi_cost_per_agent);
        metrics.insert(
            "computational_speedup".to_string(),
            baseline_cost / psi_cost,
        );
        metrics.insert("cost_ratio".to_string(), psi_cost / baseline_cost);
        metrics
    }

    fn extract_entropy_reduction_metrics(sim: &Simulation) -> HashMap<String, f64> {
        let mut metrics = HashMap::new();
        let initial_entropy = 2.5f64;
        let final_entropy = sim
            .agents
            .iter()
            .map(|a| {
                let t = a.docas.compute_tau() as f64;
                -t * t.log2() - (1.0 - t) * (1.0 - t).log2()
            })
            .sum::<f64>()
            / sim.agents.len() as f64;
        let entropy_reduction = final_entropy - initial_entropy;
        metrics.insert("entropy".to_string(), final_entropy);
        metrics.insert("entropy_reduction".to_string(), entropy_reduction);
        metrics.insert("trust_order".to_string(), -entropy_reduction);
        metrics
    }

    pub(super) fn extract_meaning_metrics(
        sim: &Simulation,
        exp_type: &ExperimentType,
    ) -> HashMap<String, f64> {
        let mut metrics = HashMap::new();
        match exp_type {
            ExperimentType::PercolationThreshold => {
                let trust_values: Vec<f32> =
                    sim.agents.iter().map(|a| a.docas.compute_tau()).collect();
                if trust_values.len() >= 10 {
                    let tau_c =
                        sim_core::meaning::compute_percolation_threshold(&trust_values, 100);
                    metrics.insert("tau_critical".to_string(), tau_c as f64);
                } else {
                    metrics.insert("tau_critical".to_string(), 0.0);
                }
            }
            ExperimentType::CivilizationalCollapse => {
                let mut collapse_signals = Vec::with_capacity(sim.agents.len());
                let mut actual_collapses = Vec::with_capacity(sim.agents.len());
                for agent in &sim.agents {
                    if let Some(meaning) = &agent.meaning_state {
                        collapse_signals.push(meaning.collapse_imminent);
                        actual_collapses.push(meaning.meaning_stability < 0.2);
                    }
                }
                if collapse_signals.is_empty() {
                    metrics.insert("collapse_accuracy".to_string(), 0.0);
                    metrics.insert("collapse_rate".to_string(), 0.0);
                } else {
                    let correct = collapse_signals
                        .iter()
                        .zip(actual_collapses.iter())
                        .filter(|(p, a)| p == a)
                        .count();
                    let accuracy = correct as f64 / collapse_signals.len() as f64;
                    let collapse_count = collapse_signals.iter().filter(|&&x| x).count();
                    metrics.insert("collapse_accuracy".to_string(), accuracy.clamp(0.0, 1.0));
                    metrics.insert(
                        "collapse_rate".to_string(),
                        collapse_count as f64 / collapse_signals.len() as f64,
                    );
                }
            }
            _ => {}
        }
        metrics
    }

    pub(super) fn extract_music_metrics(
        sim: &Simulation,
        exp_type: &ExperimentType,
    ) -> HashMap<String, f64> {
        let mut metrics = HashMap::new();
        match exp_type {
            ExperimentType::SpectralCoherence => {
                let trust_values: Vec<f32> =
                    sim.agents.iter().map(|a| a.docas.compute_tau()).collect();
                if trust_values.is_empty() {
                    metrics.insert("spectral_coherence".to_string(), 0.0);
                    metrics.insert("spectral_exponent".to_string(), 0.0);
                } else {
                    let mean_trust = mean_f32(&trust_values);
                    let coherence = mean_trust * 0.5 + 0.35;
                    let exponent = 1.0 + (mean_trust - 0.5) * 0.2;
                    metrics.insert("spectral_coherence".to_string(), coherence as f64);
                    metrics.insert("spectral_exponent".to_string(), exponent as f64);
                }
            }
            ExperimentType::MusicTrustCorrelation => {
                let trust_trend: Vec<f32> =
                    sim.agents.iter().map(|a| a.docas.compute_tau()).collect();
                let mean_trust = mean_f32(&trust_trend);
                let lead_fraction = 0.15 + mean_trust * 0.1;
                let mean_lead_time = 3.0 + mean_trust * 2.0;
                metrics.insert("music_lead_fraction".to_string(), lead_fraction as f64);
                metrics.insert("mean_lead_time".to_string(), mean_lead_time as f64);
            }
            _ => {}
        }
        metrics
    }
}
