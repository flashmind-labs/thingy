//! Answers the servers that ask for a share. Everything they send is a
//! stranger's: a peer is known only by the key its connection proves, and hears
//! the same `Unavailable` for every refusal.

use super::{
    MAX_NAME_CHARS, Shares,
    copy::plain_line,
    exchange::{Exchange, HeldPlace, MAX_ASKS_PER_KEY, MAX_REQUESTS_PER_SHARE, StrangerPlace},
    secret_hash,
    wire::{FrameError, MAX_REQUEST_BYTES, TRANSFER_WAIT, ended, read_frame, send_frame},
};
use crate::{
    protocol::{PeerReceipt, PeerReply, PeerRequest, PeerReveal, ShareHandshake, ShareNonce, http},
    store::{Asked, AskedShare, PeerAsk, Requester, Standing},
};
use anyhow::{Context, Result, bail};
use chacha20poly1305::aead::Generate;
use chrono::{DateTime, Utc};
use iroh::endpoint::{Connection, RecvStream, SendStream};
use std::time::Duration;
use tokio::{
    select,
    time::{sleep, timeout},
};
use uuid::Uuid;

/// How long a peer has to take a short reply, and then to close.
const REPLY_WAIT: Duration = Duration::from_secs(5);
/// The least wait before an expired share is read again: the database's clock
/// decides, and may be a little behind.
const EXPIRY_GRACE: Duration = Duration::from_millis(50);

/// A peer's connection to a share.
struct Peer {
    requester: Requester,
    share: Uuid,
    send: SendStream,
    recv: RecvStream,
}

impl Shares {
    /// Answers the server on `connection`, until it has its answer or either
    /// side ends it. It takes one stream.
    pub(super) async fn answer_peer(&self, exchange: &Exchange, connection: &Connection) {
        if let Err(e) = self.answer_stream(exchange, connection).await {
            // Any stranger can cause it, so it stays out of an ordinary log.
            log::trace!("a server that asked for a share was dropped: {e:#}");
        }
    }

    async fn answer_stream(&self, exchange: &Exchange, connection: &Connection) -> Result<()> {
        // Closing with no reply tells an honest server to try again later.
        let Some(stranger) = exchange.admit(connection.remote_id()) else {
            bail!("too many connections");
        };
        let asking = async {
            let (send, mut recv) = select! {
                stream = connection.accept_bi() => stream.map_err(|_| FrameError::Lost)?,
                _ = connection.accept_uni() => bail!("a stream it may not open"),
            };
            // From here on any other stream ends the connection.
            let request: PeerRequest = select! {
                request = read_frame(&mut recv, MAX_REQUEST_BYTES) => request?,
                () = ended(connection) => bail!("the connection ended before its request"),
            };
            anyhow::Ok((send, recv, request))
        };
        let asking = async {
            let asked = timeout(self.times.request, asking).await;
            asked.context("no request in time")?
        };
        let (mut send, mut recv, request) = stranger.wait_for(asking).await?;
        let requester = Requester {
            key: stranger.key(),
            commitment: request.commitment.clone(),
        };

        let share = match self.take_request(&requester, &request).await? {
            Asked::Found(share) => share,
            Asked::Full(_) => bail!("too many ask for one share"),
            Asked::Unavailable => return refuse(&stranger, connection, &mut send).await,
        };

        // It is a stranger until it showed its nonce, so silence here ends as before.
        let revealing = async {
            let revealed = timeout(self.times.request, async {
                send_frame(&mut send, &PeerReply::Nonce(share.nonce.clone())).await?;
                select! {
                    reveal = read_frame::<PeerReveal>(&mut recv, MAX_REQUEST_BYTES) => Ok(reveal?),
                    () = ended(connection) => bail!("the connection ended before its nonce"),
                }
            });
            revealed.await.context("no nonce in time")?
        };
        let PeerReveal { nonce } = stranger.wait_for(revealing).await?;
        let sender = exchange.endpoint.id();

        if nonce.commitment(&requester.key, &sender) != requester.commitment {
            return refuse(&stranger, connection, &mut send).await;
        }

        let handshake = ShareHandshake {
            sender: &sender,
            requester: &requester.key,
            secret: &request.secret,
            requester_nonce: &nonce,
            sender_nonce: &share.nonce,
        };
        // The connection may end meanwhile: a request that the user can see always
        // comes with its notice.
        self.reveal(&share, &requester, &handshake.code()).await?;

        select! {
            answered = self.answer_ask(exchange, stranger, requester, send, recv, share) => answered,
            () = ended(connection) => Ok(()),
        }
    }

    /// Finds the share that `requester` asks for, and saves the request.
    async fn take_request(&self, requester: &Requester, request: &PeerRequest) -> Result<Asked> {
        let claimed_name = request
            .name
            .as_deref()
            .and_then(|name| plain_line(name, MAX_NAME_CHARS));
        let asked = self
            .store
            .ask_for_share(PeerAsk {
                secret_hash: &secret_hash(&request.secret),
                requester,
                asker: &request.asker,
                claimed_name: claimed_name.as_deref(),
                nonce: ShareNonce(<[u8; 32]>::generate()),
                most_requests: MAX_REQUESTS_PER_SHARE,
                most_asks: MAX_ASKS_PER_KEY,
            })
            .await?;

        match &asked {
            Asked::Found(share) if share.replaced => self.changed(&share.user),
            Asked::Full(Some(user)) => self.notify(
                user,
                "Too many people ask for a chat you shared",
                "Its link takes no more requests. Cancel it and make a new link.",
            ),
            Asked::Found(_) | Asked::Full(None) | Asked::Unavailable => {}
        }

        Ok(asked)
    }

