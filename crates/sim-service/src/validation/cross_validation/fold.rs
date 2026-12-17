//! Cross-validation orchestration
//!
//! Coordinates splitting, training, evaluation across folds.

use std::collections::HashMap;

use super::metrics::create_metric;
use super::splitter::*;
use super::types::*;
use tracing::{debug, info};

// TAG: surface=simulation owner=research-team rule=SIM-001
/// Cross-validation orchestrator
#[derive(Debug)]
pub struct CrossValidator {
    config: CrossValidationConfig,
}

impl CrossValidator {
    /// Create a new cross-validator
    #[must_use]
    pub const fn new(config: CrossValidationConfig) -> Self {
        Self { config }
    }

    // TAG: surface=simulation owner=research-team rule=SIM-001
    /// Run cross-validation with a model
    pub fn validate<M: Model>(
        &self,
        dataset: &Dataset,
        model_factory: &dyn Fn() -> M,
        metric_names: &[String],
    ) -> CrossValidationResult {
        let start_time = std::time::Instant::now();

        // Generate folds
        let folds = self.generate_folds(dataset);
        info!("Generated {} folds", folds.len());

        let mut fold_results = Vec::new();

        for fold in &folds {
            debug!("Processing fold {}/{}", fold.index + 1, folds.len());

            // Split data
            let (train_features, train_target) =
                self.extract_fold_data(dataset, &fold.train_indices);
            let (val_features, val_target) = self.extract_fold_data(dataset, &fold.val_indices);

            // Create and train model
            let fold_start = std::time::Instant::now();
            let mut model = model_factory();
            model.fit(&train_features, &train_target);
            let fit_time = fold_start.elapsed().as_secs_f64();

            // Predict
            let pred_start = std::time::Instant::now();
            let train_preds = model.predict(&train_features);
            let val_preds = model.predict(&val_features);
            let predict_time = pred_start.elapsed().as_secs_f64();

            // TAG: surface=simulation owner=platform-team rule=GENERAL-001
            // Calculate metrics
            let train_predictions = Predictions {
                true_values: train_target.clone(),
                predicted: train_preds,
                probabilities: None,
            };
            let val_predictions = Predictions {
                true_values: val_target.clone(),
                predicted: val_preds,
                probabilities: None,
            };

            let train_metrics = self.calculate_metrics(&train_predictions, metric_names);
            let val_metrics = self.calculate_metrics(&val_predictions, metric_names);

            fold_results.push(FoldResult {
                fold: fold.index,
                train_size: train_target.len(),
                val_size: val_target.len(),
                train_metrics,
                val_metrics,
                fit_time_secs: fit_time,
                predict_time_secs: predict_time,
            });
        }

        let aggregated_metrics = self.aggregate_metrics(&fold_results, metric_names);

        CrossValidationResult {
            config: self.config.clone(),
            fold_results,
            aggregated_metrics,
            computation_time_secs: start_time.elapsed().as_secs_f64(),
        }
    }

    // TAG: surface=simulation owner=research-team rule=SIM-001
    /// Generate folds based on configuration
    #[must_use]
    pub fn generate_folds(&self, dataset: &Dataset) -> Vec<Fold> {
        match self.config.method {
            CrossValidationMethod::KFold => {
                let splitter = KFold {
                    n_splits: self.config.n_folds,
                    shuffle: self.config.shuffle,
                    seed: self.config.seed,
                };
                splitter.split(dataset)
            }
            CrossValidationMethod::StratifiedKFold => {
                let splitter = StratifiedKFold {
                    n_splits: self.config.n_folds,
                    shuffle: self.config.shuffle,
                    seed: self.config.seed,
                };
                splitter.split(dataset)
            }
            CrossValidationMethod::GroupKFold => {
                let splitter = GroupKFold {
                    n_splits: self.config.n_folds,
                };
                // TAG: surface=simulation owner=research-team rule=SIM-001
                splitter.split(dataset)
            }
            CrossValidationMethod::TimeSeriesSplit => {
                let splitter = TimeSeriesSplit {
                    n_splits: self.config.n_folds,
                    max_train_size: None,
                    test_size: None,
                };
                splitter.split(dataset)
            }
            CrossValidationMethod::ShuffleSplit => {
                let splitter = TrainTestSplit {
                    test_size: self.config.test_size.unwrap_or(0.2),
                    shuffle: self.config.shuffle,
                    seed: self.config.seed,
                };
                splitter.split(dataset)
            }
            CrossValidationMethod::LeaveOneOut => {
                let splitter = LeaveOneOut;
                splitter.split(dataset)
            }
            CrossValidationMethod::LeavePOut => {
                // Leave-p-out not implemented, fallback to KFold
                let splitter = KFold {
                    n_splits: self.config.n_folds,
                    shuffle: self.config.shuffle,
                    seed: self.config.seed,
                };
                splitter.split(dataset)
            }
        }
    }

