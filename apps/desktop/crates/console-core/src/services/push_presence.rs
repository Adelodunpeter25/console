//! Tells a server someone is at this computer, so it leaves their phone alone.

use crate::utils::HttpTransport;

pub async fn report_presence(transport: &HttpTransport) {
    let url = transport.url("/api/push/presence").await;
    let _ = transport
        .client()
        .post(&url)
        .headers(transport.build_headers().await)
        .send()
        .await;
}
