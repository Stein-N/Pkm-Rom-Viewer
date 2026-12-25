//! Reads public MEGA folders. Names and contents are encrypted with keys
//! derived from the one in the link.

use aes::Aes128;
use aes::cipher::{BlockCipherDecrypt, BlockCipherEncrypt, KeyInit};
use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::time::Duration;
use ureq::Agent;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

type Block = [u8; 16];

const API: &str = "https://g.api.mega.co.nz/cs";
/// Models and textures have a few megabytes at most.
const LARGEST: u64 = 64 << 20;

/// Worth another try after a pause
#[derive(Debug)]
pub struct Busy(String);

/// Trying again right away is pointless.
#[derive(Debug)]
pub struct Exhausted;

impl std::fmt::Display for Busy {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::fmt::Display for Exhausted {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("Das kostenlose Download-Kontingent von MEGA ist aufgebraucht. In einigen Stunden geht es an derselben Stelle weiter.")
    }
}
impl std::error::Error for Busy {}
impl std::error::Error for Exhausted {}

/// A file of the folder
#[derive(Clone, Debug)]
pub struct File {
    id: String,
    key: [u8; 32],
    pub size: u64,
    /// Names of the folders below the shared one, then the file name
    pub path: Vec<String>,
}

#[cfg(test)]
impl File {
    pub fn new(path: &[&str], size: u64) -> Self {
        Self { id: String::new(), key: [0; 32], size, path: path.iter().map(|p| p.to_string()).collect() }
    }
}
#[cfg(test)]
impl Busy {
    pub fn new(text: &str) -> Self {
        Self(text.into())
    }
}

pub struct Folder {
    agent: Agent,
    id: String,
    key: Block,
}

impl Folder {
    /// `id` and `key` are the two parts of the link: mega.nz/folder/<id>#<key>
    pub fn new(id: &str, key: &str) -> Result<Self> {
        let tls = TlsConfig::builder().provider(TlsProvider::NativeTls).root_certs(RootCerts::PlatformVerifier).build();
        let agent = Agent::config_builder()
            .tls_config(tls)
            .timeout_connect(Some(Duration::from_secs(20)))
            .timeout_global(Some(Duration::from_secs(120)))
            .build()
            .new_agent();
        let key = base64(key).and_then(|k| k.try_into().ok()).context("key of the folder")?;
        Ok(Self { agent, id: id.into(), key })
    }

    fn request(&self, commands: &Value) -> Result<Vec<Value>> {
        let url = format!("{API}?id={}&n={}", std::process::id(), self.id);
        let mut reply = self.agent.post(&url).send(commands.to_string()).map_err(problem)?;
        let text = reply.body_mut().with_config().limit(LARGEST).read_to_string().map_err(problem)?;
        match serde_json::from_str(&text).context("Antwort von MEGA")? {
            Value::Array(list) => Ok(list),
            Value::Number(n) => Err(refusal(n.as_i64().unwrap_or(0))),
            _ => bail!("Unerwartete Antwort von MEGA"),
        }
    }

    pub fn files(&self) -> Result<Vec<File>> {
        let reply = self.request(&json!([{"a": "f", "c": 1, "r": 1, "ca": 1}]))?;
        let reply = reply.first().context("Leere Antwort von MEGA")?;
        if let Some(n) = reply.as_i64() {
            return Err(refusal(n));
        }
        Ok(tree(reply["f"].as_array().context("Unerwartete Antwort von MEGA")?, &self.key))
    }

    /// Temporary addresses of files
    pub fn addresses(&self, files: &[File]) -> Result<Vec<Result<String>>> {
        let ask: Vec<Value> = files.iter().map(|f| json!({"a": "g", "g": 1, "ssl": 2, "n": f.id})).collect();
        let reply = self.request(&ask.into())?;
        if reply.len() != files.len() {
            // One number for all of them
            return Err(refusal(reply.first().and_then(Value::as_i64).unwrap_or(0)));
        }
        let address = |v: &Value| match (v["g"].as_str(), v.as_i64().or(v["e"].as_i64())) {
            (Some(url), _) if url.starts_with("https://") => Ok(url.to_owned()),
            (_, n) => Err(refusal(n.unwrap_or(0))),
        };
        Ok(reply.iter().map(address).collect())
    }

    /// Downloads, decrypts and verifies a file. The servers leave some
    /// connections hanging, so the first `attempt` (0) gives up early. Further
    /// ones wait longer for the sake of slow lines.
    pub fn fetch(&self, file: &File, address: &str, attempt: u32) -> Result<Vec<u8>> {
        if file.size == 0 {
            return Ok(Vec::new());
        }
        if file.size > LARGEST {
            bail!("Die Datei ist unerwartet groß");
        }
        let limit = Duration::from_secs((12 + file.size / 40_000) << attempt.min(5));
        let request = self.agent.get(address).config().timeout_global(Some(limit)).build();
        let mut reply = request.call().map_err(problem)?;
        let mut data = reply.body_mut().with_config().limit(file.size + 1).read_to_vec().map_err(problem)?;
        if data.len() as u64 != file.size || !decrypt(&mut data, &file.key) {
            return Err(Busy("Die Datei kam beschädigt an.".into()).into());
        }
        Ok(data)
    }
}

