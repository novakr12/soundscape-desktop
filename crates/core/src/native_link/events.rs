use super::*;

#[derive(Default)]
pub struct EventReader {
    pub(super) event: String,
    pub(super) data: String,
    pub(super) buffer: String,
    pub(super) pending: Vec<u8>,
}

impl EventReader {
    pub fn feed_bytes(&mut self, bytes: &[u8]) -> Vec<(String, String)> {
        self.pending.extend_from_slice(bytes);
        let mut text = String::new();
        loop {
            match std::str::from_utf8(&self.pending) {
                Ok(valid) => {
                    text.push_str(valid);
                    self.pending.clear();
                    break;
                }
                Err(error) => {
                    let valid_up_to = error.valid_up_to();
                    if valid_up_to > 0 {
                        if let Ok(valid) = std::str::from_utf8(&self.pending[..valid_up_to]) {
                            text.push_str(valid);
                        }
                        self.pending.drain(..valid_up_to);
                    }
                    match error.error_len() {
                        Some(bad_len) => {
                            text.push('\u{FFFD}');
                            self.pending.drain(..bad_len);
                        }
                        None => break,
                    }
                }
            }
        }
        if text.is_empty() {
            Vec::new()
        } else {
            self.feed(&text)
        }
    }

    pub fn feed(&mut self, chunk: &str) -> Vec<(String, String)> {
        self.buffer.push_str(chunk);
        let mut found = Vec::new();
        while let Some(end) = self.buffer.find('\n') {
            let line = self.buffer[..end].trim_end_matches('\r').to_string();
            self.buffer.drain(..=end);
            if line.is_empty() {
                if !self.data.is_empty() {
                    let event = if self.event.is_empty() {
                        "message".to_string()
                    } else {
                        std::mem::take(&mut self.event)
                    };
                    found.push((event, std::mem::take(&mut self.data)));
                }
                self.event.clear();
            } else if let Some(name) = line.strip_prefix("event:") {
                self.event = name.trim().to_string();
            } else if let Some(text) = line.strip_prefix("data:") {
                if !self.data.is_empty() {
                    self.data.push('\n');
                }
                self.data.push_str(text.trim_start());
            }
        }
        found
    }
}

pub(super) async fn listen_once(app: &AppHandle) {
    let Some(login) = crate::server::credentials(app) else {
        return;
    };
    let (server, token) = &login;
    let Ok(address) = crate::server::address(server, "/api/devices/live") else {
        return;
    };
    let Ok(mut response) = crate::server::client()
        .get(address)
        .header("authorization", format!("Token {token}"))
        .header("accept", "text/event-stream")
        .send()
        .await
    else {
        return;
    };
    if !response.status().is_success() {
        return;
    }
    take_commands(app).await;
    let id = device_id(app);
    let mut reader = EventReader::default();
    loop {
        // The server keeps a stream open for the login it started with, so check between chunks too.
        let received = tokio::time::timeout(RETRY_AFTER, response.chunk()).await;
        if crate::server::credentials(app).as_ref() != Some(&login) {
            return;
        }
        let chunk = match received {
            Err(_) => continue,
            Ok(Ok(Some(chunk))) => chunk,
            Ok(_) => return,
        };
        for (event, data) in reader.feed_bytes(&chunk) {
            if command_for_me(&event, &data, &id) {
                take_commands(app).await;
            }
        }
    }
}

pub async fn link(app: AppHandle) {
    loop {
        if wanted(&app) {
            listen_once(&app).await;
        }
        tokio::time::sleep(RETRY_AFTER).await;
    }
}