    /// Extract data for given indices
    fn extract_fold_data(&self, dataset: &Dataset, indices: &[usize]) -> (Vec<Vec<f64>>, Vec<f64>) {
        let max_n = dataset.features.len().min(dataset.target.len());
        let features: Vec<_> = indices
            .iter()
            .filter(|&&i| i < max_n)
            .map(|&i| dataset.features[i].clone())
            .collect();
        let target: Vec<_> = indices
            .iter()
            .filter(|&&i| i < max_n)
            .map(|&i| dataset.target[i])
            .collect();
        (features, target)
    }

    // TAG: surface=simulation owner=research-team rule=SIM-001
    /// Calculate metrics for predictions
    fn calculate_metrics(
        &self,
        predictions: &Predictions,
        metric_names: &[String],
    ) -> HashMap<String, f64> {
        let mut metrics = HashMap::new();

        for name in metric_names {
            let metric = create_metric(name);
            let value = metric.calculate(predictions);
            metrics.insert(name.clone(), value);
        }

        metrics
    }

    fn aggregate_metric_series<F>(metric_names: &[String], extract_values: F) -> AggregatedMetrics
    where
        F: Fn(&str) -> Vec<f64>,
    {
        let mut mean = HashMap::new();
        let mut std = HashMap::new();
        let mut min = HashMap::new();
        let mut max = HashMap::new();
        let mut ci_95 = HashMap::new();

        for name in metric_names {
            let values = extract_values(name);
            if values.is_empty() {
                continue;
            }
            let n = values.len();
            let max_abs = values.iter().map(|v| v.abs()).fold(0.0_f64, f64::max);
            let (m, s) = if max_abs > 0.0 && max_abs.is_finite() {
                let inv = 1.0 / max_abs;
                let u_m = values.iter().map(|&v| v * inv).sum::<f64>() / n as f64;
                let u_var = if n > 1 {
                    values.iter().map(|&v| (v * inv - u_m).powi(2)).sum::<f64>() / (n - 1) as f64
                } else {
                    0.0
                };
                (u_m * max_abs, u_var.sqrt() * max_abs)
            } else {
                (0.0, 0.0)
            };
            let min_val = values.iter().copied().fold(f64::INFINITY, f64::min);
            let max_val = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            let ci_margin = if n > 1 {
                let t_crit = sim_core::stats::student_t_two_tailed_critical(0.95, (n - 1) as f64);
                t_crit * s / (n as f64).sqrt()
            } else {
                0.0
            };

            mean.insert(name.clone(), m);
            std.insert(name.clone(), s);
            min.insert(name.clone(), min_val);
            max.insert(name.clone(), max_val);
            ci_95.insert(name.clone(), (m - ci_margin, m + ci_margin));
        }

        AggregatedMetrics {
            mean,
            std,
            min,
            max,
            ci_95,
        }
    }

    /// Aggregate metrics across folds using exact continuous Student-t 95% CIs
    fn aggregate_metrics(
        &self,
        fold_results: &[FoldResult],
        metric_names: &[String],
    ) -> AggregatedMetrics {
        Self::aggregate_metric_series(metric_names, |name| {
            fold_results
                .iter()
                .filter_map(|f| f.val_metrics.get(name).copied())
                .filter(|v| v.is_finite())
                .collect()
        })
    }

