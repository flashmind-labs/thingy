//! The Cloudflare calls that publish the server, and the ones that undo them.
//! Each goes through the `execute` tool of Cloudflare's MCP server, which runs
//! a short script that sends it with the owner's access.

use super::{CloudflareError, Endpoints};
use reqwest::{Client, Method, StatusCode, header};
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::fmt;
use uuid::Uuid;

/// Zones read in one call, the most Cloudflare gives.
const PAGE: u32 = 50;
/// The most of Cloudflare's own words an error shows.
const REASON_CHARS: usize = 200;
/// Sends the request in `q` and gives back the status and the body as they are.
const SCRIPT: &str = r#"const r = await fetch("https://api.cloudflare.com/client/v4" + q.path, {
  method: q.method,
  headers: { "Content-Type": "application/json" },
  body: q.body === null ? undefined : JSON.stringify(q.body),
});
return { status: r.status, body: await r.json().catch(() => null) };"#;
/// The record types a proxied CNAME cannot share a name with.
const IN_THE_WAY: [&str; 3] = ["A", "AAAA", "CNAME"];

#[derive(Clone, Debug, Deserialize)]
pub(crate) struct Zone {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) account: Account,
}

#[derive(Clone, Debug, Deserialize)]
pub(crate) struct Account {
    pub(crate) id: String,
}

/// A DNS record, with what is needed to make it again.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub(crate) struct Record {
    /// Left out when the record is made again: Cloudflare gives a new one.
    #[serde(skip_serializing)]
    id: String,
    name: String,
    #[serde(rename = "type")]
    pub(crate) kind: String,
    pub(crate) content: String,
    ttl: u32,
    proxied: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    comment: Option<String>,
}

impl fmt::Display for Record {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.kind, self.content)
    }
}

/// What publishing made on Cloudflare, enough to run it and to remove it.
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Site {
    pub(crate) host: String,
    account: String,
    zone: String,
    tunnel: String,
    record: String,
    token: String,
    /// Where the tunnel sends requests, as it was when it was made.
    pub(crate) origin: String,
}

impl Site {
    pub(crate) fn url(&self) -> String {
        format!("https://{}", self.host)
    }

    /// What `cloudflared` runs the tunnel with.
    pub(crate) fn token(&self) -> SecretString {
        SecretString::from(self.token.clone())
    }
}

impl fmt::Debug for Site {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Site")
            .field("host", &self.host)
            .field("tunnel", &self.tunnel)
            .finish_non_exhaustive()
    }
}

/// What to publish, and where.
pub(crate) struct Plan<'a> {
    pub(crate) zone: &'a Zone,
    pub(crate) host: &'a str,
    /// The server's own address, as `cloudflared` reaches it.
    pub(crate) origin: &'a str,
    /// Whether to take the place of the records that have the name.
    pub(crate) replace: bool,
}

pub(crate) enum Published {
    /// `replaced` holds the records it took the place of.
    Done { site: Site, replaced: Vec<Record> },
    /// These have the name; nothing changed.
    InUse(Vec<Record>),
}

/// The signed-in owner's Cloudflare.
pub(crate) struct Api {
    http: Client,
    mcp: String,
    token: SecretString,
}

/// The answer to a `tools/call`.
#[derive(Deserialize)]
struct Called {
    result: Option<CallResult>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CallResult {
    #[serde(default)]
    is_error: bool,
    #[serde(default)]
    content: Vec<Text>,
}

#[derive(Default, Deserialize)]
struct Text {
    #[serde(default)]
    text: String,
}

/// What `SCRIPT` returns.
#[derive(Deserialize)]
struct Answer {
    status: u16,
    body: Value,
}

#[derive(Deserialize)]
struct Envelope {
    #[serde(default)]
    result: Value,
    #[serde(default)]
    errors: Vec<Reason>,
    #[serde(default)]
    result_info: Option<Pages>,
}

#[derive(Deserialize)]
struct Reason {
    message: String,
}

#[derive(Deserialize)]
struct Pages {
    #[serde(default)]
    total_pages: u32,
}

#[derive(Deserialize)]
struct Made {
    id: String,
}

#[derive(Deserialize)]
struct Batch {
    #[serde(default)]
    posts: Vec<Made>,
}

fn read<T: DeserializeOwned>(value: Value) -> Result<T, CloudflareError> {
    serde_json::from_value(value).map_err(|_| CloudflareError::Unreadable)
}

impl Api {
    pub(crate) fn new(http: Client, endpoints: &Endpoints, token: SecretString) -> Self {
        Self {
            http,
            mcp: endpoints.mcp.clone(),
            token,
        }
    }

