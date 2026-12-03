//! QuitFind: client for FMD server protocol v2 and the QuitFind device register
//! (docs/apparatenregister.md). Logs in to the owner account, reads the encrypted register and
//! fetches the decrypted locations of every device. Blocking: run it in its own thread.
use aes_gcm::aead::{Aead, Payload};
use aes_gcm::{Aes256Gcm, KeyInit, Nonce};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use hkdf::Hkdf;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::time::Duration;

fn hu(u: &str) -> [u8; 32] {
    Sha256::digest(u.as_bytes()).into()
}

/// HKDF-SHA256 (empty salt) with info = context || SHA256(username), as in FMD v2.
fn hkdf32(ikm: &[u8], ctx: &str, user: &str) -> [u8; 32] {
    let mut k = [0u8; 32];
    Hkdf::<Sha256>::new(None, ikm).expand(&[ctx.as_bytes(), &hu(user)].concat(), &mut k).expect("32-byte HKDF output");
    k
}

/// K_pwk: Argon2id (128 MiB, t=1, p=4) over "fmd_v2_password" || SHA256(user) || password.
pub fn password_key(user: &str, password: &str, salt: &[u8]) -> Result<[u8; 32], String> {
    use argon2::{Algorithm, Argon2, Params, Version};
    let params = Params::new(131072, 1, 4, Some(32)).map_err(|e| e.to_string())?;
    let mut k = [0u8; 32];
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(&[b"fmd_v2_password".as_slice(), &hu(user), password.as_bytes()].concat(), salt, &mut k)
        .map_err(|e| e.to_string())?;
    Ok(k)
}

/// AES-256-GCM, blob = IV(12) || ciphertext || tag(16).
fn open(key: &[u8], aad: &[u8], blob: &[u8]) -> Option<Vec<u8>> {
    if blob.len() < 28 {
        return None;
    }
    let (iv, ct) = blob.split_at(12);
    Aes256Gcm::new_from_slice(key).ok()?.decrypt(Nonce::from_slice(iv), Payload { msg: ct, aad }).ok()
}

/// One v2 data item: DEK wrapped by the KEK, data by the DEK; type, user, id and time are bound in.
fn open_item(kek: &[u8], typ: &str, user: &str, id: &[u8], ms: u64, blob: &[u8]) -> Option<Vec<u8>> {
    if blob.len() < 88 {
        return None;
    }
    let s = [typ.as_bytes(), &hu(user), id, &ms.to_be_bytes()].concat();
    let dek = open(kek, &[b"fmd_v2_dek_".as_slice(), &s].concat(), &blob[..60])?;
    open(&dek, &[b"fmd_v2_data_".as_slice(), &s].concat(), &blob[60..])
}

fn random<const N: usize>() -> [u8; N] {
    use aes_gcm::aead::rand_core::RngCore;
    let mut b = [0u8; N];
    aes_gcm::aead::OsRng.fill_bytes(&mut b);
    b
}

/// The inverse of `open`: IV(12) || ciphertext || tag(16).
fn seal(key: &[u8], aad: &[u8], pt: &[u8]) -> Vec<u8> {
    let iv = random::<12>();
    let ct = Aes256Gcm::new_from_slice(key).expect("32-byte key").encrypt(Nonce::from_slice(&iv), Payload { msg: pt, aad }).expect("AES-GCM");
    [iv.as_slice(), &ct].concat()
}

/// The inverse of `open_item`, as the JSON item for POST /data/{typ}.
fn seal_item(kek: &[u8], typ: &str, user: &str, pt: &[u8], ms: u64) -> Value {
    let (id, dek) = (random::<16>(), random::<32>());
    let s = [typ.as_bytes(), &hu(user), &id, &ms.to_be_bytes()].concat();
    let blob = [seal(kek, &[b"fmd_v2_dek_".as_slice(), &s].concat(), &dek), seal(&dek, &[b"fmd_v2_data_".as_slice(), &s].concat(), pt)].concat();
    json!({"clientItemIdHex": hex::encode(id), "unixMillis": ms, "ciphertext64": B64.encode(blob)})
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

#[derive(Debug)]
pub struct Error {
    pub status: u16, // 0 = network or format
    pub text: String,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text)
    }
}