    // TAG: surface=simulation owner=research-team rule=SIM-001
    /// Generate learning curves
    pub fn learning_curve<M: Model>(
        &self,
        dataset: &Dataset,
        model_factory: &dyn Fn() -> M,
        metric_name: &str,
        train_sizes: &[f64],
    ) -> Vec<LearningCurvePoint> {
        let mut curve = Vec::new();
        let n = dataset.target.len();
        if n < 2 {
            return curve;
        }

        let splitter = TrainTestSplit {
            test_size: 0.2,
            shuffle: true,
            seed: self.config.seed,
        };
        let folds = splitter.split(dataset);
        if folds.is_empty() || folds[0].train_indices.is_empty() {
            return curve;
        }
        let test_indices = folds[0].val_indices.clone();
        let train_indices_all = folds[0].train_indices.clone();

        let (test_features, test_target) = self.extract_fold_data(dataset, &test_indices);

        for &fraction in train_sizes {
            if !fraction.is_finite() || fraction <= 0.0 {
                continue;
            }
            let train_size = ((train_indices_all.len() as f64) * fraction.clamp(0.0, 1.0))
                .round()
                .clamp(1.0, train_indices_all.len() as f64) as usize;
            let train_indices = &train_indices_all[..train_size.min(train_indices_all.len())];

            let (train_features, train_target) = self.extract_fold_data(dataset, train_indices);

            // Train model
            // TAG: surface=simulation owner=platform-team rule=GENERAL-001
            let mut model = model_factory();
            model.fit(&train_features, &train_target);

            // Predict on train and test
            let train_preds = model.predict(&train_features);
            let test_preds = model.predict(&test_features);

            let metric = create_metric(metric_name);

            let train_score = metric.calculate(&Predictions {
                true_values: train_target.clone(),
                predicted: train_preds,
                probabilities: None,
            });

            let test_score = metric.calculate(&Predictions {
                true_values: test_target.clone(),
                predicted: test_preds,
                probabilities: None,
            });

            curve.push(LearningCurvePoint {
                train_size,
                train_score,
                val_score: test_score,
            });
        }

        curve
    }

    // TAG: surface=simulation owner=research-team rule=SIM-001
    /// Nested cross-validation
    pub fn nested_validate<M: Model>(
        &self,
        dataset: &Dataset,
        inner_cv: &CrossValidationConfig,
        model_factory: &dyn Fn() -> M,
        metric_names: &[String],
    ) -> NestedCVResult {
        // Outer loop
        let outer_folds = self.generate_folds(dataset);
        let mut outer_results = Vec::new();
        let mut outer_val_results = Vec::new();

        for fold in &outer_folds {
            let (train_features, train_target) =
                self.extract_fold_data(dataset, &fold.train_indices);
            let max_idx = fold.train_indices.iter().copied().max().unwrap_or(0);
            let inner_dataset = Dataset {
                features: train_features.clone(),
                target: train_target.clone(),
                sample_weights: dataset
                    .sample_weights
                    .as_ref()
                    .filter(|sw| sw.len() > max_idx)
                    .map(|sw| fold.train_indices.iter().map(|&i| sw[i]).collect()),
                groups: dataset
                    .groups
                    .as_ref()
                    .filter(|g| g.len() > max_idx)
                    .map(|g| fold.train_indices.iter().map(|&i| g[i].clone()).collect()),
                stratify: dataset
                    .stratify
                    .as_ref()
                    .filter(|st| st.len() > max_idx)
                    .map(|st| fold.train_indices.iter().map(|&i| st[i].clone()).collect()),
            };

            let inner_validator = Self::new(inner_cv.clone());
            let inner_result =
                inner_validator.validate(&inner_dataset, model_factory, metric_names);

            // TAG: surface=simulation owner=research-team rule=SIM-001
            outer_results.push(inner_result);

            // Fit model on outer training fold and evaluate on held-out outer validation fold
            let (val_features, val_target) = self.extract_fold_data(dataset, &fold.val_indices);
            let mut outer_model = model_factory();
            outer_model.fit(&train_features, &train_target);
            let val_preds = outer_model.predict(&val_features);
            let val_predictions = Predictions {
                true_values: val_target.clone(),
                predicted: val_preds,
                probabilities: None,
            };
            let outer_fold_val_metrics = self.calculate_metrics(&val_predictions, metric_names);
            outer_val_results.push(outer_fold_val_metrics);
        }

        // Aggregate unbiased performance
        let unbiased_performance = self.aggregate_nested_results(&outer_val_results, metric_names);

        NestedCVResult {
            outer_results,
            unbiased_performance,
        }
    }

