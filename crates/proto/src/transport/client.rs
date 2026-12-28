//! The apps' side of `http`: one `Client` per server, signed in as this
//! device's key. It reaches the server at a URL or, with `dial`, by its
//! iroh endpoint id.

use crate::{
    ApiError, AppEvent, Call, Duplex, JoinAccount, ListDevices, Platform, Stream,
    desktop::DESKTOP_ALPN,
    dial::{Dial, Payload, Reply, ServerAddress},
    http::{
        self, ACCEPT_HEADER, CONTENT_TYPE, Compressor, Decompressor, ENCODING_HEADER, ERR,
        EVENTS_PATH, HEARTBEAT, OK, PLATFORM_HEADER, REFUSED_HEADER, Refusal, SERVER_PATH,
        SESSION_PATH, ServerInfo, SessionStart, SessionToken, VERSION_HEADER, ZSTD,
    },
    link::join_code,
};
use anyhow::{Context, Result, anyhow, bail};
use bytes::{Bytes, BytesMut};
use futures::{FutureExt, StreamExt, TryStreamExt, future::BoxFuture, stream::BoxStream};
use iroh::{Endpoint, EndpointAddr, EndpointId, SecretKey, endpoint::Connection};
use reqwest::{
    Body, Method, StatusCode,
    header::{AUTHORIZATION, CONTENT_TYPE as CONTENT_TYPE_HEADER, HeaderMap, HeaderValue},
};
use serde::{Serialize, de::DeserializeOwned};
use std::{
    io,
    marker::PhantomData,
    sync::{PoisonError, RwLock},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tokio::{
    sync::{OnceCell, mpsc},
    time::timeout,
};
use tokio_util::{codec::FramedRead, io::StreamReader};

pub type AsyncMutex<T> = tokio::sync::Mutex<T>;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
/// A token is renewed this long before it runs out.
const RENEW_BEFORE: Duration = Duration::from_secs(60);
/// A quiet events stream is given up after this: two heartbeats missed.
pub const EVENTS_SILENCE: Duration = Duration::from_secs(HEARTBEAT.as_secs() * 5 / 2);
/// `Duplex` frames waiting to go up.
const UPLINK_QUEUE: usize = 16;

/// A session token and when to stop using it.
struct Token {
    bearer: String,
    renew_at: Instant,
}

/// How requests get to the server.
enum Transport {
    Http {
        client: RwLock<reqwest::Client>,
        base: String,
    },
    Iroh(Box<Dial>),
}

/// One server, reached over HTTP as `identity`. Requests run concurrently;
/// errors the server sends back are `ApiError`, and a refused key is
/// `Refusal`, both recoverable by downcast.
pub struct Client {
    transport: Transport,
    /// The server's address as text.
    base: String,
    identity: SecretKey,
    platform: Option<Platform>,
    version: Option<String>,
    server: OnceCell<ServerInfo>,
    /// Held while a token is made, so concurrent requests make one.
    token: AsyncMutex<Option<Token>>,
}

impl Client {
    /// A client of the server at `base` (see `ServerAddress`), such as
    /// `https://example.com` or `iroh:<endpoint id>`. Plain `http://` is for
    /// a server on this machine. An iroh server is dialed by the first
    /// request, from an endpoint with `identity` as its key.
    pub fn new(base: &str, identity: SecretKey) -> Result<Self> {
        let address = base.parse::<ServerAddress>()?;
        let base = address.to_string();
        let transport = match address {
            ServerAddress::Http(base) => Transport::Http {
                client: RwLock::new(https_client()?),
                base,
            },
            ServerAddress::Iroh(server) => {
                Transport::Iroh(Box::new(Dial::new(server, identity.clone())))
            }
        };
        Ok(Self::over(transport, base, identity))
    }

    /// A client of the iroh server at `server`, dialed from `endpoint`: for
    /// an app that has an endpoint already, or one set up without relays.
    pub fn with_endpoint(
        endpoint: Endpoint,
        server: impl Into<EndpointAddr>,
        identity: SecretKey,
    ) -> Self {
        let server = Into::<EndpointAddr>::into(server);
        let base = ServerAddress::Iroh(server.clone()).to_string();
        Self::over(
            Transport::Iroh(Box::new(Dial::from_endpoint(endpoint, server))),
            base,
            identity,
        )
    }

    fn over(transport: Transport, base: String, identity: SecretKey) -> Self {
        Self {
            transport,
            base,
            identity,
            platform: None,
            version: None,
            server: OnceCell::new(),
            token: AsyncMutex::new(None),
        }
    }

    /// Names the app on each request: which one it is and its own version,
    /// such as "0.1.0 (142)".
    pub fn with_app(mut self, platform: Platform, version: impl Into<String>) -> Self {
        self.platform = Some(platform);
        self.version = Some(version.into());
        self
    }

    /// This device's key, which the server knows it by.
    pub fn id(&self) -> EndpointId {
        self.identity.public()
    }

    pub fn base(&self) -> &str {
        &self.base
    }

    /// A new connection for the desktop link (`desktop`), from the same
    /// endpoint and key as the requests, or `None` for a server reached by
    /// URL, which has no desktop link.
    ///
    /// Boxed, as `Dial::send` is, so a caller's future does not carry
    /// iroh's types.
    pub fn desktop_link(&self) -> BoxFuture<'_, Result<Option<Connection>>> {
        async move {
            match &self.transport {
                Transport::Http { .. } => Ok(None),
                Transport::Iroh(dial) => dial.connect(DESKTOP_ALPN).await.map(Some),
            }
        }
        .boxed()
    }

    /// Readies the connection after the system may have frozen the app: one
    /// the server no longer answers on is dropped, and the next request makes
    /// a new one. True when the events stream should be opened again.
    pub async fn refresh(&self) -> Result<bool> {
        match &self.transport {
            // Its pool cannot be probed, so later requests start a new one.
            Transport::Http { client, .. } => {
                let fresh = https_client()?;
                *client.write().unwrap_or_else(PoisonError::into_inner) = fresh;
                Ok(true)
            }
            Transport::Iroh(dial) => Ok(dial.refresh().await),
        }
    }

    /// The server's key and whether it has hosted sign-in. Asks once; makes
    /// no account.
    pub async fn server_info(&self) -> Result<&ServerInfo> {
        self.server
            .get_or_try_init(|| async {
                let response = self
                    .deliver(Method::GET, SERVER_PATH, None, Payload::Empty)
                    .await?;
                let body = ok_body(response).await?;
                http::decode(&body).context("could not read the server's reply")
            })
            .await
    }

    /// The server's key, which link offers are signed for.
    pub async fn server_id(&self) -> Result<EndpointId> {
        let info = self.server_info().await?;
        info.id.parse().context("the server sent a bad key")
    }

    /// Only redeem an invitation as a guest. JoinAccount on a signed-in
    /// device would merge accounts.
    pub async fn join_as_guest(&self, input: &str) -> Result<()> {
        let code = join_code(input).context("Invalid invitation code")?;
        match self.call(&ListDevices {}).await {
            Ok(_) => bail!("Already connected. Leave the invitation code empty."),
            Err(error)
                if matches!(
                    error.downcast_ref::<ApiError>(),
                    Some(ApiError::Unauthorized {})
                ) => {}
            Err(error) => return Err(error),
        }
        self.call(&JoinAccount { code }).await
    }

    /// Sends a request and returns its reply.
    pub async fn call<R: Call>(&self, request: &R) -> Result<R::Reply> {
        let body = http::encode(request)?;
        let response = self.post(&http::path(R::OP), body).await?;
        let reply = ok_body(response).await?;
        http::decode(&reply).context("could not read the server's reply")
    }

    /// Sends a request and returns its replies as they arrive.
    pub async fn stream<R: Stream>(&self, request: &R) -> Result<Replies<R::Reply>> {
        let body = http::encode(request)?;
        let response = self.post(&http::path(R::OP), body).await?;
        Ok(Replies::new(checked(response).await?))
    }

    /// Sends a request that keeps sending: `Uplink` carries what follows it,
    /// and the replies arrive as they come.
    pub async fn duplex<R: Duplex>(
        &self,
        request: &R,
    ) -> Result<(Uplink<R::Up>, Replies<R::Reply>)> {
        let (tx, mut rx) = mpsc::channel(UPLINK_QUEUE);
        let mut uplink = Uplink {
            tx: Some(tx),
            _up: PhantomData,
        };
        uplink.send_bytes(&http::encode(request)?).await?;
        // The body cannot be sent twice, so the token is made first.
        let token = self.bearer().await?;
        let body = futures::stream::poll_fn(move |cx| rx.poll_recv(cx)).boxed();
        let response = self
            .deliver(
                Method::POST,
                &http::path(R::OP),
                Some(&token),
                Payload::Stream(body),
            )
            .await?;
        Ok((uplink, Replies::new(checked(response).await?)))
    }

    /// Opens the events stream, after the notice `after` when given.
    pub async fn events(&self, after: Option<i64>) -> Result<Events> {
        let path = match after {
            Some(after) => format!("{EVENTS_PATH}?after={after}"),
            None => EVENTS_PATH.to_owned(),
        };
        let response = self.send(Method::GET, &path, None).await?;
        Ok(Events {
            frames: frames(checked(response).await?),
        })
    }

    async fn post(&self, path: &str, body: Vec<u8>) -> Result<Reply> {
        self.send(Method::POST, path, Some(Bytes::from(body))).await
    }

    /// Sends with the session token, making a new one once when the server
    /// says it is stale.
    async fn send(&self, method: Method, path: &str, body: Option<Bytes>) -> Result<Reply> {
        for attempt in 0..2 {
            let token = self.bearer().await?;
            let payload = body.clone().map_or(Payload::Empty, Payload::Whole);
            let response = self
                .deliver(method.clone(), path, Some(&token), payload)
                .await?;

            if response.status == StatusCode::UNAUTHORIZED && attempt == 0 {
                self.forget_token(&token).await;
                continue;
            }

            return Ok(response);
        }

        bail!("the server refused every session token")
    }

    /// Sends one request, signed in with `token` when given, and returns
    /// the reply as it starts.
    async fn deliver(
        &self,
        method: Method,
        path: &str,
        token: Option<&str>,
        payload: Payload,
    ) -> Result<Reply> {
        let mut headers = HeaderMap::new();
        headers.insert(CONTENT_TYPE_HEADER, HeaderValue::from_static(CONTENT_TYPE));
        headers.insert(ACCEPT_HEADER, HeaderValue::from_static(ZSTD));

        if let Some(token) = token {
            let mut bearer = HeaderValue::try_from(format!("Bearer {token}"))
                .context("the session token is not header text")?;
            bearer.set_sensitive(true);
            headers.insert(AUTHORIZATION, bearer);

            if let Some(platform) = self.platform {
                let platform = HeaderValue::try_from(platform.as_ref())
                    .context("the platform is not header text")?;
                headers.insert(PLATFORM_HEADER, platform);
            }

            if let Some(version) = &self.version {
                let version = HeaderValue::try_from(version.as_str())
                    .context("the app's version is not header text")?;
                headers.insert(VERSION_HEADER, version);
            }
        }

        // Signing in goes as it is: only then is it known what the server reads.
        let packs = token.is_some() && self.server.get().is_some_and(|server| server.zstd);
        let payload = if packs {
            compressed(payload, &mut headers)?
        } else {
            payload
        };

        self.transport
            .send(method, path, headers, payload)
            .await
            .context("the server did not answer")?
            .decompressed()
    }

    /// A session token good for now, made if there is none.
    async fn bearer(&self) -> Result<String> {
        let mut token = self.token.lock().await;

        if let Some(token) = token.as_ref().filter(|t| Instant::now() < t.renew_at) {
            return Ok(token.bearer.clone());
        }

        let made = self.start_session().await?;
        let bearer = made.bearer.clone();
        *token = Some(made);
        Ok(bearer)
    }

    async fn forget_token(&self, stale: &str) {
        let mut token = self.token.lock().await;

        if token.as_ref().is_some_and(|t| t.bearer == stale) {
            *token = None;
        }
    }

    async fn start_session(&self) -> Result<Token> {
        let server = self.server_id().await?;
        let at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let key = self.identity.public();
        let signature = self
            .identity
            .sign(&http::session_message(&server, &key, at));
        let start = SessionStart {
            key: key.to_string(),
            at,
            signature: signature.to_bytes().to_vec(),
        };
        let response = self
            .deliver(
                Method::POST,
                SESSION_PATH,
                None,
                Payload::Whole(Bytes::from(http::encode(&start)?)),
            )
            .await?;
        let body = ok_body(response).await?;
        let session: SessionToken =
            http::decode(&body).context("could not read the session token")?;
        let lasts = Duration::from_secs(session.expires_in).saturating_sub(RENEW_BEFORE);
        Ok(Token {
            bearer: session.token.expose().to_owned(),
            renew_at: Instant::now() + lasts,
        })
    }
}

