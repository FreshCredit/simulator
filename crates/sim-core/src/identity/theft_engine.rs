// TAG: surface=simulation owner=research-team rule=SIM-001
//! Identity theft mechanics, opportunistic theft, and breach propagation

use super::*;
use rand::Rng;

fn apply_theft_docas_impact(
    docas: &mut crate::docas::DocasState,
    cortisol_delta: f32,
    adrenaline_delta: f32,
    oxytocin_loss: f32,
    serotonin_loss: f32,
) {
    docas.levels[1] = (docas.levels[1] - oxytocin_loss).clamp(0.0, 1.0);
    docas.levels[2] = (docas.levels[2] + cortisol_delta).clamp(0.0, 1.0);
    docas.levels[3] = (docas.levels[3] + adrenaline_delta).clamp(0.0, 1.0);
    docas.levels[4] = (docas.levels[4] - serotonin_loss).clamp(0.0, 1.0);
}

fn compute_victim_security(victim: &crate::agent::Agent, protocol_enabled: bool) -> f32 {
    let Some(ref identity) = victim.identity else {
        return 0.0;
    };
    let verification_bonus = if protocol_enabled {
        identity.verification_rate() * 0.5
    } else {
        0.0
    };
    let anchored_bonus = if identity.anchored_claims.is_empty() {
        0.0
    } else {
        0.2
    };
    let reputation_factor = victim.reputation_score * 0.3;
    verification_bonus + anchored_bonus + reputation_factor
}

fn classify_theft_failure(
    victim: &crate::agent::Agent,
    protocol_enabled: bool,
    roll: f32,
    success_probability: f32,
) -> TheftFailureReason {
    if protocol_enabled && roll > success_probability * 2.0 {
        let has_anchored = victim
            .identity
            .as_ref()
            .is_some_and(|i| !i.anchored_claims.is_empty());
        if has_anchored {
            TheftFailureReason::AnchoredProtection
        } else {
            TheftFailureReason::ProtocolVerification
        }
    } else if victim.reputation_score > 0.7 {
        TheftFailureReason::StrongSecurity
    } else {
        TheftFailureReason::RandomFailure
    }
}

fn apply_theft_success(
    thief: &mut crate::agent::Agent,
    victim: &mut crate::agent::Agent,
    current_tick: Tick,
    global_stats: &mut IdentityTheftStats,
) -> TheftResult {
    let Some(ref mut identity) = victim.identity else {
        global_stats.record_failure(&TheftFailureReason::RandomFailure);
        return TheftResult::Failed {
            reason: TheftFailureReason::RandomFailure,
            thief_penalty: 0.0,
        };
    };
    identity.mark_stolen(current_tick);

    let stolen_claims: Vec<ClaimType> = identity
        .claims
        .iter()
        .filter(|c| c.value > 0.5)
        .map(|c| c.claim_type)
        .collect();

    let reputation_damage = 0.3 * (1.0 - victim.reputation_score * 0.5);
    victim.reputation_score = (victim.reputation_score - reputation_damage).max(0.0);
    apply_theft_docas_impact(&mut victim.docas, 0.3, 0.2, 0.2, 0.0);

    global_stats.record_success(
        TheftMethod::SocialEngineering,
        identity.recovery_duration as f32,
    );
    global_stats.total_reputation_damage += reputation_damage;
    thief.energy += 0.1 * 100.0;
    victim.is_identity_theft_victim = true;

    TheftResult::Success {
        stolen_claims,
        reputation_damage,
        method: TheftMethod::SocialEngineering,
    }
}