    fn aggregate_nested_results(
        &self,
        fold_metrics: &[HashMap<String, f64>],
        metric_names: &[String],
    ) -> AggregatedMetrics {
        Self::aggregate_metric_series(metric_names, |name| {
            fold_metrics
                .iter()
                .filter_map(|m| m.get(name).copied())
                .filter(|v| v.is_finite())
                .collect()
        })
    }
}

// TAG: surface=simulation owner=research-team rule=SIM-001
impl Default for CrossValidator {
    fn default() -> Self {
        Self::new(CrossValidationConfig::default())
    }
}

/// Simple baseline model for testing
#[derive(Debug)]
pub struct BaselineModel {
    mean_target: f64,
}

impl BaselineModel {
    #[must_use]
    /// fn
    pub const fn new() -> Self {
        Self { mean_target: 0.0 }
    }
}

impl Default for BaselineModel {
    fn default() -> Self {
        Self::new()
    }
}

// TAG: surface=simulation owner=platform-team rule=GENERAL-001
impl Model for BaselineModel {
    fn fit(&mut self, _features: &[Vec<f64>], target: &[f64]) {
        let clean: Vec<f64> = target.iter().copied().filter(|v| v.is_finite()).collect();
        if !clean.is_empty() {
            let max_abs = clean.iter().map(|v| v.abs()).fold(0.0_f64, f64::max);
            if max_abs > 0.0 && max_abs.is_finite() {
                self.mean_target = (clean.iter().map(|&v| v / max_abs).sum::<f64>()
                    / clean.len() as f64)
                    * max_abs;
            } else {
                self.mean_target = 0.0;
            }
        }
    }

    fn predict(&self, features: &[Vec<f64>]) -> Vec<f64> {
        vec![self.mean_target; features.len()]
    }

    fn name(&self) -> &'static str {
        "Baseline"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn create_test_dataset(n: usize) -> Dataset {
        Dataset {
            features: (0..n).map(|i| vec![i as f64, (i * 2) as f64]).collect(),
            target: (0..n).map(|i| (i as f64) * 2.0).collect(),
            sample_weights: None,
            groups: None,
            stratify: None,
        }
    }

    // TAG: surface=simulation owner=research-team rule=SIM-001
    #[test]
    fn test_cross_validation() {
        let config = CrossValidationConfig {
            method: CrossValidationMethod::KFold,
            n_folds: 3,
            seed: Some(42),
            shuffle: true,
            ..Default::default()
        };

        let validator = CrossValidator::new(config);
        let dataset = create_test_dataset(30);

        let result = validator.validate(&dataset, &|| BaselineModel::new(), &["mse".to_string()]);

        assert_eq!(result.fold_results.len(), 3);
        assert!(result.aggregated_metrics.mean.contains_key("mse"));
    }

    #[test]
    fn test_learning_curve() {
        let config = CrossValidationConfig::default();
        let validator = CrossValidator::new(config);
        let dataset = create_test_dataset(100);

        let curve =
            validator.learning_curve(&dataset, &|| BaselineModel::new(), "mse", &[0.2, 0.5, 0.8]);

        assert_eq!(curve.len(), 3);
        assert!(curve[0].train_size < curve[1].train_size);
    }

    #[test]
    fn test_nested_validate_guards_ragged_auxiliary_slices() {
        let config = CrossValidationConfig {
            method: CrossValidationMethod::KFold,
            n_folds: 3,
            seed: Some(42),
            shuffle: false,
            ..Default::default()
        };
        let mut dataset = create_test_dataset(15);
        dataset.sample_weights = Some(vec![1.0, 2.0]); // Shorter than features/target
        let validator = CrossValidator::new(config.clone());
        let nested = validator.nested_validate(
            &dataset,
            &config,
            &|| BaselineModel::new(),
            &["mse".to_string()],
        );
        assert_eq!(nested.outer_results.len(), 3);
    }
}
