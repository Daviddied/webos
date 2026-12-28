//! Bus d'événements (§5.4) : pub/sub par topics, motifs `*` (segment) et `>`
//! (suffixe), abonnements hôte (outbox) ou tâche (inbox). Deux voies :
//! - `emit_kernel_event` : événements noyau (`sys.*`, `task.*`, `fs.*`) —
//!   **broadcast hôte** (sub_id 0, sans abonnement) + copies aux abonnés ;
//! - `bus_publish` (syscall 0x14) : événements applicatifs (`ui.*`, topics
//!   libres) — livrés **uniquement** aux abonnés (CT-06 : un seul `ui.notify`).

use serde_json::Value;
use sys_api::{Errno, SubId, SysError, SysResult};

use crate::{Kernel, Subscription};

/// Correspondance motif/topic : `*` = un segment, `>` (final) = le reste.
#[must_use]
pub fn topic_match(pattern: &str, topic: &str) -> bool {
    let p: Vec<&str> = pattern.split('.').collect();
    let t: Vec<&str> = topic.split('.').collect();
    if p.is_empty() {
        return t.is_empty();
    }
    if *p.last().unwrap() == ">" {
        let prefix = &p[..p.len() - 1];
        if t.len() < prefix.len() {
            return false;
        }
        return prefix
            .iter()
            .zip(t.iter())
            .all(|(a, b)| *a == "*" || a == b);
    }
    if p.len() != t.len() {
        return false;
    }
    p.iter().zip(t.iter()).all(|(a, b)| *a == "*" || a == b)
}

/// Filtre de préfixe (fs_watch) sur `payload.path`.
fn prefix_ok(sub: &Subscription, payload: &Value) -> bool {
    match &sub.prefix {
        None => true,
        Some(prefix) => match payload.get("path").and_then(Value::as_str) {
            Some(p) => p == prefix || p.starts_with(&format!("{prefix}/")),
            None => false,
        },
    }
}

/// Un topic est valide : segments `[a-z0-9_]`, total ≤ 64 octets.
#[must_use]
pub fn valid_topic(topic: &str) -> bool {
    if topic.is_empty() || topic.len() > 64 {
        return false;
    }
    topic.split('.').all(|seg| {
        !seg.is_empty()
            && seg.len() <= 64
            && seg
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
    })
}

/// Un motif est valide : segments `[a-z0-9_]`, `*` ou `>` (final uniquement).
#[must_use]
pub fn valid_pattern(pattern: &str) -> bool {
    if pattern.is_empty() || pattern.len() > 64 {
        return false;
    }
    let segs: Vec<&str> = pattern.split('.').collect();
    for (i, seg) in segs.iter().enumerate() {
        let last = i == segs.len() - 1;
        if *seg == ">" {
            if !last {
                return false;
            }
        } else if *seg != "*"
            && !seg
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        {
            return false;
        }
    }
    true
}

impl Kernel {
    /// Événement noyau : broadcast hôte + copies aux abonnés correspondants.
    pub(crate) fn emit_kernel_event(&mut self, topic_name: &str, payload: Value) {
        self.queue_event(0, topic_name, payload.clone());
        let subs: Vec<Subscription> = self
            .subs
            .iter()
            .filter(|s| topic_match(&s.pattern, topic_name) && prefix_ok(s, &payload))
            .cloned()
            .collect();
        for s in subs {
            if s.to_host {
                self.queue_event(s.id, topic_name, payload.clone());
            } else {
                self.deliver_to_inbox(s.target_pid, topic_name, payload.clone(), self.uptime_ms);
            }
        }
    }

    /// Publication applicative (syscall 0x14) : abonnés uniquement.
    pub(crate) fn bus_publish(&mut self, topic_name: &str, payload: Value) -> SysResult<()> {
        if !valid_topic(topic_name) {
            return Err(SysError::new(Errno::Einval, "topic invalide"));
        }
        if !payload.is_object() {
            return Err(SysError::new(
                Errno::Einval,
                "payload doit être un objet JSON",
            ));
        }
        let subs: Vec<Subscription> = self
            .subs
            .iter()
            .filter(|s| topic_match(&s.pattern, topic_name) && prefix_ok(s, &payload))
            .cloned()
            .collect();
        for s in subs {
            if s.to_host {
                self.queue_event(s.id, topic_name, payload.clone());
            } else {
                self.deliver_to_inbox(s.target_pid, topic_name, payload.clone(), self.uptime_ms);
            }
        }
        Ok(())
    }

    /// Abonnement (sink hôte ou tâche). Retourne le sub_id.
    pub(crate) fn bus_subscribe(
        &mut self,
        pattern: &str,
        to_host: bool,
        target_pid: u32,
        prefix: Option<String>,
    ) -> SysResult<SubId> {
        if !valid_pattern(pattern) {
            return Err(SysError::new(Errno::Einval, "motif d'abonnement invalide"));
        }
        let id = self.next_sub_id;
        self.next_sub_id += 1;
        self.subs.push(Subscription {
            id,
            pattern: pattern.to_string(),
            to_host,
            target_pid,
            prefix,
        });
        Ok(id)
    }

    /// Désabonnement. `ENOENT` si sub_id inconnu.
    pub(crate) fn bus_unsubscribe(&mut self, sub: SubId) -> SysResult<()> {
        let before = self.subs.len();
        self.subs.retain(|s| s.id != sub);
        if self.subs.len() == before {
            return Err(SysError::new(Errno::Enoent, "abonnement inconnu"));
        }
        Ok(())
    }
}
