//! Chat history export helpers (JSON, RFC 4180 CSV, and readable Markdown) (Refs #334).

use anyhow::Result;

use crate::models::StoredMessage;

/// Serializes messages as pretty-printed UTF-8 JSON without session secrets or logs.
pub fn export_messages_json(messages: &[StoredMessage]) -> Result<String> {
    Ok(serde_json::to_string_pretty(messages)?)
}

fn csv_escape(field: &str) -> String {
    let neutralized = if field.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        format!("'{field}")
    } else {
        field.to_string()
    };
    if neutralized.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", neutralized.replace('"', "\"\""))
    } else {
        neutralized
    }
}

/// Serializes messages as RFC 4180 UTF-8 CSV.
pub fn export_messages_csv(messages: &[StoredMessage]) -> Result<String> {
    let mut out = String::from(
        "msg_id,thread_id,sender_id,sender_name,ts,is_outgoing,is_recalled,msg_type,text\n",
    );
    for m in messages {
        out.push_str(&csv_escape(&m.msg_id));
        out.push(',');
        out.push_str(&csv_escape(&m.thread_id));
        out.push(',');
        out.push_str(&csv_escape(&m.sender_id));
        out.push(',');
        out.push_str(&csv_escape(&m.sender_name));
        out.push(',');
        out.push_str(&m.ts.to_string());
        out.push(',');
        out.push_str(if m.is_outgoing { "true" } else { "false" });
        out.push(',');
        out.push_str(if m.is_recalled { "true" } else { "false" });
        out.push(',');
        out.push_str(&csv_escape(&m.msg_type));
        out.push(',');
        out.push_str(&csv_escape(&m.text));
        out.push('\n');
    }
    Ok(out)
}

/// Serializes messages as readable UTF-8 Markdown.
pub fn export_messages_markdown(title: &str, messages: &[StoredMessage]) -> String {
    let mut out = format!("# {title}\n\n");
    if messages.is_empty() {
        out.push_str("*(Không có tin nhắn)*\n");
        return out;
    }
    for m in messages {
        let sender = if m.is_outgoing {
            "Bạn"
        } else if !m.sender_name.trim().is_empty() {
            m.sender_name.trim()
        } else if !m.sender_id.trim().is_empty() {
            m.sender_id.trim()
        } else {
            "Không rõ"
        };
        let recall_badge = if m.is_recalled {
            " *(đã thu hồi)*"
        } else {
            ""
        };
        let formatted_text = m.text.replace('\n', "\n  ");
        out.push_str(&format!(
            "- **{sender}** (`{}`){recall_badge}: {formatted_text}\n",
            m.ts
        ));
    }
    out
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "unit test assertions"
)]
mod tests {
    use super::*;

    fn sample(text: &str, is_recalled: bool) -> StoredMessage {
        StoredMessage {
            msg_id: "m1".into(),
            thread_id: "t1".into(),
            sender_id: "u1".into(),
            sender_name: "Minh, Nguyen".into(),
            text: text.into(),
            msg_type: "webchat".into(),
            ts: 1700000000,
            is_outgoing: false,
            raw_json: "{}".into(),
            is_recalled,
        }
    }

    #[test]
    fn export_json_and_csv_escape_commas_and_quotes() {
        let msgs = vec![sample("He said \"hi\", ok", false)];
        let json = export_messages_json(&msgs).unwrap();
        assert!(json.contains("\"msg_id\": \"m1\""));
        assert!(json.contains("Minh, Nguyen"));

        let csv = export_messages_csv(&msgs).unwrap();
        assert!(csv.contains("\"Minh, Nguyen\""));
        assert!(csv.contains("\"He said \"\"hi\"\", ok\""));
    }

    #[test]
    fn export_csv_neutralizes_formula_injection_and_handles_edge_cases() {
        let msgs = vec![
            sample("=HYPERLINK(\"https://evil.example\")", false),
            sample("+1+1", false),
            sample("-2-3", false),
            sample("@SUM(A1)", false),
            sample("line1\nline2\r\nline3", false),
        ];
        let csv = export_messages_csv(&msgs).unwrap();
        assert!(csv.contains("\"'=HYPERLINK(\"\"https://evil.example\"\")\""));
        assert!(csv.contains(",'+1+1\n"));
        assert!(csv.contains(",'-2-3\n"));
        assert!(csv.contains(",'@SUM(A1)\n"));
        assert!(csv.contains("\"line1\nline2\r\nline3\""));

        let empty_csv = export_messages_csv(&[]).unwrap();
        assert_eq!(
            empty_csv,
            "msg_id,thread_id,sender_id,sender_name,ts,is_outgoing,is_recalled,msg_type,text\n"
        );
        let empty_json = export_messages_json(&[]).unwrap();
        assert_eq!(empty_json, "[]");
    }

    #[test]
    fn export_markdown_handles_empty_and_recalled_vietnamese_messages() {
        let empty = export_messages_markdown("Cuộc trò chuyện", &[]);
        assert!(empty.contains("# Cuộc trò chuyện"));
        assert!(empty.contains("Không có tin nhắn"));

        let md = export_messages_markdown("Nhóm A", &[sample("Xin chào\ndòng 2", true)]);
        assert!(md.contains("**Minh, Nguyen**"));
        assert!(md.contains("*(đã thu hồi)*"));
        assert!(md.contains("Xin chào\n  dòng 2"));
    }
}
