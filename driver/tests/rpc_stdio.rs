//! End-to-end `DriverRpc v1` stdio integration and CLI subcommand tests for
//! `open-audioctl-driver-soundcore`.

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};

use open_audioctl_conformance::{
    validate_device_snapshot_json, validate_metrics_json, validate_rpc_event_json,
    validate_rpc_response_json, validate_section_snapshot_json, verify_stdio_driver_conformance,
};
use open_audioctl_contract::{
    ContractErrorCode, ControlPayload, DiscoveredDevice, DiscoveredTransport, RpcEvent, RpcMethod,
    RpcResponse, RpcResult,
};
use open_audioctl_soundcore::VR_P10_ASSET_ID;
use serde_json::{Value, json};

const MANIFEST_TOML: &str = include_str!("../../manifest.toml");

struct TempFixtureDir(PathBuf);

impl TempFixtureDir {
    fn new(label: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "open-audioctl-soundcore-stdio-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        fs::create_dir_all(&dir).expect("create fixture dir");
        Self(dir)
    }
}

impl Drop for TempFixtureDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn bt_candidate(address: &str) -> DiscoveredDevice {
    DiscoveredDevice {
        endpoint_id: format!("bt:{address}"),
        transport: DiscoveredTransport::Bluetooth {
            address: address.to_owned(),
            name: "soundcore VR P10".to_owned(),
            alias: None,
            modalias: None,
            uuids: Vec::new(),
            company_ids: Vec::new(),
            connected: true,
            paired: true,
            blocked: false,
            battery_percent: Some(74),
        },
    }
}

fn usb_dongle_candidate(port: &str) -> DiscoveredDevice {
    DiscoveredDevice {
        endpoint_id: format!("usb:291a:385d:{port}:if0"),
        transport: DiscoveredTransport::UsbHid {
            address: format!("usb:291a:385d:{port}"),
            vid: 0x291a,
            pid: 0x385d,
            serial: None,
            sysfs_port: Some(port.to_owned()),
            interface_number: Some(0),
            usage_pages: vec![0x000c, 0xff00],
            product: Some("Telink VR P10 Dongle".to_owned()),
            path: None,
        },
    }
}

fn spawn_soundcore_bin(args: &[&str]) -> std::process::Child {
    let bin = env!("CARGO_BIN_EXE_open-audioctl-driver-soundcore");
    Command::new(bin)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn open-audioctl-driver-soundcore")
}