    /// The domains the owner let Thingy see, by name.
    pub(crate) async fn zones(&self) -> Result<Vec<Zone>, CloudflareError> {
        let mut zones: Vec<Zone> = Vec::new();
        let mut page = 1;

        loop {
            let path = format!("/zones?status=active&per_page={PAGE}&page={page}");
            let answer = self.ask(Method::GET, &path, None).await?;
            zones.extend(read::<Vec<Zone>>(answer.result)?);

            if answer
                .result_info
                .is_none_or(|info| page >= info.total_pages)
            {
                break;
            }

            page += 1;
        }

        zones.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(zones)
    }

    /// Makes the tunnel and points the name at it. A failure undoes what it made.
    pub(crate) async fn publish(&self, plan: &Plan<'_>) -> Result<Published, CloudflareError> {
        let replaced = self.in_the_way(plan).await?;

        if !replaced.is_empty() && !plan.replace {
            return Ok(Published::InUse(replaced));
        }

        let account = &plan.zone.account.id;
        let name = tunnel_name(plan.host);
        let tunnel: Made = read(
            self.ask(
                Method::POST,
                &format!("/accounts/{account}/cfd_tunnel"),
                Some(json!({
                    "name": name,
                    "config_src": "cloudflare",
                })),
            )
            .await?
            .result,
        )?;

        match self.connect(plan, &tunnel.id, &replaced).await {
            Ok(site) => Ok(Published::Done { site, replaced }),
            // Without the tunnel, a record that may be there would point nowhere.
            Err(cause @ CloudflareError::Leftover { .. }) => Err(cause),
            Err(cause) => match self.delete_tunnel(account, &tunnel.id).await {
                Ok(()) => Err(cause),
                Err(_) => Err(CloudflareError::Leftover {
                    cause: Box::new(cause),
                    left: format!("the tunnel {name}"),
                }),
            },
        }
    }

    /// The steps after the tunnel exists. The DNS change is the last one and
    /// atomic, so a failure other than `Leftover` leaves only the tunnel.
    async fn connect(
        &self,
        plan: &Plan<'_>,
        tunnel: &str,
        replaced: &[Record],
    ) -> Result<Site, CloudflareError> {
        let account = &plan.zone.account.id;
        let zone = &plan.zone.id;
        let path = format!("/accounts/{account}/cfd_tunnel/{tunnel}");
        self.ask(
            Method::PUT,
            &format!("{path}/configurations"),
            Some(json!({"config": {"ingress": [
                {"hostname": plan.host, "service": plan.origin},
                {"service": "http_status:404"},
            ]}})),
        )
        .await?;
        let token = read(
            self.ask(Method::GET, &format!("{path}/token"), None)
                .await?
                .result,
        )?;
        let record = self.point(plan, tunnel, replaced).await?;

        Ok(Site {
            host: plan.host.to_owned(),
            account: account.clone(),
            zone: zone.clone(),
            tunnel: tunnel.to_owned(),
            record,
            token,
            origin: plan.origin.to_owned(),
        })
    }

    /// Points the name at `tunnel` in place of `replaced`, and gives the new
    /// record's id. The answer can get lost after the change was made, so a
    /// failure looks at what the name has now.
    async fn point(
        &self,
        plan: &Plan<'_>,
        tunnel: &str,
        replaced: &[Record],
    ) -> Result<String, CloudflareError> {
        let target = format!("{tunnel}.cfargotunnel.com");
        let posts = json!([{
            "type": "CNAME", "name": plan.host, "ttl": 1, "proxied": true,
            "content": target, "comment": "Made by Thingy",
        }]);
        let deletes = replaced.iter().map(|record| record.id.as_str());
        let made = self
            .batch(&plan.zone.id, deletes, posts)
            .await
            .and_then(read::<Batch>)
            .and_then(|batch| {
                let made = batch.posts.into_iter().next();
                made.ok_or(CloudflareError::Unreadable)
            });
        let cause = match made {
            Ok(made) => return Ok(made.id),
            Err(cause) => cause,
        };

        match self.in_the_way(plan).await {
            Ok(now) => {
                let ours = now.into_iter().find(|record| record.content == target);
                ours.map(|record| record.id).ok_or(cause)
            }
            Err(_) => {
                let had: Vec<_> = replaced.iter().map(Record::to_string).collect();
                let had = match had.is_empty() {
                    true => String::new(),
                    false => format!(", which had {}", had.join(", ")),
                };
                Err(CloudflareError::Leftover {
                    cause: Box::new(cause),
                    left: format!(
                        "the tunnel {tunnel} and maybe a DNS record at {}{had}",
                        plan.host
                    ),
                })
            }
        }
    }

