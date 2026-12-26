//! Which chat view an entry of the exchange log belongs to, decided when it is read so that
//! entries already logged follow the rule too.

use super::model::has_bracketed_tag;
use super::*;

/// The view of `entry`: whoever wants something goes to the other's channel, and a reply stays in
/// the channel where the matter began. Where nothing tells what was replied to, the receiver's,
/// said apart (`WorkerByDefault`) as such an entry may be a reply to the hub's channel.
pub fn exchange_channel(entry: &ExchangeEntry) -> ExchangeChannel {
    use ExchangeChannel::{Hub, Worker, WorkerByDefault};
    // A worker's answer and ack are replies to what the hub began in its channel.
    let answers = matches!(entry.kind.as_str(), "answer" | "ack");
    let receiver = match entry.dir {
        ExchangeDir::ToWorker => WorkerByDefault,
        ExchangeDir::ToHub | ExchangeDir::Other => Hub,
    };
    match entry.event {
        ExchangeEvent::Handover | ExchangeEvent::Phase => Worker,
        ExchangeEvent::Ack if answers => Worker,
        ExchangeEvent::Ack => Hub,
        ExchangeEvent::Other => receiver,
        ExchangeEvent::Message => match entry.dir {
            ExchangeDir::ToHub if answers => Worker,
            ExchangeDir::ToHub => Hub,
            ExchangeDir::ToWorker => {
                let subject = entry.subject.lines().next().unwrap_or("").trim();
                // A question wants an answer, whatever else it says it is.
                // `[質問` is matched as `should_wake_worker` does, a full-width colon after it included.
                if has_bracketed_tag(subject, "[question") || subject.starts_with("[質問") {
                    Worker
                } else if has_bracketed_tag(subject, "[ack") || entry.reply == Some(true) {
                    Hub
                } else {
                    WorkerByDefault
                }
            }
            ExchangeDir::Other => receiver,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::ExchangeChannel::{Hub, Worker, WorkerByDefault};
    use super::*;

    #[test]
    fn every_shape_of_entry_has_its_channel() {
        // (dir, event, kind, subject, reply, channel)
        let shapes = [
            ("toWorker", "handover", "handover", "t", None, Worker),
            ("toHub", "phase", "phase", "plan", None, Worker),
            ("toHub", "message", "answer", "s", None, Worker),
            ("toHub", "message", "ack", "s", None, Worker),
            ("toHub", "message", "report", "s", None, Hub),
            ("toHub", "message", "question", "s", None, Hub),
            ("toHub", "message", "done", "s", None, Hub),
            ("toHub", "message", "needs-user", "s", None, Hub),
            ("toHub", "message", "", "[question q1] s", None, Hub),
            (
                "toWorker",
                "message",
                "tell",
                "a notice",
                None,
                WorkerByDefault,
            ),
            (
                "toWorker",
                "message",
                "tell",
                "[question q1] s",
                None,
                Worker,
            ),
            (
                "toWorker",
                "message",
                "tell",
                "[Question: q1] s",
                None,
                Worker,
            ),
            ("toWorker", "message", "tell", "[質問 q1] s", None, Worker),
            (
                "toWorker",
                "message",
                "tell",
                "[質問：q1] s",
                Some(true),
                Worker,
            ),
            (
                "toWorker",
                "message",
                "tell",
                "[question q1] s",
                Some(true),
                Worker,
            ),
            ("toWorker", "message", "tell", "[ack] s", None, Hub),
            (
                "toWorker",
                "message",
                "tell",
                "[acknowledged] s",
                None,
                WorkerByDefault,
            ),
            ("toWorker", "message", "tell", "a notice", Some(true), Hub),
            (
                "toWorker",
                "message",
                "tell",
                "a notice",
                Some(false),
                WorkerByDefault,
            ),
            ("toWorker", "ack", "answer", "s", None, Worker),
            ("toWorker", "ack", "ack", "s", None, Worker),
            ("toWorker", "ack", "done", "s", None, Hub),
            ("toWorker", "ack", "", "s", None, Hub),
            ("toWorker", "newer", "x", "s", None, WorkerByDefault),
            ("toHub", "newer", "x", "s", None, Hub),
            ("newer", "newer", "x", "s", None, Hub),
            ("newer", "message", "answer", "s", None, Hub),
        ];
        for (dir, event, kind, subject, reply, channel) in shapes {
            let entry: ExchangeEntry = serde_json::from_value(serde_json::json!({
                "at": 0, "dir": dir, "event": event, "kind": kind, "subject": subject,
                "reply": reply,
            }))
            .unwrap();
            assert_eq!(
                exchange_channel(&entry),
                channel,
                "{dir} {event} {kind:?} {subject:?} {reply:?}"
            );
        }
    }
}
