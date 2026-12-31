//! Document operations on an authenticated, sequential binary lease.
use crate::files::stream::checkpoint;
pub(crate) use checkpoint::Scope;
const EMPTY_DIGEST: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

fn eligible(size: u64) -> bool {
    (checkpoint::MIN..=checkpoint::MAX).contains(&size)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WriteOffer {
    offset: u64,
    digest: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadOffer {
    key: String,
    digest: String,
}

use super::{CommandError, gallery::Gallery};
use crate::files::{
    names,
    stream::{self, Progress, Source, Target},
};
use crate::protocol::Key16;
use crate::transport::tls::ServerStream;
use serde::{Deserialize, Serialize};
use std::{path::PathBuf, sync::Arc};
use tokio_util::sync::CancellationToken;

/// A single phone and control session. Closing it cancels pending provider work.
pub struct Explorer(pub(super) Gallery);

/// Bounded document metadata from Android.
#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    /// Lease-scoped handle.
    pub id: String,
    /// Untrusted display label.
    pub name: String,
    /// Provider type, never used to open programs.
    pub mime: String,
    /// True for directories.
    pub folder: bool,
    /// Unknown for some providers.
    pub size: Option<u64>,
    /// Unix milliseconds when available.
    pub modified: Option<u64>,
    /// Effective actions after applying the grant.
    pub actions: Vec<String>,
}

/// A catalog or mutation result.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Page {
    /// At most 96 records.
    pub items: Vec<Entry>,
    /// Continuation offset for this directory.
    pub next: Option<u32>,
}

/// Document commands. Paths and URIs are never valid identifiers.
#[derive(Serialize)]
#[serde(tag = "op", rename_all = "lowercase")]
#[allow(missing_docs)]
pub enum Request<'a> {
    Roots,
    List {
        id: &'a str,
        offset: u32,
    },
    Stat {
        id: &'a str,
    },
    Mkdir {
        id: &'a str,
        name: &'a str,
        keep: bool,
    },
    Rename {
        id: &'a str,
        name: &'a str,
        keep: bool,
    },
    Copy {
        id: &'a str,
        to: &'a str,
        keep: bool,
    },
    Move {
        id: &'a str,
        to: &'a str,
        keep: bool,
    },
    Delete {
        id: &'a str,
    },
    Thumbnail {
        id: &'a str,
    },
    Preview {
        id: &'a str,
    },
    Pdf {
        id: &'a str,
    },
}

pub(crate) enum Transfer {
    Upload(Source, Arc<Progress>, u64),
    Pull(PathBuf, Target, Arc<Progress>, checkpoint::Part),
    Download(PathBuf, Target, Arc<Progress>),
}

impl Transfer {
    pub(super) async fn run(
        self,
        socket: &mut ServerStream,
        cancel: &CancellationToken,
    ) -> Result<(), CommandError> {
        let result = match self {
            Self::Pull(dir, target, progress, part) => {
                part.receive(socket, dir, target, &progress, cancel).await
            }
            Self::Upload(source, progress, start) => {
                stream::send_from(socket, Arc::from([source]), &progress, cancel, start).await
            }
            Self::Download(dir, target, progress) => {
                let tag = Key16::random().ok_or(CommandError::Busy)?.to_wire();
                stream::receive(
                    socket,
                    dir,
                    tag,
                    Arc::from([target]),
                    &progress,
                    cancel,
                    &mut Vec::new(),
                )
                .await
            }
        };
        result.map_err(|err| {
            CommandError::Refused(
                match err {
                    stream::StreamError::Integrity(_) => "Integrity check failed",
                    stream::StreamError::NoSpace => "Not enough disk space",
                    stream::StreamError::SourceChanged(_) => "Source changed",
                    _ => "Transfer interrupted. Check the destination before retrying.",
                }
                .into(),
            )
        })
    }
}

const MAX: u64 = 9_007_199_254_740_991;