fn https_client() -> Result<reqwest::Client> {
    Ok(crate::https::client()
        .connect_timeout(CONNECT_TIMEOUT)
        .build()?)
}

/// `payload` compressed, which `headers` then say, unless that saves nothing.
fn compressed(payload: Payload, headers: &mut HeaderMap) -> Result<Payload> {
    let packed = match payload {
        Payload::Empty => return Ok(Payload::Empty),
        Payload::Whole(body) => match http::compressed(&body) {
            Some(packed) => Payload::Whole(packed.into()),
            None => return Ok(Payload::Whole(body)),
        },
        Payload::Stream(frames) => {
            let mut compressor = Compressor::new()?;
            Payload::Stream(frames.map(move |frame| compressor.push(&frame?)).boxed())
        }
    };
    headers.insert(ENCODING_HEADER, HeaderValue::from_static(ZSTD));
    Ok(packed)
}

impl Transport {
    async fn send(
        &self,
        method: Method,
        path: &str,
        headers: HeaderMap,
        payload: Payload,
    ) -> Result<Reply> {
        let (client, base) = match self {
            Self::Http { client, base } => (client, base),
            Self::Iroh(dial) => return dial.send(method, path, headers, payload).await,
        };
        let client = client
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let request = client
            .request(method, format!("{base}{path}"))
            .headers(headers);
        let request = match payload {
            Payload::Empty => request,
            Payload::Whole(bytes) => request.body(bytes),
            Payload::Stream(stream) => request.body(Body::wrap_stream(stream)),
        };
        let response = request.send().await?;
        Ok(Reply {
            status: response.status(),
            headers: response.headers().clone(),
            body: response.bytes_stream().map_err(io::Error::other).boxed(),
        })
    }
}

