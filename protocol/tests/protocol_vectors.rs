//! Wire-vector and model-matching tests for `open-audioctl-soundcore`.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use open_audioctl_contract::{DeviceKind, DiscoveredDevice, DiscoveredTransport};
use open_audioctl_soundcore::{
    ATT_L2CAP_PSM, AttProbeOptions, CCCD_ENABLE_NOTIFY, CCCD_NOTIFY_HANDLE, REDACTED_ADDRESS,
    SoundcoreProtocolError, VR_P10_DONGLE_PID, VR_P10_DONGLE_VID, format_att_uuid, format_hex,
    matches_bluetooth_name, matches_candidate, matches_usb_dongle, models_summary, probe_att,
    probe_att_channel,
};
use open_audioctl_transport::mock::{MockAttChannel, MockAttConnector, MockClock};
use open_audioctl_transport::{AttChannel, AttConnector, BoxFuture, TransportError};

struct RecordingAttConnector {
    connect_calls: Arc<Mutex<Vec<(String, u16)>>>,
    inner: MockAttConnector,
}

impl AttConnector for RecordingAttConnector {
    fn connect<'a>(
        &'a self,
        address: &'a str,
        psm: u16,
    ) -> BoxFuture<'a, Result<Box<dyn AttChannel>, TransportError>> {
        if let Ok(mut guard) = self.connect_calls.lock() {
            guard.push((address.to_owned(), psm));
        }
        self.inner.connect(address, psm)
    }
}

fn build_sample_att_channel(include_notify_flow: bool) -> MockAttChannel {
    let mut channel = MockAttChannel::default();

    // 1. Primary service discovery (0x10 -> 0x11): one 16-bit UUID service 0x8880 (handles 0x0010..=0x0022).
    channel.push_inbound(vec![
        0x11, 0x06, // opcode=0x11, entry_len=6
        0x10, 0x00, // start=0x0010
        0x22, 0x00, // end=0x0022
        0x80, 0x88, // uuid=0x8880
    ]);
    // End of primary services: ATT Error Response (Attribute Not Found).
    channel.push_inbound(vec![0x01, 0x10, 0x23, 0x00, 0x0a]);

    // 2. Characteristic discovery (0x08 -> 0x09):
    //    - readable characteristic at decl=0x0011, props=0x02 (Read), value=0x0012, uuid=0x2a00
    //    - notify characteristic at decl=0x001e, props=0x10 (Notify), value=0x001f, uuid=0x8888
    channel.push_inbound(vec![
        0x09, 0x07, // opcode=0x09, entry_len=7
        0x11, 0x00, 0x02, 0x12, 0x00, 0x00, 0x2a, // decl 0x0011, Read, val 0x0012, 0x2a00
        0x1e, 0x00, 0x10, 0x1f, 0x00, 0x88, 0x88, // decl 0x001e, Notify, val 0x001f, 0x8888
    ]);
    // End of characteristic discovery inside service 0x0010..=0x0022.
    channel.push_inbound(vec![0x01, 0x08, 0x1f, 0x00, 0x0a]);

    // 3. Read value for handle 0x0012 (0x0a -> 0x0b "VRP10").
    channel.push_inbound(vec![0x0b, b'V', b'R', b'P', b'1', b'0']);

    // 4. Descriptor discovery for ranges:
    //    - after value 0x0012: 0x0013..=0x001d -> Error Not Found
    //    - after value 0x001f: 0x0020..=0x0022 -> Find Info Response with CCCD 0x2902 at handle 0x0020
    channel.push_inbound(vec![0x01, 0x04, 0x13, 0x00, 0x0a]);
    channel.push_inbound(vec![0x05, 0x01, 0x20, 0x00, 0x02, 0x29]);

    if include_notify_flow {
        // 5. Write Response (0x13) for CCCD handle 0x0020 = [0x01, 0x00].
        channel.push_inbound(vec![0x13]);
        // 6. One passive ATT Handle Value Notification (0x1b) from handle 0x001f.
        channel.push_inbound(vec![0x1b, 0x1f, 0x00, 0xaa, 0x55]);
    }

    channel
}

