//! Local sensitivity analysis (One-at-a-time)
//!
//! Measures how small changes in each parameter affect the output,
//! holding all other parameters constant at their baseline values.

use std::collections::HashMap;

use super::types::*;

// TAG: surface=simulation owner=research-team rule=SIM-001
/// Local sensitivity analyzer
#[derive(Debug)]
pub struct LocalSensitivityAnalyzer {
    config: LocalSensitivityConfig,
}

impl LocalSensitivityAnalyzer {
    /// Create a new local sensitivity analyzer
    #[must_use]
    pub const fn new(config: LocalSensitivityConfig) -> Self {
        Self { config }
    }

    // TAG: surface=simulation owner=research-team rule=SIM-001
    /// Analyze local sensitivity for given parameters
    pub fn analyze<F>(
        &self,
        parameters: &[SensitivityParameter],
        outputs: &[String],
        model: F,
    ) -> SensitivityResult
    where
        F: Fn(&HashMap<String, f64>) -> HashMap<String, f64>,
    {
        let start_time = std::time::Instant::now();
        let mut output_results: HashMap<String, OutputSensitivity> = HashMap::new();
        let mut total_runs = 0;

        // Initialize output results
        for output in outputs {
            output_results.insert(
                output.clone(),
                OutputSensitivity {
                    output_name: output.clone(),
                    parameter_indices: HashMap::new(),
                    r_squared: None,
                    confidence_intervals: HashMap::new(),
                },
            );
        }

        // Run baseline once
        let baseline_values: HashMap<String, f64> = parameters
            .iter()
            .map(|p| (p.name.clone(), p.baseline))
            .collect();
        let baseline_outputs = model(&baseline_values);
        total_runs += 1;

        // For each parameter, compute local sensitivity
        for param in parameters {
            let lower = param.lower.min(param.upper);
            let upper = param.lower.max(param.upper);
            let raw_range = upper - lower;
            let range = if raw_range > 0.0 {
                raw_range
            } else {
                param.baseline.abs().max(f64::MIN_POSITIVE)
            };
            let delta = range * self.config.perturbation.clamp(1e-4, 0.5);

            let low_val = (param.baseline - delta).max(lower);
            let high_val = (param.baseline + delta).min(upper);

            // Evaluate at perturbed points
            let mut low_values = baseline_values.clone();
            let mut high_values = baseline_values.clone();

            low_values.insert(param.name.clone(), low_val);
            high_values.insert(param.name.clone(), high_val);

            let low_outputs = model(&low_values);
            let high_outputs = model(&high_values);
            total_runs += 2;

            let actual_step = (high_val - low_val).abs();
            let fwd_step = (high_val - param.baseline).abs();
            let bwd_step = (param.baseline - low_val).abs();
            let step_tol = f64::EPSILON * range;

            // TAG: surface=simulation owner=research-team rule=SIM-001
            // Compute sensitivity coefficients
            for output in outputs {
                let baseline = *baseline_outputs.get(output).unwrap_or(&0.0);
                let low = *low_outputs.get(output).unwrap_or(&0.0);
                let high = *high_outputs.get(output).unwrap_or(&0.0);

                // Central difference approximation with boundary fallbacks (scale-relative step tolerance)
                let sensitivity = if self.config.central_differences {
                    if actual_step > step_tol {
                        (high - low) / actual_step
                    } else {
                        0.0
                    }
                } else if fwd_step > step_tol {
                    (high - baseline) / fwd_step
                } else if bwd_step > step_tol {
                    (baseline - low) / bwd_step
                } else {
                    0.0
                };

                // Normalized sensitivity (scale-invariant elasticity across picomolar..macro units, NaN-safe)
                let param_scale = if param.baseline != 0.0 {
                    param.baseline.abs()
                } else {
                    range
                };
                let output_scale = if baseline != 0.0 {
                    baseline.abs()
                } else {
                    (high - low).abs().max(f64::MIN_POSITIVE)
                };
                let normalized_raw = if sensitivity.is_finite()
                    && param_scale.is_finite()
                    && output_scale.is_finite()
                {
                    sensitivity.abs() * param_scale / output_scale
                } else {
                    0.0
                };
                let normalized_sensitivity = if normalized_raw.is_finite() {
                    normalized_raw.clamp(0.0, 100.0)
                } else {
                    0.0
                };

                let index = SensitivityIndex {
                    parameter: param.name.clone(),
                    value: normalized_sensitivity,
                    index_type: IndexType::LocalCoefficient,
                    interpretation: SensitivityLevel::from_value(normalized_sensitivity),
                };

                if let Some(output_sens) = output_results.get_mut(output) {
                    output_sens
                        .parameter_indices
                        .insert(param.name.clone(), index);
                }
            }
        }

        // Compute parameter ranking
        let parameter_ranking = self.compute_ranking(&output_results, parameters.len());

        SensitivityResult {
            method: SensitivityMethod::Local,
            output_results,
            parameter_ranking,
            computation_time_secs: start_time.elapsed().as_secs_f64(),
            total_runs,
        }
    }

