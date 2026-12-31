//! Out-of-process `open-audioctl` vendor driver for Soundcore VR P10 (`open-audioctl-driver-soundcore`).
//!
//! Provides:
//! - Read-only USB-C 2.4 GHz Telink dongle (`291a:385d`) discovery and sysfs metadata reporting
//! - Unambiguous binding of paired Soundcore VR P10 Bluetooth + USB dongle candidates
//! - On-demand Bluetooth ATT-over-BR/EDR (L2CAP PSM 31) diagnostics:
//!   - `att_probe`: strictly read-only attribute discovery and readable value capture
//!   - `att_probe_notify`: separate confirmation-gated action writing only GATT CCCD `0x0020 = [0x01, 0x00]`
//!     and passively listening for `1000`, `3000`, or `5000` ms
//! - Explicit read-only `firmware` section explaining why mode control and OTA updates are unavailable
//!   and rejecting all write/flash attempts with [`ContractErrorCode::ReadOnly`]
//! - Optional local PNG artwork loading strictly for `"soundcore/vr-p10"` from `$XDG_DATA_HOME/open-audioctl/assets/`

pub mod fixture;
pub mod i18n;
mod session;

use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use open_audioctl_contract::{
    AssetData, AssetProvider, AudioDeviceDriver, AudioDeviceSession, BoxFuture, ContractError,
    ContractErrorCode, DeviceBinding, DeviceDescriptor, DeviceKind, DeviceVisual, DiscoveredDevice,
    DiscoveredTransport, EventSink, Locale, LocaleCatalog, MatchedDevice,
};
use open_audioctl_driver_runtime::{LocalPngAssetStore, sanitize_id_segment};
use open_audioctl_soundcore::{VENDOR_ID, VR_P10, VR_P10_ASSET_ID, matches_candidate};
use open_audioctl_transport::{AttConnector, Clock};
use open_audioctl_transport_linux::{LinuxAttConnector, TokioClock};

use crate::fixture::{FixtureAttConnector, FixtureClock};
use crate::session::SoundcoreSession;

const ASSETS: [(&str, &str); 1] = [(VR_P10_ASSET_ID, "soundcore/vr-p10.png")];

/// Soundcore vendor driver implementing [`AudioDeviceDriver`] and [`AssetProvider`].
#[derive(Clone)]
pub struct SoundcoreDriver {
    catalog: Arc<LocaleCatalog>,
    att_connector: Arc<dyn AttConnector>,
    clock: Arc<dyn Clock>,
    assets: LocalPngAssetStore,
}

impl fmt::Debug for SoundcoreDriver {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SoundcoreDriver")
            .field("catalog", &self.catalog)
            .field("assets", &self.assets)
            .finish_non_exhaustive()
    }
}

impl SoundcoreDriver {
    /// Construct a live Linux driver backed by [`LinuxAttConnector`] and [`TokioClock`].
    ///
    /// # Errors
    ///
    /// Returns [`serde_json::Error`] if embedded i18n JSON catalogs fail to parse.
    pub fn live() -> Result<Self, serde_json::Error> {
        Ok(Self {
            catalog: Arc::new(i18n::load_catalog()?),
            att_connector: Arc::new(LinuxAttConnector::new()),
            clock: Arc::new(TokioClock::new()),
            assets: LocalPngAssetStore::xdg_default(ASSETS),
        })
    }

    /// Construct a deterministic fixture driver performing zero `BlueZ`, USB, or network I/O.
    ///
    /// If `fixture_dir` is provided, optional ATT PDUs are loaded from
    /// `<fixture_dir>/soundcore-att.json` and optional assets from `<fixture_dir>/assets/`.
    ///
    /// # Errors
    ///
    /// Returns [`serde_json::Error`] if embedded i18n JSON catalogs fail to parse.
    pub fn fixture(fixture_dir: Option<PathBuf>) -> Result<Self, serde_json::Error> {
        let connector = FixtureAttConnector::from_dir(fixture_dir.as_deref());
        let assets = LocalPngAssetStore::new(fixture_dir.map(|dir| dir.join("assets")), ASSETS);
        Ok(Self {
            catalog: Arc::new(i18n::load_catalog()?),
            att_connector: Arc::new(connector),
            clock: Arc::new(FixtureClock::new()),
            assets,
        })
    }

