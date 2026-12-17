//! Tells the phone when the hive mind changes: a linked computer connects to or disconnects from
//! this one.
//!
//! A change is reported only once it has held for [`SETTLE`], so a quick redial (a Wi-Fi blip, a
//! route failover) stays quiet and the Signal heartbeats have settled which computer answers. Only
//! the computer that answers Signal sends a connect notice, so the phone hears it once. When the
//! link between two computers that both run Signal breaks, each of them sees the other leave and
//! reports it from its own side, which also shows the phone that both are still running.

use std::collections::HashMap;
use std::time::{Duration, Instant};

/// The first words of every hive mind message, so its own echo is never posted to the chat.
pub(crate) const PREFIX: &str = "Consilium hive mind:";
/// How long a connect or disconnect must hold before it is reported.
pub(crate) const SETTLE: Duration = Duration::from_secs(20);
/// After Signal comes up, or the link is switched on, computers reconnect on their own: that is
/// folded into the baseline instead of reported one by one.
pub(crate) const STARTUP_QUIET: Duration = Duration::from_secs(45);
/// How often the posting worker looks at the link.
pub(crate) const CHECK_EVERY: Duration = Duration::from_secs(2);

/// One paired computer as the link sees it right now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Member {
    pub id: String,
    pub name: String,
    pub connected: bool,
    /// Reliable packets waiting for it to acknowledge.
    pub queued: usize,
}

/// The hive mind as this computer sees it right now.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Snapshot {
    pub enabled: bool,
    /// This computer's own name.
    pub me: String,
    pub members: Vec<Member>,
    /// Most packets queued per computer before new sends are refused.
    pub queue_limit: usize,
    /// Which run of the link this is: it changes each time the link is started, so an off/on
    /// cycle that falls entirely between two readings is still seen as a switch-off.
    pub run: u64,
}

impl Snapshot {
    /// Computers in the hive mind right now, this one included.
    fn online(&self) -> usize {
        1 + self.members.iter().filter(|m| m.connected).count()
    }
}

/// A settled change to report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Change {
    pub id: String,
    pub name: String,
    pub connected: bool,
}

#[derive(Debug)]
pub(crate) struct Watch {
    /// The last state reported (or silently accepted) for each paired computer.
    baseline: Option<HashMap<String, bool>>,
    /// A state that differs from the baseline, and since when it has been seen.
    pending: HashMap<String, (bool, Instant)>,
    quiet_until: Instant,
    last_check: Option<Instant>,
    /// Computers whose queue was reported as backed up and not yet as drained.
    backed_up: std::collections::HashSet<String>,
    /// The link was switched off: the quiet period starts again when it comes back on.
    quiet_on_return: bool,
    /// Notices the phone hasn't received yet, oldest first. A failed send stays here and is
    /// tried again on the next check.
    unsent: std::collections::VecDeque<Notice>,
    /// The link run last seen switched on.
    run: Option<u64>,
}

/// A notice waiting for the phone.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Notice {
    /// Connection changes not yet reported, at most one per computer (the newest). Its text is
    /// written when it is sent, so the "Linked now" count is current.
    Hive(Vec<Change>),
    Backlog(String),
}

/// Notices kept for a phone that can't be reached; older ones are dropped beyond this.
const MAX_UNSENT: usize = 8;

impl Watch {
    pub(crate) fn new(now: Instant) -> Self {
        Self { baseline: None, pending: HashMap::new(), quiet_until: now + STARTUP_QUIET, last_check: None, backed_up: Default::default(), quiet_on_return: false, unsent: Default::default(), run: None }
    }

    /// Whether it is time to look at the link again.
    pub(crate) fn due(&mut self, now: Instant) -> bool {
        if self.last_check.is_some_and(|last| now.duration_since(last) < CHECK_EVERY) {
            return false;
        }
        self.last_check = Some(now);
        true
    }