#[tokio::test]
async fn read_only_probe_sends_zero_write_pdus_and_discovers_attributes() {
    let mut channel = build_sample_att_channel(false);
    let clock = MockClock::new();

    let report = probe_att_channel(&mut channel, &clock, AttProbeOptions::read_only())
        .await
        .expect("read-only ATT probe must succeed");

    assert_eq!(report.vendor, "soundcore");
    assert_eq!(report.model, "vr-p10");
    assert_eq!(report.transport, "att-over-br-edr");
    assert_eq!(report.address, REDACTED_ADDRESS);
    assert_eq!(report.psm, ATT_L2CAP_PSM);
    assert!(!report.safe_to_write);
    assert!(report.notify_setup.is_none());

    assert_eq!(report.services.len(), 1);
    assert_eq!(
        report.services[0].uuid,
        "00008880-0000-1000-8000-00805f9b34fb"
    );
    assert_eq!(report.characteristics.len(), 2);
    assert_eq!(report.read_values.len(), 1);
    assert_eq!(report.read_values[0].handle, 0x0012);
    assert_eq!(
        report.read_values[0].response_hex.as_deref(),
        Some("0b 56 52 50 31 30")
    );
    assert_eq!(report.descriptors.len(), 2);
    assert_eq!(report.descriptors[1].start, 0x0020);
    assert_eq!(report.descriptors[1].end, 0x0022);

    // Strictly read-only: NO ATT Write Request (0x12) or Write Command (0x52) may be emitted.
    assert!(
        channel
            .outbound()
            .iter()
            .all(|pdu| !matches!(pdu.first().copied(), Some(0x12 | 0x52))),
        "read-only ATT probe must never transmit write PDUs; outbound={:?}",
        channel.outbound()
    );
    assert_eq!(clock.elapsed(), Duration::from_millis(30));
}

#[tokio::test]
async fn probe_only_uses_known_cccd_for_notify_write() {
    let mut channel = build_sample_att_channel(true);
    let clock = MockClock::new();

    let report = probe_att_channel(&mut channel, &clock, AttProbeOptions::with_notify(1_000))
        .await
        .expect("notify ATT probe must succeed");

    let notify = report
        .notify_setup
        .as_ref()
        .expect("notify_setup must be populated when enable_notify=true");
    assert_eq!(notify.cccd_handle, CCCD_NOTIFY_HANDLE);
    assert_eq!(notify.cccd_handle, 0x0020);
    assert_eq!(notify.write_hex, format_hex(&CCCD_ENABLE_NOTIFY));
    assert_eq!(notify.write_hex, "01 00");
    assert_eq!(notify.response_hex.as_deref(), Some("13"));
    assert_eq!(notify.notifications, vec!["1b 1f 00 aa 55".to_owned()]);
    assert!(!report.safe_to_write);

    let write_pdus: Vec<&Vec<u8>> = channel
        .outbound()
        .iter()
        .filter(|pdu| matches!(pdu.first().copied(), Some(0x12 | 0x52)))
        .collect();
    assert_eq!(
        write_pdus,
        vec![&vec![0x12, 0x20, 0x00, 0x01, 0x00]],
        "only the single documented CCCD handle 0x0020=[0x01,0x00] write is permitted"
    );
}

#[tokio::test]
async fn probe_redacts_address_in_output() {
    let mut mock_conn = MockAttConnector::default();
    mock_conn.push_channel(build_sample_att_channel(false));
    let calls = Arc::new(Mutex::new(Vec::new()));
    let connector = RecordingAttConnector {
        connect_calls: Arc::clone(&calls),
        inner: mock_conn,
    };
    let clock = MockClock::new();
    let real_mac = "11:22:33:44:55:66";

    let report = probe_att(&connector, &clock, real_mac, AttProbeOptions::read_only())
        .await
        .expect("probe_att must succeed");
    let json = report.to_json_pretty().expect("serialize AttProbeReport");

    assert_eq!(report.address, "[redacted]");
    assert!(
        json.contains("\"address\": \"[redacted]\""),
        "serialized JSON must contain redacted address placeholder"
    );
    assert!(
        !json.contains(real_mac) && !json.contains(&real_mac.to_ascii_lowercase()),
        "real Bluetooth MAC address must never appear in serialized ATT output"
    );
    assert_eq!(
        calls.lock().expect("calls").as_slice(),
        &[(real_mac.to_owned(), ATT_L2CAP_PSM)]
    );
}

