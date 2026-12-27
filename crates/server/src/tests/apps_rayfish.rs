use super::*;
use iroh::SecretKey;
use ray_proto::{
    GlobalKey, NodeKey,
    ipc::{self, NetworkStatus, NodeStatus, PeerState},
};
use secrecy::ExposeSecret;
use serde_json::json;
use tempfile::TempDir;
use tokio::{net::UnixListener, sync::mpsc, time::sleep};
use tokio_util::sync::{CancellationToken, DropGuard};

const USER: &str = "0123456789abcdef";

fn network(name: &str, role: NetworkRole, members: usize) -> NetworkStatus {
    serde_json::from_value(json!({
        "name": name, "role": role, "my_ipv6": "200::1", "my_hostname": "thingy",
        "network_key": null, "member_count": members, "peers": [],
    }))
    .unwrap()
}

fn status(networks: Vec<NetworkStatus>, pending: &[&str], inactive: &[&str]) -> NodeStatus {
    let inactive: Vec<_> = inactive.iter().map(|name| json!({"name": name})).collect();
    serde_json::from_value(json!({
        "endpoint_id": SecretKey::from_bytes(&[1; 32]).public(), "mdns_enabled": false,
        "active": true, "networks": networks, "pending_networks": pending,
        "inactive_networks": inactive,
        "packets_rx": 0, "packets_tx": 0, "bytes_rx": 0, "bytes_tx": 0,
    }))
    .unwrap()
}

/// An install of the fake `ray` for one user, whose control socket the test answers.
pub(crate) struct FakeInstall {
    pub(crate) install: Install,
    asked: mpsc::UnboundedReceiver<IpcMessage>,
    pub(crate) dir: PathBuf,
    _root: TempDir,
}

/// A Rayfish running the fake `ray`.
struct Fake {
    rayfish: Arc<Rayfish>,
    asked: mpsc::UnboundedReceiver<IpcMessage>,
    dir: PathBuf,
    stopped: CancellationToken,
    _stop: DropGuard,
    _root: TempDir,
}

pub(crate) fn fake_install(
    user: &str,
    answer: impl Fn(&IpcMessage) -> IpcMessage + Send + 'static,
) -> FakeInstall {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join(user);
    fs::create_dir_all(dir.join("run")).unwrap();
    let listener = UnixListener::bind(dir.join("run/rayfish.sock")).unwrap();
    let (tell, asked) = mpsc::unbounded_channel();

    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let mut framed = ipc::framed(stream);
            let Ok(message) = ipc::recv(&mut framed).await else {
                continue;
            };
            let reply = match &message {
                IpcMessage::ConfigSet { .. } => IpcMessage::Ok {
                    message: String::new(),
                },
                other => answer(other),
            };
            let _ = tell.send(message);
            let _ = ipc::send(&mut framed, reply).await;
        }
    });

    let install = Install {
        binary: Path::new(env!("CARGO_MANIFEST_DIR")).join("src/tests/fake-ray.sh"),
        root: root.path().to_owned(),
        run_as: None,
    };

    FakeInstall {
        install,
        asked,
        dir,
        _root: root,
    }
}

fn start(answer: impl Fn(&IpcMessage) -> IpcMessage + Send + 'static) -> Fake {
    let FakeInstall {
        install,
        asked,
        dir,
        _root,
    } = fake_install(USER, answer);
    let rayfish = Rayfish::new(Some(install), USER);
    let stopped = CancellationToken::new();
    tokio::spawn(rayfish.clone().run(stopped.clone()));

    Fake {
        rayfish,
        asked,
        dir,
        stopped: stopped.clone(),
        _stop: stopped.drop_guard(),
        _root,
    }
}

impl Fake {
    /// The next request that is not the setup of a new process.
    async fn asked(&mut self) -> IpcMessage {
        loop {
            match self.asked.recv().await.unwrap() {
                IpcMessage::ConfigSet { .. } => {}
                other => return other,
            }
        }
    }

    fn pid(&self) -> u32 {
        let pid = fs::read_to_string(self.dir.join("pid")).unwrap();
        pid.trim().parse().unwrap()
    }

    fn kill(&self) {
        let pid = self.pid().to_string();
        let killed = std::process::Command::new("kill")
            .args(["-9", &pid])
            .status();
        assert!(killed.unwrap().success());
    }
}

pub(crate) fn joined() -> impl Fn(&IpcMessage) -> IpcMessage + Send + 'static {
    |_| {
        IpcMessage::StatusResponse(status(
            vec![network("home", NetworkRole::Coordinator, 3)],
            &[],
            &[],
        ))
    }
}