    /// Construct a driver with custom transport, clock, and optional asset root for tests.
    ///
    /// # Errors
    ///
    /// Returns [`serde_json::Error`] if embedded i18n JSON catalogs fail to parse.
    pub fn with_transport(
        att_connector: Arc<dyn AttConnector>,
        clock: Arc<dyn Clock>,
        asset_root_dir: Option<PathBuf>,
    ) -> Result<Self, serde_json::Error> {
        let assets = LocalPngAssetStore::new(asset_root_dir, ASSETS);
        Ok(Self {
            catalog: Arc::new(i18n::load_catalog()?),
            att_connector,
            clock,
            assets,
        })
    }

    fn resolved_visual(&self) -> DeviceVisual {
        let asset_id = self
            .assets
            .has_asset(VR_P10_ASSET_ID)
            .then(|| VR_P10_ASSET_ID.to_owned());
        DeviceVisual {
            theme_icon: VR_P10.theme_icon.to_owned(),
            asset_id,
        }
    }

    fn descriptor_for_bluetooth(&self, address: &str) -> DeviceDescriptor {
        DeviceDescriptor {
            id: format!("soundcore-{}-{}", VR_P10.slug, sanitize_id_segment(address)),
            driver_id: self.driver_id().to_owned(),
            kind: VR_P10.kind,
            vendor: VENDOR_ID.to_owned(),
            model: VR_P10.slug.to_owned(),
            display_name: VR_P10.display_name.to_owned(),
            address: address.to_owned(),
            visual: self.resolved_visual(),
        }
    }

    fn descriptor_for_dongle(&self, identity: &str, address: &str) -> DeviceDescriptor {
        DeviceDescriptor {
            id: format!(
                "soundcore-{}-dongle-{}",
                VR_P10.slug,
                sanitize_id_segment(identity)
            ),
            driver_id: self.driver_id().to_owned(),
            kind: DeviceKind::Dongle,
            vendor: VENDOR_ID.to_owned(),
            model: VR_P10.slug.to_owned(),
            display_name: VR_P10.dongle_display_name.to_owned(),
            address: address.to_owned(),
            visual: self.resolved_visual(),
        }
    }
}

impl AssetProvider for SoundcoreDriver {
    fn get_asset(&self, asset_id: &str) -> Option<AssetData> {
        self.assets.get_asset(asset_id)
    }
}

struct BtGroup<'a> {
    key: String,
    address: &'a str,
    endpoint_ids: Vec<String>,
}

struct UsbGroup<'a> {
    key: String,
    address: &'a str,
    endpoint_ids: Vec<String>,
}

fn push_unique(list: &mut Vec<String>, value: &str) {
    if !list.iter().any(|existing| existing == value) {
        list.push(value.to_owned());
    }
}

fn usb_physical_identity<'a>(
    serial: Option<&'a str>,
    sysfs_port: Option<&'a str>,
    address: &'a str,
) -> &'a str {
    if let Some(s) = serial.map(str::trim).filter(|s| !s.is_empty()) {
        return s;
    }
    if let Some(port) = sysfs_port.map(str::trim).filter(|s| !s.is_empty()) {
        return port;
    }
    address.trim()
}