fn err(text: impl Into<String>) -> Error {
    Error { status: 0, text: text.into() }
}

struct Session {
    user: String,
    token: String,
    master: [u8; 32],
}

struct Client {
    base: String,
    http: reqwest::blocking::Client,
}

impl Client {
    fn new(server: &str) -> Result<Self, Error> {
        let http = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(30))
            .build()
            .map_err(|e| err(e.to_string()))?;
        Ok(Client { base: format!("{}/api/v2", server.trim().trim_end_matches('/')), http })
    }

    fn call(&self, post: Option<Value>, path: &str, token: Option<&str>) -> Result<Value, Error> {
        let mut req = match &post {
            Some(body) => self.http.post(self.base.clone() + path).json(body),
            None => self.http.get(self.base.clone() + path),
        };
        if let Some(t) = token {
            req = req.bearer_auth(t);
        }
        let r = req.send().map_err(|e| err(e.to_string()))?;
        let status = r.status().as_u16();
        let text = r.text().unwrap_or_default();
        if !(200..300).contains(&status) {
            return Err(Error { status, text: format!("HTTP {status} {}", text.trim().chars().take(120).collect::<String>()) });
        }
        if text.trim().is_empty() { Ok(json!({})) } else { serde_json::from_str(&text).map_err(|e| err(e.to_string())) }
    }

    fn login_pwk(&self, user: &str, pwk: &[u8]) -> Result<Session, Error> {
        let auth = hkdf32(pwk, "fmd_v2_auth", user);
        let premaster = hkdf32(pwk, "fmd_v2_premaster", user);
        let r = self.call(
            Some(json!({"username": user, "passwordHash64": B64.encode(auth), "sessionDurationSeconds": 604800})),
            "/account/login",
            None,
        )?;
        let enc = B64.decode(r["encMasterKey64"].as_str().unwrap_or_default()).map_err(|e| err(e.to_string()))?;
        let master = open(&premaster, &[b"fmd_v2_master".as_slice(), &hu(user)].concat(), &enc)
            .ok_or_else(|| err("could not decrypt the master key"))?;
        let master: [u8; 32] = master.try_into().map_err(|_| err("bad master key size"))?;
        let token = r["accessToken"].as_str().unwrap_or_default().to_string();
        Ok(Session { user: user.into(), token, master })
    }

    fn delete(&self, path: &str, token: &str) -> Result<(), Error> {
        let r = self.http.delete(self.base.clone() + path).bearer_auth(token).send().map_err(|e| err(e.to_string()))?;
        let status = r.status().as_u16();
        if (200..300).contains(&status) { Ok(()) } else { Err(Error { status, text: format!("HTTP {status}") }) }
    }

    fn post_items(&self, s: &Session, typ: &str, items: Vec<Value>) -> Result<(), Error> {
        self.call(Some(json!({ "items": items })), &format!("/data/{typ}"), Some(&s.token)).map(|_| ())
    }

    /// A new v2 account (as the web page does): returns K_pwk and the session token.
    fn register(&self, user: &str, password: &str, registration_token: &str) -> Result<(Vec<u8>, String), Error> {
        let salt = random::<16>();
        let pwk = password_key(user, password, &salt).map_err(err)?;
        let master = random::<32>();
        let enc = seal(&hkdf32(&pwk, "fmd_v2_premaster", user), &[b"fmd_v2_master".as_slice(), &hu(user)].concat(), &master);
        let r = self.call(
            Some(json!({
                "username": user, "salt64": B64.encode(salt), "passwordHash64": B64.encode(hkdf32(&pwk, "fmd_v2_auth", user)),
                "protoVersion": 2, "encMasterKey64": B64.encode(enc), "registrationToken": registration_token,
            })),
            "/account/register",
            None,
        )?;
        Ok((pwk.to_vec(), r["accessToken"].as_str().unwrap_or_default().to_string()))
    }

    fn items(&self, s: &Session, typ: &str) -> Result<Vec<(Vec<u8>, u64, Vec<u8>)>, Error> {
        let r = self.call(None, &format!("/data/{typ}"), Some(&s.token))?;
        Ok(r["items"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|it| {
                        let id = hex::decode(it["clientItemIdHex"].as_str()?).ok()?;
                        let ms = it["unixMillis"].as_u64()?;
                        let blob = B64.decode(it["ciphertext64"].as_str()?).ok()?;
                        Some((id, ms, blob))
                    })
                    .collect()
            })
            .unwrap_or_default())
    }
}

