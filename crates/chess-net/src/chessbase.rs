//! ChessBase's cloud databases (NET-15): logging in, listing the account's
//! databases and their games, loading games ([`game`]), local copies kept
//! up to date ([`sync`]), and sending games ([`write`], [`send`]). The
//! protocol is ChessBase's own and undocumented; `docs/chessbase-cloud.md`
//! has what is known of it.
//!
//! **[`Request`] lists every message that can be sent.** Two change
//! something in ChessBase: a new database, and a game saved. Only [`send`]
//! saves games. None deletes anything.
//!
//! The name and password are sent once, over HTTPS, for a token; the
//! WebSocket takes the token from then on.

pub mod game;
pub mod send;
pub mod sync;
pub mod write;

use std::cell::Cell;
use std::collections::VecDeque;
use std::io::{ErrorKind, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};
use tungstenite::client::IntoClientRequest;
use tungstenite::protocol::WebSocketConfig;
use tungstenite::{Message, WebSocket};

use crate::http::io_reason;
use crate::{Client, NetError, Token};

const LOGIN_URL: &str = "https://users.chessbase.com";
const SOCKET_URL: &str = "wss://cloudserver.chessbase.com:6008";
const APP: &str = concat!("chess-database-app/", env!("CARGO_PKG_VERSION"));

/// The longest wait for an answer, and how often a wait looks for a Cancel.
const ANSWER: Duration = Duration::from_secs(30);
const POLL: Duration = Duration::from_millis(200);
/// Headers asked for in one message (the web app sends about 40).
const HEADERS_AT_ONCE: u32 = 40;
/// Games asked for before the first one's answer is in.
const LOADS_AT_ONCE: usize = 4;
const MAX_MESSAGE: usize = 64 << 20;

// Message types.
const ALIVE_ASKED: i16 = 7001;
const LOGON: i16 = 7002;
const LOGOFF: i16 = 7003;
const LOGGED_ON: i16 = 7004;
const SESSION: i16 = 7013;
const ALIVE: i16 = 7015;
const CLOUD: i16 = 7400;
/// Logons turned down, and sessions the server ends.
const REFUSALS: [i16; 7] = [7005, 7009, 7010, 7011, 7012, 7014, 7350];
// What a `CLOUD` message is.
const DATABASES: i16 = 1601;
const HEADERS: i16 = 1603;
const GAME: i16 = 1605;
const SAVED: i16 = 1613;
const CREATED: i16 = 1617;
/// Rights in the list of databases: may save, owns it.
const MAY_WRITE: i32 = 0x8_0000 | 0x20_0000;

/// Every message this client can send.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Request {
    Logon,
    Logoff,
    Alive,
    ListDatabases,
    Headers,
    LoadGame,
    /// That a bunch of headers arrived.
    GotHeaders,
    /// Makes a new database.
    CreateDatabase,
    /// Saves a game, new or over the one with its number.
    SaveGame,
}

impl Request {
    fn code(self) -> (i16, i16) {
        match self {
            Request::Logon => (LOGON, 0),
            Request::Logoff => (LOGOFF, 0),
            Request::Alive => (ALIVE, 0),
            Request::ListDatabases => (CLOUD, 1600),
            Request::Headers => (CLOUD, 1602),
            Request::LoadGame => (CLOUD, 1604),
            Request::GotHeaders => (CLOUD, 1615),
            Request::CreateDatabase => (CLOUD, 1616),
            Request::SaveGame => (CLOUD, 1606),
        }
    }
}

/// Where ChessBase is (tests: a stand-in).
#[derive(Clone)]
pub struct ChessBase {
    client: Client,
    login_url: String,
    socket_url: String,
    patience: Duration,
}

impl Default for ChessBase {
    fn default() -> ChessBase {
        ChessBase::with_servers(LOGIN_URL, SOCKET_URL)
    }
}

/// A login: who, as ChessBase writes it, and the token that stands for the
/// password.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloudLogin {
    pub user: String,
    pub token: Token,
}

