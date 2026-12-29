//! Responses that stay open: JSON on each line, or server-sent events.

use super::{
    Auth, Format, HttpSource, Method,
    adapter::{Adapter, Dial, Failure, MAX_MESSAGE, Messages},
};
use async_trait::async_trait;
use eventsource_stream::{EventStreamError, Eventsource};
use futures::{StreamExt, TryStreamExt, future::ready, stream};
use reqwest::{
    RequestBuilder, Response,
    header::{ACCEPT, AUTHORIZATION, HeaderMap, HeaderName, HeaderValue},
};
use secrecy::{ExposeSecret, SecretString};
use std::io;
use tokio_util::{
    codec::{FramedRead, LinesCodec, LinesCodecError},
    io::StreamReader,
};
use url::Url;

pub(super) struct HttpAdapter(pub(super) HttpSource);

#[async_trait]
impl Adapter for HttpAdapter {
    async fn open(&mut self, dial: &mut Dial<'_>) -> Result<Messages, Failure> {
        let mut url = self.0.url.clone();
        let mut headers = sign(self.0.auth.as_ref(), &mut url, dial)?;
        let accepts = match self.0.format {
            Format::JsonLines => "application/x-ndjson, application/json",
            Format::ServerSentEvents => "text/event-stream",
        };
        headers.insert(ACCEPT, HeaderValue::from_static(accepts));

        let client = dial.network.http(dial.idle)?;
        let request = match self.0.method {
            Method::Get => client.get(url),
            Method::Post => client.post(url),
        };
        let response = send(request.headers(headers), dial).await?;

        match Failure::of(&response) {
            Some(failure) => Err(failure),
            None => Ok(messages(response, self.0.format)),
        }
    }
}

/// Puts `auth`'s secret in the headers it returns, or in `url`.
pub(super) fn sign(
    auth: Option<&Auth>,
    url: &mut Url,
    dial: &mut Dial<'_>,
) -> Result<HeaderMap, Failure> {
    let mut headers = HeaderMap::new();
    let Some(auth) = auth else {
        return Ok(headers);
    };
    let host = url.host_str().ok_or(Failure::Settings)?.to_owned();
    let mut value = |secret| dial.secret(secret, &[&host]);

    match auth {
        Auth::Bearer { secret } => {
            headers.insert(AUTHORIZATION, bearer(&value(secret)?)?);
        }
        Auth::Basic { username, secret } => {
            headers.insert(AUTHORIZATION, basic(username, &value(secret)?)?);
        }
        Auth::Header { name, secret } => {
            let name = HeaderName::try_from(name).map_err(|_| Failure::Settings)?;
            headers.insert(name, sensitive(value(secret)?.expose_secret())?);
        }
        Auth::Query { name, secret } => {
            let secret = value(secret)?;
            url.query_pairs_mut()
                .append_pair(name, secret.expose_secret());
        }
    }

    Ok(headers)
}

pub(super) fn bearer(token: &SecretString) -> Result<HeaderValue, Failure> {
    sensitive(&format!("Bearer {}", token.expose_secret()))
}

fn basic(username: &str, password: &SecretString) -> Result<HeaderValue, Failure> {
    use base64::{Engine, engine::general_purpose::STANDARD};

    let pair = format!("{username}:{}", password.expose_secret());
    sensitive(&format!("Basic {}", STANDARD.encode(pair)))
}

/// A header value that debug output leaves out.
fn sensitive(value: &str) -> Result<HeaderValue, Failure> {
    let mut value = HeaderValue::from_str(value).map_err(|_| Failure::Settings)?;
    value.set_sensitive(true);
    Ok(value)
}

/// Sends `request` and waits for the start of its response.
pub(super) async fn send(request: RequestBuilder, dial: &Dial<'_>) -> Result<Response, Failure> {
    tokio::time::timeout(dial.idle, request.send())
        .await
        .map_err(|_| Failure::Silent)?
        .map_err(Failure::from)
}

/// The messages of `response`, none longer than [`MAX_MESSAGE`], and how it ended.
pub(super) fn messages(response: Response, format: Format) -> Messages {
    let body = response.bytes_stream().map_err(io::Error::other);
    let lines = FramedRead::new(
        StreamReader::new(body),
        LinesCodec::new_with_max_length(MAX_MESSAGE),
    )
    .map_err(|error| match error {
        LinesCodecError::MaxLineLengthExceeded => Failure::TooLong,
        LinesCodecError::Io(_) => Failure::Closed,
    })
    .chain(stream::once(ready(Err(Failure::Closed))));

    match format {
        Format::JsonLines => lines
            .try_filter(|line| ready(!line.trim().is_empty()))
            .boxed(),
        Format::ServerSentEvents => {
            // An event may have any number of lines, so they are counted up to its blank one.
            let mut length = 0;
            let lines = lines.map(move |line| {
                let line = line?;
                length = match line.is_empty() {
                    true => 0,
                    false => length + line.len(),
                };

                match length > MAX_MESSAGE {
                    true => Err(Failure::TooLong),
                    false => Ok(line + "\n"),
                }
            });

            lines
                .eventsource()
                .map(|event| match event {
                    Ok(event) => Ok(event.data),
                    Err(EventStreamError::Transport(failure)) => Err(failure),
                    Err(_) => Err(Failure::Protocol),
                })
                .boxed()
        }
    }
}