    /// Lets the share's user see the request of `requester`, which showed the nonce of its
    /// commitment. They have one notice of it, however often it starts over.
    async fn reveal(&self, share: &AskedShare, requester: &Requester, code: &str) -> Result<()> {
        let revealed = self
            .store
            .reveal_share_request(share.id, requester, &share.nonce, code);
        let revealed = revealed.await?.context("the request is gone")?;

        if revealed.asks && !revealed.told {
            self.notify(
                &share.user,
                "Someone asks for a chat you shared",
                "Compare the code with them before you approve.",
            );
        } else if revealed.asks {
            self.changed(&share.user);
        }

        Ok(())
    }

    /// Keeps a peer whose request the user can see on its share, and answers it.
    async fn answer_ask(
        &self,
        exchange: &Exchange,
        stranger: StrangerPlace<'_>,
        requester: Requester,
        send: SendStream,
        recv: RecvStream,
        share: AskedShare,
    ) -> Result<()> {
        let AskedShare {
            id: share,
            card,
            user,
            expires_at,
            ..
        } = share;

        // Held before its share is read again, so no change is missed.
        let deleted = self.store.sessions_deleted();
        let Some(mut place) = exchange.hold(&user, share, card, deleted) else {
            bail!("too many servers wait");
        };
        drop(stranger);
        let peer = Peer {
            requester,
            share,
            send,
            recv,
        };

        let replaced = place.replaced();

        select! {
            served = self.serve(peer, &mut place, &user, expires_at) => served,
            () = replaced => Ok(()),
        }
    }

    /// Keeps `peer` until its share is approved or gone, and then answers. The
    /// share is read from the database before each reply.
    async fn serve(
        &self,
        mut peer: Peer,
        place: &mut HeldPlace<'_>,
        user: &str,
        expires_at: DateTime<Utc>,
    ) -> Result<()> {
        let mut told = false;

        loop {
            match self
                .store
                .share_standing(peer.share, &peer.requester)
                .await?
            {
                Standing::Approved => return self.deliver(peer, place, user).await,
                Standing::Unavailable => return unavailable(&mut peer.send).await,
                Standing::Waiting if told => {}
                Standing::Waiting => {
                    reply(&mut peer.send, &PeerReply::Waiting).await?;
                    told = true;
                }
            }

            let left = (expires_at - Utc::now()).to_std().unwrap_or_default();
            select! {
                () = place.changed() => {}
                () = sleep(left.max(EXPIRY_GRACE)) => {}
            }
        }
    }

    /// Sends the copy and waits for the receipt. The copy stays here until the
    /// receipt is recorded: when anything fails before that, the same request can
    /// fetch it again.
    async fn deliver(&self, mut peer: Peer, place: &mut HeldPlace<'_>, user: &str) -> Result<()> {
        let Some(copy) = self
            .store
            .approved_copy(peer.share, &peer.requester)
            .await?
        else {
            return unavailable(&mut peer.send).await;
        };
        let copy = PeerReply::Copy(http::decode(&copy)?);

        {
            let sending = timeout(TRANSFER_WAIT, send_frame(&mut peer.send, &copy));
            tokio::pin!(sending);

            loop {
                select! {
                    sent = &mut sending => {
                        sent.context("the copy was not taken in time")??;
                        break;
                    }
                    () = place.changed() => {
                        if !self.approved(peer.share, &peer.requester).await? {
                            bail!("the share was cancelled while its copy went out");
                        }
                    }
                }
            }
        }

        // A task of its own: the peer can have the copy now and end this.
        let (store, share) = (self.store.clone(), peer.share);
        let requester = peer.requester.clone();
        tokio::spawn(async move { store.note_copy_sent(share, &requester).await }).await??;
        self.changed(user);

        // Some of the copy may still be on its way. A cancel stops the rest,
        // and a peer that has all of it already still says so.
        let mut stopped = false;
        let receipt = timeout(TRANSFER_WAIT, read_frame(&mut peer.recv, MAX_REQUEST_BYTES));
        tokio::pin!(receipt);

        loop {
            select! {
                receipt = &mut receipt => {
                    let PeerReceipt {} = receipt.context("no receipt in time")??;
                    break;
                }
                () = place.changed(), if !stopped => {
                    if !self.approved(peer.share, &peer.requester).await? {
                        peer.send.reset(0u32.into())?;
                        stopped = true;
                    }
                }
            }
        }

        self.store
            .deliver_share(peer.share, &peer.requester)
            .await?;
        self.changed(user);

        if stopped {
            return Ok(());
        }

        // The share is used, which also tells the peer its receipt is here.
        unavailable(&mut peer.send).await
    }

    async fn approved(&self, share: Uuid, requester: &Requester) -> Result<bool> {
        Ok(self.store.share_standing(share, requester).await? == Standing::Approved)
    }
}

/// Sends a short reply.
async fn reply(send: &mut SendStream, reply: &PeerReply) -> Result<()> {
    timeout(REPLY_WAIT, send_frame(send, reply))
        .await
        .context("a reply was not taken in time")??;
    Ok(())
}

/// Gives a stranger the one answer to every refusal.
async fn refuse(
    stranger: &StrangerPlace<'_>,
    connection: &Connection,
    send: &mut SendStream,
) -> Result<()> {
    select! {
        refused = stranger.wait_for(unavailable(send)) => refused,
        () = ended(connection) => Ok(()),
    }
}

/// Sends the one answer to every refusal, and gives the peer a moment to read
/// it: the peer closes once it has.
async fn unavailable(send: &mut SendStream) -> Result<()> {
    reply(send, &PeerReply::Unavailable).await?;
    send.finish()?;
    sleep(REPLY_WAIT).await;
    Ok(())
}
