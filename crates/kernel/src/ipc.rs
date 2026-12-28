//! IPC (§5.5) : channels point-à-point bornés. L'hôte nbloque **jamais**
//! (`EAGAIN` si plein, `message:null` si vide) ; une tâche avec `block:true`
//! est mise en attente (`BlockReason::ChannelFull/Empty`) et réveillée par le
//! noyau (place libre, message, fermeture, timeout).

use std::collections::VecDeque;

use serde_json::{json, Value};
use sys_api::{ChannelId, Envelope, Errno, SysError, SysResult};

use crate::scheduler::BlockReason;
use crate::Kernel;

/// Un canal IPC borné (§5.5).
#[derive(Debug, Clone)]
pub struct Channel {
    /// Identifiant (jamais réattribué, §5.0.4).
    pub id: ChannelId,
    /// Capacité max (1..=1024).
    pub capacity: usize,
    /// File FIFO.
    pub queue: VecDeque<Envelope>,
    /// Fermé en écriture (les messages restants restent lisibles, puis ECANCELED).
    pub closed: bool,
}

/// Enveloppe en attente de place dans un canal plein.
#[derive(Debug, Clone)]
pub struct PendingSend {
    /// Message en attente.
    pub envelope: Envelope,
}

impl Kernel {
    /// Alloue un canal (id monotone, non réattribué).
    pub(crate) fn create_channel(&mut self, capacity: usize) -> ChannelId {
        let id = self.next_channel_id;
        self.next_channel_id += 1;
        self.channels.insert(
            id,
            Channel {
                id,
                capacity: capacity.clamp(1, 1024),
                queue: VecDeque::new(),
                closed: false,
            },
        );
        id
    }

    /// Envoi brut. `caller = None` ⇒ hôte (non bloquant).
    pub(crate) fn channel_send_raw(
        &mut self,
        channel: ChannelId,
        env: Envelope,
        block: bool,
        caller: Option<u32>,
    ) -> SysResult<Value> {
        let (capacity, closed) = match self.channels.get(&channel) {
            Some(c) => (c.capacity, c.closed),
            None => return Err(SysError::new(Errno::Ebadf, "canal inconnu")),
        };
        if closed {
            return Err(SysError::new(Errno::Epipe, "canal fermé en écriture"));
        }
        let full = self.channels[&channel].queue.len() >= capacity;
        if full {
            match caller {
                None => return Err(SysError::new(Errno::Eagain, "canal plein")),
                Some(pid) if block => {
                    if let Some(t) = self.tasks.get_mut(&pid) {
                        t.blocked = Some(BlockReason::ChannelFull(
                            channel,
                            PendingSend { envelope: env },
                        ));
                    }
                    return Ok(json!({ "status": "blocked" }));
                }
                _ => return Err(SysError::new(Errno::Eagain, "canal plein")),
            }
        }
        if let Some(ch) = self.channels.get_mut(&channel) {
            ch.queue.push_back(env);
        }
        self.wake_channel_space_waiters(channel);
        Ok(json!({ "status": "sent" }))
    }

    /// Réception brute. `caller = None` ⇒ hôte (non bloquant, `message:null` si vide).
    pub(crate) fn channel_recv_raw(
        &mut self,
        channel: ChannelId,
        block: bool,
        timeout_ms: Option<u64>,
        caller: Option<u32>,
    ) -> SysResult<Value> {
        if !self.channels.contains_key(&channel) {
            return Err(SysError::new(Errno::Ebadf, "canal inconnu"));
        }
        let msg = self
            .channels
            .get_mut(&channel)
            .and_then(|ch| ch.queue.pop_front());
        if let Some(env) = msg {
            self.wake_channel_space_waiters(channel);
            return Ok(json!({ "message": env }));
        }
        let closed = self.channels[&channel].closed;
        if closed {
            // file vide + fermé ⇒ ECANCELED (§5.5)
            return Err(SysError::new(Errno::Ecanceled, "canal fermé"));
        }
        match caller {
            None => Ok(json!({ "message": Value::Null })),
            Some(pid) if block => {
                // timeout écoulé déjà ? (réveil tardif)
                if let Some(t) = timeout_ms {
                    if let Some(task) = self.tasks.get_mut(&pid) {
                        task.blocked =
                            Some(BlockReason::ChannelEmpty(channel, Some(self.uptime_ms + t)));
                    }
                } else if let Some(task) = self.tasks.get_mut(&pid) {
                    task.blocked = Some(BlockReason::ChannelEmpty(channel, None));
                }
                Ok(json!({ "status": "blocked" }))
            }
            _ => Ok(json!({ "message": Value::Null })),
        }
    }

    /// Ferme un canal (les deux extrémités) et réveille les attendants.
    pub(crate) fn channel_close_raw(&mut self, channel: ChannelId) -> SysResult<Value> {
        match self.channels.get_mut(&channel) {
            None => Err(SysError::new(Errno::Ebadf, "canal inconnu")),
            Some(ch) => {
                ch.closed = true;
                // réveille les senders bloqués (EPIPE) et les receivers (ECANCELED)
                let waiters: Vec<u32> = self
                    .tasks
                    .iter()
                    .filter(|(_, t)| {
                        matches!(&t.blocked, Some(BlockReason::ChannelFull(c, _)) if *c == channel)
                            || matches!(&t.blocked, Some(BlockReason::ChannelEmpty(c, _)) if *c == channel)
                    })
                    .map(|(p, _)| *p)
                    .collect();
                for pid in waiters {
                    self.unblock(pid);
                }
                Ok(json!({}))
            }
        }
    }

    /// Réveille les tâches bloquées "canal plein" (place disponible).
    fn wake_channel_space_waiters(&mut self, channel: ChannelId) {
        let waiters: Vec<u32> = self
            .tasks
            .iter()
            .filter(|(_, t)| matches!(&t.blocked, Some(BlockReason::ChannelFull(c, _)) if *c == channel))
            .map(|(p, _)| *p)
            .collect();
        for pid in waiters {
            self.unblock(pid);
        }
    }

    /// Réveille les tâches bloquées "canal vide" (message arrivé) — utilisé par le bus.
    pub(crate) fn wake_channel_message_waiters(&mut self, channel: ChannelId) {
        let waiters: Vec<u32> = self
            .tasks
            .iter()
            .filter(|(_, t)| matches!(&t.blocked, Some(BlockReason::ChannelEmpty(c, _)) if *c == channel))
            .map(|(p, _)| *p)
            .collect();
        for pid in waiters {
            self.unblock(pid);
        }
    }
}