async fn proxy(rayfish: &Rayfish) -> String {
    let running = rayfish.proxy().await.ok().unwrap();
    running.url().expose_secret().to_owned()
}

/// An invite for a made-up network, in the form Rayfish codes have.
fn code() -> String {
    let key = |n: u8| SecretKey::from_bytes(&[n; 32]).public();
    let mut payload = key(2).as_bytes().to_vec();
    payload.extend(key(3).as_bytes());
    payload.extend([7; 16]);
    bs58::encode(payload).into_string()
}

#[tokio::test]
async fn the_proxy_url_has_the_port_and_password() {
    let fake = start(joined());
    assert_eq!(
        proxy(&fake.rayfish).await,
        "socks5h://ray:pass1@127.0.0.1:40001"
    );

    let args = fs::read_to_string(fake.dir.join("args")).unwrap();
    assert_eq!(args.trim(), "rootless --socks5 127.0.0.1:0");
}

#[tokio::test]
async fn a_restart_gives_the_new_port() {
    let fake = start(joined());
    assert!(proxy(&fake.rayfish).await.ends_with(":40001"));

    fake.kill();
    sleep(Duration::from_millis(200)).await;

    assert_eq!(
        proxy(&fake.rayfish).await,
        "socks5h://ray:pass2@127.0.0.1:40002"
    );
}

#[tokio::test]
async fn a_process_that_does_not_come_back_is_starting() {
    let fake = start(joined());
    proxy(&fake.rayfish).await;
    fs::write(fake.dir.join("broken"), "").unwrap();
    fake.kill();
    sleep(Duration::from_millis(200)).await;

    assert_eq!(
        fake.rayfish.proxy().await.err().unwrap(),
        RayfishError::Starting
    );
}

#[tokio::test]
async fn each_start_turns_mdns_off() {
    let mut fake = start(joined());
    let mdns_off = |message: IpcMessage| match message {
        IpcMessage::ConfigSet { key, value, .. } => {
            key == NodeKey::Global(GlobalKey::Mdns) && value == "off"
        }
        _ => false,
    };
    assert!(mdns_off(fake.asked.recv().await.unwrap()));

    proxy(&fake.rayfish).await;
    fake.kill();
    fake.asked().await;
    assert!(mdns_off(fake.asked.recv().await.unwrap()));
}

#[tokio::test]
async fn a_code_with_spaces_joins() {
    let mut fake = start(|_| IpcMessage::Joined {
        name: "home".to_owned(),
        my_ipv6: "200::1".parse().unwrap(),
    });
    let pasted = SecretText::new(format!("  {}\n", code()));
    fake.rayfish.join(&pasted).await.unwrap();

    let IpcMessage::Join {
        network_key,
        hostname,
        invite,
        coordinator,
        auto_accept_firewall,
        auto_accept_files,
        ..
    } = fake.asked().await
    else {
        panic!("not a join");
    };
    let key = |n: u8| SecretKey::from_bytes(&[n; 32]).public();
    assert_eq!(network_key, key(2).to_string());
    assert_eq!(coordinator, Some(key(3)));
    assert_eq!(invite, Some(vec![7; 16]));
    assert_eq!(hostname.as_deref(), Some("thingy"));
    assert!(!auto_accept_firewall && !auto_accept_files);
}

#[tokio::test]
async fn a_join_that_waits_is_not_an_error() {
    let key = SecretKey::from_bytes(&[2; 32]).public().to_string();
    let waiting = key.clone();
    let fake = start(move |message| match message {
        IpcMessage::Join { .. } => IpcMessage::Ok {
            message: "join request sent".to_owned(),
        },
        _ => IpcMessage::StatusResponse(status(Vec::new(), &[&waiting], &[])),
    });
    fake.rayfish.join(&SecretText::new(&*key)).await.unwrap();

    let state = fake.rayfish.state().await;
    assert_eq!(state.networks.len(), 1);
    assert_eq!(state.networks[0].name, key);
    assert_eq!(
        state.networks[0].state,
        RayfishNetworkState::WaitingForApproval
    );
}

#[tokio::test]
async fn text_that_is_no_code_is_refused_without_repeating_it() {
    let fake = start(|_| panic!("nothing may be sent"));
    let error = fake.rayfish.join(&SecretText::new("hunter2")).await;
    let said = error.unwrap_err().to_string();
    assert_eq!(said, "That is not an invite code or a network key.");
}

#[tokio::test]
async fn a_refusal_keeps_its_reason() {
    let fake = start(|_| IpcMessage::Error {
        message: "network 'home' already exists".to_owned(),
    });
    assert_eq!(
        fake.rayfish.create("home").await.unwrap_err(),
        RayfishError::Refused("network 'home' already exists".to_owned())
    );
}

