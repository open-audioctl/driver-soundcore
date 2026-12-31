//! Per-device [`AudioDeviceSession`] implementation for Soundcore VR P10.

use std::collections::BTreeSet;
use std::sync::Arc;

use open_audioctl_contract::{
    ActionInput, AudioDeviceSession, BoxFuture, Confirmation, ContractError, ContractErrorCode,
    ControlValue, DeviceDescriptor, DeviceSnapshot, DiscoveredDevice, DiscoveredTransport,
    EventSink, Locale, LocaleCatalog, MatchedDevice, Metric, ResolvedCatalog, RpcEvent,
    SectionSnapshot, Snapshot, validate,
};
use open_audioctl_soundcore::{
    ALLOWED_NOTIFY_LISTEN_MS, AttProbeOptions, AttProbeReport, SoundcoreProtocolError,
    matches_candidate, probe_att,
};
use open_audioctl_transport::{AttConnector, Clock, TransportError};

#[path = "snapshots.rs"]
mod snapshots;

use crate::i18n;
use snapshots::Snapshots;

#[derive(Debug, Clone, Default)]
struct BluetoothEndpointState {
    address: String,
    connected: bool,
    paired: bool,
    battery_percent: Option<u8>,
}

#[derive(Debug, Clone, Default)]
struct DongleEndpointState {
    vid: u16,
    pid: u16,
    product: Option<String>,
    interfaces: BTreeSet<u8>,
    usage_pages: BTreeSet<u16>,
}

#[derive(Debug, Clone, Default)]
struct EndpointSummary {
    bluetooth: Option<BluetoothEndpointState>,
    dongle: Option<DongleEndpointState>,
}

impl EndpointSummary {
    fn from_candidates(candidates: &[DiscoveredDevice]) -> Self {
        let mut summary = Self::default();
        for candidate in candidates {
            if matches_candidate(candidate).is_none() {
                continue;
            }
            match &candidate.transport {
                DiscoveredTransport::Bluetooth {
                    address,
                    connected,
                    paired,
                    battery_percent,
                    ..
                } => {
                    summary.bluetooth = Some(BluetoothEndpointState {
                        address: address.to_owned(),
                        connected: *connected,
                        paired: *paired,
                        battery_percent: *battery_percent,
                    });
                }
                DiscoveredTransport::UsbHid {
                    vid,
                    pid,
                    interface_number,
                    usage_pages,
                    product,
                    ..
                } => {
                    let entry = summary.dongle.get_or_insert_with(|| DongleEndpointState {
                        vid: *vid,
                        pid: *pid,
                        product: product.as_deref().map(str::to_owned),
                        interfaces: BTreeSet::new(),
                        usage_pages: BTreeSet::new(),
                    });
                    if entry.product.is_none()
                        && let Some(prod) = product.as_deref()
                    {
                        entry.product = Some(prod.to_owned());
                    }
                    if let Some(iface) = interface_number {
                        entry.interfaces.insert(*iface);
                    }
                    entry.usage_pages.extend(usage_pages.iter().copied());
                }
                _ => {}
            }
        }
        summary
    }

    fn bt_connected(&self) -> bool {
        self.bluetooth.as_ref().is_some_and(|bt| bt.connected)
    }

    fn has_dongle(&self) -> bool {
        self.dongle.is_some()
    }

    fn active_bt_address(&self) -> Option<&str> {
        self.bluetooth
            .as_ref()
            .filter(|bt| bt.connected && !bt.address.trim().is_empty())
            .map(|bt| bt.address.as_str())
    }
}

pub(crate) struct SoundcoreSession {
    descriptor: DeviceDescriptor,
    catalog: Arc<LocaleCatalog>,
    att_connector: Arc<dyn AttConnector>,
    clock: Arc<dyn Clock>,
    endpoints: EndpointSummary,
    last_att_probe: Option<AttProbeReport>,
    events: EventSink,
}

impl SoundcoreSession {
    pub(crate) fn new(
        descriptor: DeviceDescriptor,
        catalog: Arc<LocaleCatalog>,
        att_connector: Arc<dyn AttConnector>,
        clock: Arc<dyn Clock>,
        candidates: &[DiscoveredDevice],
        events: EventSink,
    ) -> Self {
        Self {
            descriptor,
            catalog,
            att_connector,
            clock,
            endpoints: EndpointSummary::from_candidates(candidates),
            last_att_probe: None,
            events,
        }
    }
}

