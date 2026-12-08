//! Device viewer: chrome (switcher, status pill, hardware rail) around the
//! zgx web view playing the hub's H.264 stream (from `view.rs`).

use std::cell::RefCell;
use std::rc::Rc;

use console_core::{
    ConsoleClient, DeviceActionRequest, DeviceDescriptor, device_display_name, device_platform,
    device_state_is_booted, device_state_label,
};
use zgx::{
    compose::{Context, Tasks, View, prelude::*},
    reactive::Signal,
    theme::token,
    web_view::{WebView, WebViewEvent, WebViewOptions, web_view},
};

use super::player::PlayerConfig;
use crate::components::browser::empty_state;
use crate::icons::{IconName, app_icon};

/// Screenshot capture callback: raw PNG bytes plus the device display name.
pub type ScreenshotHandler = Rc<dyn Fn(Vec<u8>, String) + 'static>;

/// The Devices inspector surface. Plain state over signals and a [`WebView`];
/// the owning shell mounts `view()` where the tab is visible.
pub struct DeviceViewer {
    client: ConsoleClient,
    web: WebView,
    tasks: Tasks,
    base_url: Rc<RefCell<Option<String>>>,
    auth_token: Rc<RefCell<Option<String>>>,
    loaded_player_base: Rc<RefCell<Option<String>>>,
    start_generation: Rc<RefCell<u64>>,
    start_reported: Rc<RefCell<Option<u64>>>,
    devices: Signal<Rc<Vec<DeviceDescriptor>>>,
    selected_id: Signal<Option<String>>,
    pending: Rc<RefCell<Option<String>>>,
    booting_id: Signal<Option<String>>,
    shutting_down_id: Signal<Option<String>>,
    loading: Signal<bool>,
    error: Signal<Option<String>>,
    stream_status: Signal<Option<String>>,
    switcher_open: Signal<bool>,
    on_screenshot: RefCell<Option<ScreenshotHandler>>,
}

impl DeviceViewer {
    pub fn new(client: ConsoleClient, cx: &mut Context) -> Self {
        let web = WebView::new(&cx.runtime(), WebViewOptions::default());
        let this = Self {
            client,
            web: web.clone(),
            tasks: cx.tasks(),
            base_url: Rc::new(RefCell::new(None)),
            auth_token: Rc::new(RefCell::new(None)),
            loaded_player_base: Rc::new(RefCell::new(None)),
            start_generation: Rc::new(RefCell::new(0)),
            start_reported: Rc::new(RefCell::new(None)),
            devices: cx.state(Rc::new(Vec::new())),
            selected_id: cx.state(None),
            pending: Rc::new(RefCell::new(None)),
            booting_id: cx.state(None),
            shutting_down_id: cx.state(None),
            loading: cx.state(false),
            error: cx.state(None),
            stream_status: cx.state(None),
            switcher_open: cx.state(false),
            on_screenshot: RefCell::new(None),
        };

        let on_event = {
            let view = this.clone();
            web.on_event(move |event| view.player_event(event))
        };
        cx.retain(on_event);

        this.refresh();
        this
    }

    pub fn on_screenshot(mut self, handler: impl Fn(Vec<u8>, String) + 'static) -> Self {
        *self.on_screenshot.borrow_mut() = Some(Rc::new(handler));
        self
    }

    fn player_event(&self, event: &WebViewEvent) {
        let WebViewEvent::Message { body, .. } = event else {
            return;
        };
        let Ok(value) = serde_json::from_str::<serde_json::Value>(body) else {
            return;
        };
        if value.get("type").and_then(|t| t.as_str()) != Some("status") {
            return;
        }
        let status = value
            .get("status")
            .and_then(|s| s.as_str())
            .map(|s| s.to_string());
        // Any post-start status proves the start script executed ("ready" is
        // the page's own boot report), so the retry loop can stop.
        if status.as_deref().is_some_and(|s| s != "ready") {
            *self.start_reported.borrow_mut() = Some(*self.start_generation.borrow());
        }
        self.stream_status.set(status);
    }

