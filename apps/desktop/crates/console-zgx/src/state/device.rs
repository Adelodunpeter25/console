//! Port forwarding and native device/computer view state.

use std::collections::HashMap;

use console_core::{ConsoleClient, ForwardedPort, LeafPaneNode, WorkspaceTabConfig};

#[derive(Clone, Debug, Default)]
pub struct PortForwardState {
    by_server: HashMap<String, Vec<ForwardedPort>>,
}

impl PortForwardState {
    pub fn ports(&self, server_id: &str) -> &[ForwardedPort] {
        self.by_server
            .get(server_id)
            .map(Vec::as_slice)
            .unwrap_or_default()
    }

    pub fn set(&mut self, server_id: impl Into<String>, ports: Vec<ForwardedPort>) -> bool {
        let server_id = server_id.into();
        let changed = self.by_server.get(&server_id) != Some(&ports);
        if changed {
            self.by_server.insert(server_id, ports);
        }
        changed
    }

    pub fn remove_port(&mut self, server_id: &str, port: u16) {
        if let Some(list) = self.by_server.get_mut(server_id) {
            list.retain(|item| item.port != port as i32);
        }
    }

    pub fn clear(&mut self, server_id: &str) {
        self.by_server.remove(server_id);
    }

    pub async fn fetch(
        &mut self,
        client: &ConsoleClient,
        server_id: impl Into<String>,
    ) -> Result<(), String> {
        let server_id = server_id.into();
        let ports = client.ports.list(None).await.map_err(|e| e.to_string())?;
        let mapped = map_ports(client, &ports).await;
        self.set(server_id, mapped);
        Ok(())
    }

    pub async fn unforward(
        &mut self,
        client: &ConsoleClient,
        server_id: &str,
        port: u16,
    ) -> Result<(), String> {
        client
            .ports
            .unforward(port, None)
            .await
            .map_err(|e| e.to_string())?;
        client.local_forwards.remove(port).await;
        self.remove_port(server_id, port);
        Ok(())
    }
}

/// Map a server's remote ports to locally forwarded URLs through that server.
pub async fn map_ports(client: &ConsoleClient, ports: &[ForwardedPort]) -> Vec<ForwardedPort> {
    let remotes: Vec<u16> = ports.iter().map(|port| port.port as u16).collect();
    let locals = client.local_forwards.ensure(&remotes).await;
    locals
        .into_iter()
        .map(|forward| ForwardedPort {
            port: forward.remote_port as i32,
            url: forward.local_url,
            project_id: ports
                .iter()
                .find(|p| p.port == forward.remote_port as i32)
                .and_then(|p| p.project_id.clone()),
        })
        .collect()
}

pub fn device_tab(project_id: Option<String>, now_ms: i64) -> WorkspaceTabConfig {
    WorkspaceTabConfig::Device {
        title: "Devices".to_owned(),
        project_id,
        last_active_at_ms: Some(now_ms),
    }
}

pub fn computer_tab(project_id: Option<String>, now_ms: i64) -> WorkspaceTabConfig {
    WorkspaceTabConfig::Computer {
        title: "Computer".to_owned(),
        project_id,
        last_active_at_ms: Some(now_ms),
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NativeSurface {
    Device,
    Computer,
}

pub fn active_tab(leaf: &LeafPaneNode) -> Option<&WorkspaceTabConfig> {
    let id = leaf.active_tab_id.as_deref()?;
    leaf.tabs.iter().find(|tab| tab.id() == id)
}

pub fn native_surface_visible(
    leaves: &[LeafPaneNode],
    settings_open: bool,
    surface: NativeSurface,
) -> bool {
    if settings_open {
        return false;
    }
    leaves.iter().any(|leaf| {
        matches!(
            active_tab(leaf),
            Some(WorkspaceTabConfig::Device { .. })
                if surface == NativeSurface::Device
        ) || matches!(
            active_tab(leaf),
            Some(WorkspaceTabConfig::Computer { .. })
                if surface == NativeSurface::Computer
        )
    })
}

pub fn pane_hosting_tab(
    leaves: &[LeafPaneNode],
    active_pane_id: Option<&str>,
    tab_id: &str,
) -> Option<String> {
    let hosts = |leaf: &LeafPaneNode| leaf.tabs.iter().any(|tab| tab.id() == tab_id);
    if let Some(active) = active_pane_id
        && leaves.iter().any(|leaf| leaf.id == active && hosts(leaf))
    {
        return Some(active.to_owned());
    }
    leaves
        .iter()
        .find(|leaf| hosts(leaf))
        .map(|leaf| leaf.id.clone())
}