    // TAG: surface=simulation owner=research-team rule=SIM-001
    /// Analyze with finite difference grid (more accurate)
    pub fn analyze_with_grid<F>(
        &self,
        parameters: &[SensitivityParameter],
        outputs: &[String],
        model: F,
    ) -> SensitivityResult
    where
        F: Fn(&HashMap<String, f64>) -> HashMap<String, f64>,
    {
        let start_time = std::time::Instant::now();
        let num_points = self.config.num_points.max(2);
        let mut output_results: HashMap<String, OutputSensitivity> = HashMap::new();
        let mut total_runs = 0;

        // Initialize
        for output in outputs {
            output_results.insert(
                output.clone(),
                OutputSensitivity {
                    output_name: output.clone(),
                    parameter_indices: HashMap::new(),
                    r_squared: None,
                    confidence_intervals: HashMap::new(),
                },
            );
        }

        // TAG: surface=simulation owner=research-team rule=SIM-001
        // Baseline
        let baseline_values: HashMap<String, f64> = parameters
            .iter()
            .map(|p| (p.name.clone(), p.baseline))
            .collect();
        let baseline_outputs = model(&baseline_values);
        total_runs += 1;

        for param in parameters {
            let lower = param.lower.min(param.upper);
            let upper = param.lower.max(param.upper);
            let raw_range = upper - lower;
            let range = if raw_range > 0.0 {
                raw_range
            } else {
                param.baseline.abs().max(f64::MIN_POSITIVE)
            };

            // Generate evaluation points
            let mut points = Vec::new();
            let mut outputs_at_points: HashMap<String, Vec<f64>> = HashMap::new();

            for i in 0..num_points {
                let fraction = i as f64 / (num_points - 1) as f64;
                let value = lower + raw_range * fraction;

                let mut test_values = baseline_values.clone();
                test_values.insert(param.name.clone(), value);

                let result = model(&test_values);
                total_runs += 1;

                points.push(value);
                for output in outputs {
                    outputs_at_points
                        .entry(output.clone())
                        .or_default()
                        .push(*result.get(output).unwrap_or(&0.0));
                }
            }

            // Compute regression-based sensitivity
            for output in outputs {
                if let Some(y_values) = outputs_at_points.get(output) {
                    let slope = self.compute_linear_regression(&points, y_values);

                    // TAG: surface=simulation owner=research-team rule=SIM-001
                    let baseline = *baseline_values.get(&param.name).unwrap_or(&0.0);
                    let output_baseline = *baseline_outputs.get(output).unwrap_or(&0.0);
                    let y_min = y_values.iter().copied().fold(f64::INFINITY, f64::min);
                    let y_max = y_values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
                    let y_span = (y_max - y_min).abs();

                    let param_scale = if baseline != 0.0 {
                        baseline.abs()
                    } else {
                        range
                    };
                    let output_scale = if output_baseline != 0.0 {
                        output_baseline.abs()
                    } else {
                        y_span.max(f64::MIN_POSITIVE)
                    };
                    let normalized_raw =
                        if slope.is_finite() && param_scale.is_finite() && output_scale.is_finite()
                        {
                            slope.abs() * param_scale / output_scale
                        } else {
                            0.0
                        };
                    let normalized = if normalized_raw.is_finite() {
                        normalized_raw.clamp(0.0, 100.0)
                    } else {
                        0.0
                    };

                    let index = SensitivityIndex {
                        parameter: param.name.clone(),
                        value: normalized,
                        index_type: IndexType::StandardizedRegression,
                        interpretation: SensitivityLevel::from_value(normalized),
                    };

                    if let Some(output_sens) = output_results.get_mut(output) {
                        output_sens
                            .parameter_indices
                            .insert(param.name.clone(), index);
                    }
                }
            }
        }

        let parameter_ranking = self.compute_ranking(&output_results, parameters.len());

        SensitivityResult {
            method: SensitivityMethod::Local,
            output_results,
            parameter_ranking,
            computation_time_secs: start_time.elapsed().as_secs_f64(),
            total_runs,
        }
    }