fn problem(e: ureq::Error) -> anyhow::Error {
    match e {
        ureq::Error::StatusCode(509) => Exhausted.into(),
        ureq::Error::StatusCode(402) => anyhow!("MEGA verlangt gerade eine zusätzliche Prüfung. Bitte später noch einmal versuchen."),
        ureq::Error::StatusCode(n) => Busy(format!("MEGA antwortet mit Fehler {n}.")).into(),
        e => Busy(format!("Keine Verbindung zu MEGA: {e}")).into(),
    }
}

fn refusal(code: i64) -> anyhow::Error {
    match code {
        -17 | -24 => Exhausted.into(),
        -9 | -11 | -16 => anyhow!("Den Ordner oder eine Datei gibt es bei MEGA nicht mehr. Vielleicht haben die Autoren das Paket verschoben."),
        -3 | -4 | -6 | -18 | -8 => Busy(format!("MEGA ist überlastet (Fehler {code}).")).into(),
        _ => anyhow!("MEGA meldet Fehler {code}"),
    }
}

/// Decrypts names and keys and puts the paths together.
fn tree(nodes: &[Value], master: &Block) -> Vec<File> {
    struct Node<'a> {
        parent: &'a str,
        name: String,
        key: Vec<u8>,
        file: bool,
        size: u64,
    }
    let mut known: HashMap<&str, Node> = HashMap::new();
    for n in nodes {
        let text = |k: &str| n[k].as_str().unwrap_or_default();
        let Some(attributes) = base64(text("a")) else { continue };
        // Keys for several shares: "<share>:<key>/<share>:<key>"
        let found = text("k").split('/').find_map(|k| {
            let key = unwrap(master, base64(k.rsplit(':').next()?)?)?;
            Some((name(&attributes, &key)?, key))
        });
        let Some((name, key)) = found else { continue };
        let size = n["s"].as_u64().unwrap_or(0);
        known.insert(text("h"), Node { parent: text("p"), name, key, file: n["t"] == 0, size });
    }
    let mut files = Vec::new();
    for (id, n) in known.iter().filter(|(_, n)| n.file) {
        let Ok(key) = <[u8; 32]>::try_from(&n.key[..]) else { continue };
        let mut path = vec![n.name.clone()];
        let mut at = n;
        while let Some(p) = known.get(at.parent)
            && path.len() < 32
        {
            path.push(p.name.clone());
            at = p;
        }
        // The last one is the shared folder itself.
        if path.len() > 1 {
            path.pop();
        }
        path.reverse();
        files.push(File { id: id.to_string(), key, size: n.size, path });
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    files
}

fn unwrap(master: &Block, mut key: Vec<u8>) -> Option<Vec<u8>> {
    if key.len() != 16 && key.len() != 32 {
        return None;
    }
    let aes = Aes128::new(&(*master).into());
    for b in key.as_chunks_mut::<16>().0 {
        let mut x = (*b).into();
        aes.decrypt_block(&mut x);
        *b = x.into();
    }
    Some(key)
}

/// Keys of files hold the key itself mixed with the start value and checksum.
fn plain_key(key: &[u8]) -> Block {
    std::array::from_fn(|i| key[i] ^ key.get(i + 16).unwrap_or(&0))
}

fn name(attributes: &[u8], key: &[u8]) -> Option<String> {
    let aes = Aes128::new(&plain_key(key).into());
    let mut text = Vec::new();
    let mut before = [0; 16];
    for b in attributes.as_chunks::<16>().0 {
        let mut x = (*b).into();
        aes.decrypt_block(&mut x);
        text.extend(x.iter().zip(before).map(|(a, b)| a ^ b));
        before = *b;
    }
    let text = text.strip_prefix(b"MEGA")?;
    let end = text.iter().position(|&b| b == 0).unwrap_or(text.len());
    Some(serde_json::from_slice::<Value>(&text[..end]).ok()?["n"].as_str()?.to_owned())
}

/// Counter mode; returns whether the checksum in the key fits the content.
fn decrypt(data: &mut [u8], key: &[u8; 32]) -> bool {
    let aes = Aes128::new(&plain_key(key).into());
    let start = &key[16..24];
    let encrypt = |b: Block| -> Block {
        let mut x = b.into();
        aes.encrypt_block(&mut x);
        x.into()
    };
    for (i, part) in data.chunks_mut(16).enumerate() {
        let mut counter = [0; 16];
        counter[..8].copy_from_slice(start);
        counter[8..].copy_from_slice(&(i as u64).to_be_bytes());
        part.iter_mut().zip(encrypt(counter)).for_each(|(a, b)| *a ^= b);
    }
    // Checksums of sections of 128 KB, 256 KB and so on up to 1 MB
    let mut total = [0; 16];
    let (mut rest, mut length) = (&*data, 0);
    while !rest.is_empty() {
        length = (length + 0x20000).min(0x100000);
        let (section, after) = rest.split_at(length.min(rest.len()));
        let mut sum: Block = std::array::from_fn(|i| start[i % 8]);
        for part in section.chunks(16) {
            sum.iter_mut().zip(part).for_each(|(a, b)| *a ^= b);
            sum = encrypt(sum);
        }
        total.iter_mut().zip(sum).for_each(|(a, b)| *a ^= b);
        total = encrypt(total);
        rest = after;
    }
    (0..4).all(|i| total[i] ^ total[i + 4] == key[24 + i] && total[i + 8] ^ total[i + 12] == key[28 + i])
}

