//! DOCAS Visualization API (B-009)
//!
//! Real-time DOCAS state visualization endpoints for research validation.
//! Provides streaming and snapshot access to agent DOCAS states.

use axum::{
    extract::{Path, State},
    response::sse::{Event, Sse},
    Json,
};
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast;
use tokio_stream::wrappers::BroadcastStream;
use tokio_stream::StreamExt;

use sim_core::docas::DocasState;

// TAG: surface=simulation owner=research-team rule=SIM-001
/// DOCAS snapshot for an agent
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DocasSnapshot {
    /// agent id
    pub agent_id: u64,
    /// dopamine
    pub dopamine: f32,
    /// oxytocin
    pub oxytocin: f32,
    /// cortisol
    pub cortisol: f32,
    /// adrenaline
    pub adrenaline: f32,
    /// serotonin
    pub serotonin: f32,
    /// timestamp
    pub timestamp: u64,
}

// TAG: surface=simulation owner=research-team rule=SIM-001
impl DocasSnapshot {
    /// Create from DOCAS state with agent ID
    #[must_use]
    pub fn from_state(agent_id: u64, state: &DocasState) -> Self {
        Self {
            agent_id,
            dopamine: state.levels[0],
            oxytocin: state.levels[1],
            cortisol: state.levels[2],
            adrenaline: state.levels[3],
            serotonin: state.levels[4],
            timestamp: chrono::Utc::now().timestamp_millis() as u64,
        }
    }
}

/// Population-level DOCAS statistics
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DocasPopulationStats {
    /// tick
    pub tick: u64,
    /// agent count
    pub agent_count: usize,
    /// dopamine mean
    pub dopamine_mean: f32,
    /// oxytocin mean
    pub oxytocin_mean: f32,
    /// cortisol mean
    pub cortisol_mean: f32,
    /// adrenaline mean
    pub adrenaline_mean: f32,
    /// serotonin mean
    pub serotonin_mean: f32,
    /// trust index
    pub trust_index: f32, // Computed from DOCAS components
}

// TAG: surface=simulation owner=research-team rule=SIM-001
/// State for DOCAS streaming
#[derive(Clone, Debug)]
pub struct DocasStreamState {
    /// tx
    pub tx: broadcast::Sender<DocasPopulationStats>,
}

impl DocasStreamState {
    /// Create new DOCAS stream state
    #[must_use]
    pub fn new() -> Self {
        let (tx, _rx) = broadcast::channel::<DocasPopulationStats>(100);
        Self { tx }
    }
}

impl Default for DocasStreamState {
    fn default() -> Self {
        Self::new()
    }
}

/// Get current DOCAS snapshot for all live agents (empty when simulation has not produced a frame)
pub async fn get_docas_snapshot(
    State(live_state): State<crate::live::LiveSimulationState>,
) -> Json<Vec<DocasSnapshot>> {
    let frame = live_state.current_frame.read();
    let Some(ref current) = *frame else {
        return Json(Vec::new());
    };
    let ts = chrono::Utc::now().timestamp_millis() as u64;
    let snapshots = current
        .agents
        .iter()
        .filter(|a| a.alive)
        .map(|a| DocasSnapshot {
            agent_id: a.agent_id,
            dopamine: a.docas[0],
            oxytocin: a.docas[1],
            cortisol: a.docas[2],
            adrenaline: a.docas[3],
            serotonin: a.docas[4],
            timestamp: ts,
        })
        .collect();
    Json(snapshots)
}