/// A cloud database the account can see.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloudDb {
    pub id: u64,
    pub name: String,
    pub owner: String,
    pub games: u32,
    /// Whether the account may save games in it.
    pub may_write: bool,
}

/// A game in a cloud database's list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloudHeader {
    /// Its number in the database, from 1. A reorganised database numbers
    /// its games again.
    pub number: u32,
    /// When it last changed, as ChessBase writes it: only good to compare.
    pub stamp: u64,
    pub deleted: bool,
    /// A digest of the rest of its entry: names, event, flags.
    pub entry: String,
}

fn changed(what: impl Into<String>) -> NetError {
    NetError::ChessBaseChanged(what.into())
}

fn unreachable(e: &std::io::Error) -> NetError {
    NetError::ChessBaseUnreachable(match e.kind() {
        ErrorKind::WouldBlock | ErrorKind::TimedOut => "no answer in time".to_owned(),
        _ => io_reason(e),
    })
}

fn base64(bytes: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let n = (u32::from(c[0]) << 16)
            | (u32::from(*c.get(1).unwrap_or(&0)) << 8)
            | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4 {
            let sextet = (n >> (18 - 6 * i)) as usize & 63;
            out.push(if i <= c.len() { ABC[sextet] as char } else { '=' });
        }
    }
    out
}

/// A login field as the web app writes it: the characters HTML would
/// escape as numbers, then base64.
fn field(text: &str) -> String {
    let mut escaped = String::new();
    for c in text.chars() {
        if c.is_ascii() && !matches!(c, '<' | '>' | '&') {
            escaped.push(c);
        } else {
            escaped.push_str(&format!("&#{};", u32::from(c)));
        }
    }
    base64(escaped.as_bytes())
}

/// The login's `key`: the command and the name (as [`field`] writes it)
/// shuffled together, which the server checks.
fn login_key(command: &str, name: &str) -> String {
    let (command, name) = (command.as_bytes(), name.as_bytes());
    let mut key = [command, name].concat();
    let (mut a, mut b) = (0, 0);
    for (i, c) in key.iter_mut().enumerate() {
        if i % 2 == 1 && a < command.len() {
            *c = command[a];
            a += 1;
        } else if b < name.len() {
            *c = name[name.len() - b - 1];
            b += 1;
        }
    }
    field(&String::from_utf8_lossy(&key))
}

trait Stream: Read + Write {}
impl<T: Read + Write> Stream for T {}

/// The connection, whose reads end at a Cancel or a time limit however
/// slowly the bytes come.
struct Watched<'a> {
    tcp: TcpStream,
    stop: &'a dyn Fn() -> bool,
    until: Rc<Cell<Instant>>,
}

impl Read for Watched<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        loop {
            if (self.stop)() {
                return Err(std::io::Error::other("cancelled"));
            }
            if Instant::now() > self.until.get() {
                return Err(ErrorKind::WouldBlock.into());
            }
            match self.tcp.read(buf) {
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
                done => return done,
            }
        }
    }
}

impl Write for Watched<'_> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.tcp.write(buf)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.tcp.flush()
    }
}

impl ChessBase {
    /// Other servers: an `http(s)://` one to log in at, a `ws(s)://` one for
    /// the databases.
    pub fn with_servers(login_url: &str, socket_url: &str) -> ChessBase {
        ChessBase {
            client: Client::new(),
            login_url: login_url.into(),
            socket_url: socket_url.into(),
            patience: ANSWER,
        }
    }

    /// Another longest wait for an answer than half a minute (tests).
    pub fn with_patience(self, patience: Duration) -> ChessBase {
        ChessBase { patience, ..self }
    }

