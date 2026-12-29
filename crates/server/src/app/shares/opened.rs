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
        ApiError, IncomingRefusal, IncomingShare, PeerReceipt, PeerReply, PeerRequest, SHARE_ALPN,
        Session, ShareTicket, SharedCopy, TicketError, http, share_code,
    },
    store::{IncomingRow, NewIncoming, NotAnswered},
};
use anyhow::{Context, Result, anyhow, bail};
use chrono::Utc;
use iroh::{
    Endpoint,
    endpoint::{Connection, RecvStream, SendStream},
};
use std::{
    sync::{Arc, Weak},
    time::Duration,
};
use tokio::{
    select,
    task::spawn_blocking,
    time::{Instant, sleep, timeout},
};
use uuid::Uuid;

/// How long a dial may take, relays and address lookup included.
const DIAL_WAIT: Duration = Duration::from_secs(30);

/// How long the sender's server has to keep a request waiting for the next dial
/// to come soon again. One that drops it sooner is dialed less and less.
const STEADY: Duration = Duration::from_secs(60);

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

    /// The sender's server was there for a while: the next wait is the shortest.
    fn steady(&mut self) {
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

        if started {
            self.changed(user.id());
        }

        Ok(incoming_share(share)?)
    }

    /// The shares the user opened and has not answered, newest first. Only the
    /// one with the ID `copy_of` holds its copy.
    pub async fn incoming(
        &self,
        user: &User,
        copy_of: Option<Uuid>,
    ) -> Result<Vec<IncomingShare>, ApiError> {
        let shares = user.incoming_shares(copy_of).await?;
        Ok(shares
            .into_iter()
            .map(incoming_share)
            .collect::<Result<_>>()?)
    }

    /// Adds the copy of the user's opened share `id` to their chats and returns
    /// the chat, or discards the share. Adding starts no run, and the sender's
    /// server still gets the receipt of an added copy.
    pub async fn answer_incoming(
        &self,
        user: &User,
        id: Uuid,
        add: bool,
    ) -> Result<Option<Session>, ApiError> {
        let session = match add {
            true => Some(user.add_incoming_share(id).await??),
            false => {
                user.discard_incoming_share(id).await??;

                if let Ok(exchange) = self.exchange() {
                    exchange.forget(id);
                }

                None
            }
        };
        self.changed(user.id());
        Ok(session)
    }

    /// Asks again for the shares that waited when the server stopped.
    pub(super) async fn resume(self: Arc<Self>, exchange: Weak<Exchange>) {
        let mut redial = Redial::new(self.times);

        let pending = loop {
            let read = async {
                self.store.drop_expired_secrets().await?;
                self.store.pending_incoming_shares().await
            };

            match read.await {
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
            self.store.drop_expired_secrets().await?;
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
        let dialing = timeout(DIAL_WAIT, endpoint.connect(share.sender, SHARE_ALPN));
        let connection = timeout(left, dialing)
            .await
            .context("the link's time is over")?
            .context("the dial took too long")?
            // Its text may hold what the other server chose to say.
            .map_err(|_| anyhow!("the dial failed"))?;

        let mut waiting_since = None;
        let asked = select! {
            // A copy that is all here counts, though the connection has ended.
            biased;
            asked = ask(&connection, &request, &mut waiting_since) => asked,
            () = ended(&connection) => Err(FrameError::Lost.into()),
            () = sleep(left) => Err(anyhow!("the link's time is over")),
        };

        if waiting_since.is_some_and(|since: Instant| since.elapsed() >= STEADY) {
            redial.steady();
        }

        let (answer, send, recv) = asked?;
        let copy = match answer {
            Reply::Copy(copy) => copy,
            Reply::Waiting => bail!("the sender said twice that it waits"),
            // A server that does not speak the protocol will not start to.
            Reply::Unavailable | Reply::Broken => {
                return self.end(id, IncomingRefusal::Unavailable).await;
            }
            Reply::TooLarge => return self.end(id, IncomingRefusal::TooLong).await,
        };

        // The whole copy is here. The connection may end meanwhile: a sender
        // that leaves must not have its copy checked again on each dial.
        if !share.stored && !self.keep(id, copy).await? {
            return Ok(true);
        }

        select! {
            // A sender that takes no more bytes would hold this forever.
            known = timeout(self.times.receipt, send_receipt(send, recv)) => {
                known.context("the receipt took too long")??;
            }
            () = ended(&connection) => bail!("the connection was lost"),
        }

        connection.close(0u32.into(), b"");
        self.end(id, IncomingRefusal::Unavailable).await
    }

    /// Checks and stores the copy of share `id`. Returns whether it is here.
    async fn keep(&self, id: Uuid, copy: SharedCopy) -> Result<bool> {
        let place = self.checks.clone().acquire_owned().await?;
        // The check goes on when this task ends, so it holds its place itself.
        let checked = spawn_blocking(move || {
            let checked = received(copy, Utc::now());
            drop(place);
            checked
        });
        let (copy, encoded) = match checked.await? {
            Ok(checked) => checked,
            Err(refused) => {
                self.end(id, refused.into()).await?;
                return Ok(false);
            }
        };
        let Some(user) = self.store.keep_incoming_copy(id, &copy, &encoded).await? else {
            return Ok(false);
        };
        self.notify(
            &user,
            "A chat shared with you is here",
            "Read it before you add it to your chats.",
        );
        Ok(true)
    }

    /// Ends the wait of share `id`, which settles it: with the copy that is here,
    /// or without one because of `why`.
    async fn end(&self, id: Uuid, why: IncomingRefusal) -> Result<bool> {
        if let Some(user) = self.store.end_incoming_share(id, why).await? {
            self.changed(&user);
        }

        Ok(true)
    }
}

/// Asks for a share on `connection`, and waits for as long as the user of the
/// other server takes. `waiting_since` is set once that server says it waits.
async fn ask(
    connection: &Connection,
    request: &PeerRequest,
    waiting_since: &mut Option<Instant>,
) -> Result<(Reply, SendStream, RecvStream)> {
    let (mut send, mut recv) = connection.open_bi().await.map_err(|_| FrameError::Lost)?;
    send_frame(&mut send, request).await?;
    let mut reply = timeout(TRANSFER_WAIT, next_reply(&mut recv))
        .await
        .context("no reply in time")??;

    if reply == Reply::Waiting {
        *waiting_since = Some(Instant::now());
        reply = next_reply(&mut recv).await?;
    }

    Ok((reply, send, recv))
}

/// Tells the sender's server that the copy is stored, until it says it knows.
async fn send_receipt(mut send: SendStream, mut recv: RecvStream) -> Result<()> {
    send_frame(&mut send, &PeerReceipt {}).await?;

    match next_reply(&mut recv).await? {
        Reply::Unavailable => Ok(()),
        _ => bail!("the sender did not say that it has the receipt"),
    }
}

impl From<NotAnswered> for ApiError {
    fn from(why: NotAnswered) -> Self {
        match why {
            NotAnswered::NotFound => Self::NotFound {},
            NotAnswered::NotReady | NotAnswered::Unavailable | NotAnswered::Added => {
                Self::Conflict {
                    message: why.to_string(),
                }
            }
        }
    }
}

fn incoming_share(share: IncomingRow) -> Result<IncomingShare> {
    Ok(IncomingShare {
        id: share.id,
        code: share.code,
        state: share.state,
        title: share.title,
        newest_only: share.newest_only,
        refusal: share.refusal,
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
    /// More than a reply may take.
    TooLarge,
    /// Not a reply at all.
    Broken,
}

async fn next_reply(recv: &mut RecvStream) -> Result<Reply> {
    Ok(match read_frame(recv, MAX_REPLY_BYTES).await {
        Ok(PeerReply::Waiting) => Reply::Waiting,
        Ok(PeerReply::Copy(copy)) => Reply::Copy(copy),
        Ok(PeerReply::Unavailable) => Reply::Unavailable,
        Err(FrameError::TooLarge) => Reply::TooLarge,
        Err(FrameError::Unreadable) => Reply::Broken,
        Err(e @ FrameError::Lost) => return Err(e.into()),
    })
}
