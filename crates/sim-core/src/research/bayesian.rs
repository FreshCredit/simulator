//! Bayesian Validation (P2-RES-5)
//!
//! Bayesian model validation and comparison.

use serde::{Deserialize, Serialize};

/// Lanczos approximation for log-gamma function ln(Γ(z)) (canonicalized in `wetlab_calibration::ln_gamma`).
#[must_use]
pub fn ln_gamma(z: f64) -> f64 {
    if z <= 0.0 || !z.is_finite() {
        return 0.0;
    }
    let val = crate::wetlab_calibration::ln_gamma(z);
    if val.is_finite() {
        val
    } else {
        0.0
    }
}

// TAG: surface=simulation owner=research-team rule=SIM-001
/// Bayesian model
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BayesianModel {
    /// name.
    pub name: String,
    /// parameters.
    pub parameters: Vec<Parameter>,
    /// likelihood.
    pub likelihood: LikelihoodFunction,
    /// prior.
    pub prior: PriorDistribution,
}

/// Model parameter
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Parameter {
    /// name.
    pub name: String,
    /// prior mean.
    pub prior_mean: f64,
    /// prior std.
    pub prior_std: f64,
    /// posterior mean.
    pub posterior_mean: Option<f64>,
    /// posterior std.
    pub posterior_std: Option<f64>,
}

// TAG: surface=simulation owner=research-team rule=SIM-001
/// Likelihood function type
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LikelihoodFunction {
    /// gaussian.
    Gaussian,
    /// binomial.
    Binomial,
    /// poisson.
    Poisson,
    /// exponential.
    Exponential,
}

/// Prior distribution
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PriorDistribution {
    /// gaussian.
    Gaussian,
    /// uniform.
    Uniform,
    /// beta.
    Beta,
    /// gamma.
    Gamma,
}

// TAG: surface=simulation owner=research-team rule=SIM-001
/// MCMC configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McmcConfig {
    /// n samples.
    pub n_samples: usize,
    /// burn in.
    pub burn_in: usize,
    /// thinning.
    pub thinning: usize,
    /// step size.
    pub step_size: f64,
    /// random seed for reproducible MCMC sampling
    pub seed: Option<u64>,
}

impl Default for McmcConfig {
    fn default() -> Self {
        Self {
            n_samples: 1000,
            burn_in: 400,
            thinning: 1,
            step_size: 0.2,
            seed: Some(42),
        }
    }
}

/// Bayesian validator
#[derive(Debug, Clone)]
pub struct BayesianValidator {
    /// mcmc config.
    pub mcmc_config: McmcConfig,
}
// POT-005: Beta moments to shape parameters helper
fn beta_moments_to_params(mean: f64, std: f64) -> (f64, f64) {
    let mean = if mean.is_finite() {
        mean.clamp(1e-4, 1.0 - 1e-4)
    } else {
        0.5
    };
    let std = if std.is_finite() { std.max(1e-4) } else { 0.1 };
    let max_var = mean * (1.0 - mean);
    let var = std.powi(2).clamp(1e-6, 0.99 * max_var);
    let factor = (max_var / var) - 1.0;
    ((mean * factor).max(1e-4), ((1.0 - mean) * factor).max(1e-4))
}

// POT-005: Gamma moments to shape/rate parameters helper
fn gamma_moments_to_params(mean: f64, std: f64) -> (f64, f64) {
    let mean = if mean.is_finite() {
        mean.max(1e-4)
    } else {
        1.0
    };
    let std = if std.is_finite() { std.max(1e-3) } else { 1.0 };
    let var = std.powi(2);
    let shape = (mean * mean / var).max(1e-4);
    let rate = (mean / var).max(1e-4);
    (shape, rate)
}

// POT-005: Parameter MLE resolver helper
const SCALE_SAFE_POS_FLOOR: f64 = 1.0e-150;

fn resolve_param_mle(
    likelihood: LikelihoodFunction,
    idx: usize,
    post: Option<f64>,
    sample_mean: f64,
    sample_var: f64,
    prior: f64,
) -> f64 {
    if let Some(p) = post {
        match (likelihood, idx) {
            (LikelihoodFunction::Binomial, 0) => p.clamp(1e-12, 1.0 - 1e-12),
            (LikelihoodFunction::Poisson, 0) => p.max(SCALE_SAFE_POS_FLOOR),
            (LikelihoodFunction::Exponential, 0) => p.max(SCALE_SAFE_POS_FLOOR),
            (LikelihoodFunction::Gaussian, 1) => p.max(SCALE_SAFE_POS_FLOOR),
            _ => p,
        }
    } else {
        match (likelihood, idx) {
            (LikelihoodFunction::Gaussian, 0) => sample_mean,
            (LikelihoodFunction::Gaussian, 1) => sample_var.sqrt().max(SCALE_SAFE_POS_FLOOR),
            (LikelihoodFunction::Binomial, 0) => sample_mean.clamp(1e-12, 1.0 - 1e-12),
            (LikelihoodFunction::Poisson, 0) => sample_mean.max(SCALE_SAFE_POS_FLOOR),
            (LikelihoodFunction::Exponential, 0) => {
                if sample_mean > SCALE_SAFE_POS_FLOOR {
                    1.0 / sample_mean
                } else {
                    1.0
                }
            }
            _ => prior,
        }
    }
}

fn gaussian_log_density_val(x: f64, mean: f64, std: f64) -> f64 {
    -0.5 * ((x - mean) / std).powi(2) - (std * (2.0 * std::f64::consts::PI).sqrt()).ln()
}

fn standard_normal_cdf_f64(z: f64) -> f64 {
    if !z.is_finite() {
        return if z.is_sign_negative() { 0.0 } else { 1.0 };
    }
    let ax = z.abs() * std::f64::consts::FRAC_1_SQRT_2;
    let t = 1.0 / (1.0 + 0.327_591_1 * ax);
    let poly = t
        * (0.254_829_592
            + t * (-0.284_496_736
                + t * (1.421_413_741 + t * (-1.453_152_027 + t * 1.061_405_429))));
    let tail = 0.5 * poly * (-ax * ax).exp();
    if z >= 0.0 {
        1.0 - tail
    } else {
        tail
    }
}

/// Vehtari et al. (2021) multi-chain split-Rhat and pooled Geyer IPS effective sample size.
#[must_use]
pub fn split_r_hat_and_ess_for_audit(chains: &[Vec<f64>]) -> (f64, f64) {
    split_r_hat_and_ess(chains)
}

