use iroh::{EndpointId, SecretKey};
use std::{
    fs,
    path::Path,
    sync::{Arc, Mutex},
};
use tauri::{Manager, State};
use thingy_proto::{
    Chat, GetSession, HistoryEntry, InviteDevice, ListChats, Platform, RunEvent, Session,
    client::Client,
    link::{SignIn, pairing_uri, read_sign_in},
};
use uuid::Uuid;

const PLATFORM: Platform = if cfg!(target_os = "ios") {
    Platform::Ios {}
} else {
    Platform::Android {}
};

struct Phone {
    key: SecretKey,
    client: Mutex<Option<Arc<Client>>>,
}

impl Phone {
    fn connect(&self, id: EndpointId) -> anyhow::Result<Arc<Client>> {
        Ok(Arc::new(
            Client::new(&format!("iroh:{id}"), self.key.clone())?
                .with_app(PLATFORM, env!("CARGO_PKG_VERSION")),
        ))
    }
    fn current(&self) -> anyhow::Result<Arc<Client>> {
        self.client
            .lock()
            .map_err(|_| anyhow::anyhow!("Connection unavailable"))?
            .clone()
            .ok_or_else(|| anyhow::anyhow!("Connect your phone first"))
    }
    fn load(dir: &Path) -> anyhow::Result<Self> {
        fs::create_dir_all(dir)?;
        let path = dir.join("identity");
        let key = if path.try_exists()? {
            let bytes: [u8; 32] = fs::read(path)?
                .try_into()
                .map_err(|_| anyhow::anyhow!("Invalid device key"))?;
            SecretKey::from_bytes(&bytes)
        } else {
            use std::io::Write;
            let key = SecretKey::generate();
            let mut options = fs::OpenOptions::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            options
                .create_new(true)
                .write(true)
                .open(path)?
                .write_all(&key.to_bytes())?;
            key
        };
        let mut phone = Self {
            key,
            client: Mutex::new(None),
        };
        let address = dir.join("assistant");
        if address.try_exists()? {
            phone.client = Mutex::new(Some(phone.connect(fs::read_to_string(address)?.parse()?)?));
        }
        Ok(phone)
    }
}

#[tauri::command]
fn scan_assistant(value: String) -> Result<SignIn, &'static str> {
    read_sign_in(&value)
}

#[tauri::command]
async fn invite(phone: State<'_, Phone>) -> tauri::Result<(String, String, u64)> {
    let client = phone.current()?;
    let server = client.server_id().await?;
    let invite = client
        .call(&InviteDevice {
            name: "Phone".into(),
        })
        .await?;
    let remaining = invite
        .expires_at
        .duration_since(std::time::SystemTime::now())
        .unwrap_or_default();
    Ok((
        pairing_uri(server, &invite.code),
        invite.code,
        remaining.as_secs(),
    ))
}

#[tauri::command]
async fn connect(
    app: tauri::AppHandle,
    phone: State<'_, Phone>,
    address: String,
    code: String,
) -> tauri::Result<()> {
    let id = address
        .trim()
        .trim_start_matches("iroh:")
        .parse::<EndpointId>()
        .map_err(anyhow::Error::from)?;
    let client = phone.connect(id)?;
    if !code.trim().is_empty() {
        client.join_as_guest(&code).await?;
    } else {
        client.call(&ListChats {}).await?;
    }
    fs::write(app.path().app_data_dir()?.join("assistant"), id.to_string())?;
    *phone
        .client
        .lock()
        .map_err(|_| anyhow::anyhow!("Connection unavailable"))? = Some(phone.connect(id)?);
    Ok(())
}

#[tauri::command]
async fn chats(phone: State<'_, Phone>) -> tauri::Result<Option<Vec<Session>>> {
    let Ok(client) = phone.current() else {
        return Ok(None);
    };
    Ok(Some(client.call(&ListChats {}).await?))
}

#[tauri::command]
async fn history(phone: State<'_, Phone>, id: Uuid) -> tauri::Result<Vec<(bool, String)>> {
    Ok(phone
        .current()?
        .call(&GetSession { id: id.to_string() })
        .await?
        .into_iter()
        .map(|entry| match entry {
            HistoryEntry::User { content, .. } => (true, content),
            HistoryEntry::Assistant { content, .. } => (false, content),
            HistoryEntry::Scheduled { label, .. } => (false, label),
            HistoryEntry::Approval { .. } => (
                false,
                "Approval requested. Check desktop for details.".into(),
            ),
        })
        .collect())
}

#[tauri::command]
async fn send(
    phone: State<'_, Phone>,
    id: Uuid,
    message: String,
    delta: tauri::ipc::Channel<String>,
) -> tauri::Result<()> {
    let mut replies = phone
        .current()?
        .stream(&Chat {
            session_id: id,
            request_id: Uuid::new_v4(),
            message,
            images: vec![],
            model: None,
            thinking: None,
            platform: Some(PLATFORM),
            files: vec![],
            research: false,
            voice: None,
            spoken: false,
            screen: None,
            progress: false,
            thinking_pick: None,
            secrets: false,
            choices: false,
        })
        .await?;
    while let Some(event) = replies.next().await? {
        match event.event {
            RunEvent::DeviceQuery { .. } => {
                delta.send("Check desktop for a pending request.".into())?
            }
            RunEvent::TextDelta { delta: text } => delta.send(text)?,
            RunEvent::Error { message } => return Err(anyhow::anyhow!(message).into()),
            RunEvent::RunFinished { .. } => return Ok(()),
            _ => {}
        }
    }
    Err(anyhow::anyhow!("Reply interrupted. Reopen this chat to check its history.").into())
}

#[tauri::command]
fn new_id() -> Uuid {
    Uuid::new_v4()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // Tauri constructs its own HTTP client during iOS startup.
    let _ = rustls::crypto::ring::default_provider().install_default();

    let builder = tauri::Builder::default();
    #[cfg(mobile)]
    let builder = builder.plugin(tauri_plugin_barcode_scanner::init());
    builder
        .setup(|app| {
            app.manage(Phone::load(&app.path().app_data_dir()?)?);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            scan_assistant,
            invite,
            new_id,
            connect,
            chats,
            history,
            send
        ])
        .run(tauri::generate_context!())
        .expect("mobile app startup failed");
}