    // TAG: surface=simulation owner=research-team rule=SIM-001
    /// Compute linear regression slope using $L_\infty$-equilibrated centered deviations
    fn compute_linear_regression(&self, x: &[f64], y: &[f64]) -> f64 {
        let pairs: Vec<(f64, f64)> = x
            .iter()
            .zip(y.iter())
            .filter(|(&xi, &yi)| xi.is_finite() && yi.is_finite())
            .map(|(&xi, &yi)| (xi, yi))
            .collect();

        if pairs.len() < 2 {
            return 0.0;
        }

        let n = pairs.len() as f64;
        let max_x = pairs.iter().map(|p| p.0.abs()).fold(0.0_f64, f64::max);
        let max_y = pairs.iter().map(|p| p.1.abs()).fold(0.0_f64, f64::max);
        if max_x == 0.0 || !max_x.is_finite() || max_y == 0.0 || !max_y.is_finite() {
            return 0.0;
        }
        let mean_x = pairs.iter().map(|p| p.0 / max_x).sum::<f64>() / n * max_x;
        let mean_y = pairs.iter().map(|p| p.1 / max_y).sum::<f64>() / n * max_y;

        let scale_x = pairs
            .iter()
            .map(|p| (p.0 - mean_x).abs())
            .fold(0.0_f64, f64::max);
        let scale_y = pairs
            .iter()
            .map(|p| (p.1 - mean_y).abs())
            .fold(0.0_f64, f64::max);
        if scale_x <= 0.0 || !scale_x.is_finite() || scale_y <= 0.0 || !scale_y.is_finite() {
            return 0.0;
        }

        let mut u_xx = 0.0;
        let mut u_xy = 0.0;
        for (xi, yi) in pairs {
            let ux = (xi - mean_x) / scale_x;
            let uy = (yi - mean_y) / scale_y;
            u_xx += ux * ux;
            u_xy += ux * uy;
        }

        if u_xx <= 0.0 || !u_xx.is_finite() {
            0.0
        } else {
            let slope = (u_xy / u_xx) * (scale_y / scale_x);
            if slope.is_finite() {
                slope
            } else {
                0.0
            }
        }
    }

    /// Compute parameter ranking across all outputs
    fn compute_ranking(
        &self,
        output_results: &HashMap<String, OutputSensitivity>,
        _num_params: usize,
    ) -> Vec<ParameterRank> {
        rank_parameters(output_results)
    }