#[tokio::test]
async fn creating_makes_a_closed_network() {
    let mut fake = start(|_| IpcMessage::Created {
        name: "home".to_owned(),
        network_key: SecretKey::from_bytes(&[2; 32]).public(),
        my_ipv6: "200::1".parse().unwrap(),
    });
    fake.rayfish.create("home").await.unwrap();

    let IpcMessage::Create {
        mode,
        name,
        hostname,
        ..
    } = fake.asked().await
    else {
        panic!("not a create");
    };
    assert_eq!(mode, GroupMode::Restricted);
    assert_eq!(name.as_deref(), Some("home"));
    assert_eq!(hostname.as_deref(), Some("thingy"));
}

#[tokio::test]
async fn an_invite_works_once_for_a_week() {
    let mut fake = start(|_| IpcMessage::InviteCreated {
        code: "the-code".to_owned(),
        id: "1".to_owned(),
        expires_secs: 604_800,
    });
    let invite = fake.rayfish.invite("home").await.unwrap();
    assert_eq!(invite.code.expose(), "the-code");
    assert_eq!(invite.expires_secs, 604_800);

    assert!(matches!(
        fake.asked().await,
        IpcMessage::InviteCreate { network, expires_secs: 604_800, reusable: false, .. }
            if network == "home"
    ));
}

#[tokio::test]
async fn the_state_lists_every_kind_of_network() {
    let fake = start(|_| {
        IpcMessage::StatusResponse(status(
            vec![
                network("home", NetworkRole::Coordinator, 3),
                network("work", NetworkRole::Member, 2),
                network("friend", NetworkRole::Direct, 2),
            ],
            &[],
            &["old"],
        ))
    });
    let state = fake.rayfish.state().await;
    assert_eq!(state.unavailable, None);

    let seen: Vec<_> = state
        .networks
        .iter()
        .map(|n| (n.name.as_str(), n.state, n.machines, n.can_invite))
        .collect();
    assert_eq!(
        seen,
        [
            ("home", RayfishNetworkState::Connected, 2, true),
            ("work", RayfishNetworkState::Connected, 1, false),
            ("old", RayfishNetworkState::Connecting, 0, false),
        ]
    );
    assert_eq!(
        state.networks[0].address.as_deref(),
        Some("thingy.home.ray")
    );
}

#[tokio::test]
async fn a_network_lists_its_machines_by_name() {
    let peer = |key: u8, hostname: Option<&str>, state: PeerState| {
        json!({
            "endpoint_id": SecretKey::from_bytes(&[key; 32]).public(), "ipv6": "200::2",
            "hostname": hostname, "user_identity": null, "connection": null, "state": state,
        })
    };
    let peers = json!([
        peer(3, Some("nas"), PeerState::Idle),
        peer(4, None, PeerState::Offline),
        peer(5, Some("laptop"), PeerState::Active),
    ]);
    let fake = start(move |_| {
        let mut home = network("home", NetworkRole::Member, 4);
        home.peers = serde_json::from_value(peers.clone()).unwrap();
        IpcMessage::StatusResponse(status(vec![home], &[], &[]))
    });

    let state = fake.rayfish.state().await;
    let key = SecretKey::from_bytes(&[4; 32]).public().to_string();
    let machine = |name: &str, address: &str, state| RayfishMachine {
        name: name.to_owned(),
        address: address.to_owned(),
        state,
    };
    assert_eq!(
        state.networks[0].peers,
        [
            machine("laptop", "laptop.home.ray", RayfishMachineState::Connected),
            machine("nas", "nas.home.ray", RayfishMachineState::Idle),
            machine(&key[..10], "200::2", RayfishMachineState::Offline),
        ]
    );
}

#[tokio::test]
async fn no_network_has_no_proxy() {
    let fake = start(|_| IpcMessage::StatusResponse(status(Vec::new(), &["key"], &[])));
    assert_eq!(
        fake.rayfish.proxy().await.err().unwrap(),
        RayfishError::NoNetwork
    );
}

#[tokio::test]
async fn an_odd_user_id_is_refused() {
    let root = tempfile::tempdir().unwrap();
    let inside = root.path().join("rayfish");
    let install = Install {
        binary: "/bin/true".into(),
        root: inside.clone(),
        run_as: None,
    };
    let rayfish = Rayfish::new(Some(install), "../x");
    rayfish.clone().run(CancellationToken::new()).await;

    assert_eq!(
        rayfish.proxy().await.err().unwrap(),
        RayfishError::Unavailable
    );
    assert!(!root.path().join("x").exists());
}