/// Acklam's rational approximation for standard normal quantile $\Phi^{-1}(p)$ (max error < 1.15e-9).
fn acklam_norm_inv(p_in: f64) -> f64 {
    crate::stats::norm_inv(p_in.clamp(1e-9, 1.0 - 1e-9))
}

/// Tie-averaged mid-rank Blom normal-score transformation (Vehtari et al. 2021).
fn rank_normalize_halves(halves: &[Vec<f64>], n: usize) -> Vec<Vec<f64>> {
    let m = halves.len();
    let total = m * n;
    let mut indexed: Vec<(f64, usize, usize)> = Vec::with_capacity(total);
    for (ci, h) in halves.iter().enumerate() {
        for (di, &val) in h[..n].iter().enumerate() {
            indexed.push((val, ci, di));
        }
    }
    indexed.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut z_halves = vec![vec![0.0_f64; n]; m];
    let denom = (total as f64) + 0.25;
    let mut start = 0usize;
    while start < total {
        let mut end = start + 1;
        while end < total && indexed[end].0 == indexed[start].0 {
            end += 1;
        }
        let avg_rank = 0.5 * ((start + 1) as f64 + (end as f64));
        let z = acklam_norm_inv((avg_rank - 0.375) / denom);
        for &(_, ci, di) in &indexed[start..end] {
            z_halves[ci][di] = z;
        }
        start = end;
    }
    z_halves
}

fn raw_split_r_hat_and_ess(halves: &[Vec<f64>], n: usize) -> (f64, f64) {
    let m = halves.len();
    let nf = n as f64;
    let mf = m as f64;
    let means: Vec<f64> = halves
        .iter()
        .map(|h| h[..n].iter().sum::<f64>() / nf)
        .collect();
    let vars: Vec<f64> = halves
        .iter()
        .zip(&means)
        .map(|(h, &mu)| h[..n].iter().map(|&x| (x - mu).powi(2)).sum::<f64>() / (nf - 1.0))
        .collect();
    let w = vars.iter().sum::<f64>() / mf;
    let grand_mean = means.iter().sum::<f64>() / mf;
    let b = (nf / (mf - 1.0))
        * means
            .iter()
            .map(|&mu| (mu - grand_mean).powi(2))
            .sum::<f64>();
    let scale_sq = vars
        .iter()
        .copied()
        .fold(w, f64::max)
        .max(grand_mean * grand_mean);
    let w_floor = f64::EPSILON * scale_sq.max(f64::MIN_POSITIVE);
    if w <= w_floor {
        return (if b > w_floor { 999.0 } else { 1.0 }, 1.0);
    }
    let var_plus = ((nf - 1.0) / nf) * w + (1.0 / nf) * b;
    let r_hat = (var_plus / w).sqrt();

    let lag_rho = |lag: usize| -> f64 {
        if lag == 0 {
            return 1.0;
        }
        if lag >= n {
            return 0.0;
        }
        let avg_variogram: f64 = halves
            .iter()
            .map(|h| {
                h[..n - lag]
                    .iter()
                    .zip(&h[lag..n])
                    .map(|(&a, &b)| (b - a).powi(2))
                    .sum::<f64>()
                    / ((n - lag) as f64)
            })
            .sum::<f64>()
            / mf;
        (1.0 - avg_variogram / (2.0 * var_plus)).clamp(-1.0, 1.0)
    };
    let mut tau = -1.0_f64;
    let mut prev_pair = f64::INFINITY;
    for k in 0..(n / 2).min(256) {
        let pair = lag_rho(2 * k) + lag_rho(2 * k + 1);
        if pair <= 0.0 {
            break;
        }
        let mono = pair.min(prev_pair);
        prev_pair = mono;
        tau += 2.0 * mono;
    }
    (r_hat, ((mf * nf) / tau.max(1.0)).clamp(1.0, mf * nf))
}

fn split_r_hat_and_ess(chains: &[Vec<f64>]) -> (f64, f64) {
    let mut halves: Vec<Vec<f64>> = Vec::new();
    for ch in chains {
        let half = ch.len() / 2;
        if half >= 2 {
            halves.push(ch[..half].to_vec());
            halves.push(ch[half..2 * half].to_vec());
        }
    }
    let m = halves.len();
    let Some(n) = halves.iter().map(Vec::len).min() else {
        let total: usize = chains.iter().map(Vec::len).sum();
        return (1.0, (total as f64).max(1.0));
    };
    if m < 2 || n < 2 {
        return (1.0, 1.0);
    }
    let (_, raw_ess) = raw_split_r_hat_and_ess(&halves, n);
    if halves.iter().any(|h| {
        let mu = h[..n].iter().sum::<f64>() / (n as f64);
        let tol = f64::EPSILON * mu.abs().max(f64::MIN_POSITIVE);
        h[..n].iter().all(|&x| (x - mu).abs() <= tol)
    }) {
        let (raw_r, _) = raw_split_r_hat_and_ess(&halves, n);
        return (raw_r, raw_ess.min(1.0));
    }
    let z_bulk = rank_normalize_halves(&halves, n);
    let (rhat_bulk, ess_bulk) = raw_split_r_hat_and_ess(&z_bulk, n);

    let mut pooled: Vec<f64> = halves.iter().flat_map(|h| h[..n].iter().copied()).collect();
    pooled.sort_by(f64::total_cmp);
    let mid = pooled.len() / 2;
    let median = if pooled.len() % 2 == 1 {
        pooled[mid]
    } else {
        0.5 * (pooled[mid - 1] + pooled[mid])
    };
    let folded: Vec<Vec<f64>> = halves
        .iter()
        .map(|h| h[..n].iter().map(|&x| (x - median).abs()).collect())
        .collect();
    let z_tail = rank_normalize_halves(&folded, n);
    let (rhat_tail, ess_tail) = raw_split_r_hat_and_ess(&z_tail, n);
    (rhat_bulk.max(rhat_tail), ess_bulk.min(ess_tail))
}

