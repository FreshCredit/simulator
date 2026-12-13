//! Baylor gating experiment metric extractors

use super::ExperimentRunner;
use crate::stats::bca_bootstrap_ci;
use sim_core::Simulation;
use std::collections::HashMap;

impl ExperimentRunner {
    pub(super) fn extract_baylor_gating(sim: &Simulation, metrics: &mut HashMap<String, f64>) {
        let kappas: Vec<f32> = sim.agents.iter().map(|a| a.cognitive_bandwidth).collect();
        let baylor_eval = sim_core::baylor_gating::run_baylor_simulation(&kappas, sim.config.seed);
        metrics.insert(
            "cortisol_friction_reduction".to_string(),
            baylor_eval.friction_reduction as f64,
        );
        metrics.insert(
            "syntax_difference_ratio".to_string(),
            baylor_eval.syntax_difference_ratio as f64,
        );
        metrics.insert(
            "waking_delta_uptake".to_string(),
            baylor_eval.waking_delta_uptake as f64,
        );
        metrics.insert(
            "uptake_control".to_string(),
            baylor_eval.uptake_control as f64,
        );
        metrics.insert(
            "uptake_exposed_waking".to_string(),
            baylor_eval.uptake_exposed_waking as f64,
        );
        metrics.insert(
            "permutation_p_value".to_string(),
            baylor_eval.permutation_p_value,
        );
        metrics.insert("ppl_active".to_string(), baylor_eval.ppl_active as f64);
        metrics.insert("ppl_silenced".to_string(), baylor_eval.ppl_silenced as f64);

        let deltas = &baylor_eval.paired_block_deltas;
        let (ci_low, ci_high) = if deltas.len() >= 2 {
            bca_bootstrap_ci(deltas, crate::stats::mean, 200, 0.05, sim.config.seed)
        } else {
            let delta = baylor_eval.waking_delta_uptake as f64;
            (delta, delta)
        };
        metrics.insert("bca_ci_lower".to_string(), ci_low);
        metrics.insert("bca_ci_upper".to_string(), ci_high);
    }
}
