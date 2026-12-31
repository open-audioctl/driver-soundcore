//! Deterministic in-memory ATT transport and clock used in `--fixture-dir` mode.
//!
//! Performs zero Bluetooth, USB, or network I/O. Optionally loads scripted ATT inbound PDUs
//! from `<fixture-dir>/soundcore-att.json`; otherwise falls back to anonymized VR P10 vectors.

use std::collections::VecDeque;
use std::fs;
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use open_audioctl_transport::{AttChannel, AttConnector, BoxFuture, Clock, TransportError};
use serde::Deserialize;

/// Fast monotonic clock advancing strictly on [`Clock::sleep`] without wall-clock delays.
#[derive(Debug)]
pub struct FixtureClock {
    base: Instant,
    elapsed: Mutex<Duration>,
}

impl Default for FixtureClock {
    fn default() -> Self {
        Self::new()
    }
}

impl FixtureClock {
    /// Construct a new [`FixtureClock`].
    #[must_use]
    pub fn new() -> Self {
        Self {
            base: Instant::now(),
            elapsed: Mutex::new(Duration::ZERO),
        }
    }
}

impl Clock for FixtureClock {
    fn now(&self) -> Instant {
        let delta = self.elapsed.lock().map_or(Duration::ZERO, |g| *g);
        self.base + delta
    }

    fn sleep(&self, duration: Duration) -> BoxFuture<'_, ()> {
        if let Ok(mut guard) = self.elapsed.lock() {
            *guard = guard.saturating_add(duration);
        }
        Box::pin(async {})
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FixtureAttFile {
    inbound_hex: Vec<String>,
}

/// Deterministic [`AttConnector`] replaying recorded or built-in anonymized VR P10 ATT PDUs.
#[derive(Debug, Clone)]
pub struct FixtureAttConnector {
    scripted_pdus: Vec<Vec<u8>>,
}

impl Default for FixtureAttConnector {
    fn default() -> Self {
        Self {
            scripted_pdus: default_fixture_pdus(),
        }
    }
}

impl FixtureAttConnector {
    /// Load optional ATT fixture responses from `dir/soundcore-att.json`, falling back to
    /// built-in anonymized VR P10 ATT vectors when the file is absent.
    #[must_use]
    pub fn from_dir(dir: Option<&Path>) -> Self {
        if let Some(root) = dir {
            let candidate = root.join("soundcore-att.json");
            if let Ok(raw) = fs::read_to_string(candidate)
                && let Ok(parsed) = serde_json::from_str::<FixtureAttFile>(&raw)
                && let Some(pdus) = parse_hex_pdus(&parsed.inbound_hex)
            {
                return Self {
                    scripted_pdus: pdus,
                };
            }
        }
        Self::default()
    }
}

impl AttConnector for FixtureAttConnector {
    fn connect<'a>(
        &'a self,
        _address: &'a str,
        _psm: u16,
    ) -> BoxFuture<'a, Result<Box<dyn AttChannel>, TransportError>> {
        let queue: VecDeque<Vec<u8>> = self.scripted_pdus.iter().cloned().collect();
        Box::pin(async move {
            Ok(Box::new(FixtureAttChannel { inbound: queue }) as Box<dyn AttChannel>)
        })
    }
}

struct FixtureAttChannel {
    inbound: VecDeque<Vec<u8>>,
}

impl AttChannel for FixtureAttChannel {
    fn send<'a>(&'a mut self, _payload: &'a [u8]) -> BoxFuture<'a, Result<(), TransportError>> {
        Box::pin(async { Ok(()) })
    }

    fn recv(&mut self, _timeout: Duration) -> BoxFuture<'_, Result<Vec<u8>, TransportError>> {
        Box::pin(async move {
            self.inbound
                .pop_front()
                .ok_or_else(|| TransportError::Timeout("fixture att queue drained".to_owned()))
        })
    }
}

fn parse_hex_pdus(lines: &[String]) -> Option<Vec<Vec<u8>>> {
    let mut out = Vec::with_capacity(lines.len());
    for line in lines {
        let mut pdu = Vec::new();
        for token in line.split_whitespace() {
            let byte = u8::from_str_radix(token, 16).ok()?;
            pdu.push(byte);
        }
        out.push(pdu);
    }
    Some(out)
}

fn default_fixture_pdus() -> Vec<Vec<u8>> {
    vec![
        // Primary service discovery: 16-bit UUID 0x8880 (handles 0x0010..=0x0022).
        vec![0x11, 0x06, 0x10, 0x00, 0x22, 0x00, 0x80, 0x88],
        // End of primary services.
        vec![0x01, 0x10, 0x23, 0x00, 0x0a],
        // Characteristic discovery: readable 0x2a00 at 0x0012 + notify 0x8888 at 0x001f.
        vec![
            0x09, 0x07, 0x11, 0x00, 0x02, 0x12, 0x00, 0x00, 0x2a, 0x1e, 0x00, 0x10, 0x1f, 0x00,
            0x88, 0x88,
        ],
        // End of characteristic discovery.
        vec![0x01, 0x08, 0x1f, 0x00, 0x0a],
        // Read response for handle 0x0012 ("VRP10").
        vec![0x0b, b'V', b'R', b'P', b'1', b'0'],
        // Descriptor discovery after handle 0x0012 -> none.
        vec![0x01, 0x04, 0x13, 0x00, 0x0a],
        // Descriptor discovery after handle 0x001f -> CCCD 0x2902 at handle 0x0020.
        vec![0x05, 0x01, 0x20, 0x00, 0x02, 0x29],
        // Write Response (0x13) for CCCD 0x0020 = [0x01, 0x00] when notify is explicitly enabled.
        vec![0x13],
        // One passive anonymized Handle Value Notification (0x1b) from handle 0x001f.
        vec![0x1b, 0x1f, 0x00, 0xaa, 0x55],
    ]
}