fn call_rpc(
    stdin: &mut impl Write,
    reader: &mut impl BufRead,
    req: &Value,
) -> (RpcResponse, Vec<RpcEvent>) {
    writeln!(stdin, "{req}").expect("write rpc request");
    stdin.flush().expect("flush rpc stdin");

    let mut events = Vec::new();
    loop {
        let mut line = String::new();
        let n = reader.read_line(&mut line).expect("read rpc stdout");
        assert!(n > 0, "driver closed stdout before replying to {req}");
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let val: Value = serde_json::from_str(trimmed).expect("valid json line");
        if val.get("event").is_some() {
            let ev = validate_rpc_event_json(&val).expect("valid RpcEvent");
            events.push(ev);
            continue;
        }
        let resp = validate_rpc_response_json(&val).expect("valid RpcResponse");
        return (resp, events);
    }
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "end-to-end DriverRpc v1 fixture lifecycle checks every method sequentially"
)]
fn driver_binary_speaks_driver_rpc_v1_end_to_end() {
    let fixture_dir = TempFixtureDir::new("e2e");
    let dir_str = fixture_dir.0.to_str().expect("utf8 temp dir");
    let mut child = spawn_soundcore_bin(&["--fixture-dir", dir_str]);
    let mut stdin = child.stdin.take().expect("stdin");
    let mut reader = BufReader::new(child.stdout.take().expect("stdout"));

    // 1. hello
    let (hello_resp, _) = call_rpc(
        &mut stdin,
        &mut reader,
        &json!({"rpcVersion": "1.0", "id": 1, "method": "hello", "params": {}}),
    );
    let RpcResult::Hello(hello) = hello_resp
        .into_result_for(RpcMethod::Hello)
        .expect("hello ok")
    else {
        panic!("expected HelloResult");
    };
    assert_eq!(hello.driver_id, "soundcore");
    assert_eq!(hello.contract_version, "1.0");
    assert_eq!(hello.rpc_version, "1.0");

    // 2. probe combined BT + USB dongle -> 1 bound logical device
    let bt = bt_candidate("11:22:33:44:55:66");
    let usb = usb_dongle_candidate("1-4");
    let (probe_resp, _) = call_rpc(
        &mut stdin,
        &mut reader,
        &json!({
            "rpcVersion": "1.0",
            "id": 2,
            "method": "probe",
            "params": {"candidates": [bt, usb]}
        }),
    );
    let RpcResult::Probe(probed) = probe_resp
        .into_result_for(RpcMethod::Probe)
        .expect("probe ok")
    else {
        panic!("expected ProbeResult");
    };
    assert_eq!(probed.devices.len(), 1);
    assert_eq!(probed.devices[0].endpoint_ids.len(), 2);
    let dev_id = probed.devices[0].descriptor.id.clone();

    // 3. get_overview in ru_RU.UTF-8 and zz_ZZ
    let (ov_ru_resp, _) = call_rpc(
        &mut stdin,
        &mut reader,
        &json!({
            "rpcVersion": "1.0",
            "id": 3,
            "method": "get_overview",
            "params": {"deviceId": dev_id, "locale": "ru_RU.UTF-8"}
        }),
    );
    let ov_ru = validate_device_snapshot_json(ov_ru_resp.result.as_ref().expect("ru overview"))
        .expect("valid ru overview");
    assert_eq!(ov_ru.locale, "ru");
    assert!(!ov_ru.writable);

    let (ov_zz_resp, _) = call_rpc(
        &mut stdin,
        &mut reader,
        &json!({
            "rpcVersion": "1.0",
            "id": 4,
            "method": "get_overview",
            "params": {"deviceId": dev_id, "locale": "zz_ZZ"}
        }),
    );
    let ov_zz = validate_device_snapshot_json(ov_zz_resp.result.as_ref().expect("zz overview"))
        .expect("valid zz overview");
    assert_eq!(ov_zz.locale, "en");
    assert!(!ov_zz.writable);

    // 4. read_metrics
    let (metrics_resp, _) = call_rpc(
        &mut stdin,
        &mut reader,
        &json!({
            "rpcVersion": "1.0",
            "id": 5,
            "method": "read_metrics",
            "params": {"deviceId": dev_id, "locale": "en"}
        }),
    );
    let metrics_arr = metrics_resp
        .result
        .as_ref()
        .expect("metrics result")
        .get("metrics")
        .expect("metrics array");
    let metrics = validate_metrics_json(metrics_arr).expect("valid metrics");
    assert_eq!(metrics.len(), 3); // link, dongle, battery

    // 5. invoke read-only att_probe
    let (probe_act_resp, _) = call_rpc(
        &mut stdin,
        &mut reader,
        &json!({
            "rpcVersion": "1.0",
            "id": 6,
            "method": "invoke_action",
            "params": {
                "deviceId": dev_id,
                "locale": "en",
                "confirmed": false,
                "actionId": "att_probe",
                "args": {}
            }
        }),
    );
    let diag_sec =
        validate_section_snapshot_json(probe_act_resp.result.as_ref().expect("att_probe section"))
            .expect("valid diagnostics section");
    let output_json = find_text(&diag_sec, "att_probe_output");
    assert!(output_json.contains("\"[redacted]\""));
    assert!(!output_json.contains("11:22:33:44:55:66"));

    // 6. att_probe_notify unconfirmed -> CONFIRMATION_REQUIRED
    let (notify_blocked, _) = call_rpc(
        &mut stdin,
        &mut reader,
        &json!({
            "rpcVersion": "1.0",
            "id": 7,
            "method": "invoke_action",
            "params": {
                "deviceId": dev_id,
                "locale": "en",
                "confirmed": false,
                "actionId": "att_probe_notify",
                "args": {"option": "3000"}
            }
        }),
    );
    assert_eq!(
        notify_blocked
            .error
            .expect("unconfirmed notify must fail")
            .code,
        ContractErrorCode::ConfirmationRequired
    );

    // 7. att_probe_notify confirmed with 3000ms -> succeeds with CCCD 0x0020 write
    let (notify_ok, _) = call_rpc(
        &mut stdin,
        &mut reader,
        &json!({
            "rpcVersion": "1.0",
            "id": 8,
            "method": "invoke_action",
            "params": {
                "deviceId": dev_id,
                "locale": "en",
                "confirmed": true,
                "actionId": "att_probe_notify",
                "args": {"option": "3000"}
            }
        }),
    );
    let diag_notify = validate_section_snapshot_json(
        notify_ok.result.as_ref().expect("att_probe_notify section"),
    )
    .expect("valid diagnostics section");
    let notify_json = find_text(&diag_notify, "att_probe_output");
    assert!(notify_json.contains("\"cccd_handle\": 32"));
    assert!(notify_json.contains("1b 1f 00 aa 55"));

    // 8. firmware section + firmware_update rejected with READ_ONLY
    let (fw_sec_resp, _) = call_rpc(
        &mut stdin,
        &mut reader,
        &json!({
            "rpcVersion": "1.0",
            "id": 9,
            "method": "read_section",
            "params": {"deviceId": dev_id, "sectionId": "firmware", "locale": "ru"}
        }),
    );
    let _ = validate_section_snapshot_json(fw_sec_resp.result.as_ref().expect("firmware section"))
        .expect("valid firmware section");

    let (fw_update_resp, _) = call_rpc(
        &mut stdin,
        &mut reader,
        &json!({
            "rpcVersion": "1.0",
            "id": 10,
            "method": "invoke_action",
            "params": {
                "deviceId": dev_id,
                "locale": "en",
                "confirmed": true,
                "actionId": "firmware_update",
                "args": {}
            }
        }),
    );
    assert_eq!(
        fw_update_resp
            .error
            .expect("firmware_update must fail")
            .code,
        ContractErrorCode::ReadOnly
    );

    // 9. get_asset when no local PNG exists -> INVALID_ARGS
    let (asset_missing, _) = call_rpc(
        &mut stdin,
        &mut reader,
        &json!({
            "rpcVersion": "1.0",
            "id": 11,
            "method": "get_asset",
            "params": {"assetId": VR_P10_ASSET_ID}
        }),
    );
    assert_eq!(
        asset_missing.error.expect("missing asset must fail").code,
        ContractErrorCode::InvalidArgs
    );

    // 10. close_session + shutdown
    let (close_resp, _) = call_rpc(
        &mut stdin,
        &mut reader,
        &json!({
            "rpcVersion": "1.0",
            "id": 12,
            "method": "close_session",
            "params": {"deviceId": dev_id}
        }),
    );
    close_resp
        .into_result_for(RpcMethod::CloseSession)
        .expect("close_session ok");

    let (shut_resp, _) = call_rpc(
        &mut stdin,
        &mut reader,
        &json!({"rpcVersion": "1.0", "id": 13, "method": "shutdown", "params": {}}),
    );
    shut_resp
        .into_result_for(RpcMethod::Shutdown)
        .expect("shutdown ok");

    drop(stdin);
    let status = child.wait().expect("wait driver exit");
    assert!(status.success(), "driver must exit 0 after shutdown");
}