    pub fn refresh(&self) {
        self.loading.set(true);
        self.error.set(None);
        let client = self.client.clone();
        let this = Rc::new(self.clone_handle());
        self.tasks.spawn(async move {
            let base_url = client.base_url().await;
            let auth_token = client.transport().auth_token().await;
            let result = client.devices.list().await;
            let trimmed = base_url.trim_end_matches('/').to_string();
            *this.base_url.borrow_mut() = (!trimmed.is_empty()).then_some(trimmed);
            *this.auth_token.borrow_mut() = auth_token;
            match result {
                Ok(devices) => {
                    let selected = this.selected_id.get();
                    if let Some(selected) = &selected
                        && !devices.iter().any(|d| &d.id == selected)
                    {
                        this.selected_id.set(None);
                    }
                    this.devices.set(Rc::new(devices));
                    if this.selected_id.get().is_some() {
                        this.start_selected_stream();
                    }
                }
                Err(err) => {
                    this.error.set(Some(err.to_string()));
                }
            }
            this.loading.set(false);
        });
    }

    fn selected(&self) -> Option<DeviceDescriptor> {
        let selected_id = self.selected_id.get()?;
        self.devices
            .get()
            .iter()
            .find(|d| d.id == selected_id)
            .cloned()
    }

    fn select(&self, id: String) {
        self.selected_id.set(Some(id));
        self.stream_status.set(None);
        self.start_selected_stream();
    }

    /// App-shell bridge: pump a switcher selection made outside the viewer's
    /// own click context.
    pub fn apply_pending_select(&self) {
        if let Some(id) = self.pending.borrow_mut().take() {
            self.select(id);
        }
    }

    /// The hub proxy lives under the server origin; no localhost fallback: a
    /// missing base means we are not connected.
    fn stream_base(&self) -> Option<String> {
        let base = self.base_url.borrow().clone()?;
        let trimmed = base.trim_end_matches('/').to_string();
        (!trimmed.is_empty()).then_some(trimmed)
    }

    /// Update the backend origin (e.g. after a Server Environment switch)
    /// and restart the selected stream against it.
    pub fn set_base_url(&self, url: String, auth_token: Option<String>) {
        let trimmed = url.trim_end_matches('/').to_string();
        *self.base_url.borrow_mut() = (!trimmed.is_empty()).then_some(trimmed);
        *self.auth_token.borrow_mut() = auth_token;
        self.start_selected_stream();
    }

    fn start_selected_stream(&self) {
        // Invalidate any running retry loop from a previous attempt.
        let generation = {
            let mut generation = self.start_generation.borrow_mut();
            *generation = generation.wrapping_add(1);
            *generation
        };
        let Some(device) = self.selected() else {
            self.web.run_js(PlayerConfig::stop_script());
            return;
        };
        let Some(base) = self.stream_base() else {
            self.stream_status.set(Some("not connected".to_string()));
            return;
        };
        // Only booted devices can stream; the server 404s otherwise.
        if !device_state_is_booted(&device.state) {
            self.web.run_js(PlayerConfig::stop_script());
            self.stream_status.set(None);
            return;
        }
        let config = PlayerConfig::for_device(
            &base,
            &device.id,
            device_platform(&device).as_str(),
            self.auth_token.borrow().as_deref(),
        );
        // Load the player page for this origin once; the start script below
        // is retried until the page reports back, so a page still mid-load
        // cannot strand the stream at "connecting" forever.
        if self.loaded_player_base.borrow().as_deref() != Some(base.as_str()) {
            *self.loaded_player_base.borrow_mut() = Some(base.clone());
            self.web.load_url(PlayerConfig::player_page_url(&base));
        }
        let script = config.start_script();
        self.web.run_js(&script);
        self.stream_status.set(Some("connecting".to_string()));
        self.retry_start_script(script, generation);
    }