impl Reply {
    /// The reply with its body as the server wrote it.
    fn decompressed(mut self) -> Result<Self> {
        let Some(encoding) = self.headers.remove(ENCODING_HEADER) else {
            return Ok(self);
        };

        if encoding != ZSTD {
            bail!("the server compressed its reply in an unknown way");
        }

        let mut decompressor = Decompressor::new()?;
        self.body = self
            .body
            .map(move |piece| decompressor.push(&piece?))
            .boxed();
        Ok(self)
    }

    /// The whole body.
    async fn bytes(self) -> io::Result<Bytes> {
        let whole = self
            .body
            .try_fold(BytesMut::new(), |mut whole, chunk| async move {
                whole.extend_from_slice(&chunk);
                Ok(whole)
            })
            .await?;
        Ok(whole.freeze())
    }
}

/// The response when it succeeded, else the error it carries.
async fn checked(response: Reply) -> Result<Reply> {
    let status = response.status;

    if status.is_success() {
        return Ok(response);
    }

    if let Some(refusal) = response
        .headers
        .get(REFUSED_HEADER)
        .and_then(|value| value.to_str().ok())
        .and_then(|text| text.parse::<Refusal>().ok())
    {
        return Err(refusal.into());
    }

    let body = response.bytes().await.unwrap_or_default();

    match http::decode::<ApiError>(&body) {
        Ok(error) => Err(error.into()),
        Err(_) => Err(anyhow!("the server answered {status}")),
    }
}