/// Verify the owner account once with its password (one Argon2 run) and return its name and K_pwk
/// as base64, so later syncs never need the password again. Typing "Quit" opens `quit` when that
/// account exists: QuitSuite IDs are lowercase and the server is case-sensitive.
pub fn link(server: &str, user: &str, password: &str) -> Result<(String, String), Error> {
    let c = Client::new(server)?;
    let lower = user.to_lowercase();
    let name = if lower != user && account_exists(&c, &lower)? { lower } else { user.to_string() };
    let user = name.as_str();
    let r = c.call(None, &format!("/account/{user}/salt"), None)?;
    if r["protoVersion"].as_i64() != Some(2) {
        return Err(err("this account uses protocol v1; migrate it with the FMD app first"));
    }
    let salt = B64.decode(r["salt64"].as_str().unwrap_or_default()).map_err(|e| err(e.to_string()))?;
    let pwk = password_key(user, password, &salt).map_err(err)?;
    c.login_pwk(user, &pwk)?;
    Ok((name, B64.encode(pwk)))
}

/// A 404 on the salt means the account does not exist; it never counts towards the login lockout.
fn account_exists(c: &Client, user: &str) -> Result<bool, Error> {
    match c.call(None, &format!("/account/{user}/salt"), None) {
        Ok(_) => Ok(true),
        Err(e) if e.status == 404 => Ok(false),
        Err(e) => Err(e),
    }
}

/// The linked owner account (stored with the other settings, file mode 0600).
#[derive(Serialize, Deserialize, Clone)]
pub struct QfConfig {
    pub server: String,
    pub user: String,
    pub pwk64: String,
    #[serde(default)]
    pub pc: Option<PcAccount>,
}

/// This pc as a device of the owner: its own machine account, which nobody logs in to by hand
/// (the owner's register keeps its K_pwk). The `--agent` service answers locate requests for it.
#[derive(Serialize, Deserialize, Clone)]
pub struct PcAccount {
    pub user: String,
    pub pwk64: String,
    pub on: bool,  // findable now
    pub ask: bool, // ask on this pc before sharing its location
}

/// Make this pc a device of the owner: a new machine account with a random name and password,
/// plus an entry (type "pc") in the owner's register. Uses the registration token that the web page
/// keeps in the register settings. When this pc is in the register already (linked again, or the box
/// was ticked twice) it gets that account back instead of a duplicate.
pub fn add_this_pc(cfg: &QfConfig, name: &str) -> Result<PcAccount, Error> {
    let c = Client::new(&cfg.server)?;
    let owner = c.login_pwk(&cfg.user, &B64.decode(&cfg.pwk64).map_err(|e| err(e.to_string()))?)?;
    let kek = hkdf32(&owner.master, "quitfind_v1_kek_device", &owner.user);
    let items: Vec<Value> = c
        .items(&owner, "device")?
        .into_iter()
        .filter_map(|(id, ms, b)| open_item(&kek, "device", &owner.user, &id, ms, &b))
        .filter_map(|p| serde_json::from_slice::<Value>(&p).ok())
        .collect();
    let machine = machine_tag();
    let known = items.iter().find(|v| !machine.is_empty() && v["type"] == "pc" && v["machine"] == machine.as_str());
    if let Some((user, pwk64)) = known.and_then(|v| Some((v["username"].as_str()?, v["pwk64"].as_str()?))) {
        return Ok(PcAccount { user: user.into(), pwk64: pwk64.into(), on: true, ask: true });
    }
    let token = items
        .iter()
        .find(|v| v["kind"] == "settings")
        .and_then(|v| v["registrationToken"].as_str().map(str::to_string))
        .unwrap_or_default();
    let user = format!("pc-{}", hex::encode(random::<8>()));
    let (pwk, token_pc) = c.register(&user, &B64.encode(random::<24>()), &token)?;
    let ms = now_ms();
    let entry = json!({"v": 1, "kind": "device", "username": user, "server": "", "pwk64": B64.encode(&pwk), "name": name, "type": "pc", "machine": machine, "addedAt": ms});
    if let Err(e) = c.post_items(&owner, "device", vec![seal_item(&kek, "device", &owner.user, entry.to_string().as_bytes(), ms)]) {
        let _ = c.delete("/account", &token_pc); // no orphan account without a register entry
        return Err(e);
    }
    Ok(PcAccount { user, pwk64: B64.encode(&pwk), on: true, ask: true })
}