    /// Re-evaluate the start script until `player_event` sees a post-start
    /// status, so a page mid-load runs the latest start.
    fn retry_start_script(&self, script: String, generation: u64) {
        let web = self.web.clone();
        let this = Rc::new(self.clone_handle());
        self.tasks.spawn(async move {
            for _ in 0..10 {
                zgx::timer::sleep(std::time::Duration::from_millis(600)).await;
                // A newer attempt superseded this loop, or the page already
                // reported the start script ran.
                if generation != *this.start_generation.borrow()
                    || Some(generation) == *this.start_reported.borrow()
                {
                    return;
                }
                web.run_js(&script);
            }
        });
    }

    fn send_action(&self, action: &str) {
        let Some(device) = self.selected() else {
            return;
        };
        // Hardware buttons ride the live stream socket when it is up.
        if action != "appearance" && self.stream_status.get().as_deref() == Some("streaming") {
            self.web
                .run_js(&PlayerConfig::button_script(&action.replace('_', "-")));
            return;
        }
        let client = self.client.clone();
        let this = Rc::new(self.clone_handle());
        let platform = device_platform(&device).as_str().to_string();
        let id = device.id;
        let action = action.to_string();
        // Empty appearance asks the server to flip the device's real mode.
        let appearance = (action == "appearance").then(|| "toggle".to_string());
        self.tasks.spawn(async move {
            let result = client
                .devices
                .interact(
                    &id,
                    &platform,
                    DeviceActionRequest {
                        action,
                        x: None,
                        y: None,
                        end_x: None,
                        end_y: None,
                        duration_ms: None,
                        text: None,
                        key: None,
                        appearance,
                    },
                )
                .await;
            if let Err(err) = result {
                this.error.set(Some(err.to_string()));
            }
        });
    }

    pub fn boot_selected(&self) {
        let Some(device) = self.selected() else {
            return;
        };
        self.booting_id.set(Some(device.id.clone()));
        let client = self.client.clone();
        let this = Rc::new(self.clone_handle());
        let platform = device_platform(&device).as_str().to_string();
        let id = device.id;
        self.tasks.spawn(async move {
            let result = client.devices.boot(&id, &platform).await;
            if let Err(err) = result {
                this.booting_id.set(None);
                this.error.set(Some(err.to_string()));
                return;
            }
            this.refresh_boot(&id).await;
        });
    }

    /// Poll the device list until the booting device reports booted (the
    /// server boots in the background; Android can take minutes).
    async fn refresh_boot(&self, target: &str) {
        let client = self.client.clone();
        let this = Rc::new(self.clone_handle());
        let target = target.to_string();
        self.tasks.spawn(async move {
            for _ in 0..100 {
                zgx::timer::sleep(std::time::Duration::from_millis(3000)).await;
                let base_url = client.base_url().await;
                let auth_token = client.transport().auth_token().await;
                let result = client.devices.list().await;
                let trimmed = base_url.trim_end_matches('/').to_string();
                *this.base_url.borrow_mut() = (!trimmed.is_empty()).then_some(trimmed);
                *this.auth_token.borrow_mut() = auth_token;
                let Ok(devices) = result else {
                    continue;
                };
                // An AVD gets a new serial id once it is running; follow it
                // by name.
                let previous_name = this
                    .devices
                    .get()
                    .iter()
                    .find(|d| d.id == target)
                    .map(|d| d.name.clone());
                let booted = devices.iter().find(|d| {
                    device_state_is_booted(&d.state)
                        && (d.id == target || Some(&d.name) == previous_name.as_ref())
                });
                let finished = booted.is_some();
                if let Some(device) = booted
                    && this.selected_id.get().as_deref() == Some(target.as_str())
                {
                    this.selected_id.set(Some(device.id.clone()));
                }
                this.devices.set(Rc::new(devices));
                if finished {
                    this.booting_id.set(None);
                    this.start_selected_stream();
                    return;
                }
            }
            this.booting_id.set(None);
            this.error
                .set(Some("Timed out waiting for the device to boot".to_string()));
        });
    }

