//! Contract snapshots and controls for Soundcore VR P10.

use std::fmt::Write as _;

use open_audioctl_contract::{
    ActionEmphasis, ChoiceOption, ConfirmPrompt, ContractError, ContractErrorCode, Control,
    ControlGroup, ControlPayload, DeviceSnapshot, Metric, MetricKind, MetricState, Notice,
    NoticeAction, ResolvedCatalog, SectionDescriptor, SectionSnapshot, Severity,
};

use super::SoundcoreSession;
use crate::i18n;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TextStyle {
    Plain,
    Monospace,
}

pub(super) struct Snapshots<'a>(pub(super) &'a SoundcoreSession);

impl Snapshots<'_> {
    pub(super) fn build_metrics(
        &self,
        view: &ResolvedCatalog<'_>,
    ) -> Result<Vec<Metric>, ContractError> {
        let mut metrics = Vec::new();
        let bt_connected = self.0.endpoints.bt_connected();
        let has_dongle = self.0.endpoints.has_dongle();

        let (link_value, link_tooltip, link_state) = match (bt_connected, has_dongle) {
            (true, true) => (
                i18n::tr(view, "metric.link.bt_and_dongle")?,
                i18n::tr(view, "metric.link.tooltip.bt_and_dongle")?,
                MetricState::Normal,
            ),
            (true, false) => (
                i18n::tr(view, "metric.link.bt_only")?,
                i18n::tr(view, "metric.link.tooltip.bt_only")?,
                MetricState::Normal,
            ),
            (false, true) => (
                i18n::tr(view, "metric.link.dongle_only")?,
                i18n::tr(view, "metric.link.tooltip.dongle_only")?,
                MetricState::Normal,
            ),
            (false, false) => (
                i18n::tr(view, "metric.link.disconnected")?,
                i18n::tr(view, "metric.link.tooltip.disconnected")?,
                MetricState::Unavailable,
            ),
        };

        metrics.push(Metric {
            id: "link".to_owned(),
            kind: MetricKind::Status,
            short_label: i18n::tr(view, "metric.link.short")?.to_owned(),
            label: i18n::tr(view, "metric.link.label")?.to_owned(),
            value_text: link_value.to_owned(),
            percent: None,
            state: link_state,
            charging: None,
            tooltip: link_tooltip.to_owned(),
        });

        if has_dongle {
            metrics.push(Metric {
                id: "dongle".to_owned(),
                kind: MetricKind::Status,
                short_label: i18n::tr(view, "metric.dongle.short")?.to_owned(),
                label: i18n::tr(view, "metric.dongle.label")?.to_owned(),
                value_text: i18n::tr(view, "metric.dongle.value")?.to_owned(),
                percent: None,
                state: MetricState::Normal,
                charging: None,
                tooltip: i18n::tr(view, "metric.dongle.tooltip")?.to_owned(),
            });
        }

        if let Some(pct) = self
            .0
            .endpoints
            .bluetooth
            .as_ref()
            .and_then(|bt| bt.battery_percent)
        {
            let clamped = pct.min(100);
            metrics.push(Metric {
                id: "battery".to_owned(),
                kind: MetricKind::Battery,
                short_label: i18n::tr(view, "metric.battery.short")?.to_owned(),
                label: i18n::tr(view, "metric.battery.label")?.to_owned(),
                value_text: format!("{clamped}%"),
                percent: Some(clamped),
                state: if clamped <= 20 {
                    MetricState::Low
                } else {
                    MetricState::Normal
                },
                charging: None,
                tooltip: i18n::tr(view, "metric.battery.tooltip")?.to_owned(),
            });
        }

        Ok(metrics)
    }

    pub(super) fn build_overview(
        &self,
        view: &ResolvedCatalog<'_>,
    ) -> Result<DeviceSnapshot, ContractError> {
        let bt_connected = self.0.endpoints.bt_connected();
        let has_dongle = self.0.endpoints.has_dongle();
        let subtitle_key = match (bt_connected, has_dongle) {
            (true, true) => "subtitle.bt_and_dongle",
            (true, false) => "subtitle.bt_only",
            (false, true) => "subtitle.dongle_only",
            (false, false) => "subtitle.disconnected",
        };

        let mut snap = DeviceSnapshot::v1(view.locale_tag(), self.0.descriptor.clone());
        snap.connected = bt_connected || has_dongle;
        snap.writable = false;
        snap.subtitle = Some(i18n::tr(view, subtitle_key)?.to_owned());
        snap.subtitle_section_id = Some("diagnostics".to_owned());
        snap.primary_choice_id = None;
        snap.metrics = self.build_metrics(view)?;
        snap.notices.push(Notice {
            id: "read_only_info".to_owned(),
            severity: Severity::Info,
            category: None,
            text: i18n::tr(view, "notice.readonly.text")?.to_owned(),
            actions: vec![NoticeAction::open_section(
                "diagnostics",
                i18n::tr(view, "notice.readonly.action")?,
            )],
        });
        snap.sections.push(SectionDescriptor {
            id: "diagnostics".to_owned(),
            title: i18n::tr(view, "section.diagnostics.title")?.to_owned(),
            subtitle: i18n::tr(view, "section.diagnostics.subtitle")?.to_owned(),
            icon: "utilities-system-monitor".to_owned(),
            badge: false,
            refresh_action_id: None,
        });
        snap.sections.push(SectionDescriptor {
            id: "firmware".to_owned(),
            title: i18n::tr(view, "section.firmware.title")?.to_owned(),
            subtitle: i18n::tr(view, "section.firmware.subtitle")?.to_owned(),
            icon: "system-software-update".to_owned(),
            badge: false,
            refresh_action_id: None,
        });

        Ok(snap)
    }

    fn build_dongle_status_control(
        &self,
        view: &ResolvedCatalog<'_>,
    ) -> Result<Control, ContractError> {
        let value = match &self.0.endpoints.dongle {
            Some(dongle) => {
                let attached = i18n::tr(view, "control.dongle_status.attached")?;
                match dongle
                    .product
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    Some(product) => format!("{attached} · {product}"),
                    None => attached.to_owned(),
                }
            }
            None => i18n::tr(view, "control.dongle_status.not_attached")?.to_owned(),
        };
        Ok(read_only_text(
            "dongle_status",
            i18n::tr(view, "control.dongle_status.label")?,
            Some(i18n::tr(view, "control.dongle_status.hint")?),
            value,
            TextStyle::Plain,
        ))
    }

    fn build_dongle_usb_id_control(
        &self,
        view: &ResolvedCatalog<'_>,
    ) -> Result<Control, ContractError> {
        let value = match &self.0.endpoints.dongle {
            Some(dongle) => format!("{:04x}:{:04x}", dongle.vid, dongle.pid),
            None => i18n::tr(view, "value.none")?.to_owned(),
        };
        Ok(read_only_text(
            "dongle_usb_id",
            i18n::tr(view, "control.dongle_usb_id.label")?,
            None,
            value,
            TextStyle::Monospace,
        ))
    }

    fn build_dongle_interfaces_control(
        &self,
        view: &ResolvedCatalog<'_>,
    ) -> Result<Control, ContractError> {
        let value = match &self.0.endpoints.dongle {
            Some(dongle) if !dongle.interfaces.is_empty() || !dongle.usage_pages.is_empty() => {
                let mut parts = Vec::new();
                if !dongle.interfaces.is_empty() {
                    let mut buf = String::from("if=");
                    for (idx, iface) in dongle.interfaces.iter().enumerate() {
                        if idx > 0 {
                            buf.push(',');
                        }
                        let _ = write!(buf, "{iface}");
                    }
                    parts.push(buf);
                }
                if !dongle.usage_pages.is_empty() {
                    let mut buf = String::from("usagePages=");
                    for (idx, page) in dongle.usage_pages.iter().enumerate() {
                        if idx > 0 {
                            buf.push(',');
                        }
                        let _ = write!(buf, "0x{page:04x}");
                    }
                    parts.push(buf);
                }
                parts.join(" · ")
            }
            _ => i18n::tr(view, "value.none")?.to_owned(),
        };
        Ok(read_only_text(
            "dongle_interfaces",
            i18n::tr(view, "control.dongle_interfaces.label")?,
            None,
            value,
            TextStyle::Monospace,
        ))
    }

    fn build_bt_transport_control(
        &self,
        view: &ResolvedCatalog<'_>,
    ) -> Result<Control, ContractError> {
        let key = match &self.0.endpoints.bluetooth {
            Some(bt) if bt.connected => "control.bluetooth_transport.connected",
            Some(bt) if bt.paired => "control.bluetooth_transport.paired_disconnected",
            _ => "control.bluetooth_transport.unavailable",
        };
        Ok(read_only_text(
            "bluetooth_transport",
            i18n::tr(view, "control.bluetooth_transport.label")?,
            None,
            i18n::tr(view, key)?.to_owned(),
            TextStyle::Monospace,
        ))
    }

    fn build_att_probe_control(
        &self,
        view: &ResolvedCatalog<'_>,
    ) -> Result<Control, ContractError> {
        let writable = self.0.endpoints.active_bt_address().is_some();
        let disabled_reason = (!writable)
            .then(|| i18n::tr(view, "control.att_probe.disabled_no_bt").map(str::to_owned))
            .transpose()?;
        Ok(Control {
            id: "att_probe".to_owned(),
            label: i18n::tr(view, "control.att_probe.label")?.to_owned(),
            hint: Some(i18n::tr(view, "control.att_probe.hint")?.to_owned()),
            writable,
            disabled_reason,
            confirm: None,
            expects_reconnect: None,
            payload: ControlPayload::Action {
                button_label: i18n::tr(view, "control.att_probe.button")?.to_owned(),
                icon: Some("network-bluetooth".to_owned()),
                emphasis: ActionEmphasis::Normal,
                options: None,
                accepts_local_file: None,
            },
        })
    }

    fn build_att_probe_notify_control(
        &self,
        view: &ResolvedCatalog<'_>,
    ) -> Result<Control, ContractError> {
        let writable = self.0.endpoints.active_bt_address().is_some();
        let disabled_reason = (!writable)
            .then(|| i18n::tr(view, "control.att_probe_notify.disabled_no_bt").map(str::to_owned))
            .transpose()?;
        let options = vec![
            ChoiceOption {
                value: "1000".to_owned(),
                label: i18n::tr(view, "option.listen.1000")?.to_owned(),
                hint: Some(i18n::tr(view, "option.listen.1000.hint")?.to_owned()),
                icon: None,
                confirm: None,
            },
            ChoiceOption {
                value: "3000".to_owned(),
                label: i18n::tr(view, "option.listen.3000")?.to_owned(),
                hint: Some(i18n::tr(view, "option.listen.3000.hint")?.to_owned()),
                icon: None,
                confirm: None,
            },
            ChoiceOption {
                value: "5000".to_owned(),
                label: i18n::tr(view, "option.listen.5000")?.to_owned(),
                hint: Some(i18n::tr(view, "option.listen.5000.hint")?.to_owned()),
                icon: None,
                confirm: None,
            },
        ];

        Ok(Control {
            id: "att_probe_notify".to_owned(),
            label: i18n::tr(view, "control.att_probe_notify.label")?.to_owned(),
            hint: Some(i18n::tr(view, "control.att_probe_notify.hint")?.to_owned()),
            writable,
            disabled_reason,
            confirm: Some(ConfirmPrompt {
                severity: Severity::Warning,
                text: i18n::tr(view, "confirm.att_notify.text")?.to_owned(),
                confirm_label: i18n::tr(view, "confirm.att_notify.ok")?.to_owned(),
                cancel_label: i18n::tr(view, "confirm.cancel")?.to_owned(),
            }),
            expects_reconnect: None,
            payload: ControlPayload::Action {
                button_label: i18n::tr(view, "control.att_probe_notify.button")?.to_owned(),
                icon: Some("network-bluetooth".to_owned()),
                emphasis: ActionEmphasis::Normal,
                options: Some(options),
                accepts_local_file: None,
            },
        })
    }

    fn build_att_summary_control(
        &self,
        view: &ResolvedCatalog<'_>,
    ) -> Result<Control, ContractError> {
        let value = match &self.0.last_att_probe {
            None => i18n::tr(view, "control.att_probe_summary.not_run")?.to_owned(),
            Some(report) => {
                let svc_lbl = i18n::tr(view, "summary.services")?;
                let chr_lbl = i18n::tr(view, "summary.characteristics")?;
                let val_lbl = i18n::tr(view, "summary.values")?;
                let dsc_lbl = i18n::tr(view, "summary.descriptors")?;
                let tail = match &report.notify_setup {
                    Some(notify) => format!(
                        "{}: {}",
                        i18n::tr(view, "summary.notifications")?,
                        notify.notifications.len()
                    ),
                    None => i18n::tr(view, "summary.readonly")?.to_owned(),
                };
                format!(
                    "{svc_lbl}: {} · {chr_lbl}: {} · {val_lbl}: {} · {dsc_lbl}: {} · {tail}",
                    report.services.len(),
                    report.characteristics.len(),
                    report.read_values.len(),
                    report.descriptors.len(),
                )
            }
        };
        Ok(read_only_text(
            "att_probe_summary",
            i18n::tr(view, "control.att_probe_summary.label")?,
            None,
            value,
            TextStyle::Monospace,
        ))
    }

    fn build_att_output_control(
        &self,
        view: &ResolvedCatalog<'_>,
    ) -> Result<Control, ContractError> {
        let value = match &self.0.last_att_probe {
            None => i18n::tr(view, "value.none")?.to_owned(),
            Some(report) => report.to_json_pretty().map_err(|err| {
                ContractError::new(
                    ContractErrorCode::InternalError,
                    format!("failed to serialize ATT report: {err}"),
                )
            })?,
        };
        Ok(read_only_text(
            "att_probe_output",
            i18n::tr(view, "control.att_probe_output.label")?,
            Some(i18n::tr(view, "control.att_probe_output.hint")?),
            value,
            TextStyle::Monospace,
        ))
    }

    fn build_firmware_update_control(view: &ResolvedCatalog<'_>) -> Result<Control, ContractError> {
        Ok(Control {
            id: "firmware_update".to_owned(),
            label: i18n::tr(view, "control.firmware_update.label")?.to_owned(),
            hint: None,
            writable: false,
            disabled_reason: Some(
                i18n::tr(view, "control.firmware_update.disabled_reason")?.to_owned(),
            ),
            confirm: None,
            expects_reconnect: None,
            payload: ControlPayload::Action {
                button_label: i18n::tr(view, "control.firmware_update.button")?.to_owned(),
                icon: Some("system-software-update".to_owned()),
                emphasis: ActionEmphasis::Normal,
                options: None,
                accepts_local_file: None,
            },
        })
    }

    pub(super) fn build_diagnostics_section(
        &self,
        view: &ResolvedCatalog<'_>,
    ) -> Result<SectionSnapshot, ContractError> {
        let mut snap = SectionSnapshot::v1(view.locale_tag(), &self.0.descriptor.id, "diagnostics");
        snap.groups.push(ControlGroup {
            id: "dongle_info".to_owned(),
            title: Some(i18n::tr(view, "group.dongle_info.title")?.to_owned()),
            controls: vec![
                self.build_dongle_status_control(view)?,
                self.build_dongle_usb_id_control(view)?,
                self.build_dongle_interfaces_control(view)?,
                self.build_bt_transport_control(view)?,
            ],
        });
        snap.groups.push(ControlGroup {
            id: "att_diagnostics".to_owned(),
            title: Some(i18n::tr(view, "group.att_diagnostics.title")?.to_owned()),
            controls: vec![
                self.build_att_probe_control(view)?,
                self.build_att_probe_notify_control(view)?,
                self.build_att_summary_control(view)?,
                self.build_att_output_control(view)?,
            ],
        });
        Ok(snap)
    }

    pub(super) fn build_firmware_section(
        &self,
        view: &ResolvedCatalog<'_>,
    ) -> Result<SectionSnapshot, ContractError> {
        let mut snap = SectionSnapshot::v1(view.locale_tag(), &self.0.descriptor.id, "firmware");
        snap.notices.push(Notice {
            id: "firmware_unavailable".to_owned(),
            severity: Severity::Warning,
            category: None,
            text: i18n::tr(view, "notice.firmware_unavailable.text")?.to_owned(),
            actions: Vec::new(),
        });
        snap.groups.push(ControlGroup {
            id: "firmware_status".to_owned(),
            title: Some(i18n::tr(view, "group.firmware_status.title")?.to_owned()),
            controls: vec![
                read_only_text(
                    "mode_control_status",
                    i18n::tr(view, "control.mode_control_status.label")?,
                    None,
                    i18n::tr(view, "control.mode_control_status.value")?.to_owned(),
                    TextStyle::Plain,
                ),
                read_only_text(
                    "firmware_earbuds_status",
                    i18n::tr(view, "control.firmware_earbuds_status.label")?,
                    None,
                    i18n::tr(view, "control.firmware_earbuds_status.value")?.to_owned(),
                    TextStyle::Plain,
                ),
                read_only_text(
                    "firmware_dongle_status",
                    i18n::tr(view, "control.firmware_dongle_status.label")?,
                    None,
                    i18n::tr(view, "control.firmware_dongle_status.value")?.to_owned(),
                    TextStyle::Plain,
                ),
                read_only_text(
                    "firmware_block_reason",
                    i18n::tr(view, "control.firmware_block_reason.label")?,
                    None,
                    i18n::tr(view, "control.firmware_block_reason.value")?.to_owned(),
                    TextStyle::Plain,
                ),
                Self::build_firmware_update_control(view)?,
            ],
        });
        Ok(snap)
    }

    pub(super) fn find_control(
        &self,
        control_id: &str,
        view: &ResolvedCatalog<'_>,
    ) -> Result<Option<Control>, ContractError> {
        let ctrl = match control_id {
            "dongle_status" => self.build_dongle_status_control(view)?,
            "dongle_usb_id" => self.build_dongle_usb_id_control(view)?,
            "dongle_interfaces" => self.build_dongle_interfaces_control(view)?,
            "bluetooth_transport" => self.build_bt_transport_control(view)?,
            "att_probe" => self.build_att_probe_control(view)?,
            "att_probe_notify" => self.build_att_probe_notify_control(view)?,
            "att_probe_summary" => self.build_att_summary_control(view)?,
            "att_probe_output" => self.build_att_output_control(view)?,
            "mode_control_status" => read_only_text(
                "mode_control_status",
                i18n::tr(view, "control.mode_control_status.label")?,
                None,
                i18n::tr(view, "control.mode_control_status.value")?.to_owned(),
                TextStyle::Plain,
            ),
            "firmware_earbuds_status" => read_only_text(
                "firmware_earbuds_status",
                i18n::tr(view, "control.firmware_earbuds_status.label")?,
                None,
                i18n::tr(view, "control.firmware_earbuds_status.value")?.to_owned(),
                TextStyle::Plain,
            ),
            "firmware_dongle_status" => read_only_text(
                "firmware_dongle_status",
                i18n::tr(view, "control.firmware_dongle_status.label")?,
                None,
                i18n::tr(view, "control.firmware_dongle_status.value")?.to_owned(),
                TextStyle::Plain,
            ),
            "firmware_block_reason" => read_only_text(
                "firmware_block_reason",
                i18n::tr(view, "control.firmware_block_reason.label")?,
                None,
                i18n::tr(view, "control.firmware_block_reason.value")?.to_owned(),
                TextStyle::Plain,
            ),
            "firmware_update" => Self::build_firmware_update_control(view)?,
            _ => return Ok(None),
        };
        Ok(Some(ctrl))
    }
}

fn read_only_text(
    id: &str,
    label: &str,
    hint: Option<&str>,
    value: String,
    style: TextStyle,
) -> Control {
    Control {
        id: id.to_owned(),
        label: label.to_owned(),
        hint: hint.map(str::to_owned),
        writable: false,
        disabled_reason: None,
        confirm: None,
        expects_reconnect: None,
        payload: ControlPayload::Text {
            value,
            monospace: (style == TextStyle::Monospace).then_some(true),
            url: None,
        },
    }
}