fn geyer_ips_ess(samples: &[f64], mean: f64, variance: f64) -> f64 {
    let n = samples.len();
    if n <= 1 {
        return n as f64;
    }
    let var_floor = f64::EPSILON * (mean * mean).max(f64::MIN_POSITIVE);
    if !variance.is_finite() || variance <= var_floor {
        return 1.0;
    }
    let denom = ((n - 1) as f64) * variance;
    let lag_rho = |lag: usize| -> f64 {
        if lag == 0 {
            return 1.0;
        }
        if lag >= n {
            return 0.0;
        }
        let cov: f64 = samples[..n - lag]
            .iter()
            .zip(&samples[lag..])
            .map(|(&a, &b)| (a - mean) * (b - mean))
            .sum();
        (cov / denom).clamp(-1.0, 1.0)
    };
    let max_pairs = (n / 2).min(256);
    let mut tau = -1.0_f64;
    let mut prev_pair_sum = f64::INFINITY;
    for k in 0..max_pairs {
        let r_even = lag_rho(2 * k);
        let r_odd = lag_rho(2 * k + 1);
        let pair_sum = r_even + r_odd;
        if pair_sum <= 0.0 {
            break;
        }
        // Initial Monotone Sequence (IMS) cap ensures non-increasing positive pairs (Geyer 1992 §3.1)
        let monotone_pair = pair_sum.min(prev_pair_sum);
        prev_pair_sum = monotone_pair;
        tau += 2.0 * monotone_pair;
    }
    let ess = (n as f64) / tau.max(1.0);
    ess.clamp(1.0, n as f64)
}

#[inline]
fn is_invalid_data(data: &[f64]) -> bool {
    data.is_empty() || data.iter().any(|x| !x.is_finite())
}

#[inline]
fn is_invalid_non_negative_data(data: &[f64]) -> bool {
    is_invalid_data(data) || data.iter().any(|x| *x < 0.0)
}

fn gaussian_log_likelihood(params: &[f64], data: &[f64]) -> f64 {
    if params.is_empty() || is_invalid_data(data) {
        return f64::NEG_INFINITY;
    }
    let mean = params[0];
    let std = if params.len() >= 2 { params[1] } else { 1.0 };
    if !mean.is_finite() || !std.is_finite() || std <= 0.0 {
        return f64::NEG_INFINITY;
    }
    data.iter()
        .map(|&x| gaussian_log_density_val(x, mean, std))
        .sum()
}

#[derive(Debug, Clone, Copy)]
enum ParamSupport {
    Unbounded,
    UnitInterval,
    Positive,
    Interval(f64, f64),
}

impl ParamSupport {
    fn for_model(model: &BayesianModel, idx: usize) -> Self {
        let lower_pos = matches!(
            (model.likelihood, idx),
            (LikelihoodFunction::Poisson, 0)
                | (LikelihoodFunction::Exponential, 0)
                | (LikelihoodFunction::Gaussian, 1)
        );
        let unit = matches!((model.likelihood, idx), (LikelihoodFunction::Binomial, 0));
        if unit {
            return Self::UnitInterval;
        }
        match model.prior {
            PriorDistribution::Beta => Self::UnitInterval,
            PriorDistribution::Gamma => Self::Positive,
            PriorDistribution::Uniform => {
                if let Some(p) = model.parameters.get(idx) {
                    let hw = p.prior_std.max(0.001);
                    let lo = if lower_pos {
                        (p.prior_mean - hw).max(1e-8)
                    } else {
                        p.prior_mean - hw
                    };
                    let hi = (p.prior_mean + hw).max(lo + 1e-6);
                    Self::Interval(lo, hi)
                } else if lower_pos {
                    Self::Positive
                } else {
                    Self::Unbounded
                }
            }
            PriorDistribution::Gaussian => {
                if lower_pos {
                    Self::Positive
                } else {
                    Self::Unbounded
                }
            }
        }
    }

    fn to_unconstrained(self, theta: f64) -> f64 {
        match self {
            Self::Unbounded => theta,
            Self::Positive => theta.max(1e-9).ln(),
            Self::UnitInterval => {
                let p = theta.clamp(1e-9, 1.0 - 1e-9);
                (p / (1.0 - p)).ln()
            }
            Self::Interval(lo, hi) => {
                let span = (hi - lo).max(1e-9);
                let u = ((theta - lo) / span).clamp(1e-9, 1.0 - 1e-9);
                (u / (1.0 - u)).ln()
            }
        }
    }

    fn unconstrained_to_theta_and_log_jac(self, phi: f64) -> (f64, f64) {
        match self {
            Self::Unbounded => (phi, 0.0),
            Self::Positive => {
                let clamped = phi.clamp(-40.0, 40.0);
                (clamped.exp(), clamped)
            }
            Self::UnitInterval => {
                let c = phi.clamp(-30.0, 30.0);
                let sig = 1.0 / (1.0 + (-c).exp());
                let p = sig.clamp(1e-12, 1.0 - 1e-12);
                (p, p.ln() + (1.0 - p).ln())
            }
            Self::Interval(lo, hi) => {
                let c = phi.clamp(-30.0, 30.0);
                let sig = (1.0 / (1.0 + (-c).exp())).clamp(1e-12, 1.0 - 1e-12);
                let span = (hi - lo).max(1e-9);
                let theta = lo + span * sig;
                let log_jac = span.ln() + sig.ln() + (1.0 - sig).ln();
                (theta, log_jac)
            }
        }
    }
}

fn binomial_log_likelihood(params: &[f64], data: &[f64]) -> f64 {
    if params.is_empty() || is_invalid_data(data) || data.iter().any(|x| *x < 0.0 || *x > 1.0) {
        return f64::NEG_INFINITY;
    }
    let p = params[0];
    if !p.is_finite() || p <= 0.0 || p >= 1.0 {
        return f64::NEG_INFINITY;
    }
    data.iter()
        .map(|&x| if x >= 0.5 { p.ln() } else { (1.0 - p).ln() })
        .sum()
}

fn poisson_log_likelihood(params: &[f64], data: &[f64]) -> f64 {
    if params.is_empty() || is_invalid_non_negative_data(data) {
        return f64::NEG_INFINITY;
    }
    let lambda = params[0];
    if !lambda.is_finite() || lambda <= 0.0 {
        return f64::NEG_INFINITY;
    }
    data.iter()
        .map(|&x| {
            let k = x.round();
            k * lambda.ln() - lambda - ln_gamma(k + 1.0)
        })
        .sum()
}

fn exponential_log_likelihood(params: &[f64], data: &[f64]) -> f64 {
    if params.is_empty() || is_invalid_non_negative_data(data) {
        return f64::NEG_INFINITY;
    }
    let rate = params[0];
    if !rate.is_finite() || rate <= 0.0 {
        return f64::NEG_INFINITY;
    }
    data.iter().map(|&x| rate.ln() - rate * x).sum()
}