    pub fn shutdown_selected(&self) {
        let Some(device) = self.selected() else {
            return;
        };
        self.shutting_down_id.set(Some(device.id.clone()));
        self.web.run_js(PlayerConfig::stop_script());
        self.stream_status.set(None);
        let client = self.client.clone();
        let this = Rc::new(self.clone_handle());
        let platform = device_platform(&device).as_str().to_string();
        let id = device.id;
        self.tasks.spawn(async move {
            let shutdown = client.devices.shutdown(&id, &platform).await;
            let result = client.devices.list().await;
            this.shutting_down_id.set(None);
            if let Err(err) = shutdown {
                this.error.set(Some(err.to_string()));
            }
            if let Ok(devices) = result {
                this.devices.set(Rc::new(devices));
                this.start_selected_stream();
            }
        });
    }

    pub fn capture_screenshot(&self) {
        let Some(device) = self.selected() else {
            return;
        };
        let name = device_display_name(&device);
        let client = self.client.clone();
        let this = Rc::new(self.clone_handle());
        let platform = device_platform(&device).as_str().to_string();
        let id = device.id;
        self.tasks.spawn(async move {
            if let Ok(bytes) = client.devices.screenshot(&id, &platform).await
                && let Some(handler) = this.on_screenshot.borrow().clone()
            {
                handler(bytes, name);
            }
        });
    }

    /// Fully tear down the native surface when the tab closes.
    pub fn close(&self) {
        // Stop any start-script retry loop along with the socket.
        let mut generation = self.start_generation.borrow_mut();
        *generation = generation.wrapping_add(1);
        drop(generation);
        self.web.run_js(PlayerConfig::stop_script());
        self.stream_status.set(None);
    }

    fn status_text(&self) -> Option<String> {
        if self.loading.get() {
            return Some("Loading".to_string());
        }
        let selected_id = self.selected_id.get();
        if self.booting_id.get().is_some() && self.booting_id.get() == selected_id.clone() {
            return Some("Booting".to_string());
        }
        if self.shutting_down_id.get().is_some()
            && self.shutting_down_id.get() == selected_id.clone()
        {
            return Some("Stopping".to_string());
        }
        let device = self.selected()?;
        if device.state == "booting" || Some(&device.id) == self.booting_id.get().as_ref() {
            return Some("Booting".to_string());
        }
        if device_state_is_booted(&device.state) {
            return Some(
                self.stream_status
                    .get()
                    .map(|s| {
                        if s == "streaming" {
                            "Ready".to_string()
                        } else {
                            s
                        }
                    })
                    .unwrap_or_else(|| "Ready".to_string()),
            );
        }
        Some(device_state_label(&device.state))
    }

    pub fn view(&self) -> View {
        let this = Rc::new(self.clone_handle());
        let has_device = self.selected_id.get().is_some();
        let booted = self
            .selected()
            .is_some_and(|d| device_state_is_booted(&d.state));

        let mut root = column()
            .w_full()
            .h_full()
            .min_h(0.)
            .bg(token("console.surface"))
            .child(self.render_toolbar(this.clone()));
        if let Some(message) = self.error.get() {
            root = root.child(
                row()
                    .shrink_0()
                    .m(8.)
                    .p(10.)
                    .rounded(6.)
                    .border(1.)
                    .border_color(token("console.badge"))
                    .bg(token("console.canvas"))
                    .text_size(12.)
                    .text_color(token("console.text"))
                    .child(message),
            );
        }
        root.child(
            row()
                .grow()
                .min_h(0.)
                .bg(token("console.canvas"))
                .child(self.render_video_area())
                .child_when(
                    move || (has_device && booted).then_some(()),
                    move |(), _| this.clone().render_hardware_rail(),
                ),
        )
    }