/// Recognises this pc in the register (a hash of /etc/machine-id, so the id itself never leaves it).
fn machine_tag() -> String {
    std::fs::read_to_string("/etc/machine-id")
        .map(|m| hex::encode(&Sha256::digest(format!("quitfind-pc:{}", m.trim()))[..8]))
        .unwrap_or_default()
}

/// The agent of this pc. Keeps one session and logs in again only after a 401, so polling every
/// few seconds does not pile up sessions on the server.
pub struct Agent {
    c: Client,
    user: String,
    pwk: Vec<u8>,
    s: Option<Session>,
}

impl Agent {
    pub fn new(server: &str, acc: &PcAccount) -> Result<Self, Error> {
        let pwk = B64.decode(&acc.pwk64).map_err(|e| err(e.to_string()))?;
        Ok(Agent { c: Client::new(server)?, user: acc.user.clone(), pwk, s: None })
    }

    fn with<T>(&mut self, f: impl Fn(&Client, &Session) -> Result<T, Error>) -> Result<T, Error> {
        for _ in 0..2 {
            if self.s.is_none() {
                self.s = Some(self.c.login_pwk(&self.user, &self.pwk)?);
            }
            match f(&self.c, self.s.as_ref().expect("logged in")) {
                Err(e) if e.status == 401 => self.s = None, // session expired: log in again once
                r => return r,
            }
        }
        Err(err("the server refused a fresh session"))
    }

    /// The commands sent to this pc as (sent at ms, text). Each is deleted on the server once read.
    pub fn take_commands(&mut self) -> Result<Vec<(u64, String)>, Error> {
        self.with(|c, s| {
            let kek = hkdf32(&s.master, "fmd_v2_kek_command", &s.user);
            let mut out = Vec::new();
            for (id, ms, blob) in c.items(s, "command")? {
                c.delete(&format!("/data/command/{}", hex::encode(&id)), &s.token)?;
                if let Some(pt) = open_item(&kek, "command", &s.user, &id, ms, &blob) {
                    out.push((ms, String::from_utf8_lossy(&pt).trim().to_string()));
                }
            }
            Ok(out)
        })
    }

    /// Report where this pc is; `provider` is "wifi" or "fixed" (the spot set on the map).
    pub fn send_fix(&mut self, lat: f64, lon: f64, accuracy: f64, provider: &str) -> Result<(), Error> {
        let ms = now_ms();
        let body = json!({"provider": provider, "lat": lat, "lon": lon, "accuracy": accuracy, "bat": -1, "date": ms}).to_string();
        self.with(|c, s| {
            let kek = hkdf32(&s.master, "fmd_v2_kek_location", &s.user);
            c.post_items(s, "location", vec![seal_item(&kek, "location", &s.user, body.as_bytes(), ms)])
        })
    }
}