/// Attempt to execute identity theft between two agents
pub fn attempt_identity_theft(
    thief: &mut crate::agent::Agent,
    victim: &mut crate::agent::Agent,
    current_tick: Tick,
    protocol_enabled: bool,
    global_stats: &mut IdentityTheftStats,
    rng: &mut impl Rng,
) -> TheftResult {
    if let Some(identity) = &mut victim.identity {
        identity.theft_attempts += 1;
    }
    global_stats.attempts += 1;

    if victim.identity.as_ref().is_some_and(|i| i.is_compromised) {
        global_stats.record_failure(&TheftFailureReason::AlreadyCompromised);
        return TheftResult::Failed {
            reason: TheftFailureReason::AlreadyCompromised,
            thief_penalty: 0.0,
        };
    }

    let base_success_rate = 0.0075;
    let victim_security = compute_victim_security(victim, protocol_enabled);
    let thief_skill = thief.reputation_score * 0.1;
    let success_probability = (base_success_rate + thief_skill - victim_security).clamp(0.001, 0.5);

    let roll: f32 = rng.gen();
    if roll > success_probability {
        let failure_reason =
            classify_theft_failure(victim, protocol_enabled, roll, success_probability);
        let thief_penalty = 0.1;
        thief.reputation_score = (thief.reputation_score - thief_penalty).max(0.0);
        global_stats.record_failure(&failure_reason);
        return TheftResult::Failed {
            reason: failure_reason,
            thief_penalty,
        };
    }

    apply_theft_success(thief, victim, current_tick, global_stats)
}

// TAG: surface=simulation owner=platform-team rule=GENERAL-001
/// Process identity theft for entire population - HYBRID MODEL
///
/// Implements three mechanisms:
/// - 20% Network breach propagation (through engagement network)
/// - 60% Opportunistic theft (risk-weighted selection)
/// - 20% Mega-breach residual (large-scale events)
///
/// Per BJS 2016: 10% annual victimization with risk clustering
pub fn process_identity_theft_population(
    agents: &mut [crate::agent::Agent],
    current_tick: Tick,
    protocol_enabled: bool,
    global_stats: &mut IdentityTheftStats,
    rng: &mut impl Rng,
) {
    // Update recovery progress for all agents
    for agent in agents.iter_mut() {
        if let Some(ref mut identity) = agent.identity {
            identity.update_recovery(current_tick);

            // Clear victim status if recovered
            if !identity.is_compromised && agent.is_identity_theft_victim {
                agent.is_identity_theft_victim = false;
            }
        }
        // TAG: surface=simulation owner=platform-team rule=GENERAL-001

        // Update risk profiles based on agent state
        update_risk_profile(agent, current_tick);
    }

    // === HYBRID MODEL: Three theft mechanisms ===

    // 1. NETWORK BREACH PROPAGATION (20% of thefts)
    // Propagation probability: p = 0.08 per edge
    process_network_breach_propagation(agents, current_tick, protocol_enabled, global_stats, rng);

    // 2. OPPORTUNISTIC THEFT (60% of thefts)
    // Risk-weighted victim selection (not random)
    process_opportunistic_theft(agents, current_tick, protocol_enabled, global_stats, rng);

    // 3. MEGA-BREACH RESIDUAL (20% of thefts)
    // Large-scale centralized events
    process_mega_breach(agents, current_tick, protocol_enabled, global_stats, rng);

    // Update current theft rate
    let affected_agents = agents.iter().filter(|a| a.is_identity_theft_victim).count();
    global_stats.update_current_rate(affected_agents, agents.len());
    global_stats.protocol_protection_rate = global_stats.compute_protection_effectiveness();
}

/// Update risk profile based on agent demographics and state
fn update_risk_profile(agent: &mut crate::agent::Agent, _current_tick: Tick) {
    // Income proxy: Based on energy/wealth (higher = more risk per BJS)
    let wealth_factor = agent.economics.wealth / 1000.0; // Normalize
    agent.risk_profile.income_proxy = wealth_factor.min(1.0);

    // TAG: surface=simulation owner=research-team rule=SIM-001
    // Age risk: Peak at middle age (35-64 equivalent in simulation)
    let age_normalized = (agent.age as f32 / 100.0).min(1.0); // 100 ticks = middle age
    agent.risk_profile.age_risk = if age_normalized > 0.3 && age_normalized < 0.7 {
        0.8 // Peak risk age
    } else {
        0.4 // Lower risk for young/old
    };

    // Network exposure: Based on engagement network size
    let network_size = agent.engagement_network.len() as f32;
    agent.risk_profile.network_exposure = (network_size / 20.0).min(1.0); // 20+ connections = max exposure

    // Protocol protection: Based on verification rate
    agent.risk_profile.protocol_protection = agent
        .identity
        .as_ref()
        .map_or(0.0, Identity::verification_rate);
}

