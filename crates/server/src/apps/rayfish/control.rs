//! One request and its reply over the control socket of a user's `ray`.

use super::RayfishError;
use ray_proto::ipc::{self, IpcMessage};
use std::{path::Path, time::Duration};
use tokio::{net::UnixStream, time::timeout};

/// Asks the `ray` listening at `socket`; its refusal comes back as `Refused`.
/// `ray_proto`'s own `connect` keeps one path for the whole process, and here
/// each user has a socket.
pub(super) async fn ask(
    socket: &Path,
    message: IpcMessage,
    limit: Duration,
) -> Result<IpcMessage, RayfishError> {
    let answered = timeout(limit, async {
        let mut framed = ipc::framed(UnixStream::connect(socket).await?);
        ipc::send(&mut framed, message).await?;
        ipc::recv(&mut framed).await
    })
    .await;

    match answered {
        Ok(Ok(IpcMessage::Error { message })) => Err(RayfishError::Refused(message)),
        Ok(Ok(reply)) => Ok(reply),
        Ok(Err(error)) => {
            log::debug!("rayfish: the control socket failed: {error:#}");
            Err(RayfishError::Lost)
        }
        Err(_) => Err(RayfishError::Lost),
    }
}
