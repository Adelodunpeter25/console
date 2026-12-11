use super::ConsoleDesktopApp;
use gpui::Context;
use std::rc::Rc;
use std::time::SystemTime;

impl ConsoleDesktopApp {
    pub fn fetch_usage_stats(&mut self, cx: &mut Context<Self>) {
        if self.usage_stats_loading {
            return;
        }
        self.usage_stats_loading = true;
        cx.notify();

        let client = self.client_for_selected_server();
        let server = self.settings_server_id();
        let days = self.usage_stats_days;

        cx.spawn(async move |entity, cx| {
            let res = client.usage.get_stats(days).await;
            let _ = cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        if !this.settings_still_shows(&server) {
                            return;
                        }
                        this.usage_stats_loading = false;
                        match res {
                            Ok(stats) => this.usage_stats = Some(Rc::new(stats)),
                            Err(err) => log::error!("Failed to fetch usage stats: {err}"),
                        }
                        cx.notify();
                    });
                }
            });
        })
        .detach();
    }

    pub fn set_usage_view(&mut self, show_stats: bool, cx: &mut Context<Self>) {
        self.usage_show_stats = show_stats;
        if show_stats {
            self.fetch_usage_stats(cx);
        }
        cx.notify();
    }

    pub fn set_usage_stats_days(&mut self, days: i32, cx: &mut Context<Self>) {
        if self.usage_stats_days == days {
            return;
        }
        self.usage_stats_days = days;
        self.usage_stats_loading = false;
        self.fetch_usage_stats(cx);
    }

    pub fn fetch_usage(&mut self, cx: &mut Context<Self>) {
        if self.usage_loading {
            return;
        }

        self.usage_loading = true;
        cx.notify();

        let client = self.client_for_selected_server();
        let server = self.settings_server_id();

        cx.spawn(async move |entity, cx| {
            let res = client.usage.get_all().await;
            let _ = cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        if !this.settings_still_shows(&server) {
                            return;
                        }
                        this.usage_loading = false;
                        match res {
                            Ok(reports) => {
                                this.usage_reports = Some(Rc::new(reports));
                                this.usage_last_fetched = Some(SystemTime::now());
                            }
                            Err(err) => {
                                log::error!("Failed to fetch usage quota: {err}");
                            }
                        }
                        cx.notify();
                    });
                }
            });
        })
        .detach();
    }

    /// Fetch usage data for the given provider (identified by session).
    pub fn maybe_fetch_usage(&mut self, session_id: &str, cx: &mut gpui::Context<Self>) {
        let Some(provider) = self.provider_for_session(session_id) else {
            return;
        };

        if self.usage_loading {
            return;
        }

        self.usage_loading = true;
        let client = self.client_for_session(&session_id);
        let entity = cx.entity().downgrade();

        cx.spawn(async move |_, cx| {
            match client.usage.get_provider(&provider).await {
                Ok(report) => {
                    let _ = cx.update(|cx| {
                        if let Some(app) = entity.upgrade() {
                            app.update(cx, |this, _| {
                                this.usage_loading = false;
                                if this.usage_reports.is_none() {
                                    this.usage_reports =
                                        Some(std::rc::Rc::new(std::collections::HashMap::new()));
                                }
                                // Insert the report - create a new map with the update
                                if let Some(existing_rc) = this.usage_reports.take() {
                                    let mut map = match std::rc::Rc::try_unwrap(existing_rc) {
                                        Ok(m) => m,
                                        Err(rc) => (*rc).clone(),
                                    };
                                    map.insert(provider.clone(), report);
                                    this.usage_reports = Some(std::rc::Rc::new(map));
                                }
                            });
                        }
                    });
                }
                Err(_) => {
                    let _ = cx.update(|cx| {
                        if let Some(app) = entity.upgrade() {
                            app.update(cx, |this, _| {
                                this.usage_loading = false;
                            });
                        }
                    });
                }
            }
        })
        .detach();
    }

    /// Fetch estimated context-window occupancy for a session into
    /// `context_usage`. Fire-and-forget; live movement arrives via
    /// `contextUpdate` stream frames while a run is active.
    pub fn fetch_context_usage(&mut self, session_id: &str, cx: &mut gpui::Context<Self>) {
        if session_id.is_empty() {
            return;
        }
        let session_id = session_id.to_owned();
        let client = self.client_for_session(&session_id);
        let entity = cx.entity().downgrade();

        cx.spawn(async move |_, cx| {
            let res = client.sessions.get_context(&session_id).await;
            let _ = cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        if let Ok(snapshot) = res {
                            this.context_usage.insert(session_id, snapshot);
                            cx.notify();
                        }
                    });
                }
            });
        })
        .detach();
    }
}
