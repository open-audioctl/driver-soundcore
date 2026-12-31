//! OS- and runtime-agnostic Soundcore protocol library for `open-audioctl`.
//!
//! This crate contains:
//! - [`models`]: Soundcore VR P10 model specifications, USB dongle and Bluetooth matching, and
//!   offline metadata summaries (`models --json`).
//! - [`protocol`]: Pure-Rust ATT-over-BR/EDR (L2CAP PSM 31) diagnostic prober operating strictly
//!   through `open-audioctl-transport` traits (`AttConnector`, `AttChannel`, `Clock`).
//!
//! Mode control and firmware updates are intentionally not implemented because the VR P10 vendor
//! write protocol and OTA format are unmapped. Diagnostic probing is strictly read-only by default
//! and redacts Bluetooth MAC addresses in all serialized outputs.

pub mod models;
pub mod protocol;

pub use models::{
    MODELS, ModelSpec, VENDOR_ID, VR_P10, VR_P10_ASSET_ID, VR_P10_DONGLE_DISPLAY_NAME,
    VR_P10_DONGLE_PID, VR_P10_DONGLE_VID, VR_P10_MODEL_SLUG, VR_P10_THEME_ICON,
    matches_bluetooth_name, matches_candidate, matches_usb_dongle, models_summary,
};
pub use protocol::{
    ALLOWED_NOTIFY_LISTEN_MS, ATT_L2CAP_PSM, AttCharacteristic, AttDescriptorProbe, AttNotifySetup,
    AttProbeOptions, AttProbeReport, AttReadValue, AttService, CCCD_ENABLE_NOTIFY,
    CCCD_NOTIFY_HANDLE, DEFAULT_ATT_REQUEST_TIMEOUT, MAX_LISTEN_MS, READ_INTER_VALUE_DELAY,
    REDACTED_ADDRESS, SoundcoreProtocolError, descriptor_ranges, discover_chars,
    discover_descriptors, discover_primary, enable_notify, format_att_uuid, format_hex, probe_att,
    probe_att_channel, read_values,
};