    /// Settled changes since the last call.
    pub(crate) fn observe(&mut self, snap: &Snapshot, now: Instant) -> Vec<Change> {
        if !snap.enabled || snap.members.is_empty() {
            self.link_switched_off();
            return Vec::new();
        }
        if self.restarted(snap) {
            // Switched off and on again since the last reading: the same as seeing it off.
            self.link_switched_off();
        }
        if std::mem::take(&mut self.quiet_on_return) {
            self.quiet_until = now + STARTUP_QUIET;
        }
        let current: HashMap<String, bool> = snap.members.iter().map(|m| (m.id.clone(), m.connected)).collect();
        if self.baseline.is_none() || now < self.quiet_until {
            self.baseline = Some(current);
            self.pending.clear();
            return Vec::new();
        }
        let baseline = self.baseline.as_mut().expect("set above");
        // A computer that was unpaired is simply forgotten.
        baseline.retain(|id, _| current.contains_key(id));
        self.pending.retain(|id, _| current.contains_key(id));
        let mut changes = Vec::new();
        for member in &snap.members {
            // A newly paired computer starts as "not connected", so its first connection is news.
            let was = baseline.get(&member.id).copied().unwrap_or(false);
            if member.connected == was {
                self.pending.remove(&member.id);
                continue;
            }
            match self.pending.get(&member.id) {
                Some(&(state, since)) if state == member.connected => {
                    if now.duration_since(since) >= SETTLE {
                        baseline.insert(member.id.clone(), member.connected);
                        self.pending.remove(&member.id);
                        changes.push(Change { id: member.id.clone(), name: member.name.clone(), connected: member.connected });
                    }
                }
                _ => {
                    self.pending.insert(member.id.clone(), (member.connected, now));
                }
            }
        }
        changes
    }
}

impl Watch {
    /// Adds new notices behind any that haven't been sent. Unsent connection changes are kept
    /// per computer: a newer change for the same computer replaces its older one, and changes for
    /// other computers are kept, so a later Laptop disconnect can't hide an unsent Mac one.
    pub(crate) fn queue(&mut self, changes: Vec<Change>, backlog: Option<String>) {
        if !changes.is_empty() {
            let mut merged = match self.unsent.iter().position(|n| matches!(n, Notice::Hive(_))) {
                Some(i) => match self.unsent.remove(i) {
                    Some(Notice::Hive(old)) => old,
                    _ => Vec::new(),
                },
                None => Vec::new(),
            };
            for change in changes {
                merged.retain(|old| old.id != change.id);
                merged.push(change);
            }
            self.unsent.push_back(Notice::Hive(merged));
        }
        if let Some(text) = backlog {
            self.unsent.push_back(Notice::Backlog(text));
        }
        while self.unsent.len() > MAX_UNSENT {
            self.unsent.pop_front();
        }
    }

    /// Whether the link was restarted since the last reading that saw it on. Records this run.
    fn restarted(&mut self, snap: &Snapshot) -> bool {
        if !snap.enabled {
            return false;
        }
        self.run.replace(snap.run).is_some_and(|run| run != snap.run)
    }

    /// Switched off or nothing paired: the human did that, so it isn't news. Start quiet again
    /// when it comes back, and drop unsent connection notices.
    fn link_switched_off(&mut self) {
        if self.baseline.take().is_some() {
            self.quiet_on_return = true;
        }
        self.pending.clear();
        self.forget_connection_notices();
    }

    /// Drops unsent connection changes: with the link switched off they describe connections
    /// that no longer exist, and the human switched it off, so it isn't news.
    pub(crate) fn forget_connection_notices(&mut self) {
        self.unsent.retain(|n| !matches!(n, Notice::Hive(_)));
    }