impl BayesianValidator {
    #[must_use]
    /// new.
    pub const fn new(config: McmcConfig) -> Self {
        Self {
            mcmc_config: config,
        }
    }

    fn unconstrained_log_posterior(
        &self,
        phi: &[f64],
        data: &[f64],
        model: &BayesianModel,
    ) -> (Vec<f64>, f64) {
        let mut theta = Vec::with_capacity(phi.len());
        let mut log_jac = 0.0_f64;
        for (idx, &p) in phi.iter().enumerate() {
            let sup = ParamSupport::for_model(model, idx);
            let (t, lj) = sup.unconstrained_to_theta_and_log_jac(p);
            theta.push(t);
            log_jac += lj;
        }
        let lp = self.log_posterior(&theta, data, model);
        let total = if lp.is_finite() { lp + log_jac } else { lp };
        (theta, total)
    }

    // TAG: surface=simulation owner=research-team rule=SIM-001
    /// Approximate posterior using unconstrained multi-chain Metropolis-Hastings with
    /// exact Jacobian correction and Geyer IPS effective sample size.
    /// # Panics
    ///
    /// Panics if preconditions are not met.
    pub fn approximate_posterior(
        &self,
        model: &mut BayesianModel,
        data: &[f64],
    ) -> PosteriorApproximation {
        use rand::Rng;
        use rand::SeedableRng;

        let target_samples = self.mcmc_config.n_samples;
        let mut samples: Vec<Vec<f64>> = Vec::with_capacity(target_samples);
        let base_seed = self.mcmc_config.seed.unwrap_or(42);
        let thinning = self.mcmc_config.thinning.max(1);

        let supports: Vec<ParamSupport> = (0..model.parameters.len())
            .map(|i| ParamSupport::for_model(model, i))
            .collect();

        let init_theta: Vec<f64> = model
            .parameters
            .iter()
            .enumerate()
            .map(|(i, p)| Self::clamp_param_to_support(model, i, p.prior_mean))
            .collect();
        let init_phi: Vec<f64> = init_theta
            .iter()
            .zip(&supports)
            .map(|(&t, s)| s.to_unconstrained(t))
            .collect();

        let n_chains = if target_samples >= 4 { 2 } else { 1 };
        let mut total_iterations = 0usize;
        let mut accepted = 0usize;
        let mut per_chain_samples: Vec<Vec<Vec<f64>>> = vec![Vec::new(); n_chains];

        for (chain_idx, chain_buf) in per_chain_samples.iter_mut().enumerate().take(n_chains) {
            let chain_quota = if chain_idx == 0 {
                target_samples.div_ceil(n_chains)
            } else {
                target_samples - target_samples.div_ceil(n_chains)
            };
            let chain_seed = base_seed ^ (chain_idx as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
            let mut rng = rand::rngs::StdRng::seed_from_u64(chain_seed);
            let mut cur_phi = init_phi.clone();
            if chain_idx > 0 && self.mcmc_config.step_size > 0.0 {
                for p in &mut cur_phi {
                    *p += (rng.gen::<f64>() - 0.5) * 0.5 * self.mcmc_config.step_size;
                }
            }
            let (mut cur_theta, mut cur_lp) =
                self.unconstrained_log_posterior(&cur_phi, data, model);
            let chain_iters = self.mcmc_config.burn_in + chain_quota * thinning;
            total_iterations += chain_iters;

            let mut chain_collected = 0usize;
            for step in 0..chain_iters {
                let prop_phi: Vec<f64> = cur_phi
                    .iter()
                    .map(|&p| p + (rng.gen::<f64>() - 0.5) * 2.0 * self.mcmc_config.step_size)
                    .collect();
                let (prop_theta, prop_lp) =
                    self.unconstrained_log_posterior(&prop_phi, data, model);
                let log_diff = prop_lp - cur_lp;
                let acceptance_prob = if !prop_lp.is_finite() {
                    0.0
                } else if !cur_lp.is_finite() || log_diff >= 0.0 {
                    1.0
                } else {
                    log_diff.exp()
                };
                if rng.gen::<f64>() < acceptance_prob {
                    cur_phi = prop_phi;
                    cur_theta = prop_theta;
                    cur_lp = prop_lp;
                    accepted += 1;
                }
                if step >= self.mcmc_config.burn_in
                    && (step - self.mcmc_config.burn_in) % thinning == 0
                    && chain_collected < chain_quota
                    && samples.len() < target_samples
                {
                    chain_buf.push(cur_theta.clone());
                    samples.push(cur_theta.clone());
                    chain_collected += 1;
                }
            }
        }

        if samples.is_empty() {
            samples.push(init_theta);
        }

        let acceptance_rate = if total_iterations > 0 {
            accepted as f64 / total_iterations as f64
        } else {
            0.0
        };

        let mut min_ess = samples.len() as f64;
        let mut max_split_r_hat = 1.0_f64;
        for (i, param) in model.parameters.iter_mut().enumerate() {
            let param_samples: Vec<f64> = samples.iter().map(|s| s[i]).collect();
            let k = param_samples.len();
            let mean = param_samples.iter().sum::<f64>() / k.max(1) as f64;
            param.posterior_mean = Some(mean);

            let variance = if k > 1 {
                param_samples
                    .iter()
                    .map(|&s| (s - mean).powi(2))
                    .sum::<f64>()
                    / (k - 1) as f64
            } else {
                0.0
            };
            param.posterior_std = Some(variance.sqrt());

            // Vehtari et al. (2021) multi-chain split-Rhat and pooled Geyer IPS effective sample size
            let chains_i: Vec<Vec<f64>> = per_chain_samples
                .iter()
                .filter(|c| !c.is_empty())
                .map(|c| c.iter().map(|s| s[i]).collect())
                .collect();
            let (r_hat, param_ess) = if chains_i.len() >= 2 && chains_i.iter().all(|c| c.len() >= 4)
            {
                split_r_hat_and_ess(&chains_i)
            } else {
                (1.0, geyer_ips_ess(&param_samples, mean, variance))
            };
            if r_hat > max_split_r_hat {
                max_split_r_hat = r_hat;
            }
            if param_ess < min_ess {
                min_ess = param_ess;
            }
        }

        PosteriorApproximation {
            samples,
            acceptance_rate,
            effective_sample_size: min_ess.max(1.0),
            max_split_r_hat,
        }
    }

    // TAG: surface=simulation owner=research-team rule=SIM-001
    /// Log posterior (log likelihood + log prior)
    fn log_posterior(&self, params: &[f64], data: &[f64], model: &BayesianModel) -> f64 {
        let log_likelihood = self.log_likelihood(params, data, model);
        let log_prior: f64 = model
            .parameters
            .iter()
            .enumerate()
            .zip(params.iter())
            .map(|((idx, p), &v)| match model.prior {
                PriorDistribution::Gaussian => {
                    let prior_sd = p.prior_std.max(SCALE_SAFE_POS_FLOOR);
                    let raw = self.gaussian_log_density(v, p.prior_mean, prior_sd);
                    if matches!(ParamSupport::for_model(model, idx), ParamSupport::Positive) {
                        if v <= 0.0 {
                            return f64::NEG_INFINITY;
                        }
                        let norm = standard_normal_cdf_f64(p.prior_mean / prior_sd)
                            .max(SCALE_SAFE_POS_FLOOR)
                            .ln();
                        raw - norm
                    } else {
                        raw
                    }
                }
                PriorDistribution::Uniform => {
                    let half_width = p.prior_std.max(SCALE_SAFE_POS_FLOOR);
                    if (v - p.prior_mean).abs() <= half_width {
                        -(2.0 * half_width).ln()
                    } else {
                        f64::NEG_INFINITY
                    }
                }
                PriorDistribution::Beta => {
                    let (a, b) = beta_moments_to_params(p.prior_mean, p.prior_std);
                    if v > 0.0 && v < 1.0 {
                        let norm = ln_gamma(a + b) - ln_gamma(a) - ln_gamma(b);
                        norm + (a - 1.0) * v.ln() + (b - 1.0) * (1.0 - v).ln()
                    } else {
                        f64::NEG_INFINITY
                    }
                }
                PriorDistribution::Gamma => {
                    let (shape, rate) = gamma_moments_to_params(p.prior_mean, p.prior_std);
                    if v > 0.0 {
                        shape * rate.ln() - ln_gamma(shape) + (shape - 1.0) * v.ln() - rate * v
                    } else {
                        f64::NEG_INFINITY
                    }
                }
            })
            .sum();

        log_likelihood + log_prior
    }

    /// Log likelihood
    fn log_likelihood(&self, params: &[f64], data: &[f64], model: &BayesianModel) -> f64 {
        match model.likelihood {
            LikelihoodFunction::Gaussian => gaussian_log_likelihood(params, data),
            LikelihoodFunction::Binomial => binomial_log_likelihood(params, data),
            LikelihoodFunction::Poisson => poisson_log_likelihood(params, data),
            LikelihoodFunction::Exponential => exponential_log_likelihood(params, data),
        }
    }

    fn gaussian_log_density(&self, x: f64, mean: f64, std: f64) -> f64 {
        gaussian_log_density_val(x, mean, std)
    }

    // TAG: surface=simulation owner=research-team rule=SIM-001
    /// Calculate Bayes factor `p(y | M1) / p(y | M2)` via Laplace marginal likelihoods
    /// (falling back to BIC difference only when marginal likelihood is non-finite).
    #[must_use]
    pub fn bayes_factor(
        &self,
        model1: &BayesianModel,
        model2: &BayesianModel,
        data: &[f64],
    ) -> f64 {
        let ev1 = self.model_evidence(model1, data);
        let ev2 = self.model_evidence(model2, data);
        if ev1.is_finite() && ev2.is_finite() {
            return (ev1 - ev2).clamp(-700.0, 700.0).exp();
        }
        let bic1 = self.bic(model1, data);
        let bic2 = self.bic(model2, data);

        if !bic1.is_finite() || !bic2.is_finite() {
            if bic1 == f64::INFINITY && bic2.is_finite() {
                return 0.0;
            }
            if bic1.is_finite() && bic2 == f64::INFINITY {
                return f64::MAX;
            }
            return 1.0;
        }

        let delta = (-0.5 * (bic1 - bic2)).clamp(-700.0, 700.0);
        delta.exp()
    }

    /// Bayesian Information Criterion
    fn bic(&self, model: &BayesianModel, data: &[f64]) -> f64 {
        if is_invalid_data(data) {
            return f64::INFINITY;
        }
        let k = model.parameters.len() as f64;
        let n = data.len() as f64;
        let (sample_mean, sample_var) = match model.likelihood {
            LikelihoodFunction::Binomial => {
                let p_mle = data.iter().filter(|&&x| x >= 0.5).count() as f64 / n;
                (p_mle, p_mle * (1.0 - p_mle))
            }
            LikelihoodFunction::Poisson => {
                let lambda_mle = data.iter().map(|&x| x.max(0.0).round()).sum::<f64>() / n;
                (lambda_mle, lambda_mle)
            }
            _ => {
                let mean = data.iter().sum::<f64>() / n;
                let var = data.iter().map(|&x| (x - mean).powi(2)).sum::<f64>() / n;
                (mean, var)
            }
        };

        let mut mle_params: Vec<f64> = model
            .parameters
            .iter()
            .enumerate()
            .map(|(idx, p)| {
                resolve_param_mle(
                    model.likelihood,
                    idx,
                    None,
                    sample_mean,
                    sample_var,
                    p.prior_mean,
                )
            })
            .collect();

        if mle_params.is_empty() {
            mle_params = model.parameters.iter().map(|p| p.prior_mean).collect();
        }

        let log_lik = self.log_likelihood(&mle_params, data, model);

        -2.0 * log_lik + k * n.ln()
    }

    fn cholesky_log_det(mat: &[Vec<f64>]) -> Option<f64> {
        let k = mat.len();
        let mut l = vec![vec![0.0_f64; k]; k];
        let mut log_det = 0.0_f64;
        for i in 0..k {
            for j in 0..=i {
                let sum = mat[i][j]
                    - l[i][..j]
                        .iter()
                        .zip(&l[j][..j])
                        .map(|(a, b)| a * b)
                        .sum::<f64>();
                if i == j {
                    if !sum.is_finite() || sum <= 1e-12 {
                        return None;
                    }
                    let diag = sum.sqrt();
                    l[i][j] = diag;
                    log_det += 2.0 * diag.ln();
                } else {
                    l[i][j] = sum / l[j][j];
                }
            }
        }
        Some(log_det)
    }

    // TAG: surface=simulation owner=research-team rule=SIM-001
    /// Model evidence (marginal likelihood) - Tierney & Kadane (1986) Laplace approximation
    /// at the unconstrained MAP `φ* = T(θ*)` with exact Jacobian correction.
    #[must_use]
    pub fn model_evidence(&self, model: &BayesianModel, data: &[f64]) -> f64 {
        let Some((mode_phi, log_det_inv_hess)) = self.find_map_and_log_det_inv_hessian(model, data)
        else {
            return f64::NEG_INFINITY;
        };
        let (_, log_post_at_mode) = self.unconstrained_log_posterior(&mode_phi, data, model);
        if !log_post_at_mode.is_finite() {
            return f64::NEG_INFINITY;
        }
        let k = model.parameters.len() as f64;
        log_post_at_mode + 0.5 * k * (2.0 * std::f64::consts::PI).ln() + 0.5 * log_det_inv_hess
    }

    fn clamp_param_to_support(model: &BayesianModel, idx: usize, val: f64) -> f64 {
        let clamped_prior = match model.prior {
            PriorDistribution::Beta => val.clamp(1e-12, 1.0 - 1e-12),
            PriorDistribution::Gamma => val.max(SCALE_SAFE_POS_FLOOR),
            PriorDistribution::Uniform => {
                if let Some(p) = model.parameters.get(idx) {
                    let hw = p.prior_std.max(SCALE_SAFE_POS_FLOOR) * (1.0 - 1e-6);
                    val.clamp(p.prior_mean - hw, p.prior_mean + hw)
                } else {
                    val
                }
            }
            PriorDistribution::Gaussian => val,
        };
        match (model.likelihood, idx) {
            (LikelihoodFunction::Binomial, 0) => clamped_prior.clamp(1e-12, 1.0 - 1e-12),
            (LikelihoodFunction::Poisson, 0)
            | (LikelihoodFunction::Exponential, 0)
            | (LikelihoodFunction::Gaussian, 1) => clamped_prior.max(SCALE_SAFE_POS_FLOOR),
            _ => clamped_prior,
        }
    }

    fn map_initial_theta(&self, model: &BayesianModel, data: &[f64]) -> Option<Vec<f64>> {
        let n = data.len() as f64;
        let sample_mean = data.iter().sum::<f64>() / n;
        let sample_var = (data.iter().map(|&x| (x - sample_mean).powi(2)).sum::<f64>() / n)
            .max(SCALE_SAFE_POS_FLOOR);
        let mut theta: Vec<f64> = model
            .parameters
            .iter()
            .enumerate()
            .map(|(idx, p)| {
                let init = p
                    .posterior_mean
                    .unwrap_or_else(|| match (model.likelihood, idx) {
                        (LikelihoodFunction::Gaussian, 0) => sample_mean,
                        (LikelihoodFunction::Gaussian, 1) => sample_var.sqrt(),
                        (LikelihoodFunction::Binomial, 0) => {
                            data.iter().filter(|&&x| x >= 0.5).count() as f64 / n
                        }
                        (LikelihoodFunction::Poisson, 0) => sample_mean,
                        (LikelihoodFunction::Exponential, 0) => {
                            1.0 / sample_mean.max(SCALE_SAFE_POS_FLOOR)
                        }
                        _ => p.prior_mean,
                    });
                Self::clamp_param_to_support(model, idx, init)
            })
            .collect();
        if !self.log_posterior(&theta, data, model).is_finite() {
            theta = model
                .parameters
                .iter()
                .enumerate()
                .map(|(idx, p)| Self::clamp_param_to_support(model, idx, p.prior_mean))
                .collect();
            if !self.log_posterior(&theta, data, model).is_finite() {
                return None;
            }
        }
        Some(theta)
    }

    fn find_map_and_log_det_inv_hessian(
        &self,
        model: &BayesianModel,
        data: &[f64],
    ) -> Option<(Vec<f64>, f64)> {
        let k = model.parameters.len();
        if k == 0 || is_invalid_data(data) {
            return None;
        }
        let init_theta = self.map_initial_theta(model, data)?;
        let mut phi: Vec<f64> = init_theta
            .iter()
            .enumerate()
            .map(|(i, &t)| ParamSupport::for_model(model, i).to_unconstrained(t))
            .collect();
        let (_, mut cur_lp) = self.unconstrained_log_posterior(&phi, data, model);
        if !cur_lp.is_finite() {
            return None;
        }
        for _ in 0..60 {
            let mut max_step = 0.0_f64;
            for i in 0..k {
                let h = 1e-4 * phi[i].abs().max(1.0);
                let mut p_plus = phi.clone();
                let mut p_minus = phi.clone();
                p_plus[i] += h;
                p_minus[i] -= h;
                let (_, lp_p) = self.unconstrained_log_posterior(&p_plus, data, model);
                let (_, lp_m) = self.unconstrained_log_posterior(&p_minus, data, model);
                if !lp_p.is_finite() || !lp_m.is_finite() {
                    continue;
                }
                let grad = (lp_p - lp_m) / (2.0 * h);
                let d2 = (lp_p - 2.0 * cur_lp + lp_m) / (h * h);
                let raw_step = if d2 < -1e-9 {
                    (-grad / d2).clamp(-5.0, 5.0)
                } else {
                    0.05 * grad.signum()
                };
                let mut alpha = 1.0;
                for _ in 0..14 {
                    let mut cand = phi.clone();
                    cand[i] += alpha * raw_step;
                    let (_, cand_lp) = self.unconstrained_log_posterior(&cand, data, model);
                    if cand_lp.is_finite() && cand_lp > cur_lp {
                        max_step = max_step.max((cand[i] - phi[i]).abs());
                        phi = cand;
                        cur_lp = cand_lp;
                        break;
                    }
                    alpha *= 0.5;
                }
            }
            if max_step < 1e-9 {
                break;
            }
        }
        let log_det_inv = self.observed_inv_hessian_log_det(model, data, &phi, cur_lp)?;
        Some((phi, log_det_inv))
    }

    fn observed_inv_hessian_log_det(
        &self,
        model: &BayesianModel,
        data: &[f64],
        phi: &[f64],
        cur_lp: f64,
    ) -> Option<f64> {
        let k = phi.len();
        let mut neg_hess = vec![vec![0.0_f64; k]; k];
        let steps: Vec<f64> = (0..k).map(|i| 1e-4 * phi[i].abs().max(1.0)).collect();
        for i in 0..k {
            let h = steps[i];
            let (mut tp, mut tm) = (phi.to_vec(), phi.to_vec());
            tp[i] += h;
            tm[i] -= h;
            let (_, f_p) = self.unconstrained_log_posterior(&tp, data, model);
            let (_, f_m) = self.unconstrained_log_posterior(&tm, data, model);
            if !f_p.is_finite() || !f_m.is_finite() {
                return None;
            }
            let d2 = -(f_p - 2.0 * cur_lp + f_m) / (h * h);
            neg_hess[i][i] = d2;
            for j in (i + 1)..k {
                let hj = steps[j];
                let (mut tpp, mut tpm, mut tmp, mut tmm) =
                    (phi.to_vec(), phi.to_vec(), phi.to_vec(), phi.to_vec());
                tpp[i] += h;
                tpp[j] += hj;
                tpm[i] += h;
                tpm[j] -= hj;
                tmp[i] -= h;
                tmp[j] += hj;
                tmm[i] -= h;
                tmm[j] -= hj;
                let (_, lp_pp) = self.unconstrained_log_posterior(&tpp, data, model);
                let (_, lp_pm) = self.unconstrained_log_posterior(&tpm, data, model);
                let (_, lp_mp) = self.unconstrained_log_posterior(&tmp, data, model);
                let (_, lp_mm) = self.unconstrained_log_posterior(&tmm, data, model);
                if !lp_pp.is_finite()
                    || !lp_pm.is_finite()
                    || !lp_mp.is_finite()
                    || !lp_mm.is_finite()
                {
                    return None;
                }
                let mixed = -(lp_pp - lp_pm - lp_mp + lp_mm) / (4.0 * h * hj);
                neg_hess[i][j] = mixed;
                neg_hess[j][i] = mixed;
            }
        }
        if let Some(log_det_a) = Self::cholesky_log_det(&neg_hess) {
            return Some(-log_det_a);
        }
        // Minimal Tikhonov jitter on the full symmetric Hessian (preserving off-diagonals)
        for jitter in [1e-6, 1e-4, 1e-2] {
            let mut reg = neg_hess.clone();
            for (i, row) in reg.iter_mut().enumerate() {
                row[i] += jitter;
            }
            if let Some(log_det_a) = Self::cholesky_log_det(&reg) {
                return Some(-log_det_a);
            }
        }
        None
    }

    // TAG: surface=simulation owner=research-team rule=SIM-001
    /// Posterior predictive check
    #[must_use]
    pub fn posterior_predictive_check(
        &self,
        model: &BayesianModel,
        observed_data: &[f64],
        n_replicates: usize,
    ) -> PpcResult {
        let clean_observed: Vec<f64> = observed_data
            .iter()
            .copied()
            .filter(|v| v.is_finite())
            .collect();

        if clean_observed.len() < 2 || n_replicates == 0 {
            let stat = self.test_statistic(observed_data);
            return PpcResult {
                observed_statistic: stat,
                replicated_mean: stat,
                p_value: 0.5,
                model_fit: "insufficient_data".to_string(),
            };
        }

        let mut test_statistics: Vec<f64> = Vec::with_capacity(n_replicates);
        use rand::SeedableRng;
        let mut rng = match self.mcmc_config.seed {
            Some(s) => rand::rngs::StdRng::seed_from_u64(s),
            None => rand::rngs::StdRng::from_entropy(),
        };

        for _ in 0..n_replicates {
            // Draw parameter vector theta^(m) ~ p(theta | y) integrating over parameter uncertainty (Gelman et al. 1996)
            let rep_params: Vec<f64> = model
                .parameters
                .iter()
                .enumerate()
                .map(|(idx, p)| {
                    let mean = p.posterior_mean.unwrap_or(p.prior_mean);
                    let std = p.posterior_std.unwrap_or(0.0).max(0.0);
                    let sampled = if std > 1e-6 {
                        use rand::Rng;
                        let u1: f64 = rng.gen_range(1e-7..1.0);
                        let u2: f64 = rng.gen_range(0.0..std::f64::consts::TAU);
                        let z = (-2.0 * u1.ln()).sqrt() * u2.cos();
                        mean + std * z
                    } else {
                        mean
                    };
                    match (model.likelihood, idx) {
                        (LikelihoodFunction::Binomial, 0) => sampled.clamp(1e-5, 1.0 - 1e-5),
                        (LikelihoodFunction::Poisson, 0) => sampled.max(1e-5),
                        (LikelihoodFunction::Exponential, 0) => sampled.max(1e-5),
                        (LikelihoodFunction::Gaussian, 1) => sampled.max(1e-5),
                        _ => sampled,
                    }
                })
                .collect();

            let replicated = self.simulate_data(&rep_params, clean_observed.len(), model, &mut rng);
            test_statistics.push(self.test_statistic_for_model(&replicated, model.likelihood));
        }

        let observed_stat = self.test_statistic_for_model(&clean_observed, model.likelihood);

        // Posterior predictive p-value with finite-sample Phipson-Smyth (2010) pseudocount
        let count_extreme = test_statistics
            .iter()
            .filter(|&&s| s >= observed_stat)
            .count();

        let n_rep = n_replicates.max(1);
        let p_value = (count_extreme as f64 + 1.0) / (n_rep as f64 + 1.0);

        PpcResult {
            observed_statistic: observed_stat,
            replicated_mean: test_statistics.iter().sum::<f64>() / n_rep as f64,
            p_value,
            model_fit: if p_value > 0.05 && p_value < 0.95 {
                "good"
            } else {
                "poor"
            }
            .to_string(),
        }
    }

    fn simulate_data<R: rand::Rng>(
        &self,
        params: &[f64],
        n: usize,
        model: &BayesianModel,
        rng: &mut R,
    ) -> Vec<f64> {
        match model.likelihood {
            LikelihoodFunction::Gaussian => {
                let mean = params.first().copied().unwrap_or(0.0);
                let std = params.get(1).copied().unwrap_or(1.0).max(1e-4);

                // TAG: surface=simulation owner=research-team rule=SIM-001
                (0..n)
                    .map(|_| self.gaussian_sample(mean, std, rng))
                    .collect()
            }
            LikelihoodFunction::Binomial => {
                let p = params.first().copied().unwrap_or(0.5).clamp(0.0, 1.0);
                (0..n)
                    .map(|_| if rng.gen::<f64>() < p { 1.0 } else { 0.0 })
                    .collect()
            }
            LikelihoodFunction::Poisson => {
                let lambda = params.first().copied().unwrap_or(1.0).max(1e-4);
                if lambda > 60.0 {
                    // Gaussian approximation with Box-Muller and continuity correction for large lambda avoiding exp underflow
                    let std = lambda.sqrt();
                    (0..n)
                        .map(|_| {
                            let u1: f64 = rng.gen_range(1e-15..1.0);
                            let u2: f64 = rng.gen_range(0.0..std::f64::consts::TAU);
                            let z = (-2.0 * u1.ln()).sqrt() * u2.cos();
                            (lambda + std * z + 0.5).floor().max(0.0)
                        })
                        .collect()
                } else {
                    let l = (-lambda).exp();
                    (0..n)
                        .map(|_| {
                            let mut k = 0.0;
                            let mut p = 1.0;
                            loop {
                                k += 1.0;
                                p *= rng.gen::<f64>().clamp(1e-15, 1.0);
                                if p <= l {
                                    break;
                                }
                            }
                            (k - 1.0_f64).max(0.0)
                        })
                        .collect()
                }
            }
            LikelihoodFunction::Exponential => {
                let rate = params.first().copied().unwrap_or(1.0).max(1e-4);
                (0..n)
                    .map(|_| {
                        let u = rng.gen::<f64>().clamp(1e-15, 1.0 - 1e-15);
                        -u.ln() / rate
                    })
                    .collect()
            }
        }
    }

    fn gaussian_sample<R: rand::Rng>(&self, mean: f64, std: f64, rng: &mut R) -> f64 {
        let u1 = rng.gen::<f64>().clamp(1e-15, 1.0 - 1e-15);
        let u2 = rng.gen::<f64>().clamp(1e-15, 1.0 - 1e-15);
        let z0 = (-2.0 * u1.ln()).sqrt() * (2.0 * std::f64::consts::PI * u2).cos();
        mean + std * z0
    }

    fn test_statistic(&self, data: &[f64]) -> f64 {
        let clean: Vec<f64> = data.iter().copied().filter(|v| v.is_finite()).collect();
        if clean.len() < 2 {
            return 0.0;
        }
        let mean = clean.iter().sum::<f64>() / clean.len() as f64;
        clean.iter().map(|&x| (x - mean).powi(2)).sum::<f64>() / (clean.len() - 1) as f64
    }

    fn test_statistic_for_model(&self, data: &[f64], likelihood: LikelihoodFunction) -> f64 {
        let clean: Vec<f64> = data.iter().copied().filter(|v| v.is_finite()).collect();
        if clean.len() < 2 {
            return 0.0;
        }
        let mean = clean.iter().sum::<f64>() / clean.len() as f64;
        let var = clean.iter().map(|&x| (x - mean).powi(2)).sum::<f64>() / (clean.len() - 1) as f64;
        match likelihood {
            LikelihoodFunction::Gaussian => var,
            LikelihoodFunction::Binomial => mean,
            LikelihoodFunction::Poisson => var / mean.max(1e-9),
            LikelihoodFunction::Exponential => var / (mean * mean).max(1e-9),
        }
    }

    // TAG: surface=simulation owner=research-team rule=SIM-001
    /// Credible interval
    #[must_use]
    pub fn credible_interval(samples: &[f64], level: f64) -> (f64, f64) {
        if samples.is_empty() {
            return (0.0, 0.0);
        }
        let clean: Vec<f64> = samples.iter().copied().filter(|v| v.is_finite()).collect();
        if clean.is_empty() {
            return (0.0, 0.0);
        }
        let eff_level = level.clamp(0.01, 0.9999);
        let alpha = 1.0 - eff_level;
        let n = clean.len();
        let lower_idx = ((n as f64 * alpha / 2.0).floor() as usize).min(n - 1);
        let upper_idx = ((n as f64 * (1.0 - alpha / 2.0)).ceil() as usize).min(n - 1);

        let mut sorted = clean;
        sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));

