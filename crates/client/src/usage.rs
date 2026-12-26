//! Best-effort usage beacon to `/api/e`; failures never reach the game.

pub fn track(name: &'static str) {
    let body = format!(r#"{{"app":"seek","name":"{name}"}}"#);
    if let Some(window) = web_sys::window() {
        let _ = window
            .navigator()
            .send_beacon_with_opt_str("/api/e", Some(&body));
    }
}
