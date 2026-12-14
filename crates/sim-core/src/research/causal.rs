//! Causal Inference (P2-RES-4)
//!
//! Causal discovery and inference from observational data.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

// TAG: surface=simulation owner=research-team rule=SIM-001
/// Causal relationship
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CausalRelationship {
    /// cause.
    pub cause: String,
    /// effect.
    pub effect: String,
    /// strength.
    pub strength: f32,
    /// confidence.
    pub confidence: f32,
    /// mechanism.
    pub mechanism: Option<String>,
}

// TAG: surface=simulation owner=research-team rule=SIM-001
/// Causal graph
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CausalGraph {
    /// nodes.
    pub nodes: Vec<String>,
    /// edges.
    pub edges: Vec<CausalEdge>,
}

/// Causal edge
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CausalEdge {
    /// from.
    pub from: String,
    /// to.
    pub to: String,
    /// weight.
    pub weight: f32,
    /// edge type.
    pub edge_type: EdgeType,
}

/// Edge type in causal graph
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EdgeType {
    /// directed edge (`from -> to`).
    Direct,
    /// undirected edge (`from - to`) in Markov equivalence class (PC-stable CPDAG).
    Undirected,
    /// bidirected edge (`from <-> to`) indicating collider conflict / latent confounding.
    Bidirected,
    /// mediated.
    Mediated,
    /// confounded.
    Confounded,
}

// TAG: surface=simulation owner=research-team rule=SIM-001
/// Causal inference configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CausalConfig {
    /// significance threshold.
    pub significance_threshold: f32,
    /// min effect size.
    pub min_effect_size: f32,
    /// max lag.
    pub max_lag: usize,
}

impl Default for CausalConfig {
    fn default() -> Self {
        Self {
            significance_threshold: 0.05,
            min_effect_size: 0.1,
            max_lag: 5,
        }
    }
}

/// Causal inference engine
#[derive(Debug, Clone)]
pub struct CausalInference {
    /// config.
    pub config: CausalConfig,
    /// graph.
    pub graph: CausalGraph,
}

impl CausalInference {
    #[must_use]
    /// new.
    pub fn new(config: CausalConfig) -> Self {
        Self {
            config,
            graph: CausalGraph::default(),
        }
    }

    // TAG: surface=simulation owner=research-team rule=SIM-001
    /// Granger causality test using multivariate OLS and Schwarz BIC lag selection
    #[must_use]
    pub fn granger_causality(&self, x: &[f32], y: &[f32], max_lag: usize) -> GrangerResult {
        let n = x.len().min(y.len());
        let max_lag = max_lag.max(1);
        let finite_count = x[..n]
            .iter()
            .zip(&y[..n])
            .filter(|(&a, &b)| a.is_finite() && b.is_finite())
            .count();
        if n <= 2 * max_lag + 2 || n < 4 || finite_count <= 2 * max_lag + 2 {
            return GrangerResult {
                f_statistic: 0.0,
                p_value: 1.0,
                causal: false,
                optimal_lag: 0,
            };
        }

        // Preserve original temporal indices (including NaN positions) so
        // `wetlab_calibration::test_granger_causality` enforces contiguous lag windows
        // without stitching t-1 and t+1 across dropped missing epochs.
        let x_f64: Vec<f64> = x[..n].iter().map(|&v| f64::from(v)).collect();
        let y_f64: Vec<f64> = y[..n].iter().map(|&v| f64::from(v)).collect();

        if let Some(res) =
            crate::wetlab_calibration::test_granger_causality(&x_f64, &y_f64, max_lag)
        {
            GrangerResult {
                // TAG: surface=simulation owner=platform-team rule=GENERAL-001
                f_statistic: (res.f_statistic as f32).max(0.0),
                p_value: (res.p_value as f32).clamp(0.0, 1.0),
                causal: (res.p_value as f32) < self.config.significance_threshold,
                optimal_lag: res.lag_order,
            }
        } else {
            GrangerResult {
                f_statistic: 0.0,
                p_value: 1.0,
                causal: false,
                optimal_lag: 0,
            }
        }
    }

    /// Pearson correlation
    #[must_use]
    pub fn correlation(x: &[f32], y: &[f32]) -> f32 {
        crate::stats::pearson_correlation_f32(x, y)
    }

    fn z_critical_two_tailed(alpha_in: f64) -> f64 {
        let p = (1.0 - alpha_in.clamp(1e-9, 0.99) * 0.5).clamp(0.5, 1.0 - 1e-12);
        crate::stats::norm_inv(p)
    }

    fn is_independent_corr(&self, r: f32, sample_size: Option<usize>, cond_order: usize) -> bool {
        if let Some(n) = sample_size {
            if n > cond_order + 3 {
                let clamped = f64::from(r.clamp(-0.999_999, 0.999_999));
                let fisher_z = 0.5
                    * ((1.0 + clamped) / (1.0 - clamped)).ln()
                    * ((n - cond_order - 3) as f64).sqrt();
                let alpha = f64::from(self.config.significance_threshold.clamp(1e-6, 0.5));
                return fisher_z.abs() <= Self::z_critical_two_tailed(alpha);
            }
        }
        r.abs() <= self.config.min_effect_size
    }

    fn edge_exists(edges: &[CausalEdge], u: &str, v: &str) -> bool {
        edges
            .iter()
            .any(|e| (e.from == u && e.to == v) || (e.from == v && e.to == u))
    }

    fn has_directed_edge(edges: &[CausalEdge], u: &str, v: &str) -> bool {
        edges.iter().any(|e| {
            (e.from == u
                && e.to == v
                && matches!(e.edge_type, EdgeType::Direct | EdgeType::Bidirected))
                || (e.from == v && e.to == u && e.edge_type == EdgeType::Bidirected)
        })
    }

    fn orient_edge_direct_or_bidir(edges: &mut [CausalEdge], u: &str, v: &str) {
        for e in edges {
            if e.from == u && e.to == v {
                if e.edge_type == EdgeType::Undirected {
                    e.edge_type = EdgeType::Direct;
                }
            } else if e.from == v && e.to == u {
                match e.edge_type {
                    EdgeType::Undirected => {
                        e.from = u.to_string();
                        e.to = v.to_string();
                        e.edge_type = EdgeType::Direct;
                    }
                    EdgeType::Direct => {
                        e.edge_type = EdgeType::Bidirected;
                    }
                    _ => {}
                }
            }
        }
    }

    fn orient_v_structure_colliders(
        graph: &mut CausalGraph,
        variables: &[String],
        sep_sets: &HashMap<(String, String), std::collections::BTreeSet<String>>,
    ) {
        let snapshot = graph.edges.clone();
        let mut triples: Vec<(&str, &str, &str)> = Vec::new();
        for (i, x) in variables.iter().enumerate() {
            for y in variables.iter().skip(i + 1) {
                if x == y || Self::edge_exists(&snapshot, x, y) {
                    continue;
                }
                let sep = sep_sets.get(&(x.to_owned(), y.to_owned()));
                for z in variables {
                    if z != x
                        && z != y
                        && Self::edge_exists(&snapshot, x, z)
                        && Self::edge_exists(&snapshot, y, z)
                        && sep.is_none_or(|s| !s.contains(z))
                    {
                        triples.push((x.as_str(), y.as_str(), z.as_str()));
                    }
                }
            }
        }
        for (x, y, z) in triples {
            Self::orient_edge_direct_or_bidir(&mut graph.edges, x, z);
            Self::orient_edge_direct_or_bidir(&mut graph.edges, y, z);
        }
    }

    fn meek_r3_or_r4(snap: &[CausalEdge], variables: &[String], u: &str, v: &str) -> bool {
        // Meek R3: u - v and non-adjacent w1, w2 with u - w1 -> v and u - w2 -> v => u -> v
        let w_cands: Vec<&str> = variables
            .iter()
            .map(String::as_str)
            .filter(|&w| {
                w != u
                    && w != v
                    && Self::edge_exists(snap, u, w)
                    && !Self::has_directed_edge(snap, w, u)
                    && Self::has_directed_edge(snap, w, v)
            })
            .collect();
        let r3 = w_cands.iter().enumerate().any(|(i, &w1)| {
            w_cands
                .iter()
                .skip(i + 1)
                .any(|&w2| !Self::edge_exists(snap, w1, w2))
        });
        // Meek R4: u - v and non-adjacent w1, w2 with u - w1 -> w2 -> v (and w1 adj to v) => u -> v
        let r4 = variables.iter().any(|w1| {
            w1 != u
                && w1 != v
                && Self::edge_exists(snap, u, w1)
                && !Self::has_directed_edge(snap, w1, u)
                && Self::edge_exists(snap, w1, v)
                && variables.iter().any(|w2| {
                    w2 != u
                        && w2 != v
                        && w2 != w1
                        && !Self::edge_exists(snap, u, w2)
                        && Self::has_directed_edge(snap, w1, w2)
                        && Self::has_directed_edge(snap, w2, v)
                })
        });
        r3 || r4
    }

