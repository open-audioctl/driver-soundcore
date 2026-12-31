//! Pure-Rust ATT-over-BR/EDR diagnostic prober for Soundcore VR P10.
//!
//! Operates exclusively over [`AttConnector`], [`AttChannel`], and [`Clock`] from
//! `open-audioctl-transport` (L2CAP PSM `31`).
//!
//! Safety invariants:
//! - Read-only by default (`enable_notify = false`): zero ATT write PDUs are sent.
//! - When `enable_notify = true` is explicitly requested, only the single documented GATT CCCD
//!   write (`0x0020 = [0x01, 0x00]`) is issued before passively listening for notifications.
//! - Vendor mode-control commands are never sent (`safe_to_write` is always `false`).
//! - Bluetooth MAC addresses are always redacted to `"[redacted]"` in [`AttProbeReport`].

use std::fmt::{self, Write as _};
use std::time::Duration;

use open_audioctl_transport::{AttChannel, AttConnector, Clock, TransportError};
use serde::{Deserialize, Serialize};

use crate::models::{VENDOR_ID, VR_P10_MODEL_SLUG};

/// Fixed Bluetooth L2CAP PSM for ATT over BR/EDR.
pub const ATT_L2CAP_PSM: u16 = 31;

/// Documented GATT Client Characteristic Configuration Descriptor (CCCD) handle for RX notify.
pub const CCCD_NOTIFY_HANDLE: u16 = 0x0020;

/// Standard GATT CCCD payload enabling notifications (`0x0001` little-endian).
pub const CCCD_ENABLE_NOTIFY: [u8; 2] = [0x01, 0x00];

/// Redacted address placeholder emitted in every [`AttProbeReport`].
pub const REDACTED_ADDRESS: &str = "[redacted]";

/// Default per-request ATT receive timeout.
pub const DEFAULT_ATT_REQUEST_TIMEOUT: Duration = Duration::from_secs(2);

/// Inter-read pacing delay matching the original VR P10 ATT diagnostic probe.
pub const READ_INTER_VALUE_DELAY: Duration = Duration::from_millis(30);

/// Maximum permitted passive notification listen duration in milliseconds.
pub const MAX_LISTEN_MS: u64 = 30_000;

/// Standard listen duration presets offered by the driver action (`1 s`, `3 s`, `5 s`).
pub const ALLOWED_NOTIFY_LISTEN_MS: &[u64] = &[1_000, 3_000, 5_000];

const MAX_ATT_NOTIFICATIONS: usize = 256;

const ATT_OP_ERROR_RSP: u8 = 0x01;
const ATT_OP_FIND_INFO_REQ: u8 = 0x04;
const ATT_OP_READ_BY_TYPE_REQ: u8 = 0x08;
const ATT_OP_READ_BY_TYPE_RSP: u8 = 0x09;
const ATT_OP_READ_REQ: u8 = 0x0a;
const ATT_OP_READ_BY_GROUP_TYPE_REQ: u8 = 0x10;
const ATT_OP_READ_BY_GROUP_TYPE_RSP: u8 = 0x11;
const ATT_OP_WRITE_REQ: u8 = 0x12;

const UUID_PRIMARY_SERVICE: u16 = 0x2800;
const UUID_CHARACTERISTIC: u16 = 0x2803;
const CHAR_PROP_READ: u8 = 0x02;

/// Error returned by the Soundcore ATT diagnostic protocol implementation.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum SoundcoreProtocolError {
    /// Underlying ATT/L2CAP transport error.
    Transport(TransportError),
    /// Invalid probe parameter (for example excessive `listen_ms`).
    InvalidArgs(String),
    /// Peer returned an unexpected ATT opcode for the active discovery stage.
    UnexpectedResponse {
        /// Discovery stage name (`"primary-service"` or `"characteristic"`).
        stage: &'static str,
        /// Space-separated lowercase hex dump of the unexpected PDU.
        response_hex: String,
    },
    /// Peer returned a truncated or non-advancing ATT discovery PDU.
    MalformedResponse {
        /// Discovery stage name.
        stage: &'static str,
        /// Short technical explanation.
        reason: &'static str,
    },
}

