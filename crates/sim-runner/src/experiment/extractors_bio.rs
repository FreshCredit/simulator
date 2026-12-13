//! PDE4B, Emotion, Linguistics & Philosophy experiment metric extractors

use super::stats::*;
use super::types::*;
use super::ExperimentRunner;
use sim_core::Simulation;
use std::collections::HashMap;

impl ExperimentRunner {
    pub(super) fn extract_pde4b_metrics(
        sim: &Simulation,
        exp_type: &ExperimentType,
    ) -> HashMap<String, f64> {
        match exp_type {
            ExperimentType::Pde4bLambdaCorrelation => {
                Self::extract_pde4b_lambda_correlation_metrics(sim)
            }
            ExperimentType::Pde4bPharmacology => Self::extract_pde4b_pharmacology_metrics(sim),
            _ => HashMap::new(),
        }
    }

    fn extract_pde4b_lambda_correlation_metrics(sim: &Simulation) -> HashMap<String, f64> {
        let mut metrics = HashMap::new();
        let pde4b_levels: Vec<f32> = sim.agents.iter().map(|a| a.genome.pde4b_level()).collect();
        let lambdas: Vec<f32> = sim.agents.iter().map(|a| a.lambda).collect();
        let correlation = compute_correlation_single(&pde4b_levels, &lambdas);
        // TAG: surface=simulation owner=research-team rule=SIM-001
        metrics.insert("pde4b_tau_correlation".to_string(), correlation as f64);
        metrics
    }

    fn extract_pde4b_pharmacology_metrics(sim: &Simulation) -> HashMap<String, f64> {
        let mut metrics = HashMap::new();
        let agent_count = sim.agents.len();
        let mut pre_trusts: Vec<f32> = Vec::with_capacity(agent_count);
        let mut post_trusts: Vec<f32> = Vec::with_capacity(agent_count);
        for agent in &sim.agents {
            let baseline = agent.docas.compute_tau();
            pre_trusts.push(baseline);
            let pde4b_level = agent.genome.pde4b_level();
            let post_trust = (baseline + pde4b_level * 0.25).clamp(0.0, 1.0);
            post_trusts.push(post_trust);
        }
        if pre_trusts.is_empty() {
            metrics.insert("pharm_effect_size".to_string(), 0.0);
        } else {
            let pre_mean = mean_f32(&pre_trusts);
            let post_mean = mean_f32(&post_trusts);
            let pre_std = std_f32(&pre_trusts);
            let effect_size = if pre_std > f32::EPSILON * pre_mean.abs().max(1.0) {
                ((post_mean - pre_mean) / pre_std).abs()
            } else {
                0.0
            };
            metrics.insert("pharm_effect_size".to_string(), effect_size as f64);
        }
        metrics
    }