/// The variant for addresses, without padding
fn base64(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut bits, mut n) = (0u32, 0);
    for c in s.trim_end_matches('=').bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'-' | b'+' => 62,
            b'_' | b'/' => 63,
            _ => return None,
        };
        bits = bits << 6 | v as u32;
        n += 6;
        if n >= 8 {
            n -= 8;
            out.push((bits >> n) as u8);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text64(d: &[u8]) -> String {
        const SET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
        let bits: Vec<u8> = d.iter().flat_map(|b| (0..8).rev().map(move |i| b >> i & 1)).collect();
        let digit = |c: &[u8]| SET[(0..6).fold(0, |v, i| v * 2 + *c.get(i).unwrap_or(&0) as usize)] as char;
        bits.chunks(6).map(digit).collect()
    }

    fn seal(aes_key: &Block, d: &[u8], chained: bool) -> Vec<u8> {
        let aes = Aes128::new(&(*aes_key).into());
        let mut before = [0u8; 16];
        let mut out = Vec::new();
        for c in d.chunks(16) {
            let mut b: Block = std::array::from_fn(|i| c.get(i).unwrap_or(&0) ^ if chained { before[i] } else { 0 });
            let mut x = b.into();
            aes.encrypt_block(&mut x);
            b = x.into();
            before = b;
            out.extend(b);
        }
        out
    }

    #[test]
    fn decodes_base64() {
        assert_eq!(base64("SGFsbG8").unwrap(), b"Hallo");
        assert_eq!(base64("-_8").unwrap(), [0xFB, 0xFF]);
        assert_eq!(base64(&text64(&[1, 2, 3, 250])).unwrap(), [1, 2, 3, 250]);
        assert!(base64("a b").is_none());
    }

    #[test]
    fn paths_leave_out_the_shared_folder() {
        let master = [7; 16];
        let node = |h: &str, p: &str, t: u32, key: &[u8], name: &str| {
            let a = format!("MEGA{}", json!({"n": name}));
            json!({"h": h, "p": p, "t": t, "s": 5, "a": text64(&seal(&plain_key(key), a.as_bytes(), true)),
                   "k": format!("other:AAAA/root:{}", text64(&seal(&master, key, false)))})
        };
        let file: Vec<u8> = (0..32).collect();
        let nodes = [
            node("root", "", 1, &[1; 16], "Pack"),
            node("a", "root", 1, &[2; 16], "89 N"),
            node("b", "a", 0, &file, "N.pmx"),
        ];
        let files = tree(&nodes, &master);
        assert_eq!(files.len(), 1);
        assert_eq!((&files[0].path[..], files[0].size, files[0].key.to_vec()), (&["89 N".to_owned(), "N.pmx".to_owned()][..], 5, file));
        // A wrong key reveals nothing.
        assert!(tree(&nodes, &[8; 16]).is_empty());
    }

    #[test]
    fn damaged_files_are_noticed() {
        let plain: Vec<u8> = (0..300_000u32).map(|i| (i * 7) as u8).collect();
        let mut key: [u8; 32] = std::array::from_fn(|i| i as u8);
        // The checksum is part of the key, but the cipher works without it.
        let base = plain_key(&key);
        let aes = Aes128::new(&base.into());
        let encrypt = |b: Block| -> Block {
            let mut x = b.into();
            aes.encrypt_block(&mut x);
            x.into()
        };
        let mut total = [0u8; 16];
        for section in [&plain[..0x20000], &plain[0x20000..]] {
            let mut sum: Block = std::array::from_fn(|i| key[16 + i % 8]);
            for c in section.chunks(16) {
                sum = encrypt(std::array::from_fn(|i| sum[i] ^ c.get(i).unwrap_or(&0)));
            }
            total = encrypt(std::array::from_fn(|i| total[i] ^ sum[i]));
        }
        for i in 0..4 {
            key[24 + i] = total[i] ^ total[i + 4];
            key[28 + i] = total[i + 8] ^ total[i + 12];
        }
        for i in 0..16 {
            key[i] = base[i] ^ key[16 + i];
        }
        let mut data = plain.clone();
        decrypt(&mut data, &key);
        let mut back = data.clone();
        assert!(decrypt(&mut back, &key));
        assert!(back == plain);
        data[1234] ^= 1;
        assert!(!decrypt(&mut data, &key));
    }
}