impl fmt::Display for SoundcoreProtocolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Transport(err) => write!(f, "soundcore att transport error: {err}"),
            Self::InvalidArgs(msg) => write!(f, "invalid soundcore att probe argument: {msg}"),
            Self::UnexpectedResponse {
                stage,
                response_hex,
            } => write!(f, "unexpected {stage} response: {response_hex}"),
            Self::MalformedResponse { stage, reason } => {
                write!(f, "malformed {stage} response: {reason}")
            }
        }
    }
}

impl std::error::Error for SoundcoreProtocolError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Transport(err) => Some(err),
            Self::InvalidArgs(_)
            | Self::UnexpectedResponse { .. }
            | Self::MalformedResponse { .. } => None,
        }
    }
}

impl From<TransportError> for SoundcoreProtocolError {
    fn from(value: TransportError) -> Self {
        Self::Transport(value)
    }
}

/// Configuration for [`probe_att`] and [`probe_att_channel`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AttProbeOptions {
    /// When `false` (default), strictly read-only discovery/read; when `true`, performs the
    /// single documented CCCD write (`0x0020 = [0x01, 0x00]`) and listens for notifications.
    pub enable_notify: bool,
    /// Passive notification listen window in milliseconds (used only when `enable_notify == true`).
    pub listen_ms: u64,
    /// Per-request ATT receive timeout.
    pub request_timeout: Duration,
}

impl Default for AttProbeOptions {
    fn default() -> Self {
        Self::read_only()
    }
}

impl AttProbeOptions {
    /// Create strictly read-only ATT discovery/read probe options (zero writes).
    #[must_use]
    pub const fn read_only() -> Self {
        Self {
            enable_notify: false,
            listen_ms: 0,
            request_timeout: DEFAULT_ATT_REQUEST_TIMEOUT,
        }
    }

    /// Create probe options that explicitly enable notifications via CCCD `0x0020 = [0x01, 0x00]`
    /// and passively listen for `listen_ms` milliseconds.
    #[must_use]
    pub const fn with_notify(listen_ms: u64) -> Self {
        Self {
            enable_notify: true,
            listen_ms,
            request_timeout: DEFAULT_ATT_REQUEST_TIMEOUT,
        }
    }
}

/// Discovered GATT primary service handle range and UUID.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttService {
    /// Inclusive start attribute handle.
    pub start: u16,
    /// Inclusive end attribute handle.
    pub end: u16,
    /// Formatted 128-bit UUID string (or hex fallback for non-standard lengths).
    pub uuid: String,
}

/// Discovered GATT characteristic declaration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttCharacteristic {
    /// Owning primary service UUID.
    pub service_uuid: String,
    /// Declaration attribute handle.
    pub decl_handle: u16,
    /// Characteristic value attribute handle.
    pub value_handle: u16,
    /// GATT characteristic properties bitmask.
    pub properties: u8,
    /// Characteristic UUID string.
    pub uuid: String,
}

/// Captured ATT Read Request response for one readable characteristic.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttReadValue {
    /// Characteristic value handle read.
    pub handle: u16,
    /// Characteristic UUID string.
    pub uuid: String,
    /// Space-separated hex response PDU, or `None` on timeout.
    pub response_hex: Option<String>,
}

/// Captured ATT Find Information response for descriptors following a characteristic value handle.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttDescriptorProbe {
    /// Preceding characteristic value handle.
    pub after_value_handle: u16,
    /// Inclusive descriptor search start handle.
    pub start: u16,
    /// Inclusive descriptor search end handle.
    pub end: u16,
    /// Space-separated hex response PDU, or `None` on timeout.
    pub response_hex: Option<String>,
}

/// Result of an explicit CCCD notification enable write (`0x0020 = [0x01, 0x00]`) and listen phase.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttNotifySetup {
    /// CCCD handle written (always [`CCCD_NOTIFY_HANDLE`] = `0x0020`).
    pub cccd_handle: u16,
    /// Hex representation of written CCCD value (always `"01 00"`).
    pub write_hex: String,
    /// Hex response to the ATT Write Request, or `None` on timeout.
    pub response_hex: Option<String>,
    /// Passive notifications captured during the listen window (hex strings).
    pub notifications: Vec<String>,
}