        (sorted[lower_idx], sorted[upper_idx.max(lower_idx)])
    }

    /// Model comparison summary
    #[must_use]
    pub fn compare_models(&self, models: &[BayesianModel], data: &[f64]) -> ModelComparison {
        let mut results: Vec<ModelFit> = models
            .iter()
            .map(|m| ModelFit {
                model_name: m.name.clone(),
                bic: self.bic(m, data),
                evidence: self.model_evidence(m, data),
                n_parameters: m.parameters.len(),
            })
            .collect();

        results.sort_by(|a, b| match (a.bic.is_nan(), b.bic.is_nan()) {
            (true, true) => std::cmp::Ordering::Equal,
            (true, false) => std::cmp::Ordering::Greater,
            (false, true) => std::cmp::Ordering::Less,
            (false, false) => a
                .bic
                .partial_cmp(&b.bic)
                .unwrap_or(std::cmp::Ordering::Equal),
        });

        let best_model = results
            .first()
            .map(|r| r.model_name.clone())
            .unwrap_or_default();

        ModelComparison {
            fits: results,
            best_model,
        }
    }
}

// TAG: surface=simulation owner=research-team rule=SIM-001
impl Default for BayesianValidator {
    fn default() -> Self {
        Self::new(McmcConfig::default())
    }
}