    /// Takes `site` off Cloudflare and puts back the records it `replaced`.
    /// What is gone already counts as removed, and a record that now points
    /// elsewhere is not Thingy's any more, so it stays.
    pub(crate) async fn remove(
        &self,
        site: &Site,
        replaced: &[Record],
    ) -> Result<(), CloudflareError> {
        let path = format!("/zones/{}/dns_records/{}", site.zone, site.record);
        let ours = match gone(self.ask(Method::GET, &path, None).await)? {
            Some(answer) => {
                let record: Record = read(answer.result)?;
                record.content == format!("{}.cfargotunnel.com", site.tunnel)
            }
            None => false,
        };

        if ours {
            self.batch(
                &site.zone,
                [site.record.as_str()].into_iter(),
                json!(replaced),
            )
            .await?;
        }

        self.delete_tunnel(&site.account, &site.tunnel).await
    }

    async fn in_the_way(&self, plan: &Plan<'_>) -> Result<Vec<Record>, CloudflareError> {
        let path = format!(
            "/zones/{}/dns_records?per_page=100&name={}",
            plan.zone.id, plan.host
        );
        let records: Vec<Value> = read(self.ask(Method::GET, &path, None).await?.result)?;
        records
            .into_iter()
            .filter(|record| {
                record["type"]
                    .as_str()
                    .is_some_and(|kind| IN_THE_WAY.contains(&kind))
            })
            .map(read)
            .collect()
    }

    /// Deletes and makes records of `zone` in one change.
    async fn batch(
        &self,
        zone: &str,
        deletes: impl Iterator<Item = &str>,
        posts: Value,
    ) -> Result<Value, CloudflareError> {
        let deletes: Vec<_> = deletes.map(|id| json!({"id": id})).collect();
        let answer = self
            .ask(
                Method::POST,
                &format!("/zones/{zone}/dns_records/batch"),
                Some(json!({"deletes": deletes, "posts": posts})),
            )
            .await?;
        Ok(answer.result)
    }

    async fn delete_tunnel(&self, account: &str, tunnel: &str) -> Result<(), CloudflareError> {
        // Cascade: connections of a process that just stopped may linger.
        let path = format!("/accounts/{account}/cfd_tunnel/{tunnel}?cascade=true");
        gone(self.ask(Method::DELETE, &path, None).await).map(drop)
    }

    async fn ask(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> Result<Envelope, CloudflareError> {
        let q = json!({"method": method.as_str(), "path": path, "body": body});
        let call = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": {"name": "execute", "arguments": {
                // JSON is a JavaScript value as it is, so nothing in it runs.
                "code": format!("async () => {{ const q = {q};\n{SCRIPT} }}"),
                "truncate": false,
            }},
        });
        let response = self
            .http
            .post(&self.mcp)
            .bearer_auth(self.token.expose_secret())
            .header(header::ACCEPT, "application/json, text/event-stream")
            .json(&call)
            .send()
            .await
            .map_err(CloudflareError::Unreachable)?;

        if !response.status().is_success() {
            return Err(match response.status() {
                StatusCode::UNAUTHORIZED => CloudflareError::SignedOut,
                StatusCode::FORBIDDEN => CloudflareError::Access,
                status => CloudflareError::Refused(status.to_string()),
            });
        }

        let called: Called = response
            .json()
            .await
            .map_err(|_| CloudflareError::Unreadable)?;
        let result = called.result.ok_or(CloudflareError::Unreadable)?;
        let text = result.content.into_iter().next().unwrap_or_default().text;

        if result.is_error {
            return Err(CloudflareError::Refused(
                text.chars().take(REASON_CHARS).collect(),
            ));
        }

        let Answer { status, body } =
            serde_json::from_str(&text).map_err(|_| CloudflareError::Unreadable)?;
        let status = StatusCode::from_u16(status).map_err(|_| CloudflareError::Unreadable)?;

        if status == StatusCode::NOT_FOUND {
            return Err(CloudflareError::NotFound);
        }

        // The owner picks the access on Cloudflare's page, and can leave some out.
        if status == StatusCode::FORBIDDEN {
            return Err(CloudflareError::Access);
        }

        let answer: Option<Envelope> = serde_json::from_value(body).ok();

        match answer {
            Some(answer) if status.is_success() => Ok(answer),
            Some(Envelope { errors, .. }) if !errors.is_empty() => Err(CloudflareError::Refused(
                errors[0].message.chars().take(REASON_CHARS).collect(),
            )),
            _ if status.is_success() => Err(CloudflareError::Unreadable),
            _ => Err(CloudflareError::Refused(status.to_string())),
        }
    }
}

/// `None` for something Cloudflare no longer has.
fn gone(answer: Result<Envelope, CloudflareError>) -> Result<Option<Envelope>, CloudflareError> {
    match answer {
        Ok(answer) => Ok(Some(answer)),
        Err(CloudflareError::NotFound) => Ok(None),
        Err(error) => Err(error),
    }
}

/// The tunnel's name in the owner's dashboard. Cloudflare refuses a second one
/// of the same name, so each has an ending of its own: one that was left
/// behind does not stop the next.
fn tunnel_name(host: &str) -> String {
    let ending = Uuid::new_v4().simple().to_string();
    format!("Thingy at {host} ({})", &ending[..6])
}