    /// Logs in with the name and password of a ChessBase account, sent once.
    pub fn log_in(&self, name: &str, password: &str) -> Result<CloudLogin, NetError> {
        #[derive(serde::Deserialize)]
        struct Answer {
            #[serde(rename = "Token")]
            token: Option<String>,
            #[serde(rename = "userId")]
            user: Option<serde_json::Value>,
        }
        let name = name.trim();
        if name.is_empty() || password.is_empty() {
            return Err(NetError::ChessBaseLoginRefused);
        }
        let user = field(name);
        let key = login_key("chk", &user);
        let pass = field(password);
        let form = [("cmd", "chk"), ("user", &user), ("app", "cloud"), ("pass", &pass), ("key", &key)];
        let mut resp = self
            .client
            .agent
            .post(&self.login_url)
            .header("X-Requested-With", "XMLHttpRequest")
            .config()
            // The password goes to this address alone.
            .max_redirects(0)
            .timeout_global(Some(ANSWER))
            .build()
            .send_form(form)
            .map_err(|e| match e {
                ureq::Error::Io(e) => unreachable(&e),
                ureq::Error::Timeout(_) => NetError::ChessBaseUnreachable("no answer in time".into()),
                ureq::Error::HostNotFound => {
                    NetError::ChessBaseUnreachable("its address can't be found".into())
                }
                e => NetError::ChessBaseUnreachable(e.to_string()),
            })?;
        let status = resp.status().as_u16();
        if !(200..300).contains(&status) {
            return Err(match status {
                401 | 403 => NetError::ChessBaseLoginRefused,
                _ => NetError::ChessBaseUnreachable(format!("its login answered HTTP {status}")),
            });
        }
        let mut body = Vec::new();
        resp.body_mut()
            .with_config()
            .limit(1 << 20)
            .reader()
            .read_to_end(&mut body)
            .map_err(|e| unreachable(&e))?;
        let answer: Answer =
            serde_json::from_slice(&body).map_err(|_| changed("the login's answer isn't what it was"))?;
        // Refused, it answers 200 with no token.
        let token = answer.token.filter(|t| !t.is_empty()).ok_or(NetError::ChessBaseLoginRefused)?;
        let user = match answer.user {
            Some(serde_json::Value::String(s)) if !s.is_empty() => s,
            _ => name.to_owned(),
        };
        Ok(CloudLogin { user, token: Token::new(&percent_decoded(&token)) })
    }

    /// Connects as `login`; `stop` says when to give up.
    pub fn connect<'a>(
        &self,
        login: &CloudLogin,
        stop: &'a dyn Fn() -> bool,
    ) -> Result<Session<'a>, NetError> {
        self.connected(login, stop).map_err(|e| if stop() { NetError::Cancelled } else { e })
    }

    fn connected<'a>(&self, login: &CloudLogin, stop: &'a dyn Fn() -> bool) -> Result<Session<'a>, NetError> {
        let mut request =
            self.socket_url.as_str().into_client_request().map_err(|e| changed(e.to_string()))?;
        // Without an Origin the server never answers; any value does.
        request.headers_mut().insert("Origin", "http://localhost".parse().expect("a header value"));
        request.headers_mut().insert("User-Agent", APP.parse().expect("a header value"));
        let host = request.uri().host().unwrap_or_default().to_owned();
        let tls = request.uri().scheme_str() == Some("wss");
        let port = request.uri().port_u16().unwrap_or(if tls { 443 } else { 80 });
        let tcp = dial(&host, port, stop)?;
        tcp.set_read_timeout(Some(POLL)).map_err(|e| unreachable(&e))?;
        tcp.set_write_timeout(Some(ANSWER)).map_err(|e| unreachable(&e))?;
        let _ = tcp.set_nodelay(true);
        let until = Rc::new(Cell::new(Instant::now() + self.patience));
        let tcp = Watched { tcp, stop, until: until.clone() };
        let stream: Box<dyn Stream + 'a> = if tls { Box::new(encrypted(&host, tcp)?) } else { Box::new(tcp) };
        let config =
            WebSocketConfig::default().max_message_size(Some(MAX_MESSAGE)).max_frame_size(Some(MAX_MESSAGE));
        let (socket, _) =
            tungstenite::client::client_with_config(request, stream, Some(config)).map_err(|e| match e {
                tungstenite::HandshakeError::Failure(e) => socket_error(e),
                tungstenite::HandshakeError::Interrupted(_) => {
                    NetError::ChessBaseUnreachable("no answer in time".into())
                }
            })?;
        let user = login.user.clone();
        let mut session = Session {
            socket,
            me: 0,
            sent: 0,
            user,
            guid: random_id()?,
            stop,
            until,
            patience: self.patience,
        };
        session.log_on(login)?;
        Ok(session)
    }
}