/// Posterior approximation result
#[derive(Debug, Clone)]
pub struct PosteriorApproximation {
    /// samples.
    pub samples: Vec<Vec<f64>>,
    /// acceptance rate.
    pub acceptance_rate: f64,
    /// effective sample size.
    pub effective_sample_size: f64,
    /// Maximum split-Rhat across posterior parameters (Vehtari et al. 2021; <= 1.05 indicates mixing).
    pub max_split_r_hat: f64,
}

/// Posterior predictive check result
#[derive(Debug, Clone)]
pub struct PpcResult {
    /// observed statistic.
    pub observed_statistic: f64,
    /// replicated mean.
    pub replicated_mean: f64,
    /// p value.
    pub p_value: f64,
    /// model fit.
    pub model_fit: String,
}

// TAG: surface=simulation owner=research-team rule=SIM-001
/// Model fit metrics
#[derive(Debug, Clone)]
pub struct ModelFit {
    /// model name.
    pub model_name: String,
    /// bic.
    pub bic: f64,
    /// evidence.
    pub evidence: f64,
    /// n parameters.
    pub n_parameters: usize,
}

/// Model comparison
#[derive(Debug, Clone)]
pub struct ModelComparison {
    /// fits.
    pub fits: Vec<ModelFit>,
    /// best model.
    pub best_model: String,
}

#[cfg(test)]
#[path = "bayesian_tests.rs"]
mod tests;
