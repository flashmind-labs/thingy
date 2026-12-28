//! The shares a user opens from someone's link, and the tasks that ask the
//! sender's server for them.

use super::{
    ShareTimes, Shares,
    copy::received,
    exchange::Exchange,
    secret_hash,
    wire::{FrameError, MAX_REPLY_BYTES, TRANSFER_WAIT, ended, read_frame, send_frame},
};
use crate::{
    account::{credentials::ShareOwner, user::User},
    protocol::{
        ApiError, IncomingShare, PeerReceipt, PeerReply, PeerRequest, SHARE_ALPN, ShareTicket,
        SharedCopy, TicketError, http, share_code,
    },
    store::{IncomingRow, NewIncoming},
};
use anyhow::{Context, Result, anyhow, bail};
use chrono::Utc;
use iroh::{
    Endpoint,
    endpoint::{Connection, RecvStream},
};
use std::{
    sync::{Arc, Weak},
    time::Duration,
};
use tokio::{
    select,
    task::spawn_blocking,
    time::{sleep, timeout},
};
use uuid::Uuid;

/// How long a dial may take, relays and address lookup included.
const DIAL_WAIT: Duration = Duration::from_secs(30);
/// How long the sender's server may take to say it has the receipt.
const RECEIPT_WAIT: Duration = Duration::from_secs(30);

/// How long to wait before the next dial.
struct Redial {
    times: ShareTimes,
    next: Duration,
}

impl Redial {
    fn new(times: ShareTimes) -> Self {
        Self {
            times,
            next: times.redial,
        }
    }

    /// The sender's server answered: a drop after this starts from the
    /// shortest wait.
    fn answered(&mut self) {
        self.next = self.times.redial;
    }

    async fn wait(&mut self) {
        sleep(self.next).await;
        self.next = (self.next * 2).min(self.times.redial_most);
    }
}

impl Shares {
    /// Opens `link`, in any form `ShareTicket` reads, and asks the sender's
    /// server for the copy. The same link opened again is the same share,
    /// which starts over when it had ended without a copy.
    pub async fn open(
        self: &Arc<Self>,
        user: &User,
        link: &str,
    ) -> Result<IncomingShare, ApiError> {
        let exchange = self.exchange()?;
        let ticket: ShareTicket = link
            .parse()
            .map_err(|e: TicketError| ApiError::bad_request(e.to_string()))?;
        let own = exchange.endpoint.id();

        if ticket.server == own {
            return Err(ApiError::bad_request("this is your own share link"));
        }

        let hash = secret_hash(&ticket.secret);
        let owner = ShareOwner { secret_hash: &hash };
        let started = user
            .open_incoming_share(NewIncoming {
                sender: &ticket.server,
                secret: &self.credential_key.seal_share(&owner, &ticket.secret)?,
                secret_hash: &hash,
                code: &share_code(&ticket.server, &own, &ticket.secret),
                expires_at: Utc::now() + self.times.life,
            })
            .await?;
        let share = user
            .incoming_share(&ticket.server, &hash)
            .await?
            .ok_or(ApiError::NotFound {})?;
        exchange.ask(self, share.id, started);
        Ok(incoming_share(share)?)
    }

    /// The shares the user opened and has not answered, newest first.
    pub async fn incoming(&self, user: &User) -> Result<Vec<IncomingShare>, ApiError> {
        let shares = user.incoming_shares().await?;
        Ok(shares
            .into_iter()
            .map(incoming_share)
            .collect::<Result<_>>()?)
    }

    /// Asks again for the shares that waited when the server stopped.
    pub(super) async fn resume(self: Arc<Self>, exchange: Weak<Exchange>) {
        let mut redial = Redial::new(self.times);

        let pending = loop {
            match self.store.pending_incoming_shares().await {
                Ok(pending) => break pending,
                Err(e) => log::warn!("unable to read the shares that wait: {e:#}"),
            }

            redial.wait().await;
        };

        if let Some(exchange) = exchange.upgrade() {
            for share in pending {
                exchange.ask(&self, share, false);
            }
        }
    }

    /// Asks for share `id` until its copy is here and the sender's server knows
    /// it, or there is nothing more to get. Each dial starts from what the
    /// database holds, so ending this task at any point loses nothing.
    pub(super) async fn fetch(self: Arc<Self>, endpoint: Endpoint, id: Uuid) {
        let mut redial = Redial::new(self.times);

        loop {
            match self.fetch_once(&endpoint, id, &mut redial).await {
                Ok(true) => return,
                Ok(false) => {}
                Err(e) => log::debug!("share {id} is asked for again later: {e:#}"),
            }

            redial.wait().await;
        }
    }

