use std::io;
use std::sync::Arc;
use std::time::Duration;

use subtle::ConstantTimeEq as _;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::mpsc;
use tokio::time::{Instant, timeout};
use tokio_util::sync::CancellationToken;

use super::Shared;
use super::feature_ops::{effective, established, send};
use crate::engine::{
    CommandError,
    gallery::{Gallery, Job},
};
use crate::identity::Fingerprint;
use crate::protocol::{Key16, Message};
use crate::transport::tls::ServerStream;

const CLAIM_TIMEOUT: Duration = Duration::from_secs(8);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Debug)]
pub(in crate::engine) struct PendingGallery {
    token: Key16,
    deadline: Instant,
    cancel: CancellationToken,
    jobs: Option<mpsc::Receiver<Job>>,
}

impl Drop for PendingGallery {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

impl Shared {
    pub(in crate::engine) fn open_gallery(
        self: &Arc<Self>,
        id: &str,
        explorer: bool,
    ) -> Result<Gallery, CommandError> {
        use aws_lc_rs::rand::{SecureRandom, SystemRandom};
        let fp = Fingerprint::from_device_id(id).ok_or(CommandError::UnknownDevice)?;
        let mut token = Key16([0; 16]);
        SystemRandom::new()
            .fill(&mut token.0)
            .map_err(|_| CommandError::Busy)?;
        let (queue, jobs) = mpsc::channel(4);
        let cancel = self.cancel.child_token();
        let mut resume = None;
        {
            let mut state = self.lock();
            let device = state
                .devices
                .get_mut(&fp)
                .ok_or(CommandError::UnknownDevice)?;
            if !established(device) {
                return Err(CommandError::NotConnected);
            }
            let supported = if explorer {
                device.feat.support.explorer
            } else {
                device.feat.support.gallery
            };
            if !supported {
                return Err(CommandError::NotSupported);
            }
            if !explorer && !effective(device).gallery {
                return Err(CommandError::NotPermitted);
            }
            if explorer && device.feat.support.explorer_resume {
                resume = Some(crate::engine::explorer::Scope::new(
                    self.checkpoint_dir.clone(),
                    id,
                    device.stored.paired_at_ms,
                ));
            }
            let command = if explorer {
                Message::ExplorerOpen { token }
            } else {
                Message::GalleryOpen { token }
            };
            if !send(device, command, true) {
                return Err(CommandError::Busy);
            }
            let slot = if explorer {
                &mut device.feat.explorer
            } else {
                &mut device.feat.gallery
            };
            *slot = Some(PendingGallery {
                token,
                deadline: Instant::now() + CLAIM_TIMEOUT,
                cancel: cancel.clone(),
                jobs: Some(jobs),
            });
        }
        let deadline = cancel.clone();
        let shared = Arc::clone(self);
        tokio::spawn(async move {
            tokio::select! {
                () = deadline.cancelled() => {},
                () = tokio::time::sleep(CLAIM_TIMEOUT) => {},
            }
            // Drop unclaimed jobs on cancellation too. A later lease owns a different token.
            let mut state = shared.lock();
            if let Some(device) = state.devices.get_mut(&fp) {
                let slot = if explorer {
                    &mut device.feat.explorer
                } else {
                    &mut device.feat.gallery
                };
                if slot
                    .as_ref()
                    .is_some_and(|lease| lease.token == token && lease.jobs.is_some())
                {
                    *slot = None;
                }
            }
        });
        Ok(Gallery {
            queue,
            cancel,
            resume,
        })
    }
}

pub(in crate::engine) async fn serve(
    shared: Arc<Shared>,
    mut stream: ServerStream,
    fingerprint: Fingerprint,
) {
    let mut header = [0; 20];
    if !matches!(
        timeout(CLAIM_TIMEOUT, stream.read_exact(&mut header)).await,
        Ok(Ok(_))
    ) || (&header[..4] != b"OLG1" && &header[..4] != b"OLX1")
    {
        return;
    }
    let explorer = &header[..4] == b"OLX1";
    let (mut jobs, cancel) = {
        let mut state = shared.lock();
        let Some(device) = state.devices.get_mut(&fingerprint) else {
            return;
        };
        if !established(device) || (!explorer && !effective(device).gallery) {
            return;
        }
        let pending = if explorer {
            &mut device.feat.explorer
        } else {
            &mut device.feat.gallery
        };
        let Some(pending) = pending.as_mut() else {
            return;
        };
        if pending.cancel.is_cancelled()
            || pending.deadline < Instant::now()
            || !bool::from(pending.token.0.ct_eq(&header[4..]))
        {
            return;
        }
        let Some(jobs) = pending.jobs.take() else {
            return;
        };
        (jobs, pending.cancel.clone())
    };
    let _cancel_on_exit = cancel.clone().drop_guard();
    let mut seq = 0u32;
    loop {
        let mut job = tokio::select! {
            biased;
            () = cancel.cancelled() => return,
            _ = stream.read_u8() => return,
            Some(job) = jobs.recv() => job,
            else => return,
        };
        if job.reply.is_closed() {
            continue;
        }
        if explorer {
            seq += 1;
            if seq > i32::MAX as u32 || job.payload.last() != Some(&b'}') {
                return;
            }
            job.payload.pop();
            job.payload
                .extend_from_slice(format!(",\"seq\":{seq}}}").as_bytes());
        }
        // On-phone copies and checkpoint verification can require a full local read.
        let timeout_limit = if explorer && job.long_running {
            Duration::from_secs(300)
        } else {
            REQUEST_TIMEOUT
        };
        let result = tokio::select! {
            biased;
            () = cancel.cancelled() => return,
            result = timeout(timeout_limit, exchange(&mut stream, &job, seq)) => result,
        };
        let Ok(Ok(response)) = result else { return };
        if matches!(&response, Err(CommandError::Refused(msg)) if msg == "Checkpoint mismatch")
            && let Some(crate::engine::explorer::Transfer::Pull(_, _, _, part)) =
                job.transfer.take()
        {
            part.discard();
        }
        if response.is_ok()
            && let Some(transfer) = job.transfer
            && let Err(error) = transfer.run(&mut stream, &cancel).await
        {
            let _ = job.reply.send(Err(error));
            return;
        }
        let _ = job.reply.send(response);
    }
}

async fn exchange(
    stream: &mut ServerStream,
    job: &Job,
    seq: u32,
) -> io::Result<Result<Vec<u8>, CommandError>> {
    stream.write_u32(job.payload.len() as u32).await?;
    stream.write_all(&job.payload).await?;
    stream.flush().await?;
    if seq != 0 && stream.read_u32().await? != seq {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let status = stream.read_u8().await?;
    let length = stream.read_u32().await? as usize;
    if length > job.max_response || (status != 0 && length != 0) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    if status != 0 {
        let error = match status {
            1 => CommandError::NotPermitted,
            2 if seq != 0 => CommandError::Refused(
                "Item changed or unavailable. Refresh before trying again.".into(),
            ),
            3 if seq != 0 => CommandError::InvalidInput("folder request"),
            6 if seq != 0 => CommandError::Refused("Name already exists".into()),
            7 if seq != 0 => CommandError::Refused("Folder or operation limit reached".into()),
            9 if seq != 0 => CommandError::Refused("Checkpoint mismatch".into()),
            8 if seq != 0 => CommandError::Refused("Not enough phone storage".into()),
            2 => CommandError::Refused(
                "This item is no longer available. Refresh the gallery.".into(),
            ),
            3 => CommandError::InvalidInput("gallery request"),
            4 => CommandError::NotSupported,
            5 => CommandError::Busy,
            _ => return Err(io::ErrorKind::InvalidData.into()),
        };
        return Ok(Err(error));
    }
    let mut body = vec![0; length];
    stream.read_exact(&mut body).await?;
    Ok(Ok(body))
}