    // TAG: surface=simulation owner=research-team rule=SIM-001
    /// Generate recommendations based on results
    #[must_use]
    pub fn generate_recommendations(&self, result: &SensitivityResult) -> Vec<String> {
        let mut recommendations = Vec::new();

        // Check for dominant parameters
        if let Some(top) = result.parameter_ranking.first() {
            if top.avg_sensitivity > 0.5 {
                recommendations.push(format!(
                    "Parameter '{}' dominates output variation ({}%). Consider tight control.",
                    top.parameter,
                    (top.avg_sensitivity * 100.0) as i32
                ));
            }
        }

        // Check for negligible parameters
        let negligible: Vec<_> = result
            .parameter_ranking
            .iter()
            .filter(|r| r.avg_sensitivity < 0.05)
            .map(|r| r.parameter.clone())
            .collect();

        if !negligible.is_empty() && negligible.len() < result.parameter_ranking.len() {
            recommendations.push(format!(
                "Parameters {} have negligible effect. Consider fixing at baseline values.",
                negligible.join(", ")
            ));
        }

        // Check parameter count efficiency
        let significant_count = result
            .parameter_ranking
            .iter()
            .filter(|r| r.significant_outputs > 0)
            .count();

        if significant_count < result.parameter_ranking.len() / 2 {
            recommendations.push(
                "Many parameters show low sensitivity. Consider reducing parameter space."
                    .to_string(),
            );
        }

        recommendations
    }
}