/// What tells this client from the account's others.
fn random_id() -> Result<[u8; 16], NetError> {
    let mut id = [0u8; 16];
    getrandom::fill(&mut id).map_err(|e| NetError::Db(std::io::Error::other(e.to_string()).into()))?;
    Ok(id)
}

/// The token comes percent-encoded; a `+` in it is a `+`.
fn percent_decoded(text: &str) -> String {
    crate::http::decode(&text.replace('+', "%2B"))
}

fn dial(host: &str, port: u16, stop: &dyn Fn() -> bool) -> Result<TcpStream, NetError> {
    let addresses = (host, port)
        .to_socket_addrs()
        .map_err(|_| NetError::ChessBaseUnreachable("its address can't be found".into()))?;
    let mut last = NetError::ChessBaseUnreachable("its address can't be found".into());
    for a in addresses {
        if stop() {
            return Err(NetError::Cancelled);
        }
        match TcpStream::connect_timeout(&a, Duration::from_secs(10)) {
            Ok(s) => return Ok(s),
            Err(e) => last = unreachable(&e),
        }
    }
    Err(last)
}

fn encrypted<'a>(
    host: &str,
    tcp: Watched<'a>,
) -> Result<rustls::StreamOwned<rustls::ClientConnection, Watched<'a>>, NetError> {
    use rustls_platform_verifier::BuilderVerifierExt;
    let failed = |e: rustls::Error| NetError::ChessBaseUnreachable(format!("no secure connection: {e}"));
    let config =
        rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .with_safe_default_protocol_versions()
            .and_then(|b| b.with_platform_verifier())
            .map_err(failed)?
            .with_no_client_auth();
    let name = rustls::pki_types::ServerName::try_from(host.to_owned())
        .map_err(|e| NetError::ChessBaseUnreachable(e.to_string()))?;
    let connection = rustls::ClientConnection::new(Arc::new(config), name).map_err(failed)?;
    Ok(rustls::StreamOwned::new(connection, tcp))
}

fn socket_error(e: tungstenite::Error) -> NetError {
    use tungstenite::Error;
    match e {
        Error::Io(e) => unreachable(&e),
        Error::ConnectionClosed | Error::AlreadyClosed => {
            NetError::ChessBaseUnreachable("it closed the connection".into())
        }
        Error::Http(r) => NetError::ChessBaseUnreachable(format!("it answered HTTP {}", r.status().as_u16())),
        e => NetError::ChessBaseUnreachable(e.to_string()),
    }
}

/// Reads a message's fields, little-endian; running out is an error.
pub(crate) struct Bytes<'a> {
    left: &'a [u8],
}

impl<'a> Bytes<'a> {
    pub fn new(bytes: &'a [u8]) -> Bytes<'a> {
        Bytes { left: bytes }
    }

    pub fn left(&self) -> &'a [u8] {
        self.left
    }

