//! The connect/reconnect loop of `Services/BleManager.cs`, over any [`PadTransport`].
//!
//! Poll-driven and single-threaded: the owner calls [`PadConnector::poll`] in a loop (the
//! desktop app's main loop, or a thread of its own). Each call does at most one of: scan and
//! maybe connect, or read notifications from the connected pad and send a latency ping when due.
//! The rules (back-off, debounce, trust, ping rate) are `oasis_core::pad_connect`; what the
//! Bluetooth stack does is the transport's business. This file only decides *when*.
//!
//! Raw notification bytes are passed on untouched, for `oasis_app::PadLink` to decode.
//!
//! Differences from C#, on purpose: the "direct connect to the trusted pad when no scan is
//! running" fallback is not ported (every transport here connects from a scan result), and the
//! status text and events are returned from `poll` instead of raised as .NET events.

use std::time::Duration;

use oasis_core::pad_connect::{
    ConnectPolicy, PING_FIRST_DELAY, RESCAN_DELAY,
};
use oasis_core::Instant;
use oasis_protocol::HostCommand;

use crate::ports::{PadInfo, PadTransport, PlatformError, PlatformResult};
use crate::trusted_device::TrustedDevice;

/// How long `poll` waits for a notification when connected.
const NOTIFICATION_WAIT: Duration = Duration::from_millis(50);
/// How long one scan lasts.
const SCAN_TIME: Duration = Duration::from_millis(1500);
/// Retry delay when Bluetooth is off or missing.
const UNAVAILABLE_RETRY: Duration = Duration::from_secs(5);
/// Scans in a row that hear no pad at all before looking stops (owner's rule, audit #9, 2026-12-03):
/// "Scan again" in Settings, switching the pad on, or opening the picker starts it again.
const EMPTY_SCANS_BEFORE_STOP: u32 = 3;

/// The status text of the C# manager.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PadStatus {
    Scanning,
    Connecting,
    Connected,
    Disconnected,
    Unavailable,
    /// No pad was heard in [`EMPTY_SCANS_BEFORE_STOP`] scans; looking has stopped until asked again.
    NotFound,
}

impl PadStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            PadStatus::Scanning => "Scanning",
            PadStatus::Connecting => "Connecting",
            PadStatus::Connected => "Connected",
            PadStatus::Disconnected => "Disconnected",
            PadStatus::Unavailable => "Unavailable",
            PadStatus::NotFound => "NotFound",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectorEvent {
    Status(PadStatus),
    /// Why Bluetooth is unavailable, for the status panel.
    UnavailableReason(String),
    /// The trusted (or approved) pad was found but the link was refused (not paired, not
    /// encrypted, no UART service): why, for the status line. Scanning goes on.
    ConnectRefused(String),
    Connected { name: String },
    Disconnected,
    /// Raw TX bytes from the pad.
    Notification(Vec<u8>),
    /// Signal strength heard while scanning.
    Rssi(i16),
    /// No pad is trusted yet and this one was heard: ask the person whether to pair with it
    /// (`pair` or `ignore`). Repeated at most every `DISCOVERY_OFFER_INTERVAL` while unanswered.
    DiscoveredPad { id: String, name: String, rssi: Option<i16> },
    /// Pairing did not work: the approved pad could not be paired (`trusted: false`, the approval
    /// is dropped so it is only retried when the person asks), or the trusted pad's pairing is
    /// missing or broken (`trusted: true`, it needs "Pair again"). Comes after `ConnectRefused`.
    PairFailed { id: String, reason: String, trusted: bool },
}

pub struct PadConnector<T: PadTransport> {
    transport: T,
    trust: TrustedDevice,
    policy: ConnectPolicy,
    connected_name: Option<String>,
    next_scan_at: Option<Instant>,
    next_ping_at: Option<Instant>,
    pings_enabled: bool,
    /// The pad the person approved; it connects (and becomes trusted) the next time it is heard.
    approved: Option<String>,
    /// The picker was opened by hand: until then, pads are offered even with a trusted one, and the
    /// trusted one is left alone. Runs out by itself so a forgotten picker cannot keep the pad away.
    browse_until: Option<Instant>,
    /// Scans in a row that heard no pad.
    empty_scans: u32,
}