// TAG: surface=simulation owner=research-team rule=SIM-001
impl Default for LocalSensitivityAnalyzer {
    fn default() -> Self {
        Self::new(LocalSensitivityConfig::default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_model(inputs: &HashMap<String, f64>) -> HashMap<String, f64> {
        let x1 = inputs.get("x1").copied().unwrap_or(1.0);
        let x2 = inputs.get("x2").copied().unwrap_or(1.0);
        let x3 = inputs.get("x3").copied().unwrap_or(1.0);

        let mut outputs = HashMap::new();
        // y = 2*x1 + 0.5*x2 + 0.1*x3
        outputs.insert("y".to_string(), 2.0 * x1 + 0.5 * x2 + 0.1 * x3);
        outputs
    }

    #[test]
    fn test_local_sensitivity_ranking() {
        let analyzer = LocalSensitivityAnalyzer::default();

        let params = vec![
            SensitivityParameter {
                name: "x1".to_string(),
                // TAG: surface=simulation owner=research-team rule=SIM-001
                param_type: ParameterType::Continuous,
                baseline: 1.0,
                lower: 0.0,
                upper: 2.0,
                distribution: DistributionType::Uniform,
            },
            SensitivityParameter {
                name: "x2".to_string(),
                param_type: ParameterType::Continuous,
                baseline: 1.0,
                lower: 0.0,
                upper: 2.0,
                distribution: DistributionType::Uniform,
            },
            SensitivityParameter {
                name: "x3".to_string(),
                param_type: ParameterType::Continuous,
                baseline: 1.0,
                lower: 0.0,
                upper: 2.0,
                distribution: DistributionType::Uniform,
            },
        ];

        let result = analyzer.analyze(&params, &["y".to_string()], test_model);

        // x1 should be most sensitive (coefficient 2.0)
        assert_eq!(result.parameter_ranking[0].parameter, "x1");
        // x3 should be least sensitive (coefficient 0.1)
        assert_eq!(result.parameter_ranking[2].parameter, "x3");
    }

    #[test]
    fn test_recommendations() {
        let analyzer = LocalSensitivityAnalyzer::default();

        let params = vec![
            // TAG: surface=simulation owner=research-team rule=SIM-001
            SensitivityParameter {
                name: "dominant".to_string(),
                param_type: ParameterType::Continuous,
                baseline: 1.0,
                lower: 0.0,
                upper: 2.0,
                distribution: DistributionType::Uniform,
            },
            SensitivityParameter {
                name: "weak".to_string(),
                param_type: ParameterType::Continuous,
                baseline: 1.0,
                lower: 0.0,
                upper: 2.0,
                distribution: DistributionType::Uniform,
            },
        ];

        let result = analyzer.analyze(&params, &["y".to_string()], |inputs| {
            let dom = inputs.get("dominant").copied().unwrap_or(1.0);
            let weak = inputs.get("weak").copied().unwrap_or(1.0);
            let mut out = HashMap::new();
            // Dominant parameter has 10x coefficient
            out.insert("y".to_string(), 10.0 * dom + 0.1 * weak);
            out
        });

        let recs = analyzer.generate_recommendations(&result);
        assert!(!recs.is_empty());
        assert!(recs[0].contains("dominant"));
    }

    #[test]
    fn test_zero_baseline_and_boundary_forward_difference() {
        let mut config = LocalSensitivityConfig::default();
        config.central_differences = false; // test forward differences at boundary
        let analyzer = LocalSensitivityAnalyzer::new(config);

        let params = vec![
            SensitivityParameter {
                name: "zero_base".to_string(),
                param_type: ParameterType::Continuous,
                baseline: 0.0, // baseline at 0 must not collapse elasticity to 0
                lower: -1.0,
                upper: 1.0,
                distribution: DistributionType::Uniform,
            },
            SensitivityParameter {
                name: "at_upper_bound".to_string(),
                param_type: ParameterType::Continuous,
                baseline: 2.0, // baseline equals upper bound, forward step is 0
                lower: 0.0,
                upper: 2.0,
                distribution: DistributionType::Uniform,
            },
        ];

        let result = analyzer.analyze(&params, &["y".to_string()], |inputs| {
            let z = inputs.get("zero_base").copied().unwrap_or(0.0);
            let u = inputs.get("at_upper_bound").copied().unwrap_or(2.0);
            let mut out = HashMap::new();
            out.insert("y".to_string(), 5.0 * z + 3.0 * u);
            out
        });

        let y_res = &result.output_results["y"];
        assert!(y_res.parameter_indices["zero_base"].value > 0.0);
        assert!(y_res.parameter_indices["at_upper_bound"].value > 0.0);
    }

    #[test]
    fn test_picomolar_scale_invariance_no_step_truncation() {
        let analyzer = LocalSensitivityAnalyzer::default();
        let params = vec![SensitivityParameter {
            name: "k_rate".to_string(),
            param_type: ParameterType::Continuous,
            baseline: 1e-13,
            lower: 5e-14,
            upper: 2e-13,
            distribution: DistributionType::Uniform,
        }];
        let result = analyzer.analyze(&params, &["y".to_string()], |inputs| {
            let k = inputs.get("k_rate").copied().unwrap_or(1e-13);
            let mut out = HashMap::new();
            out.insert("y".to_string(), 3.0 * k);
            out
        });
        let idx = &result.output_results["y"].parameter_indices["k_rate"];
        assert!(
            (idx.value - 1.0).abs() < 1e-6,
            "Picomolar linear parameter y=3k must retain exact unit elasticity 1.0, got {}",
            idx.value
        );
    }

    #[test]
    fn test_nan_model_output_never_ranks_critical_100() {
        let analyzer = LocalSensitivityAnalyzer::default();
        let params = vec![
            SensitivityParameter {
                name: "broken".to_string(),
                param_type: ParameterType::Continuous,
                baseline: 1.0,
                lower: 0.0,
                upper: 2.0,
                distribution: DistributionType::Uniform,
            },
            SensitivityParameter {
                name: "healthy".to_string(),
                param_type: ParameterType::Continuous,
                baseline: 1.0,
                lower: 0.0,
                upper: 2.0,
                distribution: DistributionType::Uniform,
            },
        ];
        let result = analyzer.analyze(&params, &["y".to_string()], |inputs| {
            let b = inputs.get("broken").copied().unwrap_or(1.0);
            let h = inputs.get("healthy").copied().unwrap_or(1.0);
            let mut out = HashMap::new();
            let val = if (b - 1.0).abs() > 1e-9 {
                f64::NAN
            } else {
                2.0 * h
            };
            out.insert("y".to_string(), val);
            out
        });
        let y_res = &result.output_results["y"];
        assert_eq!(y_res.parameter_indices["broken"].value, 0.0);
        assert_eq!(result.parameter_ranking[0].parameter, "healthy");
    }
}