#[tokio::test]
async fn probe_rejects_excessive_listen_window_before_connecting() {
    let connector = MockAttConnector::default();
    let clock = MockClock::new();

    let err = probe_att(
        &connector,
        &clock,
        "AA:BB:CC:DD:EE:FF",
        AttProbeOptions::with_notify(60_000),
    )
    .await
    .expect_err("excessive listen_ms must fail before connecting");

    assert!(matches!(err, SoundcoreProtocolError::InvalidArgs(_)));
}

#[test]
fn vr_p10_dongle_and_bluetooth_matching() {
    assert!(matches_usb_dongle(VR_P10_DONGLE_VID, VR_P10_DONGLE_PID).is_some());
    assert!(matches_usb_dongle(0x1532, 0x0a61).is_none());

    assert!(matches_bluetooth_name("soundcore VR P10", None).is_some());
    assert!(matches_bluetooth_name("Soundcore VR P10", None).is_some());
    assert!(matches_bluetooth_name("Unknown", Some("VR P10")).is_some());
    assert!(matches_bluetooth_name("Soundcore Liberty 4", None).is_none());
    assert!(matches_bluetooth_name("WH-1000XM6", None).is_none());

    let usb_candidate = DiscoveredDevice {
        endpoint_id: "usb:291a:385d:1-4:if0".to_owned(),
        transport: DiscoveredTransport::UsbHid {
            address: "usb:291a:385d:1-4".to_owned(),
            vid: 0x291a,
            pid: 0x385d,
            serial: None,
            sysfs_port: Some("1-4".to_owned()),
            interface_number: Some(0),
            usage_pages: vec![0x000c, 0xff00],
            product: Some("Telink VR P10 Dongle".to_owned()),
            path: None,
        },
    };
    let bt_candidate = DiscoveredDevice {
        endpoint_id: "bt:11:22:33:44:55:66".to_owned(),
        transport: DiscoveredTransport::Bluetooth {
            address: "11:22:33:44:55:66".to_owned(),
            name: "soundcore VR P10".to_owned(),
            alias: None,
            modalias: None,
            uuids: Vec::new(),
            company_ids: Vec::new(),
            connected: true,
            paired: true,
            blocked: false,
            battery_percent: Some(85),
        },
    };

    assert_eq!(
        matches_candidate(&usb_candidate).map(|m| m.slug),
        Some("vr-p10")
    );
    assert_eq!(
        matches_candidate(&bt_candidate).map(|m| m.slug),
        Some("vr-p10")
    );

    let summary = models_summary();
    assert_eq!(summary.len(), 1);
    assert_eq!(summary[0].driver_id, "soundcore");
    assert_eq!(summary[0].slug, "vr-p10");
    assert_eq!(summary[0].kind, DeviceKind::Earbuds);
    assert!(!summary[0].supports_mode_dry_run);
    assert_eq!(summary[0].modes, [] as [String; 0]);
    assert!(
        summary[0]
            .note
            .as_deref()
            .is_some_and(|note| note.contains("Read-only"))
    );
}

#[test]
fn formats_16_bit_and_128_bit_att_uuids() {
    assert_eq!(
        format_att_uuid(&[0x88, 0x88]),
        "00008888-0000-1000-8000-00805f9b34fb"
    );
    let raw_128: [u8; 16] = [
        0xfb, 0x34, 0x9b, 0x5f, 0x80, 0x00, 0x00, 0x80, 0x00, 0x10, 0x00, 0x00, 0x88, 0x88, 0x00,
        0x00,
    ];
    assert_eq!(
        format_att_uuid(&raw_128),
        "00008888-0000-1000-8000-00805f9b34fb"
    );
}