impl AudioDeviceDriver for SoundcoreDriver {
    fn driver_id(&self) -> &'static str {
        VENDOR_ID
    }

    fn probe(&self, candidate: &DiscoveredDevice) -> Option<DeviceDescriptor> {
        matches_candidate(candidate)?;
        match &candidate.transport {
            DiscoveredTransport::Bluetooth { address, .. } => {
                Some(self.descriptor_for_bluetooth(address))
            }
            DiscoveredTransport::UsbHid {
                address,
                serial,
                sysfs_port,
                ..
            } => {
                let identity =
                    usb_physical_identity(serial.as_deref(), sysfs_port.as_deref(), address);
                Some(self.descriptor_for_dongle(identity, address))
            }
            _ => None,
        }
    }

    fn probe_devices(&self, candidates: &[DiscoveredDevice]) -> Vec<DeviceBinding> {
        let mut bt_groups: Vec<BtGroup<'_>> = Vec::new();
        let mut usb_groups: Vec<UsbGroup<'_>> = Vec::new();

        for candidate in candidates {
            if matches_candidate(candidate).is_none() {
                continue;
            }
            match &candidate.transport {
                DiscoveredTransport::Bluetooth { address, .. } => {
                    let key = address.trim().to_ascii_lowercase();
                    if let Some(group) = bt_groups.iter_mut().find(|g| g.key == key) {
                        push_unique(&mut group.endpoint_ids, &candidate.endpoint_id);
                    } else {
                        bt_groups.push(BtGroup {
                            key,
                            address,
                            endpoint_ids: vec![candidate.endpoint_id.clone()],
                        });
                    }
                }
                DiscoveredTransport::UsbHid {
                    address,
                    serial,
                    sysfs_port,
                    ..
                } => {
                    let identity =
                        usb_physical_identity(serial.as_deref(), sysfs_port.as_deref(), address);
                    let key = identity.to_ascii_lowercase();
                    if let Some(group) = usb_groups.iter_mut().find(|g| g.key == key) {
                        push_unique(&mut group.endpoint_ids, &candidate.endpoint_id);
                    } else {
                        usb_groups.push(UsbGroup {
                            key,
                            address,
                            endpoint_ids: vec![candidate.endpoint_id.clone()],
                        });
                    }
                }
                _ => {}
            }
        }

        // Unambiguous pairing: exactly one VR P10 Bluetooth headset + one physical USB dongle.
        if bt_groups.len() == 1 && usb_groups.len() == 1 {
            let mut bt = bt_groups.swap_remove(0);
            let usb = usb_groups.swap_remove(0);
            for ep in usb.endpoint_ids {
                if !bt.endpoint_ids.contains(&ep) {
                    bt.endpoint_ids.push(ep);
                }
            }
            return vec![DeviceBinding {
                descriptor: self.descriptor_for_bluetooth(bt.address),
                endpoint_ids: bt.endpoint_ids,
                background: false,
            }];
        }

        let mut bindings = Vec::with_capacity(bt_groups.len() + usb_groups.len());
        for bt in bt_groups {
            bindings.push(DeviceBinding {
                descriptor: self.descriptor_for_bluetooth(bt.address),
                endpoint_ids: bt.endpoint_ids,
                background: false,
            });
        }
        for usb in usb_groups {
            bindings.push(DeviceBinding {
                descriptor: self.descriptor_for_dongle(&usb.key, usb.address),
                endpoint_ids: usb.endpoint_ids,
                background: false,
            });
        }
        bindings
    }

    fn open_session<'a>(
        &'a self,
        device: &'a MatchedDevice,
        events: EventSink,
    ) -> BoxFuture<'a, Result<Box<dyn AudioDeviceSession>, ContractError>> {
        Box::pin(async move {
            let en = Locale::english();
            let view = self.catalog.for_locale(&en);
            let matched = device
                .candidates
                .iter()
                .any(|candidate| matches_candidate(candidate).is_some());
            if !matched {
                return Err(ContractError::new(
                    ContractErrorCode::UnknownDevice,
                    i18n::tr(&view, "error.unknown_device")?,
                ));
            }

            Ok(Box::new(SoundcoreSession::new(
                device.binding.descriptor.clone(),
                Arc::clone(&self.catalog),
                Arc::clone(&self.att_connector),
                Arc::clone(&self.clock),
                &device.candidates,
                events,
            )) as Box<dyn AudioDeviceSession>)
        })
    }
}