    fn render_toolbar(&self, this: Rc<Self>) -> View {
        let has_device = self.selected().is_some();
        let booted = self
            .selected()
            .is_some_and(|d| device_state_is_booted(&d.state));
        let is_booting =
            self.booting_id.get() == self.selected_id.get() && self.booting_id.get().is_some();
        let is_stopping = self.shutting_down_id.get() == self.selected_id.get()
            && self.shutting_down_id.get().is_some();

        row()
            .shrink_0()
            .w_full()
            .px(8.)
            .py(6.)
            .gap(6.)
            .items_center()
            .border(1.)
            .border_color(token("console.border"))
            .bg(token("console.surface"))
            .child(self.render_switcher(this.clone()))
            .child(floating_button(
                IconName::RotateCw,
                true,
                "Refresh devices",
                {
                    let this = this.clone();
                    move || this.refresh()
                },
            ))
            .child(floating_button(
                IconName::Play,
                has_device && !booted && !is_booting && !is_stopping,
                "Boot device",
                {
                    let this = this.clone();
                    move || this.boot_selected()
                },
            ))
            .child(floating_button(
                IconName::Stop,
                booted && !is_stopping,
                "Shut down simulator",
                {
                    let this = this.clone();
                    move || this.shutdown_selected()
                },
            ))
            .child(floating_button(
                IconName::Camera,
                booted && !is_stopping,
                "Send screenshot to composer",
                {
                    let this = this;
                    move || this.capture_screenshot()
                },
            ))
    }

    fn render_switcher(&self, this: Rc<Self>) -> View {
        let selected_label = self
            .selected()
            .map(|d| {
                format!(
                    "{} · {}",
                    device_display_name(&d),
                    device_platform(&d).label()
                )
            })
            .unwrap_or_else(|| "Select device".to_string());
        let status = self.status_text();
        let open = self.switcher_open.clone();

        let mut trigger = row()
            .h(30.)
            .px(10.)
            .rounded(6.)
            .border(1.)
            .border_color(token("console.border"))
            .bg(token("console.overlay"))
            .gap(6.)
            .items_center()
            .grow()
            .min_w(0.)
            .tooltip("Switch device")
            .child(app_icon(IconName::Smartphone, 13.))
            .child(
                text(selected_label)
                    .grow()
                    .min_w(0.)
                    .truncate()
                    .text_size(12.)
                    .text_color(token("console.text")),
            )
            .child(app_icon(IconName::ChevronDown, 12.));
        if let Some(status) = status {
            trigger = trigger.child(
                text(status)
                    .shrink_0()
                    .px(6.)
                    .py(2.)
                    .rounded(9.)
                    .bg(token("console.overlay"))
                    .text_size(10.)
                    .text_color(token("console.text_secondary")),
            );
        }
        let anchor = trigger.on_click({
            let open = open.clone();
            move || {
                open.set(!open.get());
            }
        });

        let mut menu = zgx::compose::menu("device-switcher-menu", open.clone(), anchor);
        for device in self.devices.get().iter() {
            let id = device.id.clone();
            let label = format!(
                "{} · {} · {}",
                device_display_name(device),
                device_platform(device).label(),
                device_state_label(&device.state)
            );
            let selected = self.selected_id.get().as_deref() == Some(&device.id);
            let pending = self.pending.clone();
            let item_this = this.clone();
            menu = menu.child(
                zgx::compose::menu_item(label)
                    .child_when(
                        move || selected.then_some(()),
                        move |_, _| {
                            row()
                                .w(4.)
                                .h(4.)
                                .shrink_0()
                                .rounded(2.)
                                .bg(token("console.accent"))
                        },
                    )
                    .on_click(move || {
                        *pending.borrow_mut() = Some(id.clone());
                        item_this.apply_pending_select();
                    }),
            );
        }
        menu
    }