/// A hand-opened picker keeps the trusted pad away at most this long.
const BROWSE_MAX: Duration = Duration::from_secs(120);

impl<T: PadTransport> PadConnector<T> {
    pub fn new(transport: T, trust: TrustedDevice) -> PadConnector<T> {
        PadConnector {
            transport,
            trust,
            policy: ConnectPolicy::new(),
            connected_name: None,
            next_scan_at: None,
            next_ping_at: None,
            pings_enabled: false,
            approved: None,
            browse_until: None,
            empty_scans: 0,
        }
    }

    /// Looking stopped: no pad was heard in [`EMPTY_SCANS_BEFORE_STOP`] scans.
    pub fn stopped(&self) -> bool {
        self.empty_scans >= EMPTY_SCANS_BEFORE_STOP
    }

    /// "Scan again": look for the pad once more (three more tries).
    pub fn rescan(&mut self) -> Vec<ConnectorEvent> {
        self.empty_scans = 0;
        self.next_scan_at = None;
        if self.is_connected() {
            return Vec::new();
        }
        vec![ConnectorEvent::Status(PadStatus::Scanning)]
    }

    fn browsing(&self, now: Instant) -> bool {
        self.browse_until.is_some_and(|at| !now.is_at_or_after(at))
    }

    /// The picker was opened by hand (`on`) or closed. On: let go of the trusted pad for now and offer
    /// the pads in range; nothing is trusted or replaced until `pair`. Off: the trusted pad connects again.
    pub fn browse(&mut self, on: bool, now: Instant) -> Vec<ConnectorEvent> {
        self.browse_until = on.then(|| now.plus(BROWSE_MAX));
        self.approved = None;
        if !on {
            return Vec::new();
        }
        self.empty_scans = 0;
        self.policy = ConnectPolicy::new();
        let mut events = self.pause();
        events.push(ConnectorEvent::Status(PadStatus::Scanning));
        events
    }

    /// The person approved pairing with `id` (from a `DiscoveredPad`). A trusted pad is never replaced
    /// from here, except while the picker was opened by hand: then it is replaced only once `id` connects.
    pub fn pair(&mut self, id: &str) {
        if !self.trust.has_trusted_device() || self.browse_until.is_some() {
            self.approved = Some(id.to_string());
        }
    }

    /// The person chose "Pair again": let go of the trusted pad, drop the OS's stale pairing with
    /// it and trust nobody, so the pads in range are offered again. The only way to replace a
    /// trusted pad, and only ever on the person's explicit choice.
    pub fn forget(&mut self) -> Vec<ConnectorEvent> {
        let mut events = self.pause();
        if let Some(id) = self.trust.id().map(str::to_string) {
            self.transport.forget(&id);
        }
        // Not saved is not fatal: the pad stays trusted on disk and the person can try again.
        let _ = self.trust.forget();
        self.approved = None;
        self.browse_until = None;
        self.empty_scans = 0;
        self.policy = ConnectPolicy::new();
        events.push(ConnectorEvent::Status(PadStatus::Scanning));
        events
    }

    /// The person said no to `id`: it is not offered again this session.
    pub fn ignore(&mut self, id: &str) {
        self.policy.ignore(id);
        if self.approved.as_deref() == Some(id) {
            self.approved = None;
        }
    }

    /// Let go of the pad and stop looking for it (the person turned the pad off). The events say so.
    pub fn pause(&mut self) -> Vec<ConnectorEvent> {
        let was_connected = self.is_connected();
        self.transport.disconnect();
        self.connected_name = None;
        self.next_ping_at = None;
        self.next_scan_at = None;
        if was_connected {
            self.policy.on_disconnect();
            vec![ConnectorEvent::Disconnected]
        } else {
            Vec::new()
        }
    }