    /// Dials the sender's server one time. Returns whether share `id` is
    /// settled.
    async fn fetch_once(&self, endpoint: &Endpoint, id: Uuid, redial: &mut Redial) -> Result<bool> {
        let Some(share) = self.store.pending_incoming_share(id).await? else {
            return Ok(true);
        };
        let owner = ShareOwner {
            secret_hash: &share.secret_hash,
        };
        let request = PeerRequest {
            secret: self.credential_key.open_share(&owner, &share.secret)?,
            name: self.name.clone(),
        };
        let left = (share.expires_at - Utc::now()).to_std().unwrap_or_default();
        let asking = async {
            let connection = timeout(DIAL_WAIT, endpoint.connect(share.sender, SHARE_ALPN))
                .await
                .context("the dial took too long")?
                // Its text may hold what the other server chose to say.
                .map_err(|_| anyhow!("the dial failed"))?;
            let settled = select! {
                settled = self.ask(&connection, id, &request, share.stored, redial) => settled,
                () = ended(&connection) => bail!("the connection was lost"),
            };
            connection.close(0u32.into(), b"");
            settled
        };

        match timeout(left, asking).await {
            Ok(settled) => settled,
            // The link's time is over, which the next read of the share sees.
            Err(_) => Ok(false),
        }
    }

    /// Asks for share `id` on `connection`. `stored` says that its copy is here
    /// already and only the receipt has to arrive.
    async fn ask(
        &self,
        connection: &Connection,
        id: Uuid,
        request: &PeerRequest,
        stored: bool,
        redial: &mut Redial,
    ) -> Result<bool> {
        let (mut send, mut recv) = connection.open_bi().await.map_err(|_| FrameError::Lost)?;
        send_frame(&mut send, request).await?;
        let mut reply = timeout(TRANSFER_WAIT, next_reply(&mut recv))
            .await
            .context("no reply in time")??;

        if reply == Reply::Waiting {
            redial.answered();
            // For as long as the user of the other server takes.
            reply = next_reply(&mut recv).await?;
        }

        let copy = match reply {
            Reply::Copy(copy) => copy,
            Reply::Waiting => bail!("the sender said twice that it waits"),
            // A server that does not speak the protocol will not start to.
            Reply::Unavailable | Reply::Broken => return self.end(id).await,
        };

        if !stored && !self.keep(id, copy).await? {
            return Ok(true);
        }

        send_frame(&mut send, &PeerReceipt {}).await?;

        match timeout(RECEIPT_WAIT, next_reply(&mut recv)).await {
            Ok(Ok(Reply::Unavailable)) => self.end(id).await,
            _ => bail!("the sender did not say that it has the receipt"),
        }
    }

    /// Checks and stores the copy of share `id`. Returns whether it is here.
    async fn keep(&self, id: Uuid, copy: SharedCopy) -> Result<bool> {
        // A long text takes a while to check.
        let Ok((_, copy)) = spawn_blocking(move || received(copy)).await? else {
            self.end(id).await?;
            return Ok(false);
        };
        let Some(user) = self.store.keep_incoming_copy(id, &copy).await? else {
            return Ok(false);
        };
        self.notify(
            &user,
            "A chat shared with you is here",
            "Read it before you add it to your chats.",
        );
        Ok(true)
    }

    /// Ends the wait of share `id`, which settles it.
    async fn end(&self, id: Uuid) -> Result<bool> {
        if let Some(user) = self.store.end_incoming_share(id).await? {
            self.changed(&user);
        }

        Ok(true)
    }
}

fn incoming_share(share: IncomingRow) -> Result<IncomingShare> {
    Ok(IncomingShare {
        id: share.id,
        code: share.code,
        state: share.state,
        copy: share.copy.as_deref().map(http::decode).transpose()?,
        from: share.from,
    })
}

/// What the sender's server said.
#[derive(PartialEq)]
enum Reply {
    Waiting,
    Copy(SharedCopy),
    Unavailable,
    /// More than a reply may take, or not a reply at all.
    Broken,
}

async fn next_reply(recv: &mut RecvStream) -> Result<Reply> {
    Ok(match read_frame(recv, MAX_REPLY_BYTES).await {
        Ok(PeerReply::Waiting) => Reply::Waiting,
        Ok(PeerReply::Copy(copy)) => Reply::Copy(copy),
        Ok(PeerReply::Unavailable) => Reply::Unavailable,
        Err(FrameError::TooLarge | FrameError::Unreadable) => Reply::Broken,
        Err(e @ FrameError::Lost) => return Err(e.into()),
    })
}