#[tokio::test]
async fn a_server_without_rayfish_says_so_in_the_state() {
    let state = Rayfish::new(None, USER).state().await;
    assert!(
        state
            .unavailable
            .unwrap()
            .contains("not part of this server")
    );
    assert!(state.networks.is_empty());
}

#[tokio::test]
async fn debug_shows_no_password() {
    let fake = start(joined());
    proxy(&fake.rayfish).await;
    assert!(!format!("{:?}", fake.rayfish).contains("pass1"));
}

#[tokio::test]
async fn stopping_ends_the_process() {
    let fake = start(joined());
    proxy(&fake.rayfish).await;
    let process = PathBuf::from(format!("/proc/{}", fake.pid()));
    assert!(process.exists());

    fake.stopped.cancel();
    fake.rayfish.ended().await;
    assert!(!process.exists());
}

#[test]
fn ids_come_from_the_line_of_the_user() {
    let passwd = "root:x:0:0::/root:/bin/sh\nrayfish2:x:7:8::/:/x\nrayfish:x:47200:47201::/:/x\n";
    assert_eq!(ids_of(passwd, "rayfish"), Some((47200, 47201)));
    assert_eq!(ids_of(passwd, "ray"), None);
}

/// A SOCKS5 proxy that asks for a password, sends every connection to `upstream`, and tells
/// where each one asked to go.
pub(crate) async fn socks(upstream: String) -> (u16, mpsc::UnboundedReceiver<String>) {
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt, copy_bidirectional},
        net::{TcpListener, TcpStream},
    };
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let (tell, asked) = mpsc::unbounded_channel();

    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let (tell, upstream) = (tell.clone(), upstream.clone());
            tokio::spawn(async move {
                stream.read_u8().await?;
                let methods = stream.read_u8().await?;
                stream.read_exact(&mut vec![0; methods.into()]).await?;
                stream.write_all(&[5, 2]).await?;

                stream.read_u8().await?;
                for _ in 0..2 {
                    let len = stream.read_u8().await?;
                    stream.read_exact(&mut vec![0; len.into()]).await?;
                }
                stream.write_all(&[1, 0]).await?;

                let mut head = [0; 4];
                stream.read_exact(&mut head).await?;
                assert_eq!(head[3], 3, "the name must reach the proxy unresolved");
                let len = stream.read_u8().await?;
                let mut host = vec![0; len.into()];
                stream.read_exact(&mut host).await?;
                let port = stream.read_u16().await?;
                let _ = tell.send(format!("{}:{port}", String::from_utf8_lossy(&host)));

                let mut to = TcpStream::connect(upstream).await?;
                stream.write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
                copy_bidirectional(&mut stream, &mut to).await?;
                Ok::<_, std::io::Error>(())
            });
        }
    });
    (port, asked)
}

#[tokio::test]
async fn a_machine_that_does_not_answer_gets_the_rule_that_lets_thingy_in() {
    let fake = start(joined());
    let said = fake.rayfish.no_answer("http://nas.home.ray:8000/mcp").await;
    assert!(
        said.contains("nas.home.ray did not answer over Rayfish"),
        "{said}"
    );
    assert!(
        said.contains("ray firewall add in allow --proto tcp --port 8000 --peer thingy"),
        "{said}"
    );

    // Without a port the scheme says it, and an address has no network to read a name from.
    let said = fake.rayfish.no_answer("https://[27f::1]/mcp").await;
    assert!(said.contains("--port 443 --peer thingy"), "{said}");
}

#[tokio::test]
async fn the_rule_names_thingy_as_that_network_knows_it() {
    let fake = start(|_| {
        let mut home = network("home", NetworkRole::Member, 3);
        home.my_hostname = Some("thingy-1".to_owned());
        IpcMessage::StatusResponse(status(vec![home], &[], &[]))
    });
    let said = fake.rayfish.no_answer("http://nas.home.ray:8000/mcp").await;
    assert!(said.contains("--peer thingy-1"), "{said}");
}

#[tokio::test]
async fn a_rayfish_that_does_not_start_says_so_in_the_state_soon() {
    let fake = start(joined());
    proxy(&fake.rayfish).await;
    fs::write(fake.dir.join("broken"), "").unwrap();
    fake.kill();
    sleep(Duration::from_millis(200)).await;

    let state = tokio::time::timeout(Duration::from_secs(4), fake.rayfish.state()).await;
    let state = state.expect("the page must not wait long");
    assert_eq!(state.unavailable, Some(RayfishError::Starting.to_string()));
}