/// Complete redacted ATT-over-BR/EDR diagnostic report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttProbeReport {
    /// Vendor slug (`"soundcore"`).
    pub vendor: String,
    /// Model slug (`"vr-p10"`).
    pub model: String,
    /// Transport identifier (`"att-over-br-edr"`).
    pub transport: String,
    /// Always [`REDACTED_ADDRESS`] (`"[redacted]"`).
    pub address: String,
    /// L2CAP PSM used (`31`).
    pub psm: u16,
    /// Always `false` — safe vendor mode-write layout is unknown.
    pub safe_to_write: bool,
    /// Discovered primary services.
    pub services: Vec<AttService>,
    /// Discovered characteristics across all primary services.
    pub characteristics: Vec<AttCharacteristic>,
    /// Read responses from readable characteristics.
    pub read_values: Vec<AttReadValue>,
    /// Descriptor discovery probes.
    pub descriptors: Vec<AttDescriptorProbe>,
    /// Explicit CCCD notification setup result, or `None` in read-only mode.
    pub notify_setup: Option<AttNotifySetup>,
}

impl AttProbeReport {
    /// Serialize this redacted diagnostic report as pretty-printed JSON.
    ///
    /// # Errors
    ///
    /// Returns [`serde_json::Error`] if serialization fails.
    pub fn to_json_pretty(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }
}