    pub fn take(&mut self, n: usize) -> Result<&'a [u8], NetError> {
        let (head, rest) = self.left.split_at_checked(n).ok_or_else(|| changed("an answer ends early"))?;
        self.left = rest;
        Ok(head)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], NetError> {
        Ok(self.take(N)?.try_into().expect("took N bytes"))
    }

    pub fn u8(&mut self) -> Result<u8, NetError> {
        Ok(self.take(1)?[0])
    }

    pub fn u16(&mut self) -> Result<u16, NetError> {
        Ok(u16::from_le_bytes(self.array()?))
    }

    pub fn i32(&mut self) -> Result<i32, NetError> {
        Ok(i32::from_le_bytes(self.array()?))
    }

    pub fn u32(&mut self) -> Result<u32, NetError> {
        Ok(u32::from_le_bytes(self.array()?))
    }

    pub fn u64(&mut self) -> Result<u64, NetError> {
        Ok(u64::from_le_bytes(self.array()?))
    }

    /// A part with its length before it.
    pub fn sized(&mut self) -> Result<Bytes<'a>, NetError> {
        let n = self.u32()? as usize;
        Ok(Bytes::new(self.take(n)?))
    }

    fn string(&mut self) -> Result<String, NetError> {
        Ok(chess_core::pgn::decode_text(self.sized()?.left()))
    }

    /// A count of items at least `size` bytes each: one the rest can't hold
    /// isn't a count.
    fn count(&mut self, size: usize) -> Result<usize, NetError> {
        let n = self.u32()? as usize;
        if n.saturating_mul(size) > self.left.len() {
            return Err(changed("an answer's count is wrong"));
        }
        Ok(n)
    }
}

/// Builds a message's fields.
#[derive(Default)]
struct Out(Vec<u8>);

impl Out {
    fn i16(mut self, n: i16) -> Out {
        self.0.extend(n.to_le_bytes());
        self
    }
    fn i32(mut self, n: i32) -> Out {
        self.0.extend(n.to_le_bytes());
        self
    }
    fn u32(mut self, n: u32) -> Out {
        self.0.extend(n.to_le_bytes());
        self
    }
    fn u64(mut self, n: u64) -> Out {
        self.0.extend(n.to_le_bytes());
        self
    }
    fn raw(mut self, bytes: &[u8]) -> Out {
        self.0.extend(bytes);
        self
    }
    fn sized(self, bytes: &[u8]) -> Out {
        self.u32(bytes.len() as u32).raw(bytes)
    }
    fn string(self, s: &str) -> Out {
        self.u32(s.len() as u32).raw(s.as_bytes())
    }
}

/// A message received.
struct Answer {
    kind: i16,
    sub: i16,
    data: Vec<u8>,
}

/// A connection, logged on. Dropping it logs off.
pub struct Session<'a> {
    socket: WebSocket<Box<dyn Stream + 'a>>,
    /// Our id for the server.
    me: i32,
    /// Messages sent since the logon.
    sent: i32,
    user: String,
    guid: [u8; 16],
    stop: &'a dyn Fn() -> bool,
    /// When the connection's reads give up.
    until: Rc<Cell<Instant>>,
    patience: Duration,
}