fn compute_docas_population_stats(frame: &crate::live::SimulationFrame) -> DocasPopulationStats {
    let living: Vec<&crate::live::AgentSnapshot> =
        frame.agents.iter().filter(|a| a.alive).collect();
    if living.is_empty() {
        return DocasPopulationStats {
            tick: frame.tick,
            agent_count: 0,
            dopamine_mean: 0.0,
            oxytocin_mean: 0.0,
            cortisol_mean: 0.0,
            adrenaline_mean: 0.0,
            serotonin_mean: 0.0,
            trust_index: 0.0,
        };
    }
    let n = living.len() as f32;
    let mut sum = [0.0_f32; 5];
    let mut trust_sum = 0.0_f32;
    for a in &living {
        for (idx, acc) in sum.iter_mut().enumerate() {
            *acc += a.docas[idx];
        }
        trust_sum += a.tau;
    }
    DocasPopulationStats {
        tick: frame.tick,
        agent_count: living.len(),
        dopamine_mean: sum[0] / n,
        oxytocin_mean: sum[1] / n,
        cortisol_mean: sum[2] / n,
        adrenaline_mean: sum[3] / n,
        serotonin_mean: sum[4] / n,
        trust_index: trust_sum / n,
    }
}

// TAG: surface=simulation owner=research-team rule=SIM-001
/// Get population-level DOCAS statistics from live simulation state
pub async fn get_docas_stats(
    State(live_state): State<crate::live::LiveSimulationState>,
) -> Json<DocasPopulationStats> {
    let frame = live_state.current_frame.read();
    let Some(ref current) = *frame else {
        return Json(DocasPopulationStats {
            tick: 0,
            agent_count: 0,
            dopamine_mean: 0.0,
            oxytocin_mean: 0.0,
            cortisol_mean: 0.0,
            adrenaline_mean: 0.0,
            serotonin_mean: 0.0,
            trust_index: 0.0,
        });
    };
    Json(compute_docas_population_stats(current))
}

/// Stream live DOCAS population statistics via SSE from `LiveSimulationState`
pub async fn stream_docas_stats(
    State(live_state): State<crate::live::LiveSimulationState>,
) -> Sse<impl tokio_stream::Stream<Item = Result<Event, std::convert::Infallible>>> {
    let rx = live_state.sender.subscribe();
    let stream = BroadcastStream::new(rx);

    let sse_stream = stream.map(|result| match result {
        Ok(frame) => {
            let stats = compute_docas_population_stats(&frame);
            let json = serde_json::to_string(&stats).unwrap_or_default();
            Ok(Event::default().data(json))
        }
        Err(_) => Ok(Event::default().data("{}")),
    });

    Sse::new(sse_stream).keep_alive(axum::response::sse::KeepAlive::default())
}

// TAG: surface=simulation owner=research-team rule=SIM-001
/// Get current live DOCAS snapshot entry for a specific agent
pub async fn get_agent_docas_history(
    State(live_state): State<crate::live::LiveSimulationState>,
    Path(agent_id): Path<u64>,
) -> Json<Vec<DocasSnapshot>> {
    let frame = live_state.current_frame.read();
    let Some(ref current) = *frame else {
        return Json(Vec::new());
    };
    let ts = chrono::Utc::now().timestamp_millis() as u64;
    let matches = current
        .agents
        .iter()
        .filter(|a| a.agent_id == agent_id)
        .map(|a| DocasSnapshot {
            agent_id: a.agent_id,
            dopamine: a.docas[0],
            oxytocin: a.docas[1],
            cortisol: a.docas[2],
            adrenaline: a.docas[3],
            serotonin: a.docas[4],
            timestamp: ts,
        })
        .collect();
    Json(matches)
}

/// DOCAS visualization HTML endpoint
pub async fn docas_visualizer() -> axum::response::Html<&'static str> {
    axum::response::Html(include_str!("../../static/docas_visualizer.html"))
}

/// DOCAS visualization client script endpoint
pub async fn docas_js() -> impl axum::response::IntoResponse {
    (
        [(
            axum::http::header::CONTENT_TYPE,
            "application/javascript; charset=utf-8",
        )],
        include_str!("../../static/docas.js"),
    )
}

#[cfg(test)]
#[allow(clippy::float_cmp)]
mod tests {
    use super::*;
    use axum::http::{header, StatusCode};
    use axum::response::IntoResponse;