async fn ok_body(response: Reply) -> Result<Bytes> {
    let response = checked(response).await?;
    Ok(response.bytes().await?)
}

type Frames = FramedRead<
    StreamReader<BoxStream<'static, io::Result<Bytes>>, Bytes>,
    tokio_util::codec::LengthDelimitedCodec,
>;

fn frames(response: Reply) -> Frames {
    FramedRead::new(StreamReader::new(response.body), http::codec())
}

/// The replies of a `Stream` or `Duplex` request.
pub struct Replies<T> {
    frames: Frames,
    _reply: PhantomData<fn() -> T>,
}

impl<T: DeserializeOwned> Replies<T> {
    fn new(response: Reply) -> Self {
        Self {
            frames: frames(response),
            _reply: PhantomData,
        }
    }

    /// Next reply, `None` at end of stream. An error frame is an `ApiError`.
    pub async fn next(&mut self) -> Result<Option<T>> {
        let Some(frame) = self.frames.next().await else {
            return Ok(None);
        };
        let frame = frame.context("the stream broke")?;
        let (&tag, body) = frame.split_first().context("empty frame")?;

        match tag {
            OK => Ok(Some(
                http::decode(body).context("could not read the server's reply")?,
            )),
            ERR => Err(http::decode::<ApiError>(body)
                .context("could not read the server's error")?
                .into()),
            tag => bail!("unknown frame tag {tag}"),
        }
    }
}