    fn render_hardware_rail(&self) -> View {
        let this = self;
        let is_ios = self
            .selected()
            .is_some_and(|d| device_platform(&d) == console_core::DevicePlatform::Ios);
        let mut rail = column()
            .shrink_0()
            .px(4.)
            .py(8.)
            .gap(6.)
            .rounded(10.)
            .bg(token("console.raised"))
            .border(1.)
            .border_color(token("console.border"))
            .child(floating_button(IconName::Home, true, "Home", {
                let this = this.clone_handle();
                move || this.send_action("home")
            }));
        if !is_ios {
            rail = rail.child(floating_button(IconName::ChevronLeft, true, "Back", {
                let this = this.clone_handle();
                move || this.send_action("back")
            }));
        }
        rail.child(floating_button(IconName::VolumeLoud, true, "Volume up", {
            let this = this.clone_handle();
            move || this.send_action("volume_up")
        }))
        .child(floating_button(IconName::VolumeLow, true, "Volume down", {
            let this = this.clone_handle();
            move || this.send_action("volume_down")
        }))
        .child(floating_button(IconName::Lock, true, "Lock / Power", {
            let this = this.clone_handle();
            move || this.send_action("power")
        }))
        .child(floating_button(
            IconName::Circle,
            true,
            "Toggle dark / light",
            {
                let this = this.clone_handle();
                move || this.send_action("appearance")
            },
        ))
    }

    fn render_video_area(&self) -> View {
        let has_device = self.selected_id.get().is_some();
        if !has_device {
            return empty_state(
                IconName::Smartphone,
                "No device selected",
                "Pick a simulator or emulator above.",
            );
        }
        if device_state_is_booted(&self.selected().map(|d| d.state).unwrap_or_default()) {
            web_view(&self.web).w_full().grow().min_h(0.)
        } else {
            empty_state(
                IconName::Smartphone,
                &self.status_text().unwrap_or_else(|| "Idle".to_string()),
                "Boot the device to start its stream.",
            )
        }
    }

    fn clone_handle(&self) -> Self {
        Self {
            client: self.client.clone(),
            web: self.web.clone(),
            tasks: self.tasks.clone(),
            base_url: self.base_url.clone(),
            auth_token: self.auth_token.clone(),
            loaded_player_base: self.loaded_player_base.clone(),
            start_generation: self.start_generation.clone(),
            start_reported: self.start_reported.clone(),
            devices: self.devices.clone(),
            selected_id: self.selected_id.clone(),
            pending: self.pending.clone(),
            booting_id: self.booting_id.clone(),
            shutting_down_id: self.shutting_down_id.clone(),
            loading: self.loading.clone(),
            error: self.error.clone(),
            stream_status: self.stream_status.clone(),
            switcher_open: self.switcher_open.clone(),
            on_screenshot: RefCell::new(self.on_screenshot.borrow().clone()),
        }
    }
}

/// App-shell bridge: pump a switcher-menu selection made outside the
/// viewer's own click context.
pub fn select_device(view: &DeviceViewer) {
    view.apply_pending_select();
}

impl Clone for DeviceViewer {
    fn clone(&self) -> Self {
        self.clone_handle()
    }
}

/// A 32px square floating control: ghost when disabled, hoverable when not.
fn floating_button(
    icon: IconName,
    enabled: bool,
    tip: &str,
    on_click: impl FnMut() + 'static,
) -> View {
    let mut button = row()
        .w(32.)
        .h(32.)
        .shrink_0()
        .rounded(6.)
        .items_center()
        .justify_center()
        .tooltip(tip)
        .text_color(if enabled {
            token("console.text")
        } else {
            token("console.text_ghost")
        });
    if enabled {
        button = button
            .hover(|style| style.bg(token("console.overlay")))
            .on_click(on_click);
    }
    button.child(app_icon(icon, 15.))
}