    #[tokio::test]
    async fn test_get_docas_snapshot_empty_and_live() {
        let live_state = crate::live::LiveSimulationState::with_default_channel();
        let empty = get_docas_snapshot(State(live_state.clone())).await;
        assert!(
            empty.0.is_empty(),
            "Idle live state must return empty DOCAS snapshot"
        );

        let mut frame = crate::live::SimulationFrame {
            tick: 7,
            agents: vec![crate::live::AgentSnapshot {
                agent_id: 42,
                x: 1.0,
                y: 2.0,
                z: 0.0,
                energy: 50.0,
                docas: [0.8, 0.7, 0.1, 0.2, 0.9],
                genome_gains: [1.0; 5],
                alive: true,
                has_verified_id: true,
                has_identity: true,
                group_id: None,
                age: 5,
                sex: sim_core::Sex::Female,
                tau: 1.6,
                reputation: 0.85,
                generation: 0,
                parent1_id: None,
                parent2_id: None,
                children_count: 0,
                grandchildren_count: 0,
                last_dx: 0.0,
                last_dy: 0.0,
                lexicon: None,
                biomarkers: None,
                financial: None,
            }],
            stats: crate::live::FrameStats {
                total_agents: 1,
                alive_agents: 1,
                verified_agents: 1,
                groups: 0,
            },
            trust_edges: vec![],
            resources: None,
            weather: None,
            terrain: None,
            game_events: vec![],
            encounter_events: vec![],
            status: None,
            max_ticks: None,
            grid_dimensions: None,
            v4_telemetry: None,
        };
        {
            let mut guard = live_state.current_frame.write();
            *guard = Some(frame.clone());
        }
        let populated = get_docas_snapshot(State(live_state.clone())).await;
        assert_eq!(populated.0.len(), 1);
        assert_eq!(populated.0[0].agent_id, 42);
        assert_eq!(populated.0[0].dopamine, 0.8);

        let stats = get_docas_stats(State(live_state.clone())).await;
        assert_eq!(stats.0.tick, 7);
        assert_eq!(stats.0.agent_count, 1);
        assert_eq!(stats.0.trust_index, 1.6);

        let hist = get_agent_docas_history(State(live_state), Path(42u64)).await;
        assert_eq!(hist.0.len(), 1);
        assert_eq!(hist.0[0].agent_id, 42);
        frame.tick = 8;
    }

    #[tokio::test]
    async fn test_docas_visualizer_html() {
        let html = docas_visualizer().await;
        assert!(html.0.contains("DOCAS Real-Time Visualization"));
        assert!(html.0.contains("/api/docas/docas.js"));
        assert!(!html.0.contains("<script>"));
    }

    #[tokio::test]
    async fn test_docas_js_endpoint() {
        let res = docas_js().await.into_response();
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(
            res.headers().get(header::CONTENT_TYPE).unwrap(),
            "application/javascript; charset=utf-8"
        );
    }

    // TAG: surface=simulation owner=research-team rule=SIM-001
    #[tokio::test]
    async fn test_get_docas_stats_idle_returns_zero() {
        let live_state = crate::live::LiveSimulationState::with_default_channel();
        let response = get_docas_stats(State(live_state)).await;
        assert_eq!(response.0.tick, 0);
        assert_eq!(response.0.agent_count, 0);
        assert_eq!(response.0.trust_index, 0.0);
    }

    #[tokio::test]
    async fn test_get_agent_docas_history_empty() {
        let live_state = crate::live::LiveSimulationState::with_default_channel();
        let response = get_agent_docas_history(State(live_state), Path(1u64)).await;
        assert!(response.0.is_empty());
    }

    #[tokio::test]
    async fn test_docas_visualizer() {
        let response = docas_visualizer().await;
        assert!(response.0.contains("DOCAS"));
        assert!(response.0.contains("dopamine"));
        assert!(response.0.contains("oxytocin"));
        assert!(response.0.contains("cortisol"));
        assert!(response.0.contains("adrenaline"));
        assert!(response.0.contains("serotonin"));
    }
}