impl Session<'_> {
    fn log_on(&mut self, login: &CloudLogin) -> Result<(), NetError> {
        // The web app's version numbers, which the server expects.
        let mut out = Out::default().i32(1);
        for n in [1108, 7, 0, 0, 93, 0] {
            out = out.i16(n);
        }
        let out = out
            .i32(0)
            .i16(0)
            .i16(0)
            .string(&login.user)
            .string("") // no password: the token stands for it
            .raw(&self.guid)
            .string("en")
            .string(std::env::consts::OS)
            .i32(1252)
            .string("")
            .string(login.token.secret())
            .string("")
            .string("")
            .i32(128 | 4096)
            .string(APP)
            .string("");
        self.send(Request::Logon, &out.0)?;
        let answer = self.receive(|a| a.kind == LOGGED_ON)?;
        let mut b = Bytes::new(&answer.data);
        b.i32()?;
        b.i32()?;
        self.me = b.i32()?;
        b.i32()?;
        b.string()?;
        b.u16()?;
        // A token it doesn't take can get a guest's session instead.
        if !b.string()?.eq_ignore_ascii_case(&login.user) {
            return Err(NetError::ChessBaseLoginExpired);
        }
        self.receive(|a| a.kind == SESSION)?;
        Ok(())
    }

    fn send(&mut self, request: Request, data: &[u8]) -> Result<(), NetError> {
        let (kind, sub) = request.code();
        let mut m = Vec::with_capacity(data.len() + 26);
        m.extend(kind.to_be_bytes());
        m.extend(0i32.to_be_bytes());
        m.extend(self.me.to_be_bytes());
        m.extend(sub.to_be_bytes());
        m.extend(1i32.to_be_bytes()); // to the server
        let logon = request == Request::Logon;
        if !logon {
            self.sent += 1;
            m.extend(self.sent.to_be_bytes());
        }
        m.extend((data.len() as u32).to_le_bytes());
        m.extend(data);
        if !logon {
            let sum: u64 = data.iter().enumerate().map(|(i, &b)| u64::from(b) + i as u64).sum();
            m.extend(((sum % 32767) as i16).to_be_bytes());
        }
        self.socket.send(Message::binary(m)).map_err(socket_error)
    }

    /// The next message `wanted` takes; others are passed over.
    fn receive(&mut self, wanted: impl Fn(&Answer) -> bool) -> Result<Answer, NetError> {
        let none = || NetError::ChessBaseUnreachable("no answer in time".into());
        self.wait_for(wanted)?.ok_or_else(none)
    }

    /// The same; `None` if it doesn't come in time.
    fn wait_for(&mut self, wanted: impl Fn(&Answer) -> bool) -> Result<Option<Answer>, NetError> {
        let until = Instant::now() + self.patience;
        self.until.set(until);
        loop {
            if (self.stop)() {
                return Err(NetError::Cancelled);
            }
            if Instant::now() > until {
                return Ok(None);
            }
            let m = match self.socket.read() {
                Ok(Message::Binary(m)) => m,
                Ok(Message::Close(_)) => {
                    return Err(NetError::ChessBaseUnreachable("it closed the connection".into()));
                }
                Ok(_) => continue,
                Err(tungstenite::Error::Io(e))
                    if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) =>
                {
                    continue;
                }
                Err(_) if (self.stop)() => return Err(NetError::Cancelled),
                Err(e) => return Err(socket_error(e)),
            };
            if m.len() < 16 {
                continue;
            }
            let kind = i16::from_be_bytes([m[0], m[1]]);
            let sub = i16::from_be_bytes([m[10], m[11]]);
            let data = match Bytes::new(&m[16..]).sized() {
                Ok(d) => d.left().to_vec(),
                Err(_) if m.len() == 16 => Vec::new(),
                Err(e) => return Err(e),
            };
            if kind == ALIVE_ASKED {
                self.send(Request::Alive, &[])?;
                continue;
            }
            if REFUSALS.contains(&kind) {
                return Err(if self.me == 0 {
                    NetError::ChessBaseLoginExpired
                } else {
                    NetError::ChessBaseUnreachable("it ended the session".into())
                });
            }
            let answer = Answer { kind, sub, data };
            if wanted(&answer) {
                return Ok(Some(answer));
            }
        }
    }

    /// Whose session it is.
    pub fn user(&self) -> &str {
        &self.user
    }

    /// The databases the account can see: its own and those shared with it.
    pub fn databases(&mut self) -> Result<Vec<CloudDb>, NetError> {
        let user = self.user.clone();
        self.send(Request::ListDatabases, &Out::default().string(&user).i32(1252).0)?;
        let answer = self.receive(|a| (a.kind, a.sub) == (CLOUD, DATABASES))?;
        let mut b = Bytes::new(&answer.data);
        let n = b.count(4)?;
        let mut list = Vec::with_capacity(n);
        for _ in 0..n {
            let mut d = b.sized()?;
            let name = d.string()?;
            d.string()?; // title
            let owner = d.string()?;
            let games = d.i32()?.max(0) as u32;
            d.u32()?;
            d.i32()?;
            let id = d.u64()?;
            d.u64()?;
            d.u32()?;
            let may_write = d.i32()? & MAY_WRITE != 0;
            list.push(CloudDb { id, name, owner, games, may_write });
        }
        Ok(list)
    }

    /// Makes a new, empty database in the account.
    pub fn create_database(&mut self, name: &str) -> Result<CloudDb, NetError> {
        let refused = |why: &str| NetError::ChessBaseRefused(why.to_owned());
        let name = name.trim();
        if name.is_empty() || name.len() > 100 {
            return Err(refused("the name must have 1 to 100 letters"));
        }
        let had = self.databases()?;
        if had.iter().any(|d| d.name.eq_ignore_ascii_case(name)) {
            return Err(refused("there is a cloud database with that name already"));
        }
        let guid = self.guid;
        self.send(Request::CreateDatabase, &Out::default().string(name).i32(1252).raw(&guid).0)?;
        let answer = self.receive(|a| (a.kind, a.sub) == (CLOUD, CREATED))?;
        match Bytes::new(&answer.data).i32()? {
            0 => {}
            -1 => return Err(refused("there is a cloud database with that name already")),
            -2 => return Err(refused("the account has no space left")),
            -3 => return Err(refused("the account has as many databases as it may")),
            n => return Err(refused(&format!("it says {n}"))),
        }
        // The list says which one it is, and that it's there.
        let new = |d: &CloudDb| d.name == name && !had.iter().any(|h| h.id == d.id);
        self.databases()?.into_iter().find(new).ok_or_else(|| changed("the new database isn't in the list"))
    }

    /// Saves a game ([`write::body`]) in database `id`: over game `number`,
    /// or as a new one, and waits for the answer: saves sent together are
    /// stored in any order. Whether the game is there, only a list shows.
    fn save(&mut self, id: u64, number: Option<u32>, body: &[u8]) -> Result<(), NetError> {
        let number = number.unwrap_or(0);
        let mut body = body.to_vec();
        // Its header has the number too.
        body[6..10].copy_from_slice(&number.to_le_bytes());
        let out = Out::default().u64(id).u32(number).raw(&self.guid).u64(0).raw(&body);
        self.send(Request::SaveGame, &out.0)?;
        self.receive(|a| (a.kind, a.sub) == (CLOUD, SAVED))?;
        Ok(())
    }

    /// The list entries of games 1 to `games` of database `id`, by number;
    /// a number without a game is left out.
    pub fn headers(
        &mut self,
        id: u64,
        games: u32,
        mut read: impl FnMut(u32),
    ) -> Result<Vec<CloudHeader>, NetError> {
        let mut all = Vec::new();
        let mut first = 1;
        while first <= games {
            let last = games.min(first + HEADERS_AT_ONCE - 1);
            let mut out = Out::default().u32(last - first + 1);
            for number in first..=last {
                out = out.u32(20).u64(id).u32(number).u64(0);
            }
            self.send(Request::Headers, &out.0)?;
            let mut missing: std::collections::BTreeSet<u32> = (first..=last).collect();
            // Every number must be answered: one that isn't would look
            // like a game deleted there.
            while !missing.is_empty() {
                let answer = self.receive(|a| (a.kind, a.sub) == (CLOUD, HEADERS))?;
                let mut b = Bytes::new(&answer.data);
                let (vector, bunch) = (b.u64()?, b.u64()?);
                b.sized()?;
                if bunch == 0 {
                    continue; // the end of an earlier answer
                }
                let n = b.count(4)?;
                for _ in 0..n {
                    let mut item = b.sized()?;
                    let of = item.u32()?;
                    let number = item.u32()?;
                    let found = item.u32()? == 0;
                    if u64::from(of) != id & 0xffff_ffff || !missing.remove(&number) || !found {
                        continue;
                    }
                    let entry = item.sized()?.left();
                    // An entry that can't be read isn't one marked as
                    // deleted: loading its game says what is wrong.
                    let deleted = game::is_deleted(entry).unwrap_or(false);
                    let entry = sync::hex(&Sha256::digest(game::numberless(entry, 0)));
                    all.push(CloudHeader { number, stamp: item.u64()?, deleted, entry });
                }
                let got = Out::default().u64(vector).u64(bunch).u32(n as u32);
                self.send(Request::GotHeaders, &got.0)?;
            }
            read(last);
            first = last + 1;
        }
        all.sort_unstable_by_key(|h| h.number);
        Ok(all)
    }

    /// Loads games of database `id` by number, handing each over as it
    /// comes, in the order asked for, until `each` says to end (`false`).
    /// One the server doesn't answer is handed over as `None`.
    pub fn load(
        &mut self,
        id: u64,
        numbers: &[u32],
        mut each: impl FnMut(u32, Option<Vec<u8>>) -> Result<bool, NetError>,
    ) -> Result<(), NetError> {
        let mut ask = numbers.iter();
        let mut waiting: VecDeque<(u32, Option<Vec<u8>>)> = VecDeque::new();
        // Whether it has answered a load lately.
        let mut answering = false;
        loop {
            while waiting.len() < LOADS_AT_ONCE
                && let Some(&number) = ask.next()
            {
                self.send(Request::LoadGame, &Out::default().u64(id).u32(number).u64(0).0)?;
                waiting.push_back((number, None));
            }
            if waiting.is_empty() {
                return Ok(());
            }
            let Some(answer) = self.wait_for(|a| (a.kind, a.sub) == (CLOUD, GAME))? else {
                // Others came meanwhile: it's this game. None did: they are
                // all past their time, or the server is gone.
                let none = waiting.iter().all(|w| w.1.is_none());
                if none && waiting.len() > 1 && !answering {
                    return Err(NetError::ChessBaseUnreachable("no answer in time".into()));
                }
                let past = if none { waiting.len() } else { 1 };
                for (number, _) in waiting.drain(..past) {
                    if !each(number, None)? {
                        return Ok(());
                    }
                }
                // Another round without any answer is the server.
                answering &= !none;
                if !hand_over(&mut waiting, &mut each)? {
                    return Ok(());
                }
                continue;
            };
            let mut b = Bytes::new(&answer.data);
            let (of, number) = (b.u64()?, b.u32()?);
            if of != id {
                continue;
            }
            if let Some(w) = waiting.iter_mut().find(|w| w.0 == number) {
                w.1 = Some(b.left().to_vec());
                answering = true;
            }
            if !hand_over(&mut waiting, &mut each)? {
                return Ok(());
            }
        }
    }
}