    /// Sends waiting notices in order, stopping at the first failure so it is retried later.
    /// `snapshot` is read again before each connection notice, so a computer that reconnects
    /// while an earlier notice is being sent isn't announced as disconnected by the next one.
    /// A change for a computer that is no longer paired is dropped. A change whose state the link
    /// now contradicts (a reconnect still settling) is held back, not dropped: it goes out if the
    /// link matches it again, and is otherwise replaced by the next settled change for that
    /// computer. So a late send can't say "Mac disconnected" beside "Linked now: 3 of 3", and a
    /// brief reconnect can't erase a disconnect the phone never got. Held changes don't block the
    /// notices behind them.
    ///
    /// `snapshot` also says whether this computer answers Signal right now, read at the same
    /// moment, so a responder handover during an earlier send is honoured by the next notice.
    /// A snapshot showing the link switched off is handled as the switch-off itself: connection
    /// notices are dropped and the full quiet period starts again when it comes back on.
    pub(crate) fn flush(&mut self, mut snapshot: impl FnMut() -> (Snapshot, bool), mut send: impl FnMut(&str) -> bool) {
        let mut i = 0;
        while i < self.unsent.len() {
            let sent = match &mut self.unsent[i] {
                Notice::Hive(changes) => {
                    let (snap, answers_signal) = snapshot();
                    if !snap.enabled || snap.members.is_empty() {
                        // The link was switched off: its paired computers are still listed,
                        // but no connection notice about them is current any more. Everything
                        // before `i` was a held connection notice, so after dropping them all
                        // the queue from the front is the unsent warnings, still in order.
                        self.link_switched_off();
                        i = 0;
                        continue;
                    }
                    // `self.run` is read directly: `changes` still borrows `self.unsent`.
                    if self.run.replace(snap.run).is_some_and(|run| run != snap.run) {
                        // Switched off and on again since the last reading: these connection
                        // notices belong to the previous run, and the quiet period starts over.
                        self.link_switched_off();
                        i = 0;
                        continue;
                    }
                    changes.retain(|c| snap.members.iter().any(|m| m.id == c.id));
                    let (now, held): (Vec<Change>, Vec<Change>) = changes
                        .drain(..)
                        .partition(|c| snap.members.iter().any(|m| m.id == c.id && m.connected == c.connected));
                    *changes = held;
                    let ok = match message(&snap, &now, answers_signal) {
                        Some(text) => send(&text),
                        None => true,
                    };
                    if !ok {
                        // Put the unsent ones back in front of the held ones, in their old order.
                        let mut all = now;
                        all.append(changes);
                        *changes = all;
                        return;
                    }
                    if changes.is_empty() {
                        self.unsent.remove(i);
                    } else {
                        i += 1;
                    }
                    continue;
                }
                Notice::Backlog(text) => send(text),
            };
            if !sent {
                return;
            }
            self.unsent.remove(i);
        }
    }

    /// A warning when a linked computer's queue passes half full, and an all-clear once it is
    /// back under a tenth, each said once. A queue that keeps growing means it isn't taking
    /// packets, and once full every new message to it is refused.
    pub(crate) fn backlog(&mut self, snap: &Snapshot) -> Option<String> {
        if !snap.enabled || snap.queue_limit == 0 {
            return None;
        }
        self.backed_up.retain(|id| snap.members.iter().any(|m| &m.id == id));
        let mut lines = Vec::new();
        for m in &snap.members {
            if m.queued * 2 >= snap.queue_limit && self.backed_up.insert(m.id.clone()) {
                lines.push(format!(
                    "⚠️ {} packets are waiting for {} ({}% of the queue). Sync with it is falling behind; once the queue is full, new messages to it are refused.",
                    m.queued, m.name, m.queued * 100 / snap.queue_limit
                ));
            } else if m.queued * 10 < snap.queue_limit && self.backed_up.remove(&m.id) {
                lines.push(format!("✅ {} has caught up ({} packets waiting).", m.name, m.queued));
            }
        }
        (!lines.is_empty()).then(|| format!("{PREFIX}\n{}", lines.join("\n")))
    }
}