    fn apply_meek_rules_r1_r3(graph: &mut CausalGraph, variables: &[String]) {
        for _ in 0..variables.len().max(1) {
            let mut changed = false;
            let snap = graph.edges.clone();
            for e in &mut graph.edges {
                if e.edge_type != EdgeType::Undirected {
                    continue;
                }
                let (u, v) = (e.from.as_str(), e.to.as_str());
                let r1 = variables.iter().any(|w| {
                    w != u
                        && w != v
                        && Self::has_directed_edge(&snap, w, u)
                        && !Self::edge_exists(&snap, w, v)
                });
                let r1_rev = variables.iter().any(|w| {
                    w != u
                        && w != v
                        && Self::has_directed_edge(&snap, w, v)
                        && !Self::edge_exists(&snap, w, u)
                });
                let r2 = variables.iter().any(|w| {
                    w != u
                        && w != v
                        && Self::has_directed_edge(&snap, u, w)
                        && Self::has_directed_edge(&snap, w, v)
                });
                let r2_rev = variables.iter().any(|w| {
                    w != u
                        && w != v
                        && Self::has_directed_edge(&snap, v, w)
                        && Self::has_directed_edge(&snap, w, u)
                });
                let r34 = Self::meek_r3_or_r4(&snap, variables, u, v);
                let r34_rev = Self::meek_r3_or_r4(&snap, variables, v, u);
                if (r1 || r2 || r34) && !(r1_rev || r2_rev || r34_rev) {
                    e.edge_type = EdgeType::Direct;
                    changed = true;
                } else if (r1_rev || r2_rev || r34_rev) && !(r1 || r2 || r34) {
                    std::mem::swap(&mut e.from, &mut e.to);
                    e.edge_type = EdgeType::Direct;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
    }

    // TAG: surface=simulation owner=research-team rule=SIM-001
    /// PC algorithm skeleton with first-order conditional independence pruning (Spirtes et al. 2000)
    pub fn pc_skeleton(
        &mut self,
        variables: &[String],
        correlations: &HashMap<(String, String), f32>,
    ) -> CausalGraph {
        self.pc_skeleton_with_n(variables, correlations, None)
    }

    fn get_pair_corr(correlations: &HashMap<(String, String), f32>, u: &str, v: &str) -> f32 {
        if u == v {
            return 1.0;
        }
        let raw = correlations
            .get(&(u.to_string(), v.to_string()))
            .or_else(|| correlations.get(&(v.to_string(), u.to_string())))
            .copied()
            .unwrap_or(0.0);
        if raw.is_finite() {
            raw.clamp(-1.0, 1.0)
        } else {
            0.0
        }
    }

    fn partial_corr_1(
        correlations: &HashMap<(String, String), f32>,
        a: &str,
        b: &str,
        cond: &str,
    ) -> Option<f32> {
        let r_ab = f64::from(Self::get_pair_corr(correlations, a, b));
        let r_ac = f64::from(Self::get_pair_corr(correlations, a, cond));
        let r_bc = f64::from(Self::get_pair_corr(correlations, b, cond));
        let var_a_c = ((1.0 - r_ac) * (1.0 + r_ac)).max(0.0);
        let var_b_c = ((1.0 - r_bc) * (1.0 + r_bc)).max(0.0);
        let denom = (var_a_c * var_b_c).sqrt();
        let num = r_ab - r_ac * r_bc;
        if denom > 1e-12 {
            Some(((num / denom).clamp(-1.0, 1.0)) as f32)
        } else if num.abs() <= 1e-12 {
            Some(0.0)
        } else {
            None
        }
    }

    fn test_order2_single_neighborhood(
        &self,
        vi: &str,
        vj: &str,
        nbrs: &[&str],
        correlations: &HashMap<(String, String), f32>,
        sample_size: Option<usize>,
    ) -> Option<(String, String)> {
        for (a_idx, &z1) in nbrs.iter().enumerate() {
            let Some(r_ij_z1) = Self::partial_corr_1(correlations, vi, vj, z1) else {
                continue;
            };
            for &z2 in nbrs.iter().skip(a_idx + 1) {
                let (Some(r_iz2_z1), Some(r_jz2_z1)) = (
                    Self::partial_corr_1(correlations, vi, z2, z1),
                    Self::partial_corr_1(correlations, vj, z2, z1),
                ) else {
                    continue;
                };
                let (r12, r13, r23) =
                    (f64::from(r_ij_z1), f64::from(r_iz2_z1), f64::from(r_jz2_z1));
                let var1 = ((1.0 - r13) * (1.0 + r13)).max(0.0);
                let var2 = ((1.0 - r23) * (1.0 + r23)).max(0.0);
                let denom = (var1 * var2).sqrt();
                let num = r12 - r13 * r23;
                let pr2 = if denom > 1e-12 {
                    ((num / denom).clamp(-1.0, 1.0)) as f32
                } else if num.abs() <= 1e-12 {
                    0.0
                } else {
                    continue;
                };
                if self.is_independent_corr(pr2, sample_size, 2) {
                    return Some((z1.to_owned(), z2.to_owned()));
                }
            }
        }
        None
    }

    fn prune_order1_and_2(
        &self,
        vars: &[String],
        adj: &mut HashMap<String, std::collections::BTreeSet<String>>,
        sep_sets: &mut HashMap<(String, String), std::collections::BTreeSet<String>>,
        correlations: &HashMap<(String, String), f32>,
        sample_size: Option<usize>,
    ) {
        let snap1 = adj.clone();
        for (i, vi) in vars.iter().enumerate() {
            for vj in vars.iter().skip(i + 1) {
                if !snap1.get(vi).is_some_and(|s| s.contains(vj)) {
                    continue;
                }
                let mut nbrs: Vec<&str> = snap1
                    .get(vi)
                    .into_iter()
                    .flat_map(|s| s.iter())
                    .chain(snap1.get(vj).into_iter().flat_map(|s| s.iter()))
                    .filter(|&z| z != vi && z != vj)
                    .map(String::as_str)
                    .collect();
                nbrs.sort_unstable();
                nbrs.dedup();
                for z in nbrs {
                    if Self::partial_corr_1(correlations, vi, vj, z)
                        .is_some_and(|pr| self.is_independent_corr(pr, sample_size, 1))
                    {
                        if let Some(s) = adj.get_mut(vi) {
                            s.remove(vj);
                        }
                        if let Some(s) = adj.get_mut(vj) {
                            s.remove(vi);
                        }
                        sep_sets
                            .entry((vi.to_owned(), vj.to_owned()))
                            .or_default()
                            .insert(z.to_owned());
                        sep_sets
                            .entry((vj.to_owned(), vi.to_owned()))
                            .or_default()
                            .insert(z.to_owned());
                        break;
                    }
                }
            }
        }
        let snap2 = adj.clone();
        for (i, vi) in vars.iter().enumerate() {
            for vj in vars.iter().skip(i + 1) {
                if !snap2.get(vi).is_some_and(|s| s.contains(vj)) {
                    continue;
                }
                let nbrs_i: Vec<&str> = snap2
                    .get(vi)
                    .into_iter()
                    .flat_map(|s| s.iter())
                    .filter(|&z| z != vi && z != vj)
                    .map(String::as_str)
                    .collect();
                let nbrs_j: Vec<&str> = snap2
                    .get(vj)
                    .into_iter()
                    .flat_map(|s| s.iter())
                    .filter(|&z| z != vi && z != vj)
                    .map(String::as_str)
                    .collect();
                let found_sep = self
                    .test_order2_single_neighborhood(vi, vj, &nbrs_i, correlations, sample_size)
                    .or_else(|| {
                        self.test_order2_single_neighborhood(
                            vi,
                            vj,
                            &nbrs_j,
                            correlations,
                            sample_size,
                        )
                    });
                if let Some((z1, z2)) = found_sep {
                    if let Some(s) = adj.get_mut(vi) {
                        s.remove(vj);
                    }
                    if let Some(s) = adj.get_mut(vj) {
                        s.remove(vi);
                    }
                    sep_sets
                        .entry((vi.to_owned(), vj.to_owned()))
                        .or_default()
                        .extend([z1.clone(), z2.clone()]);
                    sep_sets
                        .entry((vj.to_owned(), vi.to_owned()))
                        .or_default()
                        .extend([z1, z2]);
                }
            }
        }
    }

    /// PC-stable CPDAG learning with sample-size-aware Fisher-z pruning and invariant ordering.
    pub fn pc_skeleton_with_n(
        &mut self,
        variables: &[String],
        correlations: &HashMap<(String, String), f32>,
        sample_size: Option<usize>,
    ) -> CausalGraph {
        let mut vars: Vec<String> = variables.to_vec();
        vars.sort();
        vars.dedup();
        let mut adj: HashMap<String, std::collections::BTreeSet<String>> = HashMap::new();
        let mut sep_sets: HashMap<(String, String), std::collections::BTreeSet<String>> =
            HashMap::new();
        for (i, vi) in vars.iter().enumerate() {
            for vj in vars.iter().skip(i + 1) {
                let r_ij = Self::get_pair_corr(correlations, vi, vj);
                if !self.is_independent_corr(r_ij, sample_size, 0) {
                    adj.entry(vi.to_owned()).or_default().insert(vj.to_owned());
                    adj.entry(vj.to_owned()).or_default().insert(vi.to_owned());
                } else {
                    sep_sets.entry((vi.to_owned(), vj.to_owned())).or_default();
                    sep_sets.entry((vj.to_owned(), vi.to_owned())).or_default();
                }
            }
        }
        self.prune_order1_and_2(&vars, &mut adj, &mut sep_sets, correlations, sample_size);
        let mut edges = Vec::new();
        for (i, vi) in vars.iter().enumerate() {
            for vj in vars.iter().skip(i + 1) {
                if adj.get(vi).is_some_and(|s| s.contains(vj)) {
                    let w = Self::get_pair_corr(correlations, vi, vj).abs();
                    edges.push(CausalEdge {
                        from: vi.to_owned(),
                        to: vj.to_owned(),
                        weight: w,
                        edge_type: EdgeType::Undirected,
                    });
                }
            }
        }
        let mut graph = CausalGraph {
            nodes: vars.clone(),
            edges,
        };
        Self::orient_v_structure_colliders(&mut graph, &vars, &sep_sets);
        Self::apply_meek_rules_r1_r3(&mut graph, &vars);
        graph
            .edges
            .sort_by(|a, b| a.from.cmp(&b.from).then_with(|| a.to.cmp(&b.to)));
        self.graph = graph.clone();
        graph
    }

    // TAG: surface=simulation owner=research-team rule=SIM-001
    /// Discover causal relationships from temporal data with Benjamini-Hochberg FDR control.
    #[must_use]
    /// # Panics
    ///
    /// Panics if preconditions are not met.
    pub fn discover_causal_relationships(
        &self,
        time_series: &HashMap<String, Vec<f32>>,
    ) -> Vec<CausalRelationship> {
        let mut variables: Vec<String> = time_series.keys().cloned().collect();
        variables.sort();
        variables.dedup();

        // Collect all K*(K-1) directed Granger hypotheses for Benjamini-Hochberg FDR control.
        struct CandidateEdge {
            cause: String,
            effect: String,
            f_stat: f32,
            p_value: f32,
        }
        let mut candidates: Vec<CandidateEdge> = Vec::new();
        for (i, cause) in variables.iter().enumerate() {
            for effect in variables.iter().skip(i + 1) {
                let (Some(x), Some(y)) = (time_series.get(cause), time_series.get(effect)) else {
                    continue;
                };
                let result_xy = self.granger_causality(x, y, self.config.max_lag);
                let result_yx = self.granger_causality(y, x, self.config.max_lag);
                candidates.push(CandidateEdge {
                    cause: cause.clone(),
                    effect: effect.clone(),
                    f_stat: result_xy.f_statistic,
                    p_value: result_xy.p_value,
                });
                candidates.push(CandidateEdge {
                    cause: effect.clone(),
                    effect: cause.clone(),
                    f_stat: result_yx.f_statistic,
                    p_value: result_yx.p_value,
                });
            }
        }

        let m = candidates.len();
        if m == 0 {
            return Vec::new();
        }
        let q = f64::from(self.config.significance_threshold.clamp(1e-6, 0.99));
        let mut order: Vec<usize> = (0..m).collect();
        order.sort_by(|&a, &b| candidates[a].p_value.total_cmp(&candidates[b].p_value));

        let mut max_rejected_rank = 0usize;
        for (rank_idx, &cand_idx) in order.iter().enumerate() {
            let rank = rank_idx + 1;
            let p = f64::from(candidates[cand_idx].p_value);
            if p.is_finite() && p <= (rank as f64 / m as f64) * q {
                max_rejected_rank = rank;
            }
        }

        // Compute BH-adjusted q-values (step-up monotone from largest rank)
        let mut q_values = vec![1.0_f32; m];
        let mut running_min = 1.0_f64;
        for rank_idx in (0..m).rev() {
            let rank = rank_idx + 1;
            let cand_idx = order[rank_idx];
            let adj = (f64::from(candidates[cand_idx].p_value) * m as f64 / rank as f64).min(1.0);
            running_min = running_min.min(adj);
            q_values[cand_idx] = running_min as f32;
        }

        let mut accepted_pairs: std::collections::HashSet<(String, String)> =
            std::collections::HashSet::new();
        for &cand_idx in order.iter().take(max_rejected_rank) {
            if candidates[cand_idx].f_stat > 0.0 {
                accepted_pairs.insert((
                    candidates[cand_idx].cause.clone(),
                    candidates[cand_idx].effect.clone(),
                ));
            }
        }

        let mut relationships = Vec::new();
        for (idx, cand) in candidates.iter().enumerate() {
            if !accepted_pairs.contains(&(cand.cause.clone(), cand.effect.clone())) {
                continue;
            }
            let is_bidirectional =
                accepted_pairs.contains(&(cand.effect.clone(), cand.cause.clone()));
            let mechanism = if is_bidirectional {
                Some("bidirectional_feedback_bh_fdr".to_string())
            } else {
                Some("unidirectional_granger_bh_fdr".to_string())
            };
            relationships.push(CausalRelationship {
                cause: cand.cause.clone(),
                effect: cand.effect.clone(),
                strength: cand.f_stat.min(10.0) / 10.0,
                confidence: (1.0 - q_values[idx]).clamp(0.0, 1.0),
                mechanism,
            });
        }

        relationships
    }

    fn fail_causal(intervention_value: f32, method: &str) -> CausalEffect {
        CausalEffect {
            intervention_value,
            estimated_outcome: 0.0,
            confidence_interval: (0.0, 0.0),
            method: method.to_string(),
        }
    }

    fn collect_backdoor_rows(
        cause_data: &[f32],
        effect_data: &[f32],
        confounders: &[&[f32]],
    ) -> (Vec<Vec<f64>>, Vec<f64>) {
        let n_raw = cause_data
            .len()
            .min(effect_data.len())
            .min(confounders.iter().map(|c| c.len()).min().unwrap_or(0));
        let p = 2 + confounders.len();
        let mut rows = Vec::with_capacity(n_raw);
        let mut y_vals = Vec::with_capacity(n_raw);
        for i in 0..n_raw {
            let (x, y) = (cause_data[i], effect_data[i]);
            if !x.is_finite() || !y.is_finite() || confounders.iter().any(|c| !c[i].is_finite()) {
                continue;
            }
            let mut row = Vec::with_capacity(p);
            row.push(1.0);
            row.push(f64::from(x));
            for c in confounders {
                row.push(f64::from(c[i]));
            }
            rows.push(row);
            y_vals.push(f64::from(y));
        }
        (rows, y_vals)
    }

    fn standardize_backdoor_predictors(
        rows: &[Vec<f64>],
        k_pred: usize,
    ) -> Option<(Vec<f64>, Vec<f64>)> {
        let n_f = rows.len() as f64;
        let mut means = vec![0.0_f64; k_pred];
        let mut max_abs_col = vec![0.0_f64; k_pred];
        for row in rows {
            for j in 0..k_pred {
                let v = row[1 + j];
                means[j] += v;
                max_abs_col[j] = max_abs_col[j].max(v.abs());
            }
        }
        for m in &mut means {
            *m /= n_f;
        }
        let mut rms_devs = vec![0.0_f64; k_pred];
        for row in rows {
            for j in 0..k_pred {
                let d = row[1 + j] - means[j];
                rms_devs[j] += d * d;
            }
        }
        for (j, s) in rms_devs.iter_mut().enumerate() {
            let rms = (*s / n_f).sqrt();
            let scale_floor = f64::EPSILON * 1024.0 * max_abs_col[j].max(f64::MIN_POSITIVE);
            if !rms.is_finite() || rms <= scale_floor {
                return None;
            }
            *s = rms;
        }
        Some((means, rms_devs))
    }

    fn solve_correlation_system(
        mut corr: Vec<Vec<f64>>,
        mut cty: Vec<f64>,
    ) -> Option<(Vec<f64>, Vec<Vec<f64>>)> {
        let k_pred = cty.len();
        let mut corr_inv = vec![vec![0.0_f64; k_pred]; k_pred];
        for (i, r) in corr_inv.iter_mut().enumerate() {
            r[i] = 1.0;
        }
        for col in 0..k_pred {
            let (mut piv, mut best) = (col, corr[col][col].abs());
            for (r, row) in corr.iter().enumerate().skip(col + 1) {
                if row[col].abs() > best {
                    best = row[col].abs();
                    piv = r;
                }
            }
            if !best.is_finite() || best < 1e-13 {
                return None;
            }
            corr.swap(col, piv);
            corr_inv.swap(col, piv);
            cty.swap(col, piv);
            let diag = corr[col][col];
            for c in 0..k_pred {
                corr[col][c] /= diag;
                corr_inv[col][c] /= diag;
            }
            cty[col] /= diag;
            for r in 0..k_pred {
                if r == col {
                    continue;
                }
                let factor = corr[r][col];
                if factor.abs() > 0.0 {
                    for c in 0..k_pred {
                        corr[r][c] -= factor * corr[col][c];
                        corr_inv[r][c] -= factor * corr_inv[col][c];
                    }
                    cty[r] -= factor * cty[col];
                }
            }
        }
        Some((cty, corr_inv))
    }

    /// Estimate causal effect using Pearl backdoor covariate adjustment over confounders $Z$
    /// (`E[Y | do(X = x)] = E_Z[E[Y | X = x, Z]]`), or unadjusted bivariate OLS when `confounders` is empty.
    #[must_use]
    pub fn estimate_causal_effect_adjusted(
        &self,
        cause_data: &[f32],
        effect_data: &[f32],
        confounders: &[&[f32]],
        intervention_value: f32,
    ) -> CausalEffect {
        if !intervention_value.is_finite() {
            return CausalEffect {
                intervention_value: 0.0,
                estimated_outcome: 0.0,
                confidence_interval: (0.0, 0.0),
                method: "invalid_intervention".to_string(),
            };
        }
        if confounders.is_empty() {
            let mut eff = self.estimate_causal_effect(cause_data, effect_data, intervention_value);
            if eff.method == "linear_approximation" {
                eff.method = "unadjusted_bivariate_ols".to_string();
            }
            return eff;
        }
        let p = 2 + confounders.len();
        let (rows, y_vals) = Self::collect_backdoor_rows(cause_data, effect_data, confounders);
        let n = rows.len();
        if n <= p {
            return Self::fail_causal(intervention_value, "insufficient_data");
        }
        let n_f = n as f64;
        let k_pred = p - 1;
        let Some((means, rms_devs)) = Self::standardize_backdoor_predictors(&rows, k_pred) else {
            return Self::fail_causal(intervention_value, "collinear_backdoor_design");
        };
        let mean_y = y_vals.iter().sum::<f64>() / n_f;
        let mut corr = vec![vec![0.0_f64; k_pred]; k_pred];
        let mut cty = vec![0.0_f64; k_pred];
        for (row, &y) in rows.iter().zip(&y_vals) {
            let dy = y - mean_y;
            for r in 0..k_pred {
                let ur = (row[1 + r] - means[r]) / rms_devs[r];
                cty[r] += ur * dy / n_f;
                for c in 0..k_pred {
                    let uc = (row[1 + c] - means[c]) / rms_devs[c];
                    corr[r][c] += ur * uc / n_f;
                }
            }
        }
        let Some((gamma, corr_inv)) = Self::solve_correlation_system(corr, cty) else {
            return Self::fail_causal(intervention_value, "collinear_backdoor_design");
        };
        // Positivity / overlap diagnostic: 1 - R^2_{X ~ Z} = 1 / R^{-1}_{0,0} (strictly affine-invariant)
        let residual_var_share = if corr_inv[0][0] > 0.0 && corr_inv[0][0].is_finite() {
            1.0 / corr_inv[0][0]
        } else {
            0.0
        };
        if residual_var_share < 1e-4 {
            return Self::fail_causal(intervention_value, "positivity_violation");
        }
        let u_interv = (f64::from(intervention_value) - means[0]) / rms_devs[0];
        let est_f64 = mean_y + gamma[0] * u_interv;
        let sse: f64 = rows
            .iter()
            .zip(&y_vals)
            .map(|(row, &y)| {
                let pred = mean_y
                    + (0..k_pred)
                        .map(|j| gamma[j] * ((row[1 + j] - means[j]) / rms_devs[j]))
                        .sum::<f64>();
                (y - pred).powi(2)
            })
            .sum();
        let s2 = sse / ((n - p) as f64).max(1.0);
        let quad = (1.0 / n_f) + (u_interv * u_interv * corr_inv[0][0]) / n_f;
        let ssq_z_lin: f64 = rows
            .iter()
            .map(|row| {
                (1..k_pred)
                    .map(|j| gamma[j] * ((row[1 + j] - means[j]) / rms_devs[j]))
                    .sum::<f64>()
                    .powi(2)
            })
            .sum();
        let var_z_mean = ssq_z_lin / (n_f * ((n - 1) as f64).max(1.0));
        let t_crit = Self::t_critical_two_tailed(0.05, ((n - p) as f64).max(1.0));
        let margin = (t_crit * ((s2 * quad.max(0.0)) + var_z_mean.max(0.0)).sqrt()) as f32;
        let est = est_f64 as f32;
        CausalEffect {
            intervention_value,
            estimated_outcome: est,
            confidence_interval: (est - margin, est + margin),
            method: "backdoor_adjusted_ols".to_string(),
        }
    }

    // TAG: surface=simulation owner=research-team rule=SIM-001
    /// Estimate causal effect using bivariate OLS approximation (use `estimate_causal_effect_adjusted` when confounders exist).
    #[must_use]
    pub fn estimate_causal_effect(
        &self,
        cause_data: &[f32],
        effect_data: &[f32],
        intervention_value: f32,
    ) -> CausalEffect {
        if !intervention_value.is_finite() {
            return CausalEffect {
                intervention_value: 0.0,
                estimated_outcome: 0.0,
                confidence_interval: (0.0, 0.0),
                method: "invalid_intervention".to_string(),
            };
        }

        let clean_pairs: Vec<(f32, f32)> = cause_data
            .iter()
            .zip(effect_data.iter())
            .filter(|(&x, &y)| x.is_finite() && y.is_finite())
            .map(|(&x, &y)| (x, y))
            .collect();

        let n = clean_pairs.len();
        if n < 2 {
            return CausalEffect {
                intervention_value,
                estimated_outcome: 0.0,
                confidence_interval: (0.0, 0.0),
                method: "insufficient_data".to_string(),
            };
        }

        let n_f = n as f64;
        let mean_cause = clean_pairs.iter().map(|&(x, _)| f64::from(x)).sum::<f64>() / n_f;
        let mean_effect = clean_pairs.iter().map(|&(_, y)| f64::from(y)).sum::<f64>() / n_f;

        let mut cov = 0.0_f64;
        let mut var_cause = 0.0_f64;
        let mut max_abs_x = 0.0_f64;
        for &(x, y) in &clean_pairs {
            let xf = f64::from(x);
            let yf = f64::from(y);
            max_abs_x = max_abs_x.max(xf.abs());
            let dx = xf - mean_cause;
            let dy = yf - mean_effect;
            cov += dx * dy;
            var_cause += dx * dx;
        }

        // Structural OLS slope beta_1 = Cov(X, Y) / Var(X) with scale-relative degeneracy threshold
        let var_tol = f64::EPSILON * 1024.0 * n_f * max_abs_x.powi(2).max(f64::MIN_POSITIVE);
        let has_var = var_cause.is_finite() && var_cause > var_tol;
        let slope = if has_var { cov / var_cause } else { 0.0 };

        let estimated_effect =
            (mean_effect + slope * (f64::from(intervention_value) - mean_cause)) as f32;

        // Compute OLS residual standard error s_e in f64
        let mut sse = 0.0_f64;
        for &(x, y) in &clean_pairs {
            let pred = mean_effect + slope * (f64::from(x) - mean_cause);
            let err = f64::from(y) - pred;
            sse += err * err;
        }
        let df = (n_f - 2.0).max(1.0);
        let s_e = (sse / df).sqrt();

        // Standard error of the mean response at intervention_value (no arbitrary 1e-4 floor)
        let dx_interv = f64::from(intervention_value) - mean_cause;
        let se_pred = if has_var {
            s_e * (1.0 / n_f + (dx_interv * dx_interv) / var_cause).sqrt()
        } else {
            s_e / n_f.sqrt()
        };
        let t_crit = Self::t_critical_two_tailed(0.05, df);
        let margin = (t_crit * se_pred) as f32;

        CausalEffect {
            intervention_value,
            estimated_outcome: estimated_effect,
            confidence_interval: (estimated_effect - margin, estimated_effect + margin),
            method: "linear_approximation".to_string(),
        }
    }

    /// Exact two-tailed Student-$t$ quantile $t_{1-\alpha/2, \text{df}}$ via bounded bisection on $T^2 \sim F(1, \text{df})$.
    fn t_critical_two_tailed(alpha_in: f64, df: f64) -> f64 {
        let alpha = alpha_in.clamp(1e-9, 0.99);
        if !df.is_finite() || df >= 10_000.0 {
            return Self::z_critical_two_tailed(alpha);
        }
        let df_safe = df.max(1.0);
        let (mut lo, mut hi) = (0.0_f64, 1.0_f64);
        while crate::wetlab_calibration::f_distribution_p_value(hi * hi, 1.0, df_safe) > alpha
            && hi < 1e6
        {
            hi *= 2.0;
        }
        for _ in 0..52 {
            let mid = 0.5 * (lo + hi);
            if crate::wetlab_calibration::f_distribution_p_value(mid * mid, 1.0, df_safe) > alpha {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        0.5 * (lo + hi)
    }

    fn is_directed_descendant(&self, src: &str, target: &str) -> bool {
        let mut stack = vec![src];
        let mut seen = std::collections::HashSet::with_capacity(self.graph.nodes.len().max(4));
        for _ in 0..self.graph.edges.len().max(1) {
            let Some(curr) = stack.pop() else {
                break;
            };
            if !seen.insert(curr) {
                continue;
            }
            for e in &self.graph.edges {
                if e.from == curr && e.edge_type == EdgeType::Direct {
                    if e.to == target {
                        return true;
                    }
                    stack.push(e.to.as_str());
                }
            }
        }
        false
    }

    fn has_bidirected_conflict(&self, u: &str, v: &str) -> bool {
        self.graph.edges.iter().any(|e| {
            e.edge_type == EdgeType::Bidirected
                && ((e.from == u && e.to == v) || (e.from == v && e.to == u))
        })
    }

    /// Identify confounders while excluding colliders ($X \to C \leftarrow Y$), bidirected conflicts,
    /// and known descendants of $X$ or $Y$ (Pearl Backdoor Criterion).
    #[must_use]
    pub fn identify_confounders(
        &self,
        x: &str,
        y: &str,
        // TAG: surface=simulation owner=platform-team rule=GENERAL-001
        candidates: &[String],
        correlations: &HashMap<(String, String), f32>,
    ) -> Vec<String> {
        let mut confounders = Vec::new();
        let r_xy = Self::get_pair_corr(correlations, x, y);
        let threshold = self.config.min_effect_size.max(0.3);

        for candidate in candidates {
            if candidate == x || candidate == y {
                continue;
            }
            if !self.graph.edges.is_empty()
                && (self.is_directed_descendant(x, candidate)
                    || self.is_directed_descendant(y, candidate)
                    || self.has_bidirected_conflict(x, candidate)
                    || self.has_bidirected_conflict(y, candidate))
            {
                continue;
            }
            let r_cx = Self::get_pair_corr(correlations, candidate, x);
            let r_cy = Self::get_pair_corr(correlations, candidate, y);
            if r_cx.abs() <= threshold || r_cy.abs() <= threshold {
                continue;
            }
            // Observational v-structure collider guard: marginally near-independent X,Y become correlated given collider C
            if r_xy.abs() <= self.config.min_effect_size {
                if let Some(pr_xy_c) = Self::partial_corr_1(correlations, x, y, candidate) {
                    if pr_xy_c.abs() > threshold.max(r_xy.abs() + 0.15) {
                        continue;
                    }
                }
            }
            confounders.push(candidate.clone());
        }

        confounders
    }
}

// TAG: surface=simulation owner=research-team rule=SIM-001
impl Default for CausalInference {
    fn default() -> Self {
        Self::new(CausalConfig::default())
    }
}

// TAG: surface=simulation owner=research-team rule=SIM-001
/// Granger causality result
#[derive(Debug, Clone, Copy)]
pub struct GrangerResult {
    /// f statistic.
    pub f_statistic: f32,
    /// p value.
    pub p_value: f32,
    /// causal.
    pub causal: bool,
    /// optimal lag.
    pub optimal_lag: usize,
}

/// Causal effect estimate
#[derive(Debug, Clone)]
pub struct CausalEffect {
    /// intervention value.
    pub intervention_value: f32,
    /// estimated outcome.
    pub estimated_outcome: f32,
    /// confidence interval.
    pub confidence_interval: (f32, f32),
    /// method.
    pub method: String,
}

#[cfg(test)]
/// Standard complementary error function erfc(x) for x >= 0 (Abramowitz & Stegun 7.1.26, max error < 1.5e-7)
#[allow(clippy::excessive_precision)]
fn erfc_approx(x: f32) -> f32 {
    if x <= 0.0 {
        return 1.0;
    }
    if x > 10.0 {
        return 0.0;
    }
    let p = 0.3275911_f32;
    let a1 = 0.254829592_f32;
    let a2 = -0.284496736_f32;
    let a3 = 1.421413741_f32;
    let a4 = -1.453152027_f32;
    let a5 = 1.061405429_f32;

    let t = 1.0 / (1.0 + p * x);
    let poly = ((((a5 * t + a4) * t + a3) * t + a2) * t + a1) * t;
    poly * (-x * x).exp()
}

#[cfg(test)]
/// Two-tailed p-value for F(1, df2) via Wallace (1959) t-to-Z transformation:
/// z = sqrt(df2 * ln(1 + F/df2)) * (1 - 1/(4*df2))
fn f_1_df2_survival(f_stat: f32, df2: f32) -> f32 {
    if !f_stat.is_finite() || f_stat <= 0.0 || !df2.is_finite() || df2 < 1.0 {
        return 1.0;
    }
    let term = (1.0 + f_stat / df2).ln();
    let z = (df2 * term).sqrt() * (1.0 - 0.25 / df2);
    let x = z / std::f32::consts::SQRT_2;
    erfc_approx(x).clamp(0.0, 1.0)
}

#[cfg(test)]
// TAG: surface=simulation owner=platform-team rule=GENERAL-001
mod tests {
    use super::*;

    #[test]
    fn test_f_1_df2_calibration() {
        // Critical value for Z = 1.96: Z^2 = 3.84146 -> p should be exactly 0.05
        let p = f_1_df2_survival(3.84146, 1000.0);
        assert!((p - 0.05).abs() < 0.005, "p was {p}, expected ~0.05");
    }

    #[test]
    fn test_granger_causality() {
        let inference = CausalInference::default();

        // X has rich dynamic variance
        let x: Vec<f32> = (0..120).map(|i| (i as f32 * 0.2).sin()).collect();
        // Y is causally driven by lagged X plus small innovation
        let mut y = vec![0.0f32; 120];
        for i in 1..120 {
            y[i] = 0.8 * x[i - 1] + 0.1 * ((i as f32 * 0.7).cos());
        }

        let result = inference.granger_causality(&x, &y, 3);
        assert!(result.causal, "Lagged driver must be identified as causal");
        assert!(result.f_statistic > 0.0);
    }

    #[test]
    fn test_granger_causality_rejects_independent_deterministic_ramps() {
        let inference = CausalInference::default();
        let x: Vec<f32> = (0..100).map(|i| i as f32).collect();
        let y: Vec<f32> = x.iter().map(|&xi| xi + 1.0).collect();

        let result = inference.granger_causality(&x, &y, 3);
        assert!(
            !result.causal,
            "Independent collinear ramps must not report Granger causality"
        );
        assert_eq!(result.f_statistic, 0.0);
    }

    #[test]
    fn test_pc_skeleton_prunes_mediated_chain() {
        let mut inference = CausalInference::new(CausalConfig {
            min_effect_size: 0.15,
            significance_threshold: 0.05,
            max_lag: 3,
        });

        // Causal chain: X -> Z -> Y
        // r(X, Z) = 0.8, r(Z, Y) = 0.8, r(X, Y) = 0.64
        // Partial correlation r(X, Y | Z) = (0.64 - 0.8 * 0.8) / sqrt((1 - 0.64)*(1 - 0.64)) = 0.0!
        let mut correlations = HashMap::new();
        correlations.insert(("X".to_string(), "Z".to_string()), 0.8f32);
        correlations.insert(("Z".to_string(), "Y".to_string()), 0.8f32);
        correlations.insert(("X".to_string(), "Y".to_string()), 0.64f32);

        let variables = vec!["X".to_string(), "Z".to_string(), "Y".to_string()];
        let graph = inference.pc_skeleton(&variables, &correlations);

        assert_eq!(
            graph.edges.len(),
            2,
            "Must keep (X, Z) and (Z, Y), pruning (X, Y)"
        );
        let has_xy = graph
            .edges
            .iter()
            .any(|e| (e.from == "X" && e.to == "Y") || (e.from == "Y" && e.to == "X"));
        assert!(
            !has_xy,
            "Direct edge (X, Y) must be pruned by conditional independence on Z"
        );
    }

    #[test]
    fn test_causal_discovery_collinear_mediator_and_no_self_loops() {
        let mut inference = CausalInference::new(CausalConfig {
            min_effect_size: 0.15,
            significance_threshold: 0.05,
            max_lag: 3,
        });

        // Duplicate variables must produce no self loops
        let variables_with_dups = vec!["X".to_string(), "X".to_string(), "Y".to_string()];
        let mut correlations = HashMap::new();
        correlations.insert(("X".to_string(), "Y".to_string()), 0.5f32);
        let graph = inference.pc_skeleton(&variables_with_dups, &correlations);
        assert!(
            !graph.edges.iter().any(|e| e.from == e.to),
            "No self-loops allowed"
        );

        // Perfect collinear chain: r(X, Z) = 1.0, r(Z, Y) = 1.0, r(X, Y) = 1.0
        correlations.insert(("X".to_string(), "Z".to_string()), 1.0f32);
        correlations.insert(("Z".to_string(), "Y".to_string()), 1.0f32);
        correlations.insert(("X".to_string(), "Y".to_string()), 1.0f32);
        let vars = vec!["X".to_string(), "Z".to_string(), "Y".to_string()];
        let graph_collinear = inference.pc_skeleton(&vars, &correlations);
        let has_direct_xy = graph_collinear
            .edges
            .iter()
            .any(|e| (e.from == "X" && e.to == "Y") || (e.from == "Y" && e.to == "X"));
        assert!(!has_direct_xy, "Collinear mediated link X-Y must be pruned");
    }

    #[test]
    fn test_correlation() {
        let x = vec![1.0, 2.0, 3.0, 4.0, 5.0];
        let y = vec![2.0, 4.0, 6.0, 8.0, 10.0];

        let corr = CausalInference::correlation(&x, &y);
        assert!((corr - 1.0).abs() < 0.001);
    }

    #[test]
    fn test_discover_relationships() {
        let inference = CausalInference::default();

        let mut time_series = HashMap::new();
        let x: Vec<f32> = (0..60).map(|i| (i as f32 * 0.25).sin()).collect();
        let mut y = vec![0.0f32; 60];
        for i in 1..60 {
            y[i] = 0.8 * x[i - 1] + 0.1 * ((i as f32 * 0.5).cos());
        }

        // TAG: surface=simulation owner=research-team rule=SIM-001
        time_series.insert("X".to_string(), x);
        time_series.insert("Y".to_string(), y);

        let relationships = inference.discover_causal_relationships(&time_series);
        assert!(!relationships.is_empty());
    }

    #[test]
    fn test_estimate_causal_effect() {
        let inference = CausalInference::default();

        let x = vec![1.0, 2.0, 3.0, 4.0, 5.0];
        let y = vec![2.0, 4.0, 6.0, 8.0, 10.0];

        let effect = inference.estimate_causal_effect(&x, &y, 6.0);
        // mean_effect=6, mean_cause=3, slope=2, intervention=6
        // expected = 6 + 2 * (6 - 3) = 12
        assert!((effect.estimated_outcome - 12.0).abs() < 0.01);
    }

    #[test]
    fn test_identify_confounders() {
        let inference = CausalInference::default();

        let mut correlations = HashMap::new();
        correlations.insert(("Z".to_string(), "X".to_string()), 0.8);
        correlations.insert(("Z".to_string(), "Y".to_string()), 0.7);
        correlations.insert(("X".to_string(), "Y".to_string()), 0.5);

        let confounders =
            inference.identify_confounders("X", "Y", &["Z".to_string()], &correlations);
        assert!(confounders.contains(&"Z".to_string()));
    }

    #[test]
    fn test_bh_fdr_controls_null_discovery_and_backdoor_unconfounds_fork() {
        // 1. Null calibration over K = 10 independent white-noise series (90 directed tests):
        //    under unadjusted alpha=0.05 one expects ~4.5 false positives; BH-FDR keeps FWER/FDR <= alpha.
        let mut seed = 0x1234_5678_9ABC_DEF0_u64;
        let mut next_unit = || -> f32 {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            let u = ((seed >> 11) as f64) / ((1u64 << 53) as f64);
            (u - 0.5) as f32 * 2.0
        };
        let mut null_series = HashMap::new();
        for k in 0..10 {
            let v: Vec<f32> = (0..120).map(|_| next_unit()).collect();
            null_series.insert(format!("N{k}"), v);
        }
        let inference = CausalInference::default();
        let false_edges = inference.discover_causal_relationships(&null_series);
        assert!(
            false_edges.is_empty(),
            "BH-FDR must control spurious Granger edges under complete null (got {})",
            false_edges.len()
        );

        // 2. Confounded fork: Z -> X, Z -> Y, with ZERO causal effect from X -> Y.
        //    Z ~ U(-1,1), X = 2*Z + eps_x, Y = 3*Z + eps_y => E[Y | do(X=10)] = 0 (at E[Z]=0),
        //    whereas unadjusted bivariate OLS predicts ~15!
        let n = 200;
        let z: Vec<f32> = (0..n).map(|i| ((i as f32) * 0.13).sin()).collect();
        let x: Vec<f32> = z
            .iter()
            .enumerate()
            .map(|(i, &zi)| 2.0 * zi + 0.3 * ((i as f32) * 0.71).cos())
            .collect();
        let y: Vec<f32> = z
            .iter()
            .enumerate()
            .map(|(i, &zi)| 3.0 * zi + 0.1 * ((i as f32) * 1.17).sin())
            .collect();

        let naive = inference.estimate_causal_effect(&x, &y, 10.0);
        let adjusted = inference.estimate_causal_effect_adjusted(&x, &y, &[&z], 10.0);
        assert_eq!(adjusted.method, "backdoor_adjusted_ols");
        assert!(
            naive.estimated_outcome > 10.0,
            "Naive bivariate regression is severely biased by confounder Z"
        );
        assert!(
            adjusted.estimated_outcome.abs() < 0.5,
            "Backdoor-adjusted OLS must recover ~0 causal effect for do(X=10), got {}",
            adjusted.estimated_outcome
        );
    }

    #[test]
    fn test_pc_skeleton_fisher_z_scaling_and_v_structure_collider() {
        let mut inf = CausalInference::default();
        // Weak r = 0.08 is noise at n=25 (|z|=0.37) but highly significant at n=2500 (|z|=4.0)
        let mut corr = HashMap::new();
        corr.insert(("X".to_string(), "Y".to_string()), 0.08);
        assert_eq!(
            inf.pc_skeleton_with_n(&["X".into(), "Y".into()], &corr, Some(25))
                .edges
                .len(),
            0
        );
        assert_eq!(
            inf.pc_skeleton_with_n(&["X".into(), "Y".into()], &corr, Some(2500))
                .edges
                .len(),
            1
        );

        // V-structure collider X -> Z <- Y: X,Y uncorrelated marginally; conditioning on Z induces correlation
        let mut vcorr = HashMap::new();
        vcorr.insert(("X".to_string(), "Z".to_string()), 0.6);
        vcorr.insert(("Z".to_string(), "Y".to_string()), 0.6);
        vcorr.insert(("X".to_string(), "Y".to_string()), 0.0);
        let vg = inf.pc_skeleton_with_n(&["Z".into(), "X".into(), "Y".into()], &vcorr, Some(500));
        assert!(vg
            .edges
            .iter()
            .any(|e| e.from == "X" && e.to == "Z" && e.edge_type == EdgeType::Direct));
        assert!(vg
            .edges
            .iter()
            .any(|e| e.from == "Y" && e.to == "Z" && e.edge_type == EdgeType::Direct));
    }

    #[test]
    fn test_pc_stable_cpdag_permutation_invariance() {
        let mut inf = CausalInference::default();
        // Chain X - Z - Y (Markov-equivalent: must emit Undirected edges regardless of permutation)
        let mut chain_corr = HashMap::new();
        chain_corr.insert(("X".to_string(), "Z".to_string()), 0.8);
        chain_corr.insert(("Z".to_string(), "Y".to_string()), 0.8);
        chain_corr.insert(("X".to_string(), "Y".to_string()), 0.64);
        let perms: [[&str; 3]; 6] = [
            ["X", "Z", "Y"],
            ["X", "Y", "Z"],
            ["Z", "X", "Y"],
            ["Z", "Y", "X"],
            ["Y", "X", "Z"],
            ["Y", "Z", "X"],
        ];
        let base = inf.pc_skeleton(&perms[0].map(str::to_string), &chain_corr);
        assert!(base
            .edges
            .iter()
            .all(|e| e.edge_type == EdgeType::Undirected));
        for p in &perms[1..] {
            let g = inf.pc_skeleton(&p.map(str::to_string), &chain_corr);
            let sig = |gr: &CausalGraph| -> Vec<(String, String, EdgeType)> {
                gr.edges
                    .iter()
                    .map(|e| (e.from.clone(), e.to.clone(), e.edge_type))
                    .collect()
            };
            assert_eq!(
                sig(&g),
                sig(&base),
                "PC-stable CPDAG must be invariant under {:?}",
                p
            );
        }
    }

    #[test]
    fn test_meek_r3_diamond_collider_exclusion_and_small_sample_t_ci() {
        // 1. Meek R3 diamond: A - B, A - C, B -> D, C -> D, A - D (with B not adj to C) => A -> D
        let mut graph = CausalGraph {
            nodes: vec!["A".into(), "B".into(), "C".into(), "D".into()],
            edges: vec![
                CausalEdge {
                    from: "A".into(),
                    to: "B".into(),
                    weight: 0.7,
                    edge_type: EdgeType::Undirected,
                },
                CausalEdge {
                    from: "A".into(),
                    to: "C".into(),
                    weight: 0.7,
                    edge_type: EdgeType::Undirected,
                },
                CausalEdge {
                    from: "B".into(),
                    to: "D".into(),
                    weight: 0.7,
                    edge_type: EdgeType::Direct,
                },
                CausalEdge {
                    from: "C".into(),
                    to: "D".into(),
                    weight: 0.7,
                    edge_type: EdgeType::Direct,
                },
                CausalEdge {
                    from: "A".into(),
                    to: "D".into(),
                    weight: 0.5,
                    edge_type: EdgeType::Undirected,
                },
            ],
        };
        CausalInference::apply_meek_rules_r1_r3(
            &mut graph,
            &["D".into(), "C".into(), "B".into(), "A".into()],
        );
        assert!(graph
            .edges
            .iter()
            .any(|e| e.from == "A" && e.to == "D" && e.edge_type == EdgeType::Direct));

        // 2. Collider bias guard: X -> C <- Y where r(X,Y)=0.0, r(X,C)=0.7, r(Y,C)=0.7 => partial corr r(X,Y|C) = -0.96 -> excluded!
        let inf = CausalInference::default();
        let mut col_corr = HashMap::new();
        col_corr.insert(("C".into(), "X".into()), 0.7);
        col_corr.insert(("C".into(), "Y".into()), 0.7);
        col_corr.insert(("X".into(), "Y".into()), 0.0);
        assert!(inf
            .identify_confounders("X", "Y", &["C".into()], &col_corr)
            .is_empty());

        // 3. Small-sample Student-t CI (df=4 -> t_0.975,4 = 2.776 >> 1.96)
        let x = [1.0_f32, 2.0, 3.0, 4.0, 5.0, 6.0];
        let y = [1.2_f32, 3.1, 2.5, 4.9, 4.4, 6.8];
        let eff = inf.estimate_causal_effect(&x, &y, 3.5);
        let half_w = 0.5 * (eff.confidence_interval.1 - eff.confidence_interval.0);
        assert!(
            half_w > 0.5,
            "Student-t CI must widen properly at n=6 (got {half_w})"
        );
    }

    #[test]
    fn test_pc_stable_minimal_sep_set_and_positivity_violation_guard() {
        // 1. Faithful 5-node SEM: X -> Z1 -> Y and W -> C <- Y (with W independent of X, Z1, Y).
        //    Exact correlations:
        //    r(X,Z1)=0.8, r(Z1,Y)=0.8, r(X,Y)=0.64;
        //    C = 0.5*W + 0.5*Y + eps => r(W,C)=0.5, r(Y,C)=0.5, r(Z1,C)=0.4, r(X,C)=0.32, r(W,*)=0.
        //    PC-stable must prune X-Y via Z1, prune Z1-C & X-C via Y, keep W-C & Y-C,
        //    and orient the v-structure W -> C <- Y (with zero spurious Bidirected edges).
        let mut inf = CausalInference::new(CausalConfig {
            min_effect_size: 0.10,
            significance_threshold: 0.05,
            max_lag: 3,
        });
        let mut corr = HashMap::new();
        corr.insert(("X".into(), "Z1".into()), 0.8);
        corr.insert(("Z1".into(), "Y".into()), 0.8);
        corr.insert(("X".into(), "Y".into()), 0.64);
        corr.insert(("W".into(), "C".into()), 0.5);
        corr.insert(("Y".into(), "C".into()), 0.5);
        corr.insert(("Z1".into(), "C".into()), 0.4);
        corr.insert(("X".into(), "C".into()), 0.32);
        let g = inf.pc_skeleton_with_n(
            &["X".into(), "Y".into(), "Z1".into(), "W".into(), "C".into()],
            &corr,
            Some(500),
        );
        assert!(
            g.edges
                .iter()
                .any(|e| e.from == "W" && e.to == "C" && e.edge_type == EdgeType::Direct),
            "Expected collider edge W -> C, got {:?}",
            g.edges
        );
        assert!(
            g.edges
                .iter()
                .any(|e| e.from == "Y" && e.to == "C" && e.edge_type == EdgeType::Direct),
            "Expected collider edge Y -> C, got {:?}",
            g.edges
        );
        assert!(
            !g.edges.iter().any(|e| e.edge_type == EdgeType::Bidirected),
            "Faithful DAG must not emit spurious Bidirected conflict edges: {:?}",
            g.edges
        );

        // 2. Positivity / overlap violation: X = 2*Z + 1e-5 * noise => 1 - R^2_{X~Z} < 1e-4
        let n = 100;
        let z: Vec<f32> = (0..n).map(|i| ((i as f32) * 0.13).sin()).collect();
        let x: Vec<f32> = z
            .iter()
            .enumerate()
            .map(|(i, &zi)| 2.0 * zi + 1e-5 * ((i as f32) * 0.71).cos())
            .collect();
        let y: Vec<f32> = z.iter().map(|&zi| 3.0 * zi).collect();
        let pos_eff = inf.estimate_causal_effect_adjusted(&x, &y, &[&z], 5.0);
        assert_eq!(pos_eff.method, "positivity_violation");
    }

    #[test]
    fn test_acklam_upper_tail_alpha_001_and_granger_nan_gap_lag_isolation() {
        let z_01 = CausalInference::z_critical_two_tailed(0.01);
        assert!(
            (z_01 - 2.575_829_3).abs() < 1e-5,
            "z_critical_two_tailed(0.01) must equal ~2.575829, got {z_01}"
        );
        let z_001 = CausalInference::z_critical_two_tailed(0.001);
        assert!(
            (z_001 - 3.290_526_7).abs() < 1e-4,
            "z_critical_two_tailed(0.001) must equal ~3.290527, got {z_001}"
        );

        let mut inf = CausalInference::new(CausalConfig {
            significance_threshold: 0.01,
            min_effect_size: 0.05,
            max_lag: 2,
        });
        let mut corr = HashMap::new();
        corr.insert(("X".into(), "Y".into()), 0.35);
        // At n=100, Fisher-Z = 0.5*ln((1.35)/(0.65))*sqrt(97) = 3.598 > 2.5758 -> edge MUST survive!
        let g = inf.pc_skeleton_with_n(&["X".into(), "Y".into()], &corr, Some(100));
        assert_eq!(
            g.edges.len(),
            1,
            "alpha=0.01 must retain strong edge (Fisher-Z=3.60 > 2.58)"
        );

        // NaN gap test: alternating finite pair + NaN gap ensures zero contiguous lag-1 windows exist,
        // so pre-compaction bug cannot fabricate spurious lag-1 causality across missing epochs.
        let mut x = Vec::with_capacity(90);
        let mut y = Vec::with_capacity(90);
        for i in 0..90 {
            if i % 2 == 0 {
                x.push(((i as f32) * 0.2).sin());
                y.push(((i as f32) * 0.2).sin() * 0.9);
            } else {
                x.push(f32::NAN);
                y.push(f32::NAN);
            }
        }
        let res = inf.granger_causality(&x, &y, 2);
        assert!(
            !res.causal,
            "Every odd index is NaN, so zero contiguous lag windows exist"
        );
        assert_eq!(res.optimal_lag, 0);
    }

    #[test]
    fn test_gcomp_total_variance_coverage_and_backdoor_collider_vs_suppressor() {
        // 1. Monte Carlo coverage for Pearl G-computation E[Y | do(X=1.0)] with random Z ~ U(-sqrt(3), sqrt(3))
        //    Y = 2.0 * X + 10.0 * Z + eps (sigma_eps = 0.01): true E[Y | do(X=1)] = 2.0.
        let mut seed = 0xCAFE_BABE_1234_5678_u64;
        let mut next_u = || -> f64 {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            ((seed >> 11) as f64) / ((1u64 << 53) as f64)
        };
        let inf_plain = CausalInference::default();
        let mut covered = 0usize;
        let trials = 400;
        for _ in 0..trials {
            let n = 60;
            let mut z = Vec::with_capacity(n);
            let mut x = Vec::with_capacity(n);
            let mut y = Vec::with_capacity(n);
            for _ in 0..n {
                let zi = (next_u() - 0.5) * 3.464_101_6;
                let xi = 0.5 * zi + (next_u() - 0.5) * 1.5;
                let yi = 2.0 * xi + 10.0 * zi + (next_u() - 0.5) * 0.03;
                z.push(zi as f32);
                x.push(xi as f32);
                y.push(yi as f32);
            }
            let eff = inf_plain.estimate_causal_effect_adjusted(&x, &y, &[&z], 1.0);
            if eff.confidence_interval.0 <= 2.0 && 2.0 <= eff.confidence_interval.1 {
                covered += 1;
            }
        }
        let cov_rate = covered as f64 / trials as f64;
        assert!(
            (0.90..=0.99).contains(&cov_rate),
            "G-computation 95% CI coverage under random Z must be ~0.95 (got {cov_rate:.3})"
        );

        // 2. Backdoor graph excludes Y-descendant/bidirected colliders while keeping true suppressor confounders
        let inf_graph = CausalInference {
            graph: CausalGraph {
                nodes: vec!["X".into(), "Y".into(), "C_col".into(), "S_sup".into()],
                edges: vec![
                    CausalEdge {
                        from: "Y".into(),
                        to: "C_col".into(),
                        weight: 0.7,
                        edge_type: EdgeType::Direct,
                    },
                    CausalEdge {
                        from: "S_sup".into(),
                        to: "X".into(),
                        weight: 0.7,
                        edge_type: EdgeType::Direct,
                    },
                    CausalEdge {
                        from: "S_sup".into(),
                        to: "Y".into(),
                        weight: 0.7,
                        edge_type: EdgeType::Direct,
                    },
                ],
            },
            ..Default::default()
        };
        let mut corr = HashMap::new();
        corr.insert(("X".into(), "Y".into()), 0.35);
        corr.insert(("C_col".into(), "X".into()), 0.6);
        corr.insert(("C_col".into(), "Y".into()), 0.7);
        corr.insert(("S_sup".into(), "X".into()), 0.7);
        corr.insert(("S_sup".into(), "Y".into()), -0.7);
        let selected =
            inf_graph.identify_confounders("X", "Y", &["C_col".into(), "S_sup".into()], &corr);
        assert_eq!(selected, vec!["S_sup".to_string()]);
    }

    #[test]
    fn test_causal_ols_micro_macro_scale_equivariance_and_fwl_projection() {
        let inf = CausalInference::default();
        let n = 45;
        let z_unit: Vec<f32> = (0..n).map(|i| ((i as f32) * 0.23).sin()).collect();
        let x_unit: Vec<f32> = z_unit
            .iter()
            .enumerate()
            .map(|(i, &zi)| 0.6 * zi + ((i as f32) * 0.61).cos())
            .collect();
        let y_unit: Vec<f32> = x_unit
            .iter()
            .zip(&z_unit)
            .enumerate()
            .map(|(i, (&xi, &zi))| 1.5 + 2.25 * xi - 1.75 * zi + 0.05 * ((i as f32) * 0.91).sin())
            .collect();

        let eff_u = inf.estimate_causal_effect_adjusted(&x_unit, &y_unit, &[&z_unit], 1.25);
        assert_eq!(eff_u.method, "backdoor_adjusted_ols");

        for &scale in &[1.0e-10_f32, 1.0e10_f32] {
            let x_s: Vec<f32> = x_unit.iter().map(|&v| v * scale).collect();
            let z_s: Vec<f32> = z_unit.iter().map(|&v| v * scale).collect();
            let y_s: Vec<f32> = y_unit.iter().map(|&v| v * scale).collect();
            let eff_s = inf.estimate_causal_effect_adjusted(&x_s, &y_s, &[&z_s], 1.25 * scale);
            assert_eq!(eff_s.method, "backdoor_adjusted_ols");
            assert!(
                ((eff_s.estimated_outcome / scale) - eff_u.estimated_outcome).abs() < 1e-4,
                "Scale {scale} backdoor estimate drifted: {} vs {}",
                eff_s.estimated_outcome / scale,
                eff_u.estimated_outcome
            );
            let hw_u = 0.5 * (eff_u.confidence_interval.1 - eff_u.confidence_interval.0);
            let hw_s = 0.5 * (eff_s.confidence_interval.1 - eff_s.confidence_interval.0) / scale;
            assert!(
                (hw_s - hw_u).abs() < 1e-4,
                "Scale {scale} backdoor CI half-width drifted: {hw_s} vs {hw_u}"
            );

            let biv_u = inf.estimate_causal_effect(&x_unit, &y_unit, 1.25);
            let biv_s = inf.estimate_causal_effect(&x_s, &y_s, 1.25 * scale);
            assert!(((biv_s.estimated_outcome / scale) - biv_u.estimated_outcome).abs() < 1e-4);
            let b_hw_u = 0.5 * (biv_u.confidence_interval.1 - biv_u.confidence_interval.0);
            let b_hw_s = 0.5 * (biv_s.confidence_interval.1 - biv_s.confidence_interval.0) / scale;
            assert!((b_hw_s - b_hw_u).abs() < 1e-4);
        }

        // High-mean / low-variance offset invariance: X' = 1e6 + X, Z' = 1e6 + Z
        let x_hi: Vec<f32> = x_unit.iter().map(|&v| 1_000_000.0 + v).collect();
        let z_hi: Vec<f32> = z_unit.iter().map(|&v| 1_000_000.0 + v).collect();
        let eff_hi = inf.estimate_causal_effect_adjusted(&x_hi, &y_unit, &[&z_hi], 1_000_001.25);
        assert_eq!(eff_hi.method, "backdoor_adjusted_ols");
        assert!((eff_hi.estimated_outcome - eff_u.estimated_outcome).abs() < 0.05);
    }

    #[test]
    fn test_pc_stable_high_snr_direct_edge_retained_and_order2_single_neighborhood() {
        // High-SNR confounded direct edge A -> B with C -> A, C -> B:
        // r(A,C) = 0.999995, r(B,C) = 0.999990, r(A,B) = 0.999992 => true partial corr r(A,B|C) ~ 0.7071
        let mut inf = CausalInference::new(CausalConfig {
            min_effect_size: 0.15,
            significance_threshold: 0.05,
            max_lag: 3,
        });
        let r_ac = 0.999_995_f64;
        let r_bc = 0.999_990_f64;
        let true_pr = std::f64::consts::FRAC_1_SQRT_2;
        let r_ab = r_ac * r_bc
            + true_pr * (((1.0 - r_ac) * (1.0 + r_ac)) * ((1.0 - r_bc) * (1.0 + r_bc))).sqrt();
        let mut corr = HashMap::new();
        corr.insert(("A".into(), "C".into()), r_ac as f32);
        corr.insert(("B".into(), "C".into()), r_bc as f32);
        corr.insert(("A".into(), "B".into()), r_ab as f32);
        let g = inf.pc_skeleton(&["A".into(), "B".into(), "C".into()], &corr);
        assert!(
            g.edges
                .iter()
                .any(|e| (e.from == "A" && e.to == "B") || (e.from == "B" && e.to == "A")),
            "High-SNR direct causal edge A-B (r(A,B|C)=0.71) must NOT be falsely deleted by dimensional denom cutoff: {:?}",
            g.edges
        );

        // Single-neighborhood order-2 d-separation: X <- Z1 -> Y and X <- Z2 -> Y (Z1 _||_ Z2)
        // r(Z1,X)=r(Z1,Y)=r(Z2,X)=r(Z2,Y)=0.5 => r(X,Y)=0.5;
        // Order-1 r(X,Y|Z1) = (0.5 - 0.25)/0.75 = 0.333 > 0.15 (survives order-1),
        // Order-2 r(X,Y|Z1,Z2) = 0.0 (must prune X-Y via Z1,Z2 inside adj(X)\{Y})!
        let mut corr2 = HashMap::new();
        for (u, v, r) in [
            ("X", "Z1", 0.5_f32),
            ("Y", "Z1", 0.5),
            ("X", "Z2", 0.5),
            ("Y", "Z2", 0.5),
            ("X", "Y", 0.5),
        ] {
            corr2.insert((u.into(), v.into()), r);
        }
        let g2 = inf.pc_skeleton(&["X".into(), "Y".into(), "Z1".into(), "Z2".into()], &corr2);
        assert!(
            !g2.edges
                .iter()
                .any(|e| (e.from == "X" && e.to == "Y") || (e.from == "Y" && e.to == "X")),
            "Order-2 single-neighborhood conditioning {{Z1, Z2}} must prune X-Y: {:?}",
            g2.edges
        );
    }
}
