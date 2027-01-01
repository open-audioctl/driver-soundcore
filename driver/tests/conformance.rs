//! Draft 2020-12 v1 conformance, binding, asset, and pre-I/O safety tests for
//! `open-audioctl-driver-soundcore`.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use open_audioctl_conformance::{validate_manifest_toml, verify_driver_conformance};
use open_audioctl_contract::{
    ActionInput, AssetProvider, AudioDeviceDriver, Confirmation, ContractErrorCode, ControlPayload,
    DeviceKind, DiscoveredDevice, DiscoveredTransport, EventSink, Locale, MatchedDevice, Snapshot,
};
use open_audioctl_driver_runtime::MAX_ASSET_BYTES;
use open_audioctl_driver_soundcore::SoundcoreDriver;
use open_audioctl_soundcore::VR_P10_ASSET_ID;
use open_audioctl_transport::mock::{MockAttChannel, MockClock};
use open_audioctl_transport::{AttChannel, AttConnector, BoxFuture, TransportError};

const MANIFEST_TOML: &str = include_str!("../../manifest.toml");

const MINIMAL_PNG: &[u8] = &[
    0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, b'I', b'H', b'D', b'R',
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90, 0x77, 0x53,
    0xde, 0x00, 0x00, 0x00, 0x0c, b'I', b'D', b'A', b'T', 0x08, 0xd7, 0x63, 0xf8, 0xcf, 0xc0, 0x00,
    0x00, 0x03, 0x01, 0x01, 0x00, 0x18, 0xdd, 0x8d, 0xb0, 0x00, 0x00, 0x00, 0x00, b'I', b'E', b'N',
    b'D', 0xae, 0x42, 0x60, 0x82,
];

fn bt_candidate(address: &str, connected: bool) -> DiscoveredDevice {
    DiscoveredDevice {
        endpoint_id: format!("bt:{address}"),
        transport: DiscoveredTransport::Bluetooth {
            address: address.to_owned(),
            name: "soundcore VR P10".to_owned(),
            alias: None,
            modalias: None,
            uuids: Vec::new(),
            company_ids: Vec::new(),
            connected,
            paired: true,
            blocked: false,
            battery_percent: Some(82),
        },
    }
}

fn usb_dongle_candidate(port: &str, interface_number: u8) -> DiscoveredDevice {
    DiscoveredDevice {
        endpoint_id: format!("usb:291a:385d:{port}:if{interface_number}"),
        transport: DiscoveredTransport::UsbHid {
            address: format!("usb:291a:385d:{port}"),
            vid: 0x291a,
            pid: 0x385d,
            serial: None,
            sysfs_port: Some(port.to_owned()),
            interface_number: Some(interface_number),
            usage_pages: vec![0x000c, 0xff00],
            product: Some("Telink VR P10 Dongle".to_owned()),
            path: None,
        },
    }
}

type OutboundHistory = Arc<Mutex<Vec<Vec<Vec<u8>>>>>;

struct SpyAttConnector {
    connect_count: Arc<AtomicUsize>,
    outbound_history: OutboundHistory,
    include_notify_flow: bool,
}

impl SpyAttConnector {
    fn new(include_notify_flow: bool) -> (Self, Arc<AtomicUsize>, OutboundHistory) {
        let connect_count = Arc::new(AtomicUsize::new(0));
        let outbound_history = Arc::new(Mutex::new(Vec::new()));
        (
            Self {
                connect_count: Arc::clone(&connect_count),
                outbound_history: Arc::clone(&outbound_history),
                include_notify_flow,
            },
            connect_count,
            outbound_history,
        )
    }
}

struct RecordingChannel {
    inner: MockAttChannel,
    history: OutboundHistory,
    slot: usize,
}