fn collect_breach_cascade(
    agents: &[crate::agent::Agent],
    origin_idx: usize,
    rng: &mut impl Rng,
) -> Vec<(usize, u32)> {
    const PROPAGATION_PROB: f32 = 0.08;
    const MAX_CASCADE_DEPTH: u32 = 3;

    let mut affected: Vec<(usize, u32)> = vec![(origin_idx, 0)];
    let mut visited = std::collections::HashSet::new();
    visited.insert(origin_idx);

    let mut i = 0;
    while i < affected.len() {
        let (current_idx, depth) = affected[i];
        i += 1;
        if depth >= MAX_CASCADE_DEPTH {
            continue;
        }
        let Some(agent) = agents.get(current_idx) else {
            continue;
        };
        for &connected_id in &agent.engagement_network {
            if let Some(connected_idx) = agents.iter().position(|a| a.id == connected_id) {
                if !visited.contains(&connected_idx) && rng.gen::<f32>() < PROPAGATION_PROB {
                    visited.insert(connected_idx);
                    affected.push((connected_idx, depth + 1));
                }
            }
        }
    }
    affected
}

/// Process network breach propagation (20% of thefts)
/// Spreads through engagement network edges
fn process_network_breach_propagation(
    agents: &mut [crate::agent::Agent],
    _current_tick: Tick,
    _protocol_enabled: bool,
    global_stats: &mut IdentityTheftStats,
    rng: &mut impl Rng,
) {
    if agents.is_empty() {
        return;
    }
    let breach_initiation_rate = 0.032 * (agents.len() as f32 / 1000.0);
    if rng.gen::<f32>() >= breach_initiation_rate {
        return;
    }

    let origin_idx = rng.gen_range(0..agents.len());
    let affected = collect_breach_cascade(agents, origin_idx, rng);

    for (victim_idx, _depth) in affected {
        let Some(victim) = agents.get_mut(victim_idx) else {
            continue;
        };
        if !victim
            .identity
            .as_ref()
            .is_some_and(Identity::is_vulnerable)
        {
            continue;
        }
        let reputation_damage = 0.3 * (1.0 - victim.reputation_score * 0.5);
        victim.reputation_score = (victim.reputation_score - reputation_damage).max(-1.0);
        victim.risk_profile.record_victimization();
        global_stats.record_success(TheftMethod::AccountTakeover, 300.0);
        global_stats.total_reputation_damage += reputation_damage;
        apply_theft_docas_impact(&mut victim.docas, 0.3, 0.2, 0.2, 0.0);
    }
}