/// Hands over the games that are in, up to the first still waited for;
/// whether to go on.
fn hand_over(
    waiting: &mut VecDeque<(u32, Option<Vec<u8>>)>,
    each: &mut impl FnMut(u32, Option<Vec<u8>>) -> Result<bool, NetError>,
) -> Result<bool, NetError> {
    while let Some((_, Some(_))) = waiting.front() {
        let (number, body) = waiting.pop_front().expect("looked at it");
        if !each(number, body)? {
            return Ok(false);
        }
    }
    Ok(true)
}

impl Drop for Session<'_> {
    fn drop(&mut self) {
        if self.me != 0 {
            let _ = self.send(Request::Logoff, &0i32.to_le_bytes());
        }
        let _ = self.socket.close(None);
        let _ = self.socket.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn login_fields_are_the_web_apps() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"M"), "TQ==");
        assert_eq!(base64(b"Ma"), "TWE=");
        assert_eq!(base64(b"Man"), "TWFu");
        assert_eq!(field("a<b"), base64(b"a&#60;b"));
        assert_eq!(field("é"), base64(b"&#233;"));
        // "chk" + "abcd": every other place takes the command, the rest the
        // name from its end.
        assert_eq!(login_key("chk", "abcd"), base64(b"dcchbka"));
        assert_eq!(percent_decoded("a%2Fb+c%3D"), "a/b+c=");
    }

    #[test]
    fn a_count_the_answer_cant_hold_is_refused() {
        let bytes = [0xff, 0xff, 0xff, 0x7f, 0, 0];
        assert!(matches!(Bytes::new(&bytes).count(4), Err(NetError::ChessBaseChanged(_))));
        assert!(Bytes::new(&bytes).sized().is_err());
    }
}
