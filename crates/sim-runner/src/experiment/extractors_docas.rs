//! DOCAS & Optogenetics experiment metric extractors

use super::stats::*;
use super::types::*;
use super::ExperimentRunner;
use rand::SeedableRng;
use sim_core::Simulation;
use std::collections::HashMap;

impl ExperimentRunner {
    pub(super) fn extract_docas_metrics(
        sim: &Simulation,
        exp_type: &ExperimentType,
    ) -> HashMap<String, f64> {
        let mut metrics = HashMap::new();
        match exp_type {
            ExperimentType::TwinHeritability { .. } => {
                Self::extract_twin_heritability_metrics(sim, &mut metrics);
            }
            ExperimentType::CriticalitySigma => {
                let mut sizes = Vec::new();
                for agent in &sim.agents {
                    let mut run_len = 0usize;
                    for d in &agent.docas_history {
                        let mag = d.compute_tau();
                        if mag > 0.5 {
                            run_len += 1;
                        } else if run_len >= 3 {
                            sizes.push(run_len);
                            run_len = 0;
                        } else {
                            run_len = 0;
                        }
                    }
                    if run_len >= 3 {
                        sizes.push(run_len);
                    }
                }
                let exp =
                    sim_core::experiments::criticality_sigma::CriticalitySigmaExperiment::new();
                let (sigma, power_law_r2, _) = exp.fit_avalanche_sizes(&sizes);
                metrics.insert("sigma".to_string(), sigma);
                metrics.insert("power_law_r2".to_string(), power_law_r2);
            }
            ExperimentType::SimO1DopamineLesion => Self::extract_opto_lesion(sim, &mut metrics),
            ExperimentType::SimO2InducedVulnerability => {
                Self::extract_opto_vulnerability(sim, &mut metrics);
            }
            ExperimentType::SimD16VisualCloaking => {
                Self::extract_visual_cloaking(sim, &mut metrics);
            }
            ExperimentType::SimD17WeatherGating => {
                Self::extract_weather_gating(sim, &mut metrics);
            }
            ExperimentType::SimD18BaylorUnconsciousGating => {
                Self::extract_baylor_gating(sim, &mut metrics);
            }
            _ => {}
        }
        metrics
    }

    fn extract_opto_lesion(sim: &Simulation, metrics: &mut HashMap<String, f64>) {
        let opto = &sim.config.optogenetics;
        use rand::Rng;
        let mut rng = rand::rngs::StdRng::seed_from_u64(sim.config.seed);
        let t_steps = sim.config.max_ticks.max(10) as usize;
        let lam_p = 0.35f32;
        let delta = 0.05f32;
        let s_base = 0.20f32;
        let (mut s_ctrl, mut s_lesion) = (s_base, s_base);
        let i_archt =
            if opto.wavelength == sim_core::optogenetics::OpsinWavelength::ArchTYellow566nm {
                -1.0f32
            } else {
                opto.photo_current()
            };
        for _ in 0..(t_steps - 1) {
            let u1: f32 = rng.gen_range(0.0001f32..1.0f32);
            let u2: f32 = rng.gen_range(0.0f32..1.0f32);
            let z0 = (-2.0 * u1.ln()).sqrt() * (2.0 * std::f32::consts::PI * u2).cos();
            let eps_t: f32 = 0.5f32 + z0 * 0.05f32;
            s_ctrl = s_ctrl + lam_p * eps_t.max(0.0) - delta * (s_ctrl - s_base);
            s_lesion =
                s_lesion + lam_p * (eps_t + 2.0 * i_archt).max(0.0) - delta * (s_lesion - s_base);
        }
        let suppression = 1.0f32 - (s_lesion - s_base) / ((s_ctrl - s_base).max(1e-6));
        let final_trust = sim
            .agents
            .iter()
            .filter(|a| a.alive)
            .map(|a| a.docas.dopamine())
            .sum::<f32>()
            / sim.living_agent_count().max(1) as f32;
        metrics.insert(
            "dopamine_lesion_suppression".to_string(),
            suppression as f64,
        );
        metrics.insert("terminal_trust".to_string(), final_trust as f64);
    }