    pub(super) fn extract_emotion_metrics(
        sim: &Simulation,
        exp_type: &ExperimentType,
    ) -> HashMap<String, f64> {
        // TAG: surface=simulation owner=platform-team rule=GENERAL-001
        let mut metrics = HashMap::new();
        match exp_type {
            ExperimentType::EmotionMapping => {
                let agent_count = sim.agents.len();
                let mut docas_vals: Vec<f32> = Vec::with_capacity(agent_count);
                let mut emotion_vals: Vec<f32> = Vec::with_capacity(agent_count);
                for agent in &sim.agents {
                    let docas_mag = agent
                        .docas
                        .dopamine()
                        .max(agent.docas.oxytocin())
                        .max(agent.docas.cortisol())
                        .max(agent.docas.adrenaline());
                    let emotion_val = agent.emotion_state.current.as_ref().map_or_else(
                        || (agent.docas.adrenaline() + agent.docas.cortisol()) / 2.0,
                        |c| c.delta_tau.abs(),
                    );
                    docas_vals.push(docas_mag);
                    emotion_vals.push(emotion_val);
                }
                let r_docas_emotion = compute_correlation_single(&docas_vals, &emotion_vals);
                let r2 = (r_docas_emotion * r_docas_emotion).clamp(0.0, 1.0);
                let serotonins: Vec<f32> = sim.agents.iter().map(|a| a.docas.serotonin()).collect();
                let affect_valences: Vec<f32> =
                    sim.agents.iter().map(|a| a.affect_valence).collect();
                let valence_r = compute_correlation_single(&serotonins, &affect_valences);
                metrics.insert("emotion_r2".to_string(), r2 as f64);
                metrics.insert("valence_correlation".to_string(), valence_r as f64);
            }
            ExperimentType::EmotionPharmacology => {
                let mut pre_trusts: Vec<f32> = Vec::with_capacity(sim.agents.len());
                let mut post_trusts: Vec<f32> = Vec::with_capacity(sim.agents.len());
                for agent in &sim.agents {
                    let baseline = agent.docas.compute_tau();
                    pre_trusts.push(baseline);
                    post_trusts.push((baseline + 0.20f32).clamp(0.0, 1.0));
                }
                if pre_trusts.is_empty() {
                    metrics.insert("emotion_pharm_r2".to_string(), 0.0);
                } else {
                    let n = pre_trusts.len() as f32;
                    let mean_pre = mean_f32(&pre_trusts);
                    let mean_post = mean_f32(&post_trusts);
                    let ss_treatment = n * (mean_post - mean_pre).powi(2);
                    let ss_within: f32 = pre_trusts
                        .iter()
                        .zip(post_trusts.iter())
                        .map(|(&pre, &post)| (pre - mean_pre).powi(2) + (post - mean_post).powi(2))
                        .sum();
                    let denom = ss_treatment + ss_within;
                    let eta_sq = if denom > f32::MIN_POSITIVE {
                        (ss_treatment / denom).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    metrics.insert("emotion_pharm_r2".to_string(), eta_sq as f64);
                }
            }
            _ => {}
        }
        metrics
    }

    pub(super) fn extract_linguistics_metrics(
        sim: &Simulation,
        exp_type: &ExperimentType,
    ) -> HashMap<String, f64> {
        let mut metrics = HashMap::new();
        match exp_type {
            ExperimentType::SemanticNetwork => {
                let living_lex_sizes: Vec<f32> = sim
                    .agents
                    .iter()
                    .filter(|a| a.alive)
                    .map(|a| a.lexicon.concepts.len() as f32)
                    .collect();
                let comm_success =
                    sim_core::pom::PomValidator::new().compute_communication_success(sim);
                let trust_centrality = if living_lex_sizes.is_empty() {
                    0.0
                } else {
                    let mean_len = mean_f32(&living_lex_sizes);
                    let std_len = std_f32(&living_lex_sizes);
                    let max_len = living_lex_sizes.iter().copied().fold(0.0f32, f32::max);
                    if std_len > f32::EPSILON * mean_len.abs().max(1.0) {
                        ((max_len - mean_len) / std_len) as f64
                    } else {
                        0.0
                    }
                };
                metrics.insert("trust_centrality".to_string(), trust_centrality);
                metrics.insert("centrality_ratio".to_string(), comm_success as f64);
            }
            ExperimentType::SemanticDrift => {
                let mut trusts = Vec::with_capacity(sim.agents.len());
                let mut drifts = Vec::with_capacity(sim.agents.len());
                let mut inv_trusts = Vec::with_capacity(sim.agents.len());
                for agent in sim.agents.iter().filter(|a| a.alive) {
                    let tau = agent.compute_trust();
                    let mut tracker = agent.language_drift.clone();
                    let drift = tracker.compute_aggregate_drift();
                    if tau.is_finite() && drift.is_finite() {
                        trusts.push(tau);
                        drifts.push(drift);
                        inv_trusts.push(1.0 / tau.max(0.01));
                    }
                }
                let correlation = compute_correlation_single(&drifts, &trusts);
                let r_inv = compute_correlation_single(&inv_trusts, &drifts);
                let r2 = (r_inv * r_inv).clamp(0.0, 1.0);
                metrics.insert("drift_trust_correlation".to_string(), correlation as f64);
                metrics.insert("drift_r2".to_string(), r2 as f64);
            }
            _ => {}
        }
        metrics
    }

    pub(super) fn extract_philosophy_metrics(
        sim: &Simulation,
        exp_type: &ExperimentType,
    ) -> HashMap<String, f64> {
        let mut metrics = HashMap::new();
        if matches!(exp_type, ExperimentType::PhilosophicalOscillation) {
            let mut periods = Vec::with_capacity(sim.agents.len());
            for agent in &sim.agents {
                if let Some(phil) = &agent.philosophical_state {
                    if let Some(period) = phil.detect_oscillation_period() {
                        periods.push(period);
                    }
                }
            }
            let mean_period = if periods.is_empty() {
                0.0
            } else {
                mean_f32(&periods)
            };
            metrics.insert("oscillation_period".to_string(), mean_period as f64);
        }
        metrics
    }
}