/// The sending side of a `Duplex` request. Finish it to say nothing more
/// comes; dropping it does the same.
pub struct Uplink<T> {
    tx: Option<mpsc::Sender<io::Result<Bytes>>>,
    _up: PhantomData<fn(T)>,
}

impl<T: Serialize> Uplink<T> {
    pub async fn send(&mut self, up: &T) -> Result<()> {
        self.send_bytes(&http::encode(up)?).await
    }

    pub fn finish(&mut self) -> Result<()> {
        self.tx = None;
        Ok(())
    }

    async fn send_bytes(&mut self, body: &[u8]) -> Result<()> {
        let tx = self.tx.as_ref().context("the uplink is finished")?;
        tx.send(Ok(http::length_prefixed(body)))
            .await
            .map_err(|_| anyhow!("the request ended"))
    }
}

/// The events stream. It fails once the server goes quiet for longer than
/// its heartbeat allows.
pub struct Events {
    frames: Frames,
}

impl Events {
    /// Next event, `None` when the server ended the stream.
    pub async fn next(&mut self) -> Result<Option<AppEvent>> {
        let frame = match timeout(EVENTS_SILENCE, self.frames.next()).await {
            Ok(frame) => frame,
            Err(_) => bail!(
                "the server sent nothing for {} seconds",
                EVENTS_SILENCE.as_secs()
            ),
        };
        let Some(frame) = frame else {
            return Ok(None);
        };
        let frame = frame.context("the events stream broke")?;
        Ok(Some(
            http::decode(&frame).context("could not read an event")?,
        ))
    }
}

/// True when `error` is the server refusing this key.
pub fn refusal(error: &anyhow::Error) -> Option<Refusal> {
    error.downcast_ref::<Refusal>().copied()
}
