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

    fn compute_trapezoidal_roc_auc(scored: &[(f64, bool)]) -> f64 {
        let n_pos = scored.iter().filter(|(_, y)| *y).count() as f64;
        let n_neg = scored.iter().filter(|(_, y)| !*y).count() as f64;
        if n_pos <= 0.0 || n_neg <= 0.0 {
            return 0.0;
        }
        let mut sorted = scored.to_vec();
        sorted.sort_by(|a, b| b.0.total_cmp(&a.0));
        let (mut tp, mut fp, mut prev_tpr, mut prev_fpr, mut auc) = (0.0, 0.0, 0.0, 0.0, 0.0);
        let mut i = 0;
        while i < sorted.len() {
            let score = sorted[i].0;
            while i < sorted.len() && (sorted[i].0 - score).abs() < 1e-12 {
                if sorted[i].1 {
                    tp += 1.0;
                } else {
                    fp += 1.0;
                }
                i += 1;
            }
            let tpr = tp / n_pos;
            let fpr = fp / n_neg;
            auc += 0.5 * (fpr - prev_fpr) * (tpr + prev_tpr);
            prev_tpr = tpr;
            prev_fpr = fpr;
        }
        auc.clamp(0.0, 1.0)
    }

    fn extract_psi_trust_auc_metrics(sim: &Simulation) -> HashMap<String, f64> {
        let mut metrics = HashMap::new();
        let scored: Vec<(f64, bool)> = sim
            .agents
            .iter()
            .filter(|a| a.alive)
            .map(|a| {
                let score = if a.psi_trust > 0.0 {
                    f64::from(a.psi_trust)
                } else {
                    f64::from(a.docas.compute_tau())
                };
                let outcome = a.positive_interactions >= a.negative_interactions
                    && a.economics.default_probability < 0.30;
                (score, outcome)
            })
            .collect();
        let auc = Self::compute_trapezoidal_roc_auc(&scored);
        let (mut tp, mut fp, mut tn, mut fn_cnt) = (0u32, 0u32, 0u32, 0u32);
        for &(score, actual) in &scored {
            match (score > 0.5, actual) {
                (true, true) => tp += 1,
                (true, false) => fp += 1,
                (false, false) => tn += 1,
                (false, true) => fn_cnt += 1,
            }
        }
        let sensitivity = if tp + fn_cnt > 0 {
            f64::from(tp) / f64::from(tp + fn_cnt)
        } else {
            0.0
        };
        let specificity = if tn + fp > 0 {
            f64::from(tn) / f64::from(tn + fp)
        } else {
            0.0
        };
        metrics.insert("auc".to_string(), auc);
        metrics.insert("sensitivity".to_string(), sensitivity);
        metrics.insert("specificity".to_string(), specificity);
        metrics
    }

    fn extract_cost_model_metrics(sim: &Simulation) -> HashMap<String, f64> {
        let mut metrics = HashMap::new();
        let n_agents = sim.living_agent_count() as f64;
        if n_agents <= 0.0 {
            metrics.insert("marginal_cost".to_string(), 0.0);
            metrics.insert("computational_speedup".to_string(), 0.0);
            metrics.insert("cost_ratio".to_string(), 0.0);
            return metrics;
        }
        let ticks = sim.tick.max(1) as f64;
        let total_interactions: f64 = sim
            .agents
            .iter()
            .filter(|a| a.alive)
            .map(|a| f64::from(a.positive_interactions + a.negative_interactions))
            .sum();
        let total_links: f64 = sim
            .agents
            .iter()
            .filter(|a| a.alive)
            .map(|a| (a.local_reputation.len() + a.attestations_given.len()) as f64)
            .sum();
        let psi_cost_per_agent = total_interactions / (n_agents * ticks);
        let psi_cost = n_agents * psi_cost_per_agent;
        let baseline_cost = (n_agents * n_agents * (total_links / n_agents.max(1.0))).max(0.0);
        let speedup = if psi_cost > 1e-12 {
            baseline_cost / psi_cost
        } else {
            0.0
        };
        let ratio = if baseline_cost > 1e-12 {
            psi_cost / baseline_cost
        } else {
            0.0
        };
        metrics.insert("marginal_cost".to_string(), psi_cost_per_agent);
        metrics.insert("computational_speedup".to_string(), speedup);
        metrics.insert("cost_ratio".to_string(), ratio);
        metrics
    }

    pub(super) fn binary_entropy_bits(p: f64) -> f64 {
        let p = p.clamp(0.0, 1.0);
        if p <= 1e-12 || p >= 1.0 - 1e-12 {
            0.0
        } else {
            -p * p.log2() - (1.0 - p) * (1.0 - p).log2()
        }
    }

    fn extract_entropy_reduction_metrics(sim: &Simulation) -> HashMap<String, f64> {
        let mut metrics = HashMap::new();
        let living: Vec<&sim_core::agent::Agent> = sim.agents.iter().filter(|a| a.alive).collect();
        if living.is_empty() {
            metrics.insert("entropy".to_string(), 0.0);
            metrics.insert("entropy_reduction".to_string(), 0.0);
            metrics.insert("trust_order".to_string(), 0.0);
            return metrics;
        }
        let initial_entropy = sim
            .metrics
            .trust_history
            .first()
            .map_or(1.0, |&t0| Self::binary_entropy_bits(f64::from(t0)));
        let final_entropy = living
            .iter()
            .map(|a| Self::binary_entropy_bits(f64::from(a.docas.compute_tau())))
            .sum::<f64>()
            / living.len() as f64;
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

    fn extract_spectral_coherence_metrics(
        music_agents: &[&sim_core::agent::Agent],
        metrics: &mut HashMap<String, f64>,
    ) {
        if music_agents.len() < 2 {
            metrics.insert("spectral_coherence".to_string(), 0.0);
            metrics.insert("spectral_exponent".to_string(), 0.0);
            return;
        }
        let eng: Vec<f32> = music_agents
            .iter()
            .filter_map(|a| a.music_state.as_ref().map(|m| m.engagement))
            .collect();
        let taus: Vec<f32> = music_agents.iter().map(|a| a.docas.compute_tau()).collect();
        let syncs: Vec<f32> = music_agents
            .iter()
            .filter_map(|a| a.music_state.as_ref().map(|m| m.sync_skill))
            .collect();
        let r_eng_tau = compute_correlation_single(&eng, &taus).abs();
        let mean_reg = music_agents
            .iter()
            .filter_map(|a| a.music_state.as_ref().map(|m| m.cadence.regularity))
            .sum::<f32>()
            / music_agents.len() as f32;
        let coherence = ((r_eng_tau + mean_f32(&syncs) + mean_reg) / 3.0).clamp(0.0, 1.0);
        let mean_spec_pref = music_agents
            .iter()
            .filter_map(|a| a.music_state.as_ref().map(|m| -2.0 * m.spectral_preference))
            .sum::<f32>()
            / music_agents.len() as f32;
        metrics.insert("spectral_coherence".to_string(), f64::from(coherence));
        metrics.insert("spectral_exponent".to_string(), f64::from(mean_spec_pref));
    }

    fn extract_music_trust_correlation_metrics(
        music_agents: &[&sim_core::agent::Agent],
        metrics: &mut HashMap<String, f64>,
    ) {
        if music_agents.is_empty() {
            metrics.insert("music_lead_fraction".to_string(), 0.0);
            metrics.insert("mean_lead_time".to_string(), 0.0);
            return;
        }
        let mut leading = 0usize;
        let mut lead_ticks_sum = 0.0f64;
        for agent in music_agents {
            let Some(ref ms) = agent.music_state else {
                continue;
            };
            if ms.engagement > 0.5 && agent.tau_history.len() >= 2 {
                let delta_tau = agent.tau_history.last().copied().unwrap_or(0.0)
                    - agent.tau_history.first().copied().unwrap_or(0.0);
                if delta_tau > 0.0 {
                    leading += 1;
                    lead_ticks_sum += f64::from(ms.sync_skill) * agent.tau_history.len() as f64;
                }
            }
        }
        let lead_fraction = leading as f64 / music_agents.len() as f64;
        let mean_lead_time = if leading > 0 {
            lead_ticks_sum / leading as f64
        } else {
            0.0
        };
        metrics.insert("music_lead_fraction".to_string(), lead_fraction);
        metrics.insert("mean_lead_time".to_string(), mean_lead_time);
    }

    pub(super) fn extract_music_metrics(
        sim: &Simulation,
        exp_type: &ExperimentType,
    ) -> HashMap<String, f64> {
        let mut metrics = HashMap::new();
        let music_agents: Vec<&sim_core::agent::Agent> = sim
            .agents
            .iter()
            .filter(|a| a.alive && a.music_state.is_some())
            .collect();
        match exp_type {
            ExperimentType::SpectralCoherence => {
                Self::extract_spectral_coherence_metrics(&music_agents, &mut metrics);
            }
            ExperimentType::MusicTrustCorrelation => {
                Self::extract_music_trust_correlation_metrics(&music_agents, &mut metrics);
            }
            _ => {}
        }
        metrics
    }
}