fn parse(bytes: &[u8], offset: Option<u32>) -> Result<Page, CommandError> {
    let invalid = || CommandError::InvalidInput("folder response");
    if bytes.len() > 256 * 1024 {
        return Err(invalid());
    }
    let page: Page = serde_json::from_slice(bytes).map_err(|_| invalid())?;
    let mut seen = std::collections::HashSet::new();
    if offset.is_some_and(|n| n > 16384 || page.items.len() > (16384 - n) as usize)
        || page.items.len() > 96
        || page.next.is_some_and(|next| {
            next > 16384
                || page.items.is_empty()
                || offset.and_then(|n| n.checked_add(page.items.len() as u32)) != Some(next)
        })
        || page.items.iter().any(|e| {
            Key16::from_wire(&e.id).is_none()
                || !seen.insert(&e.id)
                || e.name.is_empty()
                || e.name.len() > 255
                || e.name.chars().any(|c| {
                    c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
                })
                || e.mime.is_empty()
                || e.mime.len() > 128
                || !e
                    .mime
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"/+._-".contains(&b))
                || e.size.is_some_and(|n| n > MAX)
                || e.modified.is_some_and(|n| n > 8_640_000_000_000_000)
                || e.actions.len() > 10
                || e.actions.iter().any(|s| {
                    !matches!(
                        s.as_str(),
                        "create" | "delete" | "rename" | "copy" | "move" | "thumbnail" | "download"
                    )
                })
        })
    {
        return Err(invalid());
    }
    Ok(page)
}

impl Explorer {
    /// Abort the entire lease. Never replay a mutation.
    pub fn close(&self) {
        self.0.close();
    }
    /// True after disconnect or reset.
    pub fn closed(&self) -> bool {
        self.0.closed()
    }

    async fn call(
        &self,
        body: impl Serialize,
        max: usize,
        transfer: Option<Transfer>,
    ) -> Result<Vec<u8>, CommandError> {
        let data =
            serde_json::to_vec(&body).map_err(|_| CommandError::InvalidInput("folder request"))?;
        if data.len() > 8150 {
            return Err(CommandError::InvalidInput("folder request"));
        }
        self.0.submit(data, max, transfer).await
    }

    /// Fetch one metadata page or commit one explicit operation.
    pub async fn page(&self, op: Request<'_>) -> Result<Page, CommandError> {
        let offset = match op {
            Request::List { offset, .. } if offset <= 16384 => Some(offset),
            _ => None,
        };
        parse(&self.call(op, 256 * 1024, None).await?, offset)
    }

    /// Memory-only preview, with a separate limit for thumbnail responses.
    pub async fn preview(&self, op: Request<'_>) -> Result<Vec<u8>, CommandError> {
        let max = match op {
            Request::Thumbnail { .. } => 256 * 1024,
            Request::Pdf { .. } | Request::Preview { .. } => 2 * 1024 * 1024,
            _ => return Err(CommandError::InvalidInput("preview")),
        };
        self.call(op, max, None).await
    }

    async fn inspect(
        &self,
        source: &Source,
        length: u64,
    ) -> Result<(String, String), CommandError> {
        let source = source.clone();
        let gate = self.0.cancel.clone();
        tokio::task::spawn_blocking(move || checkpoint::inspect(&source, length, &gate))
            .await
            .map_err(|_| CommandError::NotConnected)?
            .map_err(|_| CommandError::Refused("Source changed or unavailable".into()))
    }