    pub fn is_connected(&self) -> bool {
        self.connected_name.is_some()
    }

    /// Latency pings run only while someone is looking at the numbers (the settings window), as
    /// in C#.
    pub fn set_pings_enabled(&mut self, enabled: bool, now: Instant) {
        self.pings_enabled = enabled;
        self.next_ping_at = (enabled && self.is_connected()).then(|| {
            self.policy.mark_link_active(now);
            now.plus(PING_FIRST_DELAY)
        });
    }

    /// Send a command to the pad. Fails if there is no link.
    pub fn send(&mut self, command: &HostCommand) -> PlatformResult<()> {
        if !self.is_connected() {
            return Err(PlatformError::Unavailable("The OASIS interface is not connected.".into()));
        }
        self.transport.write(&command.to_wire())
    }

    pub fn poll(&mut self, now: Instant) -> Vec<ConnectorEvent> {
        let mut events = Vec::new();
        if self.is_connected() {
            self.poll_connected(now, &mut events);
        } else {
            self.poll_disconnected(now, &mut events);
        }
        events
    }

    // ---- connected ---------------------------------------------------------------------

    fn poll_connected(&mut self, now: Instant, events: &mut Vec<ConnectorEvent>) {
        if self.next_ping_at.is_some_and(|at| now.is_at_or_after(at)) {
            // A failed ping is not an error: if the link is gone, `is_connected` says so below.
            let _ = self.transport.write(&HostCommand::Ping.to_wire());
            self.next_ping_at = Some(now.plus(self.policy.ping_interval(now)));
        }

        match self.transport.next_notification(NOTIFICATION_WAIT) {
            Ok(Some(bytes)) => {
                if contains_button_message(&bytes) {
                    self.policy.mark_link_active(now);
                }
                events.push(ConnectorEvent::Notification(bytes));
            }
            Ok(None) => {}
            Err(_) => self.transport.disconnect(),
        }

        if !self.transport.is_connected() {
            self.on_link_lost(now, events);
        }
    }

    fn on_link_lost(&mut self, now: Instant, events: &mut Vec<ConnectorEvent>) {
        self.connected_name = None;
        self.next_ping_at = None;
        self.policy.on_disconnect();
        self.next_scan_at = Some(now.plus(RESCAN_DELAY));
        self.empty_scans = 0;
        events.push(ConnectorEvent::Disconnected);
        events.push(ConnectorEvent::Status(PadStatus::Disconnected));
        events.push(ConnectorEvent::Status(PadStatus::Scanning));
    }

    // ---- looking for the pad -----------------------------------------------------------

    fn poll_disconnected(&mut self, now: Instant, events: &mut Vec<ConnectorEvent>) {
        if self.stopped() || self.next_scan_at.is_some_and(|at| !now.is_at_or_after(at)) {
            return;
        }
        self.next_scan_at = None;

        let pads = match self.transport.scan(SCAN_TIME) {
            Ok(pads) => pads,
            Err(e) => {
                events.push(ConnectorEvent::Status(PadStatus::Unavailable));
                events.push(ConnectorEvent::UnavailableReason(e.to_string()));
                self.next_scan_at = Some(now.plus(UNAVAILABLE_RETRY));
                return;
            }
        };
        // Any pad heard (even one only offered) means one is nearby: keep looking.
        self.empty_scans = if pads.is_empty() { self.empty_scans + 1 } else { 0 };
        if self.stopped() {
            events.push(ConnectorEvent::Status(PadStatus::NotFound));
            return;
        }

        let browsing = self.browsing(now);
        for pad in pads {
            // While the picker is open by hand the trusted pad waits (unless it is the one being approved).
            if browsing && self.trust.is_trusted(&pad.id) && self.approved.as_deref() != Some(pad.id.as_str()) {
                continue;
            }
            if !self.trust.is_trusted(&pad.id) && self.approved.as_deref() != Some(pad.id.as_str()) {
                // Never connect to an unknown pad on our own: with none trusted yet (or the picker open
                // by hand), ask the person.
                if (!self.trust.has_trusted_device() || browsing) && self.policy.offer_due(&pad.id, now) {
                    events.push(ConnectorEvent::DiscoveredPad { id: pad.id.clone(), name: pad.name.clone(), rssi: pad.rssi });
                }
                continue;
            }
            self.policy.note_advertisement(&pad.id, now);
            if let Some(rssi) = pad.rssi {
                events.push(ConnectorEvent::Rssi(rssi));
            }
            if self.policy.cooldown_remaining(now).is_some()
                || !self.policy.watcher_connect_allowed(now)
            {
                continue;
            }
            self.policy.note_watcher_connect(now);
            self.try_connect(&pad, now, events);
            if self.is_connected() {
                return;
            }
        }
    }