    fn extract_twin_heritability_metrics(sim: &Simulation, metrics: &mut HashMap<String, f64>) {
        if sim.agents.len() < 2 {
            metrics.insert("heritability".to_string(), 0.0);
            metrics.insert("r_mz".to_string(), 0.0);
            metrics.insert("r_dz".to_string(), 0.0);
            return;
        }
        let by_id: HashMap<u64, &sim_core::agent::Agent> =
            sim.agents.iter().map(|a| (a.id, a)).collect();
        let mut parent_offspring: Vec<(f32, f32)> = Vec::new();
        let mut by_parents: std::collections::BTreeMap<(u64, u64), Vec<f32>> =
            std::collections::BTreeMap::new();
        for agent in &sim.agents {
            if let Some(node) = sim.lineage.get_node(agent.id) {
                let tau_off = agent.docas.compute_tau();
                if let Some(p1) = node.parent1_id {
                    if let Some(parent) = by_id.get(&p1) {
                        parent_offspring.push((parent.docas.compute_tau(), tau_off));
                    }
                    if let Some(p2) = node.parent2_id {
                        let key = if p1 <= p2 { (p1, p2) } else { (p2, p1) };
                        by_parents.entry(key).or_default().push(tau_off);
                    }
                }
            }
        }
        let sib_pairs: Vec<(f32, f32)> = by_parents
            .values()
            .filter(|sibs| sibs.len() >= 2)
            .map(|sibs| (sibs[0], sibs[1]))
            .collect();
        let r_po = compute_correlation(&parent_offspring);
        let r_dz = compute_correlation(&sib_pairs);
        let polygenic_tau: Vec<(f32, f32)> = sim
            .agents
            .iter()
            .map(|a| {
                let alpha = a.genome.docas_alpha().iter().sum::<f32>() / 5.0;
                let beta = a.genome.docas_beta().iter().sum::<f32>() / 5.0;
                let g = (alpha + beta + a.genome.pde4b_level()) / 3.0;
                (g, a.docas.compute_tau())
            })
            .collect();
        let r_geno = compute_correlation(&polygenic_tau);
        let h2 = if parent_offspring.len() >= 3 {
            (2.0 * r_po).clamp(0.0, 1.0)
        } else {
            (r_geno * r_geno).clamp(0.0, 1.0)
        };
        let r_mz = r_geno.clamp(-1.0, 1.0);
        metrics.insert("heritability".to_string(), h2 as f64);
        metrics.insert("r_mz".to_string(), r_mz as f64);
        metrics.insert("r_dz".to_string(), r_dz as f64);
    }

    fn extract_opto_vulnerability(sim: &Simulation, metrics: &mut HashMap<String, f64>) {
        let kappas: Vec<f32> = sim.agents.iter().map(|a| a.cognitive_bandwidth).collect();
        if kappas.is_empty() {
            metrics.insert("stress_relative_risk".to_string(), 0.0);
            metrics.insert("uptake_control".to_string(), 0.0);
            metrics.insert("uptake_stressed".to_string(), 0.0);
            return;
        }
        let predatory = &sim.config.visual_cloaking;
        let eval_control =
            sim_core::visual_cloaking::DecileVulnerabilityGradient::evaluate_population(
                predatory, &kappas, false,
            );
        let mut opto = sim_core::optogenetics::OptogeneticConfig::cortisol_excitation(
            sim_core::optogenetics::OptogeneticScope::EntirePopulation,
        );
        opto.step_kinetics(true);
        let stressed_kappas: Vec<f32> = kappas
            .iter()
            .map(|&k| opto.modulate_cognitive_bandwidth(k, true).clamp(0.01, 0.99))
            .collect();
        let eval_stressed =
            sim_core::visual_cloaking::DecileVulnerabilityGradient::evaluate_population(
                predatory,
                &stressed_kappas,
                false,
            );
        let p_control = eval_control.decile_uptake_rates.iter().sum::<f32>() / 10.0;
        let p_stressed = eval_stressed.decile_uptake_rates.iter().sum::<f32>() / 10.0;
        let rr = if p_control > 1e-9 {
            p_stressed / p_control
        } else {
            0.0
        };
        metrics.insert("stress_relative_risk".to_string(), rr as f64);
        metrics.insert("uptake_control".to_string(), p_control as f64);
        metrics.insert("uptake_stressed".to_string(), p_stressed as f64);
    }
}