pub struct RemoteFix {
    pub lat: f64,
    pub lon: f64,
    pub t: u64, // seconds
    pub acc: f32,
    pub provider: String,
    pub bat: Option<u8>,
    pub seen_by: Option<String>,
}

pub struct RemoteDevice {
    pub username: String,
    pub name: String,
    pub kind: String, // phone | tablet | laptop | pc | tag
    pub fixes: Vec<RemoteFix>, // oldest first
    pub error: Option<String>,
}

/// Device-controlled data: anything malformed is skipped.
fn parse_fix(pt: &[u8]) -> Option<RemoteFix> {
    let v: Value = serde_json::from_slice(pt).ok()?;
    let (lat, lon) = (v["lat"].as_f64()?, v["lon"].as_f64()?);
    if !lat.is_finite() || !lon.is_finite() || lat.abs() > 90.0 || lon.abs() > 180.0 {
        return None;
    }
    Some(RemoteFix {
        lat,
        lon,
        t: v["date"].as_u64()? / 1000,
        acc: v["accuracy"].as_f64().unwrap_or(25.0).clamp(1.0, 100_000.0) as f32,
        provider: v["provider"].as_str().unwrap_or("?").chars().take(20).collect(),
        bat: v["bat"].as_i64().filter(|b| (0..=100).contains(b)).map(|b| b as u8),
        seen_by: v["seenBy"].as_str().map(|s| s.chars().take(64).collect()),
    })
}