/// Process opportunistic theft (60% of thefts)
/// Risk-weighted victim selection (NOT random)
fn process_opportunistic_theft(
    agents: &mut [crate::agent::Agent],
    current_tick: Tick,
    protocol_enabled: bool,
    global_stats: &mut IdentityTheftStats,
    rng: &mut impl Rng,
) {
    // Theft attempt rate calibrated for 60% of total 10% annual rate
    let base_rate = 0.10; // 10% annual target
    let opportunistic_weight = 0.60; // 60% of thefts
    let ticks_per_year = 1000.0;
    let attempt_rate = (base_rate * opportunistic_weight) / ticks_per_year;

    // TAG: surface=simulation owner=research-team rule=SIM-001
    let num_attempts = (agents.len() as f32 * attempt_rate) as usize;
    if num_attempts == 0 {
        return;
    }

    // Build risk-weighted victim pool
    let mut victim_pool: Vec<(usize, f32)> = agents
        .iter()
        .enumerate()
        .filter(|(_, a)| a.identity.as_ref().is_some_and(Identity::is_vulnerable))
        .map(|(idx, a)| {
            let risk = a.risk_profile.compute_risk_score();
            (idx, risk)
        })
        .collect();

    if victim_pool.is_empty() {
        return;
    }

    // Sort by risk (highest first)
    victim_pool.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));

    // Select thieves (low reputation agents)
    let mut thief_indices: Vec<usize> = (0..agents.len()).collect();
    thief_indices.sort_by(|&i, &j| {
        let rep_i = agents[i].reputation_score;
        let rep_j = agents[j].reputation_score;
        rep_i
            .partial_cmp(&rep_j)
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    // Execute thefts
    for &thief_idx in thief_indices.iter().take(num_attempts) {
        // Select victim using risk-weighted probability
        let total_risk: f32 = victim_pool.iter().map(|(_, r)| r).sum();
        if total_risk <= 0.0 {
            break;
        }

        let mut selector = rng.gen::<f32>() * total_risk;
        let mut victim_idx = victim_pool[0].0;

        for (idx, risk) in &victim_pool {
            selector -= risk;
            if selector <= 0.0 {
                victim_idx = *idx;
                break;
            }
            // TAG: surface=simulation owner=platform-team rule=GENERAL-001
        }

        if victim_idx == thief_idx {
            continue; // Can't steal from self
        }

        // Execute theft
        let (thief, victim) = if thief_idx < victim_idx {
            let (left, right) = agents.split_at_mut(victim_idx);
            (&mut left[thief_idx], &mut right[0])
        } else {
            let (left, right) = agents.split_at_mut(thief_idx);
            (&mut right[0], &mut left[victim_idx])
        };

        attempt_identity_theft(
            thief,
            victim,
            current_tick,
            protocol_enabled,
            global_stats,
            rng,
        );
    }
}

/// Process mega-breach residual (20% of thefts)
/// Large-scale centralized events affecting multiple agents
fn process_mega_breach(
    agents: &mut [crate::agent::Agent],
    _current_tick: Tick,
    _protocol_enabled: bool,
    global_stats: &mut IdentityTheftStats,
    rng: &mut impl Rng,
) {
    // Mega-breach rate: 20% of total 10% annual rate
    let base_rate = 0.10;
    let mega_weight = 0.20;
    let ticks_per_year = 1000.0;
    // TAG: surface=simulation owner=research-team rule=SIM-001
    let breach_rate = (base_rate * mega_weight) / ticks_per_year;

    // Scale by population
    let effective_rate = breach_rate * (agents.len() as f32 / 1000.0);

    if rng.gen::<f32>() >= effective_rate {
        return; // No mega-breach this tick
    }

    // Mega-breach affects 10-30% of population (like Equifax: 147M/330M = ~45%)
    let affected_fraction = 0.10 + rng.gen::<f32>() * 0.20; // 10-30%
    let num_affected = (agents.len() as f32 * affected_fraction) as usize;

    // Select random victims
    let mut victim_indices: Vec<usize> = (0..agents.len()).collect();
    // Shuffle using Fisher-Yates
    for i in (1..victim_indices.len()).rev() {
        let j = rng.gen_range(0..=i);
        victim_indices.swap(i, j);
    }

    // Execute mega-breach thefts
    for &victim_idx in victim_indices.iter().take(num_affected) {
        let victim = &mut agents[victim_idx];

        // Check if vulnerable
        let vulnerable = victim
            .identity
            .as_ref()
            .is_some_and(Identity::is_vulnerable);

        if !vulnerable {
            continue;
        }

        // Apply mega-breach theft (more severe due to scale)
        if victim.identity.is_some() {
            let reputation_damage = 0.35; // Higher damage for mega-breach

            victim.reputation_score = (victim.reputation_score - reputation_damage).max(-1.0);
            // TAG: surface=simulation owner=platform-team rule=GENERAL-001
            victim.risk_profile.record_victimization();

            // Record in stats
            global_stats.record_success(TheftMethod::CredentialTheft, 400.0);
            global_stats.total_reputation_damage += reputation_damage;

            // Severe DOCAS impact (clamped to [0.0, 1.0])
            apply_theft_docas_impact(&mut victim.docas, 0.4, 0.3, 0.3, 0.2);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_apply_theft_docas_impact_clamps_within_unit_interval() {
        let mut docas = crate::docas::DocasState::new([0.9, 0.1, 0.95, 0.95, 0.05]);
        apply_theft_docas_impact(&mut docas, 0.4, 0.3, 0.3, 0.2);
        for level in docas.levels {
            assert!(
                (0.0..=1.0).contains(&level),
                "DOCAS level {level} escaped [0.0, 1.0]"
            );
        }
    }
}
