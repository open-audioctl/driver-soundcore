//! Soundcore model definitions, candidate matching, and offline model metadata summaries.

use open_audioctl_contract::{
    DeviceKind, DiscoveredDevice, DiscoveredTransport, DriverModelSummary,
};

/// Canonical lowercase vendor/driver slug.
pub const VENDOR_ID: &str = "soundcore";

/// Canonical model slug for Soundcore VR P10.
pub const VR_P10_MODEL_SLUG: &str = "vr-p10";

/// Human-readable display name for Soundcore VR P10 earbuds.
pub const VR_P10_DISPLAY_NAME: &str = "Soundcore VR P10";

/// Human-readable display name for a standalone Soundcore VR P10 USB-C dongle.
pub const VR_P10_DONGLE_DISPLAY_NAME: &str = "Soundcore VR P10 Dongle";

/// USB Vendor ID of the Soundcore VR P10 2.4 GHz Telink dongle.
pub const VR_P10_DONGLE_VID: u16 = 0x291a;

/// USB Product ID of the Soundcore VR P10 2.4 GHz Telink dongle.
pub const VR_P10_DONGLE_PID: u16 = 0x385d;

/// Allowlisted local asset identifier for optional user-supplied VR P10 artwork.
pub const VR_P10_ASSET_ID: &str = "soundcore/vr-p10";

/// Freedesktop icon theme fallback used when no local PNG artwork is installed.
pub const VR_P10_THEME_ICON: &str = "audio-headphones";

/// Static specification of a supported Soundcore hardware model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelSpec {
    /// Canonical lowercase model slug (`"vr-p10"`).
    pub slug: &'static str,
    /// Human-readable earbuds/headset display name.
    pub display_name: &'static str,
    /// Human-readable display name when only the USB dongle is visible.
    pub dongle_display_name: &'static str,
    /// Primary hardware category for the earbuds/headset.
    pub kind: DeviceKind,
    /// Freedesktop theme icon name.
    pub theme_icon: &'static str,
    /// Allowlisted asset identifier.
    pub asset_id: &'static str,
    /// USB Vendor ID of the companion 2.4 GHz dongle.
    pub usb_vid: u16,
    /// USB Product ID of the companion 2.4 GHz dongle.
    pub usb_pid: u16,
    /// Case-insensitive Bluetooth name/alias prefixes identifying this model.
    pub bt_name_prefixes: &'static [&'static str],
    /// Known transport identifiers exposed by this model.
    pub transports: &'static [&'static str],
    /// Diagnostic and read-only capabilities implemented for this model.
    pub capabilities: &'static [&'static str],
    /// Whether offline `mode-dry-run` frame generation is supported.
    pub mode_dry_run_supported: bool,
    /// Whether live ANC/Ambient mode writes are supported.
    pub mode_writable: bool,
    /// Whether firmware check/flash is supported.
    pub firmware_update_supported: bool,
    /// Concise English capability note for `models --json`.
    pub note: &'static str,
}

/// Model specification for Soundcore VR P10 (A3850 + Telink 2.4 GHz USB-C dongle).
pub const VR_P10: ModelSpec = ModelSpec {
    slug: VR_P10_MODEL_SLUG,
    display_name: VR_P10_DISPLAY_NAME,
    dongle_display_name: VR_P10_DONGLE_DISPLAY_NAME,
    kind: DeviceKind::Earbuds,
    theme_icon: VR_P10_THEME_ICON,
    asset_id: VR_P10_ASSET_ID,
    usb_vid: VR_P10_DONGLE_VID,
    usb_pid: VR_P10_DONGLE_PID,
    bt_name_prefixes: &["soundcore vr p10", "vr p10"],
    transports: &["usb-audio", "usb-hid-readonly", "bluetooth-att-br-edr"],
    capabilities: &[
        "dongle-discovery",
        "read-only-probe",
        "bluetooth-att-br-edr-probe",
    ],
    mode_dry_run_supported: false,
    mode_writable: false,
    firmware_update_supported: false,
    note: "Read-only dongle discovery and Bluetooth ATT-over-BR/EDR diagnostic probing are supported; ANC/Ambient mode control and firmware updates are unavailable.",
};

/// All Soundcore models declared by this library.
pub const MODELS: &[ModelSpec] = &[VR_P10];

/// Match a USB HID or USB control endpoint against known Soundcore dongles.
#[must_use]
pub fn matches_usb_dongle(vid: u16, pid: u16) -> Option<&'static ModelSpec> {
    MODELS
        .iter()
        .find(|spec| spec.usb_vid == vid && spec.usb_pid == pid)
}

/// Match a Bluetooth advertised name and optional `BlueZ` alias against known Soundcore models.
#[must_use]
pub fn matches_bluetooth_name(name: &str, alias: Option<&str>) -> Option<&'static ModelSpec> {
    let name_low = name.trim().to_ascii_lowercase();
    let alias_low = alias.map(|raw| raw.trim().to_ascii_lowercase());
    MODELS.iter().find(|spec| {
        spec.bt_name_prefixes.iter().any(|prefix| {
            name_low.starts_with(prefix)
                || alias_low
                    .as_deref()
                    .is_some_and(|candidate_alias| candidate_alias.starts_with(prefix))
        })
    })
}

/// Match any [`DiscoveredDevice`] candidate against known Soundcore models without performing I/O.
#[must_use]
pub fn matches_candidate(candidate: &DiscoveredDevice) -> Option<&'static ModelSpec> {
    match &candidate.transport {
        DiscoveredTransport::UsbHid { vid, pid, .. } => matches_usb_dongle(*vid, *pid),
        DiscoveredTransport::Bluetooth { name, alias, .. } => {
            matches_bluetooth_name(name, alias.as_deref())
        }
        _ => None,
    }
}

/// Build the offline model metadata list for `models --json`.
#[must_use]
pub fn models_summary() -> Vec<DriverModelSummary> {
    MODELS
        .iter()
        .map(|spec| DriverModelSummary {
            driver_id: VENDOR_ID.to_owned(),
            vendor: VENDOR_ID.to_owned(),
            slug: spec.slug.to_owned(),
            display_name: spec.display_name.to_owned(),
            kind: spec.kind,
            transports: spec
                .transports
                .iter()
                .map(|entry| (*entry).to_owned())
                .collect(),
            supports_mode_dry_run: spec.mode_dry_run_supported,
            modes: Vec::new(),
            note: Some(spec.note.to_owned()),
        })
        .collect()
}