    fn try_connect(&mut self, pad: &PadInfo, now: Instant, events: &mut Vec<ConnectorEvent>) {
        events.push(ConnectorEvent::Status(PadStatus::Connecting));
        match self.transport.connect(pad) {
            Ok(()) => {
                // An approved pad becomes the trusted one (a no-op for the trusted pad). Failing to
                // save that is not fatal: the link works, it is just not remembered.
                let _ = self.trust.trust(&pad.id, &pad.name, std::time::SystemTime::now());
                self.approved = None;
                self.browse_until = None;
                self.policy.clear_cooldown();
                self.policy.mark_link_active(now);
                self.connected_name = Some(pad.name.clone());
                self.next_ping_at = self.pings_enabled.then(|| now.plus(PING_FIRST_DELAY));
                events.push(ConnectorEvent::Status(PadStatus::Connected));
                events.push(ConnectorEvent::Connected { name: pad.name.clone() });
            }
            Err(e) => {
                // The pad was advertising a moment ago, so retry soon rather than backing off hard.
                let fresh = self.policy.has_recent_advertisement(&pad.id, now);
                self.policy.arm_cooldown(now, fresh);
                self.next_scan_at = Some(now.plus(RESCAN_DELAY));
                events.push(ConnectorEvent::ConnectRefused(e.to_string()));
                let trusted = self.trust.is_trusted(&pad.id);
                if !trusted {
                    self.approved = None;
                }
                if !trusted || matches!(e, PlatformError::NotPaired(_)) {
                    events.push(ConnectorEvent::PairFailed { id: pad.id.clone(), reason: e.to_string(), trusted });
                }
                events.push(ConnectorEvent::Status(PadStatus::Scanning));
            }
        }
    }
}