/// Format bytes as lowercase space-separated hex (for example `[0x01, 0x00]` → `"01 00"`).
#[must_use]
pub fn format_hex(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        return String::new();
    }
    let mut out = String::with_capacity(bytes.len() * 3 - 1);
    for (idx, byte) in bytes.iter().enumerate() {
        if idx > 0 {
            out.push(' ');
        }
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// Format a little-endian 16-bit or 128-bit ATT UUID slice into canonical dashed UUID text.
#[must_use]
pub fn format_att_uuid(data: &[u8]) -> String {
    if data.len() == 2 {
        let short = u16::from_le_bytes([data[0], data[1]]);
        return format!("0000{short:04x}-0000-1000-8000-00805f9b34fb");
    }
    if data.len() == 16 {
        return format!(
            "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
            data[15],
            data[14],
            data[13],
            data[12],
            data[11],
            data[10],
            data[9],
            data[8],
            data[7],
            data[6],
            data[5],
            data[4],
            data[3],
            data[2],
            data[1],
            data[0],
        );
    }
    format_hex(data)
}

async fn att_request(
    channel: &mut dyn AttChannel,
    payload: &[u8],
    timeout: Duration,
) -> Result<Option<Vec<u8>>, SoundcoreProtocolError> {
    channel.send(payload).await?;
    match channel.recv(timeout).await {
        Ok(resp) => Ok(Some(resp)),
        Err(TransportError::Timeout(_)) => Ok(None),
        Err(err) => Err(SoundcoreProtocolError::Transport(err)),
    }
}

/// Discover all GATT primary services over `channel` using ATT Read By Group Type (`0x10`).
///
/// # Errors
///
/// Returns [`SoundcoreProtocolError`] if the transport fails or the peer sends an unexpected or
/// malformed ATT PDU.
pub async fn discover_primary(
    channel: &mut dyn AttChannel,
    timeout: Duration,
) -> Result<Vec<AttService>, SoundcoreProtocolError> {
    let mut services = Vec::new();
    let mut start: u16 = 0x0001;

    loop {
        let mut req = [0_u8; 7];
        req[0] = ATT_OP_READ_BY_GROUP_TYPE_REQ;
        req[1..3].copy_from_slice(&start.to_le_bytes());
        req[3..5].copy_from_slice(&u16::MAX.to_le_bytes());
        req[5..7].copy_from_slice(&UUID_PRIMARY_SERVICE.to_le_bytes());

        let Some(resp) = att_request(channel, &req, timeout).await? else {
            break;
        };
        let Some(&opcode) = resp.first() else {
            break;
        };
        if opcode == ATT_OP_ERROR_RSP {
            break;
        }
        if opcode != ATT_OP_READ_BY_GROUP_TYPE_RSP {
            return Err(SoundcoreProtocolError::UnexpectedResponse {
                stage: "primary-service",
                response_hex: format_hex(&resp),
            });
        }
        if resp.len() < 2 {
            return Err(SoundcoreProtocolError::MalformedResponse {
                stage: "primary-service",
                reason: "missing attribute data length byte",
            });
        }
        let entry_len = usize::from(resp[1]);
        if entry_len < 6 {
            return Err(SoundcoreProtocolError::MalformedResponse {
                stage: "primary-service",
                reason: "entry length smaller than minimum 6 bytes",
            });
        }
        let data = &resp[2..];
        if data.len() < entry_len {
            break;
        }

        let mut max_end: Option<u16> = None;
        for entry in data.chunks_exact(entry_len) {
            let start_handle = u16::from_le_bytes([entry[0], entry[1]]);
            let end_handle = u16::from_le_bytes([entry[2], entry[3]]);
            services.push(AttService {
                start: start_handle,
                end: end_handle,
                uuid: format_att_uuid(&entry[4..]),
            });
            max_end = Some(max_end.map_or(end_handle, |prev| prev.max(end_handle)));
        }

        let Some(last_end) = max_end else {
            break;
        };
        if last_end == u16::MAX || last_end < start {
            break;
        }
        start = last_end + 1;
    }

    Ok(services)
}

/// Discover GATT characteristics inside each service using ATT Read By Type (`0x08`).
///
/// # Errors
///
/// Returns [`SoundcoreProtocolError`] if the transport fails or the peer returns an unexpected or
/// malformed ATT PDU.
pub async fn discover_chars(
    channel: &mut dyn AttChannel,
    services: &[AttService],
    timeout: Duration,
) -> Result<Vec<AttCharacteristic>, SoundcoreProtocolError> {
    let mut chars = Vec::new();

    for service in services {
        let mut pos = service.start;
        while pos <= service.end {
            let mut req = [0_u8; 7];
            req[0] = ATT_OP_READ_BY_TYPE_REQ;
            req[1..3].copy_from_slice(&pos.to_le_bytes());
            req[3..5].copy_from_slice(&service.end.to_le_bytes());
            req[5..7].copy_from_slice(&UUID_CHARACTERISTIC.to_le_bytes());

            let Some(resp) = att_request(channel, &req, timeout).await? else {
                break;
            };
            let Some(&opcode) = resp.first() else {
                break;
            };
            if opcode == ATT_OP_ERROR_RSP {
                break;
            }
            if opcode != ATT_OP_READ_BY_TYPE_RSP {
                return Err(SoundcoreProtocolError::UnexpectedResponse {
                    stage: "characteristic",
                    response_hex: format_hex(&resp),
                });
            }
            if resp.len() < 2 {
                return Err(SoundcoreProtocolError::MalformedResponse {
                    stage: "characteristic",
                    reason: "missing attribute data length byte",
                });
            }
            let entry_len = usize::from(resp[1]);
            if entry_len < 7 {
                return Err(SoundcoreProtocolError::MalformedResponse {
                    stage: "characteristic",
                    reason: "entry length smaller than minimum 7 bytes",
                });
            }
            let data = &resp[2..];
            if data.len() < entry_len {
                break;
            }

            let mut max_decl: Option<u16> = None;
            for entry in data.chunks_exact(entry_len) {
                let decl_handle = u16::from_le_bytes([entry[0], entry[1]]);
                let properties = entry[2];
                let value_handle = u16::from_le_bytes([entry[3], entry[4]]);
                chars.push(AttCharacteristic {
                    service_uuid: service.uuid.clone(),
                    decl_handle,
                    value_handle,
                    properties,
                    uuid: format_att_uuid(&entry[5..]),
                });
                max_decl = Some(max_decl.map_or(decl_handle, |prev| prev.max(decl_handle)));
            }

            let Some(last_decl) = max_decl else {
                break;
            };
            if last_decl == u16::MAX || last_decl < pos {
                break;
            }
            pos = last_decl + 1;
        }
    }

    Ok(chars)
}

/// Read every characteristic that advertises the GATT Read property (`0x02`).
///
/// # Errors
///
/// Returns [`SoundcoreProtocolError`] on non-timeout ATT transport errors.
pub async fn read_values(
    channel: &mut dyn AttChannel,
    clock: &dyn Clock,
    chars: &[AttCharacteristic],
    timeout: Duration,
) -> Result<Vec<AttReadValue>, SoundcoreProtocolError> {
    let mut values = Vec::new();
    for ch in chars {
        if (ch.properties & CHAR_PROP_READ) == 0 {
            continue;
        }
        let mut req = [0_u8; 3];
        req[0] = ATT_OP_READ_REQ;
        req[1..3].copy_from_slice(&ch.value_handle.to_le_bytes());

        let resp = att_request(channel, &req, timeout).await?;
        values.push(AttReadValue {
            handle: ch.value_handle,
            uuid: ch.uuid.clone(),
            response_hex: resp.as_deref().map(format_hex),
        });
        clock.sleep(READ_INTER_VALUE_DELAY).await;
    }
    Ok(values)
}

/// Compute `(value_handle, start_handle, end_handle)` descriptor discovery ranges.
#[must_use]
pub fn descriptor_ranges(
    chars: &[AttCharacteristic],
    services: &[AttService],
) -> Vec<(u16, u16, u16)> {
    let mut ranges = Vec::new();
    for (idx, ch) in chars.iter().enumerate() {
        let end = if let Some(next) = chars.get(idx + 1) {
            next.decl_handle.saturating_sub(1)
        } else {
            services
                .iter()
                .find(|svc| svc.start <= ch.decl_handle && ch.decl_handle <= svc.end)
                .map_or(ch.value_handle, |svc| svc.end)
        };
        if let Some(start) = ch.value_handle.checked_add(1)
            && start <= end
        {
            ranges.push((ch.value_handle, start, end));
        }
    }
    ranges
}

/// Probe GATT descriptors using ATT Find Information (`0x04`).
///
/// # Errors
///
/// Returns [`SoundcoreProtocolError`] on non-timeout ATT transport errors.
pub async fn discover_descriptors(
    channel: &mut dyn AttChannel,
    chars: &[AttCharacteristic],
    services: &[AttService],
    timeout: Duration,
) -> Result<Vec<AttDescriptorProbe>, SoundcoreProtocolError> {
    let mut descriptors = Vec::new();
    for (value_handle, start, end) in descriptor_ranges(chars, services) {
        let mut req = [0_u8; 5];
        req[0] = ATT_OP_FIND_INFO_REQ;
        req[1..3].copy_from_slice(&start.to_le_bytes());
        req[3..5].copy_from_slice(&end.to_le_bytes());

        let resp = att_request(channel, &req, timeout).await?;
        descriptors.push(AttDescriptorProbe {
            after_value_handle: value_handle,
            start,
            end,
            response_hex: resp.as_deref().map(format_hex),
        });
    }
    Ok(descriptors)
}

/// Perform the single documented CCCD write (`0x0020 = [0x01, 0x00]`) and passively collect
/// notifications for up to `listen_ms` milliseconds.
///
/// Never sends vendor mode commands.
///
/// # Errors
///
/// Returns [`SoundcoreProtocolError::InvalidArgs`] if `listen_ms > MAX_LISTEN_MS`, or
/// [`SoundcoreProtocolError::Transport`] on non-timeout transport failures.
pub async fn enable_notify(
    channel: &mut dyn AttChannel,
    clock: &dyn Clock,
    listen_ms: u64,
    timeout: Duration,
) -> Result<AttNotifySetup, SoundcoreProtocolError> {
    if listen_ms > MAX_LISTEN_MS {
        return Err(SoundcoreProtocolError::InvalidArgs(format!(
            "listen_ms {listen_ms} exceeds maximum {MAX_LISTEN_MS}"
        )));
    }

    let mut req = [0_u8; 5];
    req[0] = ATT_OP_WRITE_REQ;
    req[1..3].copy_from_slice(&CCCD_NOTIFY_HANDLE.to_le_bytes());
    req[3..5].copy_from_slice(&CCCD_ENABLE_NOTIFY);

    let response = att_request(channel, &req, timeout).await?;
    let mut notifications = Vec::new();

    if listen_ms > 0 {
        let deadline = clock.now() + Duration::from_millis(listen_ms);
        while notifications.len() < MAX_ATT_NOTIFICATIONS {
            let Some(remaining) = deadline.checked_duration_since(clock.now()) else {
                break;
            };
            if remaining.is_zero() {
                break;
            }
            match channel.recv(remaining).await {
                Ok(data) => notifications.push(format_hex(&data)),
                Err(TransportError::Timeout(_)) => break,
                Err(err) => return Err(SoundcoreProtocolError::Transport(err)),
            }
        }
    }

    Ok(AttNotifySetup {
        cccd_handle: CCCD_NOTIFY_HANDLE,
        write_hex: format_hex(&CCCD_ENABLE_NOTIFY),
        response_hex: response.as_deref().map(format_hex),
        notifications,
    })
}

/// Run the VR P10 ATT-over-BR/EDR diagnostic sequence on an already-open [`AttChannel`].
///
/// # Errors
///
/// Returns [`SoundcoreProtocolError`] if options are invalid, the channel fails, or the peer
/// sends unexpected ATT responses.
pub async fn probe_att_channel(
    channel: &mut dyn AttChannel,
    clock: &dyn Clock,
    options: AttProbeOptions,
) -> Result<AttProbeReport, SoundcoreProtocolError> {
    if options.enable_notify && options.listen_ms > MAX_LISTEN_MS {
        return Err(SoundcoreProtocolError::InvalidArgs(format!(
            "listen_ms {} exceeds maximum {MAX_LISTEN_MS}",
            options.listen_ms
        )));
    }

    let services = discover_primary(channel, options.request_timeout).await?;
    let characteristics = discover_chars(channel, &services, options.request_timeout).await?;
    let read_values =
        read_values(channel, clock, &characteristics, options.request_timeout).await?;
    let descriptors = discover_descriptors(
        channel,
        &characteristics,
        &services,
        options.request_timeout,
    )
    .await?;
    let notify_setup = if options.enable_notify {
        Some(enable_notify(channel, clock, options.listen_ms, options.request_timeout).await?)
    } else {
        None
    };

    Ok(AttProbeReport {
        vendor: VENDOR_ID.to_owned(),
        model: VR_P10_MODEL_SLUG.to_owned(),
        transport: "att-over-br-edr".to_owned(),
        address: REDACTED_ADDRESS.to_owned(),
        psm: ATT_L2CAP_PSM,
        safe_to_write: false,
        services,
        characteristics,
        read_values,
        descriptors,
        notify_setup,
    })
}

/// Connect to `address` over L2CAP PSM `31` via `connector` and execute the VR P10 ATT diagnostic
/// probe.
///
/// The returned [`AttProbeReport`] always sets `address = "[redacted]"` and `safe_to_write = false`.
///
/// # Errors
///
/// Returns [`SoundcoreProtocolError`] if connection, options validation, or ATT exchange fails.
pub async fn probe_att(
    connector: &dyn AttConnector,
    clock: &dyn Clock,
    address: &str,
    options: AttProbeOptions,
) -> Result<AttProbeReport, SoundcoreProtocolError> {
    if address.trim().is_empty() {
        return Err(SoundcoreProtocolError::InvalidArgs(
            "bluetooth address must not be empty".to_owned(),
        ));
    }
    if options.enable_notify && options.listen_ms > MAX_LISTEN_MS {
        return Err(SoundcoreProtocolError::InvalidArgs(format!(
            "listen_ms {} exceeds maximum {MAX_LISTEN_MS}",
            options.listen_ms
        )));
    }

    let mut channel = connector.connect(address, ATT_L2CAP_PSM).await?;
    probe_att_channel(&mut *channel, clock, options).await
}