/// One sync round. `refused` keeps device accounts whose stored key the server refused (403/404/423):
/// they are not tried again, because 7 failed logins lock that account for 10 minutes.
pub fn sync(server: &str, user: &str, pwk64: &str, refused: &mut HashSet<String>) -> Result<Vec<RemoteDevice>, Error> {
    let c = Client::new(server)?;
    let pwk = B64.decode(pwk64).map_err(|e| err(e.to_string()))?;
    let owner = c.login_pwk(user, &pwk)?;
    let kek_device = hkdf32(&owner.master, "quitfind_v1_kek_device", &owner.user);
    let mut out = Vec::new();
    for (id, ms, blob) in c.items(&owner, "device")? {
        let Some(pt) = open_item(&kek_device, "device", &owner.user, &id, ms, &blob) else { continue };
        let Ok(e) = serde_json::from_slice::<Value>(&pt) else { continue };
        if e["kind"] != "device" {
            continue;
        }
        let (Some(du), Some(dpwk)) = (e["username"].as_str(), e["pwk64"].as_str()) else { continue };
        let mut dev = RemoteDevice {
            username: du.into(),
            name: e["name"].as_str().unwrap_or(du).chars().take(60).collect(),
            kind: e["type"].as_str().unwrap_or("phone").into(),
            fixes: Vec::new(),
            error: None,
        };
        if refused.contains(du) {
            dev.error = Some("key refused: link this device again on the web page".into());
            out.push(dev);
            continue;
        }
        let session = B64.decode(dpwk).map_err(|e| err(e.to_string())).and_then(|p| c.login_pwk(du, &p));
        match session {
            Ok(s) => {
                let kek = hkdf32(&s.master, "fmd_v2_kek_location", &s.user);
                match c.items(&s, "location") {
                    Ok(items) => {
                        dev.fixes = items.iter().filter_map(|(i, m, b)| open_item(&kek, "location", &s.user, i, *m, b)).filter_map(|p| parse_fix(&p)).collect();
                        dev.fixes.sort_by_key(|f| f.t);
                    }
                    Err(e) => dev.error = Some(e.text),
                }
            }
            Err(e) => {
                if matches!(e.status, 403 | 404 | 423) {
                    refused.insert(du.into());
                }
                dev.error = Some(e.text);
            }
        }
        out.push(dev);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Vectors from tests/fmd_v2_vectors.mjs, shared with the web and Android code.
    #[test]
    fn password_and_hkdf_match_node() {
        let pwk = password_key("alice", "password", &[0x29; 16]).unwrap();
        assert_eq!(hex::encode(pwk), "274d05957daaba42e5af45ad27c3a69d9de4ee51b792d1b0d28fd270a62986cd");
        assert_eq!(hex::encode(hkdf32(&pwk, "fmd_v2_auth", "alice")), "67af4c1c0c96ef97d565a6f8080729d5620f5716d076b8f57c80855d4be112c4");
    }

    #[test]
    fn device_register_vector_and_binding() {
        let master: Vec<u8> = (0u8..32).collect();
        let kek = hkdf32(&master, "quitfind_v1_kek_device", "alice");
        assert_eq!(hex::encode(kek), "4624e3f1ed7d5d7641673eee34b0048abce26ae5886ee1f3a93102dc56440e6a");
        let id = hex::decode("303132333435363738393a3b3c3d3e3f").unwrap();
        let blob = B64.decode("0NHS09TV1tfY2drbJZ0ce3RCG0i0EICWCdYTm+EKZSq1kMXRsm4f2W7/J5HmeggSeYBPvPZDwcdrxdlC4OHi4+Tl5ufo6err1Pq/S+A+mPL+qpiD6IU1DO5AifyjF5bd423NXg7+hwnaeobRBLlt+OwggGrhnqflbxJl896ipHaoQrJxDjkDuwVML20R8+mx9Yilb0xDTQ9dLixLda6R3ZWP+5/NEUCf0JxwHplJHjaAACwnqgkM+LNfzFsJVjXaOaAvNd7nbJmu4fjz4UA9OG6gffNKKmWuxehRnyJTyEcbRMMGDPWl6UujJ/fWMfVxpSQYV7v8bXHTxvoIR0rKjcv+").unwrap();
        let pt = open_item(&kek, "device", "alice", &id, 1_700_000_000_000, &blob).expect("decrypts");
        assert!(String::from_utf8(pt).unwrap().contains("\"name\":\"Fairphone\""));
        assert!(open_item(&kek, "location", "alice", &id, 1_700_000_000_000, &blob).is_none());
        assert!(open_item(&kek, "device", "bob", &id, 1_700_000_000_000, &blob).is_none());
        assert!(open_item(&kek, "device", "alice", &id, 1_700_000_000_001, &blob).is_none());
    }

    /// Against the QuitFind TEST server; run through tests/desktop_sync.mjs (sets the env vars).
    #[test]
    #[ignore]
    fn sync_against_test_server() {
        let env = |k: &str| std::env::var(k).unwrap_or_else(|_| panic!("{k} not set"));
        let (server, owner, pwk, phone) = (env("QF_TEST_SERVER"), env("QF_TEST_OWNER"), env("QF_TEST_PWK64"), env("QF_TEST_PHONE"));
        assert!(!server.contains(":8090") && !server.contains(":8443"), "never the real server");
        let mut refused = HashSet::new();
        let devs = sync(&server, &owner, &pwk, &mut refused).expect("sync");
        assert_eq!(devs.len(), 3);
        let p = devs.iter().find(|d| d.name == "Fairphone").expect("phone");
        assert_eq!((p.kind.as_str(), p.fixes.len(), p.fixes[1].bat), ("phone", 2, Some(80)));
        let t = devs.iter().find(|d| d.kind == "tag").expect("tag");
        assert_eq!(t.fixes[0].seen_by.as_deref(), Some(phone.as_str()));
        let bad = devs.iter().find(|d| d.name == "Oud").expect("stale device");
        assert!(bad.error.is_some() && refused.contains(&bad.username), "refused key is remembered");
        // a second round does not try the refused key again
        let again = sync(&server, &owner, &pwk, &mut refused).expect("sync 2");
        assert!(again.iter().find(|d| d.name == "Oud").unwrap().error.as_deref().unwrap().contains("refused"));
    }

    #[test]
    fn malformed_fixes_are_skipped() {
        assert!(parse_fix(br#"{"lat":"x","lon":4,"date":1}"#).is_none());
        assert!(parse_fix(br#"{"lat":95,"lon":4,"date":1}"#).is_none());
        let f = parse_fix(br#"{"lat":52.1,"lon":5.1,"date":1700000000000,"bat":-1,"provider":"ble","seenBy":"qf-phone"}"#).unwrap();
        assert_eq!((f.t, f.bat, f.seen_by.as_deref()), (1_700_000_000, None, Some("qf-phone")));
    }

    #[test]
    fn sealed_items_open_and_stay_bound() {
        let kek = [7u8; 32];
        let it = seal_item(&kek, "command", "pc-1", b"locate", 1_700_000_000_000);
        let id = hex::decode(it["clientItemIdHex"].as_str().unwrap()).unwrap();
        let blob = B64.decode(it["ciphertext64"].as_str().unwrap()).unwrap();
        assert_eq!(open_item(&kek, "command", "pc-1", &id, 1_700_000_000_000, &blob).as_deref(), Some(b"locate".as_slice()));
        // another type, user or time must not open: they are bound into the AAD
        assert!(open_item(&kek, "location", "pc-1", &id, 1_700_000_000_000, &blob).is_none());
        assert!(open_item(&kek, "command", "pc-2", &id, 1_700_000_000_000, &blob).is_none());
        assert!(open_item(&kek, "command", "pc-1", &id, 1_700_000_000_001, &blob).is_none());
    }

    /// Run via tests/desktop_pc.mjs (test server only): this pc becomes a device, the "web" sends
    /// "locate", the agent reads it once and reports a fix that the owner's sync then shows.
    #[test]
    #[ignore]
    fn pc_agent_against_test_server() {
        let env = |k: &str| std::env::var(k).unwrap_or_else(|_| panic!("{k} not set"));
        let cfg = QfConfig { server: env("QF_TEST_SERVER"), user: env("QF_TEST_OWNER"), pwk64: env("QF_TEST_PWK64"), pc: None };
        assert!(!cfg.server.contains(":8090") && !cfg.server.contains(":8443"), "never the real server");
        // the owner name typed in capitals opens the existing lowercase account ("Quit" -> quit)
        let (name, pwk64) = link(&cfg.server, &cfg.user.to_uppercase(), &env("QF_TEST_OWNER_PW")).expect("link in capitals");
        assert_eq!((name.as_str(), pwk64.as_str()), (cfg.user.as_str(), cfg.pwk64.as_str()));
        let pc = add_this_pc(&cfg, "Test-pc").expect("add this pc");
        println!("QF_PC_USER={}", pc.user); // for clean-up by the Node driver
        // linked again or ticked twice: the same account comes back, no duplicate
        let again = add_this_pc(&cfg, "Test-pc").expect("add this pc again");
        assert_eq!((again.user.as_str(), again.pwk64.as_str()), (pc.user.as_str(), pc.pwk64.as_str()));
        // what the web page does: log in to the device with the register's K_pwk and post a command
        let c = Client::new(&cfg.server).unwrap();
        let s = c.login_pwk(&pc.user, &B64.decode(&pc.pwk64).unwrap()).unwrap();
        let ms = now_ms();
        c.post_items(&s, "command", vec![seal_item(&hkdf32(&s.master, "fmd_v2_kek_command", &s.user), "command", &s.user, b"locate", ms)]).unwrap();
        let mut agent = Agent::new(&cfg.server, &pc).unwrap();
        assert_eq!(agent.take_commands().unwrap(), vec![(ms, "locate".to_string())]);
        assert!(agent.take_commands().unwrap().is_empty(), "a command is handled once");
        agent.send_fix(52.09, 5.12, 40.0, "wifi").unwrap();
        let devs = sync(&cfg.server, &cfg.user, &cfg.pwk64, &mut HashSet::new()).expect("sync");
        assert_eq!(devs.iter().filter(|d| d.kind == "pc").count(), 1, "one register entry for this pc");
        let d = devs.iter().find(|d| d.username == pc.user).expect("pc in the register");
        assert_eq!((d.name.as_str(), d.kind.as_str(), d.fixes.len(), d.fixes[0].provider.as_str()), ("Test-pc", "pc", 1, "wifi"));
    }
}