impl AudioDeviceSession for SoundcoreSession {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn read_overview<'a>(
        &'a mut self,
        locale: &'a Locale,
    ) -> BoxFuture<'a, Result<DeviceSnapshot, ContractError>> {
        Box::pin(async move {
            let view = self.catalog.for_locale(locale);
            Snapshots(self).build_overview(&view)
        })
    }

    fn read_metrics<'a>(
        &'a mut self,
        locale: &'a Locale,
    ) -> BoxFuture<'a, Result<Vec<Metric>, ContractError>> {
        Box::pin(async move {
            let view = self.catalog.for_locale(locale);
            Snapshots(self).build_metrics(&view)
        })
    }

    fn read_section<'a>(
        &'a mut self,
        section_id: &'a str,
        locale: &'a Locale,
    ) -> BoxFuture<'a, Result<SectionSnapshot, ContractError>> {
        Box::pin(async move {
            let view = self.catalog.for_locale(locale);
            match section_id {
                "diagnostics" => Snapshots(self).build_diagnostics_section(&view),
                "firmware" => Snapshots(self).build_firmware_section(&view),
                _ => Err(ContractError::new(
                    ContractErrorCode::UnknownSection,
                    format!(
                        "{}: {section_id}",
                        i18n::tr(&view, "error.unknown_section")?
                    ),
                )),
            }
        })
    }

    fn set_control<'a>(
        &'a mut self,
        control_id: &'a str,
        value: ControlValue,
        _confirmation: Confirmation,
        locale: &'a Locale,
    ) -> BoxFuture<'a, Result<Snapshot, ContractError>> {
        Box::pin(async move {
            let view = self.catalog.for_locale(locale);
            let Some(control) = Snapshots(self).find_control(control_id, &view)? else {
                return Err(ContractError::new(
                    ContractErrorCode::UnknownControl,
                    format!(
                        "{}: {control_id}",
                        i18n::tr(&view, "error.unknown_control")?
                    ),
                ));
            };

            validate::validate_control_write(&control, &value)?;
            Err(ContractError::read_only(control_id))
        })
    }

    fn invoke_action<'a>(
        &'a mut self,
        action_id: &'a str,
        args: ActionInput,
        confirmation: Confirmation,
        locale: &'a Locale,
    ) -> BoxFuture<'a, Result<Snapshot, ContractError>> {
        Box::pin(async move {
            let view = self.catalog.for_locale(locale);
            let Some(control) = Snapshots(self).find_control(action_id, &view)? else {
                return Err(ContractError::new(
                    ContractErrorCode::UnknownControl,
                    format!("{}: {action_id}", i18n::tr(&view, "error.unknown_action")?),
                ));
            };

            validate::validate_action_input(&control, &args)?;
            if control.confirm.is_some() && !confirmation.is_confirmed() {
                return Err(ContractError::confirmation_required(action_id));
            }

            let options = match action_id {
                "att_probe" => AttProbeOptions::read_only(),
                "att_probe_notify" => {
                    let raw = args.option.as_deref().ok_or_else(|| {
                        ContractError::invalid_args(
                            view.get("error.invalid_listen_ms")
                                .unwrap_or("unsupported ATT notification listen duration"),
                        )
                    })?;
                    let listen_ms = parse_allowed_listen_ms(raw).ok_or_else(|| {
                        ContractError::invalid_args(
                            view.get("error.invalid_listen_ms")
                                .unwrap_or("unsupported ATT notification listen duration"),
                        )
                    })?;
                    AttProbeOptions::with_notify(listen_ms)
                }
                _ => return Err(ContractError::read_only(action_id)),
            };

            let bt_address = self.endpoints.active_bt_address().ok_or_else(|| {
                ContractError::new(
                    ContractErrorCode::PreconditionFailed,
                    view.get("error.att_no_bt")
                        .unwrap_or("bluetooth address is unavailable for ATT diagnostics"),
                )
            })?;

            let report = probe_att(
                self.att_connector.as_ref(),
                self.clock.as_ref(),
                bt_address,
                options,
            )
            .await
            .map_err(|err| map_protocol_error(&err, &view))?;

            self.last_att_probe = Some(report);
            self.events.emit(RpcEvent::section_changed(
                &self.descriptor.id,
                "diagnostics",
            ));
            Ok(Snapshot::section(
                Snapshots(self).build_diagnostics_section(&view)?,
            ))
        })
    }

    fn update_endpoints<'a>(
        &'a mut self,
        device: &'a MatchedDevice,
    ) -> BoxFuture<'a, Result<(), ContractError>> {
        Box::pin(async move {
            self.endpoints = EndpointSummary::from_candidates(&device.candidates);
            self.events
                .emit(RpcEvent::overview_changed(&self.descriptor.id));
            self.events.emit(RpcEvent::section_changed(
                &self.descriptor.id,
                "diagnostics",
            ));
            Ok(())
        })
    }

    fn close(&mut self) -> BoxFuture<'_, ()> {
        Box::pin(async {})
    }
}

fn parse_allowed_listen_ms(raw: &str) -> Option<u64> {
    let parsed: u64 = raw.trim().parse().ok()?;
    ALLOWED_NOTIFY_LISTEN_MS.contains(&parsed).then_some(parsed)
}

fn map_protocol_error(err: &SoundcoreProtocolError, view: &ResolvedCatalog<'_>) -> ContractError {
    match err {
        SoundcoreProtocolError::InvalidArgs(_) => ContractError::invalid_args(
            view.get("error.invalid_listen_ms")
                .unwrap_or("invalid soundcore ATT probe argument"),
        ),
        SoundcoreProtocolError::UnexpectedResponse { .. }
        | SoundcoreProtocolError::MalformedResponse { .. } => ContractError::new(
            ContractErrorCode::ProtocolError,
            view.get("error.att_protocol")
                .unwrap_or("soundcore device returned an unexpected ATT protocol response"),
        ),
        SoundcoreProtocolError::Transport(TransportError::Timeout(_)) => ContractError::new(
            ContractErrorCode::Timeout,
            view.get("error.att_timeout")
                .unwrap_or("soundcore ATT diagnostic request timed out"),
        ),
        SoundcoreProtocolError::Transport(TransportError::Cancelled(_)) => ContractError::new(
            ContractErrorCode::Cancelled,
            view.get("error.att_cancelled")
                .unwrap_or("soundcore ATT diagnostic probe was cancelled"),
        ),
        SoundcoreProtocolError::Transport(_) => ContractError::new(
            ContractErrorCode::TransportError,
            view.get("error.att_transport")
                .unwrap_or("failed to communicate over Bluetooth ATT (L2CAP PSM 31)"),
        ),
        _ => ContractError::new(
            ContractErrorCode::InternalError,
            view.get("error.att_transport")
                .unwrap_or("failed to communicate over Bluetooth ATT (L2CAP PSM 31)"),
        ),
    }
}