    async fn prepare<T: serde::de::DeserializeOwned>(
        &self,
        body: serde_json::Value,
    ) -> Result<Option<T>, CommandError> {
        match self.call(body, 512, None).await {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map(Some)
                .map_err(|_| CommandError::InvalidInput("checkpoint")),
            Err(CommandError::NotSupported) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Transfer one explicit local source using the normal file pipeline.
    pub async fn upload(
        &self,
        id: &str,
        name: &str,
        keep: bool,
        source: Source,
        progress: Arc<Progress>,
    ) -> Result<(), CommandError> {
        if source.size > MAX {
            return Err(CommandError::InvalidInput("size"));
        }
        if self.0.resume.is_some() && source.modified.is_some() && eligible(source.size) {
            let (digest, version) = self.inspect(&source, source.size).await?;
            let request = serde_json::json!({"op":"prepare_write","id":id,"name":name,"size":source.size,"keep":keep,"digest":digest,"version":version});
            if let Some(offer) = self.prepare::<WriteOffer>(request).await? {
                if offer.offset > source.size || !checkpoint::valid(&offer.digest) {
                    return Err(CommandError::InvalidInput("checkpoint"));
                }
                let mut start = 0;
                let mut prefix = EMPTY_DIGEST;
                if offer.offset != 0 && self.inspect(&source, offer.offset).await?.0 == offer.digest
                {
                    start = offer.offset;
                    prefix = &offer.digest;
                }
                let push = serde_json::json!({"op":"push","id":id,"start":start,"digest":prefix});
                return self
                    .call(push, 0, Some(Transfer::Upload(source, progress, start)))
                    .await
                    .map(|_| ());
            }
        }
        let body =
            serde_json::json!({"op":"upload","id":id,"name":name,"size":source.size,"keep":keep});
        self.call(body, 0, Some(Transfer::Upload(source, progress, 0)))
            .await
            .map(|_| ())
    }

    /// Download an original under a sanitized component into a native-selected directory.
    pub async fn download(
        &self,
        item: &Entry,
        dir: PathBuf,
        progress: Arc<Progress>,
    ) -> Result<(), CommandError> {
        let size = item
            .size
            .filter(|n| *n <= MAX)
            .ok_or(CommandError::InvalidInput("size"))?;
        let body = serde_json::json!({"op":"download","id":item.id,"size":size});
        let target = Target {
            name: names::sanitize(&item.name),
            size,
        };
        if let Some(scope) = self
            .0
            .resume
            .clone()
            .filter(|_| item.modified.is_some() && eligible(size))
        {
            let prepare = serde_json::json!({"op":"prepare_read","id":item.id,"size":size});
            if let Some(offer) = self.prepare::<ReadOffer>(prepare).await? {
                if !checkpoint::valid(&offer.key) || !checkpoint::valid(&offer.digest) {
                    return Err(CommandError::InvalidInput("checkpoint"));
                }
                let dest = dir.clone();
                let entry = target.clone();
                let gate = self.0.cancel.clone();
                let part = tokio::task::spawn_blocking(move || {
                    scope.open(&offer.key, &offer.digest, &dest, &entry, &gate)
                })
                .await
                .map_err(|_| CommandError::NotConnected)?;
                if let Ok(part) = part {
                    let pull = serde_json::json!({"op":"pull","id":item.id,"start":part.offset,"digest":part.prefix});
                    // A mismatch rejects the offer before any stream or publication.
                    // Discard the bad private prefix and issue a fresh ordinary read only.
                    let result = self
                        .call(
                            pull,
                            0,
                            Some(Transfer::Pull(
                                dir.clone(),
                                target.clone(),
                                progress.clone(),
                                part,
                            )),
                        )
                        .await;
                    if !matches!(&result,Err(CommandError::Refused(msg)) if msg == "Checkpoint mismatch")
                    {
                        return result.map(|_| ());
                    }
                }
            }
        }
        self.call(body, 0, Some(Transfer::Download(dir, target, progress)))
            .await
            .map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_bad_offsets_and_hostile_metadata() {
        let valid = serde_json::json!({"items":[{"id":"AAAAAAAAAAAAAAAAAAAAAA","name":"sample","mime":"text/plain","folder":false,"actions":[]}],"next":1});
        assert!(parse(valid.to_string().as_bytes(), Some(0)).is_ok());
        assert!(parse(valid.to_string().as_bytes(), Some(1)).is_err());
        assert!(parse(br#"{"items":[],"next":0}"#, Some(0)).is_err());
        assert!(parse(br#"{"items":[]}"#, Some(u32::MAX)).is_err());
        assert!(parse(br#"{"items":[],"unexpected":true}"#, None).is_err());
        let mut end = valid.clone();
        if let Some(obj) = end.as_object_mut() {
            obj.remove("next");
        }
        assert!(parse(end.to_string().as_bytes(), Some(16384)).is_err());
        for (key, value) in [
            ("name", serde_json::json!("a\u{202e}cod")),
            ("size", serde_json::json!(MAX + 1)),
            ("id", serde_json::json!("content://fake")),
            ("mime", serde_json::json!("text/html\r\nX")),
            ("actions", serde_json::json!(["shell"])),
        ] {
            let mut bad = valid.clone();
            bad["items"][0][key] = value;
            assert!(parse(bad.to_string().as_bytes(), Some(0)).is_err());
        }
    }
}
