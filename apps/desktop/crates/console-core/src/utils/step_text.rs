//! A step's closing frame repeats all the text that was streamed before it. This
//! client asks the server to leave that copy out and rebuilds the frame here.

use console_proto::assistant_content_part::Part;

use crate::types::events::{AgentSessionEvent, ModelStreamPartKind};

/// Tells the server that this client can rebuild the closing frame. An older
/// server ignores it and sends the text again.
pub const TEXT_ONCE_HEADER: &str = "x-text-once";

/// The text one connection has streamed for the current step.
#[derive(Default)]
pub struct StepText {
    text: String,
    thinking: String,
}

impl StepText {
    /// Follow the stream, filling in a closing frame whose text was left out.
    pub fn restore(&mut self, event: &mut AgentSessionEvent) {
        match event {
            AgentSessionEvent::ModelStreamStart { .. } => *self = Self::default(),
            AgentSessionEvent::ModelStreamPart { part } => match &part.part {
                Some(ModelStreamPartKind::Text(text)) => self.text.push_str(text),
                Some(ModelStreamPartKind::Thinking(text)) => self.thinking.push_str(text),
                _ => {}
            },
            AgentSessionEvent::ModelStreamEnd {
                turn,
                text_streamed,
                ..
            } => {
                let step = std::mem::take(self);
                let Some(turn) = turn.as_mut().filter(|_| *text_streamed) else {
                    return;
                };
                for content in &mut turn.content {
                    match &mut content.part {
                        Some(Part::Text(part)) => part.text.clone_from(&step.text),
                        Some(Part::Thinking(part)) => part.text.clone_from(&step.thinking),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
}
