use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, RwLock};

use chrono::Utc;
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast;
use tokio_stream::wrappers::BroadcastStream;

const BUFFER_LIMIT: usize = 512;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerEvent {
    TurnStarted {
        conversation_id: String,
        turn_id: String,
        user_message_id: String,
    },
    MessageDelta {
        conversation_id: String,
        turn_id: String,
        delta: String,
    },
    MessageCompleted {
        conversation_id: String,
        turn_id: String,
        message_id: String,
        content: String,
    },
    ReasoningDelta {
        conversation_id: String,
        turn_id: String,
        delta: String,
    },
    ToolStarted {
        conversation_id: String,
        turn_id: String,
        tool_call_id: String,
        tool_name: String,
        args: serde_json::Value,
    },
    ToolCompleted {
        conversation_id: String,
        turn_id: String,
        tool_call_id: String,
        tool_name: String,
        status: String,
        result: serde_json::Value,
    },
    PlanCreated {
        conversation_id: String,
        turn_id: String,
        plan_id: String,
        title: String,
        summary: String,
        risk: String,
        hash: String,
        steps: Vec<serde_json::Value>,
    },
    PlanApproved {
        conversation_id: String,
        plan_id: String,
        status: String,
        approved_by: String,
    },
    PlanUpdated {
        conversation_id: String,
        plan_id: String,
        status: String,
    },
    StepUpdated {
        conversation_id: String,
        plan_id: String,
        step_id: String,
        seq: i64,
        status: String,
        tool_name: String,
        error: Option<String>,
    },
    ArtifactCreated {
        conversation_id: String,
        artifact_id: String,
        kind: String,
        title: String,
    },
    TurnCompleted {
        conversation_id: String,
        turn_id: String,
        message_id: Option<String>,
        plan_id: Option<String>,
    },
    TurnError {
        conversation_id: String,
        turn_id: String,
        error: String,
    },
    Notice {
        conversation_id: String,
        message: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EventEnvelope {
    pub seq: u64,
    pub ts: String,
    pub event: ServerEvent,
}

struct RoomState {
    seq: u64,
    buffer: VecDeque<EventEnvelope>,
}

struct Room {
    state: Mutex<RoomState>,
    tx: broadcast::Sender<EventEnvelope>,
}

#[derive(Default)]
pub struct EventHub {
    rooms: RwLock<HashMap<String, Arc<Room>>>,
}

pub struct Subscription {
    pub replay: Vec<EventEnvelope>,
    pub receiver: broadcast::Receiver<EventEnvelope>,
    pub last_seq: u64,
}

impl EventHub {
    pub fn new() -> Self {
        Self::default()
    }

    fn room(&self, conversation_id: &str) -> Arc<Room> {
        if let Some(room) = self.rooms.read().unwrap().get(conversation_id).cloned() {
            return room;
        }
        let mut rooms = self.rooms.write().unwrap();
        rooms
            .entry(conversation_id.to_string())
            .or_insert_with(|| {
                let (tx, _rx) = broadcast::channel(BUFFER_LIMIT);
                Arc::new(Room {
                    state: Mutex::new(RoomState {
                        seq: 0,
                        buffer: VecDeque::with_capacity(BUFFER_LIMIT),
                    }),
                    tx,
                })
            })
            .clone()
    }

    pub fn publish(&self, conversation_id: &str, event: ServerEvent) -> EventEnvelope {
        let room = self.room(conversation_id);
        let envelope = {
            let mut state = room.state.lock().unwrap();
            state.seq += 1;
            let envelope = EventEnvelope {
                seq: state.seq,
                ts: Utc::now().to_rfc3339(),
                event,
            };
            if state.buffer.len() >= BUFFER_LIMIT {
                state.buffer.pop_front();
            }
            state.buffer.push_back(envelope.clone());
            envelope
        };
        let _ = room.tx.send(envelope.clone());
        envelope
    }

    /// Subscribe before reading the replay buffer so no event can fall between
    /// replay and live delivery. Duplicates are filtered by `seq`.
    pub fn subscribe(&self, conversation_id: &str, after_seq: Option<u64>) -> Subscription {
        let room = self.room(conversation_id);
        let receiver = room.tx.subscribe();
        let state = room.state.lock().unwrap();
        let after = after_seq.unwrap_or(0);
        let replay: Vec<EventEnvelope> = state
            .buffer
            .iter()
            .filter(|e| e.seq > after)
            .cloned()
            .collect();
        let last_seq = replay.last().map(|e| e.seq).unwrap_or(state.seq.max(after));
        Subscription {
            replay,
            receiver,
            last_seq,
        }
    }

    pub fn receiver_stream(&self, rx: broadcast::Receiver<EventEnvelope>) -> BroadcastStream<EventEnvelope> {
        BroadcastStream::new(rx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn replay_and_live_delivery() {
        let hub = EventHub::new();
        hub.publish(
            "conv-1",
            ServerEvent::Notice {
                conversation_id: "conv-1".into(),
                message: "one".into(),
            },
        );
        let mut sub = hub.subscribe("conv-1", None);
        assert_eq!(sub.replay.len(), 1);
        assert_eq!(sub.last_seq, 1);

        let env = hub.publish(
            "conv-1",
            ServerEvent::Notice {
                conversation_id: "conv-1".into(),
                message: "two".into(),
            },
        );
        let live = sub.receiver.try_recv().unwrap();
        assert_eq!(live.seq, env.seq);
        assert_eq!(live.seq, 2);

        // A client reconnecting with Last-Event-ID gets only newer events.
        let sub2 = hub.subscribe("conv-1", Some(1));
        assert_eq!(sub2.replay.len(), 1);
        assert_eq!(sub2.replay[0].seq, 2);
    }

    #[tokio::test]
    async fn rooms_are_isolated_and_buffers_bounded() {
        let hub = EventHub::new();
        for i in 0..(BUFFER_LIMIT + 10) {
            hub.publish(
                "a",
                ServerEvent::Notice {
                    conversation_id: "a".into(),
                    message: i.to_string(),
                },
            );
        }
        hub.publish(
            "b",
            ServerEvent::Notice {
                conversation_id: "b".into(),
                message: "b-only".into(),
            },
        );
        let sub_a = hub.subscribe("a", None);
        assert_eq!(sub_a.replay.len(), BUFFER_LIMIT);
        assert_eq!(sub_a.replay[0].seq, 11);
        let sub_b = hub.subscribe("b", None);
        assert_eq!(sub_b.replay.len(), 1);
    }
}
