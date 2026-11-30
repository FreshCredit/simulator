//! Empirical Wet-Lab Econometric Calibration Engine (N=1, T=30 to N=30)
//! Grounded in GTT-EMPIRICAL-PROGRAM, DOCAS §5.30, and Time-Series Econometrics.
//!
//! Provides:
//! 1. Bivariate Granger Causality F-test between financial ledger events and wearable physiology.
//! 2. Stationary Block Bootstrap (Politis & Romano 1994) for autocorrelated dense time-series.
//! 3. Kalman State-Space Filter estimating personal empirical trust/stress sensitivity parameter λ_t.
//! 4. In-silico Calibration Profile generator bridging real-world physiology into multi-agent simulation.

mod bootstrap;
mod fdr;
mod math;
mod ols;
mod profile;
#[cfg(test)]
mod tests;

pub use bootstrap::{stationary_block_bootstrap, LatentSensitivityKalmanFilter};
pub use fdr::{
    benjamini_yekutieli_fdr, benjamini_yekutieli_q_values, romano_wolf_stepdown_centered,
    romano_wolf_stepdown_fwer, wing_kristofferson_decomposition, WingKristoffersonResult,
};
pub use math::{f_distribution_p_value, ln_gamma, regularized_incomplete_beta};
pub use ols::{test_granger_causality, GrangerCausalityResult};
pub use profile::{CalibrationObservations, PersonalCalibrationProfile};