fn contains_button_message(bytes: &[u8]) -> bool {
    String::from_utf8_lossy(bytes).to_ascii_uppercase().contains("BTN:")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};

    #[derive(Default)]
    struct Script {
        pads: Vec<PadInfo>,
        scan_error: Option<PlatformError>,
        connect_results: VecDeque<bool>,
        /// What a refused connect fails with (default `Unavailable("refused")`).
        refuse_with: Option<PlatformError>,
        forgotten: Vec<String>,
        connected: bool,
        notifications: VecDeque<Vec<u8>>,
        written: Vec<String>,
        scans: u32,
        connects: u32,
    }

    #[derive(Clone, Default)]
    struct Fake(Arc<Mutex<Script>>);

    impl Fake {
        fn with<R>(&self, f: impl FnOnce(&mut Script) -> R) -> R {
            f(&mut self.0.lock().unwrap())
        }
    }

    impl PadTransport for Fake {
        fn scan(&mut self, _: Duration) -> PlatformResult<Vec<PadInfo>> {
            self.with(|s| {
                s.scans += 1;
                match &s.scan_error {
                    Some(e) => Err(e.clone()),
                    None => Ok(s.pads.clone()),
                }
            })
        }
        fn connect(&mut self, _: &PadInfo) -> PlatformResult<()> {
            self.with(|s| {
                s.connects += 1;
                if s.connect_results.pop_front().unwrap_or(true) {
                    s.connected = true;
                    Ok(())
                } else {
                    Err(s.refuse_with.clone().unwrap_or_else(|| PlatformError::Unavailable("refused".into())))
                }
            })
        }
        fn forget(&mut self, id: &str) {
            self.with(|s| s.forgotten.push(id.to_string()));
        }
        fn disconnect(&mut self) {
            self.with(|s| s.connected = false);
        }
        fn is_connected(&self) -> bool {
            self.with(|s| s.connected)
        }
        fn write(&mut self, wire: &str) -> PlatformResult<()> {
            self.with(|s| s.written.push(wire.to_string()));
            Ok(())
        }
        fn next_notification(&mut self, _: Duration) -> PlatformResult<Option<Vec<u8>>> {
            Ok(self.with(|s| s.notifications.pop_front()))
        }
    }

    fn pad(id: &str) -> PadInfo {
        PadInfo { id: id.into(), name: "OASIS_INTERFACE".into(), rssi: Some(-60) }
    }

    fn trust_file(name: &str, existing: Option<&str>) -> TrustedDevice {
        let dir = std::env::temp_dir().join(format!("oasis-conn-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path: PathBuf = dir.join("trusted_device.json");
        if let Some(id) = existing {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(&path, format!(r#"{{"Address":"{id}"}}"#)).unwrap();
        }
        TrustedDevice::load(path)
    }

    fn t(ms: i64) -> Instant {
        Instant::from_millis(ms)
    }

    fn connector(name: &str, existing: Option<&str>) -> (PadConnector<Fake>, Fake) {
        let fake = Fake::default();
        fake.with(|s| s.pads = vec![pad("100")]);
        (PadConnector::new(fake.clone(), trust_file(name, existing)), fake)
    }

    fn has_status(events: &[ConnectorEvent], status: PadStatus) -> bool {
        events.contains(&ConnectorEvent::Status(status))
    }

    fn discovered(id: &str) -> ConnectorEvent {
        ConnectorEvent::DiscoveredPad { id: id.into(), name: "OASIS_INTERFACE".into(), rssi: Some(-60) }
    }

    #[test]
    fn with_no_trusted_pad_nothing_connects_and_the_pad_is_offered_now_and_then() {
        let (mut c, fake) = connector("fresh", None);
        assert_eq!(c.poll(t(0)), [discovered("100")]);
        assert!(c.poll(t(1000)).is_empty(), "not offered on every scan");
        assert_eq!(c.poll(t(30_000)), [discovered("100")]);
        assert!(!c.is_connected());
        assert_eq!(fake.with(|s| s.connects), 0);
        assert_eq!(c.trust.id(), None);
    }

    #[test]
    fn an_approved_pad_connects_and_becomes_trusted() {
        let (mut c, _) = connector("approve", None);
        c.poll(t(0));
        c.pair("100");
        let events = c.poll(t(100));
        assert!(has_status(&events, PadStatus::Connecting));
        assert!(has_status(&events, PadStatus::Connected));
        assert!(events.contains(&ConnectorEvent::Connected { name: "OASIS_INTERFACE".into() }));
        assert!(events.contains(&ConnectorEvent::Rssi(-60)));
        assert!(c.is_connected());
        assert_eq!(c.trust.id(), Some("100"));
        let saved = std::env::temp_dir().join(format!("oasis-conn-approve-{}", std::process::id())).join("trusted_device.json");
        assert_eq!(TrustedDevice::load(saved).id(), Some("100"), "remembered on disk");
    }

    #[test]
    fn an_ignored_pad_is_not_offered_again() {
        let (mut c, fake) = connector("ignore", None);
        c.poll(t(0));
        c.ignore("100");
        for at in [30_000, 60_000, 600_000] {
            assert!(c.poll(t(at)).is_empty());
        }
        assert_eq!(fake.with(|s| s.connects), 0);
    }

    #[test]
    fn a_trusted_pad_connects_on_the_first_scan_without_asking() {
        let (mut c, _) = connector("trusted", Some("100"));
        let events = c.poll(t(0));
        assert!(c.is_connected());
        assert!(!events.iter().any(|e| matches!(e, ConnectorEvent::DiscoveredPad { .. })));
    }

    #[test]
    fn approving_cannot_replace_the_trusted_pad() {
        let (mut c, fake) = connector("replace", Some("999"));
        c.pair("100");
        assert!(c.poll(t(0)).is_empty(), "other pads are neither offered nor connected");
        assert_eq!(fake.with(|s| s.connects), 0);
        assert_eq!(c.trust.id(), Some("999"));
    }

    fn pair_failed(events: &[ConnectorEvent]) -> Option<(String, bool)> {
        events.iter().find_map(|e| match e {
            ConnectorEvent::PairFailed { id, trusted, .. } => Some((id.clone(), *trusted)),
            _ => None,
        })
    }

    #[test]
    fn a_failed_pairing_is_reported_and_only_retried_when_the_person_asks_again() {
        let (mut c, fake) = connector("pairfail", None);
        fake.with(|s| s.connect_results = VecDeque::from([false]));
        c.poll(t(0));
        c.pair("100");
        let events = c.poll(t(100));
        assert_eq!(pair_failed(&events), Some(("100".into(), false)));
        assert_eq!(c.trust.id(), None, "a failed pairing trusts nothing");

        // Not retried on its own: the approval was dropped.
        c.poll(t(5000));
        assert_eq!(fake.with(|s| s.connects), 1);

        // "Pair" again: connects and is trusted.
        c.pair("100");
        c.poll(t(10_000));
        assert!(c.is_connected());
        assert_eq!(c.trust.id(), Some("100"));
    }

    #[test]
    fn the_trusted_pad_asks_to_pair_again_only_when_its_pairing_is_broken() {
        let (mut c, fake) = connector("broken", Some("100"));
        fake.with(|s| s.connect_results = VecDeque::from([false]));
        assert_eq!(pair_failed(&c.poll(t(0))), None, "a plain connect failure is retried quietly");

        fake.with(|s| {
            s.connect_results = VecDeque::from([false]);
            s.refuse_with = Some(PlatformError::NotPaired("refused to pair".into()));
        });
        let events = c.poll(t(10_000));
        assert_eq!(pair_failed(&events), Some(("100".into(), true)));
        assert_eq!(c.trust.id(), Some("100"), "still trusted until the person chooses Pair again");
    }

    #[test]
    fn pair_again_forgets_the_trusted_pad_and_offers_the_pads_in_range() {
        let (mut c, fake) = connector("forget", Some("999"));
        fake.with(|s| s.pads = vec![pad("999"), pad("100")]);
        c.poll(t(0));
        assert!(c.is_connected());

        let events = c.forget();
        assert!(events.contains(&ConnectorEvent::Disconnected));
        assert!(!c.is_connected());
        assert_eq!(fake.with(|s| s.forgotten.clone()), ["999"], "the stale OS pairing is dropped");
        assert_eq!(c.trust.id(), None);

        let events = c.poll(t(100));
        assert!(events.contains(&discovered("999")) && events.contains(&discovered("100")));
        c.pair("100");
        c.poll(t(200));
        assert_eq!(c.trust.id(), Some("100"));
    }

    #[test]
    fn a_hand_opened_picker_offers_other_pads_and_replaces_the_trusted_one_only_on_pair() {
        let (mut c, fake) = connector("browse", Some("999"));
        fake.with(|s| s.pads = vec![pad("999"), pad("100")]);
        c.poll(t(0));
        assert!(c.is_connected());

        let events = c.browse(true, t(1000));
        assert!(events.contains(&ConnectorEvent::Disconnected), "the trusted link is let go for now");
        let events = c.poll(t(1100));
        assert_eq!(events, [discovered("100")], "only the other pad is offered; the trusted one waits");
        assert!(!c.is_connected());
        assert_eq!(c.trust.id(), Some("999"), "nothing is replaced by looking");

        // Closed without choosing: the trusted pad comes back.
        c.browse(false, t(2000));
        c.poll(t(2100));
        assert!(c.is_connected());
        assert_eq!(c.trust.id(), Some("999"));

        // Opened again and a pad chosen: it replaces the trusted one once it connects.
        c.browse(true, t(10_000));
        c.pair("100");
        c.poll(t(10_100));
        assert_eq!(c.trust.id(), Some("100"));
    }

    #[test]
    fn a_hand_opened_picker_runs_out_and_the_trusted_pad_returns() {
        let (mut c, fake) = connector("browse-expiry", Some("999"));
        fake.with(|s| s.pads = vec![pad("999")]);
        c.browse(true, t(0));
        c.poll(t(0));
        assert!(!c.is_connected());
        c.poll(t(130_000));
        assert!(c.is_connected());
    }

    #[test]
    fn once_a_pad_is_trusted_others_are_ignored() {
        let (mut c, fake) = connector("others", Some("999"));
        c.poll(t(0));
        assert!(!c.is_connected());
        assert_eq!(fake.with(|s| s.connects), 0);
    }

    #[test]
    fn a_refused_connect_backs_off_and_retries_after_the_cooldown_and_debounce() {
        let (mut c, fake) = connector("backoff", Some("100"));
        fake.with(|s| s.connect_results = VecDeque::from([false]));

        let events = c.poll(t(0));
        assert!(!c.is_connected());
        assert!(has_status(&events, PadStatus::Scanning));
        assert!(events.contains(&ConnectorEvent::ConnectRefused("refused".into())), "the reason is passed on");
        assert!(!events.iter().any(|e| matches!(e, ConnectorEvent::UnavailableReason(_))), "not a Bluetooth-off state");
        assert_eq!(fake.with(|s| s.connects), 1);

        // Rescan delay (400 ms) has not passed.
        c.poll(t(300));
        assert_eq!(fake.with(|s| s.scans), 1);
        // Scans again, but the 1.5 s cooldown and the 2.5 s spacing still hold the connect.
        c.poll(t(2000));
        assert_eq!(fake.with(|s| s.scans), 2);
        assert_eq!(fake.with(|s| s.connects), 1);
        // Spacing passed: connects.
        c.poll(t(2600));
        assert!(c.is_connected());
        assert_eq!(fake.with(|s| s.connects), 2);
    }

    #[test]
    fn notifications_are_passed_on_as_raw_bytes() {
        let (mut c, fake) = connector("notify", Some("100"));
        c.poll(t(0));
        fake.with(|s| s.notifications.push_back(b"BTN:1:D\n".to_vec()));
        assert_eq!(c.poll(t(10)), [ConnectorEvent::Notification(b"BTN:1:D\n".to_vec())]);
        assert!(c.poll(t(20)).is_empty());
    }

    #[test]
    fn losing_the_link_is_reported_and_scanning_resumes_after_the_delay() {
        let (mut c, fake) = connector("lost", Some("100"));
        c.poll(t(0));
        fake.with(|s| s.connected = false);
        let events = c.poll(t(1000));
        assert!(events.contains(&ConnectorEvent::Disconnected));
        assert!(has_status(&events, PadStatus::Disconnected));
        assert!(has_status(&events, PadStatus::Scanning));
        assert!(!c.is_connected());

        let scans = fake.with(|s| s.scans);
        c.poll(t(1200));
        assert_eq!(fake.with(|s| s.scans), scans, "still inside the 400 ms rescan delay");
        c.poll(t(1500));
        assert!(c.is_connected(), "reconnects at once: the disconnect cleared the back-off");
    }

    #[test]
    fn bluetooth_being_off_is_reported_and_retried() {
        let (mut c, fake) = connector("off", Some("100"));
        fake.with(|s| s.scan_error = Some(PlatformError::Unavailable("Bluetooth is off.".into())));
        let events = c.poll(t(0));
        assert!(has_status(&events, PadStatus::Unavailable));
        assert!(events.contains(&ConnectorEvent::UnavailableReason("Bluetooth is off.".into())));

        fake.with(|s| s.scan_error = None);
        c.poll(t(4000));
        assert!(!c.is_connected());
        c.poll(t(5000));
        assert!(c.is_connected());
    }

    #[test]
    fn pings_start_2_seconds_after_connecting_then_every_5_and_only_when_enabled() {
        let (mut c, fake) = connector("ping", Some("100"));
        c.poll(t(0));
        c.poll(t(3000));
        assert!(fake.with(|s| s.written.is_empty()), "pings are off until asked for");

        c.set_pings_enabled(true, t(10_000));
        c.poll(t(11_000));
        assert!(fake.with(|s| s.written.is_empty()));
        c.poll(t(12_000));
        assert_eq!(fake.with(|s| s.written.clone()), ["PING\n"]);
        c.poll(t(16_000));
        assert_eq!(fake.with(|s| s.written.len()), 1);
        c.poll(t(17_000));
        assert_eq!(fake.with(|s| s.written.len()), 2);

        c.set_pings_enabled(false, t(18_000));
        c.poll(t(40_000));
        assert_eq!(fake.with(|s| s.written.len()), 2);
    }

    #[test]
    fn pings_slow_to_two_minutes_once_the_pad_has_been_quiet_for_30_seconds() {
        let (mut c, fake) = connector("idle", Some("100"));
        c.poll(t(0));
        c.set_pings_enabled(true, t(0));
        c.poll(t(2000)); // first ping; next due at 7 s
        c.poll(t(7000));
        c.poll(t(12_000));
        c.poll(t(17_000));
        c.poll(t(22_000));
        c.poll(t(27_000));
        c.poll(t(32_000)); // 32 s since activity at t(0): idle, so the next is 120 s away
        let count = fake.with(|s| s.written.len());
        c.poll(t(100_000));
        assert_eq!(fake.with(|s| s.written.len()), count);
        c.poll(t(152_000));
        assert_eq!(fake.with(|s| s.written.len()), count + 1);
    }

    #[test]
    fn button_traffic_keeps_the_fast_ping_rate() {
        let (mut c, fake) = connector("active", Some("100"));
        c.poll(t(0));
        c.set_pings_enabled(true, t(0));
        fake.with(|s| s.notifications.push_back(b"BTN:0:D\n".to_vec()));
        c.poll(t(29_000));
        c.poll(t(29_001));
        assert!(!c.policy.link_idle(t(40_000)));
    }

    #[test]
    fn looking_stops_after_three_empty_scans_until_scan_again() {
        let (mut c, fake) = connector("notfound", Some("100"));
        fake.with(|s| s.pads.clear());
        assert!(c.poll(t(0)).is_empty());
        assert!(c.poll(t(2000)).is_empty());
        assert_eq!(c.poll(t(4000)), [ConnectorEvent::Status(PadStatus::NotFound)]);
        assert!(c.stopped());
        c.poll(t(60_000));
        assert_eq!(fake.with(|s| s.scans), 3, "no scan once stopped");

        fake.with(|s| s.pads = vec![pad("100")]);
        assert_eq!(c.rescan(), [ConnectorEvent::Status(PadStatus::Scanning)]);
        c.poll(t(61_000));
        assert!(c.is_connected());
    }

    #[test]
    fn sending_needs_a_link() {
        let (mut c, fake) = connector("send", Some("100"));
        assert!(c.send(&HostCommand::Ping).is_err());
        c.poll(t(0));
        c.send(&HostCommand::Ping).unwrap();
        assert_eq!(fake.with(|s| s.written.clone()), ["PING\n"]);
    }
}
