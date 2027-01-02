//! A delayed image must not become a conversation file until the requesting
//! composer has checked that the same read is still active.
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub(crate) const LIFETIME: Duration = Duration::from_secs(60);

struct Read {
    id: String,
    ticket: String,
    png: Option<(Instant, Vec<u8>)>,
}

pub(crate) struct Draft(Mutex<Option<Read>>);

impl Draft {
    pub(crate) const fn new() -> Self {
        Self(Mutex::new(None))
    }

    // Reserve before asking the OS. A slow older reply cannot evict a retry.
    pub(crate) fn begin(&self, id: &str, ticket: &str) {
        *self.0.lock().unwrap_or_else(|p| p.into_inner()) = Some(Read {
            id: id.into(),
            ticket: ticket.into(),
            png: None,
        });
    }

    pub(crate) fn current(&self, ticket: &str) -> bool {
        self.0
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .as_ref()
            .is_some_and(|r| r.ticket == ticket)
    }

    pub(crate) fn forget(&self, ticket: &str) {
        let mut slot = self.0.lock().unwrap_or_else(|p| p.into_inner());
        if slot.as_ref().is_some_and(|r| r.ticket == ticket) {
            *slot = None;
        }
    }

    pub(crate) fn ready(&self, ticket: &str, png: Vec<u8>) -> Result<(), String> {
        let mut slot = self.0.lock().unwrap_or_else(|p| p.into_inner());
        let pending = slot
            .as_mut()
            .filter(|r| r.ticket == ticket)
            .ok_or("Clipboard read was replaced.")?;
        pending.png = Some((Instant::now() + LIFETIME, png));
        Ok(())
    }

    pub(crate) fn finish(
        &self,
        id: &str,
        ticket: &str,
        save: bool,
    ) -> Result<Option<Vec<u8>>, String> {
        let mut slot = self.0.lock().unwrap_or_else(|p| p.into_inner());
        let matches = slot
            .as_ref()
            .is_some_and(|r| r.id == id && r.ticket == ticket);
        let image = if matches {
            slot.take().and_then(|r| r.png)
        } else {
            None
        };
        if !save {
            return Ok(None);
        }
        // Reject stale claims even when the cleanup task has been delayed.
        match image {
            Some((deadline, bytes)) if Instant::now() < deadline => Ok(Some(bytes)),
            _ => Err("Clipboard read expired. Try again.".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Draft;

    #[test]
    fn cancelled_reply_cannot_be_saved() {
        let pending = Draft::new();
        pending.begin("chat", "one");
        pending.ready("one", vec![1]).unwrap();
        assert_eq!(pending.finish("chat", "one", false).unwrap(), None);
        assert!(pending.finish("chat", "one", true).is_err());
    }

    #[test]
    fn only_the_original_chat_can_accept_an_image_once() {
        let pending = Draft::new();
        pending.begin("chat", "one");
        pending.ready("one", vec![1, 2]).unwrap();
        assert!(pending.finish("other", "one", true).is_err());
        assert!(pending.finish("chat", "wrong", true).is_err());
        assert_eq!(
            pending.finish("chat", "one", true).unwrap(),
            Some(vec![1, 2])
        );
        assert!(pending.finish("chat", "one", true).is_err());
    }

    #[test]
    fn late_reply_and_old_timeout_leave_retry_intact() {
        let pending = Draft::new();
        pending.begin("chat", "one");
        pending.begin("chat", "two");
        pending.ready("two", vec![2]).unwrap();
        assert!(pending.ready("one", vec![1]).is_err());
        assert!(!pending.current("one"));
        pending.forget("one");
        assert_eq!(pending.finish("chat", "two", true).unwrap(), Some(vec![2]));
    }

    #[test]
    fn delayed_cleanup_never_extends_permission_to_save() {
        let pending = Draft::new();
        pending.begin("chat", "one");
        pending.ready("one", vec![7]).unwrap();
        {
            let mut slot = pending.0.lock().unwrap();
            slot.as_mut().unwrap().png.as_mut().unwrap().0 = std::time::Instant::now();
        }
        assert!(pending.finish("chat", "one", true).is_err());
        assert!(!pending.current("one"));
        pending.begin("chat", "two");
        pending.ready("two", vec![8]).unwrap();
        pending.forget("two");
        assert!(!pending.current("two"));
    }
}
