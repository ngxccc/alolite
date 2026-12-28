//! Chat history export helpers (JSON and RFC 4180 CSV, Refs #334).

use crate::models::StoredMessage;

/// Serializes stored messages as pretty-printed JSON for chat history export.
pub fn export_messages_json(messages: &[StoredMessage]) -> Result<String, serde_json::Error> {
    serde_json::to_string_pretty(messages)
}

fn escape_csv_field(field: &str) -> String {
    if field.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", field.replace('"', "\"\""))
    } else {
        field.to_string()
    }
}

/// Serializes stored messages as RFC 4180 CSV for chat history export.
pub fn export_messages_csv(messages: &[StoredMessage]) -> String {
    let mut out = String::from("ts,thread_id,msg_id,sender_id,sender_name,is_outgoing,text\n");
    for msg in messages {
        out.push_str(&format!(
            "{},{},{},{},{},{},{}\n",
            msg.ts,
            escape_csv_field(&msg.thread_id),
            escape_csv_field(&msg.msg_id),
            escape_csv_field(&msg.sender_id),
            escape_csv_field(&msg.sender_name),
            msg.is_outgoing,
            escape_csv_field(&msg.text),
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_messages_json_and_csv_escape_fields() {
        let msgs = vec![StoredMessage {
            msg_id: "m1".into(),
            thread_id: "t1".into(),
            sender_id: "u1".into(),
            sender_name: "Alice, \"A\"".into(),
            text: "hello, world".into(),
            msg_type: "chat.text".into(),
            ts: 1_700_000_000,
            is_outgoing: false,
            raw_json: String::new(),
            is_recalled: false,
        }];
        let json = export_messages_json(&msgs).unwrap();
        assert!(json.contains("\"msg_id\": \"m1\""));
        let csv = export_messages_csv(&msgs);
        assert!(csv.contains("\"Alice, \"\"A\"\"\""));
        assert!(csv.contains("\"hello, world\""));
    }
}
