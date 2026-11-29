use crate::mcp::tools::LegalMCPTools;
use axum::{
    extract::State,
    http::{header, StatusCode},
    response::{IntoResponse, Response},
};
use std::sync::Arc;

pub async fn handle_rss_feed(State(tools): State<Arc<LegalMCPTools>>) -> Response {
    let updates = match tools.get_recent_statutory_updates(30).get("updates") {
        Some(val) => val.clone(),
        None => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Failed to fetch updates for RSS feed",
            )
                .into_response();
        }
    };

    let mut xml = String::new();
    xml.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    xml.push_str("<rss version=\"2.0\" xmlns:atom=\"http://www.w3.org/2005/Atom\">\n");
    xml.push_str("  <channel>\n");
    xml.push_str("    <title>Indian Statutory Law Updates (India Code)</title>\n");
    xml.push_str("    <link>https://indiacode.gov.in</link>\n");
    xml.push_str("    <description>Real-time change stream of newly enacted and amended Central Acts from India Code DSpace API</description>\n");
    xml.push_str("    <language>en-in</language>\n");

    if let Some(arr) = updates.as_array() {
        for item in arr {
            let title = item.get("title").and_then(|t| t.as_str()).unwrap_or("Enactment");
            let handle = item.get("handle").and_then(|h| h.as_str()).unwrap_or("");
            let act_year = item.get("act_year").and_then(|y| y.as_i64()).unwrap_or(0);
            let accessioned = item.get("accessioned_date").and_then(|d| d.as_str()).unwrap_or("");
            let status = item.get("status").and_then(|s| s.as_str()).unwrap_or("");

            let link = if !handle.is_empty() {
                format!("https://indiacode.gov.in/handle/{}", handle)
            } else {
                "https://indiacode.gov.in".to_string()
            };

            xml.push_str("    <item>\n");
            xml.push_str(&format!("      <title><![CDATA[{}]]></title>\n", escape_cdata(title)));
            xml.push_str(&format!("      <link>{}</link>\n", link));
            xml.push_str(&format!("      <guid isPermaLink=\"false\">{}</guid>\n", link));
            xml.push_str(&format!("      <pubDate>{}</pubDate>\n", accessioned));
            xml.push_str(&format!(
                "      <description><![CDATA[Central Act (Year: {}, Status: {}) indexed on India Code]]></description>\n",
                act_year, status
            ));
            xml.push_str("    </item>\n");
        }
    }

    xml.push_str("  </channel>\n");
    xml.push_str("</rss>\n");

    (
        [(header::CONTENT_TYPE, "application/rss+xml; charset=utf-8")],
        xml,
    )
        .into_response()
}

fn escape_cdata(s: &str) -> String {
    s.replace("]]>", "]]&gt;")
}
