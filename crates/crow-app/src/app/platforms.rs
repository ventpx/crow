use std::path::Path;

use crow_backend::remote::{self, Host};
use crow_config::tools::Platform;
use crow_editor::format::ToolPlace;

pub(in crate::app) fn program_platform(folder: Option<&Path>) -> Option<Platform> {
    let place = folder.map_or(ToolPlace::Local, ToolPlace::of);
    platform_on(&place, remote::host)
}

fn platform_on(
    place: &ToolPlace,
    host: impl FnOnce(&crow_backend::Target) -> Option<Host>,
) -> Option<Platform> {
    match place {
        ToolPlace::Local => Some(Platform::LOCAL),
        ToolPlace::Remote(target) => remote_platform(host(target)),
    }
}

fn remote_platform(host: Option<Host>) -> Option<Platform> {
    match host {
        Some(Host::Macos) => Some(Platform::Macos),
        Some(Host::Linux) => Some(Platform::Linux),
        Some(Host::Windows(_)) => Some(Platform::Windows),
        Some(Host::Unix) | None => None,
    }
}
