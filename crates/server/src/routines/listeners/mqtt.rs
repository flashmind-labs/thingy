//! MQTT 3.1.1 subscriptions over the listeners' own connection, so their address is checked.
//! rumqttc reads and writes the packets.

use super::{
    MqttSource,
    adapter::{Adapter, Dial, Failure, MAX_MESSAGE, Messages},
};
use async_trait::async_trait;
use futures::{SinkExt, StreamExt};
use rumqttc::{
    Codec, Connect, ConnectReturnCode, Login, Packet, PubAck, Publish, QoS, Subscribe,
    SubscribeReasonCode,
};
use secrecy::ExposeSecret;
use serde_json::{Value, json};
use tokio::{net::TcpStream, time::timeout};
use tokio_rustls::client::TlsStream;
use tokio_util::codec::Framed;
use uuid::Uuid;

type Connection = Framed<TlsStream<TcpStream>, Codec>;

pub(super) struct MqttAdapter(pub(super) MqttSource);

#[async_trait]
impl Adapter for MqttAdapter {
    async fn open(&mut self, dial: &mut Dial<'_>) -> Result<Messages, Failure> {
        let MqttSource {
            host,
            port,
            topic,
            login,
        } = &self.0;
        let mut connect = Connect::new(format!("thingy-{}", Uuid::new_v4().simple()));
        connect.clean_session = true;
        connect.keep_alive = u16::try_from(dial.idle.as_secs()).unwrap_or(u16::MAX);

        if let Some(login) = login {
            let password = dial.secret(&login.password_secret, &[host])?;
            connect.login = Some(Login::new(&login.username, password.expose_secret()));
        }

        let codec = Codec {
            max_incoming_size: MAX_MESSAGE,
            max_outgoing_size: MAX_MESSAGE,
        };
        let mut connection = Framed::new(dial.network.connect(host, *port).await?, codec);
        let subscribing = subscribe(&mut connection, connect, topic);
        let early = timeout(dial.idle, subscribing)
            .await
            .map_err(|_| Failure::Silent)??;

        let idle = dial.idle;
        Ok(async_stream::try_stream! {
            for publish in early {
                if let Some(message) = take(&mut connection, publish).await? {
                    yield message;
                }
            }

            // A quiet broker is asked once whether it is still there.
            let mut asked = false;

            loop {
                let packet = match timeout(idle / 2, connection.next()).await {
                    Ok(Some(packet)) => packet.map_err(ended)?,
                    Ok(None) => Err(Failure::Closed)?,
                    Err(_) if asked => Err(Failure::Silent)?,
                    Err(_) => {
                        asked = true;
                        send(&mut connection, Packet::PingReq).await?;
                        continue;
                    }
                };
                asked = false;

                match packet {
                    Packet::Publish(publish) => {
                        if let Some(message) = take(&mut connection, publish).await? {
                            yield message;
                        }
                    }
                    Packet::Disconnect => Err(Failure::Closed)?,
                    _ => {}
                }
            }
        }
        .boxed())
    }
}

/// Signs in and subscribes; returns what the broker sent before it confirmed.
async fn subscribe(
    connection: &mut Connection,
    connect: Connect,
    topic: &str,
) -> Result<Vec<Publish>, Failure> {
    send(connection, Packet::Connect(connect)).await?;

    match next(connection).await? {
        Packet::ConnAck(ack) => match ack.code {
            ConnectReturnCode::Success => {}
            ConnectReturnCode::BadUserNamePassword | ConnectReturnCode::NotAuthorized => {
                return Err(Failure::Refused);
            }
            ConnectReturnCode::ServiceUnavailable => return Err(Failure::Unreachable),
            _ => return Err(Failure::Protocol),
        },
        _ => return Err(Failure::Protocol),
    }

    let mut subscribe = Subscribe::new(topic, QoS::AtLeastOnce);
    subscribe.pkid = 1;
    send(connection, Packet::Subscribe(subscribe)).await?;
    let mut early = Vec::new();

    loop {
        match next(connection).await? {
            Packet::SubAck(ack) if ack.return_codes.contains(&SubscribeReasonCode::Failure) => {
                return Err(Failure::Refused);
            }
            Packet::SubAck(_) => return Ok(early),
            // Few come this early, so more is a broker that never confirms.
            Packet::Publish(publish) if early.len() < 64 => early.push(publish),
            _ => return Err(Failure::Protocol),
        }
    }
}

/// Confirms `publish` and returns it as `{topic, payload}`; `None` when its payload is not text.
async fn take(connection: &mut Connection, publish: Publish) -> Result<Option<String>, Failure> {
    if publish.qos == QoS::AtLeastOnce {
        send(connection, Packet::PubAck(PubAck::new(publish.pkid))).await?;
    }

    let Ok(text) = std::str::from_utf8(&publish.payload) else {
        return Ok(None);
    };
    let payload = serde_json::from_str(text).unwrap_or_else(|_| Value::from(text));
    Ok(Some(
        json!({"topic": publish.topic, "payload": payload}).to_string(),
    ))
}

async fn send(connection: &mut Connection, packet: Packet) -> Result<(), Failure> {
    connection.send(packet).await.map_err(ended)
}

async fn next(connection: &mut Connection) -> Result<Packet, Failure> {
    connection
        .next()
        .await
        .ok_or(Failure::Closed)?
        .map_err(ended)
}

fn ended(error: rumqttc::mqttbytes::Error) -> Failure {
    use rumqttc::mqttbytes::Error;

    match error {
        Error::PayloadSizeLimitExceeded { .. } => Failure::TooLong,
        Error::Io(_) => Failure::Closed,
        _ => Failure::Protocol,
    }
}
