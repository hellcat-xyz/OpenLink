//! One read-only gallery lease. Media uses a bounded binary channel apart from control traffic.

use serde::Serialize;
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;

use super::CommandError;

pub(crate) const MAX_REQUEST: usize = 8192;
pub(crate) const MAX_CATALOG: usize = 256 * 1024;
pub(crate) const MAX_THUMBNAIL: usize = 256 * 1024;
/// Maximum bytes delivered per original-media read.
pub const MAX_RANGE: usize = 2 * 1024 * 1024;

/// An operation on the authorized collection. Identifiers come from a catalog response.
#[derive(Serialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Request<'a> {
    /// A metadata page or an album page.
    List {
        /// "all", "photos", "videos", "recent" or "albums".
        view: &'a str,
        /// Optional opaque album identifier.
        album: Option<&'a str>,
        /// Case-insensitive literal filename or album search.
        search: &'a str,
        /// "date", "name", "size" or "type".
        sort: &'a str,
        /// Offset within this view.
        offset: u32,
    },
    /// A reduced-size JPEG.
    Thumbnail {
        /// Opaque media identifier.
        id: &'a str,
    },
    /// Part of an original.
    Read {
        /// Opaque media identifier.
        id: &'a str,
        /// Zero-based byte offset.
        offset: u64,
        /// Maximum bytes, up to MAX_RANGE.
        length: u32,
    },
    /// Hand off originals to the standard file-offer flow.
    Download {
        /// Opaque media identifiers, empty for an entire album.
        ids: &'a [String],
        /// Alternatively request one whole album.
        album: Option<&'a str>,
        /// Offset for an album larger than one file offer.
        offset: u32,
    },
}

pub(crate) struct Job {
    pub transfer: Option<super::explorer::Transfer>,
    pub payload: Vec<u8>,
    pub max_response: usize,
    pub long_running: bool,
    pub reply: oneshot::Sender<Result<Vec<u8>, CommandError>>,
}

/// A lease bound to a paired device and its current authorized session.
pub struct Gallery {
    pub(crate) queue: mpsc::Sender<Job>,
    pub(crate) cancel: CancellationToken,
    pub(crate) resume: Option<super::explorer::Scope>,
}

impl Gallery {
    /// Stops this lease and aborts pending reads.
    pub fn close(&self) {
        self.cancel.cancel();
    }

    /// Whether the lease has closed or its authorization has ended.
    pub fn closed(&self) -> bool {
        self.cancel.is_cancelled()
    }

    /// Execute a bounded operation. A busy queue fails immediately.
    pub async fn request(&self, request: Request<'_>) -> Result<Vec<u8>, CommandError> {
        let max_response = match request {
            Request::Thumbnail { .. } => MAX_THUMBNAIL,
            Request::Read { length, .. } => {
                let length = length as usize;
                if !(1..=MAX_RANGE).contains(&length) {
                    return Err(CommandError::InvalidInput("length"));
                }
                length
            }
            Request::List { .. } => MAX_CATALOG,
            Request::Download { .. } => 1024,
        };
        let payload = serde_json::to_vec(&request)
            .map_err(|_| CommandError::InvalidInput("gallery request"))?;
        if payload.len() > MAX_REQUEST {
            return Err(CommandError::InvalidInput("gallery request"));
        }
        self.submit(payload, max_response, None).await
    }

    pub(super) async fn submit(
        &self,
        payload: Vec<u8>,
        max_response: usize,
        transfer: Option<super::explorer::Transfer>,
    ) -> Result<Vec<u8>, CommandError> {
        let (reply, result) = oneshot::channel();
        let streaming = transfer.is_some();
        let long_running = serde_json::from_slice::<serde_json::Value>(&payload)
            .ok()
            .is_some_and(|v| {
                matches!(
                    v["op"].as_str(),
                    Some("copy" | "prepare_read" | "prepare_write" | "pull")
                )
            });
        self.queue
            .try_send(Job {
                transfer,
                payload,
                max_response,
                long_running,
                reply,
            })
            .map_err(|err| match err {
                mpsc::error::TrySendError::Full(_) => CommandError::Busy,
                mpsc::error::TrySendError::Closed(_) => CommandError::NotConnected,
            })?;
        // Keep the caller's pinned directory handles until the disk worker has
        // finished cleanup. The lease owner drops queued jobs on cancellation.
        if streaming {
            return result.await.unwrap_or(Err(CommandError::NotConnected));
        }
        tokio::select! {
            biased;
            () = self.cancel.cancelled() => Err(CommandError::NotConnected),
            result = result => result.unwrap_or(Err(CommandError::NotConnected)),
        }
    }
}

impl Drop for Gallery {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{engine::explorer::Transfer, files::stream::Source};

    #[tokio::test]
    async fn cancellation_waits_for_the_transfer_worker_to_release_its_job() {
        let (queue, mut jobs) = mpsc::channel(1);
        let lease = Gallery {
            queue,
            cancel: CancellationToken::new(),
            resume: None,
        };
        let source = Source {
            path: "unused".into(),
            size: 0,
            modified: None,
        };
        let job = Transfer::Upload(source, Default::default(), 0);
        let call = lease.submit(Vec::new(), 0, Some(job));
        tokio::pin!(call);
        let mut queued = None;
        tokio::select! {
            biased;
            _ = &mut call => {},
            job = jobs.recv() => queued = job,
        }
        assert!(queued.is_some());
        lease.close();
        let finished = tokio::select! {
            biased;
            _ = &mut call => true,
            () = std::future::ready(()) => false,
        };
        assert!(!finished);
        drop(queued);
        assert!(matches!(call.await, Err(CommandError::NotConnected)));
    }
}