fn names(list: &[&str]) -> String {
    match list {
        [] => String::new(),
        [one] => (*one).to_string(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// The Signal message for `changes`, or `None` when this computer should stay quiet: connect
/// notices come only from the computer that answers Signal.
pub(crate) fn message(snap: &Snapshot, changes: &[Change], answers_signal: bool) -> Option<String> {
    let joined: Vec<&str> = changes.iter().filter(|c| c.connected).map(|c| c.name.as_str()).collect();
    let left: Vec<&str> = changes.iter().filter(|c| !c.connected).map(|c| c.name.as_str()).collect();
    let joined = if answers_signal { joined } else { Vec::new() };
    if joined.is_empty() && left.is_empty() {
        return None;
    }
    let me = if snap.me.trim().is_empty() { "this computer" } else { snap.me.trim() };
    let mut lines = vec![PREFIX.to_string()];
    if !joined.is_empty() {
        lines.push(format!("🟢 {} connected to {me}.", names(&joined)));
    }
    if !left.is_empty() {
        lines.push(format!("🔴 {} disconnected from {me}.", names(&left)));
    }
    let online = snap.online();
    if online == 1 {
        lines.push(format!("{me} is working on its own; its work syncs when the others reconnect."));
    } else {
        lines.push(format!("Linked now: {online} of {} computers.", snap.members.len() + 1));
    }
    Some(lines.join("\n"))
}

/// One line for the receipt sent with each phone message, e.g. "Hive mind: Mac connected,
/// Laptop disconnected." `None` when the link is off or nothing is paired.
pub(crate) fn receipt_line(snap: &Snapshot) -> Option<String> {
    if !snap.enabled || snap.members.is_empty() {
        return None;
    }
    let parts: Vec<String> = snap
        .members
        .iter()
        .map(|m| format!("{} {}", m.name, if m.connected { "connected" } else { "disconnected" }))
        .collect();
    Some(format!("Hive mind: {}.", parts.join(", ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snap(members: &[(&str, bool)]) -> Snapshot {
        Snapshot {
            enabled: true,
            me: "Windows PC".into(),
            members: members
                .iter()
                .map(|(id, connected)| Member { id: (*id).into(), name: format!("{id} name"), connected: *connected, queued: 0 })
                .collect(),
            queue_limit: 5000,
            run: 1,
        }
    }

    fn past_quiet(start: Instant) -> Instant {
        start + STARTUP_QUIET + Duration::from_millis(1)
    }

    #[test]
    fn startup_reconnects_are_folded_into_the_baseline() {
        let start = Instant::now();
        let mut watch = Watch::new(start);
        assert!(watch.observe(&snap(&[("mac", false)]), start).is_empty());
        assert!(watch.observe(&snap(&[("mac", true)]), start + Duration::from_secs(5)).is_empty());
        // Still connected after the quiet period: nothing to report.
        assert!(watch.observe(&snap(&[("mac", true)]), past_quiet(start) + SETTLE).is_empty());
    }

    #[test]
    fn a_change_is_reported_once_after_it_settles() {
        let start = Instant::now();
        let mut watch = Watch::new(start);
        let t = past_quiet(start);
        watch.observe(&snap(&[("mac", true)]), t);
        assert!(watch.observe(&snap(&[("mac", false)]), t + Duration::from_secs(1)).is_empty());
        assert!(watch.observe(&snap(&[("mac", false)]), t + Duration::from_secs(10)).is_empty());
        let changes = watch.observe(&snap(&[("mac", false)]), t + Duration::from_secs(1) + SETTLE);
        assert_eq!(changes, vec![Change { id: "mac".into(), name: "mac name".into(), connected: false }]);
        assert!(watch.observe(&snap(&[("mac", false)]), t + SETTLE * 3).is_empty(), "reported once");
        // And back again.
        let back = t + SETTLE * 4;
        assert!(watch.observe(&snap(&[("mac", true)]), back).is_empty());
        assert_eq!(watch.observe(&snap(&[("mac", true)]), back + SETTLE).len(), 1);
    }

    #[test]
    fn a_quick_redial_stays_quiet() {
        let start = Instant::now();
        let mut watch = Watch::new(start);
        let t = past_quiet(start);
        watch.observe(&snap(&[("mac", true)]), t);
        watch.observe(&snap(&[("mac", false)]), t + Duration::from_secs(1));
        watch.observe(&snap(&[("mac", true)]), t + Duration::from_secs(4));
        assert!(watch.observe(&snap(&[("mac", true)]), t + SETTLE * 2).is_empty());
        // A flap restarts the settle timer instead of reporting the older state.
        watch.observe(&snap(&[("mac", false)]), t + SETTLE * 3);
        watch.observe(&snap(&[("mac", true)]), t + SETTLE * 3 + Duration::from_secs(1));
        watch.observe(&snap(&[("mac", false)]), t + SETTLE * 3 + Duration::from_secs(2));
        assert!(watch.observe(&snap(&[("mac", false)]), t + SETTLE * 4).is_empty());
        assert_eq!(watch.observe(&snap(&[("mac", false)]), t + SETTLE * 4 + Duration::from_secs(2)).len(), 1);
    }

    #[test]
    fn switching_the_link_off_is_silent_and_restarts_the_quiet_period() {
        let start = Instant::now();
        let mut watch = Watch::new(start);
        let t = past_quiet(start);
        watch.observe(&snap(&[("mac", true)]), t);
        let mut off = snap(&[("mac", false)]);
        off.enabled = false;
        assert!(watch.observe(&off, t + Duration::from_secs(1)).is_empty());
        assert!(watch.observe(&off, t + SETTLE * 2).is_empty());
        let on = t + SETTLE * 3;
        assert!(watch.observe(&snap(&[("mac", false)]), on).is_empty());
        assert!(watch.observe(&snap(&[("mac", true)]), on + Duration::from_secs(5)).is_empty());
        assert!(watch.observe(&snap(&[("mac", true)]), on + Duration::from_secs(5) + SETTLE).is_empty());
    }

    #[test]
    fn a_newly_paired_computer_is_announced_when_it_connects_and_unpaired_ones_are_forgotten() {
        let start = Instant::now();
        let mut watch = Watch::new(start);
        let t = past_quiet(start);
        watch.observe(&snap(&[("mac", true)]), t);
        watch.observe(&snap(&[("mac", true), ("laptop", true)]), t + Duration::from_secs(1));
        let changes = watch.observe(&snap(&[("mac", true), ("laptop", true)]), t + Duration::from_secs(1) + SETTLE);
        assert_eq!(changes, vec![Change { id: "laptop".into(), name: "laptop name".into(), connected: true }]);
        assert!(watch.observe(&snap(&[("laptop", true)]), t + SETTLE * 3).is_empty(), "unpairing is not a disconnect");
    }

    #[test]
    fn checks_are_throttled() {
        let start = Instant::now();
        let mut watch = Watch::new(start);
        assert!(watch.due(start));
        assert!(!watch.due(start + Duration::from_millis(500)));
        assert!(watch.due(start + CHECK_EVERY));
    }

    #[test]
    fn messages_name_both_sides_and_the_size_of_the_hive() {
        let now = snap(&[("mac", true), ("laptop", false)]);
        let joined = [Change { id: "Lukes-MBP".into(), name: "Lukes-MBP".into(), connected: true }];
        let text = message(&now, &joined, true).unwrap();
        assert!(text.contains("Lukes-MBP connected to Windows PC."), "{text}");
        assert!(text.contains("Linked now: 2 of 3 computers."), "{text}");
        assert_eq!(message(&now, &joined, false), None, "only the computer that answers Signal announces a connect");

        let alone = snap(&[("mac", false)]);
        let left = [Change { id: "Lukes-MBP".into(), name: "Lukes-MBP".into(), connected: false }];
        let text = message(&alone, &left, false).unwrap();
        assert!(text.contains("🔴 Lukes-MBP disconnected from Windows PC."), "{text}");
        assert!(text.contains("working on its own"), "{text}");

        let both = [
            Change { id: "A".into(), name: "A".into(), connected: false },
            Change { id: "B".into(), name: "B".into(), connected: false },
            Change { id: "C".into(), name: "C".into(), connected: false },
        ];
        assert!(message(&alone, &both, true).unwrap().contains("A, B and C disconnected"));
        assert_eq!(message(&alone, &[], true), None);
    }

    #[test]
    fn a_backed_up_queue_is_reported_once_and_then_its_recovery() {
        let mut watch = Watch::new(Instant::now());
        let mut s = snap(&[("mac", true)]);
        s.members[0].queued = 2400;
        assert_eq!(watch.backlog(&s), None, "under half full");
        s.members[0].queued = 2600;
        let warning = watch.backlog(&s).unwrap();
        assert!(warning.starts_with(PREFIX) && warning.contains("2600 packets are waiting for mac name (52% of the queue)"), "{warning}");
        s.members[0].queued = 4900;
        assert_eq!(watch.backlog(&s), None, "said once");
        s.members[0].queued = 1000;
        assert_eq!(watch.backlog(&s), None, "not yet drained");
        s.members[0].queued = 20;
        assert!(watch.backlog(&s).unwrap().contains("mac name has caught up"));
        assert_eq!(watch.backlog(&s), None);
    }

    fn change(id: &str, connected: bool) -> Change {
        Change { id: id.into(), name: format!("{id} name"), connected }
    }

    fn sent_by(watch: &mut Watch, snap: &Snapshot, ok: impl Fn(&str) -> bool) -> Vec<String> {
        let mut sent = Vec::new();
        watch.flush(|| (snap.clone(), true), |t| { sent.push(t.to_string()); ok(t) });
        sent
    }

    #[test]
    fn a_notice_that_fails_to_send_is_retried_in_order() {
        let mut watch = Watch::new(Instant::now());
        let now = snap(&[("mac", false)]);
        watch.queue(vec![change("mac", false)], Some("queue warning".into()));
        assert_eq!(sent_by(&mut watch, &now, |_| false).len(), 1, "stops at the first failure");
        let sent = sent_by(&mut watch, &now, |t| t != "queue warning");
        assert!(sent[0].contains("mac name disconnected") && sent[1] == "queue warning", "{sent:?}");
        assert_eq!(sent_by(&mut watch, &now, |_| true), ["queue warning"], "the failed one is retried");
        assert!(sent_by(&mut watch, &now, |_| true).is_empty(), "nothing left");
        for i in 0..MAX_UNSENT + 2 { watch.queue(Vec::new(), Some(format!("q{i}"))); }
        assert_eq!(sent_by(&mut watch, &now, |_| true).len(), MAX_UNSENT, "bounded");
    }

    #[test]
    fn unsent_connection_changes_are_kept_per_computer() {
        let mut watch = Watch::new(Instant::now());
        let now = snap(&[("mac", false), ("laptop", false)]);
        watch.queue(vec![change("mac", false)], None);
        watch.flush(|| (now.clone(), true), |_| false);
        // A later Laptop disconnect keeps the unsent Mac one.
        watch.queue(vec![change("laptop", false)], None);
        let sent = sent_by(&mut watch, &now, |_| true);
        assert_eq!(sent.len(), 1, "{sent:?}");
        assert!(sent[0].contains("mac name and laptop name disconnected"), "{sent:?}");
        // A newer change for the same computer replaces its older one.
        watch.queue(vec![change("mac", false)], None);
        watch.queue(vec![change("mac", true)], None);
        let back = snap(&[("mac", true), ("laptop", false)]);
        let sent = sent_by(&mut watch, &back, |_| true);
        assert_eq!(sent.len(), 1);
        assert!(sent[0].contains("mac name connected") && !sent[0].contains("disconnected"), "{sent:?}");
        // On a computer that doesn't announce connects, a reverted disconnect says nothing.
        watch.queue(vec![change("mac", false)], None);
        watch.queue(vec![change("mac", true)], None);
        watch.flush(|| (back.clone(), false), |t| panic!("nothing to say: {t}"));
    }

    #[test]
    fn a_retried_notice_drops_changes_the_link_no_longer_shows() {
        let mut watch = Watch::new(Instant::now());
        watch.queue(vec![change("mac", false)], None);
        watch.flush(|| (snap(&[("mac", false), ("laptop", true), ("pc", true)]), true), |_| false);
        // Signal recovers while the Mac's reconnect is still settling: the disconnect is held, not sent.
        let all_up = snap(&[("mac", true), ("laptop", true), ("pc", true)]);
        watch.flush(|| (all_up.clone(), true), |t| panic!("stale notice: {t}"));
        // An unpaired computer's unsent disconnect is dropped while another stays paired.
        watch.queue(vec![change("mac", false), change("laptop", false)], None);
        watch.flush(|| (snap(&[("mac", false), ("laptop", false)]), true), |_| false);
        let sent = sent_by(&mut watch, &snap(&[("laptop", false)]), |_| true);
        assert_eq!(sent.len(), 1, "{sent:?}");
        assert!(sent[0].contains("laptop name disconnected") && !sent[0].contains("mac name"), "{sent:?}");
    }

    #[test]
    fn a_brief_reconnect_holds_an_undelivered_disconnect_instead_of_erasing_it() {
        let mut watch = Watch::new(Instant::now());
        let down = snap(&[("mac", false), ("laptop", true)]);
        watch.queue(vec![change("mac", false)], Some("queue warning".into()));
        watch.flush(|| (down.clone(), true), |_| false);
        // Signal recovers during an unsettled reconnect: the disconnect is held, the warning behind it still goes.
        let up = snap(&[("mac", true), ("laptop", true)]);
        assert_eq!(sent_by(&mut watch, &up, |_| true), ["queue warning"]);
        // The Mac drops again before the reconnect settled: the phone now gets the disconnect.
        let sent = sent_by(&mut watch, &down, |_| true);
        assert_eq!(sent.len(), 1, "{sent:?}");
        assert!(sent[0].contains("mac name disconnected"), "{sent:?}");
        // A settled reconnect replaces a held disconnect.
        watch.queue(vec![change("mac", false)], None);
        watch.flush(|| (up.clone(), true), |_| panic!("held"));
        watch.queue(vec![change("mac", true)], None);
        let sent = sent_by(&mut watch, &up, |_| true);
        assert!(sent.len() == 1 && sent[0].contains("mac name connected") && !sent[0].contains("disconnected"), "{sent:?}");
    }

    #[test]
    fn each_connection_notice_reads_the_link_again() {
        let mut watch = Watch::new(Instant::now());
        watch.queue(vec![change("mac", false)], None);
        watch.queue(Vec::new(), Some("queue warning".into()));
        // Push a second connection notice behind the warning (a held change is re-queued after it).
        watch.unsent.push_back(Notice::Hive(vec![change("mac", false)]));
        let mut reads = 0;
        let mut sent = Vec::new();
        // The Mac reconnects while the first notice is being sent.
        watch.flush(
            || { reads += 1; (if reads == 1 { snap(&[("mac", false)]) } else { snap(&[("mac", true)]) }, true) },
            |t| { sent.push(t.to_string()); true },
        );
        assert_eq!(reads, 2, "read once per connection notice");
        assert_eq!(sent.len(), 2, "{sent:?}");
        assert!(sent[0].contains("mac name disconnected") && sent[1] == "queue warning", "{sent:?}");
    }

    #[test]
    fn a_change_during_an_earlier_send_reaches_the_next_connection_notice() {
        use std::cell::Cell;
        for (after, expect_held) in [("reconnected", true), ("switched off", false)] {
            let mut watch = Watch::new(Instant::now());
            watch.unsent.push_back(Notice::Backlog("queue warning".into()));
            watch.unsent.push_back(Notice::Hive(vec![change("mac", false)]));
            // The link is as it was when the check began until the warning has gone out.
            let warned = Cell::new(false);
            let mut sent = Vec::new();
            watch.flush(
                || (match (warned.get(), after) {
                    (false, _) => snap(&[("mac", false)]),
                    (true, "reconnected") => snap(&[("mac", true)]),
                    (true, _) => { let mut off = snap(&[("mac", false)]); off.enabled = false; off }
                }, true),
                |t| { warned.set(true); sent.push(t.to_string()); true },
            );
            assert_eq!(sent, ["queue warning"], "{after}: no stale disconnect");
            assert_eq!(!watch.unsent.is_empty(), expect_held, "{after}");
        }
    }

    #[test]
    fn the_responder_is_read_again_with_each_connection_notice() {
        use std::cell::Cell;
        // (answers before the warning, answers after it, the connect must be sent)
        for (before, after, expect_sent) in [(true, false, false), (false, true, true)] {
            let mut watch = Watch::new(Instant::now());
            watch.unsent.push_back(Notice::Backlog("queue warning".into()));
            watch.unsent.push_back(Notice::Hive(vec![change("mac", true)]));
            let warned = Cell::new(false);
            let mut sent = Vec::new();
            watch.flush(
                || (snap(&[("mac", true)]), if warned.get() { after } else { before }),
                |t| { warned.set(true); sent.push(t.to_string()); true },
            );
            assert_eq!(sent.len(), 1 + expect_sent as usize, "{before}->{after}: {sent:?}");
            if expect_sent {
                assert!(sent[1].contains("mac name connected"), "{sent:?}");
            }
        }
    }

    #[test]
    fn a_switch_off_seen_while_retrying_restarts_the_full_quiet_period() {
        let start = Instant::now();
        let mut watch = Watch::new(start);
        let t = past_quiet(start);
        watch.observe(&snap(&[("mac", true)]), t);
        watch.queue(vec![change("mac", false)], None);
        // Only the retry sees the link switched off; it is back on before the next check.
        let mut off = snap(&[("mac", true)]);
        off.enabled = false;
        watch.flush(|| (off.clone(), true), |t| panic!("nothing to say: {t}"));
        let later = t + Duration::from_secs(20);
        assert!(watch.observe(&snap(&[("mac", false)]), later).is_empty());
        assert!(watch.observe(&snap(&[("mac", false)]), later + SETTLE).is_empty(), "still in the quiet period");
        assert!(watch.observe(&snap(&[("mac", false)]), later + STARTUP_QUIET + SETTLE).is_empty(), "the quiet period folds the state into the baseline");
    }

    #[test]
    fn an_off_on_cycle_between_readings_is_a_switch_off() {
        let start = Instant::now();
        let t = past_quiet(start);
        // Seen by the retry: the queued disconnect is dropped, not sent.
        let mut watch = Watch::new(start);
        watch.observe(&snap(&[("mac", true)]), t);
        watch.queue(vec![change("mac", false)], Some("backlog".into()));
        let mut next = snap(&[("mac", false)]);
        next.run = 2;
        let sent = sent_by(&mut watch, &next, |_| true);
        assert_eq!(sent, vec!["backlog".to_string()], "only the warning goes out");
        let later = t + Duration::from_secs(20);
        assert!(watch.observe(&next, later).is_empty());
        assert!(watch.observe(&next, later + SETTLE).is_empty(), "the quiet period started over");
        // Seen by a regular check: the full quiet period starts again.
        let mut watch = Watch::new(start);
        watch.observe(&snap(&[("mac", true)]), t);
        let later = t + Duration::from_secs(20);
        assert!(watch.observe(&next, later).is_empty());
        assert!(watch.observe(&next, later + SETTLE).is_empty(), "still in the quiet period");
        assert!(watch.observe(&next, later + STARTUP_QUIET + SETTLE).is_empty(), "folded into the baseline");
    }

    #[test]
    fn switching_the_link_off_drops_unsent_connection_notices() {
        let start = Instant::now();
        let mut watch = Watch::new(start);
        watch.queue(vec![change("mac", false)], Some("queue warning".into()));
        let mut off = snap(&[("mac", false)]);
        off.enabled = false;
        watch.observe(&off, past_quiet(start));
        assert_eq!(sent_by(&mut watch, &off, |_| true), ["queue warning"], "only the queue warning is left");
    }

    #[test]
    fn receipt_line_lists_each_paired_computer() {
        assert_eq!(
            receipt_line(&snap(&[("mac", true), ("laptop", false)])).as_deref(),
            Some("Hive mind: mac name connected, laptop name disconnected.")
        );
        assert_eq!(receipt_line(&snap(&[])), None);
        let mut off = snap(&[("mac", true)]);
        off.enabled = false;
        assert_eq!(receipt_line(&off), None);
    }
}