#[test]
fn stdio_conformance_harness_passes_against_compiled_binary() {
    let fixture_dir = TempFixtureDir::new("stdio-conformance");
    let bin = std::path::Path::new(env!("CARGO_BIN_EXE_open-audioctl-driver-soundcore"));
    let arg = format!("--fixture-dir={}", fixture_dir.0.display());
    let candidates = vec![
        bt_candidate("11:22:33:44:55:66"),
        usb_dongle_candidate("1-4"),
    ];

    verify_stdio_driver_conformance(MANIFEST_TOML, Some(bin), &[arg], &candidates)
        .expect("stdio binary must pass strict Draft 2020-12 v1 conformance");
}

#[test]
fn models_and_mode_dry_run_cli_subcommands() {
    let bin = env!("CARGO_BIN_EXE_open-audioctl-driver-soundcore");

    let output = Command::new(bin)
        .args(["models", "--json"])
        .output()
        .expect("run models --json");
    assert!(output.status.success());
    let parsed: Value = serde_json::from_slice(&output.stdout).expect("valid models json");
    let arr = parsed.as_array().expect("models array");
    assert_eq!(arr.len(), 1);
    assert_eq!(arr[0]["driverId"], "soundcore");
    assert_eq!(arr[0]["slug"], "vr-p10");
    assert_eq!(arr[0]["supportsModeDryRun"], false);
    serde_json::from_value::<Vec<open_audioctl_contract::DriverModelSummary>>(parsed)
        .expect("shared model summary schema");

    let dry_run = Command::new(bin)
        .args(["mode-dry-run", "vr-p10", "anc"])
        .output()
        .expect("run mode-dry-run");
    assert_eq!(dry_run.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&dry_run.stderr);
    assert!(
        stderr.contains("not supported"),
        "mode-dry-run must report clear unsupported message; stderr={stderr}"
    );
}

fn find_text(sec: &open_audioctl_contract::SectionSnapshot, id: &str) -> String {
    for group in &sec.groups {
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