impl AttChannel for RecordingChannel {
    fn send<'a>(&'a mut self, payload: &'a [u8]) -> BoxFuture<'a, Result<(), TransportError>> {
        if let Ok(mut guard) = self.history.lock()
            && let Some(log) = guard.get_mut(self.slot)
        {
            log.push(payload.to_vec());
        }
        self.inner.send(payload)
    }

    fn recv(
        &mut self,
        timeout: std::time::Duration,
    ) -> BoxFuture<'_, Result<Vec<u8>, TransportError>> {
        self.inner.recv(timeout)
    }
}

impl AttConnector for SpyAttConnector {
    fn connect<'a>(
        &'a self,
        _address: &'a str,
        _psm: u16,
    ) -> BoxFuture<'a, Result<Box<dyn AttChannel>, TransportError>> {
        self.connect_count.fetch_add(1, Ordering::SeqCst);
        let mut ch = MockAttChannel::default();
        ch.push_inbound(vec![0x11, 0x06, 0x10, 0x00, 0x22, 0x00, 0x80, 0x88]);
        ch.push_inbound(vec![0x01, 0x10, 0x23, 0x00, 0x0a]);
        ch.push_inbound(vec![
            0x09, 0x07, 0x11, 0x00, 0x02, 0x12, 0x00, 0x00, 0x2a, 0x1e, 0x00, 0x10, 0x1f, 0x00,
            0x88, 0x88,
        ]);
        ch.push_inbound(vec![0x01, 0x08, 0x1f, 0x00, 0x0a]);
        ch.push_inbound(vec![0x0b, b'V', b'R', b'P', b'1', b'0']);
        ch.push_inbound(vec![0x01, 0x04, 0x13, 0x00, 0x0a]);
        ch.push_inbound(vec![0x05, 0x01, 0x20, 0x00, 0x02, 0x29]);
        if self.include_notify_flow {
            ch.push_inbound(vec![0x13]);
            ch.push_inbound(vec![0x1b, 0x1f, 0x00, 0xde, 0xad]);
        }

        let slot = {
            let mut guard = self.outbound_history.lock().expect("history lock");
            guard.push(Vec::new());
            guard.len() - 1
        };

        let history = Arc::clone(&self.outbound_history);
        Box::pin(async move {
            Ok(Box::new(RecordingChannel {
                inner: ch,
                history,
                slot,
            }) as Box<dyn AttChannel>)
        })
    }
}

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(label: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "open-audioctl-soundcore-test-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        fs::create_dir_all(&dir).expect("create temp test dir");
        Self(dir)
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[tokio::test]
async fn soundcore_driver_passes_strict_v1_conformance_with_combined_bt_and_dongle() {
    let driver = SoundcoreDriver::fixture(None).expect("fixture driver must initialize");
    let candidates = vec![
        bt_candidate("11:22:33:44:55:66", true),
        usb_dongle_candidate("1-4", 0),
        usb_dongle_candidate("1-4", 3),
    ];

    verify_driver_conformance(&driver, MANIFEST_TOML, &candidates)
        .await
        .expect("soundcore driver must pass strict Draft 2020-12 v1 conformance");
}

#[tokio::test]
async fn soundcore_driver_passes_strict_v1_conformance_with_dongle_only() {
    let driver = SoundcoreDriver::fixture(None).expect("fixture driver must initialize");
    let candidates = vec![usb_dongle_candidate("1-4", 0)];

    verify_driver_conformance(&driver, MANIFEST_TOML, &candidates)
        .await
        .expect("dongle-only soundcore session must pass strict Draft 2020-12 v1 conformance");
}

#[test]
fn bluetooth_probe_requires_a_connected_unblocked_device_with_an_exact_original_name() {
    let driver = SoundcoreDriver::fixture(None).expect("driver");
    let manifest = validate_manifest_toml(MANIFEST_TOML).expect("manifest");
    for (name, alias, connected, blocked, expected) in [
        ("VR P10", None, true, false, true),
        ("sOuNdCoRe VR P10  ", None, true, false, true),
        ("VR P100", Some("VR P10"), true, false, false),
        ("soundcore VR P100", None, true, false, false),
        ("soundcore VR P10 Dongle", None, true, false, false),
        ("", Some("soundcore VR P10"), true, false, false),
        ("VR P10", None, false, false, false),
        ("VR P10", None, true, true, false),
    ] {
        let mut candidate = bt_candidate("11:22:33:44:55:66", connected);
        if let DiscoveredTransport::Bluetooth {
            name: original_name,
            alias: device_alias,
            blocked: device_blocked,
            ..
        } = &mut candidate.transport
        {
            *original_name = name.to_owned();
            *device_alias = alias.map(str::to_owned);
            *device_blocked = blocked;
        }
        if expected {
            assert!(manifest.matches(&candidate), "prefilter rejected {name:?}");
        }
        assert_eq!(driver.probe(&candidate).is_some(), expected, "{name:?}");
    }
}

#[test]
fn probe_devices_binds_unambiguous_bt_and_dongle_but_keeps_ambiguous_separate() {
    let driver = SoundcoreDriver::fixture(None).expect("driver");

    // 1 BT + 1 physical USB dongle (2 HID interfaces) -> single logical binding.
    let mut single_bt = bt_candidate("11:22:33:44:55:66", true);
    if let DiscoveredTransport::Bluetooth { name, .. } = &mut single_bt.transport {
        *name = "VR P10".to_owned();
    }
    let dongle_if0 = usb_dongle_candidate("1-4", 0);
    let dongle_if3 = usb_dongle_candidate("1-4", 3);
    let bound = driver.probe_devices(&[single_bt.clone(), dongle_if0.clone(), dongle_if3.clone()]);
    assert_eq!(bound.len(), 1);
    assert_eq!(bound[0].descriptor.kind, DeviceKind::Earbuds);
    assert_eq!(bound[0].endpoint_ids.len(), 3);
    assert!(bound[0].endpoint_ids.contains(&single_bt.endpoint_id));
    assert!(bound[0].endpoint_ids.contains(&dongle_if0.endpoint_id));
    assert!(bound[0].endpoint_ids.contains(&dongle_if3.endpoint_id));

    // 2 BT headsets + 1 dongle -> ambiguous, MUST NOT merge!
    let bt_b = bt_candidate("AA:BB:CC:DD:EE:FF", true);
    let ambiguous = driver.probe_devices(&[single_bt, bt_b, dongle_if0]);
    assert_eq!(ambiguous.len(), 3);
    assert_eq!(
        ambiguous
            .iter()
            .filter(|b| b.descriptor.kind == DeviceKind::Earbuds)
            .count(),
        2
    );
    assert_eq!(
        ambiguous
            .iter()
            .filter(|b| b.descriptor.kind == DeviceKind::Dongle)
            .count(),
        1
    );
}

#[tokio::test]
async fn rejected_and_unconfirmed_actions_never_touch_att_transport_and_firmware_is_readonly() {
    let (spy, connect_count, _history) = SpyAttConnector::new(true);
    let driver = SoundcoreDriver::with_transport(Arc::new(spy), Arc::new(MockClock::new()), None)
        .expect("driver");

    let bt = bt_candidate("11:22:33:44:55:66", true);
    let dongle = usb_dongle_candidate("1-4", 0);
    let bindings = driver.probe_devices(&[bt.clone(), dongle.clone()]);
    let matched = MatchedDevice {
        binding: bindings[0].clone(),
        candidates: vec![bt, dongle],
    };

    let mut session = driver
        .open_session(&matched, EventSink::noop())
        .await
        .expect("open session");
    let en = Locale::english();

    // Opening session and reading overview/metrics performs zero ATT connections.
    let overview = session.read_overview(&en).await.expect("overview");
    assert!(!overview.writable, "VR P10 overview must be read-only");
    let _ = session.read_metrics(&en).await.expect("metrics");
    assert_eq!(connect_count.load(Ordering::SeqCst), 0);

    // Unconfirmed att_probe_notify -> CONFIRMATION_REQUIRED, zero ATT connects.
    let err = session
        .invoke_action(
            "att_probe_notify",
            ActionInput {
                option: Some("3000".to_owned()),
                local_file: None,
            },
            Confirmation::Unconfirmed,
            &en,
        )
        .await
        .expect_err("unconfirmed att_probe_notify must fail");
    assert_eq!(err.code, ContractErrorCode::ConfirmationRequired);

    // Unsupported listen duration -> INVALID_ARGS, zero ATT connects.
    let err = session
        .invoke_action(
            "att_probe_notify",
            ActionInput {
                option: Some("9999".to_owned()),
                local_file: None,
            },
            Confirmation::Confirmed,
            &en,
        )
        .await
        .expect_err("invalid listen option must fail");
    assert_eq!(err.code, ContractErrorCode::InvalidArgs);

    // Firmware update attempt (even confirmed!) -> READ_ONLY, zero ATT connects.
    let err = session
        .invoke_action(
            "firmware_update",
            ActionInput::default(),
            Confirmation::Confirmed,
            &en,
        )
        .await
        .expect_err("firmware_update must be rejected with READ_ONLY");
    assert_eq!(err.code, ContractErrorCode::ReadOnly);

    assert_eq!(
        connect_count.load(Ordering::SeqCst),
        0,
        "no rejected or unconfirmed call may touch ATT transport"
    );

    session.close().await;
}

#[tokio::test]
async fn att_probe_and_confirmed_notify_enforce_cccd_and_redaction() {
    let (spy, connect_count, history) = SpyAttConnector::new(true);
    let driver = SoundcoreDriver::with_transport(Arc::new(spy), Arc::new(MockClock::new()), None)
        .expect("driver");

    let bt = bt_candidate("11:22:33:44:55:66", true);
    let dongle = usb_dongle_candidate("1-4", 0);
    let bindings = driver.probe_devices(&[bt.clone(), dongle.clone()]);
    let matched = MatchedDevice {
        binding: bindings[0].clone(),
        candidates: vec![bt, dongle],
    };

    let mut session = driver
        .open_session(&matched, EventSink::noop())
        .await
        .expect("open session");
    let en = Locale::english();

    // Read-only att_probe succeeds with ZERO write PDUs and redacted MAC.
    let snap = session
        .invoke_action(
            "att_probe",
            ActionInput::default(),
            Confirmation::Unconfirmed,
            &en,
        )
        .await
        .expect("read-only att_probe must succeed");
    assert_eq!(connect_count.load(Ordering::SeqCst), 1);
    {
        let logs = history.lock().expect("history");
        assert!(
            logs[0]
                .iter()
                .all(|pdu| !matches!(pdu.first().copied(), Some(0x12 | 0x52))),
            "read-only att_probe must emit zero write PDUs"
        );
    }
    let output_text = extract_text_control(&snap, "att_probe_output");
    assert!(output_text.contains("\"[redacted]\""));
    assert!(!output_text.contains("11:22:33:44:55:66"));

    // Confirmed att_probe_notify writes ONLY CCCD 0x0020=[0x01,0x00] and captures notifications.
    let snap_notify = session
        .invoke_action(
            "att_probe_notify",
            ActionInput {
                option: Some("1000".to_owned()),
                local_file: None,
            },
            Confirmation::Confirmed,
            &en,
        )
        .await
        .expect("confirmed att_probe_notify must succeed");
    assert_eq!(connect_count.load(Ordering::SeqCst), 2);
    {
        let logs = history.lock().expect("history");
        let writes: Vec<&Vec<u8>> = logs[1]
            .iter()
            .filter(|pdu| matches!(pdu.first().copied(), Some(0x12 | 0x52)))
            .collect();
        assert_eq!(writes, vec![&vec![0x12, 0x20, 0x00, 0x01, 0x00]]);
    }
    let notify_output = extract_text_control(&snap_notify, "att_probe_output");
    assert!(notify_output.contains("\"cccd_handle\": 32"));
    assert!(notify_output.contains("1b 1f 00 de ad"));
    assert!(!notify_output.contains("11:22:33:44:55:66"));

    session.close().await;
}

#[test]
fn local_asset_allowlist_and_size_bounds() {
    let tmp = TempDirGuard::new("assets");
    let bt = bt_candidate("11:22:33:44:55:66", true);

    // 1. Missing file -> visual.asset_id is None and get_asset returns None.
    let driver = SoundcoreDriver::with_transport(
        Arc::new(SpyAttConnector::new(false).0),
        Arc::new(MockClock::new()),
        Some(tmp.0.clone()),
    )
    .expect("driver");
    let desc_missing = driver.probe(&bt).expect("probe");
    assert_eq!(desc_missing.visual.asset_id, None);
    assert!(driver.get_asset(VR_P10_ASSET_ID).is_none());

    // 2. Valid PNG <= 2 MiB -> visual.asset_id is Some("soundcore/vr-p10") and get_asset succeeds.
    let asset_path = tmp.0.join("soundcore").join("vr-p10.png");
    fs::create_dir_all(asset_path.parent().expect("parent")).expect("mkdir");
    fs::write(&asset_path, MINIMAL_PNG).expect("write png");

    let desc_present = driver.probe(&bt).expect("probe");
    assert_eq!(
        desc_present.visual.asset_id.as_deref(),
        Some(VR_P10_ASSET_ID)
    );
    let asset = driver
        .get_asset(VR_P10_ASSET_ID)
        .expect("allowlisted PNG must load");
    assert_eq!(asset.mime_type, "image/png");
    assert_eq!(asset.bytes, MINIMAL_PNG);

    // Unlisted or traversal asset IDs are always rejected.
    assert!(driver.get_asset("../soundcore/vr-p10").is_none());
    assert!(driver.get_asset("soundcore/other").is_none());

    // 3. Non-PNG file rejected.
    fs::write(&asset_path, b"not a png file").expect("write non-png");
    assert_eq!(driver.probe(&bt).expect("probe").visual.asset_id, None);
    assert!(driver.get_asset(VR_P10_ASSET_ID).is_none());

    // 4. Oversized PNG (> 2 MiB) rejected.
    let mut huge = MINIMAL_PNG.to_vec();
    let target_len = MAX_ASSET_BYTES + 16;
    huge.resize(target_len, 0);
    fs::write(&asset_path, &huge).expect("write oversized png");
    assert_eq!(driver.probe(&bt).expect("probe").visual.asset_id, None);
    assert!(driver.get_asset(VR_P10_ASSET_ID).is_none());

    #[cfg(unix)]
    {
        let outside = TempDirGuard::new("outside-assets");
        let outside_png = outside.0.join("escape.png");
        fs::write(&outside_png, MINIMAL_PNG).expect("write PNG outside asset root");
        fs::remove_file(&asset_path).expect("replace oversized file");
        std::os::unix::fs::symlink(outside_png, asset_path).expect("link outside asset root");
        assert_eq!(driver.probe(&bt).expect("probe").visual.asset_id, None);
        assert!(driver.get_asset(VR_P10_ASSET_ID).is_none());
    }
}

fn extract_text_control(snap: &Snapshot, id: &str) -> String {
    let Snapshot::Section(section) = snap else {
        panic!("expected section snapshot");
    };
    for group in &section.groups {
        for ctrl in &group.controls {
            if ctrl.id == id
                && let ControlPayload::Text { value, .. } = &ctrl.payload
            {
                return value.clone();
            }
        }
    }
    panic!("text control {id} not found");
}
